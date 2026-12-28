mod support;

use std::{
  collections::{BTreeMap, BTreeSet},
  sync::Arc,
};

use octacity_protocol::{PlatformArchitecture, PlatformOs};
use octacity_server_domain::{
  BuildConfigurationId, BuildConfigurationName, BuildConfigurationVersion, BuildId, IntegrationId, JobName, PipelineId,
  PipelineName, PipelineNodeId, PipelineVersion, PoolId, ProjectId, RepositoryId, RepositoryName, RepositoryVersion,
  Timestamp, TriggerId, TriggerOccurrenceId,
};
use octacity_server_pipeline::{
  CapabilityCatalog, DependencyPolicy, ExecutionCapability, PipelineDag, PipelineNode, PublishablePipelineDag,
};
use octacity_server_store::{
  ArtifactPolicy, BuildConfigurationDefinition, ConfigurationAgentRequirements, ConfigurationCachePolicy,
  ConfigurationNetworkPolicy, ConfigurationRetryPolicy, ConfigurationRuntimePolicy, ConfigurationStore as _,
  ConfigurationTriggerPolicy, CreateBuildConfiguration, CreatePipeline, CreateRepository, DefinitionStore as _,
  IdempotencyKey, ParameterDefinition, ParameterSchema, ParameterType, PipelineStore as _,
  PublishBuildConfigurationVersion, PublishPipelineVersion, PublishProjectPolicy, RepositoryDefinition,
  RepositorySelectionPolicy, RetryClass, RuntimeClass, SourceReference, StoreError, TriggerKind,
  testing::management_mutation,
};
use octacity_server_store_postgres::PostgresStore;
use serde_json::{Value, json};
use support::TestDatabase;
use tokio::sync::Barrier;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn build_environment_publication_checks_the_pinned_policy_and_pipeline() {
  let database = TestDatabase::migrated().await;
  let project = id::<ProjectId>(810);
  let pool = id::<PoolId>(811);
  let pipeline = id::<PipelineId>(812);
  seed_project_and_pool(&database.pool, project, pool).await;
  let store = PostgresStore::new(database.pool.clone());
  let capability = ExecutionCapability::new("native").unwrap();
  store
    .create_pipeline(management_mutation(CreatePipeline {
      id: pipeline,
      project_id: project,
      name: "environment-test".parse().unwrap(),
      dag: PublishablePipelineDag::new(
        vec![
          PipelineNode::new(
            PipelineNodeId::new("test").unwrap(),
            JobName::new("test").unwrap(),
            DependencyPolicy::AllSucceeded,
            vec![capability.clone()],
            json!({"commands":["test"]}),
          )
          .unwrap(),
        ],
        vec![],
        &CapabilityCatalog::new([capability]),
      )
      .unwrap(),
      idempotency_key: key("environment-pipeline"),
      published_at: time(10),
    }))
    .await
    .unwrap();

  let image = format!("registry.example/toolchain@sha256:{}", "a".repeat(64));
  let mut policy = json!({"environment_bindings":{"unit-checks":{
    "version":"v1", "execution":{"commands":["test"]}, "base_image":image,
    "platform":{"os":"linux","architecture":"arm64"},
    "dependency_inputs":[], "allowed_sources":[],
    "limits":{"cpu_millis":500,"memory_bytes":1,"disk_bytes":1,"elapsed_millis":1000}
  }}});
  policy["environment_bindings"]["alternate-checks"] = policy["environment_bindings"]["unit-checks"].clone();
  let first = store
    .publish_project_policy(management_mutation(PublishProjectPolicy {
      project_id: project,
      expected_current_version: None,
      policy: policy.clone(),
      idempotency_key: key("environment-policy"),
      published_at: time(11),
    }))
    .await
    .unwrap();
  policy["environment_bindings"]["unit-checks"]["execution"]["commands"] = json!(["other"]);
  let second = store
    .publish_project_policy(management_mutation(PublishProjectPolicy {
      project_id: project,
      expected_current_version: Some(first.version),
      policy,
      idempotency_key: key("environment-policy-next"),
      published_at: time(12),
    }))
    .await
    .unwrap();

  let mut legacy = serde_json::to_value(configuration(
    id(813),
    pipeline,
    PipelineVersion::INITIAL,
    pool,
    "checks",
  ))
  .unwrap();
  legacy.as_object_mut().unwrap().remove("repository_id");
  legacy.as_object_mut().unwrap().remove("repository_version");
  legacy["source"] = json!({"kind":"source_free_v1"});
  legacy["runtime"]["class"] = json!("oci_hypervisor");
  legacy["runtime"]["immutable_image"] = json!(image);
  legacy["runtime"]["architecture"] = json!("arm64");
  let config_id = id(814);
  store
    .create_build_configuration(management_mutation(CreateBuildConfiguration {
      id: config_id,
      project_id: project,
      name: "environment-test".parse().unwrap(),
      definition: serde_json::from_value(legacy.clone()).unwrap(),
      idempotency_key: key("legacy-configuration"),
      published_at: time(20),
    }))
    .await
    .unwrap();

  let mut selected = legacy.clone();
  for (case, version, architecture, name) in [
    ("wrong-command", second.version.get(), "arm64", "unit-checks"),
    ("wrong-platform", first.version.get(), "amd64", "unit-checks"),
    ("missing-binding", first.version.get(), "arm64", "missing"),
    ("missing-version", 99, "arm64", "unit-checks"),
    ("compatible", first.version.get(), "arm64", "unit-checks"),
  ] {
    selected["runtime"]["architecture"] = json!(architecture);
    selected["environment"] = json!({"project_policy_version":version,"nodes":{"test":name}});
    let outcome = store
      .publish_build_configuration_version(management_mutation(PublishBuildConfigurationVersion {
        id: config_id,
        expected_current_version: BuildConfigurationVersion::INITIAL,
        definition: serde_json::from_value(selected.clone()).unwrap(),
        idempotency_key: key(case),
        published_at: time(21),
      }))
      .await;
    if case == "compatible" {
      assert_eq!(
        serde_json::to_value(outcome.unwrap().configuration.definition).unwrap(),
        selected
      );
    } else {
      assert!(
        matches!(outcome, Err(StoreError::InvalidInput { .. })),
        "{case}: {outcome:?}"
      );
    }
  }
  let retained = store
    .build_configuration_version(config_id, BuildConfigurationVersion::INITIAL)
    .await
    .unwrap();
  assert_eq!(serde_json::to_value(&retained.definition).unwrap(), legacy);
  let latest = store
    .build_configuration_version(config_id, BuildConfigurationVersion::INITIAL.next().unwrap())
    .await
    .unwrap();
  let reference = |configuration: &octacity_server_store::PublishedBuildConfiguration| {
    octacity_server_factory::BuildConfigurationRef::new(
      configuration.id,
      configuration.version,
      configuration.project_id,
      octacity_server_factory::FactoryDigest::content_sha256(&serde_json::to_vec(&configuration.definition).unwrap()),
    )
  };
  let pins = octacity_server_store::FactoryConfigurationStore::factory_build_environments(
    &store,
    project,
    &[&reference(&retained), &reference(&latest)],
  )
  .await
  .unwrap();
  assert!(pins[0].is_none());
  assert_eq!(pins[1].as_ref().unwrap().pin.project_policy_version, first.version);
  let node = PipelineNodeId::new("test").unwrap();
  let recorded_pipeline = pins[1].as_ref().unwrap().pipeline.as_ref().unwrap();
  assert_eq!(recorded_pipeline.id, pipeline);
  assert_eq!(recorded_pipeline.nodes, vec![node.clone()]);
  let [command] = pins[1].as_ref().unwrap().contracts[&node].execution.commands.as_slice() else {
    panic!("expected the reviewed command for the exact Pipeline node");
  };
  assert_eq!(command, "test");
  let policy = store
    .project_environment_bindings(project, first.version)
    .await
    .unwrap();
  assert_eq!(
    pins[1].as_ref().map(|environment| environment.pin.clone()),
    Some(latest.definition.environment.as_ref().unwrap().pin(&policy).unwrap())
  );
  let new_policy = store
    .publish_project_policy(management_mutation(PublishProjectPolicy {
      project_id: project,
      expected_current_version: Some(second.version),
      policy: json!({"environment_bindings":policy}),
      idempotency_key: key("another-compatible-environment-policy"),
      published_at: time(23),
    }))
    .await
    .unwrap();
  let mut new_environment = latest.definition.clone();
  new_environment.environment.as_mut().unwrap().project_policy_version = new_policy.version;
  let create = |number, name: &str, definition| {
    management_mutation(CreateBuildConfiguration {
      id: id(number),
      project_id: project,
      name: name.parse().unwrap(),
      definition,
      idempotency_key: key(name),
      published_at: time(24),
    })
  };
  let mut alternate_environment = latest.definition.clone();
  alternate_environment
    .environment
    .as_mut()
    .unwrap()
    .nodes
    .insert("test".parse().unwrap(), "alternate-checks".parse().unwrap());
  let another = store
    .create_build_configuration(create(815, "same-environment-policy", alternate_environment))
    .await
    .unwrap()
    .configuration;
  let another_pin = another.definition.environment.as_ref().unwrap().pin(&policy).unwrap();
  assert_ne!(Some(&another_pin), pins[1].as_ref().map(|environment| &environment.pin));
  let different = store
    .create_build_configuration(create(816, "different-environment-policy", new_environment))
    .await
    .unwrap()
    .configuration;
  let different_pin = different.definition.environment.as_ref().unwrap().pin(&policy).unwrap();
  // Observe policy projection in the database without depending on the query plan.
  sqlx::raw_sql(
    "CREATE TABLE environment_policy_reads (version bigint NOT NULL);
     CREATE FUNCTION record_environment_policy_read(selected_version bigint, value jsonb)
     RETURNS jsonb VOLATILE LANGUAGE plpgsql AS $$
       BEGIN
         INSERT INTO environment_policy_reads VALUES (selected_version);
         RETURN value;
       END;
     $$;
     ALTER TABLE project_policy_versions RENAME TO original_project_policy_versions;
     CREATE VIEW project_policy_versions AS
       SELECT project_id, version, record_environment_policy_read(version, policy) AS policy
       FROM original_project_policy_versions;",
  )
  .execute(&database.pool)
  .await
  .unwrap();
  let resolved = octacity_server_store::FactoryConfigurationStore::factory_build_environments(
    &store,
    project,
    &[
      &reference(&another),
      &reference(&retained),
      &reference(&different),
      &reference(&latest),
    ],
  )
  .await
  .unwrap();
  assert_eq!(
    resolved
      .into_iter()
      .map(|environment| environment.map(|environment| environment.pin))
      .collect::<Vec<_>>(),
    [
      Some(another_pin),
      None,
      Some(different_pin),
      pins[1].as_ref().map(|environment| environment.pin.clone())
    ]
  );
  let reads: Vec<i64> = sqlx::query_scalar("SELECT version FROM environment_policy_reads ORDER BY version")
    .fetch_all(&database.pool)
    .await
    .unwrap();
  assert_eq!(reads, [first.version.get() as i64, new_policy.version.get() as i64]);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn source_free_configuration_survives_postgres_restart_without_a_repository() {
  let database = TestDatabase::migrated().await;
  for _ in 0..2 {
    sqlx::raw_sql(include_str!("../migrations/0110_source_free_build_configuration.sql"))
      .execute(&database.pool)
      .await
      .unwrap();
  }
  let project = id::<ProjectId>(800);
  let pool = id::<PoolId>(801);
  let pipeline = id::<PipelineId>(802);
  seed_project_and_pool(&database.pool, project, pool).await;
  let store = PostgresStore::new(database.pool.clone());
  store
    .create_pipeline(management_mutation(CreatePipeline {
      id: pipeline,
      project_id: project,
      name: "standalone".parse().unwrap(),
      dag: dag("standalone"),
      idempotency_key: key("source-free-pipeline"),
      published_at: time(10),
    }))
    .await
    .unwrap();
  let mut wire = serde_json::to_value(configuration(
    id(803),
    pipeline,
    PipelineVersion::INITIAL,
    pool,
    "standalone",
  ))
  .unwrap();
  wire.as_object_mut().unwrap().remove("repository_id");
  wire.as_object_mut().unwrap().remove("repository_version");
  wire["source"] = json!({"kind":"source_free_v1"});
  let request = CreateBuildConfiguration {
    id: id(804),
    project_id: project,
    name: "standalone".parse().unwrap(),
    definition: serde_json::from_value(wire.clone()).unwrap(),
    idempotency_key: key("source-free-configuration"),
    published_at: time(20),
  };
  let created = store
    .create_build_configuration(management_mutation(request.clone()))
    .await
    .unwrap();
  let restarted = PostgresStore::new(independent_pool(&database.pool).await);
  let retained = restarted
    .build_configuration_version(created.configuration.id, BuildConfigurationVersion::INITIAL)
    .await
    .unwrap();
  assert_eq!(serde_json::to_value(&retained.definition).unwrap(), wire);
  assert_eq!(retained, created.configuration);
  let replay = restarted
    .create_build_configuration(management_mutation(request))
    .await
    .unwrap();
  assert_eq!(replay.disposition, octacity_server_store::MutationDisposition::Replayed);
  assert_eq!(replay.configuration, retained);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn concurrent_publication_preserves_build_configuration_and_pipeline_snapshots() {
  let database = TestDatabase::migrated().await;
  let project_id = id::<ProjectId>(1);
  let pool_id = id::<PoolId>(2);
  seed_project_and_pool(&database.pool, project_id, pool_id).await;
  let store = PostgresStore::new(database.pool.clone());
  let repository_id = id::<RepositoryId>(3);
  store
    .create_repository(management_mutation(CreateRepository {
      id: repository_id,
      project_id,
      name: RepositoryName::new("source").unwrap(),
      definition: repository_definition(),
      idempotency_key: key("create-repository"),
      published_at: time(10),
    }))
    .await
    .unwrap();
  let pipeline_id = id::<PipelineId>(4);
  let pipeline_v1 = dag("build-v1");
  store
    .create_pipeline(management_mutation(CreatePipeline {
      id: pipeline_id,
      project_id,
      name: PipelineName::new("main").unwrap(),
      dag: pipeline_v1.clone(),
      idempotency_key: key("create-pipeline"),
      published_at: time(10),
    }))
    .await
    .unwrap();
  let configuration_id = id::<BuildConfigurationId>(5);
  let configuration_v1 = configuration(repository_id, pipeline_id, PipelineVersion::INITIAL, pool_id, "debug");
  store
    .create_build_configuration(management_mutation(CreateBuildConfiguration {
      id: configuration_id,
      project_id,
      name: BuildConfigurationName::new("main").unwrap(),
      definition: configuration_v1.clone(),
      idempotency_key: key("create-configuration"),
      published_at: time(20),
    }))
    .await
    .unwrap();
  let build_id = id::<BuildId>(6);
  seed_build(
    &database.pool,
    build_id,
    project_id,
    configuration_id,
    pipeline_id,
    repository_id,
  )
  .await;

  store
    .publish_pipeline_version(management_mutation(PublishPipelineVersion {
      id: pipeline_id,
      expected_current_version: PipelineVersion::INITIAL,
      dag: dag("build-v2"),
      idempotency_key: key("publish-pipeline-v2"),
      published_at: time(30),
    }))
    .await
    .unwrap();
  let barrier = Arc::new(Barrier::new(2));
  let left = PostgresStore::new(independent_pool(&database.pool).await);
  let right = PostgresStore::new(independent_pool(&database.pool).await);
  let left_task = tokio::spawn(publish_after_barrier(
    left,
    publication(
      configuration_id,
      repository_id,
      pipeline_id,
      pool_id,
      "release",
      "publish-left",
    ),
    Arc::clone(&barrier),
  ));
  let right_task = tokio::spawn(publish_after_barrier(
    right,
    publication(
      configuration_id,
      repository_id,
      pipeline_id,
      pool_id,
      "audit",
      "publish-right",
    ),
    barrier,
  ));
  let outcomes = [left_task.await.unwrap(), right_task.await.unwrap()];
  assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
  assert_eq!(outcomes.iter().filter(|outcome| outcome.is_err()).count(), 1);

  let (stored_configuration, stored_pipeline): (Value, Value) = sqlx::query_as(
    "SELECT configuration.configuration_snapshot, pipeline.dag_snapshot \
     FROM builds AS build \
     JOIN build_configuration_versions AS configuration \
       ON configuration.build_configuration_id = build.build_configuration_id \
      AND configuration.version = build.build_configuration_version \
     JOIN pipeline_versions AS pipeline \
       ON pipeline.pipeline_id = build.pipeline_id AND pipeline.version = build.pipeline_version \
     WHERE build.id = $1",
  )
  .bind(build_id.as_uuid())
  .fetch_one(&database.pool)
  .await
  .unwrap();
  assert_eq!(
    serde_json::from_value::<BuildConfigurationDefinition>(stored_configuration).unwrap(),
    configuration_v1
  );
  assert_eq!(
    serde_json::from_value::<PipelineDag>(stored_pipeline).unwrap(),
    pipeline_v1.as_dag().clone()
  );

  database.cleanup().await;
}

async fn publish_after_barrier(
  store: PostgresStore,
  request: PublishBuildConfigurationVersion,
  barrier: Arc<Barrier>,
) -> Result<octacity_server_store::BuildConfigurationMutationOutcome, StoreError> {
  barrier.wait().await;
  store
    .publish_build_configuration_version(management_mutation(request))
    .await
}

fn publication(
  id: BuildConfigurationId,
  repository_id: RepositoryId,
  pipeline_id: PipelineId,
  pool_id: PoolId,
  profile: &str,
  idempotency_key: &str,
) -> PublishBuildConfigurationVersion {
  PublishBuildConfigurationVersion {
    id,
    expected_current_version: BuildConfigurationVersion::INITIAL,
    definition: configuration(
      repository_id,
      pipeline_id,
      PipelineVersion::new(2).unwrap(),
      pool_id,
      profile,
    ),
    idempotency_key: key(idempotency_key),
    published_at: time(40),
  }
}

async fn seed_project_and_pool(pool: &sqlx::PgPool, project_id: ProjectId, pool_id: PoolId) {
  sqlx::query(
    "INSERT INTO projects (id, parent_id, name, version, created_at, updated_at) \
     VALUES ($1, NULL, 'configuration-race', 1, now(), now())",
  )
  .bind(project_id.as_uuid())
  .execute(pool)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO pools (id, version, name, enabled, drain_state, admission_policy, concurrency_limit, created_at) \
     VALUES ($1, 1, 'configuration-pool', true, 'accepting', '{}', 1, now())",
  )
  .bind(pool_id.as_uuid())
  .execute(pool)
  .await
  .unwrap();
}

async fn seed_build(
  pool: &sqlx::PgPool,
  build_id: BuildId,
  project_id: ProjectId,
  configuration_id: BuildConfigurationId,
  pipeline_id: PipelineId,
  repository_id: RepositoryId,
) {
  let trigger_id = id::<TriggerId>(7);
  let occurrence_id = id::<TriggerOccurrenceId>(8);
  sqlx::query(
    "INSERT INTO triggers \
       (id, version, build_configuration_id, build_configuration_version, kind, enabled, definition, created_at) \
     VALUES ($1, 1, $2, 1, 'manual', true, '{}', now())",
  )
  .bind(trigger_id.as_uuid())
  .bind(configuration_id.as_uuid())
  .execute(pool)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO trigger_occurrences \
       (id, trigger_id, trigger_version, build_configuration_id, build_configuration_version, kind, \
        deduplication_identity, cause, causality, provider_metadata, source_time, state, request_digest, \
        created_at, updated_at) \
     VALUES ($1, $2, 1, $3, 1, 'manual', 'snapshot-build', '{\"kind\":\"manual\"}', \
             jsonb_build_object('root_occurrence_id', $1, 'parent_occurrence_id', NULL, 'depth', 0), '{}', now(), \
             'accepted', decode(repeat('aa', 32), 'hex'), now(), now())",
  )
  .bind(occurrence_id.as_uuid())
  .bind(trigger_id.as_uuid())
  .bind(configuration_id.as_uuid())
  .execute(pool)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO builds \
       (id, project_id, build_configuration_id, build_configuration_version, pipeline_id, pipeline_version, \
        repository_id, repository_version, trigger_occurrence_id, immutable_revision, input_snapshot, \
        effective_policy_snapshot, project_job_concurrency_limit, priority, state, version, created_at, updated_at, \
        metadata_retention_until, log_retention_until, artifact_retention_until, report_retention_until) \
     VALUES ($1, $2, $3, 1, $4, 1, $5, 1, $6, '0123456789abcdef', '{}', '{}', 1, 0, 'running', 1, now(), now(), \
             now() + interval '100 years', now() + interval '100 years', now() + interval '100 years', \
             now() + interval '100 years')",
  )
  .bind(build_id.as_uuid())
  .bind(project_id.as_uuid())
  .bind(configuration_id.as_uuid())
  .bind(pipeline_id.as_uuid())
  .bind(repository_id.as_uuid())
  .bind(occurrence_id.as_uuid())
  .execute(pool)
  .await
  .unwrap();
}

fn repository_definition() -> RepositoryDefinition {
  RepositoryDefinition {
    vcs_integration_id: id::<IntegrationId>(9),
    repository_locator: octacity_server_domain::RepositoryLocator::new("octahive/octacity").unwrap(),
    selection: RepositorySelectionPolicy {
      allowed_references: BTreeSet::from([SourceReference::new("main").unwrap()]),
      default_reference: Some(SourceReference::new("main").unwrap()),
      allow_exact_revision: true,
    },
  }
}

fn configuration(
  repository_id: RepositoryId,
  pipeline_id: PipelineId,
  pipeline_version: PipelineVersion,
  pool_id: PoolId,
  profile: &str,
) -> BuildConfigurationDefinition {
  BuildConfigurationDefinition {
    enabled: true,
    job_concurrency_limit: 2,
    repository_id: Some(repository_id),
    repository_version: Some(RepositoryVersion::INITIAL),
    source: None,
    environment: None,
    pipeline_id,
    pipeline_version,
    parameters: ParameterSchema {
      parameters: BTreeMap::from([(
        "profile".to_owned(),
        ParameterDefinition {
          value_type: ParameterType::String,
          required: false,
          default: Some(json!(profile)),
        },
      )]),
      deny_unknown: true,
    },
    triggers: ConfigurationTriggerPolicy {
      allowed: BTreeSet::from([TriggerKind::Manual]),
    },
    agent_requirements: ConfigurationAgentRequirements {
      capabilities: BTreeSet::from([ExecutionCapability::new("native").unwrap()]),
      labels: BTreeMap::new(),
      minimum_cpu_millis: 1_000,
      minimum_memory_bytes: 1,
      minimum_disk_bytes: 1,
    },
    allowed_pools: BTreeSet::from([pool_id]),
    runtime: ConfigurationRuntimePolicy {
      class: RuntimeClass::Native,
      operating_system: PlatformOs::Linux,
      architecture: PlatformArchitecture::Amd64,
      host_platform: None,
      required_guarantees: BTreeSet::new(),
      immutable_image: None,
      cpu_millis: 1_000,
      memory_bytes: 1,
      writable_disk_bytes: 1,
      timeout_seconds: 60,
      network: ConfigurationNetworkPolicy::Disabled,
      workload_identity_profile: None,
    },
    secrets_profile: None,
    cache: ConfigurationCachePolicy {
      namespace: None,
      read: false,
      write: false,
    },
    artifacts: ArtifactPolicy {
      artifact_count: 1,
      artifact_bytes: 1,
      report_count: 0,
      report_bytes: 0,
      single_output_bytes: 1,
    },
    retry: ConfigurationRetryPolicy {
      max_attempts: 2,
      retry_on: BTreeSet::from([RetryClass::InfrastructureFailure]),
    },
  }
}

fn dag(node: &str) -> PublishablePipelineDag {
  let native = ExecutionCapability::new("native").unwrap();
  PublishablePipelineDag::new(
    vec![
      PipelineNode::new(
        PipelineNodeId::new(node).unwrap(),
        JobName::new(node).unwrap(),
        DependencyPolicy::AllSucceeded,
        vec![native.clone()],
        json!({"command": node}),
      )
      .unwrap(),
    ],
    vec![],
    &CapabilityCatalog::new([native]),
  )
  .unwrap()
}

async fn independent_pool(source: &sqlx::PgPool) -> sqlx::PgPool {
  sqlx::PgPool::connect_with((*source.connect_options()).clone())
    .await
    .expect("connect an independent server pool to the test database")
}

fn id<T>(value: u64) -> T
where
  T: std::str::FromStr,
  T::Err: std::fmt::Debug,
{
  format!("00000000-0000-0000-0000-{value:012x}").parse().unwrap()
}

fn key(value: &str) -> IdempotencyKey {
  IdempotencyKey::new(value).unwrap()
}

fn time(value: i64) -> Timestamp {
  Timestamp::from_unix_millis(value).unwrap()
}
