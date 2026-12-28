use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{
  BudgetLimit, FactoryDigest, FactoryError, FactoryFlowEdge, FactoryKey, FactoryPermissionSet, FlowAdmissionLimits,
  FlowContextProjection, FlowDataProjection, FlowDefinitionId, FlowDefinitionVersion, FlowExecutionPolicy,
  FlowNodeKind, FlowOutcomeDefinition, FlowTerminalDefinition, FlowTransition, ImmutableReference,
  analyze_factory_flow_graph,
};

/// Maximum nodes stored in one immutable Flow Definition.
pub const MAX_FLOW_DEFINITION_NODES: usize = 256;
/// Maximum control transitions stored in one immutable Flow Definition.
pub const MAX_FLOW_DEFINITION_EDGES: usize = 1_024;
/// Maximum immutable definitions pinned by one admitted root closure.
pub const MAX_FLOW_DEFINITION_CLOSURE: usize = 64;

/// Exact immutable identity of one Flow Definition version.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowDefinitionRef {
  id: FlowDefinitionId,
  version: FlowDefinitionVersion,
  digest: FactoryDigest,
}

impl FlowDefinitionRef {
  /// Constructs an exact content-bound definition reference.
  #[must_use]
  pub const fn new(id: FlowDefinitionId, version: FlowDefinitionVersion, digest: FactoryDigest) -> Self {
    Self { id, version, digest }
  }

  /// Returns the stable definition identity.
  #[must_use]
  pub const fn id(self) -> FlowDefinitionId {
    self.id
  }
  /// Returns the immutable definition version.
  #[must_use]
  pub const fn version(self) -> FlowDefinitionVersion {
    self.version
  }
  /// Returns the canonical content digest.
  #[must_use]
  pub const fn digest(self) -> FactoryDigest {
    self.digest
  }
}

/// Caller-owned fields for one immutable Flow node declaration.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlowNodeDefinitionInput {
  /// Stable node key within the definition.
  pub key: FactoryKey,
  /// Closed provider-neutral primitive kind.
  pub kind: FlowNodeKind,
  /// Exact input schema, or `None` for a control-only node.
  pub input_schema: Option<ImmutableReference>,
  /// Finite typed outcomes the node may publish.
  pub outcomes: Vec<FlowOutcomeDefinition>,
  /// Hard budget enclosing one attempt.
  pub budget: BudgetLimit,
  /// Permission ceiling applied to this node.
  pub permissions: FactoryPermissionSet,
  /// Whether admission requires this node to be reachable.
  pub required: bool,
  /// Exact nested definition for `subflow_call`.
  pub subflow: Option<FlowDefinitionRef>,
}

/// One immutable node declaration from the closed Factory primitive set.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowNodeDefinition {
  key: FactoryKey,
  kind: FlowNodeKind,
  input_schema: Option<ImmutableReference>,
  outcomes: Vec<FlowOutcomeDefinition>,
  budget: BudgetLimit,
  permissions: FactoryPermissionSet,
  required: bool,
  subflow: Option<FlowDefinitionRef>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  task: Option<crate::FactoryInstructions>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  protected_verification: Option<crate::FactoryArtifactReference>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  scoped_validation_runner: Option<FactoryKey>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  code: Option<super::FlowCodeBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  action: Option<crate::FlowActionBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  phase_pool: Option<FactoryKey>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  gate: Option<crate::FlowGateBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  operator_requests: Option<crate::FlowHumanGateBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  input_binding: Option<crate::FlowInputBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  context_binding: Option<crate::FlowContextBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  build: Option<crate::FlowBuildBinding>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  requires_project_environment: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  profile_selection: Option<crate::FlowProfileSelectionBinding>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  accepted_work_outcomes: Vec<FactoryKey>,
  #[serde(default)]
  max_execution_retries: u16,
}

#[derive(Deserialize)]
#[serde(remote = "FlowNodeDefinition", deny_unknown_fields)]
struct FlowNodeDefinitionWire {
  key: FactoryKey,
  kind: FlowNodeKind,
  input_schema: Option<ImmutableReference>,
  outcomes: Vec<FlowOutcomeDefinition>,
  budget: BudgetLimit,
  permissions: FactoryPermissionSet,
  required: bool,
  subflow: Option<FlowDefinitionRef>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  task: Option<crate::FactoryInstructions>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  protected_verification: Option<crate::FactoryArtifactReference>,
  #[serde(default)]
  scoped_validation_runner: Option<FactoryKey>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  code: Option<super::FlowCodeBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  action: Option<crate::FlowActionBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  phase_pool: Option<FactoryKey>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  gate: Option<crate::FlowGateBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  operator_requests: Option<crate::FlowHumanGateBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  input_binding: Option<crate::FlowInputBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  context_binding: Option<crate::FlowContextBinding>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  build: Option<crate::FlowBuildBinding>,
  #[serde(default)]
  requires_project_environment: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  profile_selection: Option<crate::FlowProfileSelectionBinding>,
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  accepted_work_outcomes: Vec<FactoryKey>,
  #[serde(default)]
  max_execution_retries: u16,
}

impl<'de> Deserialize<'de> for FlowNodeDefinition {
  fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
    let mut node = FlowNodeDefinitionWire::deserialize(deserializer)?;
    node.outcomes.sort_by(|left, right| left.key().cmp(right.key()));
    node.validate_declaration().map_err(serde::de::Error::custom)?;
    Ok(node)
  }
}

impl FlowNodeDefinition {
  fn validate_declaration(&self) -> Result<(), FactoryError> {
    if self.requires_project_environment && self.kind != FlowNodeKind::BuildCommand {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow Project environment requirement",
      });
    }
    if self.scoped_validation_runner.is_some() && self.kind != FlowNodeKind::Reasoning {
      return Err(invalid_scoped_validation_runner());
    }
    if self.protected_verification.as_ref().is_some_and(|reference| {
      self.kind != FlowNodeKind::Reasoning || reference.encoded_size() > crate::MAX_PROTECTED_VERIFICATION_BYTES
    }) {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow protected verification",
      });
    }
    if let Some(task) = &self.task {
      task.validate()?;
      if !matches!(self.kind, FlowNodeKind::Reasoning | FlowNodeKind::HumanGate) || task.entries().is_empty() {
        return Err(FactoryError::InvalidConfiguration {
          field: "Flow step task",
        });
      }
    }
    if let Some(binding) = &self.profile_selection {
      binding.validate_node(self)?;
    }
    if let Some(binding) = &self.operator_requests {
      binding.validate_node(self)?;
    }
    if self.outcomes.is_empty() || self.outcomes.windows(2).any(|pair| pair[0].key() == pair[1].key()) {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow node outcomes",
      });
    }
    if (self.kind == FlowNodeKind::SubflowCall) != self.subflow.is_some() {
      return Err(FactoryError::InvalidReference {
        relationship: "subflow definition",
      });
    }
    Ok(())
  }
  /// Constructs a bounded typed primitive or exact subflow-call node.
  pub fn new(mut input: FlowNodeDefinitionInput) -> Result<Self, FactoryError> {
    input.outcomes.sort_by(|left, right| left.key().cmp(right.key()));
    let node = Self {
      key: input.key,
      kind: input.kind,
      input_schema: input.input_schema,
      outcomes: input.outcomes,
      budget: input.budget,
      permissions: input.permissions,
      required: input.required,
      subflow: input.subflow,
      task: None,
      protected_verification: None,
      scoped_validation_runner: None,
      code: None,
      action: None,
      phase_pool: None,
      gate: None,
      operator_requests: None,
      input_binding: None,
      context_binding: None,
      build: None,
      requires_project_environment: false,
      profile_selection: None,
      accepted_work_outcomes: vec![],
      max_execution_retries: 0,
    };
    node.validate_declaration()?;
    Ok(node)
  }

  /// Sets an operator-reviewed assignment, separately from reusable agent settings and Work data.
  /// Its canonical identity belongs to this immutable Flow version.
  pub fn with_task(mut self, task: crate::FactoryInstructions) -> Result<Self, FactoryError> {
    self.task = Some(task);
    self.validate_declaration()?;
    Ok(self)
  }
  /// Reviewed assignment for an agent or human; absent on retained legacy nodes.
  #[must_use]
  pub const fn task(&self) -> Option<&crate::FactoryInstructions> {
    self.task.as_ref()
  }
  /// Attaches the immutable Project verification publication to a reasoning step.
  pub fn with_protected_verification(
    mut self,
    reference: crate::FactoryArtifactReference,
  ) -> Result<Self, FactoryError> {
    self.protected_verification = Some(reference);
    self.validate_declaration()?;
    Ok(self)
  }
  /// This selection is private to test preparation and is never an ordinary Context entry.
  pub const fn protected_verification(&self) -> Option<&crate::FactoryArtifactReference> {
    self.protected_verification.as_ref()
  }
  /// Pins the runner this reasoning step may invoke within its current Flow and cycle.
  pub fn with_scoped_validation_runner(mut self, runner: FactoryKey) -> Result<Self, FactoryError> {
    self.scoped_validation_runner = Some(runner);
    self.validate_declaration()?;
    Ok(self)
  }

  /// Exact runner node in the same immutable definition.
  pub const fn scoped_validation_runner(&self) -> Option<&FactoryKey> {
    self.scoped_validation_runner.as_ref()
  }
  /// Permits bounded, explicitly confirmed retries after technical failure.
  /// Each retry owns a new attempt; observing an existing operation is not a retry.
  pub fn with_execution_retries(mut self, maximum: u16) -> Result<Self, FactoryError> {
    self.max_execution_retries = maximum;
    self.validate_execution_retries()?;
    Ok(self)
  }
  /// Additional executions permitted after an independently retained failure.
  #[must_use]
  pub const fn max_execution_retries(&self) -> u16 {
    self.max_execution_retries
  }
  fn validate_execution_retries(&self) -> Result<(), FactoryError> {
    if u32::from(self.max_execution_retries) >= crate::MAX_FACTORY_ATTEMPTS
      || (self.max_execution_retries != 0
        && !matches!(
          self.kind,
          FlowNodeKind::BuildCommand
            | FlowNodeKind::Reasoning
            | FlowNodeKind::DecisionSignal
            | FlowNodeKind::TrustedAction
        ))
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "Node execution retry bound",
      });
    }
    Ok(())
  }

  /// Declares finite deterministic outcomes that freeze the admitted Work contract.
  /// The record and its complete input ancestry remain in the common journal.
  pub fn with_accepted_work_outcomes(mut self, mut outcomes: Vec<FactoryKey>) -> Result<Self, FactoryError> {
    outcomes.sort();
    self.accepted_work_outcomes = outcomes;
    self.validate_work_acceptance()?;
    Ok(self)
  }
  /// Returns the configured accepting outcomes; logical node names are irrelevant.
  #[must_use]
  pub fn accepted_work_outcomes(&self) -> &[FactoryKey] {
    &self.accepted_work_outcomes
  }
  fn validate_work_acceptance(&self) -> Result<(), FactoryError> {
    if !self.accepted_work_outcomes.is_empty()
      && (self.kind != FlowNodeKind::DeterministicGate
        || super::predicate::configured_program(self)?.is_none()
        || self.accepted_work_outcomes.len() > self.outcomes.len()
        || self.accepted_work_outcomes.windows(2).any(|pair| pair[0] >= pair[1])
        || self
          .accepted_work_outcomes
          .iter()
          .any(|key| self.outcome(key).is_none()))
    {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow Work acceptance outcomes",
      });
    }
    Ok(())
  }

  /// Freezes one ordinary Build profile inside this exact node declaration.
  pub fn with_build(mut self, binding: crate::FlowBuildBinding) -> Result<Self, FactoryError> {
    binding.validate_node(&self)?;
    self.build = Some(binding);
    self.validate_declaration()?;
    Ok(self)
  }
  /// Returns the exact profile independent of logical stage naming.
  #[must_use]
  pub const fn build(&self) -> Option<&crate::FlowBuildBinding> {
    self.build.as_ref()
  }

  /// Requires a reviewed environment on the selected Build command's single Pipeline node.
  pub fn with_required_project_environment(mut self) -> Result<Self, FactoryError> {
    self.requires_project_environment = true;
    self.validate_declaration()?;
    Ok(self)
  }

  /// Whether this node requires a Project environment independently of the installed command.
  #[must_use]
  pub const fn requires_project_environment(&self) -> bool {
    self.requires_project_environment
  }

  /// Enumerates ordinary execution contracts for common publication checks and diagnostics.
  /// Enumeration does not select a candidate or authorize dispatch.
  pub fn build_bindings(&self) -> impl Iterator<Item = &crate::FlowBuildBinding> {
    self.build.iter().chain(
      self
        .profile_selection
        .iter()
        .flat_map(|selection| selection.candidates.values().map(|candidate| &candidate.build)),
    )
  }

  /// Freezes complete candidate profiles instead of one static execution binding.
  pub fn with_profile_selection(mut self, binding: crate::FlowProfileSelectionBinding) -> Result<Self, FactoryError> {
    self.profile_selection = Some(binding);
    self.validate_declaration()?;
    Ok(self)
  }
  /// Returns the exact candidate closure without selecting or dispatching an execution.
  #[must_use]
  pub const fn profile_selection(&self) -> Option<&crate::FlowProfileSelectionBinding> {
    self.profile_selection.as_ref()
  }

  /// Freezes explicit source selections and mapping into this node's declared input contract.
  pub fn with_input_binding(mut self, binding: crate::FlowInputBinding) -> Result<Self, FactoryError> {
    if self.input_schema.is_none() {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow input binding schema",
      });
    }
    self.input_binding = Some(binding);
    Ok(self)
  }
  /// Returns the operator-owned input selection, independent of logical stage names.
  #[must_use]
  pub const fn input_binding(&self) -> Option<&crate::FlowInputBinding> {
    self.input_binding.as_ref()
  }

  /// Freezes a closed exact context contract independent of business node names.
  pub fn with_context_binding(self, binding: crate::FlowContextBinding) -> Result<Self, FactoryError> {
    self.with_optional_context_binding(Some(binding))
  }
  pub(super) fn with_optional_context_binding(
    mut self,
    binding: Option<crate::FlowContextBinding>,
  ) -> Result<Self, FactoryError> {
    if binding.is_some() && self.input_schema.is_none() {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow context binding schema",
      });
    }
    self.context_binding = binding;
    self.validate_declaration()?;
    Ok(self)
  }
  /// Returns explicitly permitted context sources; no control edge supplies them.
  #[must_use]
  pub const fn context_binding(&self) -> Option<&crate::FlowContextBinding> {
    self.context_binding.as_ref()
  }

  /// Binds a configured pure policy to the ordinary deterministic-gate primitive.
  pub fn with_gate(mut self, binding: crate::FlowGateBinding) -> Result<Self, FactoryError> {
    if self.kind != FlowNodeKind::DeterministicGate {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow gate node kind",
      });
    }
    self.gate = Some(binding);
    // Cross-node sources are validated by the containing definition; one node
    // cannot determine whether its declared predecessors exist.
    super::predicate::validate_binding(&self)?;
    Ok(self)
  }
  /// Returns the exact configured policy and parameters, independent of the node's name.
  #[must_use]
  pub const fn gate(&self) -> Option<&crate::FlowGateBinding> {
    self.gate.as_ref()
  }
  /// Freezes typed management requests without interpreting logical node names.
  pub fn with_operator_requests(mut self, binding: crate::FlowHumanGateBinding) -> Result<Self, FactoryError> {
    binding.validate_node(&self)?;
    self.operator_requests = Some(binding);
    Ok(self)
  }
  /// Returns the pinned management contract, independently of route or phase labels.
  #[must_use]
  pub const fn operator_requests(&self) -> Option<&crate::FlowHumanGateBinding> {
    self.operator_requests.as_ref()
  }

  /// Binds a trusted action or Decision Signal to an exact installed operation,
  /// without adding an implicit route or selecting by logical node name.
  pub fn with_action(mut self, binding: crate::FlowActionBinding) -> Result<Self, FactoryError> {
    if !matches!(self.kind, FlowNodeKind::TrustedAction | FlowNodeKind::DecisionSignal) {
      return Err(FactoryError::InvalidConfiguration {
        field: "Flow action node kind",
      });
    }
    self.action = Some(binding);
    Ok(self)
  }

  /// Returns the reviewed code selection, independently of agent documents and Work identity.
  #[must_use]
  pub const fn code(&self) -> Option<&super::FlowCodeBinding> {
    self.code.as_ref()
  }

  /// Returns the exact installed operation for a trusted action or Decision Signal.
  #[must_use]
  pub const fn action(&self) -> Option<&crate::FlowActionBinding> {
    self.action.as_ref()
  }

  /// Assigns the configured phase queue for this node without deriving it from its name or kind.
  /// The admitted configuration binds this key to an exact frozen pool policy.
  #[must_use]
  pub fn with_phase_pool(mut self, phase: FactoryKey) -> Self {
    self.phase_pool = Some(phase);
    self
  }

  /// Returns the immutable configured phase queue, if this node declares one.
  #[must_use]
  pub const fn phase_pool(&self) -> Option<&FactoryKey> {
    self.phase_pool.as_ref()
  }

  /// Returns the stable node key within its definition.
  #[must_use]
  pub const fn key(&self) -> &FactoryKey {
    &self.key
  }
  /// Returns the closed primitive kind.
  #[must_use]
  pub const fn kind(&self) -> FlowNodeKind {
    self.kind
  }
  /// Returns the exact input schema, if the node consumes typed data.
  #[must_use]
  pub const fn input_schema(&self) -> Option<&ImmutableReference> {
    self.input_schema.as_ref()
  }
  /// Returns the finite typed outcomes in canonical order.
  #[must_use]
  pub fn outcomes(&self) -> &[FlowOutcomeDefinition] {
    &self.outcomes
  }
  /// Finds one declared typed outcome.
  #[must_use]
  pub fn outcome(&self, key: &FactoryKey) -> Option<&FlowOutcomeDefinition> {
    self.outcomes.iter().find(|outcome| outcome.key() == key)
  }
  /// Returns the hard budget for one attempt.
  #[must_use]
  pub const fn budget(&self) -> BudgetLimit {
    self.budget
  }
  /// Returns the node permission ceiling.
  #[must_use]
  pub const fn permissions(&self) -> &FactoryPermissionSet {
    &self.permissions
  }

  /// Local accepted-result effects belong to the controller, outside the Agent's Build request.
  pub(crate) fn without_local_effects(&self, permissions: FactoryPermissionSet) -> FactoryPermissionSet {
    permissions.without_plugins(
      self
        .outcomes
        .iter()
        .filter_map(|outcome| outcome.issue_fields().map(|fields| &fields.writer)),
    )
  }
  /// Reports whether this node must be reachable before publication.
  #[must_use]
  pub const fn is_required(&self) -> bool {
    self.required
  }
  /// Returns the exact nested definition selected by a subflow call.
  #[must_use]
  pub const fn subflow_definition(&self) -> Option<FlowDefinitionRef> {
    self.subflow
  }
}

/// Caller-owned complete immutable Flow Definition content.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlowDefinitionInput {
  /// Stable definition identity.
  pub id: FlowDefinitionId,
  /// Immutable definition version.
  pub version: FlowDefinitionVersion,
  /// Exact input schema, or `None` for a control-only root.
  pub input_schema: Option<ImmutableReference>,
  /// Entry node key.
  pub entry: FactoryKey,
  /// Closed typed node declarations.
  pub nodes: Vec<FlowNodeDefinition>,
  /// Outcome-selected control transitions.
  pub transitions: Vec<FlowTransition>,
  /// Finite terminal outcomes.
  pub terminals: Vec<FlowTerminalDefinition>,
  /// Explicit context-only visibility projections.
  pub context_projections: Vec<FlowContextProjection>,
  /// Explicit typed data projections.
  pub data_projections: Vec<FlowDataProjection>,
  /// Definition-local budget, permission, and WIP ceilings.
  pub execution: FlowExecutionPolicy,
}

#[derive(Serialize)]
struct FlowDefinitionContent<'a> {
  id: FlowDefinitionId,
  version: FlowDefinitionVersion,
  input_schema: &'a Option<ImmutableReference>,
  entry: &'a FactoryKey,
  nodes: &'a [FlowNodeDefinition],
  transitions: &'a [FlowTransition],
  terminals: &'a [FlowTerminalDefinition],
  context_projections: &'a [FlowContextProjection],
  data_projections: &'a [FlowDataProjection],
  execution: &'a FlowExecutionPolicy,
  #[serde(skip_serializing_if = "Option::is_none")]
  process: Option<&'a super::FlowProcessInputs>,
  #[serde(skip_serializing_if = "Option::is_none")]
  code_sources: Option<&'a super::FlowCodeSources>,
  #[serde(skip_serializing_if = "Option::is_none")]
  name: Option<&'a crate::FactoryText>,
}

/// Canonically ordered immutable semantics of one Factory Flow version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowDefinition {
  reference: FlowDefinitionRef,
  input_schema: Option<ImmutableReference>,
  entry: FactoryKey,
  nodes: Vec<FlowNodeDefinition>,
  transitions: Vec<FlowTransition>,
  terminals: Vec<FlowTerminalDefinition>,
  context_projections: Vec<FlowContextProjection>,
  data_projections: Vec<FlowDataProjection>,
  execution: FlowExecutionPolicy,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  process: Option<super::FlowProcessInputs>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  code_sources: Option<super::FlowCodeSources>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  name: Option<crate::FactoryText>,
}

impl FlowDefinition {
  /// Canonicalizes and structurally validates one immutable definition.
  pub fn new(mut input: FlowDefinitionInput) -> Result<Self, FactoryError> {
    validate_size(input.nodes.len(), input.transitions.len())?;
    validate_bindings(&input.nodes)?;
    validate_scoped_validation_runners(&input.nodes, &input.transitions, &input.entry)?;
    input.nodes.sort_by(|left, right| left.key.cmp(&right.key));
    input.transitions.sort();
    input.terminals.sort_by(|left, right| left.key().cmp(right.key()));
    input.context_projections.sort();
    input.data_projections.sort();
    if input
      .nodes
      .iter()
      .filter_map(FlowNodeDefinition::subflow_definition)
      .any(|nested| nested.id() == input.id && nested.version() == input.version)
    {
      return Err(FactoryError::InvalidReference {
        relationship: "recursive Flow Definition",
      });
    }
    let edges = input
      .transitions
      .iter()
      .flat_map(|transition| {
        transition
          .node_targets()
          .map(|successor| FactoryFlowEdge::new(transition.predecessor().clone(), successor.clone()))
      })
      .collect::<BTreeSet<_>>()
      .into_iter()
      .collect::<Vec<_>>();
    analyze_factory_flow_graph(
      input.nodes.iter().map(|node| node.key.clone()),
      edges.iter().cloned(),
      [input.entry.clone()],
    )
    .map_err(|_| FactoryError::InvalidReference {
      relationship: "Flow Definition graph",
    })?;
    let content = FlowDefinitionContent {
      id: input.id,
      version: input.version,
      input_schema: &input.input_schema,
      entry: &input.entry,
      nodes: &input.nodes,
      transitions: &input.transitions,
      terminals: &input.terminals,
      context_projections: &input.context_projections,
      data_projections: &input.data_projections,
      execution: &input.execution,
      process: None,
      code_sources: None,
      name: None,
    };
    let digest = definition_digest(&content)?;
    let definition = Self {
      reference: FlowDefinitionRef::new(input.id, input.version, digest),
      input_schema: input.input_schema,
      entry: input.entry,
      nodes: input.nodes,
      transitions: input.transitions,
      terminals: input.terminals,
      context_projections: input.context_projections,
      data_projections: input.data_projections,
      execution: input.execution,
      process: None,
      code_sources: None,
      name: None,
    };
    if let Some(policy) = definition.execution.verification() {
      policy.validate_definition(&definition)?;
    }
    Ok(definition)
  }

  /// Pins an optional display name to this version without changing logical node keys.
  /// Omitting the name preserves the canonical identity of historical unnamed content.
  pub fn with_name(mut self, name: Option<crate::FactoryText>) -> Result<Self, FactoryError> {
    self.name = name;
    self.reference = FlowDefinitionRef::new(
      self.reference.id(),
      self.reference.version(),
      definition_digest(&self.content())?,
    );
    self.validate_canonical_form()?;
    Ok(self)
  }

  /// Operator-owned display name; it grants no execution or routing authority.
  #[must_use]
  pub const fn name(&self) -> Option<&crate::FactoryText> {
    self.name.as_ref()
  }

  /// Starts authoring with no repository attachment, including on legacy-shaped template nodes.
  /// Operators can then connect a reviewed source to each step that needs it.
  pub fn without_code(mut self) -> Result<Self, FactoryError> {
    for node in &mut self.nodes {
      node.code = Some(super::FlowCodeBinding::None);
    }
    self.with_code_sources(Default::default())
  }

  /// Freezes explicit available sources; an empty inventory requires reviewed no-code steps.
  pub fn with_code_sources(mut self, sources: super::FlowCodeSources) -> Result<Self, FactoryError> {
    super::code::validate(Some(&sources), &self.nodes)?;
    self.code_sources = Some(sources);
    self.reference = FlowDefinitionRef::new(
      self.reference.id(),
      self.reference.version(),
      definition_digest(&self.content())?,
    );
    self.validate_canonical_form()?;
    Ok(self)
  }

  /// Available code declarations, absent only in historical Flow content.
  #[must_use]
  pub const fn code_sources(&self) -> Option<&super::FlowCodeSources> {
    self.code_sources.as_ref()
  }

  /// Freezes exact process inputs and explicitly selected recipients in this definition's identity.
  pub fn with_process(mut self, process: super::FlowProcessInputs) -> Result<Self, FactoryError> {
    self.nodes = process.bind(&self.nodes)?;
    self.process = Some(process);
    self.reference = FlowDefinitionRef::new(
      self.reference.id(),
      self.reference.version(),
      definition_digest(&self.content())?,
    );
    self.validate_canonical_form()?;
    Ok(self)
  }

  /// Returns the reviewed process inputs; no implicit recipient or provider authority is supplied.
  #[must_use]
  pub const fn process(&self) -> Option<&super::FlowProcessInputs> {
    self.process.as_ref()
  }

  /// Returns the exact immutable reference.
  #[must_use]
  pub const fn reference(&self) -> FlowDefinitionRef {
    self.reference
  }
  /// Returns the exact Flow input schema, when any.
  #[must_use]
  pub const fn input_schema(&self) -> Option<&ImmutableReference> {
    self.input_schema.as_ref()
  }
  /// Returns the entry node key.
  #[must_use]
  pub const fn entry(&self) -> &FactoryKey {
    &self.entry
  }
  /// Returns canonical nodes ordered by key.
  #[must_use]
  pub fn nodes(&self) -> &[FlowNodeDefinition] {
    &self.nodes
  }
  /// Finds one declared node by its stable key.
  #[must_use]
  pub fn node(&self, key: &FactoryKey) -> Option<&FlowNodeDefinition> {
    self.nodes.iter().find(|node| node.key() == key)
  }
  /// Returns the sole caller permitted to dispatch a scoped runner in this definition.
  #[must_use]
  pub fn scoped_validation_caller(&self, runner: &FactoryKey) -> Option<&FactoryKey> {
    self
      .nodes
      .iter()
      .find(|caller| caller.scoped_validation_runner() == Some(runner))
      .map(FlowNodeDefinition::key)
  }
  /// Returns outcome-selected control transitions.
  #[must_use]
  pub fn transitions(&self) -> &[FlowTransition] {
    &self.transitions
  }
  /// Returns finite terminal outcomes.
  #[must_use]
  pub fn terminals(&self) -> &[FlowTerminalDefinition] {
    &self.terminals
  }
  /// Returns explicit context-only projections.
  #[must_use]
  pub fn context_projections(&self) -> &[FlowContextProjection] {
    &self.context_projections
  }
  /// Returns explicit typed data projections.
  #[must_use]
  pub fn data_projections(&self) -> &[FlowDataProjection] {
    &self.data_projections
  }
  /// Returns definition-local execution ceilings.
  #[must_use]
  pub const fn execution(&self) -> &FlowExecutionPolicy {
    &self.execution
  }

  pub(crate) fn validate_canonical_form(&self) -> Result<(), FactoryError> {
    validate_bindings(&self.nodes)?;
    validate_scoped_validation_runners(&self.nodes, &self.transitions, &self.entry)?;
    super::code::validate(self.code_sources.as_ref(), &self.nodes)?;

    if let Some(policy) = self.execution.verification() {
      policy.validate_definition(self)?;
    }
    if let Some(process) = &self.process
      && process.bind(&self.nodes)? != self.nodes
    {
      return Err(FactoryError::InvalidReference {
        relationship: "Flow process recipients",
      });
    }
    let content = self.content();
    let canonical = self.nodes.windows(2).all(|pair| pair[0].key() < pair[1].key())
      && self.transitions.windows(2).all(|pair| pair[0] < pair[1])
      && self.terminals.windows(2).all(|pair| pair[0].key() < pair[1].key())
      && self.context_projections.windows(2).all(|pair| pair[0] < pair[1])
      && self.data_projections.windows(2).all(|pair| pair[0] < pair[1]);
    if !canonical || self.reference.digest() != definition_digest(&content)? {
      return Err(FactoryError::InvalidReference {
        relationship: "canonical Flow Definition",
      });
    }
    Ok(())
  }

  fn content(&self) -> FlowDefinitionContent<'_> {
    FlowDefinitionContent {
      id: self.reference.id(),
      version: self.reference.version(),
      input_schema: &self.input_schema,
      entry: &self.entry,
      nodes: &self.nodes,
      transitions: &self.transitions,
      terminals: &self.terminals,
      context_projections: &self.context_projections,
      data_projections: &self.data_projections,
      execution: &self.execution,
      process: self.process.as_ref(),
      code_sources: self.code_sources.as_ref(),
      name: self.name.as_ref(),
    }
  }

  pub(crate) fn structural_edges(&self) -> Vec<FactoryFlowEdge> {
    self
      .transitions
      .iter()
      .flat_map(|transition| {
        transition
          .node_targets()
          .map(|successor| FactoryFlowEdge::new(transition.predecessor().clone(), successor.clone()))
      })
      .collect::<BTreeSet<_>>()
      .into_iter()
      .collect()
  }
}

fn definition_digest(content: &FlowDefinitionContent<'_>) -> Result<FactoryDigest, FactoryError> {
  let bytes = serde_json::to_vec(content).map_err(|_| FactoryError::InvalidReference {
    relationship: "Flow Definition serialization",
  })?;
  Ok(FactoryDigest::sha256("octacity.factory.flow-definition.v2", &[&bytes]))
}

fn invalid_scoped_validation_runner() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Flow scoped validation runner",
  }
}

fn validate_scoped_validation_runners(
  nodes: &[FlowNodeDefinition],
  transitions: &[FlowTransition],
  entry: &FactoryKey,
) -> Result<(), FactoryError> {
  let mut selected_runners = BTreeSet::new();
  for caller in nodes {
    let Some(runner) = caller.scoped_validation_runner() else {
      continue;
    };
    if !selected_runners.insert(runner)
      || caller.key() == entry
      || runner == entry
      || !nodes
        .iter()
        .any(|node| node.key() == runner && node.kind() == FlowNodeKind::BuildCommand && node.build().is_some())
    {
      return Err(invalid_scoped_validation_runner());
    }
    let incoming = |node: &FactoryKey| {
      transitions
        .iter()
        .filter(|edge| edge.node_targets().any(|target| target == node))
        .map(|edge| {
          if edge.max_repeats() != 0 || edge.starts_cycle() {
            return Err(invalid_scoped_validation_runner());
          }
          Ok((edge.predecessor(), edge.outcome()))
        })
        .collect::<Result<BTreeSet<_>, _>>()
    };
    let caller_routes = incoming(caller.key())?;
    if caller_routes.is_empty() || caller_routes != incoming(runner)? {
      return Err(invalid_scoped_validation_runner());
    }
  }
  Ok(())
}

fn validate_bindings(nodes: &[FlowNodeDefinition]) -> Result<(), FactoryError> {
  if nodes
    .iter()
    .any(|node| (node.input_binding.is_some() || node.context_binding.is_some()) && node.input_schema.is_none())
  {
    return Err(FactoryError::InvalidConfiguration {
      field: "Flow input binding schema",
    });
  }
  for node in nodes {
    node.validate_declaration()?;
    if let Some(binding) = node.build() {
      binding.validate_node(node)?;
    }
    if let Some(binding) = node.input_binding() {
      binding.validate_sources(nodes)?;
    }
    super::predicate::validate_binding(node)?;
    node.validate_execution_retries()?;
    node.validate_work_acceptance()?;
  }
  if nodes
    .iter()
    .any(|node| node.gate.is_some() && node.kind != FlowNodeKind::DeterministicGate)
  {
    return Err(FactoryError::InvalidConfiguration {
      field: "Flow gate node kind",
    });
  }

  if nodes.iter().any(|node| {
    node.action.is_some() && !matches!(node.kind, FlowNodeKind::TrustedAction | FlowNodeKind::DecisionSignal)
  }) {
    return Err(FactoryError::InvalidConfiguration {
      field: "Flow action node kind",
    });
  }
  Ok(())
}

fn validate_size(nodes: usize, transitions: usize) -> Result<(), FactoryError> {
  if nodes == 0 || nodes > MAX_FLOW_DEFINITION_NODES {
    return Err(FactoryError::CollectionLimitExceeded {
      collection: "Flow Definition nodes",
    });
  }
  if transitions > MAX_FLOW_DEFINITION_EDGES {
    return Err(FactoryError::CollectionLimitExceeded {
      collection: "Flow Definition transitions",
    });
  }
  Ok(())
}

/// Exact reachable immutable Flow Definition closure pinned at admission.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "PinnedFlowDefinitionClosureWire")]
pub struct PinnedFlowDefinitionClosure {
  root: FlowDefinitionRef,
  definitions: Vec<FlowDefinition>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PinnedFlowDefinitionClosureWire {
  root: FlowDefinitionRef,
  definitions: Vec<FlowDefinition>,
}

impl TryFrom<PinnedFlowDefinitionClosureWire> for PinnedFlowDefinitionClosure {
  type Error = FactoryError;

  fn try_from(wire: PinnedFlowDefinitionClosureWire) -> Result<Self, Self::Error> {
    Self::new(wire.root, wire.definitions)
  }
}

impl PinnedFlowDefinitionClosure {
  /// Pins exactly the definitions reachable through exact subflow references.
  pub fn new(root: FlowDefinitionRef, mut definitions: Vec<FlowDefinition>) -> Result<Self, FactoryError> {
    if definitions.is_empty() || definitions.len() > MAX_FLOW_DEFINITION_CLOSURE {
      return Err(FactoryError::CollectionLimitExceeded {
        collection: "Flow Definition closure",
      });
    }
    definitions.sort_by_key(FlowDefinition::reference);
    let available = definitions
      .iter()
      .map(FlowDefinition::reference)
      .collect::<BTreeSet<_>>();
    if available.len() != definitions.len() || !available.contains(&root) {
      return Err(invalid_closure());
    }
    let mut reachable = BTreeSet::from([root]);
    let mut pending = vec![root];
    while let Some(reference) = pending.pop() {
      let definition = definitions
        .iter()
        .find(|definition| definition.reference == reference)
        .ok_or_else(invalid_closure)?;
      for nested in definition
        .nodes
        .iter()
        .filter_map(FlowNodeDefinition::subflow_definition)
      {
        if !available.contains(&nested) {
          return Err(invalid_closure());
        }
        if reachable.insert(nested) {
          pending.push(nested);
        }
      }
    }
    if reachable != available {
      return Err(invalid_closure());
    }
    Ok(Self { root, definitions })
  }

  /// Returns the exact root definition.
  #[must_use]
  pub const fn root(&self) -> FlowDefinitionRef {
    self.root
  }

  /// Returns every reachable exact definition in canonical order.
  #[must_use]
  pub fn definitions(&self) -> &[FlowDefinition] {
    &self.definitions
  }

  /// Tests whether a node accepts this exact incoming contract on any route.
  pub fn accepts_incoming_schema(&self, schema: &ImmutableReference) -> bool {
    self
      .definitions()
      .iter()
      .flat_map(FlowDefinition::nodes)
      .filter_map(FlowNodeDefinition::input_binding)
      .any(|binding| {
        binding
          .incoming_schemas()
          .chain(binding.optional_incoming_schemas())
          .any(|reference| reference == schema)
      })
  }
  /// Finds one exact definition in the pinned reachable closure.
  #[must_use]
  pub fn definition(&self, reference: FlowDefinitionRef) -> Option<&FlowDefinition> {
    self
      .definitions
      .iter()
      .find(|definition| definition.reference() == reference)
  }
  /// Validates all typed and bounded semantics before admission.
  pub fn validate(self, limits: FlowAdmissionLimits) -> Result<crate::ValidatedFlowDefinitionClosure, FactoryError> {
    crate::ValidatedFlowDefinitionClosure::new(self, limits)
  }
}

fn invalid_closure() -> FactoryError {
  FactoryError::InvalidReference {
    relationship: "reachable Flow Definition closure",
  }
}
