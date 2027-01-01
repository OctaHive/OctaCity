use octacity_server_domain::{EntityKind, JobId, LeaseId};
use thiserror::Error;

/// Atomic store operation associated with a classified failure.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum StoreOperation {
  /// Initialize Factory defaults and backfill exact legacy policy bindings.
  ProvisionFactoryProjectPolicies,
  /// Publish an immutable Project Factory policy.
  PublishFactoryProjectPolicy,
  /// Discover current Project Factory policies without private document contents.
  ListFactoryProjectPolicies,
  /// Select exact Project Factory policy defaults for future drafts.
  SelectFactoryProjectPolicyDefaults,
  /// Publish an independently enabled Project task-source import configuration.
  PublishIssueSourceImport,
  /// Publish a reviewed Project Runtime configuration.
  PublishFactoryRuntimeSettings,
  /// Reserve the complete cleanup inventory of a Project skill folder.
  ReserveProjectSkillImport,
  /// Reserve or atomically publish a Project skill folder.
  PublishProjectSkillImport,
  /// Maintain or inspect a derived, source-version-fenced Factory action index.
  ProjectFactoryActions,
  /// Attach one canonical external review without execution effects.
  AttachIssueCodeReview,
  /// Retain a safe read-only code-review observation.
  ObserveIssueCodeReview,
  /// Append operator-only discussion without changing an Issue revision or execution.
  AppendIssueComment,
  /// Publish reviewed immutable native synchronization ownership and mapping.
  PublishIssueSourceMapping,
  /// Explicitly attach one authorized primary native task.
  AttachIssueSource,
  /// Resolve or create one canonical source-linked task.
  ImportIssueSource,
  /// Retain a reconciled native observation without execution.
  RefreshIssueSource,
  /// Change explicit retained-link pull enablement.
  SetIssueSourcePull,
  /// Retain one Project-owned private text input operation.
  ReserveProjectTextInput,
  /// Discover complete live named Project input documents.
  ListProjectInputDocuments,
  /// Publish a reviewed standalone Project context document.
  PublishProjectDocument,
  /// Reserve one exact reviewed Issue execution.
  RequestIssueExecution,
  /// Link an existing immutable Work and its original Run to one Issue.
  AssociateIssueWork,
  /// Publish organizational task planning without execution.
  EditIssuePlanning,
  /// Publish explicit collaboration material selections without execution.
  EditIssueMaterials,
  /// Publish reviewed Project planning definitions.
  PublishIssueProperties,
  /// Discover bounded visible current internal tasks.
  ListProjectIssues,
  /// Discover retained requirement revision headers.
  ListIssueRevisions,
  /// Read bounded exact Issue execution metadata.
  ListIssueExecutions,
  /// Read independently bounded safe Issue activity observations.
  ListIssueTimeline,
  /// Create a manual internal task.
  CreateIssue,
  /// Explicit reviewed adoption of an Issue workflow.
  AdoptIssueWorkflow,
  /// Publish an editable task revision.
  EditIssue,
  /// Apply one explicit business status edge.
  TransitionIssue,
  /// Discover bounded visible current business workflows.
  ListProjectIssueWorkflows,
  /// Publish one immutable Project business workflow.
  PublishIssueWorkflow,
  /// Select one exact Project business workflow for future Issues.
  SelectDefaultIssueWorkflow,
  /// Publish one reviewed atomic set of automatic inputs and its optional group.
  PublishWorkSourceConfiguration,
  /// Atomically publish Project AI-agent definitions and their replay receipt.
  PublishFactoryRoleProfiles,
  /// Remove an AI agent from new use without deleting immutable history.
  DeleteFactoryRole,
  /// List safe current Project roles.
  ListFactoryRoles,
  /// List safe current profiles under one owned role.
  ListFactoryRoleProfiles,
  /// Publish explicit resource/purpose access for one Project.
  PublishIntegrationProjectAccess,
  /// Publish immutable reusable integration connection metadata.
  PublishIntegrationConnection,
  /// Reserve safe integration administration and its stable recovery identity.
  BeginIntegrationAdministration,
  /// Complete a current private credential publication without retaining its value.
  CompleteIntegrationAdministration,
  /// Abandon an expired private preparation with attributed transactional evidence.
  AbandonIntegrationPreparation,
  /// Atomically create ordinary execution for a persisted common node intent.
  AcceptFactoryBuild,
  /// Publish verified private inputs for one persisted node operation.
  PublishFactoryExecutionInputs,
  /// List or acknowledge expired private execution input cleanup.
  RetainFactoryExecutionInputs,
  /// Create one Project below an optional parent.
  CreateProject,
  /// Rename one Project using an optimistic version precondition.
  RenameProject,
  /// Move one Project using an optimistic version precondition.
  MoveProject,
  /// Delete one unreferenced Project using an optimistic version precondition.
  DeleteProject,
  /// Publish the next immutable Project policy version.
  PublishProjectPolicy,
  /// Read one Project together with its ancestry.
  ReadProject,
  /// List one bounded page of direct child Projects.
  ListProjects,
  /// Search one bounded page across top-level management resources.
  SearchResources,
  /// List one bounded page of scoped operator attention.
  ListOperatorAttention,
  /// Create one static Agent Pool and its initial version.
  CreateAgentPool,
  /// Append the next immutable Agent Pool version.
  PublishAgentPoolVersion,
  /// Read one exact Agent Pool version.
  ReadAgentPoolVersion,
  /// List one bounded page of current Agent Pools.
  ListAgentPools,
  /// Delete one unreferenced Agent Pool.
  DeleteAgentPool,
  /// Read one enrolled Agent.
  ReadAgent,
  /// List one bounded page of enrolled Agents.
  ListAgents,
  /// Move one idle Agent to another Pool.
  ReassignAgentPool,
  /// Place one Agent into graceful or forced drain.
  DrainAgent,
  /// Change whether an Agent accepts new Jobs.
  SetAgentEnabled,
  /// Create one Pipeline identity and immutable initial version.
  CreatePipeline,
  /// Append exactly the next immutable Pipeline version.
  PublishPipelineVersion,
  /// Read one exact immutable Pipeline version.
  ReadPipelineVersion,
  /// List one bounded page of current Pipelines owned by a Project.
  ListProjectPipelines,
  /// Create one Repository identity and immutable initial version.
  CreateRepository,
  /// Append exactly the next immutable Repository version.
  PublishRepositoryVersion,
  /// Read one exact immutable Repository version.
  ReadRepositoryVersion,
  /// List one bounded page of current Repositories owned by a Project.
  ListProjectRepositories,
  /// Create one Build Configuration identity and immutable initial version.
  CreateBuildConfiguration,
  /// Append exactly the next immutable Build Configuration version.
  PublishBuildConfigurationVersion,
  /// Read one exact immutable Build Configuration version.
  ReadBuildConfigurationVersion,
  /// List one bounded page of current Build Configurations owned by a Project.
  ListProjectBuildConfigurations,
  /// Create one immutable Factory Configuration identity and initial version.
  CreateFactoryConfiguration,
  /// Append exactly the next immutable Factory Configuration version.
  ReplaceFactoryConfiguration,
  /// Publish an immutable Flow version and its exact reachable closure.
  PublishFactoryFlowDefinition,
  /// Read one exact immutable Factory Configuration version.
  ReadFactoryConfigurationVersion,
  /// Read the current immutable Factory Configuration version.
  ReadCurrentFactoryConfiguration,
  /// Read trusted Factory Configuration capability choices for a Project.
  ReadFactoryConfigurationCapabilities,
  /// List one bounded page of current Factory Configurations owned by a Project.
  ListProjectFactoryConfigurations,
  /// Read exact definitions needed to admit Factory Work.
  ReadFactoryAdmissionContext,
  /// Deduplicate and persist one immutable Work Envelope and Factory Run.
  AdmitFactoryWork,
  /// List one bounded newest-first page of Factory Runs.
  ListFactoryRuns,
  /// Read one current Factory Run summary.
  ReadFactoryRunSummary,
  /// Read one complete bounded Factory Run snapshot.
  ReadFactoryRunSnapshot,
  /// List one bounded deterministic page of Factory Run diagnostics.
  ListFactoryRunDiagnostics,
  /// Append and publish one fenced Factory Run claim.
  ClaimFactoryRun,
  /// Claim one bounded batch of eligible Factory Runs.
  ClaimFactoryRuns,
  /// Atomically select durable phase-ready Work under immutable capacity policy.
  SelectFactoryPhasePool,
  /// Append one fenced Factory transition and advance its current projection.
  CommitFactoryRunTransition,
  /// Apply one closed management control intent to a Factory Run.
  ControlFactoryRun,
  /// Claim one bounded batch of due Factory outbox operations.
  ClaimFactoryOutbox,
  /// Settle one owned Factory outbox operation.
  SettleFactoryOutbox,
  /// Claim one bounded batch of due Factory retention work.
  ClaimFactoryRetentionWork,
  /// Hide one Factory Run and release a bounded reference page.
  AdvanceFactoryRetentionWork,
  /// Retry or dead-letter one Factory retention operation.
  FailFactoryRetentionWork,
  /// List one bounded newest-first page of Builds owned by a Project.
  ListProjectBuilds,
  /// Create one immutable Trigger definition.
  CreateTriggerDefinition,
  /// Read one exact immutable manual Trigger definition version.
  ReadManualTriggerDefinition,
  /// List one bounded page of current Trigger definitions owned by a Project.
  ListProjectTriggerDefinitions,
  /// Create version one of an internal Trigger definition.
  CreateInternalTriggerDefinition,
  /// Publish the next immutable internal Trigger definition version.
  PublishInternalTriggerVersion,
  /// Read one exact internal Trigger definition version.
  ReadInternalTriggerDefinition,
  /// List current internal Trigger definitions.
  ListInternalTriggerDefinitions,
  /// Atomically create an unmanaged webhook integration and external Trigger.
  CreateUnmanagedWebhook,
  /// Read one unmanaged webhook integration.
  ReadUnmanagedWebhook,
  /// Reserve one managed webhook integration and external Trigger.
  CreateManagedWebhook,
  /// Read one managed webhook integration.
  ReadManagedWebhook,
  /// Commit one normalized managed-registration result.
  RecordManagedWebhookRegistration,
  /// Enqueue one idempotent managed-provider operation.
  EnqueueManagedWebhookOperation,
  /// Claim due managed-provider operations.
  ClaimManagedWebhookOperations,
  /// Schedule retry or dead-letter one managed-provider operation.
  FailManagedWebhookOperation,
  /// Durably admit one raw webhook receipt.
  EnqueueWebhookDelivery,
  /// Claim due webhook verification or Trigger work.
  ClaimWebhookDeliveries,
  /// Commit one authenticated normalized webhook event.
  RecordWebhookEvent,
  /// Schedule a retry or retain a webhook dead letter.
  FailWebhookDelivery,
  /// Complete one normalized webhook receipt.
  CompleteWebhookDelivery,
  /// Read secret-free webhook delivery diagnostics.
  ReadWebhookDelivery,
  /// Create one immutable scheduled Trigger and its durable cursor.
  CreateSchedule,
  /// Read one durable schedule.
  ReadSchedule,
  /// Claim a bounded batch of due schedules.
  ClaimDueSchedules,
  /// Advance one owned schedule claim after evaluation.
  CompleteScheduleClaim,
  /// Claim terminal Build events from the transactional outbox.
  ClaimInternalTriggerEvents,
  /// Mark one owned internal-Trigger source event delivered.
  CompleteInternalTriggerEvent,
  /// Deduplicate a Trigger and persist its complete initial Build graph.
  AcceptTrigger,
  /// Persist a deduplicated Trigger decision that intentionally creates no Build.
  SuppressTrigger,
  /// Persist and initially claim one manual Trigger evaluation.
  ReserveTriggerEvaluation,
  /// Claim due manual Trigger evaluations.
  ClaimTriggerEvaluations,
  /// Persist one immutable revision checkpoint for durable Trigger evaluation.
  RecordTriggerEvaluationRevision,
  /// Complete one owned manual Trigger evaluation.
  CompleteTriggerEvaluation,
  /// Retry or dead-letter one owned manual Trigger evaluation.
  FailTriggerEvaluation,
  /// Select one compatible ready Job and create its current Lease.
  ClaimReadyJob,
  /// Renew one current Lease and select its control directive.
  RenewLease,
  /// Claim a bounded durable batch of expired Leases.
  ClaimExpiredLeases,
  /// Fence and recover one durably claimed expired Lease.
  RecoverExpiredLease,
  /// Append one contiguous idempotent batch of Job events.
  AppendJobEvents,
  /// Inspect current cursor before preparing immutable log objects.
  PrepareJobEventAppend,
  /// Verify current Lease ownership before a protected tool-action decision.
  AuthorizeToolAction,
  /// Check whether a logical log chunk is durably visible.
  ReadLogChunkManifest,
  /// Claim a bounded batch of durable Build-log indexing work.
  ClaimLogIndexWork,
  /// Mark one owned Build-log indexing item complete.
  CompleteLogIndexWork,
  /// Schedule retry or retain a dead letter for Build-log indexing work.
  FailLogIndexWork,
  /// Read one bounded ordered page from a Job event stream.
  ReadJobEvents,
  /// Commit one terminal Job outcome after its event history is durable.
  CompleteJob,
  /// Apply durable cancellation intent to one Build and its current Attempt.
  CancelBuild,
  /// Materialize the next Attempt from one failed Build's immutable snapshots.
  RetryBuild,
  /// Issue one short-lived, single-use Agent enrollment credential.
  IssueAgentEnrollment,
  /// Consume valid Agent authority and create a fresh registration epoch.
  RegisterAgent,
  /// Authenticate one current Agent registration credential.
  AuthenticateAgentRegistration,
  /// Revoke one enrollment or registration credential.
  RevokeAgentCredential,
  /// Reserve one pending logical Artifact under a current Lease.
  ReserveArtifact,
  /// Read one logical Artifact record.
  ReadArtifact,
  /// Apply one logical Artifact lifecycle transition.
  TransitionArtifact,
  /// Reserve one logical Artifact and pending upload idempotently.
  BeginArtifactUpload,
  /// Read one pending or completed Artifact upload.
  ReadArtifactUpload,
  /// Begin independent verification of uploaded bytes.
  BeginArtifactVerification,
  /// Commit the result of independent byte verification.
  FinishArtifactVerification,
  /// List visible logical outputs of one Build.
  ListPublishedArtifacts,
  /// Begin one fenced short-lived cache session.
  BeginCacheSession,
  /// Revoke one fenced cache session idempotently.
  RevokeCacheSession,
  /// Authorize one namespace-scoped cache operation.
  AuthorizeCacheSession,
  /// Read one secret-free cache-session diagnostic.
  ReadCacheSession,
  /// List bounded cache-session diagnostics for one Build.
  ListCacheSessions,
  /// Query scoped L2 cache blob metadata.
  ReadCacheBlob,
  /// Publish scoped L2 cache blob metadata.
  PublishCacheBlob,
  /// Query scoped L2 cache action metadata.
  ReadCacheAction,
  /// Publish scoped L2 cache action metadata.
  PublishCacheAction,
  /// Apply scoped L2 cache retention.
  PruneCache,
  /// Claim a bounded batch of due Build Result retention work.
  ClaimRetentionWork,
  /// Remove component visibility and enumerate bounded cleanup objects.
  PrepareRetentionWork,
  /// Record a durable Build-log search tombstone.
  CompleteRetentionSearch,
  /// Record one safely released retained object.
  CompleteRetentionObject,
  /// Complete or release one bounded retention pass.
  FinishRetentionPass,
  /// Schedule another durable retention attempt.
  FailRetentionWork,
  /// Place a permanent or time-bounded Build Result hold.
  PlaceBuildResultHold,
  /// Release the active Build Result hold.
  ReleaseBuildResultHold,
  /// Stage cleanup before writing one archived log object.
  StageOrphanLogChunk,
  /// Claim a bounded batch of due orphan-log cleanup candidates.
  ClaimOrphanLogChunks,
  /// Complete one orphan-log cleanup candidate.
  CompleteOrphanLogChunk,
  /// Retry or dead-letter one orphan-log cleanup candidate.
  FailOrphanLogChunk,
  /// List one bounded page of immutable audit facts.
  ListAuditFacts,
}

/// Invalid caller input rejected before any authoritative state changes.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum StoreInputError {
  /// A preparation contract or its selection is invalid or incompatible.
  #[error("invalid execution environment binding")]
  InvalidEnvironmentBinding,
  /// Invalid immutable Project policy shape, owner or revision.
  #[error("invalid Project Factory policy")]
  InvalidFactoryProjectPolicy,
  /// Task-source import metadata or selector bounds are invalid.
  #[error("invalid Project source import")]
  InvalidIssueSourceImport,
  /// Runtime configuration or revision exceeds the common contract.
  #[error("invalid Runtime settings")]
  InvalidFactoryRuntimeSettings,
  /// Invalid or incomplete Project skill import metadata.
  #[error("invalid project skill import")]
  InvalidProjectSkillImport,
  /// Action projection bounds or observation time are invalid.
  #[error("a Factory action projection input is invalid")]
  InvalidFactoryActionProjection,
  /// Invalid bounded code-review selection/observation.
  #[error("invalid Issue code-review input")]
  InvalidIssueCodeReview,
  /// Discussion text, parent or configured bounds are invalid; excludes body/parent details.
  #[error("invalid Issue discussion input")]
  InvalidIssueDiscussion,
  /// The Issue's lifetime comment quota is exhausted, regardless of retained body count.
  #[error("Issue discussion lifetime quota reached")]
  IssueDiscussionQuotaReached,
  /// Issue execution continuation or page bound is invalid.
  #[error("invalid Issue execution page")]
  InvalidIssueExecutionPage,
  /// Invalid bounded activity membership, filter or continuation.
  #[error("invalid issue activity observation")]
  InvalidIssueActivityPage,

  /// A Project text document violates its finite byte/control schema.
  #[error("invalid Project text input")]
  InvalidProjectTextInput,
  /// A manual draft lacks the acceptance input required for explicit execution.
  #[error("Issue execution requires nonblank acceptance text")]
  IssueAcceptanceRequired,
  /// Task content or mutation bounds are invalid.
  #[error("invalid Issue input")]
  InvalidIssue,
  /// Business status/edge vocabulary is invalid or exceeds its finite bounds.
  #[error("invalid Issue workflow definition")]
  InvalidIssueWorkflow,
  /// A connection selection exceeds the trusted installation or metadata bounds.
  #[error("invalid integration connection metadata")]
  InvalidIntegrationConnection,
  /// Management mutation actor evidence or request correlation is missing or invalid.
  #[error("a management mutation audit context is invalid")]
  InvalidMutationAuditContext,
  /// An idempotency key is empty, malformed, or exceeds its byte bound.
  #[error("an idempotency key is invalid")]
  InvalidIdempotencyKey,
  /// A management security scope is empty, malformed, or exceeds its byte bound.
  #[error("a management security scope is invalid")]
  InvalidManagementSecurityScope,
  /// A Project page size is zero or exceeds the store contract bound.
  #[error("a project page size is outside its allowed range")]
  InvalidProjectPageSize,
  /// A global resource-search kind set is empty or exceeds its fixed bound.
  #[error("a resource search kind set is outside its allowed range")]
  InvalidResourceSearchKinds,
  /// A global resource-search page size is zero or exceeds its fixed bound.
  #[error("a resource search page size is outside its allowed range")]
  InvalidResourceSearchPageSize,
  /// A global resource-search continuation position is malformed or outside its selected kinds.
  #[error("a resource search cursor is invalid")]
  InvalidResourceSearchCursor,
  /// An operator-attention page size is zero or exceeds its fixed bound.
  #[error("an operator attention page size is outside its allowed range")]
  InvalidOperatorAttentionPageSize,
  /// A current-definition page size was zero or exceeded its fixed bound.
  #[error("a current-definition page size is outside its allowed range")]
  InvalidCurrentDefinitionPageSize,
  /// A Project Build page size was zero or exceeded its fixed bound.
  #[error("a Project Build page size is outside its allowed range")]
  InvalidProjectBuildPageSize,
  /// A Factory Configuration page size was zero or exceeded its fixed bound.
  #[error("a Factory Configuration page size is outside its allowed range")]
  InvalidFactoryConfigurationPageSize,
  /// A Factory Run page size was zero or exceeded its fixed bound.
  #[error("a Factory Run page size is outside its allowed range")]
  InvalidFactoryRunPageSize,
  /// A Factory Run diagnostic page size was zero or exceeded its fixed bound.
  #[error("a Factory Run diagnostic page size is outside its allowed range")]
  InvalidFactoryRunDiagnosticPageSize,
  /// A Factory Run diagnostic continuation cursor is malformed for its collection.
  #[error("a Factory Run diagnostic cursor is invalid")]
  InvalidFactoryRunDiagnosticCursor,
  /// A Factory Run filter has inconsistent admission-time bounds.
  #[error("a Factory Run filter is invalid")]
  InvalidFactoryRunFilter,
  /// An Agent Pool page size is zero or exceeds the store contract bound.
  #[error("an agent pool page size is outside its allowed range")]
  InvalidAgentPoolPageSize,
  /// An Agent page size is zero or exceeds the store contract bound.
  #[error("an agent page size is outside its allowed range")]
  InvalidAgentPageSize,
  /// An internal Trigger page size is zero or exceeds its contract bound.
  #[error("an internal trigger page size is outside its allowed range")]
  InvalidInternalTriggerPageSize,
  /// A durable worker owner, deadline, or batch size is invalid.
  #[error("a durable worker claim is invalid")]
  InvalidWorkerClaim,
  /// A retention hold reason, expiry, actor, or request identity is invalid.
  #[error("a Build Result retention hold is invalid")]
  InvalidRetentionHold,
  /// One internal event matches more Trigger definitions than one bounded delivery permits.
  #[error("an internal trigger event has too many matching definitions")]
  TooManyInternalTriggerMatches,
  /// An Agent Pool admission policy is empty or exceeds its bound.
  #[error("an agent pool admission policy is invalid")]
  InvalidPoolAdmissionPolicy,
  /// An Agent Pool capacity is zero, inconsistent, or exceeds its bound.
  #[error("an agent pool capacity policy is invalid")]
  InvalidPoolCapacity,
  /// A Pipeline DAG failed structural revalidation at the adapter seam.
  #[error("an immutable pipeline snapshot is invalid")]
  InvalidPipelineSnapshot,
  /// A Repository definition is malformed or exceeds its encoded bound.
  #[error("an immutable repository definition is invalid")]
  InvalidRepositoryDefinition,
  /// A Build Configuration definition is malformed or exceeds its encoded bound.
  #[error("an immutable build configuration is invalid")]
  InvalidBuildConfiguration,
  /// Source mode and immutable Repository/revision facts are inconsistent.
  #[error("immutable Build source facts are inconsistent")]
  InvalidBuildSource,
  /// A Factory Configuration mutation intent does not match its resolved version.
  #[error("an immutable Factory Configuration mutation is invalid")]
  InvalidFactoryConfiguration,
  /// The resolved Configuration exceeds its encoded publication bound.
  #[error("Factory Configuration document is {actual} bytes, exceeding its {maximum}-byte limit")]
  FactoryConfigurationDocumentTooLarge {
    /// Actual compact JSON size in bytes.
    actual: usize,
    /// Maximum compact JSON size in bytes.
    maximum: usize,
  },
  /// A new resolved Flow publication exceeds its encoded document bound.
  #[error("Flow document is {actual} bytes, exceeding its {maximum}-byte limit")]
  FactoryFlowDocumentTooLarge {
    /// Actual compact JSON size in bytes.
    actual: usize,
    /// Maximum compact JSON size in bytes.
    maximum: usize,
  },
  /// Invalid Project AI-agent definition publication.
  #[error("invalid factory role/profile publication")]
  InvalidFactoryRoleProfiles,
  /// A Work Envelope and initial Factory Run do not match their exact admission context.
  #[error("a Factory Work admission is invalid")]
  InvalidFactoryAdmission,
  /// A Factory claim is malformed, overlaps current ownership, or lacks matching audit evidence.
  #[error("a Factory Run claim is invalid")]
  InvalidFactoryRunClaim,
  /// Phase-pool policy, readiness, or exact selection inputs are invalid.
  #[error("a Factory phase pool input is invalid")]
  InvalidFactoryPhasePool,
  /// A Factory transition is malformed or references absent immutable history.
  #[error("a Factory Run transition is invalid")]
  InvalidFactoryRunTransition,
  /// Ordinary Build materialization differs from its persisted common node intent.
  #[error("invalid Factory Build")]
  InvalidFactoryBuild,
  /// A Factory control intent is ineligible or does not match current history.
  #[error("a Factory Run control intent is invalid")]
  InvalidFactoryRunControl,
  /// A Trigger occurrence is malformed or violates source-specific invariants.
  #[error("a normalized trigger occurrence is invalid")]
  InvalidNormalizedTrigger,
  /// A durable Trigger-evaluation payload or diagnostic is invalid.
  #[error("a durable trigger evaluation is invalid")]
  InvalidTriggerEvaluation,
  /// An unmanaged webhook definition is malformed or exceeds its bounds.
  #[error("an unmanaged webhook definition is invalid")]
  InvalidWebhookDefinition,
  /// A webhook delivery, normalized event, or diagnostic is malformed or exceeds its bounds.
  #[error("a webhook delivery is invalid")]
  InvalidWebhookDelivery,
  /// A Build's typed effective scheduling policy is outside its valid range.
  #[error("an immutable build scheduling policy is invalid")]
  InvalidBuildSchedulingPolicy,
  /// A Build Result automatic-retention deadline precedes Build acceptance.
  #[error("an immutable build retention deadline is invalid")]
  InvalidBuildRetention,
  /// The normalized occurrence and materialized Build target different configuration versions.
  #[error("a normalized trigger target does not match the build configuration")]
  TriggerTargetMismatch,
  /// Stable execution intent was not derived for its surrounding Build and Pipeline node.
  #[error("a JobSpec template does not match its materialized job graph")]
  JobSpecTemplateBindingMismatch,
  /// An accepted Build must materialize at least one Job.
  #[error("a materialized attempt must contain at least one job")]
  EmptyJobGraph,
  /// Two materialized Jobs use the same stable identity.
  #[error("a materialized attempt contains a duplicate job identity")]
  DuplicateJob,
  /// Two Jobs use the same Pipeline node identity.
  #[error("a materialized attempt contains a duplicate pipeline node")]
  DuplicatePipelineNode,
  /// One Job repeats the same dependency identity.
  #[error("a materialized job contains a duplicate dependency")]
  DuplicateDependency,
  /// One Job names itself as a dependency.
  #[error("a materialized job cannot depend on itself")]
  SelfDependency,
  /// One dependency does not belong to the same materialized Attempt.
  #[error("a materialized job references an unknown dependency")]
  UnknownDependency,
  /// The materialized dependency graph contains a cycle.
  #[error("a materialized attempt must be acyclic")]
  CyclicJobGraph,
  /// A ready Job has no Pool in which it may execute.
  #[error("a materialized job must allow at least one pool")]
  EmptyAllowedPools,
  /// One Pool is repeated in a Job's effective allowlist.
  #[error("a materialized job contains a duplicate allowed pool")]
  DuplicateAllowedPool,
  /// A persisted structured document must be a JSON object.
  #[error("a structured store document must be a JSON object")]
  JsonDocumentMustBeObject,
  /// A persisted structured document exceeds the store contract byte bound.
  #[error("a structured store document exceeds its byte bound")]
  JsonDocumentTooLarge,
  /// A persisted structured document exceeds the process-safe nesting bound.
  #[error("a structured store document exceeds its nesting bound")]
  JsonDocumentTooDeep,
  /// A Job-event classification is empty, malformed, or too long.
  #[error("a job event classification is invalid")]
  InvalidEventKind,
  /// A materialized Attempt contains more Jobs than one atomic request permits.
  #[error("a materialized attempt contains too many jobs")]
  TooManyJobs,
  /// A materialized Job contains more dependencies than the contract permits.
  #[error("a materialized job contains too many dependencies")]
  TooManyDependencies,
  /// One atomic Attempt contains more dependency edges than the contract permits.
  #[error("a materialized attempt contains too many dependency edges")]
  TooManyDependencyEdges,
  /// A materialized Job allows more Pools than the contract permits.
  #[error("a materialized job contains too many allowed pools")]
  TooManyAllowedPools,
  /// A Job-event payload exceeds the store contract byte bound.
  #[error("a job event payload exceeds its byte bound")]
  EventPayloadTooLarge,
  /// An append request contains more events than one transaction permits.
  #[error("an event batch exceeds its item bound")]
  EventBatchTooLarge,
  /// A Job-event read page size is zero or exceeds its contract bound.
  #[error("a job event page size is outside its allowed range")]
  InvalidJobEventPageSize,
  /// A Job-event long-poll wait exceeds the application contract bound.
  #[error("a job event wait exceeds its allowed bound")]
  InvalidJobEventWait,
  /// An atomic store request exceeds its total encoded-byte budget.
  #[error("an atomic store request exceeds its encoded-byte budget")]
  RequestTooLarge,
  /// A positive domain number cannot be represented by the configured store.
  #[error("a numeric value exceeds the authoritative store range")]
  NumericOutOfRange,
  /// Registration epochs start at one.
  #[error("a registration epoch must be greater than zero")]
  ZeroRegistrationEpoch,
  /// A credential must expire strictly after it is issued.
  #[error("a credential expiry must be later than its issue time")]
  InvalidCredentialWindow,
  /// An Agent platform label is empty, malformed, or too long.
  #[error("an agent platform is invalid")]
  InvalidAgentPlatform,
  /// A registration inventory is incomplete or violates the shared protocol contract.
  #[error("an agent inventory is invalid")]
  InvalidAgentInventory,
  /// Completion execution evidence disagrees with signed intent or registered inventory.
  #[error("job completion execution evidence is invalid")]
  InvalidExecutionEvidence,
  /// A Lease must expire strictly after it is claimed.
  #[error("a lease expiry must be later than its claim time")]
  InvalidLeaseWindow,
  /// An append operation must carry at least one event.
  #[error("an event batch must not be empty")]
  EmptyEventBatch,
  /// Event sequences inside one request must be contiguous and increasing.
  #[error("an event batch must contain contiguous increasing sequences")]
  NonContiguousEventBatch,
  /// A log-chunk manifest is malformed, overlaps another chunk, or does not
  /// cover exactly the newly accepted stdout/stderr events.
  #[error("log chunk manifests do not match the event batch")]
  InvalidLogChunkManifest,
  /// A durable Build-log indexing failure code or retry time is invalid.
  #[error("durable log-index work failure is invalid")]
  InvalidLogIndexWorkFailure,
  /// A retry must name an Attempt number after the initial Attempt.
  #[error("a retry attempt number must be greater than one")]
  InvalidRetryAttempt,
  /// Artifact identity, retention, or transition authority is invalid.
  #[error("an artifact record request is invalid")]
  InvalidArtifact,
  /// Cache session identity, policy, expiry, or page size is invalid.
  #[error("a cache session request is invalid")]
  InvalidCacheSession,
  /// Cache action or blob metadata violates the published protocol contract.
  #[error("cache data-plane metadata is invalid")]
  InvalidCacheData,
  /// An audit query filter, time range, cursor, or page size is invalid.
  #[error("an audit query is invalid")]
  InvalidAuditQuery,
}

/// Backend-neutral failure from an authoritative atomic operation.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum StoreError {
  /// Dispatch or phase selection is temporarily unable to reserve execution capacity.
  #[error("execution capacity is unavailable")]
  CapacityUnavailable,
  /// Identical Project text inputs are already being prepared under a live owner lease.
  #[error("Project text preparation is already in progress")]
  ProjectTextInProgress,
  /// The selected Factory Configuration already owns its full active-Run allowance.
  #[error("active Factory Run limit reached ({active_runs}/{max_active_runs})")]
  FactoryRunLimitReached {
    /// Authoritative active Run count at admission.
    active_runs: u64,
    /// Exact selected Configuration ceiling.
    max_active_runs: u32,
  },
  /// The request is invalid independently of current stored state.
  #[error("invalid {operation:?} input: {source}")]
  InvalidInput {
    /// Operation that rejected the input.
    operation: StoreOperation,
    /// Stable validation failure.
    source: StoreInputError,
  },
  /// A referenced entity does not exist.
  #[error("{entity} was not found")]
  NotFound {
    /// Missing entity kind.
    entity: EntityKind,
  },
  /// Existing authoritative state conflicts with this mutation.
  #[error("{entity} conflicts with the requested mutation")]
  Conflict {
    /// Entity whose authoritative state conflicts.
    entity: EntityKind,
  },
  /// A unique mutation identity already belongs to another request.
  #[error("{entity} already exists")]
  Duplicate {
    /// Entity whose identity was already used.
    entity: EntityKind,
  },
  /// The supplied Lease no longer owns the Job.
  #[error("lease {lease} is fenced")]
  Fenced {
    /// Rejected Lease identity.
    lease: LeaseId,
  },
  /// The supplied Lease reached its authoritative expiry.
  #[error("lease {lease} is expired")]
  Expired {
    /// Expired Lease identity.
    lease: LeaseId,
  },
  /// A Job-event batch starts after the next required sequence.
  #[error("job {job} event gap: expected sequence {expected}, received {actual}")]
  EventGap {
    /// Job whose event stream contains the gap.
    job: JobId,
    /// Next sequence required by durable state.
    expected: u64,
    /// First new sequence supplied by the caller.
    actual: u64,
  },
  /// Completion references event history that is not durable yet.
  #[error("job {job} completion requires event {required}, durable through {durable_through}")]
  EventsMissing {
    /// Job whose completion was rejected.
    job: JobId,
    /// Greatest durable sequence, or zero when the stream is empty.
    durable_through: u64,
    /// Final sequence declared by completion.
    required: u64,
  },
  /// A protected Agent credential is unknown, expired, consumed, revoked, or superseded.
  #[error("agent credential was rejected")]
  CredentialRejected,
  /// The adapter cannot currently execute the operation.
  #[error("authoritative store is unavailable")]
  Unavailable,
}

impl StoreError {
  pub(crate) const fn invalid(operation: StoreOperation, source: StoreInputError) -> Self {
    Self::InvalidInput { operation, source }
  }
}
