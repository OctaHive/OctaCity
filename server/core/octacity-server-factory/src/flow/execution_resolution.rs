//! Physical implementation pins belong to the existing Run admission, never its published graph.
use crate::{AdmittedFlow, FactoryError, FactoryKey, FlowBuildBinding, FlowDefinitionRef};
use octacity_server_domain::ProjectPolicyVersion;
use serde::{Deserialize, Serialize};

/// Immutable identity of the reviewed environment contracts selected by an exact Build version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowEnvironmentPin {
  /// Exact owning Project policy version; independent of the current installed policy.
  pub project_policy_version: ProjectPolicyVersion,
  /// Digest of the selected Pipeline node bindings and their full reviewed contracts.
  pub contracts_digest: crate::FactoryDigest,
}

/// One reachable installed execution, including a not-yet-selected profile candidate.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowExecutionBinding {
  /// Published definition containing the execution slot.
  pub definition: FlowDefinitionRef,
  /// Exact node, independent of runtime attempts or conditional route selection.
  pub node: FactoryKey,
  /// Candidate key within that node; absent for static execution.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub candidate: Option<FactoryKey>,
  /// Complete admitted implementation plus the unchanged stage/result selection.
  pub binding: FlowBuildBinding,
  /// Installed elapsed ceiling frozen for a newly admitted ordinary command.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub command_elapsed_limit_millis: Option<u64>,
  /// Reviewed environment retained for deferred execution and retries.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub environment: Option<FlowEnvironmentPin>,
}
impl AdmittedFlow {
  /// Enumerates logical requirements over the whole pinned closure, without executing any branch.
  pub fn execution_requirements(&self) -> Vec<FlowExecutionBinding> {
    self
      .execution_slots()
      .into_iter()
      .filter(|pin| pin.binding.execution_contract.is_some())
      .collect()
  }

  /// All possible installed execution slots, including exact bindings and untaken branches.
  pub fn execution_slots(&self) -> Vec<FlowExecutionBinding> {
    self
      .closure()
      .definitions()
      .iter()
      .flat_map(|definition| {
        definition.nodes().iter().flat_map(move |node| {
          node
            .build()
            .map(|binding| (None, binding))
            .into_iter()
            .chain(node.profile_selection().into_iter().flat_map(|selection| {
              selection
                .candidates
                .iter()
                .map(|(key, candidate)| (Some(key.clone()), &candidate.build))
            }))
            .map(move |(candidate, binding)| FlowExecutionBinding {
              definition: definition.reference(),
              node: node.key().clone(),
              candidate,
              binding: binding.clone(),
              command_elapsed_limit_millis: None,
              environment: None,
            })
        })
      })
      .collect()
  }
  /// Exact ordinary commands that can freeze an installed elapsed ceiling without changing their binding.
  pub fn exact_command_requirements(&self) -> Vec<FlowExecutionBinding> {
    self
      .execution_slots()
      .into_iter()
      .filter(|pin| pin.binding.execution_contract.is_none() && self.is_static_command(pin))
      .collect()
  }

  fn is_static_command(&self, pin: &FlowExecutionBinding) -> bool {
    pin.candidate.is_none()
      && self
        .closure()
        .definition(pin.definition)
        .and_then(|definition| definition.node(&pin.node))
        .is_some_and(|node| node.kind() == crate::FlowNodeKind::BuildCommand)
  }
  /// Freezes a complete, non-widening resolution before the admission transaction.
  pub fn with_execution_bindings(mut self, bindings: Vec<FlowExecutionBinding>) -> Result<Self, FactoryError> {
    self.execution_bindings = bindings;
    self.validate_execution_bindings()?;
    Ok(self)
  }
  /// Original concrete implementations, including deferred nodes and candidates.
  pub fn execution_bindings(&self) -> &[FlowExecutionBinding] {
    &self.execution_bindings
  }

  pub(super) fn command_elapsed_limit(&self, definition: FlowDefinitionRef, node: &FactoryKey) -> Option<u64> {
    self
      .execution_bindings
      .iter()
      .find(|pin| pin.definition == definition && &pin.node == node && pin.candidate.is_none())?
      .command_elapsed_limit_millis
  }

  /// A candidate remains the exact published profile; only its implementation was resolved.
  pub fn resolved_candidate(&self, candidate: &crate::FlowProfileCandidate) -> Option<&FlowBuildBinding> {
    candidate.build.execution_contract.as_ref()?;
    self
      .execution_bindings
      .iter()
      .find(|pin| {
        self
          .closure()
          .definition(pin.definition)
          .and_then(|d| d.node(&pin.node))
          .and_then(|node| node.profile_selection())
          .and_then(|selection| selection.candidates.get(pin.candidate.as_ref()?))
          == Some(candidate)
      })
      .map(|pin| &pin.binding)
  }

  /// Resolves a declared static/candidate binding only from this Run's retained pins.
  pub fn execution_binding<'a>(
    &'a self,
    definition: FlowDefinitionRef,
    node: &FactoryKey,
    candidate: Option<&crate::FactoryRoleProfileRef>,
  ) -> Result<&'a FlowBuildBinding, FactoryError> {
    let declared = self
      .closure()
      .definition(definition)
      .and_then(|d| d.node(node))
      .ok_or_else(invalid)?;
    let (key, binding) = match candidate {
      Some(profile) => declared
        .profile_selection()
        .and_then(|selection| {
          selection
            .candidates
            .iter()
            .find(|(_, candidate)| candidate.profile.reference() == profile)
        })
        .map(|(key, candidate)| (Some(key), &candidate.build))
        .ok_or_else(invalid)?,
      None => (None, declared.build().ok_or_else(invalid)?),
    };
    if binding.execution_contract.is_none() {
      return Ok(binding);
    }
    self
      .execution_bindings
      .iter()
      .find(|pin| pin.definition == definition && &pin.node == node && pin.candidate.as_ref() == key)
      .map(|pin| &pin.binding)
      .ok_or_else(invalid)
  }

  pub(super) fn validate_execution_bindings(&self) -> Result<(), FactoryError> {
    let mut matched = 0;
    for original in self.execution_slots() {
      let exact = original.binding.execution_contract.is_none();
      let mut matches = self.execution_bindings.iter().filter(|pin| {
        pin.definition == original.definition && pin.node == original.node && pin.candidate == original.candidate
      });
      let Some(pin) = matches.next() else {
        if exact {
          continue;
        }
        return Err(invalid());
      };
      if matches.next().is_some()
        || !original.binding.accepts_execution(&pin.binding)
        || (exact && pin.command_elapsed_limit_millis.is_none() && pin.environment.is_none())
        || (pin.command_elapsed_limit_millis.is_some() && !self.is_static_command(pin))
      {
        return Err(invalid());
      }
      matched += 1;
    }
    (matched == self.execution_bindings.len())
      .then_some(())
      .ok_or_else(invalid)
  }
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Flow execution resolution",
  }
}
