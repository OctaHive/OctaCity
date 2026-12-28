//! Operator-owned Flow authoring uses the same graph grammar as admission.
use crate::{
  ApplicationError, ManagementAction, ManagementAuthorizationMapping, ManagementAuthorizationTarget,
  ManagementResourceKind, ManagementResourceResult, Query, management_security::owned_collection_resource,
};
use async_trait::async_trait;
use octacity_server_domain::ProjectId;
use octacity_server_factory::{
  FactoryFlowConfiguration, FactoryKey, FlowAcceptedPredecessor, FlowAdmissionLimits, FlowContextProjection,
  FlowDataProjection, FlowDataSchema, FlowDefinition, FlowDefinitionId, FlowDefinitionInput, FlowDefinitionVersion,
  FlowExecutionPolicy, FlowNodeDefinition, FlowOutcomeKind, FlowPoolSettings, FlowTerminalDefinition, FlowTransition,
  FlowTransitionTarget, ImmutableReference, PinnedFlowDefinitionClosure,
};
use octacity_server_store::{FactoryFlowDefinitionStore, PublishedFactoryFlowDefinition, StoreError};
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::Arc,
};

/// Resolves a successful completion contract from the exact published predecessor.
pub(super) fn predecessor_schema<'a>(
  published: &'a PublishedFactoryFlowDefinition,
  project: ProjectId,
  selected: &FlowAcceptedPredecessor,
) -> Option<&'a FlowDataSchema> {
  let flow = &published.flow;
  if published.project_id != project || flow.closure.root() != selected.definition || selected.outcomes.is_empty() {
    return None;
  }
  let definition = flow.closure.definition(selected.definition)?;
  let terminal = definition
    .terminals()
    .iter()
    .find(|terminal| terminal.key() == &selected.terminal)?;
  if !selected.outcomes.iter().all(|outcome| {
    definition.transitions().iter().any(|edge| {
      edge.outcome() == outcome
        && (matches!(edge.target(), FlowTransitionTarget::Terminal(key) if key == &selected.terminal)
          || edge.exhausted_terminal() == Some(&selected.terminal))
        && definition
          .node(edge.predecessor())
          .and_then(|node| node.outcome(outcome))
          .is_some_and(|outcome| outcome.kind() == FlowOutcomeKind::Success && outcome.schema() == terminal.schema())
    })
  }) {
    return None;
  }
  flow
    .data_schemas
    .iter()
    .find(|schema| schema.reference() == terminal.schema())
}

/// Checks the selected producer and consumer together at either publication boundary.
pub(super) async fn validate_accepted_predecessor(
  flow: &FactoryFlowConfiguration,
  project: ProjectId,
  store: Option<&dyn FactoryFlowDefinitionStore>,
  policy: &dyn crate::ManagementAuthorizationPolicy,
  context: &crate::ManagementRequestContext,
) -> Result<(), ApplicationError> {
  let Some(selected) = &flow.accepted_predecessor else {
    return Ok(());
  };
  let unavailable = || crate::FactoryValidationDiagnostics::unavailable("/accepted_predecessor");
  let store = store.ok_or_else(unavailable)?;
  super::factory_configuration_choices::require_visible_reference(
    policy,
    context,
    ManagementResourceKind::FlowDefinition,
    selected.definition.id(),
  )
  .await
  .map_err(|_| unavailable())?;
  let published = store
    .factory_flow_definition(selected.definition.id(), Some(selected.definition.version()))
    .await
    .map_err(|error| match error {
      StoreError::NotFound { .. } => unavailable(),
      other => other.into(),
    })?;
  let schema = predecessor_schema(&published, project, selected).ok_or_else(unavailable)?;
  if flow.incoming_schemas().next() != Some(schema.reference()) {
    return Err(crate::FactoryValidationDiagnostics::invalid(
      "/accepted_predecessor/schema",
    ));
  }
  Ok(())
}

/// Exact native gate policies recognized in an already validated published closure.
/// This discovery fact grants no execution authority and requires no deployment alias.
#[must_use]
pub fn factory_native_gate_policies(flow: &FactoryFlowConfiguration) -> Vec<ImmutableReference> {
  let mut policies = BTreeSet::new();
  for node in flow
    .closure
    .definitions()
    .iter()
    .flat_map(|definition| definition.nodes())
  {
    if octacity_server_factory::FlowGateProgram::from_node(node).is_ok()
      && let Some(gate) = node.gate()
    {
      policies.insert(gate.policy().clone());
    }
  }
  policies.into_iter().collect()
}

/// Typed root authoring grammar. Identity, version and digest are server-owned.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryFlowRootDraft {
  /// Optional display name, versioned with the graph and independent of logical step keys.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub name: Option<octacity_server_factory::FactoryText>,
  /// Exact input contract for the entry.
  pub input_schema: Option<ImmutableReference>,
  /// Caller-selected entry node.
  pub entry: FactoryKey,
  /// Closed primitive declarations with arbitrary logical keys.
  pub nodes: Vec<FlowNodeDefinition>,
  /// Finite outcome-selected routes.
  pub transitions: Vec<FlowTransition>,
  /// Finite terminal contract.
  pub terminals: Vec<FlowTerminalDefinition>,
  /// Explicit context visibility, independent of ordering.
  pub context_projections: Vec<FlowContextProjection>,
  /// Explicit typed data transfer.
  pub data_projections: Vec<FlowDataProjection>,
  /// Root resource and authority ceilings.
  pub execution: FlowExecutionPolicy,
  /// Exact process goals/criteria and explicit recipients, backed by ordinary Project inputs.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub process: Option<octacity_server_factory::FlowProcessInputs>,
  /// Explicit code inventory; empty means no repository availability or implicit Work attachment.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub code_sources: Option<octacity_server_factory::FlowCodeSources>,
}
/// Executor-independent settings retained while an ordinary step is being configured.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryFlowExecutionDefaults {
  /// Explicit writable paths retained until an executor is selected.
  pub capture_write_paths: Option<Vec<octacity_server_factory::FactoryRepositoryPath>>,
  /// Resolved deliverable rules, independent of executor identity.
  pub capture_deliverables: Option<octacity_server_factory::CandidateDeliverableBinding>,
}
/// Root content and bounded executable contracts; subflows resolve from published exact references.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryFlowDefinitionDraft {
  /// Unconfigured command report slots. Selecting a command replaces their graph references.
  #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
  pub schema_slots: BTreeSet<ImmutableReference>,
  /// Unconfigured execution slots with their executor-independent capture settings.
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  pub execution_defaults: BTreeMap<FactoryKey, FactoryFlowExecutionDefaults>,
  /// Producer-independent Issue input selection; absent on legacy drafts.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub issue_snapshot: Option<octacity_server_factory::FlowIssueSnapshotInput>,
  /// Exact successful upstream result required at admission.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub accepted_predecessor: Option<octacity_server_factory::FlowAcceptedPredecessor>,
  /// Root content without a caller-computed digest.
  pub root: FactoryFlowRootDraft,
  /// Admission ceilings for the entire reachable closure.
  pub limits: FlowAdmissionLimits,
  /// Explicit typed input and output contracts.
  pub data_schemas: Vec<FlowDataSchema>,
  /// Named phase policies; node names carry no runtime meaning.
  #[serde(default)]
  pub pools: BTreeMap<FactoryKey, FlowPoolSettings>,
}

/// One authored grammar or one Project selection; the two cannot compete.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FactoryFlowDataSchemaSource {
  /// An ordinary explicitly authored result, without an Issue effect.
  Shape(octacity_server_factory::FlowValueSchema),
  /// One exact form reused by result generation and the permitted Issue save set.
  IssueFields(octacity_server_store::IssueFieldForm),
}

/// Non-mutating schema normalization with the same Project-scoped authoring authority.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidateFactoryFlowDataSchemaQuery {
  /// Owning visible Project.
  pub project_id: ProjectId,
  /// Operator-owned logical contract name.
  pub identity: FactoryKey,
  /// Explicit immutable contract version.
  pub version: FactoryKey,
  /// Exclusive authored grammar or exact Project field selection.
  pub source: FactoryFlowDataSchemaSource,
}
impl Query for ValidateFactoryFlowDataSchemaQuery {
  type Outcome = FlowDataSchema;
}
impl ManagementAuthorizationTarget for ValidateFactoryFlowDataSchemaQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ValidateFactoryFlowDefinitionQuery::AUTHORIZATION;
  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FlowDefinition,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}

#[async_trait]
impl<S: octacity_server_store::FactoryConfigurationStore + 'static>
  crate::ManagementQueryUseCase<ValidateFactoryFlowDataSchemaQuery> for FactoryFlowDefinitionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: ValidateFactoryFlowDataSchemaQuery,
  ) -> Result<FlowDataSchema, ApplicationError> {
    crate::factory::authoring::factory_configuration_choices::visible_factory_choices(
      self.store.as_ref(),
      self.policy.as_ref(),
      context,
      query.project_id,
    )
    .await?;
    let shape = match query.source {
      FactoryFlowDataSchemaSource::Shape(shape) => shape,
      FactoryFlowDataSchemaSource::IssueFields(form) => {
        use octacity_server_store::IssueFieldFormContract;
        let catalog = crate::factory::issue_snapshot::current_catalog(
          self.issue_properties.as_deref(),
          self.policy.as_ref(),
          context,
          query.project_id,
        )
        .await?
        .ok_or_else(|| crate::FactoryValidationDiagnostics::unavailable("/issue_fields"))?;
        form
          .form_schema(&catalog)
          .map_err(|_| crate::FactoryValidationDiagnostics::invalid("/issue_fields"))?
      }
    };
    FlowDataSchema::new(query.identity, query.version, shape)
      .map_err(|_| crate::FactoryValidationDiagnostics::invalid("/shape"))
  }
}
impl FactoryFlowDefinitionDraft {
  fn root(&self, id: FlowDefinitionId, version: FlowDefinitionVersion) -> Result<FlowDefinition, ApplicationError> {
    if !self.schema_slots.is_empty() || !self.execution_defaults.is_empty() {
      return Err(crate::FactoryValidationDiagnostics::invalid("/root/nodes"));
    }
    let root = &self.root;
    FlowDefinition::new(FlowDefinitionInput {
      id,
      version,
      input_schema: root.input_schema.clone(),
      entry: root.entry.clone(),
      nodes: root.nodes.clone(),
      transitions: root.transitions.clone(),
      terminals: root.terminals.clone(),
      context_projections: root.context_projections.clone(),
      data_projections: root.data_projections.clone(),
      execution: root.execution.clone(),
    })
    .and_then(|definition| match root.code_sources.clone() {
      Some(sources) => definition.with_code_sources(sources),
      None => Ok(definition),
    })
    .and_then(|definition| match root.process.clone() {
      Some(process) => definition.with_process(process),
      None => Ok(definition),
    })
    .and_then(|definition| definition.with_name(root.name.clone()))
    .map_err(|error| {
      crate::factory::execution::factory_code_sources::validation_error(&error)
        .or_else(|| crate::FactoryValidationDiagnostics::constraint_ceiling_error(&error))
        .unwrap_or_else(|| crate::FactoryValidationDiagnostics::invalid("/root"))
    })
  }
}
/// Non-mutating validation of the next visible publication and its exact closure.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidateFactoryFlowDefinitionQuery {
  /// Current version the caller intends to replace, when supplied.
  pub expected_current_version: Option<FlowDefinitionVersion>,
  /// Prospective stable root identity.
  pub id: FlowDefinitionId,
  /// Owning Project.
  pub project_id: ProjectId,
  /// Explicit caller graph.
  pub draft: FactoryFlowDefinitionDraft,
}
impl Query for ValidateFactoryFlowDefinitionQuery {
  type Outcome = FactoryFlowConfiguration;
}
impl ManagementAuthorizationTarget for ValidateFactoryFlowDefinitionQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::Create,
    ManagementResourceKind::FlowDefinition,
    ManagementResourceKind::Project,
  );
  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FlowDefinition,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}
/// Exact immutable Flow authoring over the existing authorization and store ports.
pub struct FactoryFlowDefinitionHandlers<S> {
  store: Arc<S>,
  policy: Arc<dyn crate::ManagementAuthorizationPolicy>,
  source_actions: Option<Arc<dyn crate::FactoryStageSourceAuthorizer>>,
  repositories: Option<Arc<dyn octacity_server_store::ConfigurationStore>>,
  verification_inputs: Option<Arc<dyn octacity_server_store::ProjectInputQueryStore>>,
  issue_status_actions: Option<Arc<dyn crate::FactoryIssueStatusAuthorizer>>,
  issue_properties: Option<Arc<dyn octacity_server_store::IssuePropertyStore>>,
}
impl<S> FactoryFlowDefinitionHandlers<S> {
  /// Binds the same authorization policy used by the management decorators.
  #[must_use]
  pub fn new(store: Arc<S>, policy: Arc<dyn crate::ManagementAuthorizationPolicy>) -> Self {
    Self {
      store,
      policy,
      source_actions: None,
      repositories: None,
      verification_inputs: None,
      issue_status_actions: None,
      issue_properties: None,
    }
  }
  /// Reads exact source definitions from the existing Project Repository owner.
  /// Legacy and empty inventories require no Repository dependency.
  #[must_use]
  pub fn with_repositories(mut self, repositories: Arc<dyn octacity_server_store::ConfigurationStore>) -> Self {
    self.repositories = Some(repositories);
    self
  }

  /// Resolves explicit protected verification selections through the private Project input owner.
  #[must_use]
  pub fn with_verification_inputs(mut self, inputs: Arc<dyn octacity_server_store::ProjectInputQueryStore>) -> Self {
    self.verification_inputs = Some(inputs);
    self
  }

  /// Shares installed source authorization with Factory Configuration publication.
  #[must_use]
  pub fn with_source_actions(mut self, authorizer: Arc<dyn crate::FactoryStageSourceAuthorizer>) -> Self {
    self.source_actions = Some(authorizer);
    self
  }
  /// Reviews installed classification mappings against the existing Project catalog.
  #[must_use]
  pub fn with_issue_properties(mut self, properties: Arc<dyn octacity_server_store::IssuePropertyStore>) -> Self {
    self.issue_properties = Some(properties);
    self
  }
  /// Enables local status actions using exact visible Project workflow versions.
  #[must_use]
  pub fn with_issue_status_actions(mut self, authorizer: Arc<dyn crate::FactoryIssueStatusAuthorizer>) -> Self {
    self.issue_status_actions = Some(authorizer);
    self
  }
}
impl<S: FactoryFlowDefinitionStore + octacity_server_store::FactoryConfigurationStore>
  FactoryFlowDefinitionHandlers<S>
{
  async fn resolve(
    &self,
    context: &crate::ManagementRequestContext,
    id: FlowDefinitionId,
    version: FlowDefinitionVersion,
    project: ProjectId,
    draft: FactoryFlowDefinitionDraft,
  ) -> Result<FactoryFlowConfiguration, ApplicationError> {
    let choices = crate::factory::authoring::factory_configuration_choices::visible_factory_choices(
      self.store.as_ref(),
      self.policy.as_ref(),
      context,
      project,
    )
    .await?;
    let root = draft.root(id, version)?;
    let root_ref = root.reference();
    let mut pending = root
      .nodes()
      .iter()
      .filter_map(FlowNodeDefinition::subflow_definition)
      .collect::<Vec<_>>();
    let mut seen = BTreeSet::from([root_ref]);
    let mut definitions = vec![root];
    while let Some(reference) = pending.pop() {
      if !seen.insert(reference) {
        continue;
      }
      if seen.len() > octacity_server_factory::MAX_FLOW_DEFINITION_CLOSURE {
        return Err(ApplicationError::invalid());
      }
      crate::factory::authoring::factory_configuration_choices::require_visible_reference(
        self.policy.as_ref(),
        context,
        ManagementResourceKind::FlowDefinition,
        reference.id(),
      )
      .await?;
      // Exact reads also serve history. A new parent additionally needs a live
      // identity; the store rechecks/locks the whole closure at publication.
      self
        .store
        .factory_flow_definition(reference.id(), None)
        .await
        .map_err(|error| match error {
          StoreError::NotFound { .. } => crate::FactoryValidationDiagnostics::unavailable("/root/nodes"),
          other => other.into(),
        })?;
      let published = self
        .store
        .factory_flow_definition(reference.id(), Some(reference.version()))
        .await?;
      if published.project_id != project || published.flow.closure.root() != reference {
        return Err(ApplicationError::invalid());
      }
      for definition in published.flow.closure.definitions() {
        if definition.reference() != reference {
          pending.push(definition.reference());
        }
      }
      definitions.push(
        published
          .flow
          .closure
          .definition(reference)
          .ok_or_else(ApplicationError::invalid)?
          .clone(),
      );
    }
    let flow = FactoryFlowConfiguration::new(
      PinnedFlowDefinitionClosure::new(root_ref, definitions).map_err(|_| ApplicationError::invalid())?,
      draft.limits,
      draft.data_schemas,
      draft.pools,
    )
    .and_then(|flow| match draft.accepted_predecessor {
      Some(predecessor) => flow.with_accepted_predecessor(predecessor),
      None => Ok(flow),
    })
    .and_then(|flow| match draft.issue_snapshot {
      Some(input) => flow.with_issue_snapshot(input),
      None => Ok(flow),
    })
    .map_err(|error| {
      crate::FactoryValidationDiagnostics::flow_validation_error(&error).unwrap_or_else(ApplicationError::invalid)
    })?;
    flow
      .validate_document_size()
      .map_err(crate::FactoryValidationDiagnostics::from_factory_error)?;
    let verifier_builds = crate::factory::authoring::factory_configuration_choices::validate_flow_choices(
      &flow,
      &choices,
      "",
      super::factory_configuration_choices::FlowChoiceValidation::Authoring,
    )?;
    crate::factory::execution::factory_code_sources::validate_project_verifier_environments(
      self.store.as_ref(),
      project,
      &verifier_builds,
    )
    .await?;
    let _ = crate::factory::issue_snapshot::resolve(
      &flow,
      project,
      self.issue_properties.as_deref(),
      self.policy.as_ref(),
      context,
    )
    .await?;
    validate_accepted_predecessor(&flow, project, Some(self.store.as_ref()), self.policy.as_ref(), context).await?;
    crate::factory::validation::factory_verification_supplement::validate_verification_selections(
      &flow,
      project,
      self.verification_inputs.as_deref(),
      crate::FactoryExecutionClock::now(&crate::SystemFactoryExecutionClock)?,
      Some((self.policy.as_ref(), context)),
      Default::default(),
    )
    .await?;
    crate::factory::execution::factory_code_sources::validate_sources(
      &flow.closure,
      project,
      self.repositories.as_deref(),
      self.policy.as_ref(),
      context,
      Default::default(),
    )
    .await?;

    crate::factory::sources::factory_stage_source_update::validate_flow_source_updates(
      &flow,
      self.source_actions.as_deref(),
      context,
      project,
    )
    .await?;
    crate::factory::reporting::factory_issue_status_authoring::validate_flow_issue_status_actions(
      &flow,
      self.issue_status_actions.as_deref(),
      context,
      project,
    )
    .await?;
    crate::factory::reporting::factory_issue_classification_authoring::validate_publication(
      &flow,
      &choices,
      self.issue_properties.as_deref(),
      self.policy.as_ref(),
      context,
      project,
    )
    .await?;
    Ok(flow)
  }
}
#[async_trait]
impl<S: FactoryFlowDefinitionStore + octacity_server_store::FactoryConfigurationStore + 'static>
  crate::ManagementQueryUseCase<ValidateFactoryFlowDefinitionQuery> for FactoryFlowDefinitionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: ValidateFactoryFlowDefinitionQuery,
  ) -> Result<FactoryFlowConfiguration, ApplicationError> {
    let baseline = super::publication_preview_baseline(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::FlowDefinition,
      query.id,
      query.expected_current_version,
      self.store.current_factory_flow_version(query.project_id, query.id),
    )
    .await?;
    let version = baseline
      .map(next_flow_version)
      .transpose()?
      .unwrap_or(FlowDefinitionVersion::INITIAL);
    self
      .resolve(context, query.id, version, query.project_id, query.draft)
      .await
  }
}

/// Resolved immutable graph preview, without publication or mutation.
pub type FactoryFlowDefinitionValidation = FactoryFlowConfiguration;

/// Initial immutable Flow publication with a caller-owned replay identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateFactoryFlowDefinitionCommand {
  /// Stable root identity.
  pub id: FlowDefinitionId,
  /// Owning Project.
  pub project_id: ProjectId,
  /// Complete root draft.
  pub draft: FactoryFlowDefinitionDraft,
  /// Stable transport identity.
  pub idempotency_key: octacity_server_store::IdempotencyKey,
  /// Authoritative server time.
  pub published_at: octacity_server_domain::Timestamp,
}
/// Append the next immutable version of one Flow identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplaceFactoryFlowDefinitionCommand {
  /// Existing identity.
  pub id: FlowDefinitionId,
  /// Version that must still be current.
  pub expected_current_version: FlowDefinitionVersion,
  /// Complete replacement content.
  pub draft: FactoryFlowDefinitionDraft,
  /// Stable transport identity.
  pub idempotency_key: octacity_server_store::IdempotencyKey,
  /// Authoritative server time.
  pub published_at: octacity_server_domain::Timestamp,
}
/// Exact immutable publication outcome.
pub type FactoryFlowDefinitionCommandOutcome = octacity_server_store::FactoryFlowDefinitionMutationOutcome;
impl crate::Command for CreateFactoryFlowDefinitionCommand {
  type Outcome = FactoryFlowDefinitionCommandOutcome;
}
impl crate::Command for ReplaceFactoryFlowDefinitionCommand {
  type Outcome = FactoryFlowDefinitionCommandOutcome;
}
impl ManagementAuthorizationTarget for CreateFactoryFlowDefinitionCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping = ValidateFactoryFlowDefinitionQuery::AUTHORIZATION;
  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FlowDefinition,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}
impl ManagementAuthorizationTarget for ReplaceFactoryFlowDefinitionCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::Publish, ManagementResourceKind::FlowDefinition);
  fn management_resource(&self) -> ManagementResourceResult {
    crate::management_security::instance_resource(ManagementResourceKind::FlowDefinition, self.id)
  }
}
/// Reads the current or one exact immutable Flow version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GetFactoryFlowDefinitionQuery {
  /// Stable root identity.
  pub id: FlowDefinitionId,
  /// Exact version, or the current version when absent.
  pub version: Option<FlowDefinitionVersion>,
}
impl Query for GetFactoryFlowDefinitionQuery {
  type Outcome = octacity_server_store::PublishedFactoryFlowDefinition;
}
impl ManagementAuthorizationTarget for GetFactoryFlowDefinitionQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::View, ManagementResourceKind::FlowDefinition);
  fn management_resource(&self) -> ManagementResourceResult {
    crate::management_security::instance_resource(ManagementResourceKind::FlowDefinition, self.id)
  }
}
/// Bounded visible Flow definitions, also used as exact subflow choices.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListProjectFactoryFlowDefinitionsQuery {
  /// Owning Project.
  pub project_id: ProjectId,
  /// Exclusive composite creation position.
  pub after: Option<octacity_server_store::FlowDefinitionPagePosition>,
  /// Positive bounded page size.
  pub limit: u16,
}
impl Query for ListProjectFactoryFlowDefinitionsQuery {
  type Outcome = octacity_server_store::FactoryFlowDefinitionPage;
}
impl ManagementAuthorizationTarget for ListProjectFactoryFlowDefinitionsQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::View,
    ManagementResourceKind::FlowDefinition,
    ManagementResourceKind::Project,
  );
  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FlowDefinition,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}
fn draft_digest(
  draft: &FactoryFlowDefinitionDraft,
) -> Result<octacity_server_factory::FactoryDigest, ApplicationError> {
  Ok(octacity_server_factory::FactoryDigest::sha256(
    "octacity.factory.flow-draft.v1",
    &[&serde_json::to_vec(draft).map_err(|_| ApplicationError::invalid())?],
  ))
}
fn next_flow_version(current: FlowDefinitionVersion) -> Result<FlowDefinitionVersion, ApplicationError> {
  current
    .get()
    .checked_add(1)
    .and_then(|next| FlowDefinitionVersion::new(next).ok())
    .ok_or_else(ApplicationError::invalid)
}
#[async_trait]
impl<S: FactoryFlowDefinitionStore + octacity_server_store::FactoryConfigurationStore + 'static>
  crate::ManagementCommandUseCase<CreateFactoryFlowDefinitionCommand> for FactoryFlowDefinitionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_command(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    command: CreateFactoryFlowDefinitionCommand,
  ) -> Result<FactoryFlowDefinitionCommandOutcome, ApplicationError> {
    let digest = draft_digest(&command.draft)?;
    let probe = octacity_server_store::ReplayFactoryFlowDefinition {
      id: command.id,
      project_id: Some(command.project_id),
      expected_current_version: None,
      intent_digest: digest,
      idempotency_key: command.idempotency_key.clone(),
    };
    if let Some(outcome) = self
      .store
      .replay_factory_flow_definition(crate::management_security::audited_mutation(context, probe)?)
      .await?
    {
      return Ok(outcome);
    }
    let flow = self
      .resolve(
        context,
        command.id,
        FlowDefinitionVersion::INITIAL,
        command.project_id,
        command.draft,
      )
      .await?;
    Ok(
      self
        .store
        .publish_factory_flow_definition(crate::management_security::audited_mutation(
          context,
          octacity_server_store::PublishFactoryFlowDefinition {
            intent_digest: digest,
            publication: octacity_server_store::PublishedFactoryFlowDefinition {
              project_id: command.project_id,
              flow,
              published_at: command.published_at,
            },
            expected_current_version: None,
            idempotency_key: command.idempotency_key,
          },
        )?)
        .await?,
    )
  }
}
#[async_trait]
impl<S: FactoryFlowDefinitionStore + octacity_server_store::FactoryConfigurationStore + 'static>
  crate::ManagementCommandUseCase<ReplaceFactoryFlowDefinitionCommand> for FactoryFlowDefinitionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_command(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    command: ReplaceFactoryFlowDefinitionCommand,
  ) -> Result<FactoryFlowDefinitionCommandOutcome, ApplicationError> {
    let digest = draft_digest(&command.draft)?;
    let probe = octacity_server_store::ReplayFactoryFlowDefinition {
      id: command.id,
      project_id: None,
      expected_current_version: Some(command.expected_current_version),
      intent_digest: digest,
      idempotency_key: command.idempotency_key.clone(),
    };
    if let Some(outcome) = self
      .store
      .replay_factory_flow_definition(crate::management_security::audited_mutation(context, probe)?)
      .await?
    {
      return Ok(outcome);
    }
    let current = self.store.factory_flow_definition(command.id, None).await?;
    if current.flow.closure.root().version() != command.expected_current_version {
      return Err(ApplicationError::PreconditionFailed);
    }
    let version = next_flow_version(command.expected_current_version)?;
    let flow = self
      .resolve(context, command.id, version, current.project_id, command.draft)
      .await?;
    Ok(
      self
        .store
        .publish_factory_flow_definition(crate::management_security::audited_mutation(
          context,
          octacity_server_store::PublishFactoryFlowDefinition {
            intent_digest: digest,
            publication: octacity_server_store::PublishedFactoryFlowDefinition {
              project_id: current.project_id,
              flow,
              published_at: command.published_at,
            },
            expected_current_version: Some(command.expected_current_version),
            idempotency_key: command.idempotency_key,
          },
        )?)
        .await?,
    )
  }
}
#[async_trait]
impl<S: FactoryFlowDefinitionStore + octacity_server_store::FactoryConfigurationStore + 'static>
  crate::ManagementQueryUseCase<GetFactoryFlowDefinitionQuery> for FactoryFlowDefinitionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: GetFactoryFlowDefinitionQuery,
  ) -> Result<octacity_server_store::PublishedFactoryFlowDefinition, ApplicationError> {
    Ok(self.store.factory_flow_definition(query.id, query.version).await?)
  }
}
#[async_trait]
impl<S: FactoryFlowDefinitionStore + octacity_server_store::FactoryConfigurationStore + 'static>
  crate::ManagementQueryUseCase<ListProjectFactoryFlowDefinitionsQuery> for FactoryFlowDefinitionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: ListProjectFactoryFlowDefinitionsQuery,
  ) -> Result<octacity_server_store::FactoryFlowDefinitionPage, ApplicationError> {
    if query.limit == 0 || query.limit > octacity_server_store::MAX_FACTORY_CONFIGURATION_PAGE_SIZE {
      return Err(ApplicationError::invalid());
    }
    Ok(
      self
        .store
        .list_factory_flow_definitions(
          query.project_id,
          query.after,
          query.limit,
          grant
            .visibility_for::<ListProjectFactoryFlowDefinitionsQuery>()
            .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?,
        )
        .await?,
    )
  }
}
