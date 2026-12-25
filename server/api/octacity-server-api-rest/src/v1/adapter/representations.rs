use super::*;

pub(super) fn manual_trigger_definition_resource(
  projection: ManualTriggerDefinitionProjection,
) -> ManualTriggerDefinitionResource {
  ManualTriggerDefinitionResource {
    trigger_id: projection.trigger_id.to_string(),
    version: projection.version.get(),
    configuration_id: projection.configuration_id.to_string(),
    configuration_version: projection.configuration_version.get(),
    enabled: projection.enabled,
    definition: projection.definition,
    created_at_unix_ms: projection.created_at.unix_millis(),
  }
}

pub(super) fn schedule_resource(
  projection: ScheduleProjection,
  request_id: &RequestId,
) -> Result<ScheduleResource, ApiError> {
  Ok(ScheduleResource {
    trigger_id: projection.trigger.id.to_string(),
    trigger_version: projection.trigger.version.get(),
    configuration_id: projection.target.configuration_id.to_string(),
    configuration_version: projection.target.configuration_version.get(),
    enabled: projection.enabled,
    schedule: serde_json::from_value(encode(projection.schedule, request_id)?)
      .map_err(|_| internal_conversion(request_id))?,
    next_occurrence_at_unix_ms: projection.next_occurrence_at.unix_millis(),
    build: serde_json::from_value(encode(projection.build, request_id)?)
      .map_err(|_| internal_conversion(request_id))?,
  })
}

pub(super) fn project_mutation(outcome: ProjectCommandOutcome) -> MutationResponse<ProjectResource> {
  MutationResponse {
    disposition: mutation_disposition(outcome.disposition),
    resource: project_resource(outcome.project),
  }
}

pub(super) fn delete_project_response(outcome: DeleteProjectCommandOutcome) -> DeleteProjectResponse {
  DeleteProjectResponse {
    disposition: mutation_disposition(outcome.disposition),
    project_id: outcome.project_id.to_string(),
  }
}

pub(super) fn project_details(projection: ProjectProjection) -> ProjectDetails {
  ProjectDetails {
    project: project_resource(projection.project),
    ancestors: projection.ancestors.into_iter().map(project_resource).collect(),
  }
}

pub(super) fn project_page(
  page: ProjectPageProjection,
  request_id: &RequestId,
) -> Result<CursorPage<ProjectSummaryResource>, ApiError> {
  Ok(CursorPage {
    items: page.projects.into_iter().map(project_summary_resource).collect(),
    next_cursor: page
      .next_cursor
      .map(|cursor| Cursor::new(cursor.to_string()))
      .transpose()
      .map_err(|_| internal_conversion(request_id))?,
  })
}

fn project_summary_resource(
  projection: octacity_server_application::ProjectNavigationProjection,
) -> ProjectSummaryResource {
  let has_children = projection.has_children;
  let ProjectResource {
    id,
    parent_id,
    name,
    version,
    created_at_unix_ms,
    updated_at_unix_ms,
  } = project_resource(projection.project);
  ProjectSummaryResource {
    id,
    parent_id,
    name,
    version,
    created_at_unix_ms,
    updated_at_unix_ms,
    has_children,
  }
}

pub(super) fn pipeline_summary_page(
  page: PipelinePageProjection,
  request_id: &RequestId,
) -> Result<PipelineSummaryPage, ApiError> {
  cursor_page(
    page.items.into_iter().map(pipeline_summary).collect(),
    page.next_cursor.map(|cursor| cursor.to_string()),
    request_id,
  )
}

fn pipeline_summary(projection: octacity_server_application::PipelineSummaryProjection) -> PipelineSummaryResource {
  PipelineSummaryResource {
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    name: projection.name.to_string(),
    version: projection.version.get(),
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

pub(super) fn repository_summary_page(
  page: RepositoryPageProjection,
  request_id: &RequestId,
) -> Result<RepositorySummaryPage, ApiError> {
  cursor_page(
    page.items.into_iter().map(repository_summary).collect(),
    page.next_cursor.map(|cursor| cursor.to_string()),
    request_id,
  )
}

fn repository_summary(
  projection: octacity_server_application::RepositorySummaryProjection,
) -> RepositorySummaryResource {
  RepositorySummaryResource {
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    name: projection.name.to_string(),
    version: projection.version.get(),
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

pub(super) fn build_configuration_summary_page(
  page: BuildConfigurationPageProjection,
  request_id: &RequestId,
) -> Result<BuildConfigurationSummaryPage, ApiError> {
  cursor_page(
    page.items.into_iter().map(build_configuration_summary).collect(),
    page.next_cursor.map(|cursor| cursor.to_string()),
    request_id,
  )
}

fn build_configuration_summary(
  projection: octacity_server_application::BuildConfigurationSummaryProjection,
) -> BuildConfigurationSummaryResource {
  BuildConfigurationSummaryResource {
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    name: projection.name.to_string(),
    version: projection.version.get(),
    enabled: projection.enabled,
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

pub(super) fn trigger_definition_summary_page(
  page: TriggerDefinitionPageProjection,
  request_id: &RequestId,
) -> Result<TriggerDefinitionSummaryPage, ApiError> {
  cursor_page(
    page.items.into_iter().map(trigger_definition_summary).collect(),
    page.next_cursor.map(|cursor| cursor.to_string()),
    request_id,
  )
}

fn trigger_definition_summary(
  projection: octacity_server_application::TriggerDefinitionSummaryProjection,
) -> TriggerDefinitionSummaryResource {
  TriggerDefinitionSummaryResource {
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    configuration_id: projection.configuration_id.to_string(),
    configuration_version: projection.configuration_version.get(),
    version: projection.version.get(),
    kind: match projection.kind {
      ApplicationTriggerDefinitionKind::Manual => TriggerDefinitionKind::Manual,
      ApplicationTriggerDefinitionKind::Scheduled => TriggerDefinitionKind::Scheduled,
      ApplicationTriggerDefinitionKind::Internal => TriggerDefinitionKind::Internal,
    },
    enabled: projection.enabled,
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

pub(super) fn cursor_page<T>(
  items: Vec<T>,
  next_cursor: Option<String>,
  request_id: &RequestId,
) -> Result<CursorPage<T>, ApiError> {
  Ok(CursorPage {
    items,
    next_cursor: next_cursor
      .map(Cursor::new)
      .transpose()
      .map_err(|_| internal_conversion(request_id))?,
  })
}

pub(super) fn resource_search_page(
  page: ResourceSearchPageProjection,
  request_id: &RequestId,
) -> Result<ResourceSearchPage, ApiError> {
  Ok(ResourceSearchPage {
    items: page
      .items
      .into_iter()
      .map(|item| {
        let (kind, id) = match item.resource {
          ResourceSearchIdentityProjection::Project(identity) => (ResourceSearchKind::Project, identity.to_string()),
          ResourceSearchIdentityProjection::Build(identity) => (ResourceSearchKind::Build, identity.to_string()),
          ResourceSearchIdentityProjection::Agent(identity) => (ResourceSearchKind::Agent, identity.to_string()),
          ResourceSearchIdentityProjection::AgentPool(identity) => {
            (ResourceSearchKind::AgentPool, identity.to_string())
          }
        };
        ResourceSearchResult {
          kind,
          id,
          label: item.label,
          context: item.context,
        }
      })
      .collect(),
    next_cursor: page
      .next_cursor
      .map(|cursor| RestResourceSearchCursor::new(cursor.encode()))
      .transpose()
      .map_err(|_| internal_conversion(request_id))?,
  })
}

pub(super) fn operator_attention_page(
  page: OperatorAttentionPageProjection,
  request_id: &RequestId,
) -> Result<OperatorAttentionPage, ApiError> {
  Ok(OperatorAttentionPage {
    items: page
      .items
      .into_iter()
      .map(|item| OperatorAttentionItemResource {
        id: item.id.to_string(),
        category: match item.category {
          octacity_server_application::OperatorAttentionCategory::Build => OperatorAttentionCategory::Build,
          octacity_server_application::OperatorAttentionCategory::Agent => OperatorAttentionCategory::Agent,
          octacity_server_application::OperatorAttentionCategory::AgentPool => OperatorAttentionCategory::AgentPool,
          octacity_server_application::OperatorAttentionCategory::CriticalSystem => {
            OperatorAttentionCategory::CriticalSystem
          }
        },
        severity: match item.severity {
          octacity_server_application::OperatorAttentionSeverity::Warning => OperatorAttentionSeverity::Warning,
          octacity_server_application::OperatorAttentionSeverity::Critical => OperatorAttentionSeverity::Critical,
        },
        code: item.code,
        summary: item.summary,
        occurred_at_unix_ms: item.occurred_at_unix_ms,
        resolved_at_unix_ms: item.resolved_at_unix_ms,
        target: item.target.map(|target| match target {
          ApplicationOperatorAttentionTarget::Build(id) => OperatorAttentionTargetResource {
            kind: OperatorAttentionTargetKind::Build,
            id: id.to_string(),
          },
          ApplicationOperatorAttentionTarget::Agent(id) => OperatorAttentionTargetResource {
            kind: OperatorAttentionTargetKind::Agent,
            id: id.to_string(),
          },
          ApplicationOperatorAttentionTarget::AgentPool(id) => OperatorAttentionTargetResource {
            kind: OperatorAttentionTargetKind::AgentPool,
            id: id.to_string(),
          },
        }),
      })
      .collect(),
    next_cursor: page
      .next_cursor
      .map(|cursor| OperatorAttentionCursor::new(cursor.encode()))
      .transpose()
      .map_err(|_| internal_conversion(request_id))?,
  })
}

fn project_resource(project: octacity_server_application::ProjectSummaryProjection) -> ProjectResource {
  ProjectResource {
    id: project.id.to_string(),
    parent_id: project.parent_id.map(|id| id.to_string()),
    name: project.name.to_string(),
    version: project.version.get(),
    created_at_unix_ms: project.created_at.unix_millis(),
    updated_at_unix_ms: project.updated_at.unix_millis(),
  }
}

pub(super) fn agent_pool_mutation(outcome: AgentPoolCommandOutcome) -> MutationResponse<AgentPoolResource> {
  MutationResponse {
    disposition: mutation_disposition(outcome.disposition),
    resource: agent_pool_resource(outcome.pool),
  }
}

pub(super) fn delete_agent_pool_response(outcome: DeleteAgentPoolCommandOutcome) -> DeleteAgentPoolResponse {
  DeleteAgentPoolResponse {
    disposition: mutation_disposition(outcome.disposition),
    pool_id: outcome.pool_id.to_string(),
  }
}

pub(super) fn agent_pool_page(
  page: AgentPoolPageProjection,
  request_id: &RequestId,
) -> Result<CursorPage<AgentPoolResource>, ApiError> {
  Ok(CursorPage {
    items: page.pools.into_iter().map(agent_pool_resource).collect(),
    next_cursor: page
      .next_cursor
      .map(|cursor| Cursor::new(cursor.to_string()))
      .transpose()
      .map_err(|_| internal_conversion(request_id))?,
  })
}

pub(super) fn agent_pool_resource(projection: AgentPoolProjection) -> AgentPoolResource {
  let drain_state = match projection.drain_state {
    octacity_server_application::AgentPoolDrainStateProjection::Accepting => AgentPoolDrainState::Accepting,
    octacity_server_application::AgentPoolDrainStateProjection::GracefulDrain => AgentPoolDrainState::GracefulDrain,
    octacity_server_application::AgentPoolDrainStateProjection::ForcedDrain => AgentPoolDrainState::ForcedDrain,
    octacity_server_application::AgentPoolDrainStateProjection::Drained => AgentPoolDrainState::Drained,
  };
  let admission_policy = match projection.admission_policy {
    octacity_server_application::AgentPoolAdmissionPolicyProjection::Any => AgentPoolAdmissionPolicy::Any,
    octacity_server_application::AgentPoolAdmissionPolicyProjection::Allowlist { platforms } => {
      AgentPoolAdmissionPolicy::Allowlist {
        platforms: platforms
          .into_iter()
          .map(|platform| AgentPlatform {
            operating_system: platform.operating_system,
            architecture: platform.architecture,
          })
          .collect(),
      }
    }
    octacity_server_application::AgentPoolAdmissionPolicyProjection::ExecutionAllowlist {
      platforms,
      execution_targets,
    } => AgentPoolAdmissionPolicy::ExecutionAllowlist {
      platforms: platforms
        .into_iter()
        .map(|platform| AgentPlatform {
          operating_system: platform.operating_system,
          architecture: platform.architecture,
        })
        .collect(),
      execution_targets: execution_targets
        .into_iter()
        .map(|target| PoolExecutionTarget {
          mode: match target.mode {
            octacity_server_application::PoolExecutionModeProjection::Host => PoolExecutionMode::Host,
            octacity_server_application::PoolExecutionModeProjection::Isolation => PoolExecutionMode::Isolation,
            octacity_server_application::PoolExecutionModeProjection::Virtualization => {
              PoolExecutionMode::Virtualization
            }
          },
          host_platform: pool_platform(target.host_platform),
          target_platform: pool_platform(target.target_platform),
          required_guarantees: target
            .required_guarantees
            .into_iter()
            .map(|guarantee| match guarantee {
              octacity_server_application::ExecutionGuaranteeProjection::FilesystemIsolation => {
                ExecutionGuarantee::FilesystemIsolation
              }
              octacity_server_application::ExecutionGuaranteeProjection::ProcessIsolation => {
                ExecutionGuarantee::ProcessIsolation
              }
              octacity_server_application::ExecutionGuaranteeProjection::NetworkIsolation => {
                ExecutionGuarantee::NetworkIsolation
              }
              octacity_server_application::ExecutionGuaranteeProjection::ResourceIsolation => {
                ExecutionGuarantee::ResourceIsolation
              }
              octacity_server_application::ExecutionGuaranteeProjection::HardwareVirtualization => {
                ExecutionGuarantee::HardwareVirtualization
              }
            })
            .collect(),
        })
        .collect(),
    },
  };
  AgentPoolResource {
    id: projection.id.to_string(),
    name: projection.name,
    version: projection.version.get(),
    definition: AgentPoolDefinition {
      enabled: projection.enabled,
      drain_state,
      admission_policy,
      concurrency_limit: projection.concurrency_limit,
      fairness_policy: match projection.fairness_policy {
        octacity_server_application::AgentPoolFairnessPolicyProjection::PriorityFifo => {
          AgentPoolFairnessPolicy::PriorityFifo
        }
        octacity_server_application::AgentPoolFairnessPolicyProjection::ConfigurationFair => {
          AgentPoolFairnessPolicy::ConfigurationFair
        }
      },
      static_capacity_limit: projection.static_capacity_limit,
    },
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

fn pool_platform(platform: octacity_server_application::PlatformProjection) -> Platform {
  Platform {
    os: match platform.os {
      octacity_server_application::PlatformOsProjection::Linux => PlatformOs::Linux,
      octacity_server_application::PlatformOsProjection::Windows => PlatformOs::Windows,
      octacity_server_application::PlatformOsProjection::Macos => PlatformOs::Macos,
    },
    architecture: match platform.architecture {
      octacity_server_application::PlatformArchitectureProjection::Amd64 => PlatformArchitecture::Amd64,
      octacity_server_application::PlatformArchitectureProjection::Arm64 => PlatformArchitecture::Arm64,
    },
  }
}

pub(super) fn agent_mutation(
  outcome: AgentCommandOutcome,
  request_id: &RequestId,
) -> Result<MutationResponse<AgentResource>, ApiError> {
  Ok(MutationResponse {
    disposition: mutation_disposition(outcome.disposition),
    resource: agent_resource(outcome.agent, request_id)?,
  })
}

pub(super) fn agent_page(page: AgentPageProjection, request_id: &RequestId) -> Result<AgentPage, ApiError> {
  Ok(AgentPage {
    active_count: page.active_count,
    total_count: page.total_count,
    items: page
      .agents
      .into_iter()
      .map(|agent| agent_resource(agent, request_id))
      .collect::<Result<_, _>>()?,
    next_cursor: page
      .next_cursor
      .map(|cursor| Cursor::new(cursor.to_string()))
      .transpose()
      .map_err(|_| internal_conversion(request_id))?,
  })
}

pub(super) fn agent_resource(projection: AgentProjection, request_id: &RequestId) -> Result<AgentResource, ApiError> {
  let inventory = serde_json::to_value(projection.inventory).map_err(|_| internal_conversion(request_id))?;
  Ok(AgentResource {
    resources: projection.resources,
    id: projection.id.to_string(),
    name: projection.name,
    version: projection.version.get(),
    pool_id: projection.pool_id.to_string(),
    pool_version: projection.pool_version.get(),
    inventory,
    capacity: AgentCapacity {
      logical_cpu_count: projection.capacity.logical_cpu_count,
      total_memory_bytes: projection.capacity.total_memory_bytes,
      work_disk_total_bytes: projection.capacity.work_disk_total_bytes,
      state_disk_total_bytes: projection.capacity.state_disk_total_bytes,
      virtualization_available: projection.capacity.virtualization_available,
    },
    status: match projection.status {
      octacity_server_application::AgentStatusProjection::Online => AgentStatus::Online,
      octacity_server_application::AgentStatusProjection::Offline => AgentStatus::Offline,
      octacity_server_application::AgentStatusProjection::Draining => AgentStatus::Draining,
    },
    enabled: projection.enabled,
    last_seen_at_unix_ms: projection.last_seen_at.unix_millis(),
    current_execution: projection.current_execution.map(|execution| AgentCurrentExecution {
      lease_id: execution.lease_id.to_string(),
      build_id: execution.build_id.to_string(),
      attempt_id: execution.attempt_id.to_string(),
      job_id: execution.job_id.to_string(),
      lease_state: match execution.lease_state {
        octacity_server_application::AgentCurrentLeaseStateProjection::Active => AgentCurrentLeaseState::Active,
        octacity_server_application::AgentCurrentLeaseStateProjection::CancellationRequested => {
          AgentCurrentLeaseState::CancellationRequested
        }
        octacity_server_application::AgentCurrentLeaseStateProjection::DrainRequested => {
          AgentCurrentLeaseState::DrainRequested
        }
      },
    }),
  })
}

pub(super) fn pipeline_mutation(outcome: PipelineCommandOutcome) -> MutationResponse<PipelineResource> {
  MutationResponse {
    disposition: mutation_disposition(outcome.disposition),
    resource: pipeline_resource(outcome.pipeline),
  }
}

pub(super) fn pipeline_resource(projection: PipelineProjection) -> PipelineResource {
  let nodes = projection
    .nodes
    .into_iter()
    .map(|node| PipelineNode {
      id: node.id.to_string(),
      name: node.name.to_string(),
      dependency_policy: match node.dependency_policy {
        ApplicationDependencyPolicy::AllSucceeded => DependencyPolicy::AllSucceeded,
        ApplicationDependencyPolicy::AllCompleted => DependencyPolicy::AllCompleted,
        ApplicationDependencyPolicy::AnySucceeded => DependencyPolicy::AnySucceeded,
      },
      required_capabilities: node
        .required_capabilities
        .into_iter()
        .map(|capability| capability.to_string())
        .collect(),
      execution: JobExecution {
        octafile: node.execution.octafile,
        commands: node.execution.commands,
        arguments: node.execution.arguments,
        concurrency: node.execution.concurrency,
        parallel: node.execution.parallel,
        failfast: node.execution.failfast,
      },
    })
    .collect();
  let edges = projection
    .edges
    .into_iter()
    .map(|edge| PipelineEdge {
      predecessor: edge.predecessor.to_string(),
      dependent: edge.dependent.to_string(),
    })
    .collect();
  PipelineResource {
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    name: projection.name.to_string(),
    version: projection.version.get(),
    dag: PipelineDag { nodes, edges },
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

pub(super) fn repository_mutation(
  outcome: RepositoryCommandOutcome,
) -> Result<MutationResponse<RepositoryResource>, octacity_server_application::ApplicationError> {
  Ok(MutationResponse {
    disposition: mutation_disposition(outcome.disposition),
    resource: repository_resource(outcome.repository)?,
  })
}

pub(super) fn repository_resource(
  projection: RepositoryProjection,
) -> Result<RepositoryResource, octacity_server_application::ApplicationError> {
  let definition_digest = Some(projection.definition_digest()?.to_string());
  Ok(RepositoryResource {
    definition_digest,
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    name: projection.name.to_string(),
    version: projection.version.get(),
    definition: RepositoryDefinition {
      vcs_integration_id: projection.vcs_integration_id.to_string(),
      repository_locator: projection.repository_locator.to_string(),
      selection: RepositorySelectionPolicy {
        allowed_references: projection
          .selection
          .allowed_references
          .into_iter()
          .map(|reference| reference.to_string())
          .collect(),
        default_reference: projection
          .selection
          .default_reference
          .map(|reference| reference.to_string()),
        allow_exact_revision: projection.selection.allow_exact_revision,
      },
    },
    published_at_unix_ms: projection.published_at.unix_millis(),
  })
}

pub(super) fn configuration_mutation(
  outcome: BuildConfigurationCommandOutcome,
) -> MutationResponse<BuildConfigurationResource> {
  MutationResponse {
    disposition: mutation_disposition(outcome.disposition),
    resource: configuration_resource(outcome.configuration),
  }
}

pub(super) fn configuration_resource(projection: BuildConfigurationProjection) -> BuildConfigurationResource {
  let parameters = ParameterSchema {
    parameters: projection
      .parameters
      .parameters
      .into_iter()
      .map(|(name, parameter)| {
        let value_type = match parameter.value_type {
          ApplicationParameterType::String => ParameterType::String,
          ApplicationParameterType::Integer => ParameterType::Integer,
          ApplicationParameterType::Boolean => ParameterType::Boolean,
        };
        (
          name,
          ParameterDefinition {
            value_type,
            required: parameter.required,
            default: parameter.default,
          },
        )
      })
      .collect(),
    deny_unknown: projection.parameters.deny_unknown,
  };
  let triggers = projection
    .triggers
    .into_iter()
    .map(|kind| match kind {
      ApplicationTriggerKind::Manual => TriggerKind::Manual,
      ApplicationTriggerKind::Scheduled => TriggerKind::Scheduled,
      ApplicationTriggerKind::External => TriggerKind::External,
      ApplicationTriggerKind::Internal => TriggerKind::Internal,
    })
    .collect();
  let agent_requirements = AgentRequirements {
    capabilities: projection.agent_requirements.capabilities,
    labels: projection.agent_requirements.labels,
    minimum_cpu_millis: projection.agent_requirements.minimum_cpu_millis,
    minimum_memory_bytes: projection.agent_requirements.minimum_memory_bytes,
    minimum_disk_bytes: projection.agent_requirements.minimum_disk_bytes,
  };
  let class = match projection.runtime.class {
    ApplicationRuntimeClass::Native => RuntimeClass::Native,
    ApplicationRuntimeClass::OciProcess => RuntimeClass::OciProcess,
    ApplicationRuntimeClass::OciHypervisor => RuntimeClass::OciHypervisor,
    ApplicationRuntimeClass::Host => RuntimeClass::Host,
    ApplicationRuntimeClass::Isolation => RuntimeClass::Isolation,
    ApplicationRuntimeClass::Virtualization => RuntimeClass::Virtualization,
  };
  let operating_system = match projection.runtime.operating_system {
    ApplicationPlatformOs::Linux => PlatformOs::Linux,
    ApplicationPlatformOs::Windows => PlatformOs::Windows,
    ApplicationPlatformOs::Macos => PlatformOs::Macos,
  };
  let architecture = match projection.runtime.architecture {
    ApplicationPlatformArchitecture::Amd64 => PlatformArchitecture::Amd64,
    ApplicationPlatformArchitecture::Arm64 => PlatformArchitecture::Arm64,
  };
  let network = match projection.runtime.network {
    ApplicationNetworkPolicy::Disabled => NetworkPolicy::Disabled,
    ApplicationNetworkPolicy::Unrestricted => NetworkPolicy::Unrestricted,
    ApplicationNetworkPolicy::Restricted(allowed_hosts) => NetworkPolicy::Restricted { allowed_hosts },
  };
  let runtime = RuntimePolicy {
    class,
    operating_system,
    architecture,
    host_platform: projection.runtime.host_platform.map(|platform| Platform {
      os: match platform.os {
        ApplicationPlatformOs::Linux => PlatformOs::Linux,
        ApplicationPlatformOs::Windows => PlatformOs::Windows,
        ApplicationPlatformOs::Macos => PlatformOs::Macos,
      },
      architecture: match platform.architecture {
        ApplicationPlatformArchitecture::Amd64 => PlatformArchitecture::Amd64,
        ApplicationPlatformArchitecture::Arm64 => PlatformArchitecture::Arm64,
      },
    }),
    required_guarantees: projection
      .runtime
      .required_guarantees
      .into_iter()
      .map(|guarantee| match guarantee {
        octacity_server_application::ExecutionGuaranteeProjection::FilesystemIsolation => {
          ExecutionGuarantee::FilesystemIsolation
        }
        octacity_server_application::ExecutionGuaranteeProjection::ProcessIsolation => {
          ExecutionGuarantee::ProcessIsolation
        }
        octacity_server_application::ExecutionGuaranteeProjection::NetworkIsolation => {
          ExecutionGuarantee::NetworkIsolation
        }
        octacity_server_application::ExecutionGuaranteeProjection::ResourceIsolation => {
          ExecutionGuarantee::ResourceIsolation
        }
        octacity_server_application::ExecutionGuaranteeProjection::HardwareVirtualization => {
          ExecutionGuarantee::HardwareVirtualization
        }
      })
      .collect(),
    immutable_image: projection.runtime.immutable_image,
    cpu_millis: projection.runtime.cpu_millis,
    memory_bytes: projection.runtime.memory_bytes,
    writable_disk_bytes: projection.runtime.writable_disk_bytes,
    timeout_seconds: projection.runtime.timeout_seconds,
    network,
    workload_identity_profile: projection
      .runtime
      .workload_identity_profile
      .map(|profile| profile.to_string()),
  };
  let retry = RetryPolicy {
    max_attempts: projection.retry.max_attempts,
    retry_on: projection
      .retry
      .retry_on
      .into_iter()
      .map(|class| match class {
        ApplicationRetryClass::ExecutionFailure => RetryClass::ExecutionFailure,
        ApplicationRetryClass::InfrastructureFailure => RetryClass::InfrastructureFailure,
      })
      .collect(),
  };
  let definition = BuildConfigurationDefinition {
    enabled: projection.enabled,
    job_concurrency_limit: projection.job_concurrency_limit,
    repository_id: projection.repository_id.map(|id| id.to_string()),
    repository_version: projection.repository_version.map(|version| version.get()),
    source: projection.source,
    environment: projection.environment,
    pipeline_id: projection.pipeline_id.to_string(),
    pipeline_version: projection.pipeline_version.get(),
    parameters,
    triggers,
    agent_requirements,
    allowed_pools: projection
      .allowed_pools
      .into_iter()
      .map(|pool| pool.to_string())
      .collect(),
    runtime,
    secrets_profile: projection.secrets_profile.map(|profile| profile.to_string()),
    cache: CachePolicy {
      namespace: projection.cache.namespace.map(|namespace| namespace.to_string()),
      read: projection.cache.read,
      write: projection.cache.write,
    },
    artifacts: ArtifactPolicy {
      artifact_count: projection.artifacts.artifact_count,
      artifact_bytes: projection.artifacts.artifact_bytes,
      report_count: projection.artifacts.report_count,
      report_bytes: projection.artifacts.report_bytes,
      single_output_bytes: projection.artifacts.single_output_bytes,
    },
    retry,
  };
  BuildConfigurationResource {
    id: projection.id.to_string(),
    project_id: projection.project_id.to_string(),
    name: projection.name.to_string(),
    version: projection.version.get(),
    definition,
    published_at_unix_ms: projection.published_at.unix_millis(),
  }
}

pub(super) fn trigger_response(outcome: ManualTriggerOutcome) -> TriggerEvaluationResponse {
  match outcome {
    ManualTriggerOutcome::Accepted {
      disposition,
      trigger_occurrence_id,
      build_id,
      attempt_id,
      ready_job_ids,
    } => TriggerEvaluationResponse::Accepted {
      disposition: mutation_disposition(disposition),
      trigger_occurrence_id: trigger_occurrence_id.to_string(),
      build_id: build_id.to_string(),
      attempt_id: attempt_id.to_string(),
      ready_job_ids: ready_job_ids.into_iter().map(|id| id.to_string()).collect(),
    },
    ManualTriggerOutcome::Suppressed {
      disposition,
      trigger_occurrence_id,
    } => TriggerEvaluationResponse::Suppressed {
      disposition: mutation_disposition(disposition),
      trigger_occurrence_id: trigger_occurrence_id.to_string(),
    },
  }
}

pub(super) fn job_event_page(page: JobEventPageProjection) -> JobEventPage {
  JobEventPage {
    items: page
      .events
      .into_iter()
      .map(|event| JobEventResource {
        sequence: event.sequence,
        kind: event.kind,
        occurred_at_unix_ms: event.occurred_at_unix_ms,
        payload: event.payload,
      })
      .collect(),
    cursor: page.cursor,
  }
}

pub(super) fn pipeline_document(dag: PipelineDag) -> Value {
  json!({
    "schema_version": 1,
    "nodes": dag.nodes.into_iter().map(|node| json!({
      "id": node.id,
      "name": node.name,
      "dependency_policy": node.dependency_policy,
      "required_capabilities": node.required_capabilities,
      "template": node.execution,
    })).collect::<Vec<_>>(),
    "edges": dag.edges,
  })
}

pub(super) fn configuration_document(
  definition: BuildConfigurationDefinition,
  request_id: &RequestId,
) -> Result<Value, ApiError> {
  let mut document = encode(definition, request_id)?;
  let triggers = document
    .get_mut("triggers")
    .ok_or_else(|| internal_conversion(request_id))?;
  *triggers = json!({"allowed": std::mem::take(triggers)});
  Ok(document)
}

pub(super) fn agent_pool_document(definition: AgentPoolDefinition, request_id: &RequestId) -> Result<Value, ApiError> {
  serde_json::to_value(definition).map_err(|_| internal_conversion(request_id))
}

pub(super) fn encode<T: Serialize>(value: T, request_id: &RequestId) -> Result<Value, ApiError> {
  serde_json::to_value(value).map_err(|_| internal_conversion(request_id))
}

pub(super) fn mutation_disposition(value: ApplicationMutationDisposition) -> MutationDisposition {
  match value {
    ApplicationMutationDisposition::Applied => MutationDisposition::Applied,
    ApplicationMutationDisposition::Replayed => MutationDisposition::Replayed,
  }
}

pub(super) fn internal_conversion(request_id: &RequestId) -> ApiError {
  ApiError::new(
    StatusCode::INTERNAL_SERVER_ERROR,
    ErrorCode::Internal,
    "application result cannot be represented by the REST contract",
    request_id,
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn maps_every_trigger_definition_kind_without_fallbacks() {
    let expected = [
      (ApplicationTriggerDefinitionKind::Manual, TriggerDefinitionKind::Manual),
      (
        ApplicationTriggerDefinitionKind::Scheduled,
        TriggerDefinitionKind::Scheduled,
      ),
      (
        ApplicationTriggerDefinitionKind::Internal,
        TriggerDefinitionKind::Internal,
      ),
    ];

    for (application_kind, wire_kind) in expected {
      let resource = trigger_definition_summary(octacity_server_application::TriggerDefinitionSummaryProjection {
        id: "88888888-8888-4888-8888-888888888888".parse().unwrap(),
        project_id: "11111111-1111-4111-8111-111111111111".parse().unwrap(),
        configuration_id: "44444444-4444-4444-8444-444444444444".parse().unwrap(),
        configuration_version: serde_json::from_value(serde_json::json!(1)).unwrap(),
        version: serde_json::from_value(serde_json::json!(1)).unwrap(),
        kind: application_kind,
        enabled: true,
        published_at: octacity_server_application::Timestamp::from_unix_millis(1).unwrap(),
      });
      assert_eq!(resource.kind, wire_kind);
    }
  }
}
