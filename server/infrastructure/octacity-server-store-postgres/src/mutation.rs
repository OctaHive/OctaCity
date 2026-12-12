use octacity_server_domain::{EntityKind, Timestamp};
use octacity_server_store::{
  AuditActorKind, AuditMetadata, ManagementSecurityScope, MutationAuditContext, StoreError, TriggerReplayNamespace,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use sqlx::{PgPool, Postgres, Transaction, types::Json};
use uuid::Uuid;

const PENDING_OUTCOME: &str = "pending";
const STORED_OUTCOME_SCHEMA_VERSION: u16 = 1;
const AGENT_SECURITY_SCOPE: &str = "legacy-agent-data-plane";
const ADAPTER_SECURITY_SCOPE: &str = "legacy-adapter-data-plane";
const TRIGGER_SECURITY_SCOPE: &str = "legacy-trigger-data-plane";
const WORKER_SECURITY_SCOPE: &str = "legacy-worker-data-plane";

enum MutationNamespace {
  Management(ManagementSecurityScope),
  NonManagement(NonManagementMutationClass),
}

#[derive(Clone, Copy)]
enum NonManagementMutationClass {
  Agent,
  Adapter,
  Trigger,
  Worker,
}

impl MutationNamespace {
  fn persisted_scope(&self) -> &str {
    match self {
      Self::Management(scope) => scope.as_str(),
      Self::NonManagement(NonManagementMutationClass::Agent) => AGENT_SECURITY_SCOPE,
      Self::NonManagement(NonManagementMutationClass::Adapter) => ADAPTER_SECURITY_SCOPE,
      Self::NonManagement(NonManagementMutationClass::Trigger) => TRIGGER_SECURITY_SCOPE,
      Self::NonManagement(NonManagementMutationClass::Worker) => WORKER_SECURITY_SCOPE,
    }
  }
}

pub(crate) struct MutationIdentity {
  pub(crate) kind: MutationKind,
  namespace: MutationNamespace,
  pub(crate) key: String,
  pub(crate) request_digest: [u8; 32],
  pub(crate) occurred_at: Timestamp,
  pub(crate) conflict_entity: EntityKind,
  pub(crate) request_identity: String,
  pub(crate) deadline: Option<std::time::Instant>,
}

impl MutationIdentity {
  pub(crate) fn new_non_management<T: Serialize>(
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request: &T,
  ) -> Result<Self, StoreError> {
    Self::new_in_namespace(
      MutationNamespace::NonManagement(kind.non_management_class()),
      kind,
      key,
      occurred_at,
      conflict_entity,
      request,
    )
  }

  fn new_in_namespace<T: Serialize>(
    namespace: MutationNamespace,
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request: &T,
  ) -> Result<Self, StoreError> {
    let encoded = serde_json::to_vec(request).map_err(|_| StoreError::Unavailable)?;
    let mut digest = Sha256::new();
    digest.update(kind.digest_version());
    digest.update(encoded);
    let request_identity = format!("{}:{}", kind.scope(), key);
    Ok(Self {
      kind,
      namespace,
      key,
      request_digest: digest.finalize().into(),
      occurred_at,
      conflict_entity,
      request_identity,
      deadline: None,
    })
  }

  /// Builds the identity of a management mutation in the security scope that
  /// the application accepted for this request.
  pub(crate) fn new_management<T: Serialize>(
    audit: &MutationAuditContext,
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request: &T,
  ) -> Result<Self, StoreError> {
    Self::new_in_namespace(
      MutationNamespace::Management(audit.security_scope().clone()),
      kind,
      key,
      occurred_at,
      conflict_entity,
      request,
    )
  }

  /// Builds a read-only replay identity when the accepted management scope is
  /// already part of the immutable probe and no audit fact will be written.
  pub(crate) fn new_management_replay<T: Serialize>(
    security_scope: &ManagementSecurityScope,
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request: &T,
  ) -> Result<Self, StoreError> {
    Self::new_in_namespace(
      MutationNamespace::Management(security_scope.clone()),
      kind,
      key,
      occurred_at,
      conflict_entity,
      request,
    )
  }

  pub(crate) fn new_management_with_request_identity<T: Serialize>(
    audit: &MutationAuditContext,
    kind: MutationKind,
    key: String,
    request_identity: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request: &T,
  ) -> Result<Self, StoreError> {
    let mut identity = Self::new_management(audit, kind, key, occurred_at, conflict_entity, request)?;
    identity.request_identity = request_identity;
    Ok(identity)
  }

  pub(crate) fn with_non_management_digest(
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request_digest: [u8; 32],
  ) -> Self {
    Self::with_digest_in_namespace(
      MutationNamespace::NonManagement(kind.non_management_class()),
      kind,
      key,
      occurred_at,
      conflict_entity,
      request_digest,
    )
  }

  fn with_digest_in_namespace(
    namespace: MutationNamespace,
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request_digest: [u8; 32],
  ) -> Self {
    let request_identity = format!("{}:{}", kind.scope(), key);
    Self {
      kind,
      namespace,
      key,
      request_digest,
      occurred_at,
      conflict_entity,
      request_identity,
      deadline: None,
    }
  }

  pub(crate) fn with_management_digest(
    audit: &MutationAuditContext,
    kind: MutationKind,
    key: String,
    occurred_at: Timestamp,
    conflict_entity: EntityKind,
    request_digest: [u8; 32],
  ) -> Self {
    Self::with_digest_in_namespace(
      MutationNamespace::Management(audit.security_scope().clone()),
      kind,
      key,
      occurred_at,
      conflict_entity,
      request_digest,
    )
  }

  pub(crate) fn persisted_security_scope(&self) -> &str {
    self.namespace.persisted_scope()
  }
}

pub(crate) fn trigger_replay_security_scope(namespace: &TriggerReplayNamespace) -> &str {
  match namespace {
    TriggerReplayNamespace::Management(scope) => scope.as_str(),
    TriggerReplayNamespace::NonManagement => TRIGGER_SECURITY_SCOPE,
  }
}

pub(crate) struct MutationFacts {
  actor_kind: AuditActorKind,
  actor_identity: Option<String>,
  request_identity: Option<String>,
  target_identity: String,
  safe_metadata: Value,
  outbox_payload: Value,
  attention: Option<crate::operations::operator_attention::TargetAttentionChange>,
}

#[derive(Debug, Eq, PartialEq)]
pub(crate) enum NonManagementActor {
  Agent(String),
  Trigger(String),
  Adapter(String),
  Worker(String),
}

impl NonManagementActor {
  fn into_parts(self) -> (AuditActorKind, String) {
    match self {
      Self::Agent(identity) => (AuditActorKind::Agent, identity),
      Self::Trigger(identity) => (AuditActorKind::Trigger, identity),
      Self::Adapter(identity) => (AuditActorKind::Adapter, identity),
      Self::Worker(identity) => (AuditActorKind::Worker, identity),
    }
  }
}

impl MutationFacts {
  /// Builds mutation evidence from the management actor accepted by the
  /// application layer. Keeping this translation at the transaction boundary
  /// prevents individual adapters from selecting or replacing that actor.
  pub(crate) fn management(
    audit: &MutationAuditContext,
    target_identity: String,
    safe_metadata: Value,
    outbox_payload: Value,
  ) -> Self {
    Self {
      actor_kind: audit.actor().kind,
      actor_identity: audit.actor().identity.clone(),
      request_identity: Some(audit.request_identity().to_owned()),
      target_identity,
      safe_metadata,
      outbox_payload,
      attention: None,
    }
  }

  /// Builds evidence for an actor established by a non-management protocol.
  pub(crate) fn non_management(
    actor: NonManagementActor,
    target_identity: String,
    safe_metadata: Value,
    outbox_payload: Value,
  ) -> Self {
    let (actor_kind, actor_identity) = actor.into_parts();
    Self {
      actor_kind,
      actor_identity: Some(actor_identity),
      request_identity: None,
      target_identity,
      safe_metadata,
      outbox_payload,
      attention: None,
    }
  }

  pub(crate) fn with_attention(mut self, change: crate::operations::operator_attention::TargetAttentionChange) -> Self {
    self.attention = Some(change);
    self
  }
}

pub(crate) struct AdditionalAuditFact {
  pub(crate) actor_kind: AuditActorKind,
  pub(crate) actor_identity: Option<String>,
  pub(crate) operation: &'static str,
  pub(crate) target_kind: &'static str,
  pub(crate) target_identity: String,
  pub(crate) safe_metadata: Value,
}

#[derive(Clone, Copy)]
pub(crate) enum MutationKind {
  CreateProject,
  RenameProject,
  MoveProject,
  DeleteProject,
  PublishProjectPolicy,
  CreateIssue,
  AppendIssueComment,
  AttachIssueCodeReview,
  ObserveIssueCodeReview,
  AttachIssueSource,
  PublishIssueSourceMapping,
  ResolveIssueSourceConflict,
  ImportIssueSource,
  RefreshIssueSource,
  ObserveIssueSource,
  SetIssueSourcePull,
  RequestIssueExecution,
  AssociateIssueWork,
  BackfillIssueWork,
  SetIssueContentRetention,
  ReserveProjectTextInput,
  AdoptIssueWorkflow,
  EditIssue,
  EditIssuePlanning,
  EditIssueMaterials,
  ApplyIssueClassification,
  TransitionIssue,
  PublishIssueWorkflow,
  PublishIssueProperties,
  SelectDefaultIssueWorkflow,
  CreateAgentPool,
  PublishAgentPoolVersion,
  DeleteAgentPool,
  ReassignAgentPool,
  DrainAgent,
  SetAgentEnabled,
  CreatePipeline,
  PublishPipelineVersion,
  CreateRepository,
  PublishRepositoryVersion,
  CreateBuildConfiguration,
  PublishBuildConfigurationVersion,
  PublishFactoryFlowDefinition,
  PublishFactoryRoleProfiles,
  PublishFactoryRuntimeSettings,
  PublishFactoryProjectPolicy,
  ProvisionFactoryProjectPolicies,
  SelectFactoryProjectPolicyDefaults,
  DeleteFactoryRole,
  DeleteFactoryDefinition,
  ReserveProjectSkillImport,
  PublishProjectSkillImport,
  PublishProjectDocument,
  PublishIntegrationConnection,
  PublishIntegrationProjectAccess,
  PublishWorkSourceConfiguration,
  PublishIssueSourceImport,
  BeginIntegrationAdministration,
  CompleteIntegrationAdministration,
  AbandonIntegrationPreparation,
  CreateFactoryConfiguration,
  ReplaceFactoryConfiguration,
  AdmitFactoryWork,
  ControlFactoryRun,
  CreateTriggerDefinition,
  PublishInternalTriggerVersion,
  CreateUnmanagedWebhook,
  CreateManagedWebhook,
  EnqueueManagedWebhookOperation,
  CompleteManagedWebhookCreate,
  ObserveManagedWebhook,
  RotateManagedWebhook,
  DeleteManagedWebhook,
  CreateSchedule,
  ReserveTriggerEvaluation,
  AcceptTrigger,
  SuppressTrigger,
  ClaimReadyJob,
  RenewLease,
  RecoverExpiredLease,
  AppendJobEvents,
  CompleteJob,
  FailLeaseAssignment,
  CancelBuild,
  CancelFactoryBuild,
  RetryBuild,
  IssueAgentEnrollment,
  RegisterAgent,
  RevokeAgentEnrollment,
  RevokeAgentRegistration,
  PlaceBuildResultHold,
  ReleaseBuildResultHold,
}

impl MutationKind {
  const fn non_management_class(self) -> NonManagementMutationClass {
    match self {
      Self::ClaimReadyJob | Self::RenewLease | Self::AppendJobEvents | Self::CompleteJob | Self::RegisterAgent => {
        NonManagementMutationClass::Agent
      }
      Self::CompleteManagedWebhookCreate
      | Self::ObserveManagedWebhook
      | Self::RotateManagedWebhook
      | Self::DeleteManagedWebhook => NonManagementMutationClass::Adapter,
      Self::AcceptTrigger | Self::SuppressTrigger => NonManagementMutationClass::Trigger,
      Self::RecoverExpiredLease | Self::FailLeaseAssignment | Self::CancelFactoryBuild | Self::BackfillIssueWork => {
        NonManagementMutationClass::Worker
      }
      _ => panic!("management mutation kind cannot use a non-management namespace"),
    }
  }

  const fn metadata(self) -> MutationMetadata {
    macro_rules! metadata {
      ($digest:literal, $scope:literal, $target:literal, $topic:literal) => {
        MutationMetadata {
          digest_version: $digest,
          scope: $scope,
          target_kind: $target,
          outbox_topic: $topic,
        }
      };
    }
    match self {
      Self::CreateProject => metadata!(
        b"octacity.create-project.v1\0",
        "create-project",
        "project",
        "project.created"
      ),
      Self::RenameProject => metadata!(
        b"octacity.rename-project.v1\0",
        "rename-project",
        "project",
        "project.renamed"
      ),
      Self::MoveProject => metadata!(
        b"octacity.move-project.v1\0",
        "move-project",
        "project",
        "project.moved"
      ),
      Self::DeleteProject => metadata!(
        b"octacity.delete-project.v1\0",
        "delete-project",
        "project",
        "project.deleted"
      ),
      Self::SelectDefaultIssueWorkflow => metadata!(
        b"octacity.select-default-issue-workflow.v1\0",
        "select-default-issue-workflow",
        "project",
        "issue-workflow.default-selected"
      ),
      Self::PublishIssueProperties => metadata!(
        b"octacity.publish-issue-properties.v1\0",
        "publish-issue-properties",
        "project",
        "issue-properties.published"
      ),
      Self::ApplyIssueClassification => metadata!(
        b"octacity.apply-issue-classification.v1\0",
        "apply-issue-classification",
        "issue",
        "issue.classification-applied"
      ),
      Self::EditIssuePlanning => metadata!(
        b"octacity.edit-issue-planning.v1\0",
        "edit-issue-planning",
        "issue",
        "issue.planning-edited"
      ),
      Self::EditIssueMaterials => metadata!(
        b"octacity.edit-issue-materials.v1\0",
        "edit-issue-materials",
        "issue",
        "issue.materials-edited"
      ),
      Self::EditIssue => metadata!(b"octacity.edit-issue.v1\0", "edit-issue", "issue", "issue.edited"),
      Self::TransitionIssue => metadata!(
        b"octacity.transition-issue.v1\0",
        "transition-issue",
        "issue",
        "issue.transitioned"
      ),
      Self::AdoptIssueWorkflow => metadata!(
        b"octacity.adopt-issue-workflow.v1\0",
        "adopt-issue-workflow",
        "issue",
        "issue.workflow-adopted"
      ),
      Self::AttachIssueCodeReview => metadata!(
        b"octacity.attach-issue-code-review.v1\0",
        "attach-issue-code-review",
        "issue",
        "issue.code-review-attached"
      ),
      Self::ObserveIssueCodeReview => metadata!(
        b"octacity.observe-issue-code-review.v1\0",
        "observe-issue-code-review",
        "issue",
        "issue.code-review-observed"
      ),
      Self::AppendIssueComment => metadata!(
        b"octacity.append-issue-comment.v1\0",
        "append-issue-comment",
        "issue",
        "issue.comment-appended"
      ),
      Self::CreateIssue => metadata!(b"octacity.create-issue.v1\0", "create-issue", "issue", "issue.created"),
      Self::AttachIssueSource => metadata!(
        b"octacity.attach-issue-source.v1\0",
        "attach-issue-source",
        "issue",
        "issue.source-attached"
      ),
      Self::ResolveIssueSourceConflict => metadata!(
        b"octacity.resolve-issue-source-conflict.v1\0",
        "resolve-issue-source-conflict",
        "issue",
        "issue.source-conflict-resolved"
      ),
      Self::PublishIssueSourceMapping => metadata!(
        b"octacity.publish-issue-source-mapping.v1\0",
        "publish-issue-source-mapping",
        "issue",
        "issue.source-mapping-published"
      ),
      Self::SetIssueSourcePull => metadata!(
        b"octacity.set-issue-source-pull.v1\0",
        "set-issue-source-pull",
        "issue",
        "issue.source-pull-configured"
      ),
      Self::RefreshIssueSource => metadata!(
        b"octacity.refresh-issue-source.v1\0",
        "refresh-issue-source",
        "issue",
        "issue.source-refreshed"
      ),
      Self::ObserveIssueSource => metadata!(
        b"octacity.observe-issue-source.v1\0",
        "observe-issue-source",
        "issue",
        "issue.source-refreshed"
      ),
      Self::ImportIssueSource => metadata!(
        b"octacity.import-issue-source.v1\0",
        "import-issue-source",
        "issue",
        "issue.source-imported"
      ),
      Self::RequestIssueExecution => metadata!(
        b"octacity.request-issue-execution.v1\0",
        "request-issue-execution",
        "issue",
        "issue.execution-requested"
      ),
      Self::SetIssueContentRetention => metadata!(
        b"octacity.set-issue-content-retention.v1\0",
        "set-issue-content-retention",
        "issue",
        "issue.content-retention-configured"
      ),
      Self::BackfillIssueWork => metadata!(
        b"octacity.backfill-issue-work.v1\0",
        "backfill-issue-work",
        "issue",
        "issue.work-backfilled"
      ),
      Self::AssociateIssueWork => metadata!(
        b"octacity.associate-issue-work.v1\0",
        "associate-issue-work",
        "issue",
        "issue.work-associated"
      ),
      Self::ReserveProjectTextInput => metadata!(
        b"octacity.reserve-project-text-input.v1\0",
        "reserve-project-text-input",
        "project",
        "factory.project-inputs-reserved"
      ),
      Self::PublishIssueWorkflow => metadata!(
        b"octacity.publish-issue-workflow.v1\0",
        "publish-issue-workflow",
        "issue_workflow",
        "issue-workflow.published"
      ),
      Self::PublishProjectPolicy => metadata!(
        b"octacity.publish-project-policy.v1\0",
        "publish-project-policy",
        "project_policy",
        "project-policy.version-published"
      ),
      Self::CreateAgentPool => metadata!(
        b"octacity.create-agent-pool.v1\0",
        "create-agent-pool",
        "pool",
        "agent-pool.created"
      ),
      Self::PublishAgentPoolVersion => metadata!(
        b"octacity.publish-agent-pool-version.v1\0",
        "publish-agent-pool-version",
        "pool",
        "agent-pool.version-published"
      ),
      Self::DeleteAgentPool => metadata!(
        b"octacity.delete-agent-pool.v1\0",
        "delete-agent-pool",
        "pool",
        "agent-pool.deleted"
      ),
      Self::ReassignAgentPool => metadata!(
        b"octacity.reassign-agent-pool.v1\0",
        "reassign-agent-pool",
        "agent",
        "agent.pool-reassigned"
      ),
      Self::DrainAgent => metadata!(
        b"octacity.drain-agent.v1\0",
        "drain-agent",
        "agent",
        "agent.drain-requested"
      ),
      Self::SetAgentEnabled => metadata!(
        b"octacity.agent-availability.v1\0",
        "set-agent-enabled",
        "agent",
        "agent.availability-changed"
      ),
      Self::CreatePipeline => metadata!(
        b"octacity.create-pipeline.v1\0",
        "create-pipeline",
        "pipeline",
        "pipeline.created"
      ),
      Self::PublishPipelineVersion => metadata!(
        b"octacity.publish-pipeline-version.v1\0",
        "publish-pipeline-version",
        "pipeline",
        "pipeline.version-published"
      ),
      Self::CreateRepository => metadata!(
        b"octacity.create-repository.v1\0",
        "create-repository",
        "repository",
        "repository.created"
      ),
      Self::PublishRepositoryVersion => metadata!(
        b"octacity.publish-repository-version.v1\0",
        "publish-repository-version",
        "repository",
        "repository.version-published"
      ),
      Self::CreateBuildConfiguration => metadata!(
        b"octacity.create-build-configuration.v1\0",
        "create-build-configuration",
        "build_configuration",
        "build-configuration.created"
      ),
      Self::PublishBuildConfigurationVersion => metadata!(
        b"octacity.publish-build-configuration-version.v1\0",
        "publish-build-configuration-version",
        "build_configuration",
        "build-configuration.version-published"
      ),
      Self::PublishFactoryFlowDefinition => metadata!(
        b"octacity.publish-factory-flow-definition.v1\0",
        "publish-factory-flow-definition",
        "flow_definition",
        "factory.flow-version-published"
      ),
      Self::ReserveProjectSkillImport => metadata!(
        b"octacity.reserve-project-skill-import.v1\0",
        "reserve-project-skill-import",
        "project",
        "factory.skill-import-reserved"
      ),
      Self::PublishProjectSkillImport => metadata!(
        b"octacity.publish-project-skill-import.v1\0",
        "publish-project-skill-import",
        "project",
        "factory.skill-import-published"
      ),
      Self::PublishProjectDocument => metadata!(
        b"octacity.publish-project-document.v1\0",
        "publish-project-document",
        "artifact",
        "project.input-document-published"
      ),
      Self::DeleteFactoryRole => metadata!(
        b"octacity.delete-factory-role.v1\0",
        "delete-factory-role",
        "project",
        "factory.role-deleted"
      ),
      Self::DeleteFactoryDefinition => metadata!(
        b"octacity.delete-factory-definition.v1\0",
        "delete-factory-definition",
        "project",
        "factory.definition-deleted"
      ),
      Self::PublishFactoryRuntimeSettings => metadata!(
        b"octacity.publish-factory-runtime-settings.v1\0",
        "publish-factory-runtime-settings",
        "project",
        "factory.runtime-settings-published"
      ),
      Self::PublishFactoryProjectPolicy => metadata!(
        b"octacity.publish-factory-project-policy.v1\0",
        "publish-factory-project-policy",
        "project",
        "factory.project-policy-published"
      ),
      Self::ProvisionFactoryProjectPolicies => metadata!(
        b"octacity.provision-factory-project-policies.v1\0",
        "provision-factory-project-policies",
        "project",
        "factory.project-policies-provisioned"
      ),
      Self::SelectFactoryProjectPolicyDefaults => metadata!(
        b"octacity.select-factory-project-policy-defaults.v1\0",
        "select-factory-project-policy-defaults",
        "project",
        "factory.project-policy-defaults-selected"
      ),
      Self::PublishFactoryRoleProfiles => metadata!(
        b"octacity.publish-factory-role-profiles.v1\0",
        "publish-factory-role-profiles",
        "project",
        "factory.role-profiles-published"
      ),
      Self::PublishIssueSourceImport => metadata!(
        b"octacity.publish-issue-source-import.v1\0",
        "publish-issue-source-import",
        "project",
        "issue.source-import-published"
      ),
      Self::PublishWorkSourceConfiguration => metadata!(
        b"octacity.publish-work-source-configuration.v1\0",
        "publish-work-source-configuration",
        "project",
        "factory.source-configuration-published"
      ),
      Self::PublishIntegrationProjectAccess => metadata!(
        b"octacity.publish-integration-project-access.v1\0",
        "publish-integration-project-access",
        "integration",
        "integration.project-access.published"
      ),
      Self::PublishIntegrationConnection => metadata!(
        b"octacity.publish-integration-connection.v1\0",
        "publish-integration-connection",
        "integration",
        "integration.connection.published"
      ),
      Self::BeginIntegrationAdministration => metadata!(
        b"octacity.begin-integration-administration.v1\0",
        "begin-integration-administration",
        "integration",
        "integration.administration.begun"
      ),
      Self::CompleteIntegrationAdministration => metadata!(
        b"octacity.complete-integration-administration.v1\0",
        "complete-integration-administration",
        "integration",
        "integration.administration.completed"
      ),
      Self::AbandonIntegrationPreparation => metadata!(
        b"octacity.abandon-integration-preparation.v1\0",
        "abandon-integration-preparation",
        "integration",
        "integration.preparation.abandoned"
      ),
      Self::CreateFactoryConfiguration => metadata!(
        b"octacity.create-factory-configuration.v1\0",
        "create-factory-configuration",
        "factory_configuration",
        "factory-configuration.created"
      ),
      Self::ReplaceFactoryConfiguration => metadata!(
        b"octacity.replace-factory-configuration.v1\0",
        "replace-factory-configuration",
        "factory_configuration",
        "factory-configuration.version-published"
      ),
      Self::AdmitFactoryWork => metadata!(
        b"octacity.admit-factory-work.v1\0",
        "admit-factory-work",
        "factory_run",
        "factory.run-admitted"
      ),
      Self::ControlFactoryRun => metadata!(
        b"octacity.control-factory-run.v1\0",
        "control-factory-run",
        "factory_run",
        "factory.control-recorded"
      ),
      Self::CreateTriggerDefinition => metadata!(
        b"octacity.create-trigger-definition.v1\0",
        "create-trigger-definition",
        "trigger",
        "trigger.created"
      ),
      Self::PublishInternalTriggerVersion => metadata!(
        b"octacity.publish-internal-trigger-version.v1\0",
        "publish-internal-trigger-version",
        "trigger",
        "internal-trigger.version-published"
      ),
      Self::CreateUnmanagedWebhook => metadata!(
        b"octacity.create-unmanaged-webhook.v1\0",
        "create-unmanaged-webhook",
        "integration",
        "webhook-integration.created"
      ),
      Self::CreateManagedWebhook => metadata!(
        b"octacity.create-managed-webhook.v1\0",
        "create-managed-webhook",
        "integration",
        "webhook-integration.managed-created"
      ),
      Self::EnqueueManagedWebhookOperation => metadata!(
        b"octacity.enqueue-managed-webhook-operation.v1\0",
        "enqueue-managed-webhook-operation",
        "integration",
        "webhook-integration.operation-enqueued"
      ),
      Self::CompleteManagedWebhookCreate => metadata!(
        b"octacity.complete-managed-webhook-create.v1\0",
        "complete-managed-webhook-create",
        "integration",
        "webhook-integration.registration-created"
      ),
      Self::ObserveManagedWebhook => metadata!(
        b"octacity.observe-managed-webhook.v1\0",
        "observe-managed-webhook",
        "integration",
        "webhook-integration.registration-observed"
      ),
      Self::RotateManagedWebhook => metadata!(
        b"octacity.rotate-managed-webhook.v1\0",
        "rotate-managed-webhook",
        "integration",
        "webhook-integration.registration-rotated"
      ),
      Self::DeleteManagedWebhook => metadata!(
        b"octacity.delete-managed-webhook.v1\0",
        "delete-managed-webhook",
        "integration",
        "webhook-integration.registration-deleted"
      ),
      Self::CreateSchedule => metadata!(
        b"octacity.create-schedule.v1\0",
        "create-schedule",
        "trigger",
        "schedule.created"
      ),
      Self::ReserveTriggerEvaluation => metadata!(
        b"octacity.reserve-trigger-evaluation.v1\0",
        "reserve-trigger-evaluation",
        "trigger",
        "trigger.evaluation-reserved"
      ),
      Self::AcceptTrigger => metadata!(
        b"octacity.accept-trigger.v2\0",
        "accept-trigger",
        "build",
        "build.accepted"
      ),
      Self::SuppressTrigger => metadata!(
        b"octacity.suppress-trigger.v1\0",
        "suppress-trigger",
        "trigger",
        "trigger.suppressed"
      ),
      Self::ClaimReadyJob => metadata!(
        b"octacity.claim-ready-job.v2\0",
        "claim-ready-job",
        "job",
        "job.claimed"
      ),
      Self::RenewLease => metadata!(b"octacity.renew-lease.v1\0", "renew-lease", "lease", "lease.heartbeat"),
      Self::RecoverExpiredLease => metadata!(
        b"octacity.recover-expired-lease.v1\0",
        "recover-expired-lease",
        "lease",
        "lease.expired-recovered"
      ),
      Self::AppendJobEvents => metadata!(
        b"octacity.append-job-events.v2\0",
        "append-job-events",
        "job",
        "job.events-appended"
      ),
      Self::CompleteJob => metadata!(b"octacity.complete-job.v1\0", "complete-job", "job", "job.completed"),
      Self::FailLeaseAssignment => metadata!(
        b"octacity.fail-lease-assignment.v1\0",
        "fail-lease-assignment",
        "job",
        "job.completed"
      ),
      Self::CancelFactoryBuild => metadata!(
        b"octacity.cancel-factory-build.v1\0",
        "cancel-factory-build",
        "build",
        "build.cancellation-requested"
      ),
      Self::CancelBuild => metadata!(
        b"octacity.cancel-build.v1\0",
        "cancel-build",
        "build",
        "build.cancellation-requested"
      ),
      Self::RetryBuild => metadata!(b"octacity.retry-build.v1\0", "retry-build", "build", "build.retried"),
      Self::IssueAgentEnrollment => metadata!(
        b"octacity.issue-agent-enrollment.v2\0",
        "issue-agent-enrollment",
        "agent_enrollment_credential",
        "agent.enrollment-issued"
      ),
      Self::RegisterAgent => metadata!(
        b"octacity.register-agent.v2\0",
        "register-agent",
        "agent_registration",
        "agent.registered"
      ),
      Self::RevokeAgentEnrollment => metadata!(
        b"octacity.revoke-agent-enrollment.v1\0",
        "revoke-agent-enrollment",
        "agent_enrollment_credential",
        "agent.enrollment-revoked"
      ),
      Self::RevokeAgentRegistration => metadata!(
        b"octacity.revoke-agent-registration.v1\0",
        "revoke-agent-registration",
        "agent_registration",
        "agent.registration-revoked"
      ),
      Self::PlaceBuildResultHold => metadata!(
        b"octacity.place-build-result-hold.v1\0",
        "place-build-result-hold",
        "retention_hold",
        "build-result.retention-hold-placed"
      ),
      Self::ReleaseBuildResultHold => metadata!(
        b"octacity.release-build-result-hold.v1\0",
        "release-build-result-hold",
        "retention_hold",
        "build-result.retention-hold-released"
      ),
    }
  }

  const fn digest_version(self) -> &'static [u8] {
    self.metadata().digest_version
  }

  pub(crate) const fn scope(self) -> &'static str {
    self.metadata().scope
  }

  const fn target_kind(self) -> &'static str {
    self.metadata().target_kind
  }

  pub(crate) const fn outbox_topic(self) -> &'static str {
    self.metadata().outbox_topic
  }
}

struct MutationMetadata {
  digest_version: &'static [u8],
  scope: &'static str,
  target_kind: &'static str,
  outbox_topic: &'static str,
}

#[derive(Deserialize, Serialize)]
struct StoredOutcome<T> {
  schema_version: u16,
  value: T,
}

pub(crate) fn encode_outcome<T: Serialize>(outcome: &T) -> Result<Value, StoreError> {
  serde_json::to_value(StoredOutcome {
    schema_version: STORED_OUTCOME_SCHEMA_VERSION,
    value: outcome,
  })
  .map_err(|_| StoreError::Unavailable)
}

pub(crate) fn decode_outcome<T: DeserializeOwned>(outcome: Value) -> Result<T, StoreError> {
  let stored: StoredOutcome<T> = serde_json::from_value(outcome).map_err(|_| StoreError::Unavailable)?;
  if stored.schema_version != STORED_OUTCOME_SCHEMA_VERSION {
    return Err(StoreError::Unavailable);
  }
  Ok(stored.value)
}

pub(crate) enum MutationStart<'a> {
  Fresh(Transaction<'a, Postgres>),
  Replay(Value),
}

/// Non-locking receipt lookup under an already authorized immutable management identity.
/// Publication still rechecks replay while acquiring its transaction lock.
pub(crate) async fn probe(pool: &PgPool, identity: &MutationIdentity) -> Result<Option<Value>, StoreError> {
  let row:Option<(Vec<u8>,Json<Value>)>=sqlx::query_as("SELECT request_digest,outcome FROM idempotency_records WHERE scope=$1 AND security_scope=$2 AND idempotency_key=$3")
    .bind(identity.kind.scope()).bind(identity.persisted_security_scope()).bind(&identity.key).fetch_optional(pool).await.map_err(unavailable)?;
  row
    .map(|(digest, Json(outcome))| {
      if digest != identity.request_digest {
        return Err(StoreError::Conflict {
          entity: identity.conflict_entity,
        });
      }
      if outcome.get("status").and_then(Value::as_str) == Some(PENDING_OUTCOME) {
        return Err(StoreError::Unavailable);
      }
      Ok(outcome)
    })
    .transpose()
}

pub(crate) async fn begin<'a>(pool: &'a PgPool, identity: &MutationIdentity) -> Result<MutationStart<'a>, StoreError> {
  begin_operation(pool, identity, None).await
}

/// Resumes the same sealed command; ordinary mutations keep their existing pending behavior.
pub(crate) async fn begin_retained<'a>(
  pool: &'a PgPool,
  identity: &MutationIdentity,
  command: Value,
) -> Result<MutationStart<'a>, StoreError> {
  begin_operation(pool, identity, Some(command)).await
}

async fn begin_operation<'a>(
  pool: &'a PgPool,
  identity: &MutationIdentity,
  retained_command: Option<Value>,
) -> Result<MutationStart<'a>, StoreError> {
  let resumable = retained_command.is_some();
  let mut pending = json!({"status": PENDING_OUTCOME});
  if let Some(command) = retained_command {
    pending["retained_command"] = command;
  }
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let inserted = sqlx::query(
    "INSERT INTO idempotency_records \
       (scope, security_scope, idempotency_key, request_digest, outcome, created_at) \
     VALUES ($1, $2, $3, $4, $5, to_timestamp($6::double precision / 1000.0)) \
     ON CONFLICT DO NOTHING",
  )
  .bind(identity.kind.scope())
  .bind(identity.persisted_security_scope())
  .bind(&identity.key)
  .bind(identity.request_digest.as_slice())
  .bind(Json(pending))
  .bind(identity.occurred_at.unix_millis())
  .execute(&mut *transaction)
  .await
  .map_err(unavailable)?;
  if inserted.rows_affected() == 1 {
    return Ok(MutationStart::Fresh(transaction));
  }

  let (request_digest, Json(outcome)): (Vec<u8>, Json<Value>) = sqlx::query_as(
    "SELECT request_digest, outcome FROM idempotency_records \
     WHERE scope = $1 AND security_scope = $2 AND idempotency_key = $3 FOR UPDATE",
  )
  .bind(identity.kind.scope())
  .bind(identity.persisted_security_scope())
  .bind(&identity.key)
  .fetch_one(&mut *transaction)
  .await
  .map_err(unavailable)?;
  if request_digest != identity.request_digest {
    return Err(StoreError::Conflict {
      entity: identity.conflict_entity,
    });
  }
  if outcome.get("status").and_then(Value::as_str) == Some(PENDING_OUTCOME) {
    if resumable && outcome.get("retained_command").is_some() {
      return Ok(MutationStart::Fresh(transaction));
    }
    return Err(StoreError::Unavailable);
  }
  transaction.commit().await.map_err(unavailable)?;
  Ok(MutationStart::Replay(outcome))
}

pub(crate) async fn commit(
  mut transaction: Transaction<'_, Postgres>,
  identity: &MutationIdentity,
  facts: MutationFacts,
  outcome: Value,
) -> Result<(), StoreError> {
  record_acceptance(&mut transaction, identity, facts, outcome).await?;
  transaction.commit().await.map_err(unavailable)
}

/// Writes the audit, outbox and replay result within the caller's transaction.
pub(crate) async fn record_acceptance(
  transaction: &mut Transaction<'_, Postgres>,
  identity: &MutationIdentity,
  facts: MutationFacts,
  outcome: Value,
) -> Result<(), StoreError> {
  if let Some(change) = facts.attention.as_ref() {
    crate::operations::operator_attention::apply_change(
      transaction,
      stable_record_id("operator-attention", identity),
      identity.occurred_at,
      change,
    )
    .await?;
  }
  let safe_metadata = AuditMetadata::try_new(facts.safe_metadata).map_err(|_| StoreError::Unavailable)?;
  sqlx::query(
    "INSERT INTO audit_facts \
       (id, actor_kind, actor_identity, operation, target_kind, target_identity, request_identity, \
        idempotency_key, outcome, safe_metadata, occurred_at) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'accepted', $9, \
             to_timestamp($10::double precision / 1000.0))",
  )
  .bind(stable_record_id("audit", identity))
  .bind(facts.actor_kind.as_str())
  .bind(facts.actor_identity)
  .bind(identity.kind.scope())
  .bind(identity.kind.target_kind())
  .bind(&facts.target_identity)
  .bind(facts.request_identity.as_deref().unwrap_or(&identity.request_identity))
  .bind(&identity.key)
  .bind(Json(safe_metadata.as_value()))
  .bind(identity.occurred_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;

  sqlx::query(
    "INSERT INTO outbox_entries \
       (id, topic, aggregate_kind, aggregate_identity, payload, created_at, available_at, attempt_count) \
     VALUES ($1, $2, $3, $4, $5, to_timestamp($6::double precision / 1000.0), \
             to_timestamp($6::double precision / 1000.0), 0)",
  )
  .bind(stable_record_id("outbox", identity))
  .bind(identity.kind.outbox_topic())
  .bind(identity.kind.target_kind())
  .bind(&facts.target_identity)
  .bind(Json(facts.outbox_payload))
  .bind(identity.occurred_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;

  record_outcome(transaction, identity, outcome).await
}

/// Completes the existing replay record, preserving any sealed command for recovery.
/// Rejection uses this without business mutation, audit or outbox publication.
pub(crate) async fn complete_record(
  mut transaction: Transaction<'_, Postgres>,
  identity: &MutationIdentity,
  outcome: Value,
) -> Result<(), StoreError> {
  record_outcome(&mut transaction, identity, outcome).await?;
  transaction.commit().await.map_err(unavailable)
}

async fn record_outcome(
  transaction: &mut Transaction<'_, Postgres>,
  identity: &MutationIdentity,
  outcome: Value,
) -> Result<(), StoreError> {
  let updated = sqlx::query(
    "UPDATE idempotency_records SET outcome = $1 || \
       CASE WHEN outcome ? 'retained_command' \
         THEN jsonb_build_object('retained_command',outcome->'retained_command') ELSE '{}'::jsonb END \
     WHERE scope = $2 AND security_scope = $3 AND idempotency_key = $4",
  )
  .bind(Json(outcome))
  .bind(identity.kind.scope())
  .bind(identity.persisted_security_scope())
  .bind(&identity.key)
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if updated.rows_affected() != 1 {
    return Err(StoreError::Unavailable);
  }
  if identity
    .deadline
    .is_some_and(|deadline| std::time::Instant::now() >= deadline)
  {
    return Err(StoreError::Unavailable);
  }
  Ok(())
}

/// Commits evidence for a mutation whose domain-specific uniqueness record was
/// reserved in the same transaction instead of through [`begin`].
pub(crate) async fn commit_fresh(
  mut transaction: Transaction<'_, Postgres>,
  identity: &MutationIdentity,
  facts: MutationFacts,
  outcome: Value,
) -> Result<(), StoreError> {
  sqlx::query(
    "INSERT INTO idempotency_records \
       (scope, security_scope, idempotency_key, request_digest, outcome, created_at) \
     VALUES ($1, $2, $3, $4, $5, to_timestamp($6::double precision / 1000.0))",
  )
  .bind(identity.kind.scope())
  .bind(identity.persisted_security_scope())
  .bind(&identity.key)
  .bind(identity.request_digest.as_slice())
  .bind(Json(json!({"status": PENDING_OUTCOME})))
  .bind(identity.occurred_at.unix_millis())
  .execute(&mut *transaction)
  .await
  .map_err(unavailable)?;
  commit(transaction, identity, facts, outcome).await
}

pub(crate) async fn append_additional_audit_fact(
  transaction: &mut Transaction<'_, Postgres>,
  identity: &MutationIdentity,
  fact: AdditionalAuditFact,
) -> Result<(), StoreError> {
  let metadata = AuditMetadata::try_new(fact.safe_metadata).map_err(|_| StoreError::Unavailable)?;
  sqlx::query(
    "INSERT INTO audit_facts \
       (id, actor_kind, actor_identity, operation, target_kind, target_identity, request_identity, \
        idempotency_key, outcome, safe_metadata, occurred_at) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'accepted', $9, \
       to_timestamp($10::double precision / 1000.0))",
  )
  .bind(stable_record_id(fact.operation, identity))
  .bind(fact.actor_kind.as_str())
  .bind(fact.actor_identity)
  .bind(fact.operation)
  .bind(fact.target_kind)
  .bind(fact.target_identity)
  .bind(&identity.request_identity)
  .bind(&identity.key)
  .bind(Json(metadata.as_value()))
  .bind(identity.occurred_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(())
}

pub(crate) fn stable_record_id(record_kind: &str, identity: &MutationIdentity) -> Uuid {
  let mut digest = Sha256::new();
  if matches!(identity.namespace, MutationNamespace::Management(_)) {
    digest.update(b"octacity.store-mutation-record.v2\0");
  } else {
    digest.update(b"octacity.store-mutation-record.v1\0");
  }
  digest.update(record_kind.as_bytes());
  digest.update([0]);
  digest.update(identity.kind.scope().as_bytes());
  digest.update([0]);
  if let MutationNamespace::Management(security_scope) = &identity.namespace {
    digest.update(security_scope.as_str().as_bytes());
    digest.update([0]);
  }
  digest.update(identity.key.as_bytes());
  let mut bytes: [u8; 16] = digest.finalize()[..16]
    .try_into()
    .expect("SHA-256 prefix has fixed length");
  bytes[6] = (bytes[6] & 0x0f) | 0x50;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  Uuid::from_bytes(bytes)
}

fn unavailable(_: sqlx::Error) -> StoreError {
  StoreError::Unavailable
}
