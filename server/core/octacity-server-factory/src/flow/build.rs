use crate::{FactoryDigest, FactoryKey, FlowDefinitionRef, ImmutableReference};
use serde::{Deserialize, Serialize};

/// Safe, bounded reasons why verification could not produce trustworthy assertion results.
/// Carries no process output or repository-controlled error text.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandPreparationFailure {
  /// Source dependency declarations differ from the installed toolchain.
  DependencyMismatch,
  /// Source API generators differ from the installed generated contracts.
  GeneratedContractMismatch,
  /// Required installed tools are unavailable or damaged.
  ToolchainUnavailable,
  /// The verification image lacks the Octa source selected by the target Cargo lockfile.
  OctaSourceUnavailable,
  /// Cargo could not resolve, build, or run the target revision's locked offline OpenAPI exporter.
  ApiExportFailed,
  /// Preparation confirmed a source defect before verification checks could start.
  SourcePreparationRejected,
  /// Environment preparation exhausted its execution deadline.
  PreparationTimedOut,
  /// Target preparation exhausted the Job's writable workspace, not host storage.
  WorkspaceExhausted,
  /// The check failed before a trustworthy assertion result was obtained.
  CheckExecutionFailed,
  /// The sandbox or OS denied starting a subprocess (EPERM/EACCES), not a missing dependency.
  CheckProcessDenied,
  /// Executing the check exhausted its deadline.
  CheckTimedOut,
  /// Captured process output exceeded the bounded private buffer.
  CheckOutputLimitExceeded,
  /// The check reported an unavailable module; no module path or text is retained.
  CheckDependencyUnavailable,
  /// The UI check reported an unavailable browser executable.
  CheckBrowserUnavailable,
  /// The installed verifier does not implement the frozen public check plan.
  RepositoryCheckPlanMismatch,
  /// Exit 1 lacks the assertion marker or required safe failure observations.
  AssertionResultMissing,
}

impl CommandPreparationFailure {
  /// The finite report vocabulary, reused by schema publishers.
  pub const ALL: [Self; 16] = [
    Self::DependencyMismatch,
    Self::GeneratedContractMismatch,
    Self::ToolchainUnavailable,
    Self::OctaSourceUnavailable,
    Self::ApiExportFailed,
    Self::SourcePreparationRejected,
    Self::PreparationTimedOut,
    Self::WorkspaceExhausted,
    Self::CheckExecutionFailed,
    Self::CheckProcessDenied,
    Self::CheckTimedOut,
    Self::CheckOutputLimitExceeded,
    Self::CheckDependencyUnavailable,
    Self::CheckBrowserUnavailable,
    Self::RepositoryCheckPlanMismatch,
    Self::AssertionResultMissing,
  ];
}

/// One declared verification class and its bounded result, reusable in reports and gate diagnostics.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CommandClassResult {
  /// Class declared by the pinned test plan.
  pub class: FactoryKey,
  /// Deterministic result; an environment or harness failure never proves an assertion outcome.
  pub outcome: crate::DeterministicGateOutcome,
  /// Closed environment/harness cause, valid only for an indeterminate result.
  /// The serialized name is retained for existing report readers.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preparation_failure: Option<CommandPreparationFailure>,
  /// Public acceptance coordinates and numeric observations, never test text.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub assertions: Vec<AssertionFailure>,
  /// Failure of a required public suite, with the exact command from the Flow plan.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub repository_failure: Option<RepositoryCheckFailure>,
  /// Results for the frozen repository targets, including results before an interruption.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub repository_targets: Vec<RepositoryTargetResult>,
}

/// A bounded observation for one public module or test from the installed plan.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryTargetResult {
  /// Exact target name from the declared command.
  pub target: String,
  /// Verifier observation for this target alone.
  pub outcome: crate::DeterministicGateOutcome,
  /// Candidate-side failure, present only for a failed target.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub failure: Option<RepositoryCheckFailureReason>,
  /// Execution failure, present only for an indeterminate target.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preparation_failure: Option<CommandPreparationFailure>,
}

/// Closed suite result without output, paths from a traceback or code snippets.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryCheckFailure {
  /// The installed command as declared by the frozen plan.
  pub argv: Vec<String>,
  /// Why the suite did not produce a passing result.
  pub reason: RepositoryCheckFailureReason,
}

/// Actionable public-suite outcomes produced by the installed test driver.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum RepositoryCheckFailureReason {
  /// A test reported a failure or error.
  TestsFailed,
  /// At least one requested suite could not be loaded from the candidate.
  TestLoadFailed,
  /// The suite was empty or all collected tests were skipped.
  NoTestsExecuted,
  /// Candidate execution ended before the suite returned a result.
  TestExecutionIncomplete,
}

/// Maximum independent failed observations retained for one test class.
pub const MAX_ASSERTIONS_PER_CLASS: usize = 32;
/// Exact signed integers shared by JSON/JavaScript and Rust report readers.
pub const MAX_ASSERTION_INTEGER: i64 = 9_007_199_254_740_991;

/// Closed numeric comparison, independent of protected test expressions.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AssertionComparison {
  /// The observed number must equal the expected number; Boolean checks use 1/0.
  Equal,
  /// The observed number must exceed the expected threshold.
  Greater,
  /// The observed number must not exceed the expected threshold.
  LessOrEqual,
}

/// Failed assertion linked to a line of the original public acceptance document.
/// No free text, test identity, path, expression or source is allowed.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct AssertionFailure {
  /// One-based line in the immutable Work acceptance text.
  pub acceptance_line: u16,
  /// Predicate that the observed number failed.
  pub comparison: AssertionComparison,
  /// Expected number or threshold.
  pub expected: i64,
  /// Measured number; it cannot contain a private string or code snippet.
  pub actual: i64,
}
impl CommandClassResult {
  /// Rejects contradictory outcomes, unbounded feedback and nonfailed comparisons.
  pub fn diagnostics_are_valid(&self) -> bool {
    (self.preparation_failure.is_none() || self.outcome == crate::DeterministicGateOutcome::Indeterminate)
      && (self.repository_failure.is_none()
        || (self.outcome == crate::DeterministicGateOutcome::Failed && self.assertions.is_empty()))
      && self.assertions.len() <= MAX_ASSERTIONS_PER_CLASS
      && (self.assertions.is_empty() || self.outcome == crate::DeterministicGateOutcome::Failed)
      && self.assertions.iter().all(|item| {
        item.acceptance_line > 0
          && (-MAX_ASSERTION_INTEGER..=MAX_ASSERTION_INTEGER).contains(&item.expected)
          && (-MAX_ASSERTION_INTEGER..=MAX_ASSERTION_INTEGER).contains(&item.actual)
          && !match item.comparison {
            AssertionComparison::Equal => item.actual == item.expected,
            AssertionComparison::Greater => item.actual > item.expected,
            AssertionComparison::LessOrEqual => item.actual <= item.expected,
          }
      })
  }
}

/// Immutable execution selection embedded in a node before its definition is hashed.
///
/// Definition and node identities are supplied by the containing declaration,
/// avoiding a circular content reference. Only the configured observation outcome
/// may be emitted; semantic routing belongs to later deterministic nodes.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowBuildBinding {
  /// Installation-owned logical requirement; concrete dependencies are frozen at Run admission.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub execution_contract: Option<crate::FactoryExecutionContractRef>,
  /// Installed step-mode execution permissions used for profile compatibility.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub execution_permissions: Option<Box<crate::FactoryPermissionSet>>,
  /// Exact selected harness or deterministic tool.
  pub tool: ImmutableReference,
  /// Optional independent verifier for the primary retained output.
  /// Absence uses the executed tool; this selection grants no execution authority.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub result_tool: Option<ImmutableReference>,
  /// Optional disjoint directory scope, frozen as signed capture and source write paths.
  /// Selection narrows source authority; absence retains the ordinary mount ceiling.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub capture_write_paths: Option<Vec<crate::FactoryRepositoryPath>>,
  /// Optional immutable public-deliverable contract enforced by trusted capture.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub capture_deliverables: Option<crate::CandidateDeliverableBinding>,
  /// Exact runner plugin.
  pub plugin: ImmutableReference,
  /// Exact model or command configuration.
  pub model_or_tool: ImmutableReference,
  /// Exact task/prompt contract.
  pub task_digest: FactoryDigest,
  /// Ordinary Build configuration that materializes the Job DAG.
  pub build_configuration: crate::BuildConfigurationRef,
  /// Declared logical output containing schema-validated observations.
  pub result_output: FactoryKey,
  /// Publication category of the exact JSON output selected for this result.
  pub result_output_kind: crate::EvidenceOutputKind,
  /// Finite observation outcome selected by the operator, never by provider JSON.
  pub result_outcome: FactoryKey,
  /// Additional exact outputs independently checked by their configured tools.
  #[serde(default)]
  pub evidence: Vec<crate::EvidenceRequirement>,
}

impl FlowBuildBinding {
  /// Projects a logical executor's coordinates and matching additional output tools.
  /// Admission retains a separately declared verifier when native output facts require it.
  /// An explicit primary verifier and every other published selection stay exact.
  pub fn with_execution_implementation(
    &self,
    build: crate::BuildConfigurationRef,
    tool: ImmutableReference,
  ) -> Result<Self, crate::FactoryError> {
    if self.execution_contract.is_none()
      || self.build_configuration.project_id() != build.project_id()
      || self.tool.identity() != tool.identity()
    {
      return Err(crate::FactoryError::InvalidConfiguration {
        field: "execution implementation",
      });
    }
    let mut selected = self.clone();
    selected.build_configuration = build;
    for evidence in &mut selected.evidence {
      if evidence.tool() == &self.tool {
        *evidence = crate::EvidenceRequirement::new(
          evidence.kind().clone(),
          evidence.output_kind(),
          evidence.schema().clone(),
          tool.clone(),
          evidence.plugin().clone(),
        );
      }
    }
    selected.tool = tool;
    Ok(selected)
  }

  pub(crate) fn accepts_execution(&self, resolved: &Self) -> bool {
    if self.execution_contract.is_none() {
      return self == resolved;
    }
    let Ok(mut expected) =
      self.with_execution_implementation(resolved.build_configuration.clone(), resolved.tool.clone())
    else {
      return false;
    };
    // A port can retain its exact independent verifier or follow its owning
    // executor. Admission checks the choice against the installed native outputs.
    for ((expected, original), actual) in expected.evidence.iter_mut().zip(&self.evidence).zip(&resolved.evidence) {
      if actual == original {
        *expected = original.clone();
      }
    }
    expected.task_digest = resolved.task_digest;
    expected == *resolved
  }
  /// Returns the exact tool whose verified output can supply this node result.
  #[must_use]
  pub fn result_tool(&self) -> &ImmutableReference {
    self.result_tool.as_ref().unwrap_or(&self.tool)
  }
  /// Matches the installed primary result and the complete set of other outputs.
  pub fn matches_outputs(&self, schema: &ImmutableReference, outputs: &[crate::EvidenceRequirement]) -> bool {
    outputs.len() == self.evidence.len() + 1
      && outputs.iter().any(|output| {
        output.kind() == &self.result_output
          && output.schema() == schema
          && output.output_kind() == self.result_output_kind
          && output.tool() == self.result_tool()
          && output.plugin() == &self.plugin
      })
      && self.evidence.iter().all(|expected| outputs.contains(expected))
  }
  pub(super) fn validate_node(&self, node: &crate::FlowNodeDefinition) -> Result<(), crate::FactoryError> {
    if !matches!(
      node.kind(),
      crate::FlowNodeKind::BuildCommand | crate::FlowNodeKind::Reasoning
    ) && !(node.kind() == crate::FlowNodeKind::TrustedAction
      && node.action().is_some_and(|action| action.plugin() == &self.tool))
      || node.input_schema().is_none()
      || node.outcome(&self.result_outcome).is_none()
      || self
        .capture_write_paths
        .as_ref()
        .is_some_and(|paths| !valid_capture_paths(paths))
      || self.evidence.len() >= crate::MAX_FLOW_SCHEMA_ENTRIES
      || self
        .evidence
        .iter()
        .any(|requirement| requirement.kind() == &self.result_output)
      || self
        .evidence
        .iter()
        .map(|requirement| requirement.kind())
        .collect::<std::collections::BTreeSet<_>>()
        .len()
        != self.evidence.len()
    {
      return Err(crate::FactoryError::InvalidConfiguration {
        field: "Flow Build binding",
      });
    }
    Ok(())
  }
}

/// Exact tool/model/task selection for one externally executed Flow node.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowBuildProfile {
  /// Exact definition containing the node.
  pub definition: FlowDefinitionRef,
  /// Stable node key in that definition.
  pub node: FactoryKey,
  /// Exact selected harness or deterministic tool.
  pub tool: ImmutableReference,
  /// Optional independent verifier for the primary retained output.
  /// Absence uses the executed tool; this selection grants no execution authority.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub result_tool: Option<ImmutableReference>,
  /// Optional disjoint directory scope, frozen as signed capture and source write paths.
  /// Selection narrows source authority; absence retains the ordinary mount ceiling.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub capture_write_paths: Option<Vec<crate::FactoryRepositoryPath>>,
  /// Frozen public repository deliverable parameters for this exact execution.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub capture_deliverables: Option<crate::CandidateDeliverableBinding>,
  /// Exact runner plugin.
  pub plugin: ImmutableReference,
  /// Exact model or command configuration.
  pub model_or_tool: ImmutableReference,
  /// Exact task/prompt contract.
  pub task_digest: FactoryDigest,
  /// Exact ordinary Build configuration that materializes this node's Job DAG.
  pub build_configuration: crate::BuildConfigurationRef,
  /// Declared logical output containing typed, non-authoritative observations.
  pub result_output: FactoryKey,
  /// Publication category of the exact JSON output selected for this result.
  pub result_output_kind: crate::EvidenceOutputKind,
}

impl FlowBuildProfile {
  pub(super) fn from_binding(definition: FlowDefinitionRef, node: FactoryKey, binding: &FlowBuildBinding) -> Self {
    Self {
      definition,
      node,
      tool: binding.tool.clone(),
      result_tool: binding.result_tool.clone(),
      capture_write_paths: binding.capture_write_paths.clone(),
      capture_deliverables: binding.capture_deliverables.clone(),
      plugin: binding.plugin.clone(),
      model_or_tool: binding.model_or_tool.clone(),
      task_digest: binding.task_digest,
      build_configuration: binding.build_configuration.clone(),
      result_output: binding.result_output.clone(),
      result_output_kind: binding.result_output_kind,
    }
  }
  /// Checks the physical execution against the Run's retained resolution, without catalog lookup.
  pub fn admitted_binding<'a>(
    &self,
    admitted: &'a crate::AdmittedFlow,
  ) -> Result<&'a FlowBuildBinding, crate::FactoryError> {
    let invalid = || crate::FactoryError::InvalidConfiguration {
      field: "Flow Build profile",
    };
    let definition = admitted.closure().definition(self.definition).ok_or_else(invalid)?;
    let node = definition.node(&self.node).ok_or_else(invalid)?;
    node
      .build_bindings()
      .filter(|binding| binding.execution_contract.is_none())
      .chain(
        admitted
          .execution_bindings()
          .iter()
          .filter(|pin| pin.definition == self.definition && pin.node == self.node)
          .map(|pin| &pin.binding),
      )
      .find(|binding| *self == Self::from_binding(definition.reference(), node.key().clone(), binding))
      .ok_or_else(invalid)
  }

  /// Returns the frozen verifier, independently of the executed harness.
  #[must_use]
  pub fn result_tool(&self) -> &ImmutableReference {
    self.result_tool.as_ref().unwrap_or(&self.tool)
  }
}

pub(super) fn valid_capture_paths(paths: &[crate::FactoryRepositoryPath]) -> bool {
  !paths.is_empty()
    && paths.len() <= crate::MAX_PERMISSION_ENTRIES_PER_CATEGORY
    && paths.windows(2).all(|pair| pair[0] < pair[1])
    && !paths
      .iter()
      .enumerate()
      .any(|(index, path)| paths.iter().take(index).any(|parent| path.is_within(parent)))
}
