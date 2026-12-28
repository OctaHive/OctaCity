//! Installation-owned ordinary Pipeline shape, shared with native materialization.
use crate::{BuildConfigurationRef, FlowBuildBinding, ImmutableReference};
use octacity_server_domain::PipelineNodeId;
/// Exact native compiler selection. Static commands also pin their compiled task;
/// Role/Profile compilers derive a task later from the selected immutable profile.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryBuildPipelineSelection {
  /// Ordinary immutable Build configuration.
  pub build_configuration: BuildConfigurationRef,
  /// Native executable.
  pub tool: ImmutableReference,
  /// Exact plugin protocol.
  pub plugin: ImmutableReference,
  /// Exact model or command policy.
  pub model_or_tool: ImmutableReference,
  /// Native static task; absent for profile-derived compilation.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub task_digest: Option<crate::FactoryDigest>,
}
impl FactoryBuildPipelineSelection {
  /// Compares the immutable toolchain portion without interpreting display names.
  pub fn matches_toolchain(&self, native: &FactoryBuildPipelineContract) -> bool {
    (&self.build_configuration, &self.tool, &self.plugin, &self.model_or_tool) == native.toolchain_selection()
  }
  /// Full exact identity, including a static command's compiled task.
  pub fn matches(&self, native: &FactoryBuildPipelineContract) -> bool {
    self.matches_toolchain(native) && self.task_digest == native.command_digest()
  }
}
/// Exact single-job contract declared by an installed Build compiler, never a client grant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryBuildPipelineContract {
  /// Optional logical installed interface. Absence retains an exact ordinary Build selection.
  pub execution_contract: Option<crate::FactoryExecutionContract>,
  /// Immutable ordinary Build selection.
  pub build_configuration: BuildConfigurationRef,
  /// Exact selected compiler/executable capability.
  pub tool: ImmutableReference,
  /// Exact task plugin.
  pub plugin: ImmutableReference,
  /// Exact installed model or command configuration.
  pub model_or_tool: ImmutableReference,
  /// Sole ordinary Job accepted by this compiler.
  pub pipeline_node: PipelineNodeId,
  /// Optional exact compiler facts projected from the same native installation.
  pub compilation: Option<FactoryBuildCompilationContract>,
  /// Exact static command outputs and request ceiling, without invocation arguments.
  pub command: Option<FactoryBuildCommandContract>,
  /// Installation-owned qualification for protected test inputs and outputs.
  pub protected_tests: Option<FactoryProtectedTestBuildContract>,
}
/// Exact protected-test role declared by a qualified native Build installation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FactoryProtectedTestBuildContract {
  /// Freezes selected verification files alongside the generated inventory.
  Author {
    /// Public handoff output of this installed author.
    result_output: crate::FactoryKey,
    /// Exact private inventory output.
    inventory: crate::EvidenceRequirement,
    /// Exact class names reserved by this installed author's coverage policy.
    classes: Vec<crate::FactoryKey>,
  },
  /// Verifies an inventory produced by the exact author configuration.
  Verifier {
    /// Installed author model or command identity.
    author_profile: ImmutableReference,
    /// Exact private inventory to consume.
    inventory: crate::EvidenceRequirement,
    /// Whether the installed command can run supplemental checks.
    accepts_supplement: bool,
  },
}
/// Safe native command compiler facts available for ordinary authoring.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryBuildCommandContract {
  /// Digest of the installed invocation.
  pub task_digest: crate::FactoryDigest,
  /// Exact Octafile task selection, qualified against Project environments.
  pub tasks: Vec<String>,
  /// The installed verifier needs a reviewed Project environment even without a check plan.
  pub requires_project_environment: bool,
  /// Reviewed Project checks exposed by the exact installed verifier.
  pub project_verification: Option<FactoryProjectVerification>,
  /// Configured outputs; selecting one leaves the others as required evidence.
  pub outputs: Vec<crate::EvidenceRequirement>,
  /// Canonical observation report shape where the command owns it.
  pub observation_schema: Option<crate::FlowDataSchema>,
  /// Reviewed installation ceiling. Selecting a command does not grant it.
  pub permissions: crate::FactoryPermissionSet,
  /// Local backend time ceiling, independent of the logical Project contract.
  pub local_elapsed_limit_millis: Option<u64>,
}
/// Trusted installation facts for the two invocations of a check plan.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryProjectVerification {
  /// Baseline commands observe the base before implementation.
  pub baseline: bool,
  /// Fingerprint of the isolated runner and normalized execution settings shared by both modes.
  pub execution: crate::FactoryDigest,
  /// Approved command arguments in execution order.
  pub checks: serde_json::Value,
  /// The installed report satisfies current authoring rules. Published Flows
  /// keep the original report contract and exact invocation.
  pub supports_current_report: bool,
}

impl FactoryProjectVerification {
  /// Same qualified plan, runner and placement for both installed command modes.
  /// Shared with the offline installer. The role and report schema may differ.
  pub fn pair_key(
    &self,
    build: &BuildConfigurationRef,
    node: &PipelineNodeId,
    plugin: &ImmutableReference,
    author: Option<&ImmutableReference>,
  ) -> Option<crate::FactoryDigest> {
    let bytes = serde_json::to_vec(&(build, node, plugin, author, self.execution, &self.checks)).ok()?;
    Some(crate::FactoryDigest::content_sha256(&bytes))
  }
}

impl FactoryBuildPipelineContract {
  /// Key used wherever a Project verifier pair is selected.
  pub fn project_verifier_pair_key(&self) -> Option<crate::FactoryDigest> {
    let author = match &self.protected_tests {
      Some(FactoryProtectedTestBuildContract::Verifier { author_profile, .. }) => Some(author_profile),
      _ => None,
    };
    self.command.as_ref()?.project_verification.as_ref()?.pair_key(
      &self.build_configuration,
      &self.pipeline_node,
      &self.plugin,
      author,
    )
  }
}

impl FactoryBuildCommandContract {
  /// Shortest installed time allowance that a fresh admission can freeze.
  pub fn elapsed_limit_millis(&self) -> u64 {
    let project = self.permissions.resources().elapsed_millis();
    self
      .local_elapsed_limit_millis
      .map_or(project, |local| local.min(project))
  }

  /// A command with an observation contract must use its verified report as the primary output.
  pub fn accepts_primary_output(
    observation_schema: Option<&ImmutableReference>,
    kind: crate::EvidenceOutputKind,
    schema: &ImmutableReference,
  ) -> bool {
    observation_schema.is_none_or(|report| kind == crate::EvidenceOutputKind::Report && schema == report)
  }

  /// Checks the immutable invocation and output contract used by a command step.
  pub fn matches_binding(&self, binding: &FlowBuildBinding, schema: &ImmutableReference) -> bool {
    binding.task_digest == self.task_digest
      && Self::accepts_primary_output(
        self.observation_schema.as_ref().map(crate::FlowDataSchema::reference),
        binding.result_output_kind,
        schema,
      )
      && binding.matches_outputs(schema, &self.outputs)
  }
}
impl FactoryBuildPipelineContract {
  /// Native prerequisites are checked against the caller for publication and fresh admission.
  pub fn missing_node_prerequisite(&self, node: &crate::FlowNodeDefinition) -> Option<&'static str> {
    let compiler = self.compilation.as_ref()?;
    if compiler.requires_task_context && !node.context_binding().is_some_and(|binding| binding.guarantees_task()) {
      Some("/context_binding/work_task")
    } else if node.scoped_validation_runner().is_some() && !compiler.scoped_validation {
      Some("/scoped_validation_runner")
    } else {
      None
    }
  }

  pub(crate) fn matches_execution_contract(&self) -> bool {
    let Some(contract) = &self.execution_contract else {
      return true;
    };
    let expected = contract.definition();
    let implements_output = |outputs: &[crate::EvidenceRequirement], output: &crate::EvidenceRequirement| {
      outputs.contains(output)
        || (output.tool().identity() == self.tool.identity()
          && outputs.contains(&crate::EvidenceRequirement::new(
            output.kind().clone(),
            output.output_kind(),
            output.schema().clone(),
            self.tool.clone(),
            output.plugin().clone(),
          )))
    };
    let same_outputs = |outputs: &[crate::EvidenceRequirement]| {
      outputs.len() == expected.outputs.len()
        && expected.outputs.iter().all(|output| implements_output(outputs, output))
    };
    match (&self.command, &self.compilation) {
      (Some(command), None) => {
        expected
          .permissions
          .accepts_execution_permissions(&command.permissions, &self.tool)
          && same_outputs(&command.outputs)
          && expected.outputs.iter().any(|output| {
            FactoryBuildCommandContract::accepts_primary_output(
              command
                .observation_schema
                .as_ref()
                .map(crate::FlowDataSchema::reference),
              output.output_kind(),
              output.schema(),
            )
          })
      }
      (None, Some(compiler)) => {
        let Some(primary) = expected
          .outputs
          .iter()
          .find(|output| output.kind() == &compiler.result_output)
        else {
          return false;
        };
        compiler.permissions.as_ref().is_some_and(|permissions| {
          expected
            .permissions
            .accepts_execution_permissions(permissions, &self.tool)
        }) && primary.output_kind() == compiler.result_output_kind
          && compiler.mcp_result_tool.as_ref().map_or_else(
            || primary.tool().identity() == self.tool.identity(),
            |verifier| primary.tool() == verifier,
          )
          && primary.plugin() == &self.plugin
          && expected.outputs.len() == compiler.evidence.len() + 1
          && expected
            .outputs
            .iter()
            .filter(|output| output.kind() != &compiler.result_output)
            .all(|output| implements_output(&compiler.evidence, output))
      }
      _ => false,
    }
  }

  /// Older command compilers declare a fixed primary output without a Role/Profile.
  pub fn legacy_command(&self) -> Option<&FactoryBuildCompilationContract> {
    self.compilation.as_ref().filter(|compiler| !compiler.role_profiles)
  }

  /// Checks that this installed Build can execute the configured command and produce its result.
  pub fn matches_command(&self, binding: &FlowBuildBinding, schema: &ImmutableReference) -> bool {
    if let Some(command) = &self.command {
      command.matches_binding(binding, schema)
    } else {
      self.legacy_command().is_some_and(|compiler| {
        binding.task_digest == compiler.task_digest
          && binding.result_output == compiler.result_output
          && binding.result_output_kind == compiler.result_output_kind
          && binding.result_tool() == &self.tool
          && binding.evidence.is_empty()
      })
    }
  }

  /// Matches a frozen selection without depending on logical Flow node names.
  pub fn matches_binding(&self, binding: &FlowBuildBinding) -> bool {
    self.matches_toolchain(binding) && self.command_digest().is_none_or(|digest| digest == binding.task_digest)
  }

  pub(crate) fn matches_toolchain(&self, binding: &FlowBuildBinding) -> bool {
    self.toolchain_selection()
      == (
        &binding.build_configuration,
        &binding.tool,
        &binding.plugin,
        &binding.model_or_tool,
      )
  }
  /// Whether another declaration would compete for this exact Build selection.
  pub(crate) fn shares_selection(&self, other: &Self) -> bool {
    self.toolchain_selection() == other.toolchain_selection()
      && self
        .command_digest()
        .zip(other.command_digest())
        .is_none_or(|(left, right)| left == right)
  }

  fn command_digest(&self) -> Option<crate::FactoryDigest> {
    self
      .command
      .as_ref()
      .map(|command| command.task_digest)
      .or_else(|| self.legacy_command().map(|compiler| compiler.task_digest))
  }
  /// Derives the complete native selection at its existing compiler owner.
  pub fn selection(&self) -> FactoryBuildPipelineSelection {
    FactoryBuildPipelineSelection {
      build_configuration: self.build_configuration.clone(),
      tool: self.tool.clone(),
      plugin: self.plugin.clone(),
      model_or_tool: self.model_or_tool.clone(),
      task_digest: self.command_digest(),
    }
  }
  fn toolchain_selection(
    &self,
  ) -> (
    &BuildConfigurationRef,
    &ImmutableReference,
    &ImmutableReference,
    &ImmutableReference,
  ) {
    (&self.build_configuration, &self.tool, &self.plugin, &self.model_or_tool)
  }
  /// Pure shape check used before metadata readiness and before actual materialization.
  pub fn matches_nodes<'a>(&self, nodes: impl Iterator<Item = &'a PipelineNodeId>) -> bool {
    Self::matches_pipeline_node(&self.pipeline_node, nodes)
  }

  /// Requires the pinned node to be the entire Pipeline for a Factory command.
  pub fn matches_pipeline_node<'a>(
    expected: &PipelineNodeId,
    mut nodes: impl Iterator<Item = &'a PipelineNodeId>,
  ) -> bool {
    nodes.next() == Some(expected) && nodes.next().is_none()
  }
}

/// Safe compiler-owned selections; a preset supplies its own logical result outcome.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryBuildCompilationContract {
  /// Installed request of this execution mode; never a grant to an unrelated step.
  pub permissions: Option<crate::FactoryPermissionSet>,
  /// This installed compiler can expose the lease-bound validation tool to its caller.
  pub scoped_validation: bool,
  /// Existing native task identity before an optional exact Role/Profile binding.
  pub task_digest: crate::FactoryDigest,
  /// Whether the native compiler binds this task to an exact Role/Profile reference.
  pub role_profiles: bool,
  /// Whether compilation requires an explicit, unconditional Task Context input.
  pub requires_task_context: bool,
  /// Primary output accepted by the installed native compiler.
  pub result_output: crate::FactoryKey,
  /// Existing publication category of the primary output.
  pub result_output_kind: crate::EvidenceOutputKind,
  /// Existing verifier required for captured MCP observations selected by a Profile.
  pub mcp_result_tool: Option<ImmutableReference>,
  /// Exact installed trusted capture scope, selected with a writable Coding profile.
  /// This metadata grants no source access independently of the step permissions.
  pub capture_write_paths: Option<Vec<crate::FactoryRepositoryPath>>,
  /// Optional commit style required by the exact installed capture compiler.
  pub capture_commit_style: Option<octacity_protocol::ChangeSetCommitStyleV3>,
  /// Additional outputs required by this native compiler.
  pub evidence: Vec<crate::EvidenceRequirement>,
}
