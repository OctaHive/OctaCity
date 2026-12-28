use std::sync::Arc;

use async_trait::async_trait;
use octacity_server_domain::{
  BuildConfigurationId, BuildConfigurationVersion, ProjectId, ProjectPolicyVersion, Timestamp, TriggerId,
  TriggerVersion,
};
use octacity_server_store::{
  CreateTriggerDefinition, DefinitionStore, IdempotencyKey, ListProjectTriggerDefinitions, PublishProjectPolicy,
  TriggerDefinitionDiscoveryStore,
};
use octacity_server_trigger::TriggerKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
  ApplicationError, Command, CommandTransaction, ListProjectTriggerDefinitionsQuery, ManagementAction,
  ManagementAuthorizationMapping, ManagementAuthorizationTarget, ManagementResourceKind, ManagementResourceResult,
  MutationDisposition, ProjectPolicyDefinition, Query, TriggerDefinitionPageProjection,
  management_security::{audited_mutation, instance_resource, owned_collection_resource},
};

/// Publishes exactly the next immutable policy version for one Project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishProjectPolicyCommand {
  /// Project that owns the policy.
  pub project_id: ProjectId,
  /// Current version expected by the caller, or `None` for initial publication.
  pub expected_current_version: Option<ProjectPolicyVersion>,
  /// Strict typed policy-directive document.
  pub policy: ProjectPolicyDefinition,
  /// Stable replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Authoritative publication time.
  pub published_at: Timestamp,
}

/// Reads the current local definition and effective limits from one policy lineage snapshot.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GetProjectPolicyQuery {
  /// Project whose current policy is requested.
  pub project_id: ProjectId,
}

/// Current publication plus its inherited effective policy, never an old mutation receipt.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectPolicySnapshot {
  /// Project that owns the local definition.
  pub project_id: ProjectId,
  /// Exact local version for conditional publication.
  pub version: ProjectPolicyVersion,
  /// Complete local directives, including operator changes.
  pub definition: ProjectPolicyDefinition,
  /// Effective ceilings resolved from the same immutable lineage read.
  pub effective: crate::EffectiveProjectPolicy,
}

impl Query for GetProjectPolicyQuery {
  type Outcome = ProjectPolicySnapshot;
}

impl ManagementAuthorizationTarget for GetProjectPolicyQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::View,
    ManagementResourceKind::ProjectPolicy,
    ManagementResourceKind::Project,
  );

  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::ProjectPolicy,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}

/// Reads environment bindings from the exact policy version pinned by a Build.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GetProjectEnvironmentBindingsQuery {
  /// Project that owns the policy.
  pub project_id: ProjectId,
  /// Immutable Project policy version that supplies the bindings.
  pub version: ProjectPolicyVersion,
}

impl Query for GetProjectEnvironmentBindingsQuery {
  type Outcome = octacity_server_store::ProjectEnvironmentBindings;
}

impl ManagementAuthorizationTarget for GetProjectEnvironmentBindingsQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = GetProjectPolicyQuery::AUTHORIZATION;

  fn management_resource(&self) -> ManagementResourceResult {
    GetProjectPolicyQuery {
      project_id: self.project_id,
    }
    .management_resource()
  }
}

#[async_trait]
impl<S: octacity_server_store::ConfigurationStore + 'static>
  crate::ManagementQueryUseCase<GetProjectEnvironmentBindingsQuery> for DefinitionHandlers<S>
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _: &crate::ManagementRequestContext,
    _: &crate::ManagementAuthorizationGrant,
    query: GetProjectEnvironmentBindingsQuery,
  ) -> Result<octacity_server_store::ProjectEnvironmentBindings, Self::Error> {
    Ok(
      self
        .store
        .project_environment_bindings(query.project_id, query.version)
        .await?,
    )
  }
}

#[async_trait]
impl<S: octacity_server_store::ProjectPolicyStore + 'static> crate::ManagementQueryUseCase<GetProjectPolicyQuery>
  for DefinitionHandlers<S>
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _: &crate::ManagementRequestContext,
    _: &crate::ManagementAuthorizationGrant,
    query: GetProjectPolicyQuery,
  ) -> Result<ProjectPolicySnapshot, Self::Error> {
    let layers = self
      .store
      .project_policy_lineage(query.project_id)
      .await?
      .into_iter()
      .map(|document| {
        Ok(crate::ProjectPolicyLayer {
          project_id: document.project_id,
          parent_id: document.parent_id,
          version: document.version,
          definition: serde_json::from_value(document.policy).map_err(|_| ApplicationError::unavailable())?,
        })
      })
      .collect::<Result<Vec<_>, ApplicationError>>()?;
    let current = layers
      .last()
      .filter(|row| row.project_id == query.project_id)
      .ok_or_else(ApplicationError::unavailable)?;
    Ok(ProjectPolicySnapshot {
      project_id: current.project_id,
      version: current.version,
      definition: current.definition.clone(),
      effective: crate::resolve_project_policy(&layers).map_err(|_| ApplicationError::unavailable())?,
    })
  }
}

/// Creates one immutable Trigger definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateTriggerDefinitionCommand {
  /// Stable Trigger identity.
  pub id: TriggerId,
  /// Initial immutable Trigger version.
  pub version: TriggerVersion,
  /// Target Build Configuration identity.
  pub configuration_id: BuildConfigurationId,
  /// Exact target Build Configuration version.
  pub configuration_version: BuildConfigurationVersion,
  /// Normalized Trigger origin.
  pub kind: TriggerKind,
  /// Whether new occurrences may be accepted.
  pub enabled: bool,
  /// Strict kind-specific definition document.
  pub definition: Value,
  /// Stable replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Authoritative creation time.
  pub created_at: Timestamp,
}

/// Reads one exact immutable manual Trigger definition version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GetManualTriggerDefinitionQuery {
  /// Stable Trigger identity.
  pub trigger_id: TriggerId,
  /// Exact immutable Trigger version.
  pub version: TriggerVersion,
}

/// Exact manual Trigger definition exposed by the application boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManualTriggerDefinitionProjection {
  /// Stable Trigger identity.
  pub trigger_id: TriggerId,
  /// Exact immutable Trigger version.
  pub version: TriggerVersion,
  /// Target Build Configuration identity.
  pub configuration_id: BuildConfigurationId,
  /// Exact immutable Build Configuration version.
  pub configuration_version: BuildConfigurationVersion,
  /// Whether new occurrences may be accepted.
  pub enabled: bool,
  /// Bounded, credential-free definition document.
  pub definition: Value,
  /// Authoritative creation time.
  pub created_at: Timestamp,
}

/// Result of publishing one Project policy version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectPolicyCommandOutcome {
  /// Whether the mutation was applied or replayed.
  pub disposition: MutationDisposition,
  /// Project that owns the policy.
  pub project_id: ProjectId,
  /// Exact published version.
  pub version: ProjectPolicyVersion,
}

/// Result of creating one Trigger definition.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TriggerDefinitionCommandOutcome {
  /// Whether the mutation was applied or replayed.
  pub disposition: MutationDisposition,
  /// Stable Trigger identity.
  pub trigger_id: TriggerId,
  /// Exact immutable version.
  pub version: TriggerVersion,
}

impl Command for PublishProjectPolicyCommand {
  type Outcome = ProjectPolicyCommandOutcome;
}

impl ManagementAuthorizationTarget for PublishProjectPolicyCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::Publish,
    ManagementResourceKind::ProjectPolicy,
    ManagementResourceKind::Project,
  );

  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::ProjectPolicy,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}

impl Command for CreateTriggerDefinitionCommand {
  type Outcome = TriggerDefinitionCommandOutcome;
}

impl ManagementAuthorizationTarget for CreateTriggerDefinitionCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::Create,
    ManagementResourceKind::Trigger,
    ManagementResourceKind::BuildConfiguration,
  );

  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::Trigger,
      ManagementResourceKind::BuildConfiguration,
      self.configuration_id,
    )
  }
}

impl Query for GetManualTriggerDefinitionQuery {
  type Outcome = ManualTriggerDefinitionProjection;
}

impl ManagementAuthorizationTarget for GetManualTriggerDefinitionQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::View, ManagementResourceKind::Trigger);

  fn management_resource(&self) -> ManagementResourceResult {
    instance_resource(ManagementResourceKind::Trigger, self.trigger_id)
  }
}

/// Typed policy and Trigger-definition command handlers backed by one narrow port.
pub struct DefinitionHandlers<S> {
  store: Arc<S>,
}

impl<S> DefinitionHandlers<S> {
  /// Creates handlers from a backend-neutral definition store.
  pub fn new(store: Arc<S>) -> Self {
    Self { store }
  }
}

#[async_trait]
impl<S> CommandTransaction<PublishProjectPolicyCommand> for S
where
  S: DefinitionStore + 'static,
{
  type Error = ApplicationError;

  async fn commit_command(
    &self,
    context: &crate::ManagementRequestContext,
    command: PublishProjectPolicyCommand,
  ) -> Result<ProjectPolicyCommandOutcome, Self::Error> {
    let policy = serde_json::to_value(command.policy).map_err(|_| ApplicationError::unavailable())?;
    let outcome = self
      .publish_project_policy(audited_mutation(
        context,
        PublishProjectPolicy {
          project_id: command.project_id,
          expected_current_version: command.expected_current_version,
          policy,
          idempotency_key: command.idempotency_key,
          published_at: command.published_at,
        },
      )?)
      .await?;
    Ok(ProjectPolicyCommandOutcome {
      disposition: outcome.disposition.into(),
      project_id: outcome.project_id,
      version: outcome.version,
    })
  }
}

#[async_trait]
impl<S> crate::ManagementCommandUseCase<PublishProjectPolicyCommand> for DefinitionHandlers<S>
where
  S: DefinitionStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_command(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    command: PublishProjectPolicyCommand,
  ) -> Result<ProjectPolicyCommandOutcome, Self::Error> {
    self.store.commit_command(context, command).await
  }
}

#[async_trait]
impl<S> CommandTransaction<CreateTriggerDefinitionCommand> for S
where
  S: DefinitionStore + 'static,
{
  type Error = ApplicationError;

  async fn commit_command(
    &self,
    context: &crate::ManagementRequestContext,
    command: CreateTriggerDefinitionCommand,
  ) -> Result<TriggerDefinitionCommandOutcome, Self::Error> {
    if command.kind == TriggerKind::Internal {
      serde_json::from_value::<crate::InternalTriggerDefinition>(command.definition.clone())
        .map_err(|_| ApplicationError::invalid())?;
    }
    let outcome = self
      .create_trigger_definition(audited_mutation(
        context,
        CreateTriggerDefinition {
          id: command.id,
          version: command.version,
          configuration_id: command.configuration_id,
          configuration_version: command.configuration_version,
          kind: command.kind,
          enabled: command.enabled,
          definition: command.definition,
          idempotency_key: command.idempotency_key,
          created_at: command.created_at,
        },
      )?)
      .await?;
    Ok(TriggerDefinitionCommandOutcome {
      disposition: outcome.disposition.into(),
      trigger_id: outcome.trigger_id,
      version: outcome.version,
    })
  }
}

#[async_trait]
impl<S> crate::ManagementCommandUseCase<CreateTriggerDefinitionCommand> for DefinitionHandlers<S>
where
  S: DefinitionStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_command(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    command: CreateTriggerDefinitionCommand,
  ) -> Result<TriggerDefinitionCommandOutcome, Self::Error> {
    self.store.commit_command(context, command).await
  }
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<ListProjectTriggerDefinitionsQuery> for DefinitionHandlers<S>
where
  S: TriggerDefinitionDiscoveryStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: ListProjectTriggerDefinitionsQuery,
  ) -> Result<TriggerDefinitionPageProjection, Self::Error> {
    let page = self
      .store
      .list_project_trigger_definitions(ListProjectTriggerDefinitions::new(
        query.page().project_id(),
        query.page().after().copied(),
        query.page().limit(),
        grant
          .visibility_for::<ListProjectTriggerDefinitionsQuery>()
          .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?,
      )?)
      .await?;
    Ok(TriggerDefinitionPageProjection {
      items: page.items.into_iter().map(Into::into).collect(),
      next_cursor: page.next_cursor,
    })
  }
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<GetManualTriggerDefinitionQuery> for DefinitionHandlers<S>
where
  S: DefinitionStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: GetManualTriggerDefinitionQuery,
  ) -> Result<ManualTriggerDefinitionProjection, Self::Error> {
    let record = self
      .store
      .manual_trigger_definition(query.trigger_id, query.version)
      .await?;
    Ok(ManualTriggerDefinitionProjection {
      trigger_id: record.id,
      version: record.version,
      configuration_id: record.configuration_id,
      configuration_version: record.configuration_version,
      enabled: record.enabled,
      definition: record.definition,
      created_at: record.created_at,
    })
  }
}
