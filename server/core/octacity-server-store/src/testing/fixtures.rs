use super::*;
use crate::BuildRetentionDeadlines;
use octacity_protocol::{
  AgentInventory, BackendHealth, BackendHealthStatus, CacheCapability, CachePolicy, HostCapacity, HostSnapshot,
  OctaInventory, PlatformArchitecture, PlatformOs, PlatformSpec, RuntimeCapability, RuntimeMode, SourcePluginInventory,
};
use octacity_server_domain::RuntimeClass;
use octacity_server_job::JobRequirements;

pub(crate) fn trigger_request(occurrence: u64, base: u64, pool: PoolId) -> AcceptTrigger {
  let build_id = id(base + 1);
  let attempt_id = id(base + 2);
  let root_id = id(base + 3);
  let child_id = id(base + 4);
  let root = materialized_job(root_id, "root", Vec::new(), pool, build_id);
  let child = materialized_job(child_id, "child", vec![root.id], pool, build_id);
  let build = ImmutableBuildInput {
    id: build_id,
    project_id: id::<ProjectId>(31),
    configuration_id: id::<BuildConfigurationId>(32),
    configuration_version: BuildConfigurationVersion::INITIAL,
    pipeline_id: id::<PipelineId>(33),
    pipeline_version: PipelineVersion::INITIAL,
    repository_id: Some(id::<RepositoryId>(34)),
    repository_version: Some(RepositoryVersion::INITIAL),
    immutable_revision: Some(ImmutableRevision::new("0123456789abcdef").unwrap()),
    source: None,
    input_snapshot: json!({"parameter": "value"}),
    effective_policy_snapshot: json!({
      "allowed_pool": pool.to_string(),
      "project": {"policy": {
        "concurrency": {"active_jobs": 4},
        "cache": {"namespaces": ["project-cache"], "read": true, "write": true, "max_bytes": 1048576},
        "retention": {"cache_seconds": 3600}
      }}
    }),
    retention: BuildRetentionDeadlines {
      metadata: time(1_000_000),
      logs: time(1_000_000),
      artifacts: time(1_000_000),
      reports: time(1_000_000),
    },
    project_job_concurrency_limit: 4,
    priority: 10,
  };
  let trigger = NormalizedTriggerOccurrence::root(
    id(occurrence),
    TriggerDefinitionRef {
      id: id::<TriggerId>(30),
      version: TriggerVersion::INITIAL,
    },
    TriggerTarget {
      configuration_id: build.configuration_id,
      configuration_version: build.configuration_version,
    },
    TriggerIdentity::new(format!("manual:{occurrence}")).unwrap(),
    TriggerCause::Manual {},
    TriggerMetadata::default(),
    time(400),
  )
  .unwrap();
  AcceptTrigger::new(
    trigger,
    build,
    attempt_id,
    AttemptNumber::FIRST,
    vec![root, child],
    TriggerIntentDigest::from_bytes([occurrence as u8; 32]),
    time(500),
  )
  .unwrap()
}

/// Builds an inventory compatible with the authoritative Job fixture.
pub fn compatible_inventory(agent_id: AgentId) -> AgentInventory {
  const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
  AgentInventory {
    host_details: None,
    agent_id: agent_id.to_string(),
    agent_version: "0.1.0".to_owned(),
    coordinator_protocols: vec![octacity_protocol::COORDINATOR_PROTOCOL_VERSION],
    execution_contract: octacity_protocol::ExecutionContractRange { min: 1, max: 1 },
    labels: BTreeMap::new(),
    host_platform: PlatformSpec {
      os: PlatformOs::Linux,
      architecture: PlatformArchitecture::Amd64,
    },
    host_capacity: HostCapacity {
      logical_cpu_count: 2,
      total_memory_bytes: 4_096,
      work_disk_total_bytes: 8_192,
      state_disk_total_bytes: 8_192,
      virtualization_available: false,
    },
    runtimes: vec![RuntimeCapability {
      backend: "native".to_owned(),
      mode: RuntimeMode::Native,
      platform: PlatformSpec {
        os: PlatformOs::Linux,
        architecture: PlatformArchitecture::Amd64,
      },
      isolation: None,
    }],
    executions: Vec::new(),
    factory_executions: Vec::new(),
    octa: OctaInventory {
      version: "0.4.0".to_owned(),
      runner_sha256: DIGEST.to_owned(),
      build_commit: None,
      runner_protocols: vec![3],
      event_schemas: vec![3],
      plugin_protocols: vec![1],
      octafile_versions: vec![1],
      features: vec![
        octacity_protocol::CACHE_FEATURE_V1.to_owned(),
        octacity_protocol::CACHE_HTTP_FEATURE_V1.to_owned(),
      ],
      plugins: Vec::new(),
    },
    source_plugins: vec![SourcePluginInventory {
      name: "git".to_owned(),
      version: "1.0.0".to_owned(),
      protocol_min: 1,
      protocol_max: 1,
      platforms: vec!["linux-x86_64".to_owned()],
      sha256: DIGEST.to_owned(),
    }],
    cache: Some(CacheCapability {
      runner_protocol: 3,
      action_key_format: octacity_protocol::CACHE_ACTION_KEY_FORMAT_V1,
      remote_http: true,
    }),
  }
}

/// Builds a current idle snapshot compatible with the authoritative Job fixture.
pub fn compatible_snapshot() -> HostSnapshot {
  HostSnapshot {
    available_cpu_millis: 2_000,
    available_memory_bytes: 4_096,
    work_disk_free_bytes: 8_192,
    state_disk_free_bytes: 8_192,
    active_job: None,
    backends: vec![BackendHealth {
      backend: "native".to_owned(),
      execution: None,
      status: BackendHealthStatus::Ready,
      message: None,
    }],
  }
}

fn materialized_job(
  id: JobId,
  node: &str,
  dependencies: Vec<JobId>,
  pool: PoolId,
  build_id: BuildId,
) -> MaterializedJob {
  MaterializedJob::new(
    id,
    PipelineNodeId::new(node).unwrap(),
    dependencies,
    DependencyPolicy::AllSucceeded,
    vec![pool],
    MaterializedJobPayload::new(
      JobRequirements {
        capabilities: BTreeSet::new(),
        labels: BTreeMap::new(),
        minimum_cpu_millis: 0,
        minimum_memory_bytes: 0,
        minimum_disk_bytes: 0,
        runtime_class: RuntimeClass::Native,
        operating_system: PlatformOs::Linux,
        architecture: PlatformArchitecture::Amd64,
        host_platform: None,
        required_guarantees: BTreeSet::new(),
      },
      job_spec_template(build_id, node),
    )
    .unwrap(),
  )
  .unwrap()
}

/// Builds a retry candidate from an accepted graph using fresh identities.
pub fn retry_request(request: &AcceptTrigger, base: u64, key: &str, requested_at: Timestamp) -> RetryBuild {
  let attempt_id = id(base);
  let attempt_number = request.attempt_number.next().unwrap();
  let identities: BTreeMap<_, _> = request
    .jobs
    .iter()
    .enumerate()
    .map(|(index, job)| (job.id, id::<JobId>(base + 1 + index as u64)))
    .collect();
  let jobs = request
    .jobs
    .iter()
    .map(|job| {
      MaterializedJob::new(
        identities[&job.id],
        job.pipeline_node_id.clone(),
        job
          .dependencies
          .iter()
          .map(|dependency| identities[dependency])
          .collect(),
        job.dependency_policy,
        job.allowed_pools.clone(),
        MaterializedJobPayload::new(job.requirements.clone(), job.job_spec_template.clone()).unwrap(),
      )
      .unwrap()
    })
    .collect();
  RetryBuild::new(
    request.build.id,
    attempt_id,
    attempt_number,
    jobs,
    IdempotencyKey::new(key).unwrap(),
    requested_at,
  )
  .unwrap()
}

/// Derives deterministic stable execution intent for adapter-only fixtures.
pub fn job_spec_template(build_id: BuildId, node: &str) -> JobSpecTemplate {
  job_spec_template_with_cache(build_id, node, None)
}

/// Derives deterministic stable execution intent with an explicit cache policy.
pub fn job_spec_template_with_cache(build_id: BuildId, node: &str, cache: Option<CachePolicy>) -> JobSpecTemplate {
  const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
  let build = JobSpecBuildSnapshot::new(
    build_id,
    ImmutableRevision::new("0123456789abcdef").unwrap(),
    None,
    octacity_server_domain::RepositoryLocator::new("https://example.test/repository.git").unwrap(),
    BTreeMap::new(),
  )
  .unwrap();
  let policy = JobSpecPolicySnapshot::new(
    SourcePluginPolicy::new("git", "1.0.0", DIGEST, "url").unwrap(),
    OctaSpec {
      version: "0.4.0".to_owned(),
      runner_sha256: DIGEST.to_owned(),
      runner_protocol: 3,
      event_schema: 3,
      plugin_protocol: 1,
      plugin_digests: BTreeMap::new(),
    },
    octacity_server_job::JobRuntimePolicy::Legacy(RuntimeSpec {
      target: RuntimeTarget::Native {
        platform: PlatformSpec {
          os: PlatformOs::Linux,
          architecture: PlatformArchitecture::Amd64,
        },
      },
      cpu_millis: 1_000,
      memory_bytes: 1_024,
      writable_disk_bytes: 2_048,
      timeout_seconds: 60,
      network: NetworkPolicy::Disabled,
      workload_identity_profile: None,
    }),
    None,
    cache,
    OutputLimits {
      artifact_count: 0,
      artifact_bytes: 0,
      report_count: 0,
      report_bytes: 0,
      single_output_bytes: 0,
    },
    octacity_server_job::JobSpecValidity::new(600).unwrap(),
  )
  .unwrap();
  derive_job_spec_template(
    &build,
    PipelineNodeId::new(node).unwrap(),
    json!({"commands": [node]}),
    &policy,
  )
  .unwrap()
}

/// Ordinary managed Build with explicit source absence and no Factory operation.
#[must_use]
pub fn source_free_store_contract_fixture() -> StoreContractFixture {
  let mut fixture = authoritative_store_contract_fixture();
  let build = &mut fixture.request.build;
  build.repository_id = None;
  build.repository_version = None;
  build.immutable_revision = None;
  build.source = Some(octacity_server_domain::BuildSourceMode::SourceFreeV1);
  build.input_snapshot = json!({"parameters": {}, "source": {"kind": "source_free_v1"}});
  let canonical: octacity_protocol::JobSpecV3 = serde_json::from_str(include_str!(
    "../../../../../shared/protocol-fixtures/job-spec/job-spec-v3.json"
  ))
  .unwrap();
  let mut permissions = canonical.permissions.clone();
  permissions.mounts.retain(|mount| mount.root != "/workspace/source");
  let program = json!({"execution": canonical.execution, "protected_inputs": canonical.protected_inputs,
    "permissions": permissions, "required_enforcement": canonical.required_enforcement});
  let snapshot = JobSpecBuildSnapshot::source_free(build.id, BTreeMap::new());
  let policy = JobSpecPolicySnapshot::new(
    SourcePluginPolicy::new("git", "1.0.0", canonical.source.plugin_sha256, "url").unwrap(),
    canonical.octa,
    octacity_server_job::JobRuntimePolicy::Current(canonical.runtime),
    None,
    canonical.cache,
    canonical.outputs,
    octacity_server_job::JobSpecValidity::new(600).unwrap(),
  )
  .unwrap();
  for job in &mut fixture.request.jobs {
    job.job_spec_template =
      derive_job_spec_template(&snapshot, job.pipeline_node_id.clone(), program.clone(), &policy).unwrap();
  }
  fixture.request.validate().unwrap();
  fixture
}

/// Explicit policy contents for admission fixtures; the flags never default from a Configuration name.
pub fn factory_project_policies(
  project: ProjectId,
  manual: bool,
  automatic: bool,
) -> crate::FactoryResolvedConfigurationPolicies {
  factory_project_policies_with_access(
    project,
    manual,
    automatic,
    octacity_server_factory::FactoryPermissionSet::deny_all(),
  )
}

/// Reviewed execution grants for a composed fixture, independent of production policy defaults.
pub fn factory_project_policies_with_access(
  project: ProjectId,
  manual: bool,
  automatic: bool,
  permissions: octacity_server_factory::FactoryPermissionSet,
) -> crate::FactoryResolvedConfigurationPolicies {
  use octacity_server_factory::*;
  crate::FactoryResolvedConfigurationPolicies {
    launch_policy: FactoryLaunchPolicy::publish(
      FactoryLaunchPolicyId::generate(),
      project,
      FactoryLaunchPolicyDefinition {
        name: "Reviewed launch".parse().unwrap(),
        allow_manual: manual,
        allow_automatic_source: automatic,
      },
    )
    .unwrap(),
    access_profile: FactoryAccessProfile::publish(
      FactoryAccessProfileId::generate(),
      project,
      FactoryAccessProfileDefinition {
        name: "Reviewed access".parse().unwrap(),
        permissions,
      },
    )
    .unwrap(),
  }
}

/// Builds the store intent draft and resolved publication for a static Flow fixture.
/// The fixture's exact Project policy references are set before domain publication.
pub fn factory_configuration_with_project_policies_fixture(
  template: &octacity_server_factory::FactoryConfiguration,
  launch: octacity_server_factory::FactoryLaunchPolicyRef,
  access: octacity_server_factory::FactoryAccessProfileRef,
) -> (
  octacity_server_factory::FactoryConfiguration,
  octacity_server_factory::FactoryConfigurationDraft,
) {
  use octacity_server_factory::*;
  let draft = FactoryConfigurationDraft {
    flow: Some(template.flow().clone()),
    admission_policy: FactoryPolicySelection::Project { project_policy: launch },
    wip_limits: template.wip_limits(),
    hard_budget: template.hard_budget(),
    permission_ceiling: FactoryPolicySelection::Project { project_policy: access },
    enabled: template.is_enabled(),
  };
  let reference = template.reference();
  let configuration = FactoryConfiguration::publish(
    reference.id(),
    reference.version(),
    reference.project_id(),
    reference.definition_digest(),
    draft.clone(),
    &FactoryConfigurationChoices::try_new(FactoryConfigurationChoiceEntries::default()).unwrap(),
  )
  .unwrap();
  (configuration, draft)
}

/// Publishes explicit admission-fixture contents through the ordinary policy journal.
/// Callers pin these references on a new Configuration before installing it.
pub async fn publish_factory_project_policies_fixture<S: crate::FactoryProjectPolicyStore>(
  store: &S,
  policies: &crate::FactoryResolvedConfigurationPolicies,
) {
  for policy in [
    crate::FactoryProjectPolicyRecord::Launch(policies.launch_policy.clone()),
    crate::FactoryProjectPolicyRecord::Access(Box::new(policies.access_profile.clone())),
  ] {
    let key = format!("fixture-policy-{}", policy.reference().id());
    store
      .publish_factory_project_policy(management_mutation(crate::PublishFactoryProjectPolicy {
        intent: crate::FactoryProjectPolicyIntent {
          policy,
          expected_current: None,
        },
        idempotency_key: key.parse().unwrap(),
        published_at: Timestamp::from_unix_millis(1).unwrap(),
      }))
      .await
      .unwrap();
  }
}
