//! Reviewed Project environment contracts. A declaration grants no execution authority.

use std::collections::{BTreeMap, BTreeSet};

use octacity_protocol::PlatformSpec;
use octacity_server_domain::{NetworkHost, PipelineId, PipelineNodeId, ProjectPolicyVersion};
use octacity_server_factory::{
  FactoryDigest, FactoryKey, FactoryRepositoryPath, FactoryResourceLimits, FlowEnvironmentPin, ImmutableReference,
};
use octacity_server_job::JobExecutionTemplate;
use octacity_server_pipeline::PipelineDag;
use serde::{Deserialize, Serialize};

use super::configuration_model::{BuildConfigurationDefinition, ConfigurationRuntimePolicy, valid_immutable_image};
use crate::StoreInputError;

/// Maximum named bindings in one Project policy version.
pub const MAX_ENVIRONMENT_BINDINGS: usize = 64;
/// Maximum declared dependency files in one preparation contract.
pub const MAX_PREPARATION_INPUTS: usize = 64;
/// Maximum exact dependency hosts in one preparation contract.
pub const MAX_PREPARATION_SOURCES: usize = 64;

/// Preparation contract format. Project policy publication versions its contents independently.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentPreparationVersion {
  /// Exact base image, explicit dependency inputs and reviewed adapter.
  V1,
}

/// One lockfile or other declared dependency input in the selected source revision.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DependencyPreparationInput {
  /// Canonical repository-relative file selected by the reviewed contract.
  pub path: FactoryRepositoryPath,
  /// Exact approved dependency host. Its presence does not enable Job network access.
  pub source: NetworkHost,
}

/// Independent resource ceilings for preparation, additionally bounded by the Build.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentPreparationLimits {
  /// CPU allowance in thousandths of one core, used to bound the serial preparer's time.
  pub cpu_millis: u32,
  /// Maximum preparation data budget in memory, in bytes.
  pub memory_bytes: u64,
  /// Maximum preparation data budget for persisted inputs, in bytes.
  pub disk_bytes: u64,
  /// Maximum elapsed time in milliseconds.
  pub elapsed_millis: u64,
}

impl EnvironmentPreparationLimits {
  fn is_valid(self) -> bool {
    self.cpu_millis > 0
      && self.memory_bytes > 0
      && self.disk_bytes > 0
      && self.elapsed_millis > 0
      && FactoryResourceLimits::new(
        self.cpu_millis,
        self.memory_bytes,
        self.disk_bytes,
        0,
        self.elapsed_millis,
      )
      .is_ok()
  }

  fn fits(self, runtime: &ConfigurationRuntimePolicy) -> bool {
    self.cpu_millis <= runtime.cpu_millis
      && self.memory_bytes <= runtime.memory_bytes
      && self.disk_bytes <= runtime.writable_disk_bytes
      && self.elapsed_millis <= runtime.timeout_seconds.saturating_mul(1_000)
  }
}

/// Exact preparation and invocation selected by a reviewed Project policy.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct EnvironmentPreparationContract {
  /// Contract format, separate from the containing Project policy version.
  pub version: EnvironmentPreparationVersion,
  /// Exact ordinary Pipeline invocation this environment qualifies.
  pub execution: JobExecutionTemplate,
  /// Exact installed Factory task governing the managed invocation.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub managed_task_digest: Option<FactoryDigest>,
  /// Target platform on which the Build runs.
  pub platform: PlatformSpec,
  /// Exact base image pinned by digest.
  pub base_image: String,
  /// Immutable installed preparation adapter. Absent for a prebuilt image with no dependencies.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub adapter: Option<ImmutableReference>,
  /// Required explicit dependency set. An empty list selects the prebuilt image directly.
  pub dependency_inputs: Vec<DependencyPreparationInput>,
  /// Hosts reviewed for this preparation only.
  pub allowed_sources: BTreeSet<NetworkHost>,
  /// Upper bounds for preparation at the invocation.
  pub limits: EnvironmentPreparationLimits,
}

impl EnvironmentPreparationContract {
  fn is_valid(&self) -> bool {
    let mut paths = BTreeSet::new();
    let prebuilt = self.dependency_inputs.is_empty();
    self.execution.validate().is_ok()
      && valid_immutable_image(&self.base_image)
      && !self.base_image.chars().any(char::is_whitespace)
      && self.limits.is_valid()
      && self.dependency_inputs.len() <= MAX_PREPARATION_INPUTS
      && self.allowed_sources.len() <= MAX_PREPARATION_SOURCES
      && prebuilt == self.adapter.is_none()
      && (!prebuilt || self.allowed_sources.is_empty())
      && self
        .dependency_inputs
        .iter()
        .all(|input| paths.insert(&input.path) && self.allowed_sources.contains(&input.source))
  }
}

/// Project-local binding names for roles and checks in one immutable policy version.
#[derive(Clone, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(transparent)]
pub struct ProjectEnvironmentBindings(BTreeMap<FactoryKey, EnvironmentPreparationContract>);

impl ProjectEnvironmentBindings {
  /// Whether this policy version declares any preparation contracts.
  #[must_use]
  pub fn is_empty(&self) -> bool {
    self.0.is_empty()
  }

  /// Validates each declared dependency against the sources reviewed for its binding.
  pub fn validate(&self) -> Result<(), StoreInputError> {
    if self.0.len() > MAX_ENVIRONMENT_BINDINGS || self.0.values().any(|contract| !contract.is_valid()) {
      return Err(StoreInputError::InvalidEnvironmentBinding);
    }
    Ok(())
  }

  /// Validates this policy once and resolves the supplied Build selections in order.
  /// The caller loads this policy by the immutable version shared by the selections.
  pub fn resolve_builds<'a>(
    &self,
    selections: impl IntoIterator<Item = &'a BuildEnvironmentSelection>,
  ) -> Result<Vec<FactoryBuildEnvironment>, StoreInputError> {
    self.validate()?;
    selections
      .into_iter()
      .map(|selection| {
        Ok(FactoryBuildEnvironment {
          pin: selection.pin_validated_policy(self)?,
          pipeline: None,
          contracts: selection
            .contracts(self)
            .map(|contract| {
              let (node, _, contract) = contract?;
              Ok((node.clone(), contract.clone()))
            })
            .collect::<Result<_, StoreInputError>>()?,
        })
      })
      .collect()
  }
}

/// Reviewed environment facts for an exact Build. Only the pin is retained in a Run.
#[derive(Clone, Debug)]
pub struct FactoryBuildEnvironment {
  /// Identity of the complete reviewed selection.
  pub pin: FlowEnvironmentPin,
  /// Metadata of the immutable Pipeline version selected by a stored Build.
  pub pipeline: Option<FactoryBuildEnvironmentPipeline>,
  /// Preparation contract selected for each opted-in Pipeline node.
  pub contracts: BTreeMap<PipelineNodeId, EnvironmentPreparationContract>,
}

impl FactoryBuildEnvironment {
  /// Finds the contract only when the requested node is the entire pinned Pipeline.
  pub fn verifier_contract(&self, node: &PipelineNodeId) -> Option<&EnvironmentPreparationContract> {
    let pipeline = self.pipeline.as_ref()?;
    if !octacity_server_factory::FactoryBuildPipelineContract::matches_pipeline_node(node, pipeline.nodes.iter()) {
      return None;
    }
    self.contracts.get(node)
  }
}

/// Placement metadata read from the exact Pipeline version selected by a Build.
#[derive(Clone, Debug)]
pub struct FactoryBuildEnvironmentPipeline {
  /// Pipeline identity used for the visibility check.
  pub id: PipelineId,
  /// All nodes in the selected Pipeline version.
  pub nodes: Vec<PipelineNodeId>,
}

/// A Build Configuration's exact selections from its own Project policy version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildEnvironmentSelection {
  /// Immutable Project policy version containing every selected binding.
  pub project_policy_version: ProjectPolicyVersion,
  /// Binding name for each Pipeline node that opts into preparation.
  pub nodes: BTreeMap<PipelineNodeId, FactoryKey>,
}

impl BuildEnvironmentSelection {
  /// Exact reviewed contracts in Pipeline node order.
  pub fn contracts<'a>(
    &'a self,
    bindings: &'a ProjectEnvironmentBindings,
  ) -> impl Iterator<Item = Result<(&'a PipelineNodeId, &'a FactoryKey, &'a EnvironmentPreparationContract), StoreInputError>>
  {
    self.nodes.iter().map(|(node, name)| {
      let contract = bindings.0.get(name).ok_or(StoreInputError::InvalidEnvironmentBinding)?;
      Ok((node, name, contract))
    })
  }

  /// Exact dependency file selection for the complete ordinary Build.
  pub fn dependency_paths(
    &self,
    bindings: &ProjectEnvironmentBindings,
  ) -> Result<BTreeSet<FactoryRepositoryPath>, StoreInputError> {
    let mut paths = BTreeSet::new();
    for contract in self.contracts(bindings) {
      let (_, _, contract) = contract?;
      paths.extend(contract.dependency_inputs.iter().map(|input| input.path.clone()));
    }
    Ok(paths)
  }

  /// Pins the reviewed contract for each selected Pipeline node.
  pub fn pin(&self, bindings: &ProjectEnvironmentBindings) -> Result<FlowEnvironmentPin, StoreInputError> {
    bindings.validate()?;
    self.pin_validated_policy(bindings)
  }

  fn pin_validated_policy(&self, bindings: &ProjectEnvironmentBindings) -> Result<FlowEnvironmentPin, StoreInputError> {
    self.validate()?;
    self.pin_validated_selection(bindings)
  }

  fn pin_validated_selection(
    &self,
    bindings: &ProjectEnvironmentBindings,
  ) -> Result<FlowEnvironmentPin, StoreInputError> {
    let contracts = self
      .contracts(bindings)
      .map(|contract| {
        let (node, name, contract) = contract?;
        Ok((node, (name, contract)))
      })
      .collect::<Result<BTreeMap<_, _>, _>>()?;
    let bytes = serde_json::to_vec(&contracts).map_err(|_| StoreInputError::InvalidEnvironmentBinding)?;
    Ok(FlowEnvironmentPin {
      project_policy_version: self.project_policy_version,
      contracts_digest: FactoryDigest::content_sha256(&bytes),
    })
  }

  pub(super) fn validate(&self) -> Result<(), StoreInputError> {
    if self.nodes.is_empty() || self.nodes.len() > MAX_ENVIRONMENT_BINDINGS {
      return Err(StoreInputError::InvalidEnvironmentBinding);
    }
    Ok(())
  }
}

impl BuildConfigurationDefinition {
  /// Checks selections against the exact policy and Pipeline versions of the owning Project.
  pub fn validate_environment_bindings(
    &self,
    bindings: &ProjectEnvironmentBindings,
    pipeline: &PipelineDag,
  ) -> Result<(), StoreInputError> {
    self.qualified_environment(bindings, pipeline).map(|_| ())
  }

  /// Qualifies the reviewed policy against this Build and pins the same selection.
  pub fn qualify_environment_pin(
    &self,
    bindings: &ProjectEnvironmentBindings,
    pipeline: &PipelineDag,
  ) -> Result<Option<FlowEnvironmentPin>, StoreInputError> {
    self
      .qualified_environment(bindings, pipeline)?
      .map(|selection| selection.pin_validated_selection(bindings))
      .transpose()
  }

  fn qualified_environment(
    &self,
    bindings: &ProjectEnvironmentBindings,
    pipeline: &PipelineDag,
  ) -> Result<Option<&BuildEnvironmentSelection>, StoreInputError> {
    let Some(selection) = &self.environment else {
      return Ok(None);
    };
    selection.validate()?;
    bindings.validate()?;
    let invalid = StoreInputError::InvalidEnvironmentBinding;
    let runtime = &self.runtime;
    let target = PlatformSpec {
      os: runtime.operating_system,
      architecture: runtime.architecture,
    };
    for selected in selection.contracts(bindings) {
      let (node_id, _, contract) = selected?;
      let node = pipeline
        .nodes()
        .iter()
        .find(|node| node.id() == node_id)
        .ok_or(invalid)?;
      let execution = JobExecutionTemplate::deserialize(node.template()).map_err(|_| invalid)?;
      if contract.execution != execution
        || contract.platform != target
        || Some(&contract.base_image) != runtime.immutable_image.as_ref()
        || !contract.limits.fits(runtime)
        || (self.repository_id.is_none() && !contract.dependency_inputs.is_empty())
      {
        return Err(invalid);
      }
    }
    Ok(Some(selection))
  }
}
