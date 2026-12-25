use std::sync::Arc;

use octacity_server_api_rest::{
  JobEventNotificationHub,
  v1::{
    AgentManagementApplication, ArtifactManagementApplication, AuditManagementApplication,
    BuildLogSearchManagementApplication, BuildManagementApplication, BuildResultRetentionManagementApplication,
    CacheManagementApplication, CatalogManagementApplication, ConfigurationManagementApplication,
    DefinitionManagementApplication, ExecutionManagementApplication, FactoryManagementApplication,
    InternalTriggerManagementApplication, JobEventManagementApplication, ManagementApplication,
    ManagementApplicationHandlers, ManualTriggerManagementApplication, OperationalMetadataManagementApplication,
    OperatorAttentionManagementApplication, PipelineManagementApplication, ProjectManagementApplication,
    ResourceSearchManagementApplication, ScheduleManagementApplication,
  },
};
use octacity_server_application::{
  AgentEnrollmentHandler, AgentHandlers, AgentPoolHandlers, ArtifactHandlers, AuditQueries, AuthorizedCommandHandler,
  AuthorizedQueryHandler, BuildConfigurationHandlers, BuildHandlers, BuildLogSearch, BuildResultRetentionHandlers,
  CacheSessionHandlers, DefinitionHandlers, DurableManualTriggerService, DurableRetryPolicy, InternalTriggerHandlers,
  JobEventLongPoll, JobSpecToolchainPolicy, ManagementAuthorizationPolicy, ManagementOperationalMetadataProjection,
  ManualTriggerRetryWorker, ManualTriggerService, OperationalMetadataQueries, OperatorAttentionHandlers,
  PipelineHandlers, ProjectHandlers, ResourceSearchHandlers, RevisionResolver, ScheduleHandlers,
  StoreBackedEffectiveProjectPolicySource, StoreBackedManualTriggerContext, WebhookDeliveryVerifier,
  WebhookIngressService, WebhookManagementProvider, WebhookManagementService,
};
use octacity_server_store_postgres::{PostgresAuthoritativeStore, PostgresLogSearchIndex, PostgresStore};
use octacity_server_webhook::WebhookAdapterRegistry;
use tokio_util::sync::CancellationToken;

use super::{
  ServerRuntimeError,
  webhook::{HostedWebhookVerifier, UnavailableWebhookVerifier},
};

// HTTP wait only; the shared intake retains its own original leases/deadlines.
const ISSUE_EXECUTION_PUBLICATION_WAIT: std::time::Duration = std::time::Duration::from_secs(5);

pub(super) struct ApplicationComponents {
  pub(super) management: ManagementApplication,
  pub(super) trigger_service: Arc<ManualTriggerService>,
  pub(super) manual_trigger_retries: ManualTriggerRetryWorker,
  pub(super) webhook_ingress: Arc<WebhookIngressService>,
  pub(super) webhook_verifier: Arc<dyn WebhookDeliveryVerifier>,
  pub(super) webhook_provider: Arc<dyn WebhookManagementProvider>,
}

type WebhookHostConfiguration = (
  Arc<WebhookAdapterRegistry>,
  octacity_server_application::WebhookCallbackOrigin,
  std::time::Duration,
  std::time::Duration,
);

pub(super) struct ApplicationAssembly {
  pub(super) management_policy: Arc<dyn ManagementAuthorizationPolicy>,
  pub(super) source_management: Option<Arc<crate::runtime::sources::source_management::SourceManagement>>,
  pub(super) managed_issue_sources: Option<crate::runtime::integrations::integration_management::ManagedIssueSources>,
  pub(super) issue_integrations: super::IssueRuntimeIntegrations,
  pub(super) store: Arc<PostgresStore>,
  pub(super) authoritative_store: Arc<PostgresAuthoritativeStore>,
  pub(super) toolchain: JobSpecToolchainPolicy,
  pub(super) supported_pipeline_capabilities: Vec<String>,
  pub(super) agent_enrollment_lifetime: std::time::Duration,
  pub(super) readiness_maximum_age: std::time::Duration,
  pub(super) agent_enrollment_secret_key: octacity_server_application::AgentEnrollmentSecretKey,
  pub(super) webhook_configuration: Option<WebhookHostConfiguration>,
  pub(super) revision_resolver: Arc<dyn RevisionResolver>,
  pub(super) dependency_fetcher: Option<Arc<dyn octacity_server_application::FactoryDependencyFetcher>>,
  pub(super) cancellation: CancellationToken,
  pub(super) vcs_retry_policy: DurableRetryPolicy,
  pub(super) trigger_claim_lifetime: std::time::Duration,
  pub(super) artifacts: Arc<ArtifactHandlers<PostgresStore, octacity_artifact_s3::S3ArtifactStore>>,
  pub(super) object_storage: Arc<octacity_artifact_s3::S3ArtifactStore>,
  pub(super) cache: Arc<CacheSessionHandlers<PostgresStore>>,
  pub(super) log_search_index: Arc<PostgresLogSearchIndex>,
  pub(super) operational_metadata: ManagementOperationalMetadataProjection,
  pub(super) integrations: Option<octacity_server_api_rest::integrations::IntegrationManagementApplication>,
}

pub(super) fn management_application(
  assembly: ApplicationAssembly,
) -> Result<ApplicationComponents, ServerRuntimeError> {
  let ApplicationAssembly {
    management_policy,
    managed_issue_sources,
    source_management,
    issue_integrations,
    store,
    authoritative_store,
    toolchain,
    supported_pipeline_capabilities,
    agent_enrollment_lifetime,
    readiness_maximum_age,
    agent_enrollment_secret_key,
    webhook_configuration,
    revision_resolver,
    dependency_fetcher,
    cancellation,
    vcs_retry_policy,
    trigger_claim_lifetime,
    artifacts,
    object_storage,
    cache,
    log_search_index,
    operational_metadata,
    integrations,
  } = assembly;
  let projects = Arc::new(ProjectHandlers::new(store.clone()));
  let pipelines = Arc::new(PipelineHandlers::new(store.clone()));
  let configurations = Arc::new(BuildConfigurationHandlers::new(store.clone()));
  let pools = Arc::new(AgentPoolHandlers::new(store.clone()));
  let agents = Arc::new(AgentHandlers::new(store.clone()));
  let enrollments = Arc::new(AgentEnrollmentHandler::new(store.clone()));
  let builds = Arc::new(BuildHandlers::new(authoritative_store.clone()));
  let definitions = Arc::new(DefinitionHandlers::new(store.clone()));
  let schedules = Arc::new(ScheduleHandlers::new(store.clone()));
  let internal_triggers = Arc::new(InternalTriggerHandlers::new(store.clone()));
  let policy_source = Arc::new(StoreBackedEffectiveProjectPolicySource::new(store.clone()));
  let execution_context = Arc::new(octacity_server_application::StoreBackedBuildExecutionContext::new(
    store.clone(),
    store.clone(),
    policy_source.clone(),
    toolchain.clone(),
  ));
  let trigger_context = Arc::new(StoreBackedManualTriggerContext::new(
    store.clone(),
    policy_source,
    toolchain,
  ));
  let manual_triggers = Arc::new(ManualTriggerService::new(
    authoritative_store.clone(),
    trigger_context,
    revision_resolver.clone(),
  ));
  let durable_manual_triggers = Arc::new(DurableManualTriggerService::new(
    manual_triggers.clone(),
    store.clone(),
    vcs_retry_policy,
    trigger_claim_lifetime,
  ));
  let manual_trigger_retries = ManualTriggerRetryWorker::new(manual_triggers.clone(), store.clone(), vcs_retry_policy);
  let (verifier, provider, callback_base): (
    Arc<dyn WebhookDeliveryVerifier>,
    Arc<dyn WebhookManagementProvider>,
    Option<octacity_server_application::WebhookCallbackOrigin>,
  ) = match webhook_configuration {
    Some((registry, callback_base, operation_timeout, cancellation_grace)) => {
      let hosted = Arc::new(HostedWebhookVerifier {
        registry,
        operation_timeout,
        cancellation_grace,
        cancellation: cancellation.child_token(),
      });
      (hosted.clone(), hosted, Some(callback_base))
    }
    None => {
      let unavailable = Arc::new(UnavailableWebhookVerifier);
      (unavailable.clone(), unavailable, None)
    }
  };
  let webhook_management = Arc::new(WebhookManagementService::new(
    store.clone(),
    store.clone(),
    store.clone(),
    provider.clone(),
    callback_base,
  ));
  let webhook_ingress = Arc::new(WebhookIngressService::new(store.clone(), store.clone()));
  let job_events = Arc::new(JobEventLongPoll::new(
    store.clone(),
    Arc::new(JobEventNotificationHub::default()),
  ));
  let retention = Arc::new(BuildResultRetentionHandlers::new(store.clone()));
  let audit = Arc::new(AuditQueries::new(store.clone()));
  let resource_search = Arc::new(ResourceSearchHandlers::new(store.clone()));
  let operator_attention = Arc::new(OperatorAttentionHandlers::new(store.clone()));
  let workflows = Arc::new(octacity_server_application::IssueWorkflowHandlers::new(store.clone()));
  let workflow_commands = authorized_commands(&management_policy, workflows.clone());
  let workflow_queries = authorized_queries(&management_policy, workflows);
  let source_queries = source_management.map(|sources| {
    authorized_queries(
      &sources.policy,
      Arc::new(octacity_server_application::InstalledFactorySourceHandlers::new(
        sources.clone(),
      )),
    )
  });
  let factory =
    octacity_server_application::FactoryConfigurationHandlers::with_policy(store.clone(), management_policy.clone())
      .with_project_policies(store.clone())
      .with_repositories(store.clone())
      .with_verification_inputs(store.clone())
      .with_published_flows(store.clone())
      .with_issue_status_actions(workflow_queries.clone())
      .with_issue_properties(store.clone());
  let factory = Arc::new(match &source_queries {
    Some(sources) => factory.with_source_actions(sources.clone()),
    None => factory,
  });
  let log_search = Arc::new(BuildLogSearch::new(store.clone(), log_search_index));
  let operational_metadata = Arc::new(OperationalMetadataQueries::new(operational_metadata));
  let project_commands = authorized_commands(&management_policy, projects.clone());
  let project_documents = Arc::new(
    octacity_server_application::ProjectTextIntake::new(
      store.clone(),
      object_storage.clone(),
      revision_resolver.clone(),
      management_policy.clone(),
      Arc::new(octacity_server_application::SystemFactoryExecutionClock),
    )
    .with_repositories(store.clone())
    .with_issue_documents(store.clone()),
  );
  let pipeline_commands = authorized_commands(&management_policy, pipelines.clone());
  let configuration_commands = authorized_commands(&management_policy, configurations.clone());
  let pool_commands = authorized_commands(&management_policy, pools.clone());
  let agent_commands = authorized_commands(&management_policy, agents.clone());
  let enrollment_commands = authorized_commands(&management_policy, enrollments);
  let build_commands = authorized_commands(&management_policy, builds.clone());
  let definition_commands = authorized_commands(&management_policy, definitions.clone());
  let schedule_commands = authorized_commands(&management_policy, schedules.clone());
  let internal_trigger_commands = authorized_commands(&management_policy, internal_triggers.clone());
  let webhook_commands = authorized_commands(&management_policy, webhook_management);
  let manual_trigger_commands = authorized_commands(&management_policy, durable_manual_triggers);
  let retention_commands = authorized_commands(&management_policy, retention.clone());
  let project_queries = authorized_queries(&management_policy, projects);
  let pipeline_queries = authorized_queries(&management_policy, pipelines);
  let configuration_queries = authorized_queries(&management_policy, configurations);
  let definition_queries = authorized_queries(&management_policy, definitions);
  let pool_queries = authorized_queries(&management_policy, pools);
  let agent_queries = authorized_queries(&management_policy, agents);
  let build_queries = authorized_queries(&management_policy, builds);
  let schedule_queries = authorized_queries(&management_policy, schedules);
  let internal_trigger_queries = authorized_queries(&management_policy, internal_triggers);
  let job_event_queries = authorized_queries(&management_policy, job_events.clone());
  let artifact_queries = authorized_queries(&management_policy, artifacts);
  let cache_queries = authorized_queries(&management_policy, cache);
  let log_search_queries = authorized_queries(&management_policy, log_search);
  let retention_queries = authorized_queries(&management_policy, retention);
  let audit_queries = authorized_queries(&management_policy, audit);
  let resource_search_queries = authorized_queries(&management_policy, resource_search);
  let operator_attention_queries = authorized_queries(&management_policy, operator_attention);
  let operational_queries = authorized_queries(&management_policy, operational_metadata);
  let flow_handlers =
    octacity_server_application::FactoryFlowDefinitionHandlers::new(store.clone(), management_policy.clone())
      .with_repositories(store.clone())
      .with_verification_inputs(store.clone())
      .with_issue_status_actions(workflow_queries.clone())
      .with_issue_properties(store.clone());
  let flow_handlers = Arc::new(match &source_queries {
    Some(sources) => flow_handlers.with_source_actions(sources.clone()),
    None => flow_handlers,
  });
  let flow_commands = authorized_commands(&management_policy, flow_handlers.clone());
  let flow_queries = authorized_queries(&management_policy, flow_handlers);
  let factory_admission = authorized_commands(
    &management_policy,
    Arc::new(
      octacity_server_application::FactoryAdmissionHandlers::with_policy(
        store.clone(),
        revision_resolver.clone(),
        management_policy.clone(),
      )
      .with_execution_catalog(store.clone())
      .with_repositories(store.clone())
      .with_verification_inputs(store.clone()),
    ),
  );
  let factory_discovery = authorized_queries(
    &management_policy,
    Arc::new(
      octacity_server_application::FactoryDiscoveryHandlers::with_policy(store.clone(), management_policy.clone())
        .with_issue_associations(store.clone())
        .with_runner_diagnostics(store.clone())
        .with_action_projection(
          store.clone(),
          Arc::new(octacity_server_application::SystemFactoryExecutionClock),
        )
        .with_profile_diagnostics(store.clone()),
    ),
  );
  let factory_commands = authorized_commands(&management_policy, factory.clone());
  let factory_control = authorized_commands(
    &management_policy,
    Arc::new(octacity_server_application::FactoryOperatorHandlers::new(
      store.clone(),
      management_policy.clone(),
    )),
  );
  let factory_queries = authorized_queries(&management_policy, factory);
  let factory_actions = authorized_queries(
    &management_policy,
    Arc::new(
      octacity_server_application::FactoryActionHandlers::new(
        store.clone(),
        management_policy.clone(),
        Arc::new(octacity_server_application::SystemFactoryExecutionClock),
      )
      .with_issue_associations(store.clone()),
    ),
  );
  let roles = Arc::new(
    octacity_server_application::FactoryRoleProfileHandlers::with_policy(store.clone(), management_policy.clone())
      .with_issue_properties(store.clone()),
  );
  let skills = Arc::new(octacity_server_application::ProjectSkillImport::new(
    store.clone(),
    object_storage.clone(),
    management_policy.clone(),
    Arc::new(octacity_server_application::SystemFactoryExecutionClock),
  ));
  let role_commands = authorized_commands(&management_policy, roles.clone());
  let role_queries = authorized_queries(&management_policy, roles);
  let role_management =
    octacity_server_api_rest::v1::FactoryRoleManagementApplication::new(role_commands.clone(), role_queries.clone())
      .with_runtime_settings(role_commands, role_queries)
      .with_skills(
        authorized_commands(&management_policy, skills.clone()),
        authorized_queries(&management_policy, skills),
      );
  let policy_handlers = Arc::new(octacity_server_application::FactoryProjectPolicyHandlers::new(
    store.clone(),
    management_policy.clone(),
  ));
  let policy_management = octacity_server_api_rest::v1::FactoryPolicyManagementApplication::new(
    authorized_commands(&management_policy, policy_handlers.clone()),
    authorized_queries(&management_policy, policy_handlers),
  );
  let issues = Arc::new(octacity_server_application::IssueHandlers::new(
    store.clone(),
    management_policy.clone(),
  ));
  let issue_materials = Arc::new(octacity_server_application::IssueMaterialHandlers::new(
    store.clone(),
    store.clone(),
    management_policy.clone(),
    Arc::new(octacity_server_application::SystemFactoryExecutionClock),
  ));
  let issue_commands = authorized_commands(&management_policy, issues.clone());
  let issue_queries = authorized_queries(&management_policy, issues);
  let discussion = Arc::new(octacity_server_application::IssueDiscussionHandlers::new(
    store.clone(),
    management_policy.clone(),
    Arc::new(octacity_server_application::SystemFactoryExecutionClock),
  ));
  let material_readers = Arc::new(
    octacity_server_application::IssueSnapshotMaterialReaders::new(authorized_queries(
      &management_policy,
      discussion.clone(),
    ))
    .with_documents(
      authorized_queries(&management_policy, project_documents.clone()),
      authorized_queries(&management_policy, project_documents.clone()),
      store.clone(),
    ),
  );
  let executions = Arc::new(
    octacity_server_application::IssueExecutionHandlers::new(store.clone(), store.clone(), management_policy.clone())
      .with_materials(material_readers.clone()),
  );
  let retained_artifacts = Arc::new(
    octacity_server_application::FactoryArtifactReader::new(store.clone(), authoritative_store, object_storage.clone())
      .with_project_inputs(store.clone())
      .with_source_inputs(store.clone()),
  );
  let readiness = octacity_server_application::FactoryReadinessHandlers::new(
    store.clone(),
    management_policy.clone(),
    Arc::new(octacity_server_application::SystemFactoryExecutionClock),
    readiness_maximum_age,
  )
  .map_err(|_| ServerRuntimeError::InvalidAgentPolicy)?
  .with_project_policies(store.clone())
  .with_repositories(configuration_queries.clone())
  .with_artifacts(retained_artifacts.clone())
  .with_verification_inputs(store.clone())
  .with_placement(
    octacity_server_application::FactoryReadinessPlacement::new(
      execution_context,
      agent_queries.clone(),
      pool_queries.clone(),
    )
    .with_dependency_preparation(store.clone(), dependency_fetcher),
  );
  let readiness = Arc::new(match &source_queries {
    Some(sources) => readiness
      .with_sources(sources.clone())
      .with_source_actions(sources.clone()),
    None => readiness,
  });
  let presets = octacity_server_application::FactoryPresetHandlers::new(store.clone(), management_policy.clone())
    .with_issue_properties(store.clone())
    .with_repositories(configuration_queries.clone())
    .with_flows(flow_queries.clone())
    .with_artifacts(retained_artifacts.clone());
  let presets = Arc::new(match source_queries {
    Some(sources) => presets.with_sources(sources.clone()).with_source_actions(sources),
    None => presets,
  });
  let result_artifacts = Arc::new(octacity_server_application::IssueArtifactHandlers::new(
    executions.clone(),
    retained_artifacts.clone(),
    Arc::new(octacity_server_application::SystemFactoryExecutionClock),
    management_policy.clone(),
  ));
  let execution_publication = Arc::new(
    octacity_server_application::IssueExecutionPublisher::new(
      store.clone(),
      store.clone(),
      object_storage,
      revision_resolver,
      management_policy.clone(),
      Arc::new(octacity_server_application::SystemFactoryExecutionClock),
    )
    .with_execution_catalog(store.clone())
    .with_repositories(store.clone())
    .with_materials(material_readers),
  );
  let super::IssueRuntimeIntegrations {
    sources: issue_sources,
    code_reviews,
  } = issue_integrations;
  let reviews = Arc::new(
    octacity_server_application::IssueCodeReviewHandlers::new(
      store.clone(),
      code_reviews.unwrap_or_else(|| Arc::new(UnavailableIssueCodeReviews)),
      management_policy.clone(),
      Arc::new(octacity_server_application::SystemFactoryExecutionClock),
    )
    .with_execution_reader(executions.clone()),
  );
  let (sources, source_policy, protected_sources) = if let Some(managed) = managed_issue_sources {
    (managed.handlers, managed.policy, true)
  } else {
    let (reader, mappings, refresh_policy) = match issue_sources {
      Some(super::IssueSourceRuntimeInstallation {
        reader,
        mappings,
        refresh_policy,
      }) => (reader, mappings, Some(refresh_policy)),
      None => (
        Arc::new(UnavailableIssueSource) as Arc<dyn octacity_server_application::WorkSourceObservations>,
        vec![],
        None,
      ),
    };
    let sources = octacity_server_application::IssueSourceHandlers::new(
      store.clone(),
      reader,
      management_policy.clone(),
      Arc::new(octacity_server_application::SystemFactoryExecutionClock),
    )
    .with_source_mappings(mappings)
    .map_err(|_| ServerRuntimeError::InvalidManagementPolicy)?;
    let sources = Arc::new(match refresh_policy {
      Some(policy) => sources
        .with_refresh_policy(policy)
        .map_err(|_| ServerRuntimeError::InvalidManagementPolicy)?,
      None => sources,
    });
    (sources, management_policy.clone(), false)
  };
  let application = ManagementApplication::new(
    supported_pipeline_capabilities,
    agent_enrollment_lifetime,
    agent_enrollment_secret_key,
    ManagementApplicationHandlers::new(
      OperationalMetadataManagementApplication::new(operational_queries),
      CatalogManagementApplication::new(
        ProjectManagementApplication::new(project_commands, project_queries),
        PipelineManagementApplication::new(pipeline_commands, pipeline_queries),
        ConfigurationManagementApplication::new(configuration_commands, configuration_queries),
        DefinitionManagementApplication::new(definition_commands, webhook_commands, definition_queries),
        ScheduleManagementApplication::new(schedule_commands, schedule_queries),
        InternalTriggerManagementApplication::new(internal_trigger_commands, internal_trigger_queries),
        FactoryManagementApplication::new(
          factory_commands,
          factory_queries,
          flow_commands,
          flow_queries,
          factory_admission,
          factory_discovery,
          factory_control.clone(),
        ),
      ),
      AgentManagementApplication::new(
        pool_commands,
        pool_queries,
        agent_commands,
        agent_queries,
        enrollment_commands,
      ),
      ExecutionManagementApplication::new(
        BuildManagementApplication::new(build_commands, build_queries),
        ManualTriggerManagementApplication::new(manual_trigger_commands),
        JobEventManagementApplication::new(job_event_queries),
        ArtifactManagementApplication::new(artifact_queries),
        CacheManagementApplication::new(cache_queries),
        BuildLogSearchManagementApplication::new(log_search_queries),
        BuildResultRetentionManagementApplication::new(retention_commands, retention_queries),
      ),
      AuditManagementApplication::new(audit_queries),
      ResourceSearchManagementApplication::new(resource_search_queries),
      OperatorAttentionManagementApplication::new(operator_attention_queries),
    ),
  )
  .map_err(|_| ServerRuntimeError::InvalidManagementPolicy)?
  .with_project_documents(
    authorized_commands(&management_policy, project_documents.clone()),
    authorized_queries(&management_policy, project_documents.clone()),
  )
  .with_issue_documents(
    authorized_commands(&management_policy, project_documents.clone()),
    authorized_queries(&management_policy, project_documents),
  )
  .with_factory_readiness(
    octacity_server_api_rest::v1::FactoryReadinessManagementApplication::new(authorized_queries(
      &management_policy,
      readiness,
    )),
  )
  .with_factory_presets(octacity_server_api_rest::v1::FactoryPresetManagementApplication::new(
    authorized_queries(&management_policy, presets),
  ))
  .with_factory_roles(role_management)
  .with_factory_policies(policy_management)
  .with_factory_definition_deletion(authorized_commands(
    &management_policy,
    Arc::new(octacity_server_application::FactoryDefinitionDeletionHandlers::new(
      store.clone(),
    )),
  ))
  .with_factory_profile_selection(factory_control)
  .with_factory_actions(
    octacity_server_api_rest::v1::FactoryActionManagementApplication::new(factory_actions.clone())
      .with_observations(factory_actions),
  )
  .with_issue_workflows(octacity_server_api_rest::v1::IssueWorkflowManagementApplication::new(
    workflow_commands,
    workflow_queries,
  ))
  .with_issue_result_panels(
    octacity_server_api_rest::v1::IssueResultPanelManagementApplication::new(
      authorized_queries(&management_policy, executions.clone()),
      authorized_queries(&management_policy, result_artifacts),
    ),
  )
  .with_issue_activity(
    octacity_server_api_rest::v1::IssueActivityManagementApplication::new(authorized_queries(
      &management_policy,
      Arc::new(octacity_server_application::IssueActivityHandlers::new(
        store.clone(),
        Arc::new(octacity_server_application::SystemFactoryExecutionClock),
      )),
    ))
    .with_results(authorized_queries(&management_policy, executions.clone())),
  )
  .with_issue_discussion(octacity_server_api_rest::v1::IssueDiscussionManagementApplication::new(
    authorized_commands(&management_policy, discussion.clone()),
    authorized_queries(&management_policy, discussion),
  ))
  .with_issue_executions(
    octacity_server_api_rest::v1::IssueExecutionManagementApplication::new(authorized_queries(
      &management_policy,
      executions.clone(),
    ))
    .with_snapshot_queries(authorized_queries(&management_policy, executions.clone()))
    .with_legacy_work(authorized_queries(&management_policy, executions.clone()))
    .with_journal(
      authorized_queries(&management_policy, executions.clone()),
      authorized_queries(
        &management_policy,
        Arc::new(octacity_server_application::IssueExecutionJournalHandlers::new(
          executions.clone(),
          store.clone(),
          job_events,
        )),
      ),
    )
    .with_publication(
      authorized_commands(&management_policy, executions),
      authorized_commands(&management_policy, execution_publication),
      Arc::new(
        octacity_server_application::StoreIssueExecutionPreparationDiagnostics::new(
          store.clone(),
          store.clone(),
          Arc::new(octacity_server_application::SystemFactoryExecutionClock),
        ),
      ),
      ISSUE_EXECUTION_PUBLICATION_WAIT,
    ),
  )
  .with_issue_outcomes(authorized_queries(
    &management_policy,
    Arc::new(octacity_server_application::IssueOutcomeHandlers::new(
      store.clone(),
      management_policy.clone(),
      octacity_server_application::IssueOutcomeLinkReaders::new(
        store.clone(),
        retained_artifacts,
        reviews.clone(),
        Arc::new(octacity_server_application::SystemFactoryExecutionClock),
      ),
    )),
  ))
  .with_issue_code_reviews(
    octacity_server_api_rest::v1::IssueCodeReviewManagementApplication::new(
      authorized_commands(&management_policy, reviews.clone()),
      authorized_queries(&management_policy, reviews.clone()),
    )
    .with_checks(authorized_queries(&management_policy, reviews)),
  )
  .with_issue_sources(
    octacity_server_api_rest::v1::IssueSourceManagementApplication::new(authorized_queries(
      &source_policy,
      sources.clone(),
    ))
    .with_protected_ingress(protected_sources)
    .with_commands(authorized_commands(&source_policy, sources.clone()))
    .with_resolution(authorized_commands(&source_policy, sources))
    .with_projection_queries(authorized_queries(
      &source_policy,
      Arc::new(octacity_server_application::IssueSynchronizationHandlers::new(
        store.clone(),
        Arc::new(octacity_server_application::SystemFactoryExecutionClock),
      )),
    )),
  )
  .with_issues(
    octacity_server_api_rest::v1::IssueManagementApplication::new(issue_commands.clone(), issue_queries.clone())
      .with_materials(authorized_commands(&management_policy, issue_materials))
      .with_retention(issue_commands, issue_queries),
  );
  let application = match integrations {
    Some(integrations) => application.with_integrations(integrations),
    None => application,
  };
  Ok(ApplicationComponents {
    management: application,
    trigger_service: manual_triggers,
    manual_trigger_retries,
    webhook_ingress,
    webhook_verifier: verifier,
    webhook_provider: provider,
  })
}

fn authorized_commands<H>(
  policy: &Arc<dyn ManagementAuthorizationPolicy>,
  handler: Arc<H>,
) -> Arc<AuthorizedCommandHandler<H>> {
  Arc::new(AuthorizedCommandHandler::new(policy.clone(), handler))
}

fn authorized_queries<H>(
  policy: &Arc<dyn ManagementAuthorizationPolicy>,
  handler: Arc<H>,
) -> Arc<AuthorizedQueryHandler<H>> {
  Arc::new(AuthorizedQueryHandler::new(policy.clone(), handler))
}

// Default task composition retains metadata and local pull control without installing a provider.
pub(super) struct UnavailableIssueSource;
#[async_trait::async_trait]
impl octacity_server_application::WorkSourceObservations for UnavailableIssueSource {
  async fn read(
    &self,
    _: &octacity_server_application::ManagementRequestContext,
    _: octacity_server_application::ReadWorkSourceObservations,
  ) -> Result<octacity_server_application::WorkSourceObservationPage, octacity_server_application::ApplicationError> {
    Err(octacity_server_application::ApplicationError::capability_unavailable())
  }
}

struct UnavailableIssueCodeReviews;
#[async_trait::async_trait]
impl octacity_server_application::IssueCodeReviewObservations for UnavailableIssueCodeReviews {
  async fn visibility(
    &self,
    _: &octacity_server_application::ManagementRequestContext,
    _: octacity_server_domain::ProjectId,
  ) -> Result<
    octacity_server_application::IssueCodeReviewRepositoryVisibility,
    octacity_server_application::ApplicationError,
  > {
    Ok(octacity_server_application::IssueCodeReviewRepositoryVisibility::none())
  }
  async fn authorize(
    &self,
    _: &octacity_server_application::ManagementRequestContext,
    _: octacity_server_domain::ProjectId,
    _: &octacity_server_application::IssueCodeReviewSelection,
  ) -> Result<(), octacity_server_application::ApplicationError> {
    Err(octacity_server_application::ApplicationError::capability_unavailable())
  }
  async fn read(
    &self,
    _: &octacity_server_application::ManagementRequestContext,
    _: octacity_server_domain::ProjectId,
    _: &octacity_server_application::IssueCodeReviewSelection,
  ) -> Result<octacity_server_application::IssueCodeReviewObservation, octacity_server_application::ApplicationError>
  {
    Err(octacity_server_application::ApplicationError::capability_unavailable())
  }
}
