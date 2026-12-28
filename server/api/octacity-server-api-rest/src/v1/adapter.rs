use std::{
  sync::Arc,
  time::{Duration, SystemTime, UNIX_EPOCH},
};

use axum::{
  Json,
  extract::{
    Extension, OriginalUri, Path, Query, State,
    rejection::{JsonRejection, QueryRejection},
  },
  http::{HeaderMap, StatusCode},
  response::IntoResponse,
};
use octacity_server_application::{
  AgentCommandOutcome, AgentEnrollmentSecretKey, AgentPageProjection, AgentPoolCommandOutcome, AgentPoolPageProjection,
  AgentPoolProjection, AgentProjection, ApplicationFailure, AttemptDetailsProjection, AttemptState,
  BuildConfigurationCommandOutcome, BuildConfigurationPageProjection, BuildConfigurationProjection,
  BuildDetailsProjection, BuildState, CancelBuildCommandOutcome, DeleteAgentPoolCommandOutcome,
  DeleteProjectCommandOutcome, DependencyPolicyProjection as ApplicationDependencyPolicy,
  InternalTriggerDefinitionInput, InternalTriggerPageProjection, InternalTriggerProjection,
  InternalTriggerSourceStrategy as ApplicationInternalTriggerSource, JobEventPageProjection, JobProjection,
  ManagementInputError, ManagementInputFactory, ManualTriggerDefinitionInput, ManualTriggerDefinitionProjection,
  ManualTriggerInput, ManualTriggerOutcome, MutationDisposition as ApplicationMutationDisposition,
  NetworkPolicyProjection as ApplicationNetworkPolicy, OperatorAttentionPageProjection,
  OperatorAttentionTarget as ApplicationOperatorAttentionTarget, ParameterTypeProjection as ApplicationParameterType,
  PipelineCommandOutcome, PipelinePageProjection, PipelineProjection,
  PlatformArchitectureProjection as ApplicationPlatformArchitecture, PlatformOsProjection as ApplicationPlatformOs,
  ProjectCommandOutcome, ProjectPageProjection, ProjectProjection, RepositoryCommandOutcome, RepositoryPageProjection,
  RepositoryProjection, ResourceSearchIdentityProjection, ResourceSearchPageProjection, RetryBuildCommandOutcome,
  RetryClassProjection as ApplicationRetryClass, RuntimeClassProjection as ApplicationRuntimeClass, ScheduleProjection,
  ScheduledTriggerDefinitionInput, TriggerDefinitionKindProjection as ApplicationTriggerDefinitionKind,
  TriggerDefinitionPageProjection, TriggerKindProjection as ApplicationTriggerKind,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uuid::Uuid;

use super::{
  AcceptManualTriggerRequest, AgentCapacity, AgentCurrentExecution, AgentCurrentLeaseState, AgentDrainMode, AgentPage,
  AgentPlatform, AgentPoolAdmissionPolicy, AgentPoolDefinition, AgentPoolDrainState, AgentPoolFairnessPolicy,
  AgentPoolResource, AgentRequirements, AgentResource, AgentStatus, ArtifactPolicy, AttemptResource,
  AttemptStateResource, AttemptSummaryResource, BuildConfigurationDefinition, BuildConfigurationResource,
  BuildConfigurationSummaryPage, BuildConfigurationSummaryResource, BuildResource, BuildStateResource,
  BuildSummaryPage, BuildSummaryResource, CachePolicy, CancelBuildResponse, ContractValueError, CreateAgentPoolRequest,
  CreateBuildConfigurationRequest, CreateManualTriggerDefinitionRequest, CreatePipelineRequest, CreateProjectRequest,
  CreateRepositoryRequest, CreateScheduledTriggerDefinitionRequest, Cursor, CursorPage, DagEdgeResource,
  DeleteAgentPoolResponse, DeleteProjectResponse, DependencyPolicy, DrainAgentRequest, ErrorCode, ExecutionGuarantee,
  IDEMPOTENCY_KEY_HEADER, IdempotencyKey, InternalTriggerDefinitionRequest, InternalTriggerOutcome,
  InternalTriggerResource, InternalTriggerSource, IssueAgentEnrollmentRequest, IssueAgentEnrollmentResponse,
  JobAssignmentResource, JobEventPage, JobEventResource, JobExecution, JobQueueResource, JobResource,
  JobTerminalResource, ManualSource, ManualTriggerDefinitionResource, MoveProjectRequest, MutationDisposition,
  MutationResponse, NetworkPolicy, OPTIMISTIC_PRECONDITION_HEADER, OperatorAttentionCategory, OperatorAttentionCursor,
  OperatorAttentionItemResource, OperatorAttentionPage, OperatorAttentionSeverity, OperatorAttentionTargetKind,
  OperatorAttentionTargetResource, ParameterDefinition, ParameterSchema, ParameterType, PipelineDag, PipelineEdge,
  PipelineNode, PipelineResource, PipelineSummaryPage, PipelineSummaryResource, Platform, PlatformArchitecture,
  PlatformOs, PoolExecutionMode, PoolExecutionTarget, ProjectDetails, ProjectPolicyResource, ProjectResource,
  ProjectSummaryResource, PublishAgentPoolVersionRequest, PublishBuildConfigurationVersionRequest,
  PublishPipelineVersionRequest, PublishProjectPolicyRequest, PublishRepositoryVersionRequest,
  ReassignAgentPoolRequest, RenameProjectRequest, RepositoryDefinition, RepositoryResource, RepositorySelectionPolicy,
  RepositorySummaryPage, RepositorySummaryResource, ResourceSearchCursor as RestResourceSearchCursor,
  ResourceSearchKind, ResourceSearchPage, ResourceSearchResult, RetryBuildResponse, RetryClass, RetryPolicy,
  RuntimeClass, RuntimePolicy, ScheduleResource, TriggerCauseResource, TriggerDefinitionKind,
  TriggerDefinitionResource, TriggerDefinitionSummaryPage, TriggerDefinitionSummaryResource, TriggerEvaluationResponse,
  TriggerKind, VersionPrecondition,
};
use crate::RequestId;

mod agent;
use agent::set_agent_enabled;
mod agent_pool;
mod application;
mod artifact;
mod audit;
mod authorization;
mod cache;
mod configuration;
mod definition_discovery;
mod error;
mod execution;
mod factory;
mod factory_deletion;
mod factory_policies;
pub use factory_policies::FactoryPolicyManagementApplication;
mod factory_readiness;
mod factory_schema_wire;
pub use factory_readiness::FactoryReadinessManagementApplication;
mod factory_presets;
mod factory_roles;
pub use factory_presets::FactoryPresetManagementApplication;
pub use factory_roles::FactoryRoleManagementApplication;
mod factory_actions;
pub use factory_actions::FactoryActionManagementApplication;
pub mod integrations;
mod internal_trigger;
mod issue;
pub use issue::IssueManagementApplication;
mod issue_code_review;
pub use issue_code_review::IssueCodeReviewManagementApplication;
mod issue_outcomes;
mod issue_result_panels;
pub use issue_result_panels::IssueResultPanelManagementApplication;
mod issue_activity;
pub use issue_activity::IssueActivityManagementApplication;
mod issue_discussion;
pub use issue_discussion::IssueDiscussionManagementApplication;
mod issue_execution;
pub use issue_execution::IssueExecutionManagementApplication;
mod issue_source;
pub use issue_source::IssueSourceManagementApplication;
mod issue_workflow;
pub use issue_workflow::IssueWorkflowManagementApplication;
mod issue_documents;
mod job_event;
mod log_search;
mod manual_trigger;
mod operational;
mod operator_attention;
mod pipeline;
mod project;
mod project_documents;
mod representations;
mod resource_search;
mod retention;
mod routes;
mod schedule;
mod webhook;

use authorization::authorized_handler_error;
use factory::{
  admit_manual_factory_work, cancel_factory_run, confirm_factory_node_operation, create_factory_configuration,
  create_factory_flow_definition, get_current_factory_configuration, get_current_factory_flow_definition,
  get_factory_configuration, get_factory_flow_definition, get_factory_run, list_factory_configuration_choices,
  list_factory_diagnostics, list_factory_phase_ready, list_factory_runs, list_project_factory_configurations,
  list_project_factory_flow_definitions, list_project_factory_phase_ready, list_project_factory_runs,
  replace_factory_configuration, replace_factory_flow_definition, retry_factory_node, submit_factory_node_response,
  validate_factory_configuration, validate_factory_flow_data_schema, validate_factory_flow_definition,
};

pub(crate) use artifact::DEFAULT_ARTIFACT_LIMIT;
pub(crate) use audit::DEFAULT_AUDIT_LIMIT;

use agent::{drain_agent, get_agent, issue_agent_enrollment, list_agents, reassign_agent_pool};
use agent_pool::{
  create_agent_pool, delete_agent_pool, get_agent_pool, get_current_agent_pool, list_agent_pools, publish_agent_pool,
};
use application::{AgentEndpoints, AgentPoolManagementApplication};
pub use application::{
  AgentManagementApplication, ArtifactManagementApplication, AuditManagementApplication,
  BuildLogSearchManagementApplication, BuildManagementApplication, BuildResultRetentionManagementApplication,
  CacheManagementApplication, CatalogManagementApplication, ConfigurationManagementApplication,
  DefinitionManagementApplication, ExecutionManagementApplication, FactoryManagementApplication,
  InternalTriggerManagementApplication, JobEventManagementApplication, ManagementApplicationHandlers,
  ManualTriggerManagementApplication, OperationalMetadataManagementApplication, OperatorAttentionManagementApplication,
  PipelineManagementApplication, ProjectManagementApplication, ResourceSearchManagementApplication,
  ScheduleManagementApplication,
};
use artifact::{authorize_artifact_download, get_artifact, list_build_artifacts};
use audit::list_audit_facts;
use cache::{get_cache_session, list_build_cache_sessions};
use configuration::{
  create_build_configuration, create_repository, get_build_configuration, get_repository, publish_build_configuration,
  publish_repository,
};
use definition_discovery::{
  list_project_build_configurations, list_project_pipelines, list_project_repositories,
  list_project_trigger_definitions,
};
use error::ApiError;
use execution::{cancel_build, get_attempt, get_build, get_job, list_project_builds, retry_build};
use internal_trigger::{
  create_internal_trigger, get_internal_trigger, list_internal_triggers, publish_internal_trigger,
};
use job_event::read_job_events;
pub(crate) use log_search::DEFAULT_LOG_SEARCH_LIMIT;
use log_search::search_build_logs;
use manual_trigger::{accept_manual_trigger, create_manual_trigger_definition, get_manual_trigger_definition};
use operational::get_operational_metadata;
use operator_attention::list_operator_attention;
use pipeline::{create_pipeline, get_pipeline, publish_pipeline};
use project::{
  create_project, delete_project, get_project, get_project_environment_bindings, get_project_policy, list_projects,
  move_project, publish_project_policy, rename_project,
};
use representations::*;
use resource_search::search_resources;
use retention::{get_build_result_retention, place_build_result_hold, release_build_result_hold};
pub use routes::{ManagementAuthorizationOperation, management_authorization_operations, router};
use schedule::{create_scheduled_trigger_definition, get_schedule};
use webhook::{
  create_managed_webhook, create_unmanaged_webhook, delete_managed_webhook, observe_managed_webhook,
  rotate_managed_webhook,
};

const MAX_MANAGEMENT_BODY_BYTES: usize = 8 * 1024 * 1024;
pub(super) const DEFAULT_PAGE_LIMIT: u16 = 50;
pub(super) const DEFAULT_JOB_EVENT_LIMIT: u16 = 100;
pub(super) const DEFAULT_CACHE_SESSION_LIMIT: u16 = 50;

fn set_once<T, E>(slot: &mut Option<T>, value: T, name: &'static str) -> Result<(), E>
where
  E: serde::de::Error,
{
  if slot.replace(value).is_some() {
    Err(E::duplicate_field(name))
  } else {
    Ok(())
  }
}

/// Typed application handlers used by the v1 management REST adapter.
///
/// Construction accepts only application-layer command and query handlers. The
/// REST crate has no dependency on an infrastructure adapter.
pub struct ManagementApplication {
  inputs: ManagementInputFactory,
  factory: FactoryManagementApplication,
  integrations: Option<integrations::IntegrationManagementApplication>,
  issue_workflows: Option<IssueWorkflowManagementApplication>,
  issues: Option<IssueManagementApplication>,
  issue_executions: Option<IssueExecutionManagementApplication>,
  issue_activity: Option<IssueActivityManagementApplication>,
  issue_outcomes: Option<
    Arc<
      dyn octacity_server_application::AuthorizedManagementQueryHandler<
          octacity_server_application::GetIssueOutcomesQuery,
          Error = octacity_server_application::ApplicationError,
        >,
    >,
  >,
  issue_result_panels: Option<IssueResultPanelManagementApplication>,
  issue_discussion: Option<IssueDiscussionManagementApplication>,
  issue_documents: Option<issue_documents::Endpoints>,
  factory_actions: Option<FactoryActionManagementApplication>,
  factory_roles: Option<FactoryRoleManagementApplication>,
  factory_policies: Option<FactoryPolicyManagementApplication>,
  factory_readiness: Option<FactoryReadinessManagementApplication>,
  factory_presets: Option<FactoryPresetManagementApplication>,
  issue_sources: Option<IssueSourceManagementApplication>,
  issue_code_reviews: Option<IssueCodeReviewManagementApplication>,
  projects: ProjectManagementApplication,
  pipelines: PipelineManagementApplication,
  configurations: ConfigurationManagementApplication,
  agent_pools: AgentPoolManagementApplication,
  agents: AgentEndpoints,
  builds: BuildManagementApplication,
  definitions: DefinitionManagementApplication,
  schedules: ScheduleManagementApplication,
  internal_triggers: InternalTriggerManagementApplication,
  manual_triggers: ManualTriggerManagementApplication,
  job_events: JobEventManagementApplication,
  artifacts: ArtifactManagementApplication,
  cache: CacheManagementApplication,
  log_search: BuildLogSearchManagementApplication,
  retention: BuildResultRetentionManagementApplication,
  audit: AuditManagementApplication,
  operational: OperationalMetadataManagementApplication,
  resource_search: ResourceSearchManagementApplication,
  operator_attention: OperatorAttentionManagementApplication,
}

impl ManagementApplication {
  /// Reports installed Source routes, including retained task synchronization, without I/O.
  /// Optional legacy readers do not advertise the protected Source management family.
  pub fn source_management_readiness(&self) -> Option<bool> {
    let integration = self
      .integrations
      .as_ref()
      .and_then(|app| app.source_management_readiness());
    let required = self
      .integrations
      .as_ref()
      .is_some_and(|app| app.source_management_required);
    let sources = self.issue_sources.as_ref();
    if required || sources.is_some_and(|app| app.protected_ingress) {
      Some(integration.unwrap_or(!required) && sources.is_some_and(|app| app.protected_ingress && app.is_complete()))
    } else {
      integration
    }
  }

  /// Enables protected reusable-integration endpoints with explicitly supplied services.
  /// The ingress verifier must independently install a ProtectedIntegrationRequest.
  pub fn with_integrations(mut self, integrations: integrations::IntegrationManagementApplication) -> Self {
    self.integrations = Some(integrations);
    self
  }

  /// Creates the management adapter registered through the static Agent Pool slice.
  pub fn new(
    supported_pipeline_capabilities: impl IntoIterator<Item = String>,
    agent_enrollment_lifetime: Duration,
    agent_enrollment_secret_key: AgentEnrollmentSecretKey,
    handlers: ManagementApplicationHandlers,
  ) -> Result<Self, ManagementInputError> {
    let ManagementApplicationHandlers {
      operational,
      catalog,
      agents: agent_management,
      execution,
      audit,
      resource_search,
      operator_attention,
    } = handlers;
    let CatalogManagementApplication {
      projects,
      pipelines,
      configurations,
      definitions,
      schedules,
      internal_triggers,
      factory,
    } = catalog;
    let ExecutionManagementApplication {
      builds,
      manual_triggers,
      job_events,
      artifacts,
      cache,
      log_search,
      retention,
    } = execution;
    let AgentManagementApplication {
      pools: agent_pools,
      agents,
    } = agent_management;
    Ok(Self {
      inputs: ManagementInputFactory::new(
        supported_pipeline_capabilities,
        agent_enrollment_lifetime,
        agent_enrollment_secret_key,
      )?,
      projects,
      pipelines,
      configurations,
      factory,
      integrations: None,
      issue_workflows: None,
      issues: None,
      issue_executions: None,
      issue_discussion: None,
      issue_documents: None,
      factory_actions: None,
      factory_roles: None,
      factory_policies: None,
      factory_readiness: None,
      factory_presets: None,
      issue_activity: None,
      issue_outcomes: None,
      issue_result_panels: None,
      issue_sources: None,
      issue_code_reviews: None,
      agent_pools,
      agents,
      builds,
      definitions,
      schedules,
      internal_triggers,
      manual_triggers,
      job_events,
      artifacts,
      cache,
      log_search,
      retention,
      audit,
      operational,
      resource_search,
      operator_attention,
    })
  }
}

async fn openapi() -> Json<Value> {
  Json(super::openapi_document())
}

async fn api_not_found(Extension(request_id): Extension<RequestId>, OriginalUri(uri): OriginalUri) -> ApiError {
  let unsupported_version = uri
    .path()
    .strip_prefix("/api/")
    .and_then(|path| path.split('/').next())
    .is_some_and(|version| version != "v1");
  if unsupported_version {
    ApiError::new(
      StatusCode::NOT_FOUND,
      ErrorCode::UnsupportedApiVersion,
      "management API version is not supported",
      &request_id,
    )
  } else {
    ApiError::new(
      StatusCode::NOT_FOUND,
      ErrorCode::NotFound,
      "management route was not found",
      &request_id,
    )
  }
}

fn body<T>(payload: Result<Json<T>, JsonRejection>, request_id: &RequestId) -> Result<T, ApiError> {
  payload.map(|Json(value)| value).map_err(|error| {
    let (status, code) = match error.status() {
      StatusCode::UNSUPPORTED_MEDIA_TYPE => (StatusCode::UNSUPPORTED_MEDIA_TYPE, ErrorCode::UnsupportedMediaType),
      StatusCode::PAYLOAD_TOO_LARGE => (StatusCode::PAYLOAD_TOO_LARGE, ErrorCode::PayloadTooLarge),
      _ => (StatusCode::BAD_REQUEST, ErrorCode::InvalidRequest),
    };
    ApiError::new(status, code, "request body is not valid for this operation", request_id)
  })
}

fn query_error(_error: QueryRejection, request_id: &RequestId) -> ApiError {
  ApiError::new(
    StatusCode::BAD_REQUEST,
    ErrorCode::InvalidRequest,
    "query parameters are invalid",
    request_id,
  )
}

fn idempotency_key(headers: &HeaderMap, request_id: &RequestId) -> Result<IdempotencyKey, ApiError> {
  headers
    .get(IDEMPOTENCY_KEY_HEADER)
    .ok_or_else(|| {
      ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorCode::InvalidIdempotencyKey,
        "Idempotency-Key is required",
        request_id,
      )
    })
    .and_then(|value| {
      IdempotencyKey::from_header(value).map_err(|_| {
        ApiError::new(
          StatusCode::BAD_REQUEST,
          ErrorCode::InvalidIdempotencyKey,
          "Idempotency-Key is invalid",
          request_id,
        )
      })
    })
}

fn precondition(headers: &HeaderMap, request_id: &RequestId) -> Result<VersionPrecondition, ApiError> {
  headers
    .get(OPTIMISTIC_PRECONDITION_HEADER)
    .ok_or_else(|| {
      ApiError::new(
        StatusCode::PRECONDITION_REQUIRED,
        ErrorCode::PreconditionRequired,
        "If-Match is required",
        request_id,
      )
    })
    .and_then(|value| {
      VersionPrecondition::from_header(value).map_err(|_| {
        ApiError::new(
          StatusCode::BAD_REQUEST,
          ErrorCode::InvalidRequest,
          "If-Match must contain one strong positive version",
          request_id,
        )
      })
    })
}

fn optional_precondition(headers: &HeaderMap, request_id: &RequestId) -> Result<Option<VersionPrecondition>, ApiError> {
  headers
    .get(OPTIMISTIC_PRECONDITION_HEADER)
    .map(|value| {
      VersionPrecondition::from_header(value).map_err(|_| {
        ApiError::new(
          StatusCode::BAD_REQUEST,
          ErrorCode::InvalidRequest,
          "If-Match must contain one strong positive version",
          request_id,
        )
      })
    })
    .transpose()
}

fn invalid_input(error: ManagementInputError, request_id: &RequestId) -> ApiError {
  let response = ApiError::new(
    StatusCode::BAD_REQUEST,
    ErrorCode::InvalidRequest,
    &error.to_string(),
    request_id,
  );
  if let ManagementInputError::FactoryValidation(report) = error {
    response.with_factory_diagnostics(&report)
  } else {
    response
  }
}

fn application_error(failure: ApplicationFailure, request_id: &RequestId) -> ApiError {
  match failure {
    ApplicationFailure::Invalid => ApiError::new(
      StatusCode::BAD_REQUEST,
      ErrorCode::InvalidRequest,
      "application command is invalid",
      request_id,
    ),
    ApplicationFailure::NotFound => ApiError::new(
      StatusCode::NOT_FOUND,
      ErrorCode::NotFound,
      "requested resource was not found",
      request_id,
    ),
    ApplicationFailure::Conflict => ApiError::new(
      StatusCode::CONFLICT,
      ErrorCode::Conflict,
      "authoritative state conflicts with the request",
      request_id,
    ),
    ApplicationFailure::PreconditionFailed => ApiError::new(
      StatusCode::PRECONDITION_FAILED,
      ErrorCode::PreconditionFailed,
      "the supplied resource version is no longer current",
      request_id,
    ),
    ApplicationFailure::CapabilityUnavailable => ApiError::new(
      StatusCode::UNPROCESSABLE_ENTITY,
      ErrorCode::CapabilityUnavailable,
      "the selected adapter does not support this operation",
      request_id,
    ),
    ApplicationFailure::Unavailable => ApiError::new(
      StatusCode::SERVICE_UNAVAILABLE,
      ErrorCode::Unavailable,
      "a required server dependency is unavailable",
      request_id,
    ),
    ApplicationFailure::Internal => ApiError::new(
      StatusCode::INTERNAL_SERVER_ERROR,
      ErrorCode::Internal,
      "the server could not safely represent the result",
      request_id,
    ),
  }
}

fn default_page_limit() -> u16 {
  DEFAULT_PAGE_LIMIT
}

fn default_job_event_limit() -> u16 {
  DEFAULT_JOB_EVENT_LIMIT
}

fn now_unix_ms(request_id: &RequestId) -> Result<i64, ApiError> {
  let milliseconds = SystemTime::now()
    .duration_since(UNIX_EPOCH)
    .map_err(|_| clock_error(request_id))?
    .as_millis();
  i64::try_from(milliseconds).map_err(|_| clock_error(request_id))
}

fn clock_error(request_id: &RequestId) -> ApiError {
  ApiError::new(
    StatusCode::INTERNAL_SERVER_ERROR,
    ErrorCode::Internal,
    "the server clock cannot represent the current time",
    request_id,
  )
}
