mod support;

#[path = "factory_discovery/input_rejection.rs"]
mod input_rejection;

#[path = "factory_discovery/call_diagnostics.rs"]
mod call_diagnostics;

#[path = "factory_discovery/completion.rs"]
mod completion;

#[path = "factory_discovery/code_pins.rs"]
mod code_pins;

#[path = "factory_discovery/execution_resolution.rs"]
mod execution_resolution;

#[path = "factory_discovery/action_projection.rs"]
mod action_projection;

#[path = "factory_discovery/legacy_issues.rs"]
mod legacy_issues;

#[path = "factory_discovery/source_contract.rs"]
mod sources;

use std::collections::BTreeSet;

use octacity_server_domain::{
  ArtifactId, BuildId, ImmutableRevision, IntegrationId, ProjectId, RepositoryId, RepositoryLocator, RepositoryName,
  RepositoryVersion, SourceReference, Timestamp,
};
use octacity_server_factory::{
  BudgetLimit, ExactSubject, ExternalWorkIdentity, FactoryArtifactReference, FactoryConfiguration,
  FactoryConfigurationId, FactoryConfigurationVersion, FactoryDigest, FactoryKey, FactoryMetadata, FactoryRun,
  FactoryRunId, FactoryWipLimits, ImmutableReference, RiskClass, WorkArtifacts, WorkClassification, WorkEnvelope,
  WorkEnvelopeId, WorkPriority,
};
use octacity_server_store::{
  AdmitFactoryWork, CreateFactoryConfiguration, FactoryAdmissionIdentity, FactoryAdmissionProbe,
  FactoryAdmissionStore as _, FactoryConfigurationListVisibility, FactoryConfigurationMutationIntent,
  FactoryConfigurationStore as _, FactoryDiscoveryStore as _, FactoryRunFilter, FactoryRunListVisibility,
  FactoryRunPage, FactoryWorkSourceScope, IdempotencyKey, ListFactoryRuns, ListProjectFactoryConfigurations,
  PublishedRepository, ReplaceFactoryConfiguration, RepositoryDefinition, RepositorySelectionPolicy,
  testing::{InMemoryFactoryConfigurationStore, management_mutation_with_request},
};
use octacity_server_store_postgres::PostgresStore;
use serde_json::Value;
use sqlx::{Executor as _, types::Json};
use support::TestDatabase;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn configuration_canonical_byte_limit_survives_postgres_publication() {
  use octacity_server_factory::{FlowDataSchema, FlowValueSchema};
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  let other_project = ProjectId::generate();
  seed_projects(&database.pool, project, other_project).await;
  let store = PostgresStore::new(database.pool.clone());
  let mut original = fixture(project);
  let schema = |index, bytes| {
    FlowDataSchema::new(
      format!("zz-extra-schema-{index:02}").parse().unwrap(),
      "v1".parse().unwrap(),
      FlowValueSchema::Enum {
        values: vec![Value::String("x".repeat(bytes))],
      },
    )
    .unwrap()
  };
  let flow = original.draft.flow.as_mut().unwrap();
  flow.data_schemas.extend((0..17).map(|index| schema(index, 60_000)));
  flow.data_schemas.push(schema(17, 1));
  flow
    .data_schemas
    .sort_by(|left, right| left.reference().cmp(right.reference()));
  let id = FactoryConfigurationId::generate();
  let publish = |draft| {
    FactoryConfiguration::publish(
      id,
      FactoryConfigurationVersion::INITIAL,
      project,
      digest(31),
      draft,
      &original.choices,
    )
    .unwrap()
  };
  let baseline = serde_json::to_vec(&publish(original.draft.clone())).unwrap().len();
  let schemas = &mut original.draft.flow.as_mut().unwrap().data_schemas;
  *schemas.last_mut().unwrap() = schema(17, 1_048_576 - baseline - 127);
  let configuration = publish(original.draft.clone());
  let database_text_bytes: i32 = sqlx::query_scalar("SELECT octet_length($1::jsonb::text)")
    .bind(Json(&configuration))
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert!(
    database_text_bytes > 1_048_576,
    "fixture crosses the old PostgreSQL text limit"
  );
  let publication = CreateFactoryConfiguration {
    intent: FactoryConfigurationMutationIntent::Create {
      id,
      project_id: project,
      definition_digest: digest(31),
      draft: original.draft,
    },
    configuration: configuration.clone(),
    idempotency_key: idempotency("large-configuration"),
    published_at: time(2),
  };
  let mut oversized = serde_json::to_value(&configuration).unwrap();
  oversized["flow"]["data_schemas"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::to_value(schema(18, 60_000)).unwrap());
  let oversized: FactoryConfiguration = serde_json::from_value(oversized).unwrap();
  let actual = serde_json::to_vec(&oversized).unwrap().len();
  let error = store
    .create_factory_configuration(management_mutation_with_request(
      CreateFactoryConfiguration {
        configuration: oversized,
        ..publication.clone()
      },
      "large-configuration",
    ))
    .await
    .unwrap_err();
  let octacity_server_store::StoreError::InvalidInput { source, .. } = error else {
    panic!("expected a size rejection before persistence, got {error:?}");
  };
  assert_eq!(
    source,
    octacity_server_store::StoreInputError::FactoryConfigurationDocumentTooLarge {
      actual,
      maximum: 1_048_576,
    }
  );
  store
    .create_factory_configuration(management_mutation_with_request(publication, "large-configuration"))
    .await
    .unwrap();
  assert_eq!(
    store.current_factory_configuration_version(project, id).await.unwrap(),
    Some(FactoryConfigurationVersion::INITIAL)
  );
  assert_eq!(
    store
      .current_factory_configuration_version(other_project, id)
      .await
      .unwrap(),
    None
  );
  assert_eq!(
    store.current_factory_configuration(id).await.unwrap().configuration,
    configuration
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn configuration_with_a_large_flow_definition_survives_postgres_publication() {
  use octacity_server_factory::{
    FactoryFlowConfiguration, FactoryPermissionSet, FlowActionBinding, FlowAdmissionLimits, FlowDataSchema,
    FlowDefinition, FlowDefinitionId, FlowDefinitionInput, FlowDefinitionVersion, FlowExecutionPolicy,
    FlowNodeDefinition, FlowNodeDefinitionInput, FlowNodeKind, FlowOutcomeDefinition, FlowOutcomeKind,
    FlowTerminalDefinition, FlowTransition, FlowTransitionTarget, FlowValueSchema, PinnedFlowDefinitionClosure,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  seed_projects(&database.pool, project, ProjectId::generate()).await;
  let store = PostgresStore::new(database.pool.clone());
  let mut original = fixture(project);
  let schema = FlowDataSchema::new(key("result"), key("v1"), FlowValueSchema::Boolean).unwrap();
  let permissions = FactoryPermissionSet::deny_all();
  let step_budget = BudgetLimit::new(1, 1, 0, 0, 0).unwrap();
  let budget = BudgetLimit::new(1_000, 1_000, 0, 0, 0).unwrap();
  // Individually bounded action parameters make JSONB add enough separator spaces
  // to cross one MiB on the Flow row alone, with only one small schema.
  let action = FlowActionBinding::new(
    ImmutableReference::new(key("fixture"), key("v1"), digest(6)),
    key("check"),
    serde_json::json!({"entries": vec![0; 3850]}),
  )
  .unwrap();
  let steps: Vec<_> = (0..92).map(|index| key(&format!("step-{index:02}"))).collect();
  let nodes = steps
    .iter()
    .map(|step| {
      FlowNodeDefinition::new(FlowNodeDefinitionInput {
        key: step.clone(),
        kind: FlowNodeKind::TrustedAction,
        input_schema: None,
        outcomes: vec![FlowOutcomeDefinition::new(
          key("done"),
          FlowOutcomeKind::Success,
          schema.reference().clone(),
        )],
        budget: step_budget,
        permissions: permissions.clone(),
        required: true,
        subflow: None,
      })
      .unwrap()
      .with_action(action.clone())
      .unwrap()
    })
    .collect();
  let transitions = steps
    .iter()
    .enumerate()
    .map(|(index, step)| {
      FlowTransition::new(
        step.clone(),
        key("done"),
        steps.get(index + 1).cloned().map_or_else(
          || FlowTransitionTarget::Terminal(key("end")),
          FlowTransitionTarget::Node,
        ),
      )
    })
    .collect();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: FlowDefinitionId::generate(),
    version: FlowDefinitionVersion::INITIAL,
    input_schema: None,
    entry: steps[0].clone(),
    nodes,
    transitions,
    terminals: vec![FlowTerminalDefinition::new(key("end"), schema.reference().clone())],
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(budget, permissions.clone(), 1).unwrap(),
  })
  .unwrap();
  let normalized_bytes: i32 = sqlx::query_scalar("SELECT octet_length($1::jsonb::text)")
    .bind(Json(&definition))
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert!(
    normalized_bytes > 1_048_576,
    "fixture crosses the old Flow-row text limit"
  );
  original.draft.hard_budget = budget;
  original.draft.flow = Some(
    FactoryFlowConfiguration::new(
      PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
      FlowAdmissionLimits::product_defaults(1, budget, permissions).unwrap(),
      vec![schema],
      Default::default(),
    )
    .unwrap(),
  );
  let id = FactoryConfigurationId::generate();
  let configuration = FactoryConfiguration::publish(
    id,
    FactoryConfigurationVersion::INITIAL,
    project,
    digest(31),
    original.draft.clone(),
    &original.choices,
  )
  .unwrap();
  store
    .create_factory_configuration(management_mutation_with_request(
      CreateFactoryConfiguration {
        intent: FactoryConfigurationMutationIntent::Create {
          id,
          project_id: project,
          definition_digest: digest(31),
          draft: original.draft,
        },
        configuration: configuration.clone(),
        idempotency_key: idempotency("configuration-large-flow"),
        published_at: time(2),
      },
      "configuration-large-flow",
    ))
    .await
    .unwrap();
  assert_eq!(
    store.current_factory_configuration(id).await.unwrap().configuration,
    configuration
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn standalone_flow_above_the_compact_limit_cannot_be_published() {
  use octacity_server_factory::{FlowDataSchema, FlowValueSchema};
  use octacity_server_store::{
    FactoryFlowDefinitionStore as _, PublishFactoryFlowDefinition, PublishedFactoryFlowDefinition,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  seed_projects(&database.pool, project, ProjectId::generate()).await;
  let store = PostgresStore::new(database.pool.clone());
  let flow = fixture(project).draft.flow.unwrap();
  let root = flow.closure.root();
  let mut oversized = flow.clone();
  oversized.data_schemas.extend((0..20).map(|index| {
    FlowDataSchema::new(
      key(&format!("zz-document-{index:02}")),
      key("v1"),
      FlowValueSchema::Enum {
        values: vec![Value::String("x".repeat(56_000))],
      },
    )
    .unwrap()
  }));
  let publication = |flow| {
    management_mutation_with_request(
      PublishFactoryFlowDefinition {
        intent_digest: digest(33),
        publication: PublishedFactoryFlowDefinition {
          project_id: project,
          flow,
          published_at: time(2),
        },
        expected_current_version: None,
        idempotency_key: idempotency("flow-size"),
      },
      "flow-size",
    )
  };
  let actual = serde_json::to_vec(&oversized).unwrap().len();
  let error = store
    .publish_factory_flow_definition(publication(oversized))
    .await
    .unwrap_err();
  assert_eq!(
    error,
    octacity_server_store::ReplaceFactoryConfigurationError::Store(octacity_server_store::StoreError::InvalidInput {
      operation: octacity_server_store::StoreOperation::PublishFactoryFlowDefinition,
      source: octacity_server_store::StoreInputError::FactoryFlowDocumentTooLarge {
        actual,
        maximum: 1_046_528
      },
    },)
  );
  store
    .publish_factory_flow_definition(publication(flow.clone()))
    .await
    .unwrap();
  assert_eq!(
    store
      .factory_flow_definition(root.id(), Some(root.version()))
      .await
      .unwrap()
      .flow,
    flow
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn deleted_flow_blocks_fresh_admission_through_an_old_configuration_but_preserves_replay() {
  use octacity_server_store::{
    DeleteFactoryDefinition, FactoryDefinitionKind, FactoryDefinitionStore as _, FactoryFlowDefinitionStore as _,
    PublishFactoryFlowDefinition, PublishedFactoryFlowDefinition,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  seed_projects(&database.pool, project, ProjectId::generate()).await;
  let repository = repository(project, RepositoryId::generate());
  seed_repository(&database.pool, &repository).await;
  let store = PostgresStore::new(database.pool.clone());
  let original = fixture(project);
  let id = FactoryConfigurationId::generate();
  let configuration = FactoryConfiguration::publish(
    id,
    FactoryConfigurationVersion::INITIAL,
    project,
    digest(31),
    original.draft.clone(),
    &original.choices,
  )
  .unwrap();
  let flow = configuration.flow().clone();
  store
    .publish_factory_flow_definition(management_mutation_with_request(
      PublishFactoryFlowDefinition {
        intent_digest: digest(32),
        publication: PublishedFactoryFlowDefinition {
          project_id: project,
          flow: flow.clone(),
          published_at: time(1),
        },
        expected_current_version: None,
        idempotency_key: idempotency("old-flow"),
      },
      "old-flow",
    ))
    .await
    .unwrap();
  store
    .create_factory_configuration(management_mutation_with_request(
      CreateFactoryConfiguration {
        intent: FactoryConfigurationMutationIntent::Create {
          id,
          project_id: project,
          definition_digest: digest(31),
          draft: original.draft,
        },
        configuration: configuration.clone(),
        idempotency_key: idempotency("old-config"),
        published_at: time(2),
      },
      "old-config",
    ))
    .await
    .unwrap();
  let retained = admission_from_configuration(501, 601, "before-flow-removal", 3, &configuration, &repository);
  let admitted = store
    .admit_factory_work(management_mutation_with_request(retained.clone(), "original-admission"))
    .await
    .unwrap();
  let replacement = fixture(project);
  let next = configuration
    .replace(
      FactoryConfigurationVersion::new(2).unwrap(),
      digest(33),
      replacement.draft.clone(),
      &replacement.choices,
    )
    .unwrap();
  assert_ne!(next.flow().closure.root().id(), flow.closure.root().id());
  store
    .replace_factory_configuration(management_mutation_with_request(
      ReplaceFactoryConfiguration {
        intent: FactoryConfigurationMutationIntent::Replace {
          id,
          expected_current_version: FactoryConfigurationVersion::INITIAL,
          definition_digest: digest(33),
          draft: replacement.draft,
        },
        expected_current_version: FactoryConfigurationVersion::INITIAL,
        configuration: next.clone(),
        idempotency_key: idempotency("move-config-to-other-flow"),
        published_at: time(4),
      },
      "move-config",
    ))
    .await
    .unwrap();
  store
    .delete_factory_definition(management_mutation_with_request(
      DeleteFactoryDefinition {
        project_id: project,
        kind: FactoryDefinitionKind::Flow,
        id: flow.closure.root().id().as_uuid(),
        expected_current_version: 1,
        idempotency_key: idempotency("remove-old-flow"),
        deleted_at: time(5),
      },
      "remove-old-flow",
    ))
    .await
    .unwrap();
  assert_eq!(
    store
      .factory_configuration_version(id, FactoryConfigurationVersion::INITIAL)
      .await
      .unwrap()
      .configuration,
    configuration
  );
  let replay = store
    .admit_factory_work(management_mutation_with_request(retained, "replay-original"))
    .await
    .unwrap();
  assert_eq!(replay.admission, admitted.admission);
  assert_eq!(replay.disposition, octacity_server_store::MutationDisposition::Replayed);
  let fresh = admission_from_configuration(502, 602, "after-flow-removal", 6, &configuration, &repository);
  assert!(
    matches!(
      store
        .admit_factory_work(management_mutation_with_request(fresh, "fresh-old-config"))
        .await,
      Err(octacity_server_store::StoreError::Conflict {
        entity: octacity_server_domain::EntityKind::FlowDefinition
      })
    ),
    "a fresh admission cannot reuse the deleted Flow through config v1"
  );
  assert!(
    store
      .admit_factory_work(management_mutation_with_request(
        admission_from_configuration(503, 603, "new-flow", 7, &next, &repository),
        "fresh-new-config"
      ))
      .await
      .is_ok()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn deleted_configuration_hides_current_selection_and_rejects_new_admission_but_retains_runs() {
  use octacity_server_store::{DeleteFactoryDefinition, FactoryDefinitionKind, FactoryDefinitionStore as _};
  let database = TestDatabase::migrated().await;
  let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let (store, repository) = seed_projection_admission(&database, &fixture.admission).await;
  let published = store
    .current_factory_configuration(fixture.admission.work.configuration().id())
    .await
    .unwrap();
  let configuration = &published.configuration;
  let reference = configuration.reference();
  let deletion = DeleteFactoryDefinition {
    project_id: reference.project_id(),
    kind: FactoryDefinitionKind::Configuration,
    id: reference.id().as_uuid(),
    expected_current_version: reference.version().get(),
    idempotency_key: idempotency("delete-config"),
    deleted_at: time(100),
  };
  store
    .delete_factory_definition(management_mutation_with_request(deletion, "delete"))
    .await
    .unwrap();
  assert!(store.current_factory_configuration(reference.id()).await.is_err());
  assert_eq!(
    store
      .factory_configuration_version(reference.id(), reference.version())
      .await
      .unwrap()
      .configuration,
    *configuration
  );
  let page = store
    .list_project_factory_configurations(
      ListProjectFactoryConfigurations::new(
        reference.project_id(),
        None,
        25,
        FactoryConfigurationListVisibility::all(),
      )
      .unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(page.total, 0);
  assert!(page.items.is_empty());
  assert!(
    store
      .factory_run_summary(fixture.admission.run.id(), FactoryRunListVisibility::all())
      .await
      .is_ok()
  );
  let next = admission_from_configuration(501, 601, "after-delete", 101, configuration, &repository);
  assert!(matches!(
    store
      .admit_factory_work(management_mutation_with_request(next, "new-admission"))
      .await,
    Err(octacity_server_store::StoreError::NotFound {
      entity: octacity_server_domain::EntityKind::FactoryConfiguration
    })
  ));
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn selected_resource_input_and_accepted_result_survive_an_independent_postgres_pool() {
  let database = TestDatabase::migrated().await;
  let fixture = octacity_server_store::testing::factory_selected_source_journal_fixture();
  let (postgres, repository) = seed_projection_admission(&database, &fixture.admission).await;
  let definition = fixture
    .admission
    .flow
    .closure()
    .definition(fixture.input.definition())
    .unwrap();
  let build = definition.node(fixture.input.node()).unwrap().build().unwrap();
  support::factory_build::seed_factory_build(
    &database.pool,
    fixture.input.exact_resource().unwrap(),
    repository.version,
    build.build_configuration.id(),
    fixture.execution.build_id(),
    fixture.execution.attempt_id(),
    fixture.execution.jobs()[0],
  )
  .await;
  let pool = sqlx::PgPool::connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let restarted = PostgresStore::new(pool.clone());
  octacity_server_store::testing::verify_factory_node_journal_contract(&postgres, &restarted, &fixture).await;
  drop(restarted);
  pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn configured_unknown_node_journal_matches_memory_and_survives_restart() {
  assert_configured_node_discovery("candidate").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn configured_changeset_owner_facts_are_discovered_after_restart() {
  assert_configured_node_discovery("changeset").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn maximum_signal_provenance_survives_native_completion_and_diagnostic_reads() {
  assert_configured_node_discovery("large_signal").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn verified_promotion_facts_are_paged_after_restart() {
  assert_configured_node_discovery("promotion").await;
}

async fn assert_configured_node_discovery(kind: &str) {
  use octacity_server_store::testing::{factory_node_journal_contract_fixture, verify_factory_node_journal_contract};
  let database = TestDatabase::migrated().await;
  let mut node_fixture = if kind == "large_signal" {
    octacity_server_store::testing::factory_node_journal_contract_fixture_with_large_signal()
  } else {
    factory_node_journal_contract_fixture()
  };
  let candidate = octacity_server_factory::CandidateSubject::new(
    node_fixture.admission.work.subject().repository().unwrap().clone(),
    ImmutableRevision::new("review-candidate").unwrap(),
    digest(91),
  );
  node_fixture.discovery = Some(match kind {
    "large_signal" => node_fixture.discovery.clone().unwrap(),
    "candidate" => octacity_server_factory::FlowDiscoveryFacts::candidate(candidate.clone()),
    "changeset" => serde_json::from_value(serde_json::json!({"kind":"changeset", "subject":candidate,
      "id":"77777777-7777-4777-8777-777777777777", "node_attempt_id":node_fixture.attempt.id()})).unwrap(),
    "decision" => serde_json::from_value(serde_json::json!({"kind":"decision", "subject":candidate, "id":"88888888-8888-4888-8888-888888888888", "outcome":"accept",
      "explanation":{"plan_id":"77777777-7777-4777-8777-777777777777","assessment_ids":["99999999-9999-4999-8999-999999999999"],"signal_receipt_ids":[],
      "reasons":["PolicySatisfied"],"input_digest":node_fixture.input.digest().unwrap(),"policy_version":1,"policy_digest":digest(9)}})).unwrap(),
    "promotion" => octacity_server_factory::FlowDiscoveryFacts::promotion(&octacity_server_factory::PromotionObservation {
      subject:candidate.clone(),plan_digest:digest(9),input_digest:node_fixture.input.digest().unwrap(),
      environment:key("pilot"),environment_contract:ImmutableReference::new(key("environment"),key("v1"),digest(9)),
      deployment:ImmutableReference::new(key("deployment"),key("v1"),digest(9)),
      outcome:octacity_server_factory::DeterministicGateOutcome::Passed,started_at:time(10),finished_at:time(20),measurements:Default::default(),
    }),
    "delivery" => serde_json::from_value(serde_json::json!({"kind":"delivery", "subject":candidate, "id":"99999999-9999-4999-8999-999999999999", "decision_id":"88888888-8888-4888-8888-888888888888", "state":"failed"})).unwrap(),
    _ => unreachable!("closed fixture cases"),
  });
  let work = &node_fixture.admission.work;
  let (postgres, repository) = seed_projection_admission(&database, &node_fixture.admission).await;
  let definition = node_fixture
    .admission
    .flow
    .closure()
    .definition(node_fixture.admission.flow.closure().root())
    .unwrap();
  let build_configuration = definition
    .node(node_fixture.input.node())
    .unwrap()
    .build()
    .unwrap()
    .build_configuration
    .id();
  seed_factory_build(
    &database.pool,
    work.subject().repository().unwrap(),
    repository.version,
    build_configuration,
    node_fixture.execution.build_id(),
    node_fixture.execution.attempt_id(),
    node_fixture.execution.jobs()[0],
  )
  .await;
  let restarted = PostgresStore::new(database.pool.clone());
  verify_factory_node_journal_contract(&postgres, &restarted, &node_fixture).await;
  if kind == "candidate" {
    use octacity_server_store::{FactoryOutboxRecord, FactoryRunStore as _};
    let run = node_fixture.admission.run.id();
    let snapshot = restarted.factory_run_snapshot(run).await.unwrap();
    let completion = &snapshot.flow.completions[0];
    let mut effect = FactoryOutboxRecord::pending(
      digest(80),
      run,
      key("delivery.review-summary"),
      completion.output_digest(),
      time(20),
      time(20),
    );
    assert_eq!(
      restarted.factory_outbox_attempt(&effect).await.unwrap().unwrap().id(),
      completion.node_attempt_id(),
    );
    effect.input_digest = digest(81);
    assert_eq!(restarted.factory_outbox_attempt(&effect).await.unwrap(), None);
  }
  let summary = restarted
    .factory_run_summary(node_fixture.admission.run.id(), FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(
    summary.diagnostics.base_revision,
    Some(work.subject().repository().unwrap().base_revision().clone())
  );
  assert_eq!(
    summary.diagnostics.candidate,
    if kind == "large_signal" {
      None
    } else {
      Some(candidate.clone())
    }
  );
  assert_eq!(summary.diagnostics.budget.usage.attempts, 1);
  assert!(summary.diagnostics.current_nodes.is_empty());
  if matches!(kind, "candidate" | "changeset") {
    use octacity_server_store::{FactoryRunDiagnosticKind, FactoryRunStore as _, ListFactoryRunDiagnostics};
    let first = restarted
      .list_factory_run_diagnostics(
        ListFactoryRunDiagnostics::new(
          node_fixture.admission.run.id(),
          FactoryRunDiagnosticKind::CandidatePublication,
          None,
          1,
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(
      first.items.len(),
      1,
      "original candidate publication must survive restart"
    );
    let octacity_server_store::FactoryRunDiagnosticRecord::DomainFact(row) = &first.items[0] else {
      panic!("candidate publication required")
    };
    assert_eq!(row.facts.published_candidate(), Some(&candidate));
    assert_eq!(row.facts.kind().as_str(), kind);
    assert!(first.next.is_none());
    let tail = restarted
      .list_factory_run_diagnostics(
        ListFactoryRunDiagnostics::new(
          node_fixture.admission.run.id(),
          FactoryRunDiagnosticKind::CandidatePublication,
          Some(first.items[0].cursor()),
          1,
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert!(tail.items.is_empty());
    assert!(tail.next.is_none());
  }
  if kind == "decision" {
    assert_eq!(
      summary.diagnostics.latest_decision.as_ref().unwrap().outcome,
      octacity_server_factory::DecisionOutcome::Accept
    );
    let matching = restarted
      .list_factory_runs(
        ListFactoryRuns::new(
          None,
          FactoryRunFilter {
            decision: Some(octacity_server_factory::DecisionOutcome::Accept),
            ..Default::default()
          },
          None,
          1,
          FactoryRunListVisibility::all(),
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(run_ids(&matching), [node_fixture.admission.run.id()]);
    assert_eq!(matching.total, 1);
    let absent = restarted
      .list_factory_runs(
        ListFactoryRuns::new(
          None,
          FactoryRunFilter {
            decision: Some(octacity_server_factory::DecisionOutcome::Reject),
            ..Default::default()
          },
          None,
          1,
          FactoryRunListVisibility::all(),
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(absent.total, 0);
    assert!(absent.items.is_empty());
  } else if kind == "delivery" {
    assert_eq!(
      summary.diagnostics.delivery.as_ref().unwrap().state,
      octacity_server_factory::DeliveryState::Failed
    );
    let matching = restarted
      .list_factory_runs(
        ListFactoryRuns::new(
          None,
          FactoryRunFilter {
            delivery_state: Some(octacity_server_factory::DeliveryState::Failed),
            ..Default::default()
          },
          None,
          1,
          FactoryRunListVisibility::all(),
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(run_ids(&matching), [node_fixture.admission.run.id()]);
    assert_eq!(matching.total, 1);
    let absent = restarted
      .list_factory_runs(
        ListFactoryRuns::new(
          None,
          FactoryRunFilter {
            delivery_state: Some(octacity_server_factory::DeliveryState::Succeeded),
            ..Default::default()
          },
          None,
          1,
          FactoryRunListVisibility::all(),
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(absent.total, 0);
  } else {
    assert!(summary.diagnostics.latest_decision.is_none());
    assert!(summary.diagnostics.delivery.is_none());
  }
  assert!(summary.diagnostics.escalation.is_none());
  cleanup_generic_node_journal(
    &restarted,
    &database.pool,
    node_fixture.admission.run.id(),
    node_fixture.execution.build_id(),
  )
  .await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn run_discovery_filters_authoritative_decisions_and_delivery_states() {
  assert_configured_node_discovery("decision").await;
  assert_configured_node_discovery("delivery").await;
}

async fn resolve_generic_node_journal(store: &impl octacity_server_store::FactoryRunStore, run_id: FactoryRunId) {
  use octacity_server_factory::*;
  use octacity_server_store::*;
  let snapshot = store.factory_run_snapshot(run_id).await.unwrap();
  let claim = snapshot.current_claim.as_ref().unwrap();
  let version = FactoryRunVersion::new(snapshot.run.version().get() + 1).unwrap();
  let usage = snapshot
    .budgets
    .iter()
    .find(|budget| budget.id == snapshot.current.budget_id)
    .unwrap()
    .usage;
  let budget = FactoryBudgetRecord::new(run_id, version, usage, time(22));
  let root = snapshot.admitted_flow.root_run();
  let validated = snapshot.admitted_flow.validated().unwrap();
  let cycle = snapshot
    .flow
    .cycles
    .iter()
    .filter(|cycle| cycle.flow_run_id() == root.id())
    .max_by_key(|cycle| cycle.number())
    .unwrap();
  let FlowProgress::Terminal { key: terminal, .. } = FlowInterpreter::new(&validated)
    .progress(
      root,
      cycle,
      FlowRuntimeHistory {
        stops: &snapshot.flow.data.stops,
        flow_runs: &snapshot.flow.runs,
        cycles: &snapshot.flow.cycles,
        attempts: &snapshot.flow.attempts,
        completions: &snapshot.flow.completions,
      },
    )
    .unwrap()
  else {
    panic!("the journal contract completed its configured root");
  };
  let lifecycle = FactoryLifecycleCheckpoint::new(
    run_id,
    version,
    FactoryLifecycleProgress::FlowResolved {
      root: root.id(),
      terminal,
    },
    false,
    time(22),
  );
  let mut current = snapshot.current.clone();
  current.budget_id = budget.id;
  current.lifecycle_checkpoint_id = lifecycle.id;
  store
    .commit_factory_run_transition(CommitFactoryRunTransition {
      run_id,
      expected_version: snapshot.run.version(),
      claim_id: claim.id,
      owner: claim.owner.clone(),
      fence: claim.claim.fence(),
      release_publication_write: None,
      committed_at: time(22),
      next_run: FactoryRun::restore(
        run_id,
        snapshot.run.configuration().clone(),
        &snapshot.work,
        snapshot.run.subject().repository().unwrap().clone(),
        FactoryRunState::Completed,
        version,
      )
      .unwrap(),
      budget,
      lifecycle_checkpoint: lifecycle,
      current,
      append: FactoryRunHistoryAppend::default(),
      outbox: vec![],
      audit: FactoryAuditFact::new(
        run_id,
        AuditActorKind::Worker,
        None,
        key("factory.cancelled"),
        digest(1),
        key("accepted"),
        time(22),
      ),
    })
    .await
    .unwrap();
}

async fn cleanup_generic_node_journal(
  store: &PostgresStore,
  pool: &sqlx::PgPool,
  run_id: FactoryRunId,
  build_id: BuildId,
) {
  use octacity_server_factory::*;
  use octacity_server_store::{FactoryRetentionStore as _, FactoryRunStore as _, *};
  resolve_generic_node_journal(store, run_id).await;
  let snapshot = store.factory_run_snapshot(run_id).await.unwrap();
  let owner = WorkerOwner::new("flow-contract-retention").unwrap();
  // Read through both public discovery boundaries after reconnecting, before
  // retention removes private node records. A technical Completed state must
  // retain the configured business outcome and its exact navigation target.
  let restarted = PostgresStore::new(pool.clone());
  let summary = restarted
    .factory_run_summary(run_id, FactoryRunListVisibility::all())
    .await
    .unwrap();
  let completion = summary
    .diagnostics
    .completion
    .expect("completed Flow outcome in public discovery");
  assert_eq!(completion.terminal, key("done"));
  assert_eq!(completion.node, key("accessibility_audit"));
  assert_eq!(completion.outcome, key("observed"));
  assert_eq!(completion.kind, FlowOutcomeKind::Success);
  assert_eq!(
    completion.node_attempt_id,
    snapshot.flow.completions[0].node_attempt_id()
  );
  let page = restarted
    .list_factory_runs(
      ListFactoryRuns::new(
        None,
        FactoryRunFilter::default(),
        None,
        10,
        FactoryRunListVisibility::all(),
      )
      .unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(
    page
      .items
      .iter()
      .find(|item| item.id == run_id)
      .unwrap()
      .diagnostics
      .completion,
    Some(completion)
  );
  store
    .place_build_result_hold(management_mutation_with_request(
      PlaceBuildResultHold {
        build_id,
        reason: RetentionHoldReason::new("Retain verified node evidence").unwrap(),
        expires_at: Some(time(29)),
        idempotency_key: idempotency("generic-node-hold"),
        placed_at: time(23),
      },
      "generic-node-hold",
    ))
    .await
    .unwrap();
  assert!(
    store
      .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(24), time(28), 1).unwrap())
      .await
      .unwrap()
      .is_empty()
  );
  for at in 30..100 {
    let claims = store
      .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(at), time(at + 10), 1).unwrap())
      .await
      .unwrap();
    assert_eq!(claims.len(), 1);
    let pass = store
      .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id, owner.clone(), time(at), 2).unwrap())
      .await
      .unwrap();
    assert!(pass.deleted_records <= 2);
    if pass.completed {
      return;
    }
  }
  panic!("bounded cleanup of generic node records must complete");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn factory_configuration_admission_and_discovery_match_the_in_memory_contract() {
  use octacity_server_factory::{FactoryText, PinnedFlowDefinitionClosure};

  let database = TestDatabase::migrated().await;
  let memory = InMemoryFactoryConfigurationStore::new();
  let postgres = PostgresStore::new(database.pool.clone());
  let foreign_project_id = project_id(2);
  let project_id = project_id(1);
  seed_projects(&database.pool, project_id, foreign_project_id).await;
  memory.seed_project(project_id).unwrap();
  memory.seed_project(foreign_project_id).unwrap();

  let mut replacement_fixture = fixture(project_id);
  let fixture = fixture(project_id);
  memory.enable_project(project_id, fixture.choices.clone()).unwrap();
  let published_at = time(10);
  let configuration_ids = [101_u128, 104, 103, 102].map(configuration_id);
  for (offset, configuration_id) in configuration_ids.into_iter().enumerate() {
    let configuration = FactoryConfiguration::publish(
      configuration_id,
      FactoryConfigurationVersion::INITIAL,
      project_id,
      digest(u8::try_from(20 + offset).unwrap()),
      fixture.draft.clone(),
      &fixture.choices,
    )
    .unwrap();
    let intent = FactoryConfigurationMutationIntent::Create {
      id: configuration_id,
      project_id,
      definition_digest: configuration.reference().definition_digest(),
      draft: fixture.draft.clone(),
    };
    let request = CreateFactoryConfiguration {
      configuration,
      idempotency_key: idempotency(&format!("factory-config-{configuration_id}")),
      published_at,
      intent,
    };
    let expected = memory
      .create_factory_configuration(management_mutation_with_request(
        request.clone(),
        format!("memory-config-{offset}"),
      ))
      .await
      .unwrap();
    let actual = postgres
      .create_factory_configuration(management_mutation_with_request(
        request,
        format!("postgres-config-{offset}"),
      ))
      .await
      .unwrap();
    assert_eq!(actual.configuration, expected.configuration);
  }

  let initial = memory
    .factory_configuration_version(configuration_id(101), FactoryConfigurationVersion::INITIAL)
    .await
    .unwrap();
  let flow = replacement_fixture.draft.flow.as_mut().unwrap();
  let root = flow
    .closure
    .definition(flow.closure.root())
    .unwrap()
    .clone()
    .with_name(Some(FactoryText::new("Triage").unwrap()))
    .unwrap();
  flow.closure = PinnedFlowDefinitionClosure::new(root.reference(), vec![root]).unwrap();
  let replacement = initial
    .configuration
    .replace(
      FactoryConfigurationVersion::new(2).unwrap(),
      digest(40),
      replacement_fixture.draft.clone(),
      &replacement_fixture.choices,
    )
    .unwrap();
  let replacement_request = ReplaceFactoryConfiguration {
    expected_current_version: FactoryConfigurationVersion::INITIAL,
    configuration: replacement,
    idempotency_key: idempotency("replace-factory-config-101"),
    published_at: time(11),
    intent: FactoryConfigurationMutationIntent::Replace {
      id: configuration_id(101),
      expected_current_version: FactoryConfigurationVersion::INITIAL,
      definition_digest: digest(40),
      draft: replacement_fixture.draft,
    },
  };
  let expected = memory
    .replace_factory_configuration(management_mutation_with_request(
      replacement_request.clone(),
      "memory-replacement",
    ))
    .await
    .unwrap();
  let actual = postgres
    .replace_factory_configuration(management_mutation_with_request(
      replacement_request,
      "postgres-replacement",
    ))
    .await
    .unwrap();
  assert_eq!(actual.configuration, expected.configuration);
  assert_eq!(
    postgres
      .current_factory_configuration(configuration_id(101))
      .await
      .unwrap(),
    memory
      .current_factory_configuration(configuration_id(101))
      .await
      .unwrap(),
  );

  let configuration_visibility = || {
    FactoryConfigurationListVisibility::restricted([
      configuration_id(101),
      configuration_id(103),
      configuration_id(102),
    ])
    .unwrap()
  };
  let first_request =
    || ListProjectFactoryConfigurations::new(project_id, None, 2, configuration_visibility()).unwrap();
  let expected = memory
    .list_project_factory_configurations(first_request())
    .await
    .unwrap();
  let actual = postgres
    .list_project_factory_configurations(first_request())
    .await
    .unwrap();
  assert_eq!(actual, expected);
  assert_eq!(actual.total, 3);
  assert_eq!(
    configuration_ids_from(&actual.items),
    [configuration_id(103), configuration_id(102)]
  );
  assert!(actual.items.iter().all(|item| item.flow_name.is_none()));

  let second_request =
    || ListProjectFactoryConfigurations::new(project_id, actual.next_cursor, 2, configuration_visibility()).unwrap();
  let expected = memory
    .list_project_factory_configurations(second_request())
    .await
    .unwrap();
  let actual = postgres
    .list_project_factory_configurations(second_request())
    .await
    .unwrap();
  assert_eq!(actual, expected);
  assert_eq!(actual.total, 3, "count is computed before cursor pagination");
  assert_eq!(configuration_ids_from(&actual.items), [configuration_id(101)]);
  assert_eq!(actual.items[0].version.get(), 2);
  assert_eq!(actual.items[0].flow_name.as_deref(), Some("Triage"));

  let repository = repository(project_id, repository_id(301));
  seed_repository(&database.pool, &repository).await;
  memory.seed_repository_version(repository.clone()).unwrap();
  let admissions = [
    admission_from_configuration(501, 601, "work-1", 30, &initial.configuration, &repository),
    admission_from_configuration(502, 602, "work-2", 30, &initial.configuration, &repository),
    admission_from_configuration(503, 603, "work-3", 20, &initial.configuration, &repository),
    admission_from_configuration(504, 604, "work-4", 10, &initial.configuration, &repository),
  ];
  let replay_probe = admissions[0].probe.clone();
  for (index, request) in admissions.into_iter().enumerate() {
    let expected = memory
      .admit_factory_work(management_mutation_with_request(
        request.clone(),
        format!("memory-admission-{index}"),
      ))
      .await
      .unwrap();
    let actual = postgres
      .admit_factory_work(management_mutation_with_request(
        request,
        format!("postgres-admission-{index}"),
      ))
      .await
      .unwrap();
    assert_eq!(actual.admission, expected.admission);
  }
  let expected = memory.replay_factory_admission(&replay_probe).await.unwrap().unwrap();
  let actual = postgres.replay_factory_admission(&replay_probe).await.unwrap().unwrap();
  assert_eq!(actual, expected);

  let run_visibility = || FactoryRunListVisibility::restricted([run_id(501), run_id(502), run_id(504)]).unwrap();
  let first_request =
    || ListFactoryRuns::new(Some(project_id), FactoryRunFilter::default(), None, 2, run_visibility()).unwrap();
  let first = assert_run_parity(&memory, &postgres, first_request()).await;
  assert_eq!(first.total, 3);
  assert_eq!(run_ids(&first), [run_id(502), run_id(501)]);

  let second_request = || {
    ListFactoryRuns::new(
      Some(project_id),
      FactoryRunFilter::default(),
      first.next_cursor,
      2,
      run_visibility(),
    )
    .unwrap()
  };
  let second = assert_run_parity(&memory, &postgres, second_request()).await;
  assert_eq!(second.total, 3);
  assert_eq!(run_ids(&second), [run_id(504)]);
  assert_eq!(second.next_cursor, None);

  let filtered = assert_run_parity(
    &memory,
    &postgres,
    ListFactoryRuns::new(
      None,
      FactoryRunFilter {
        configuration_id: Some(configuration_id(101)),
        source: Some(key("manual")),
        state: Some(octacity_server_factory::FactoryRunState::Admitted),
        admitted_from: Some(time(20)),
        admitted_before: Some(time(31)),
        ..Default::default()
      },
      None,
      20,
      FactoryRunListVisibility::all(),
    )
    .unwrap(),
  )
  .await;
  assert_eq!(filtered.total, 3);
  assert_eq!(run_ids(&filtered), [run_id(502), run_id(501), run_id(503)]);

  let detail = postgres
    .factory_run_summary(
      run_id(501),
      FactoryRunListVisibility::restricted([run_id(501)]).unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(detail.id, run_id(501));
  assert!(
    postgres
      .factory_run_summary(run_id(501), FactoryRunListVisibility::none())
      .await
      .is_err()
  );

  let identity = FactoryAdmissionIdentity {
    source_scope: replay_probe.source_scope.clone(),
    external_identity: replay_probe.external_identity.clone(),
  };
  let original = memory.recover_factory_admission(&identity).await.unwrap().unwrap();
  assert_eq!(original, expected.admission);
  sqlx::query("UPDATE factory_runs SET state = 'running', version = 2 WHERE id = $1")
    .bind(run_id(501).as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  assert_eq!(
    restarted.recover_factory_admission(&identity).await.unwrap(),
    Some(original.clone())
  );
  let mut later_transport = replay_probe.clone();
  later_transport.idempotency_key = idempotency("after-run-progress");
  assert_eq!(
    restarted.replay_factory_admission(&later_transport).await.unwrap(),
    memory.replay_factory_admission(&later_transport).await.unwrap()
  );
  let current = restarted
    .factory_run_summary(run_id(501), FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(current.state, octacity_server_factory::FactoryRunState::Running);
  for field in ["source", "security scope", "item"] {
    let mut foreign = identity.clone();
    match field {
      "source" => foreign.source_scope.source = key("other-source"),
      "security scope" => {
        foreign.source_scope.security_scope =
          octacity_server_store::ManagementSecurityScope::new("other-scope").unwrap()
      }
      "item" => foreign.external_identity = ExternalWorkIdentity::new("other-item").unwrap(),
      _ => unreachable!(),
    }
    assert_eq!(memory.recover_factory_admission(&foreign).await.unwrap(), None);
    assert_eq!(restarted.recover_factory_admission(&foreign).await.unwrap(), None);
  }
  let mut conflicting = replay_probe.clone();
  conflicting.intent_digest = digest(99);
  assert!(memory.replay_factory_admission(&conflicting).await.is_err());
  assert!(restarted.replay_factory_admission(&conflicting).await.is_err());
  assert_eq!(
    restarted.recover_factory_admission(&identity).await.unwrap(),
    Some(original)
  );

  let mut observer_a =
    admission_from_configuration(505, 605, "same-native-item", 40, &initial.configuration, &repository);
  let mut observer_b =
    admission_from_configuration(506, 606, "same-native-item", 41, &initial.configuration, &repository);
  observer_b.work = WorkEnvelope::new(
    observer_b.work.id(),
    observer_b.work.configuration().clone(),
    observer_b.work.external_identity().clone(),
    observer_b.work.subject().repository().unwrap().clone(),
    observer_a.work.artifacts().clone(),
    WorkClassification::new(
      WorkPriority::new(20).unwrap(),
      RiskClass::Medium,
      FactoryMetadata::default(),
    ),
  )
  .unwrap();
  observer_b.run = FactoryRun::admitted(observer_b.run.id(), &observer_b.work);
  observer_b.flow =
    octacity_server_factory::AdmittedFlow::from_configuration(&initial.configuration, &observer_b.run).unwrap();
  observer_a.probe.source_scope.source = key("installed-source.fixture");
  observer_b.probe.source_scope = observer_a.probe.source_scope.clone();
  observer_b.probe.intent_digest = observer_a.probe.intent_digest;
  let (first, second) = tokio::join!(
    restarted.admit_factory_work(management_mutation_with_request(
      observer_a.clone(),
      "source-observer-a"
    )),
    restarted.admit_factory_work(management_mutation_with_request(observer_b, "source-observer-b")),
  );
  let first = first.unwrap();
  let second = second.unwrap();
  assert_eq!(first.admission, second.admission);
  assert_ne!(first.disposition, second.disposition);
  let observed_identity = FactoryAdmissionIdentity {
    source_scope: observer_a.probe.source_scope,
    external_identity: observer_a.probe.external_identity,
  };
  assert_eq!(
    restarted.recover_factory_admission(&observed_identity).await.unwrap(),
    Some(first.admission.clone())
  );
  let only_one = restarted
    .list_factory_runs(
      ListFactoryRuns::new(
        Some(project_id),
        FactoryRunFilter {
          source: Some(key("installed-source.fixture")),
          ..Default::default()
        },
        None,
        20,
        FactoryRunListVisibility::all(),
      )
      .unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(only_one.total, 1);
  let mut replacement =
    admission_from_configuration(507, 607, "same-native-item", 42, &initial.configuration, &repository);
  replacement.probe.source_scope = observed_identity.source_scope.clone();
  replacement.probe.intent_digest = digest(98);
  assert!(
    restarted
      .admit_factory_work(management_mutation_with_request(
        replacement,
        "conflicting-source-reuse"
      ))
      .await
      .is_err()
  );
  assert_eq!(
    restarted.recover_factory_admission(&observed_identity).await.unwrap(),
    Some(first.admission)
  );

  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn action_backfill_plan_avoids_pairwise_comparisons_on_a_full_index() {
  const RUNS: i32 = 5_000;
  const ACTIONS_PER_RUN: i32 = 8;

  fn filtered_rows(node: &Value) -> u64 {
    // EXPLAIN reports each removal counter as an average per loop.
    let scan_filter = node["Rows Removed by Filter"].as_u64().unwrap_or_default();
    let join_filter = node["Rows Removed by Join Filter"].as_u64().unwrap_or_default();
    let loops = node["Actual Loops"].as_u64().unwrap_or_default();
    (scan_filter + join_filter) * loops
      + node["Plans"]
        .as_array()
        .into_iter()
        .flatten()
        .map(filtered_rows)
        .sum::<u64>()
  }

  let database = TestDatabase::migrated().await;
  let project = project_id(1);
  let repository = repository(project, repository_id(301));
  seed_projects(&database.pool, project, project_id(2)).await;
  seed_repository(&database.pool, &repository).await;
  seed_plan_rows(&database.pool, project, repository.id).await;

  sqlx::query(
    "WITH cloned AS (
       INSERT INTO factory_work_envelopes (
         id, project_id, factory_configuration_id, factory_configuration_version, source_kind,
         security_scope_digest, external_identity, repository_id, repository_version, exact_revision,
         intent_digest, envelope_digest, envelope, admitted_at)
       SELECT md5('action-plan-work-' || n)::uuid, project_id, factory_configuration_id,
         factory_configuration_version, source_kind, security_scope_digest, 'action-plan-work-' || n,
         repository_id, repository_version, exact_revision, intent_digest,
         sha256(convert_to('action-plan-work-' || n, 'UTF8')), envelope, to_timestamp(n)
       FROM factory_work_envelopes CROSS JOIN generate_series(2, $1) n WHERE id=$2
       RETURNING id, project_id, factory_configuration_id, factory_configuration_version, intent_digest, admitted_at
     )
     INSERT INTO factory_runs (id, project_id, work_envelope_id, factory_configuration_id,
       factory_configuration_version, state, version, subject_digest, flow_admission_limits, admitted_at, updated_at)
     SELECT id, project_id, id, factory_configuration_id, factory_configuration_version,
       'admitted', 1, intent_digest, '{}'::jsonb, admitted_at, admitted_at FROM cloned",
  )
  .bind(RUNS)
  .bind(work_id(601).as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_action_projections (run_id, source_version, observed_at_millis, format_revision,
       published_source_version, published_observed_at_millis, published_item_count)
     SELECT id,version,12,2,version,12,$1 FROM factory_runs",
  )
  .bind(i64::from(ACTIONS_PER_RUN))
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_action_items (run_id,node_attempt_id,description,format_revision)
     SELECT run_id,md5('action-plan-item-' || n)::uuid,'{}'::jsonb,2
     FROM factory_action_projections CROSS JOIN generate_series(1,$1) n",
  )
  .bind(ACTIONS_PER_RUN)
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query("ANALYZE factory_runs, factory_action_projections, factory_action_items")
    .execute(&database.pool)
    .await
    .unwrap();

  let statement = concat!(
    "EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF) ",
    include_str!("../src/factory/execution/factory_action_projection_work.sql")
  );
  let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(statement)
    .bind(9_i64)
    .bind(2_i16)
    .fetch_one(&database.pool)
    .await
    .unwrap();
  let root = &plan[0]["Plan"];
  assert_eq!(
    root["Actual Rows"].as_f64(),
    Some(0.0),
    "the fixture has no pending work"
  );
  let rejected = filtered_rows(root);
  assert!(
    rejected <= (i64::from(RUNS) * i64::from(ACTIONS_PER_RUN)) as u64,
    "the worker filtered out {rejected} rows for {RUNS} ready runs"
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn representative_factory_discovery_plans_use_only_justified_indexes() {
  let database = TestDatabase::migrated().await;
  let foreign_project_id = project_id(2);
  let project_id = project_id(1);
  seed_projects(&database.pool, project_id, foreign_project_id).await;
  let repository = repository(project_id, repository_id(301));
  seed_repository(&database.pool, &repository).await;
  seed_plan_rows(&database.pool, project_id, repository.id).await;
  sqlx::query("ANALYZE factory_configurations, factory_configuration_versions, factory_work_envelopes, factory_runs")
    .execute(&database.pool)
    .await
    .unwrap();
  let mut transaction = database.pool.begin().await.unwrap();
  transaction.execute("SET LOCAL enable_seqscan = off").await.unwrap();
  transaction.execute("SET LOCAL enable_bitmapscan = off").await.unwrap();

  let configuration_plan = explain(
    &mut transaction,
    "SELECT id FROM factory_configurations WHERE project_id = $1 \
     ORDER BY created_at DESC, id DESC LIMIT 10",
    project_id.as_uuid(),
  )
  .await;
  assert_plan_uses(&configuration_plan, "factory_configurations_discovery_idx");

  let run_plan = explain(
    &mut transaction,
    "SELECT id FROM factory_runs WHERE project_id = $1 \
     ORDER BY admitted_at DESC, id DESC LIMIT 10",
    project_id.as_uuid(),
  )
  .await;
  assert_plan_uses(&run_plan, "factory_runs_project_discovery_idx");

  let configuration_filter_plan = explain(
    &mut transaction,
    "SELECT id FROM factory_runs WHERE factory_configuration_id = $1 \
     ORDER BY admitted_at DESC, id DESC LIMIT 10",
    configuration_id(101).as_uuid(),
  )
  .await;
  assert_plan_uses(&configuration_filter_plan, "factory_runs_configuration_discovery_idx");

  let state_plan = explain_text(
    &mut transaction,
    "SELECT id FROM factory_runs WHERE state = $1 ORDER BY admitted_at DESC, id DESC LIMIT 10",
    "admitted",
  )
  .await;
  assert_plan_uses(&state_plan, "factory_runs_state_discovery_idx");

  let backfill = sqlx::query_scalar::<_, Json<Value>>(concat!(
    "EXPLAIN (FORMAT JSON, COSTS OFF) ",
    include_str!("../src/factory/execution/factory_action_projection_work.sql")
  ))
  .bind(9_i64)
  .bind(2_i16)
  .fetch_one(&mut *transaction)
  .await
  .unwrap();
  assert_plan_uses(&backfill.0, "factory_runs_active_action_backfill_idx");

  let source_plan = explain_text(
    &mut transaction,
    "SELECT id FROM factory_work_envelopes WHERE source_kind = $1 \
     ORDER BY admitted_at DESC, id DESC LIMIT 10",
    "manual",
  )
  .await;
  assert_plan_uses(&source_plan, "factory_work_envelopes_source_discovery_idx");

  for (statement, index) in [
    (
      "SELECT id FROM factory_node_attempts WHERE run_id = $1 ORDER BY id LIMIT 10",
      "factory_node_attempts_diagnostics_idx",
    ),
    (
      "SELECT id FROM factory_node_attempt_completions WHERE run_id = $1 ORDER BY id LIMIT 10",
      "factory_node_attempt_completions_diagnostics_idx",
    ),
  ] {
    let plan = explain(&mut transaction, statement, run_id(501).as_uuid()).await;
    assert_plan_uses(&plan, index);
  }

  // Every new diagnostic family must bound its scan to this Run and advance
  // in immutable identity order without sorting the entire retained history.
  for statement in [
    "SELECT id FROM factory_flow_runs WHERE factory_run_id=$1 ORDER BY id LIMIT 10",
    "SELECT id FROM factory_workflow_cycles WHERE factory_run_id=$1 ORDER BY id LIMIT 10",
    "SELECT id FROM factory_flow_build_executions WHERE run_id=$1 ORDER BY id LIMIT 10",
    "SELECT id FROM factory_run_budgets WHERE run_id=$1 ORDER BY id LIMIT 10",
    "SELECT id FROM factory_node_stops WHERE run_id=$1 ORDER BY id LIMIT 10",
    "SELECT id FROM factory_flow_records WHERE run_id=$1 AND discovery_facts ->> 'kind'='evidence' ORDER BY id LIMIT 10",
  ] {
    let plan = explain(&mut transaction, statement, run_id(501).as_uuid()).await;
    let rendered = plan.to_string();
    assert!(
      !rendered.contains("Sort") && rendered.contains("Index Cond") && rendered.contains("run_id ="),
      "diagnostic page must use a Run-scoped ordered scan: {statement}: {plan}"
    );
  }

  // An archival page must advance in identity order without sorting history.
  // Control proof lookup must constrain every proof field in its index scan.
  for statement in [
    "SELECT id FROM factory_run_claims WHERE run_id=$1 ORDER BY id LIMIT 10",
    "SELECT id FROM factory_audit_links WHERE run_id=$1 ORDER BY id LIMIT 10",
  ] {
    let plan = explain(&mut transaction, statement, run_id(501).as_uuid()).await;
    assert!(
      !plan.to_string().contains("Sort")
        && plan.to_string().contains("Index Cond")
        && plan.to_string().contains("run_id ="),
      "an archival page must use a Run-scoped ordered scan: {plan}"
    );
  }
  let proof_plan = explain(&mut transaction,
    "SELECT id FROM factory_audit_links WHERE run_id=$1 AND operation='factory.cancel' AND request_identity_digest=decode(repeat('01',32),'hex') AND recorded_at=to_timestamp(2) ORDER BY id LIMIT 1",
    run_id(501).as_uuid()).await;
  fn proof_is_indexed(plan: &Value) -> bool {
    match plan {
      Value::Object(fields) => {
        fields
          .get("Index Cond")
          .and_then(Value::as_str)
          .is_some_and(|condition| {
            ["run_id", "operation", "request_identity_digest", "recorded_at"]
              .iter()
              .all(|field| condition.contains(field))
          })
          || fields.values().any(proof_is_indexed)
      }
      Value::Array(items) => items.iter().any(proof_is_indexed),
      _ => false,
    }
  }
  assert!(
    proof_is_indexed(&proof_plan),
    "control proof lookup must not filter the entire archive: {proof_plan}"
  );

  transaction.rollback().await.unwrap();
  database.cleanup().await;
}

async fn assert_run_parity(
  memory: &InMemoryFactoryConfigurationStore,
  postgres: &PostgresStore,
  request: ListFactoryRuns,
) -> FactoryRunPage {
  let expected = memory.list_factory_runs(request.clone()).await.unwrap();
  let actual = postgres.list_factory_runs(request).await.unwrap();
  assert_eq!(actual, expected);
  actual
}

use support::factory_configuration::fixture;

fn admission_from_configuration(
  run: u128,
  work: u128,
  external: &str,
  admitted_at: i64,
  configuration: &FactoryConfiguration,
  repository: &PublishedRepository,
) -> AdmitFactoryWork {
  let external_identity = ExternalWorkIdentity::new(external).unwrap();
  let work = WorkEnvelope::new(
    work_id(work),
    configuration.reference().clone(),
    external_identity.clone(),
    ExactSubject::new(
      configuration.reference().project_id(),
      repository.id,
      ImmutableRevision::new(format!("revision-{run}")).unwrap(),
    ),
    WorkArtifacts::new(artifact(90), artifact(91), Vec::new()).unwrap(),
    WorkClassification::new(
      WorkPriority::new(20).unwrap(),
      RiskClass::Medium,
      FactoryMetadata::default(),
    ),
  )
  .unwrap();
  let run = FactoryRun::admitted(run_id(run), &work);
  let flow = octacity_server_factory::AdmittedFlow::from_configuration(configuration, &run).unwrap();
  AdmitFactoryWork {
    incoming: None,
    probe: FactoryAdmissionProbe {
      source_scope: FactoryWorkSourceScope {
        source: key("manual"),
        security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
      },
      external_identity,
      intent_digest: digest(u8::try_from(run.id().as_uuid().as_u128() % 255).unwrap()),
      idempotency_key: idempotency(&format!("admission-{}", run.id())),
    },
    repository_version: Some(repository.version),
    work,
    run,
    flow,
    admitted_at: time(admitted_at),
  }
}

fn repository(project_id: ProjectId, id: RepositoryId) -> PublishedRepository {
  let reference = SourceReference::new("refs/heads/main").unwrap();
  PublishedRepository {
    id,
    project_id,
    name: RepositoryName::new("source").unwrap(),
    version: RepositoryVersion::INITIAL,
    definition: RepositoryDefinition {
      vcs_integration_id: IntegrationId::generate(),
      repository_locator: RepositoryLocator::new("https://example.test/source.git").unwrap(),
      selection: RepositorySelectionPolicy {
        allowed_references: BTreeSet::from([reference.clone()]),
        default_reference: Some(reference),
        allow_exact_revision: true,
      },
    },
    published_at: time(1),
  }
}

async fn seed_projects(pool: &sqlx::PgPool, first: ProjectId, second: ProjectId) {
  sqlx::query(
    "INSERT INTO projects (id, parent_id, name, version, created_at, updated_at) \
     VALUES ($1, NULL, 'factory-one-' || $1::text, 1, to_timestamp(0), to_timestamp(0)), \
            ($2, NULL, 'factory-two-' || $2::text, 1, to_timestamp(0), to_timestamp(0))",
  )
  .bind(first.as_uuid())
  .bind(second.as_uuid())
  .execute(pool)
  .await
  .unwrap();
}

async fn seed_repository(pool: &sqlx::PgPool, repository: &PublishedRepository) {
  sqlx::query("INSERT INTO repositories (id, project_id, name, created_at) VALUES ($1, $2, $3, to_timestamp(0))")
    .bind(repository.id.as_uuid())
    .bind(repository.project_id.as_uuid())
    .bind(repository.name.as_str())
    .execute(pool)
    .await
    .unwrap();
  sqlx::query(
    "INSERT INTO repository_versions \
       (repository_id, version, vcs_integration_id, repository_locator, selection_policy, published_at) \
     VALUES ($1, 1, $2, $3, $4, to_timestamp(0))",
  )
  .bind(repository.id.as_uuid())
  .bind(repository.definition.vcs_integration_id.as_uuid())
  .bind(repository.definition.repository_locator.as_str())
  .bind(Json(&repository.definition.selection))
  .execute(pool)
  .await
  .unwrap();
}

async fn seed_plan_rows(pool: &sqlx::PgPool, project_id: ProjectId, repository_id: RepositoryId) {
  let mut transaction = pool.begin().await.unwrap();
  sqlx::query(
    "INSERT INTO factory_configurations (id, project_id, current_version, created_at, updated_at) \
     VALUES ($1, $2, 1, to_timestamp(1), to_timestamp(1))",
  )
  .bind(configuration_id(101).as_uuid())
  .bind(project_id.as_uuid())
  .execute(&mut *transaction)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_configuration_versions \
       (factory_configuration_id, version, definition_digest, definition, enabled, published_at) \
     VALUES ($1, 1, $2, '{}', true, to_timestamp(1))",
  )
  .bind(configuration_id(101).as_uuid())
  .bind(digest(20).as_bytes().as_slice())
  .execute(&mut *transaction)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_work_envelopes \
       (id, project_id, factory_configuration_id, factory_configuration_version, source_kind, \
        security_scope_digest, external_identity, repository_id, repository_version, exact_revision, \
        intent_digest, envelope_digest, envelope, admitted_at) \
     VALUES ($1, $2, $3, 1, 'manual', $4, 'plan-work', $5, 1, 'revision', $6, $7, $8, to_timestamp(2))",
  )
  .bind(work_id(601).as_uuid())
  .bind(project_id.as_uuid())
  .bind(configuration_id(101).as_uuid())
  .bind(digest(21).as_bytes().as_slice())
  .bind(repository_id.as_uuid())
  .bind(digest(22).as_bytes().as_slice())
  .bind(digest(23).as_bytes().as_slice())
  .bind(Json(serde_json::json!({"subject": {
    "project_id": project_id, "repository_id": repository_id, "base_revision": "revision"
  }})))
  .execute(&mut *transaction)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_runs \
       (id, project_id, work_envelope_id, factory_configuration_id, factory_configuration_version, state, \
        version, subject_digest, flow_admission_limits, admitted_at, updated_at) \
     VALUES ($1, $2, $3, $4, 1, 'admitted', 1, $5, '{}'::jsonb, to_timestamp(2), to_timestamp(2))",
  )
  .bind(run_id(501).as_uuid())
  .bind(project_id.as_uuid())
  .bind(work_id(601).as_uuid())
  .bind(configuration_id(101).as_uuid())
  .bind(digest(24).as_bytes().as_slice())
  .execute(&mut *transaction)
  .await
  .unwrap();
  transaction.commit().await.unwrap();
}

async fn explain(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  statement: &'static str,
  parameter: uuid::Uuid,
) -> Value {
  let statement = format!("EXPLAIN (FORMAT JSON, COSTS OFF) {statement}");
  sqlx::query_scalar::<_, Json<Value>>(sqlx::AssertSqlSafe(statement))
    .bind(parameter)
    .fetch_one(&mut **transaction)
    .await
    .unwrap()
    .0
}

async fn explain_text(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  statement: &'static str,
  parameter: &'static str,
) -> Value {
  let statement = format!("EXPLAIN (FORMAT JSON, COSTS OFF) {statement}");
  sqlx::query_scalar::<_, Json<Value>>(sqlx::AssertSqlSafe(statement))
    .bind(parameter)
    .fetch_one(&mut **transaction)
    .await
    .unwrap()
    .0
}

fn assert_plan_uses(plan: &Value, index: &str) {
  assert!(
    plan.to_string().contains(index),
    "expected query plan to use {index}: {plan}"
  );
}

fn configuration_ids_from(
  items: &[octacity_server_store::CurrentFactoryConfigurationSummary],
) -> Vec<FactoryConfigurationId> {
  items.iter().map(|item| item.id).collect()
}

fn run_ids(page: &FactoryRunPage) -> Vec<FactoryRunId> {
  page.items.iter().map(|item| item.id).collect()
}

fn key(value: &str) -> FactoryKey {
  FactoryKey::new(value).unwrap()
}

fn digest(value: u8) -> FactoryDigest {
  FactoryDigest::from_bytes([value; 32])
}

fn artifact(value: u8) -> FactoryArtifactReference {
  FactoryArtifactReference::new(ArtifactId::generate(), digest(value), 1).unwrap()
}

fn time(value: i64) -> Timestamp {
  Timestamp::from_unix_millis(value).unwrap()
}

fn idempotency(value: &str) -> IdempotencyKey {
  IdempotencyKey::new(value).unwrap()
}

fn project_id(value: u128) -> ProjectId {
  ProjectId::from_uuid(uuid::Uuid::from_u128(value)).unwrap()
}

fn repository_id(value: u128) -> RepositoryId {
  RepositoryId::from_uuid(uuid::Uuid::from_u128(value)).unwrap()
}

fn configuration_id(value: u128) -> FactoryConfigurationId {
  FactoryConfigurationId::from_uuid(uuid::Uuid::from_u128(value)).unwrap()
}

fn run_id(value: u128) -> FactoryRunId {
  FactoryRunId::from_uuid(uuid::Uuid::from_u128(value)).unwrap()
}

fn work_id(value: u128) -> WorkEnvelopeId {
  WorkEnvelopeId::from_uuid(uuid::Uuid::from_u128(value)).unwrap()
}

mod run_contract {
  use octacity_server_factory::{
    BudgetUsage, FactoryClaim, FactoryClaimFence, FactoryLifecycleProgress, FactoryRunState, FactoryRunVersion,
    FlowInterpreter,
  };
  use octacity_server_store::{
    AuditActorKind, ClaimFactoryOutbox, ClaimFactoryRun, ClaimFactoryRuns, CommitFactoryRunTransition,
    FactoryAuditFact, FactoryBudgetRecord, FactoryLifecycleCheckpoint, FactoryOutboxRecord, FactoryOutboxSettlement,
    FactoryRunClaimRecord, FactoryRunDiagnosticKind, FactoryRunDiagnosticRecord, FactoryRunHistoryAppend,
    FactoryRunStore as _, ListFactoryRunDiagnostics, MutationDisposition, SettleFactoryOutbox, StoreError,
    testing::management_mutation_with_request,
  };

  use super::*;

  fn pool_policy() -> octacity_server_factory::PhasePoolPolicy {
    octacity_server_factory::PhasePoolPolicy {
      phase: key("development.v1"),
      order: vec![
        octacity_server_factory::PhasePoolOrder::Severity,
        octacity_server_factory::PhasePoolOrder::ProjectPriority,
        octacity_server_factory::PhasePoolOrder::Age,
      ],
      max_wip: 1,
      max_project_wip: 1,
      budget: BudgetLimit::new(10, 1_000, 1_000, 1_000, 1_000).unwrap(),
    }
  }

  fn pool_settings(severity: octacity_server_factory::FindingSeverity) -> octacity_server_factory::FlowPoolSettings {
    octacity_server_factory::FlowPoolSettings {
      policy: pool_policy(),
      project_priority: 10,
      capabilities: Default::default(),
      selection: octacity_server_factory::FlowDataMapping::new(octacity_server_factory::FlowValueMapping::Constant {
        value: serde_json::json!({"severity": severity, "dependencies": []}),
      })
      .unwrap(),
    }
  }

  fn pool_request(byte: u8) -> octacity_server_store::SelectPhasePool {
    octacity_server_store::SelectPhasePool {
      policy_digest: pool_policy().digest(),
      request_id: digest(byte),
      owner: key(&format!("pool.worker.{byte}")),
      observed_at: time(100),
      expires_at: time(200),
      capabilities: BTreeSet::new(),
      limit: 1,
    }
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_ready_management_does_not_wait_for_worker_run_locks() {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{
      FactoryPhasePoolStore as _, ListPhaseReadyEntries, testing::phase_pool_contract_input,
    };
    let setup = Setup::new().await;
    let admission = setup
      .pool_run(
        24,
        pool_settings(FindingSeverity::High),
        BudgetLimit::new(1, 1, 1, 1, 1).unwrap(),
      )
      .await;
    let run = admission.run.id();
    let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
    setup
      .postgres
      .publish_phase_ready(
        pool_policy(),
        phase_pool_contract_input(&snapshot, FindingSeverity::High),
      )
      .await
      .unwrap();
    let mut worker = setup.database.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE")
      .bind(run.as_uuid())
      .fetch_one(&mut *worker)
      .await
      .unwrap();
    let result = tokio::time::timeout(
      std::time::Duration::from_secs(1),
      setup.postgres.list_phase_ready_entries(
        ListPhaseReadyEntries::new(None, pool_policy().digest(), None, 10, FactoryRunListVisibility::all()).unwrap(),
      ),
    )
    .await;
    worker.rollback().await.unwrap();
    let page = result
      .expect("management discovery must not wait for a worker lock")
      .unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].input.run_id, run);
    setup.database.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_ready_management_applies_visibility_before_order_count_and_composite_cursor() {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{
      FactoryPhasePoolStore as _, ListPhaseReadyEntries, testing::phase_pool_contract_input,
    };
    let setup = Setup::new().await;
    let reservation = BudgetLimit::new(1, 1, 1, 1, 1).unwrap();
    let high = setup
      .pool_run(21, pool_settings(FindingSeverity::High), reservation)
      .await;
    let medium = setup
      .pool_run(22, pool_settings(FindingSeverity::Medium), reservation)
      .await;
    let hidden = setup
      .pool_run(23, pool_settings(FindingSeverity::Critical), reservation)
      .await;
    for (run, severity) in [
      (medium.run.id(), FindingSeverity::Medium),
      (hidden.run.id(), FindingSeverity::Critical),
      (high.run.id(), FindingSeverity::High),
    ] {
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
      setup
        .postgres
        .publish_phase_ready(pool_policy(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
    }
    let visibility = FactoryRunListVisibility::restricted([high.run.id(), medium.run.id()]).unwrap();
    let request =
      |after| ListPhaseReadyEntries::new(None, pool_policy().digest(), after, 1, visibility.clone()).unwrap();
    let first = setup.postgres.list_phase_ready_entries(request(None)).await.unwrap();
    assert_eq!(first.total, 2);
    assert_eq!(first.items.len(), 1);
    assert_eq!(first.items[0].input.run_id, high.run.id());
    let cursor = first.next_cursor.unwrap();
    assert_eq!(
      cursor
        .to_string()
        .parse::<octacity_server_store::PhaseReadyPagePosition>()
        .unwrap(),
      cursor
    );
    // A new entry sorts ahead of the cursor and cannot duplicate the first page.
    let inserted = setup
      .pool_run(24, pool_settings(FindingSeverity::Critical), reservation)
      .await;
    let snapshot =
      octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, inserted.run.id()).await;
    setup
      .postgres
      .publish_phase_ready(
        pool_policy(),
        phase_pool_contract_input(&snapshot, FindingSeverity::Critical),
      )
      .await
      .unwrap();
    let second = PostgresStore::new(setup.database.pool.clone())
      .list_phase_ready_entries(request(Some(cursor)))
      .await
      .unwrap();
    assert_eq!(second.total, 2);
    assert_eq!(second.items.len(), 1);
    assert_eq!(second.items[0].input.run_id, medium.run.id());
    assert!(second.next_cursor.is_none());
    let none = setup
      .postgres
      .list_phase_ready_entries(
        ListPhaseReadyEntries::new(None, digest(254), None, 1, FactoryRunListVisibility::none()).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(none.total, 0);
    assert!(none.items.is_empty());
    assert!(none.next_cursor.is_none());
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_concurrent_admission_and_capacity_contention_preserve_the_total_order() {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::phase_pool_contract_input};
    let setup = Setup::new().await;
    let reservation = BudgetLimit::new(1, 1, 1, 1, 1).unwrap();
    let (first, second) = tokio::join!(
      setup.pool_run(1, pool_settings(FindingSeverity::Medium), reservation),
      setup.pool_run(2, pool_settings(FindingSeverity::Medium), reservation),
    );
    for run in [second.run.id(), first.run.id()] {
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
      let input = phase_pool_contract_input(&snapshot, FindingSeverity::Medium);
      setup.postgres.publish_phase_ready(pool_policy(), input).await.unwrap();
    }
    let entries = setup
      .postgres
      .phase_ready_entries(pool_policy().digest(), None, 100)
      .await
      .unwrap();
    assert_eq!(
      entries.iter().map(|entry| entry.input.run_id).collect::<Vec<_>>(),
      [first.run.id(), second.run.id()]
    );
    let (one, two) = tokio::join!(
      setup.postgres.select_phase_ready(pool_request(110)),
      setup.postgres.select_phase_ready(pool_request(111))
    );
    let selected = [one.unwrap(), two.unwrap()].concat();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].entry.input.run_id, first.run.id());
    let restarted = PostgresStore::new(
      sqlx::PgPool::connect_with((*setup.database.pool.connect_options()).clone())
        .await
        .unwrap(),
    );
    let selected_request = if selected[0].request_id == digest(110) {
      pool_request(110)
    } else {
      pool_request(111)
    };
    assert_eq!(restarted.select_phase_ready(selected_request).await.unwrap(), selected);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM factory_phase_pool_selections")
      .fetch_one(&setup.database.pool)
      .await
      .unwrap();
    assert_eq!(count, 1);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_skips_the_lock_and_history_of_an_unrelated_run_with_an_active_handoff() {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::phase_pool_contract_input};

    let setup = Setup::new().await;
    let budget = BudgetLimit::new(1, 1, 1, 1, 1).unwrap();
    let guarded = setup
      .pool_run(1, pool_settings(FindingSeverity::High), budget)
      .await
      .run
      .id();
    let eligible = setup
      .pool_run(2, pool_settings(FindingSeverity::Low), budget)
      .await
      .run
      .id();
    for (run, severity) in [(guarded, FindingSeverity::High), (eligible, FindingSeverity::Low)] {
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
      setup
        .postgres
        .publish_phase_ready(pool_policy(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
    }
    sqlx::query(
      "INSERT INTO factory_review_update_handoffs (run_id,handoff_id,expires_at) \
       VALUES ($1,$2,clock_timestamp() + INTERVAL '1 minute')",
    )
    .bind(guarded.as_uuid())
    .bind(digest(9).as_bytes().as_slice())
    .execute(&setup.database.pool)
    .await
    .unwrap();
    sqlx::query("UPDATE factory_run_budgets SET usage=JSONB_BUILD_OBJECT('attempts','invalid') WHERE run_id=$1")
      .bind(guarded.as_uuid())
      .execute(&setup.database.pool)
      .await
      .unwrap();

    let mut sender = setup.database.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE")
      .bind(guarded.as_uuid())
      .fetch_one(&mut *sender)
      .await
      .unwrap();
    let selected = tokio::time::timeout(
      std::time::Duration::from_secs(2),
      setup.postgres.select_phase_ready(pool_request(112)),
    )
    .await;
    sender.rollback().await.unwrap();
    let selected = selected
      .expect("independent work must progress while the sender holds the Run lock")
      .unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].entry.input.run_id, eligible);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_skips_a_handoff_committed_during_selection() {
    check_phase_pool_handoff_change_during_selection(false).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_defers_its_policy_when_a_handoff_ends_during_selection() {
    check_phase_pool_handoff_change_during_selection(true).await;
  }

  async fn check_phase_pool_handoff_change_during_selection(handoff_ends: bool) {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::phase_pool_contract_input};
    use std::time::Duration;

    let setup = Setup::new().await;
    let mut runs = Vec::new();
    for (index, severity) in [FindingSeverity::High, FindingSeverity::Low].into_iter().enumerate() {
      let run = setup
        .pool_run(index, pool_settings(severity), BudgetLimit::new(1, 1, 1, 1, 1).unwrap())
        .await
        .run
        .id();
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
      setup
        .postgres
        .publish_phase_ready(pool_policy(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
      runs.push(run);
    }
    let [guarded, eligible]: [_; 2] = runs.try_into().unwrap();
    let install_handoff = || async {
      sqlx::query(
        "INSERT INTO factory_review_update_handoffs (run_id,handoff_id,expires_at) \
         VALUES ($1,$2,clock_timestamp() + INTERVAL '1 minute')",
      )
      .bind(guarded.as_uuid())
      .bind(digest(9).as_bytes().as_slice())
      .execute(&setup.database.pool)
      .await
      .unwrap();
    };
    if handoff_ends {
      install_handoff().await;
    }

    // Pause the selector's first handoff read with its snapshot already taken.
    // The writer uses the real table through the normal search path.
    const READ_GATE: i64 = 48071;
    sqlx::raw_sql(
      "CREATE SCHEMA phase_race;
       CREATE VIEW phase_race.factory_review_update_handoffs AS
       WITH observed AS MATERIALIZED (
         SELECT run_id, expires_at FROM public.factory_review_update_handoffs
         UNION ALL SELECT NULL::uuid, NULL::timestamptz FROM pg_advisory_xact_lock(48071)
       ) SELECT * FROM observed WHERE run_id IS NOT NULL;",
    )
    .execute(&setup.database.pool)
    .await
    .unwrap();
    let pool = sqlx::PgPool::connect_with(
      (*setup.database.pool.connect_options())
        .clone()
        .options([("search_path", "phase_race,public")]),
    )
    .await
    .unwrap();
    let mut gate = setup.database.pool.begin().await.unwrap();
    let gate_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
      .fetch_one(&mut *gate)
      .await
      .unwrap();
    sqlx::query("SELECT pg_advisory_xact_lock($1)")
      .bind(READ_GATE)
      .execute(&mut *gate)
      .await
      .unwrap();
    let selector = PostgresStore::new(pool.clone());
    let selection = tokio::spawn(async move { selector.select_phase_ready(pool_request(115)).await });
    setup.database.wait_for_blocked_backend(gate_pid).await;

    if handoff_ends {
      sqlx::query("DELETE FROM factory_review_update_handoffs WHERE run_id=$1")
        .bind(guarded.as_uuid())
        .execute(&setup.database.pool)
        .await
        .unwrap();
    } else {
      install_handoff().await;
    }
    let mut sender = setup.database.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE")
      .bind(guarded.as_uuid())
      .fetch_one(&mut *sender)
      .await
      .unwrap();
    gate.commit().await.unwrap();

    let result = tokio::time::timeout(Duration::from_secs(3), selection).await;
    sender.rollback().await.unwrap();
    let selection = result
      .expect("the concurrent handoff must not delay independent work")
      .unwrap();
    if handoff_ends {
      assert!(
        matches!(selection, Err(StoreError::CapacityUnavailable)),
        "a changed handoff must defer only this policy: {selection:?}"
      );
      let replay = setup.postgres.select_phase_ready(pool_request(115)).await.unwrap();
      assert_eq!(replay[0].entry.input.run_id, guarded);
    } else {
      let selected = selection.unwrap();
      assert_eq!(selected.len(), 1);
      assert_eq!(selected[0].entry.input.run_id, eligible);
    }
    pool.close().await;
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_reconsiders_the_first_page_when_a_handoff_ends() {
    use octacity_server_factory::{FindingSeverity, MAX_PHASE_POOL_BATCH};
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::phase_pool_contract_input};

    let batch = usize::from(MAX_PHASE_POOL_BATCH);
    let setup = Setup::with_capacity(u32::from(MAX_PHASE_POOL_BATCH) + 1).await;
    let budget = BudgetLimit::new(1, 1, 1, 1, 1).unwrap();
    let mut runs = Vec::new();
    for index in 0..=batch {
      let severity = if index == batch {
        FindingSeverity::Low
      } else {
        FindingSeverity::High
      };
      let mut settings = pool_settings(severity);
      if (1..batch).contains(&index) {
        settings
          .capabilities
          .insert(ImmutableReference::new(key("missing.tool"), key("v1"), digest(90)));
      }
      let run = setup.pool_run(index, settings, budget).await.run.id();
      runs.push(run);
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
      setup
        .postgres
        .publish_phase_ready(pool_policy(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
    }
    sqlx::query(
      "INSERT INTO factory_review_update_handoffs (run_id,handoff_id,expires_at) \
       VALUES ($1,$2,clock_timestamp() + INTERVAL '1 minute')",
    )
    .bind(runs[0].as_uuid())
    .bind(digest(9).as_bytes().as_slice())
    .execute(&setup.database.pool)
    .await
    .unwrap();
    assert!(
      setup
        .postgres
        .select_phase_ready(pool_request(113))
        .await
        .unwrap()
        .is_empty()
    );

    sqlx::query("DELETE FROM factory_review_update_handoffs WHERE run_id=$1")
      .bind(runs[0].as_uuid())
      .execute(&setup.database.pool)
      .await
      .unwrap();
    let restarted = PostgresStore::new(setup.database.pool.clone());
    let selected = restarted.select_phase_ready(pool_request(114)).await.unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].entry.input.run_id, runs[0]);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_discards_stale_version_and_candidate_inputs_before_claiming() {
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::phase_pool_contract_input};
    let setup = Setup::new().await;
    let admission = setup
      .pool_run(
        0,
        pool_settings(octacity_server_factory::FindingSeverity::High),
        BudgetLimit::new(1, 1, 1, 1, 1).unwrap(),
      )
      .await;
    let snapshot =
      octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, admission.run.id()).await;
    let input = phase_pool_contract_input(&snapshot, octacity_server_factory::FindingSeverity::High);
    let entry = setup
      .postgres
      .publish_phase_ready(pool_policy(), input.clone())
      .await
      .unwrap();
    let mut changed = input.clone();
    changed.project_priority += 1;
    assert!(matches!(
      setup.postgres.publish_phase_ready(pool_policy(), changed).await,
      Err(StoreError::InvalidInput { .. })
    ));
    let claim = claim(&snapshot.run, "stale-pool.worker", 20, 10, 100);
    setup.postgres.claim_factory_run(claim.clone()).await.unwrap();
    let change = octacity_server_store::testing::factory_flow_contract_transition(&snapshot, &claim.record, 20);
    setup.postgres.commit_factory_run_transition(change).await.unwrap();
    assert!(setup.postgres.publish_phase_ready(pool_policy(), input).await.is_err());
    assert!(
      setup
        .postgres
        .phase_ready_entries(pool_policy().digest(), None, 100)
        .await
        .unwrap()
        .is_empty()
    );
    assert!(
      setup
        .postgres
        .select_phase_ready(pool_request(120))
        .await
        .unwrap()
        .is_empty()
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM factory_phase_pool_selections WHERE entry_id = $1")
      .bind(entry.id.as_bytes().as_slice())
      .fetch_one(&setup.database.pool)
      .await
      .unwrap();
    assert_eq!(count, 0);
    setup.cleanup().await;
  }

  async fn phase_pool_runs(
    setup: &Setup,
    count: usize,
    scenario: octacity_server_store::testing::FactoryPhasePoolContractScenario,
  ) -> Vec<FactoryRunId> {
    let mut runs = vec![setup.admission.run.id(); count];
    let mut dependency = None;
    for index in std::iter::once(count - 1).chain(0..count - 1) {
      let (settings, reservation) = scenario.settings(index, dependency.as_ref());
      let admission = setup.pool_run(index, settings, reservation).await;
      runs[index] = admission.run.id();
      if index == count - 1 {
        let snapshot = setup.postgres.factory_run_snapshot(runs[index]).await.unwrap();
        dependency = Some(octacity_server_store::PhasePoolDependency {
          run_id: runs[index],
          work_id: snapshot.work.id(),
          work_digest: octacity_server_store::phase_pool_work_digest(&snapshot),
          terminal: key("accepted"),
        });
      }
    }
    runs
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_rechecks_priority_after_capability_or_lease_changes() {
    for lease_blocked in [false, true] {
      let setup = Setup::with_capacity(101).await;
      let runs = phase_pool_runs(
        &setup,
        101,
        octacity_server_store::testing::FactoryPhasePoolContractScenario::ScanInvalidation { lease_blocked },
      )
      .await;
      let restarted = PostgresStore::new(setup.database.pool.clone());
      octacity_server_store::testing::verify_factory_phase_pool_scan_invalidation(
        &setup.postgres,
        &restarted,
        &runs,
        lease_blocked,
      )
      .await;
      setup.cleanup().await;
    }
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_progress_survives_restart_after_a_blocked_window() {
    let setup = Setup::with_capacity(101).await;
    let runs = phase_pool_runs(
      &setup,
      101,
      octacity_server_store::testing::FactoryPhasePoolContractScenario::Progress,
    )
    .await;
    let restarted = PostgresStore::new(setup.database.pool.clone());
    octacity_server_store::testing::verify_factory_phase_pool_progress(&setup.postgres, &restarted, &runs).await;
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_reconsiders_the_first_page_when_an_undispatched_profile_expires() {
    check_phase_pool_profile_expiry(ProfileAdmission::Undispatched).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_keeps_a_committed_attempt_after_its_profile_deadline() {
    check_phase_pool_profile_expiry(ProfileAdmission::BeforeDeadline).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_rejects_an_attempt_blocked_past_its_profile_deadline() {
    check_phase_pool_profile_expiry(ProfileAdmission::BlockedPastDeadline).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_rolls_back_an_attempt_whose_budget_write_waits_past_its_deadline() {
    check_phase_pool_profile_expiry(ProfileAdmission::BudgetWriteBlockedPastDeadline).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_counts_and_recovers_a_receipt_written_by_an_older_worker() {
    check_phase_pool_profile_expiry(ProfileAdmission::LegacyReceipt).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_counts_an_older_workers_attempt_until_that_run_finishes() {
    check_phase_pool_profile_expiry(ProfileAdmission::LegacyDispatch).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_rejects_an_older_workers_commit_after_the_profile_deadline() {
    check_phase_pool_profile_expiry(ProfileAdmission::LegacyLateCommit).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_rejects_an_older_workers_commit_after_the_profile_retry_deadline() {
    check_phase_pool_profile_expiry(ProfileAdmission::LegacyRetry {
      pooled: true,
      late: true,
    })
    .await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_late_profile_retry_with_nul_is_rejected_by_its_deadline_without_a_phase_pool() {
    check_phase_pool_profile_expiry(ProfileAdmission::LegacyRetry {
      pooled: false,
      late: true,
    })
    .await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_timely_profile_retry_preserves_nul_input_and_call_diagnostics_without_a_phase_pool() {
    check_phase_pool_profile_expiry(ProfileAdmission::LegacyRetry {
      pooled: false,
      late: false,
    })
    .await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_checks_expiry_when_dispatch_rolls_back_after_the_expiry_sweep() {
    check_phase_pool_profile_expiry(ProfileAdmission::RollbackDuringExpiry).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_counts_a_live_reservation_without_reading_its_journal() {
    check_full_pool_without_journal_reads(pool_policy()).await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_skips_candidate_journals_when_a_required_resource_is_exhausted() {
    for budget in [BudgetLimit::new(1, 10, 10, 10, 10), BudgetLimit::new(10, 1, 10, 10, 10)] {
      check_full_pool_without_journal_reads(octacity_server_factory::PhasePoolPolicy {
        budget: budget.unwrap(),
        max_wip: 2,
        max_project_wip: 2,
        ..pool_policy()
      })
      .await;
    }
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_run_version_update_does_not_read_prior_attempts() {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::*};

    let setup = Setup::new().await;
    let limits = BudgetLimit::new(1, 1, 1, 1, 1).unwrap();
    let severity = FindingSeverity::High;
    let run = setup.pool_run(0, pool_settings(severity), limits).await.run;
    let snapshot = freeze_phase_pool_contract_input(&setup.postgres, run.id()).await;
    setup
      .postgres
      .publish_phase_ready(pool_policy(), phase_pool_contract_input(&snapshot, severity))
      .await
      .unwrap();
    let selected = setup.postgres.select_phase_ready(pool_request(85)).await.unwrap();
    assert_eq!(selected.len(), 1);

    let other = setup.pool_run(1, pool_settings(severity), limits).await.run;
    let snapshot = freeze_phase_pool_contract_input(&setup.postgres, other.id()).await;
    setup
      .postgres
      .publish_phase_ready(pool_policy(), phase_pool_contract_input(&snapshot, severity))
      .await
      .unwrap();

    let mut journal = setup.database.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE factory_node_attempts IN ACCESS EXCLUSIVE MODE")
      .execute(&mut *journal)
      .await
      .unwrap();
    let mut worker = setup.database.pool.begin().await.unwrap();
    sqlx::query("SET LOCAL lock_timeout = '500ms'")
      .execute(&mut *worker)
      .await
      .unwrap();
    // The old binary also advances the Run directly. No attempt, stop,
    // completion or cycle changed during this version update.
    let outcome = sqlx::query("UPDATE factory_runs SET version = version + 1 WHERE id = $1")
      .bind(run.id().as_uuid())
      .execute(&mut *worker)
      .await;
    if outcome.is_ok() {
      worker.commit().await.unwrap();
    } else {
      worker.rollback().await.unwrap();
    }
    journal.rollback().await.unwrap();
    assert_eq!(
      outcome
        .expect("reconciling a Run must not read its attempt journal")
        .rows_affected(),
      1
    );
    assert_eq!(
      setup.postgres.select_phase_ready(pool_request(85)).await.unwrap(),
      selected
    );
    assert!(
      setup
        .postgres
        .select_phase_ready(pool_request(86))
        .await
        .unwrap()
        .is_empty()
    );
    setup.cleanup().await;
  }

  async fn check_full_pool_without_journal_reads(policy: octacity_server_factory::PhasePoolPolicy) {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::*};
    use std::time::Duration;

    let setup = Setup::new().await;
    let reservation = BudgetLimit::new(1, 1, 1, 1, 1).unwrap();
    let severity = FindingSeverity::High;
    let settings = || octacity_server_factory::FlowPoolSettings {
      policy: policy.clone(),
      ..pool_settings(severity)
    };
    let request = |byte| octacity_server_store::SelectPhasePool {
      policy_digest: policy.digest(),
      ..pool_request(byte)
    };
    let run = setup.pool_run(0, settings(), reservation).await.run;
    let snapshot = freeze_phase_pool_contract_input(&setup.postgres, run.id()).await;
    setup
      .postgres
      .publish_phase_ready(policy.clone(), phase_pool_contract_input(&snapshot, severity))
      .await
      .unwrap();
    let selected = setup.postgres.select_phase_ready(request(85)).await.unwrap();
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].entry.input.run_id, run.id());

    let other = setup.pool_run(1, settings(), reservation).await.run;
    let snapshot = freeze_phase_pool_contract_input(&setup.postgres, other.id()).await;
    setup
      .postgres
      .publish_phase_ready(policy.clone(), phase_pool_contract_input(&snapshot, severity))
      .await
      .unwrap();
    let mut journal_writer = setup.database.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE factory_run_budgets IN ACCESS EXCLUSIVE MODE")
      .execute(&mut *journal_writer)
      .await
      .unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), setup.postgres.select_phase_ready(request(86))).await;
    journal_writer.rollback().await.unwrap();
    assert!(
      result
        .expect("a full pool must finish without reading either Run's journal")
        .unwrap()
        .is_empty()
    );

    assert!(setup.postgres.select_phase_ready(request(86)).await.unwrap().is_empty());
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_capacity_plan_reads_only_the_runs_referenced_by_reservations() {
    const RUNS: i32 = 8_000;
    const ACTIVE: i32 = 900;
    let database = TestDatabase::empty().await;
    let mut transaction = database.pool.begin().await.unwrap();
    // Keep only the columns and indexes used by the production query. This
    // scales the plan fixture independently of immutable Run documents.
    sqlx::raw_sql(
      "CREATE TEMP TABLE factory_runs (id UUID PRIMARY KEY, visible BOOLEAN NOT NULL, state TEXT NOT NULL);
       CREATE TEMP TABLE factory_phase_pool_selections (entry_id BYTEA PRIMARY KEY, selection JSONB NOT NULL);
       CREATE TEMP TABLE factory_phase_pool_active_reservations (
         entry_id BYTEA PRIMARY KEY, policy_id BYTEA NOT NULL, run_id UUID NOT NULL,
         dispatched BOOLEAN NOT NULL DEFAULT FALSE, profile_deadline_millis BIGINT);
       CREATE INDEX ON factory_phase_pool_active_reservations (policy_id, entry_id);",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_runs SELECT md5(n::text)::uuid, true, CASE WHEN n <= $1 THEN 'running' ELSE 'completed' END
       FROM generate_series(1, $2) n",
    )
    .bind(ACTIVE)
    .bind(RUNS)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "WITH receipts AS (
         INSERT INTO factory_phase_pool_selections SELECT sha256(int4send(n)), jsonb_build_object('sequence', n)
         FROM generate_series(1, $1) n RETURNING entry_id, selection
       )
       INSERT INTO factory_phase_pool_active_reservations (entry_id,policy_id,run_id)
       SELECT entry_id, $2, md5(selection->>'sequence')::uuid FROM receipts WHERE (selection->>'sequence')::int <= $3",
    )
    .bind(RUNS)
    .bind(digest(85).as_bytes().as_slice())
    .bind(ACTIVE)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::raw_sql(
      "ANALYZE factory_runs; ANALYZE factory_phase_pool_selections; ANALYZE factory_phase_pool_active_reservations",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(concat!(
      "EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF) ",
      include_str!("../src/factory/execution/factory_run/active_phase_reservations.sql")
    ))
    .bind(digest(85).as_bytes().as_slice())
    .bind(i64::from(octacity_server_factory::MAX_PHASE_POOL_WIP) + 1)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    transaction.rollback().await.unwrap();
    database.cleanup().await;
    let plan = &plan[0]["Plan"];
    assert_eq!(plan["Actual Rows"].as_f64(), Some(f64::from(ACTIVE)));
    let visited = phase_pool_plan_rows(plan, &["factory_runs"]);
    assert!(
      visited <= f64::from(ACTIVE * 2),
      "capacity visited {visited} Run rows: {plan}"
    );
  }

  fn phase_pool_plan_rows(plan: &Value, relations: &[&str]) -> f64 {
    let loops = plan["Actual Loops"].as_f64().unwrap_or_default();
    let rows = if plan["Relation Name"]
      .as_str()
      .is_some_and(|relation| relations.contains(&relation))
    {
      plan["Actual Rows"].as_f64().unwrap_or_default()
    } else {
      0.0
    };
    loops
      * (rows
        + plan["Rows Removed by Filter"].as_f64().unwrap_or_default()
        + plan["Rows Removed by Join Filter"].as_f64().unwrap_or_default())
      + plan["Plans"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|child| phase_pool_plan_rows(child, relations))
        .sum::<f64>()
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_upgrade_matches_attempts_without_rescanning_retry_history() {
    const HISTORY: i32 = 800;
    const ARCHIVED: i32 = 25_000;
    let database = TestDatabase::migrated().await;
    let mut transaction = database.pool.begin().await.unwrap();
    // Keep the production indexes without creating unrelated Work and claim fixtures.
    sqlx::raw_sql(
      "CREATE TEMP TABLE factory_runs (id uuid PRIMARY KEY, visible boolean, state text);
       CREATE TEMP TABLE factory_workflow_cycles (LIKE public.factory_workflow_cycles INCLUDING INDEXES);
       CREATE TEMP TABLE factory_flow_inputs (LIKE public.factory_flow_inputs INCLUDING INDEXES);
       CREATE TEMP TABLE factory_node_attempts (LIKE public.factory_node_attempts INCLUDING INDEXES);
       CREATE TEMP TABLE factory_node_attempt_completions (LIKE public.factory_node_attempt_completions INCLUDING INDEXES);
       CREATE TEMP TABLE factory_node_stops (LIKE public.factory_node_stops INCLUDING INDEXES);
       CREATE TEMP TABLE factory_phase_pool_selections (LIKE public.factory_phase_pool_selections INCLUDING INDEXES);
       ALTER TABLE factory_phase_pool_selections ADD COLUMN dispatch_started boolean, ADD COLUMN profile_deadline_millis bigint;
       CREATE TEMP TABLE factory_phase_pool_active_reservations (LIKE public.factory_phase_pool_active_reservations INCLUDING INDEXES);",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "CREATE TEMP TABLE backfill_history AS
       SELECT n, $3::uuid AS run_id, $4::uuid AS flow_id, $5::uuid AS cycle_id, FALSE AS archived,
              gen_random_uuid() AS attempt_id, sha256(int4send(n)) AS input_digest
       FROM generate_series(1, $1) n
       UNION ALL
       SELECT n, gen_random_uuid(), gen_random_uuid(), gen_random_uuid(), TRUE,
              gen_random_uuid(), sha256(int4send(n))
       FROM generate_series($1 + 1, $1 + $2) n",
    )
    .bind(HISTORY)
    .bind(ARCHIVED)
    .bind(uuid::Uuid::new_v4())
    .bind(uuid::Uuid::new_v4())
    .bind(uuid::Uuid::new_v4())
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_runs
       SELECT DISTINCT run_id, TRUE, CASE WHEN archived THEN 'completed' ELSE 'running' END FROM backfill_history",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "WITH selected AS (
         INSERT INTO factory_phase_pool_selections
           (entry_id,pass_id,policy_id,run_id,flow_run_id,cycle_id,node_key,generation,claim_id,selection)
         SELECT input_digest, '', '', run_id, flow_id, cycle_id, 'work', n, '',
                jsonb_build_object('entry',jsonb_build_object('input',jsonb_build_object('phase_input_digest',encode(input_digest,'hex'))))
         FROM backfill_history
       ), frozen AS (
         INSERT INTO factory_flow_inputs (run_id,id,flow_run_id,cycle_id,generation,schema_reference,document)
         SELECT run_id,input_digest,flow_id,cycle_id,n,'{}','{}' FROM backfill_history
       ), attempts AS (
         INSERT INTO factory_node_attempts
           (id,run_id,flow_run_id,workflow_cycle_id,node_key,attempt_number,node_kind,input_digest,node_attempt,created_at)
         SELECT attempt_id,run_id,flow_id,cycle_id,'work',n,'build_command',input_digest,'{}',clock_timestamp()
         FROM backfill_history
       )
       INSERT INTO factory_node_stops (run_id,node_attempt_id,id,document)
       SELECT run_id,attempt_id,input_digest,'{}' FROM backfill_history WHERE n < $1",
    )
    .bind(HISTORY)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::raw_sql(
      "ANALYZE factory_runs; ANALYZE factory_phase_pool_selections; ANALYZE factory_node_attempts;
       ANALYZE factory_flow_inputs; ANALYZE factory_node_stops;",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    let migration = include_str!("../migrations/0174_factory_phase_pool_active_reservations.sql");
    let (_, backfill) = migration.split_once("-- Backfill attempt history.\n").unwrap();
    let (prepare, backfill) = backfill.split_once("-- Backfill active reservations.\n").unwrap();
    let (history_query, create_lookup) = prepare.split_once(";\n").unwrap();
    let (backfill, _) = backfill.split_once(";\n").unwrap();
    let explain = |query| {
      sqlx::query_scalar::<_, Json<Value>>(sqlx::AssertSqlSafe(format!(
        "EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF) {query}"
      )))
    };
    let Json(history_plan) = explain(history_query).fetch_one(&mut *transaction).await.unwrap();
    sqlx::raw_sql(create_lookup).execute(&mut *transaction).await.unwrap();
    let Json(backfill_plan) = explain(backfill).fetch_one(&mut *transaction).await.unwrap();
    let active: Vec<Option<uuid::Uuid>> =
      sqlx::query_scalar("SELECT node_attempt_id FROM factory_phase_pool_active_reservations")
        .fetch_all(&mut *transaction)
        .await
        .unwrap();
    let open = sqlx::query_scalar("SELECT attempt_id FROM backfill_history WHERE n = $1")
      .bind(HISTORY)
      .fetch_one(&mut *transaction)
      .await
      .unwrap();
    transaction.rollback().await.unwrap();
    database.cleanup().await;
    assert_eq!(active, [Some(open)]);
    for (plan, attempts) in [
      (&history_plan, "factory_node_attempts"),
      (&backfill_plan, "factory_phase_pool_backfill_attempts"),
    ] {
      let plan = &plan[0]["Plan"];
      let examined = phase_pool_plan_rows(plan, &[attempts]);
      // Allow the archive filter once per statement and count discarded join
      // pairs as well as visits to the original or staged attempt history.
      assert!(
        (f64::from(HISTORY)..=f64::from(ARCHIVED + HISTORY * 2)).contains(&examined),
        "0174 examined {examined} rows for {HISTORY} retries and {ARCHIVED} archived Runs: {plan}"
      );
    }
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_legacy_selector_keeps_its_policy_index_after_upgrade() {
    const OTHER_RECEIPTS: i32 = 8_000;
    let database = TestDatabase::migrated().await;
    let mut transaction = database.pool.begin().await.unwrap();
    // Clone the migrated indexes while avoiding unrelated Run and claim
    // fixtures. The old selector starts with this ordered policy lookup.
    sqlx::raw_sql(
      "CREATE TEMP TABLE factory_phase_pool_selections (LIKE public.factory_phase_pool_selections INCLUDING INDEXES)",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_phase_pool_selections
        (entry_id, pass_id, policy_id, run_id, flow_run_id, cycle_id, node_key, generation, claim_id, selection)
       SELECT sha256(int4send(n)), $1, CASE WHEN n = 0 THEN $1 ELSE $2 END,
              $3, $3, $3, 'work', n, $1, '{}'
       FROM generate_series(0, $4) n",
    )
    .bind(digest(85).as_bytes().as_slice())
    .bind(digest(86).as_bytes().as_slice())
    .bind(uuid::Uuid::new_v4())
    .bind(OTHER_RECEIPTS)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query("ANALYZE factory_phase_pool_selections")
      .execute(&mut *transaction)
      .await
      .unwrap();
    let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(
      "EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF)
       SELECT selection FROM factory_phase_pool_selections WHERE policy_id = $1 ORDER BY entry_id LIMIT $2",
    )
    .bind(digest(85).as_bytes().as_slice())
    .bind(i64::from(octacity_server_factory::MAX_PHASE_POOL_WIP) + 1)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
    transaction.rollback().await.unwrap();
    database.cleanup().await;
    let plan = &plan[0]["Plan"];
    assert_eq!(plan["Actual Rows"].as_f64(), Some(1.0));
    let visited = phase_pool_plan_rows(plan, &["factory_phase_pool_selections"]);
    assert!(
      visited <= 16.0,
      "the old selector visited {visited} receipts for one policy: {plan}"
    );
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_reservation_plans_skip_retained_history_after_upgrade() {
    use octacity_server_factory::FindingSeverity;
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::*};
    use octacity_server_store_postgres::{MIGRATOR, migrate, run_migrator};

    const HISTORY: i32 = 8_000;
    const RESERVATIONS: &[&str] = &[
      "factory_phase_pool_selections",
      "factory_phase_pool_active_reservations",
    ];
    let database = TestDatabase::empty().await;
    let previous = sqlx::migrate::Migrator::with_migrations(
      MIGRATOR
        .iter()
        .filter(|migration| migration.version <= 172)
        .cloned()
        .collect(),
    );
    run_migrator(&database.pool, &previous).await.unwrap();
    let setup = Setup::with_database(database, 20).await;
    let settings = pool_settings(FindingSeverity::Low);
    let policy = settings.policy.clone();
    let run = setup
      .pool_run(0, settings, BudgetLimit::new(1, 1, 1, 1, 1).unwrap())
      .await
      .run;
    let snapshot = freeze_phase_pool_contract_input(&setup.postgres, run.id()).await;
    let entry = setup
      .postgres
      .publish_phase_ready(policy, phase_pool_contract_input(&snapshot, FindingSeverity::Low))
      .await
      .unwrap();
    let owner = claim(&snapshot.run, "profile.plan", 82, 10, 200);
    setup.postgres.claim_factory_run(owner.clone()).await.unwrap();
    let mut transaction = setup.database.pool.begin().await.unwrap();
    sqlx::query("UPDATE factory_workflow_cycles SET cycle_number = 2 WHERE id = $1")
      .bind(entry.input.cycle_id.as_uuid())
      .execute(&mut *transaction)
      .await
      .unwrap();
    let historical_cycle = uuid::Uuid::new_v4();
    sqlx::query(
      "INSERT INTO factory_workflow_cycles (id, factory_run_id, flow_run_id, cycle_number, created_at)
       VALUES ($1, $2, $3, 1, to_timestamp(1))",
    )
    .bind(historical_cycle)
    .bind(run.id().as_uuid())
    .bind(entry.input.flow_run_id.as_uuid())
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "WITH pass AS (
         INSERT INTO factory_phase_pool_passes (id, policy_id, request, selections)
         VALUES ($1, $2, '{}', '[]') RETURNING id
       ), history AS (
         INSERT INTO factory_phase_pool_entries
           (id, policy_id, run_id, run_version, flow_run_id, cycle_id, node_key, generation, rank_one, rank_two, rank_three, work_id, entry)
         SELECT sha256(int4send(n)), policy_id, run_id, run_version, flow_run_id, $3, node_key, n,
                rank_one, rank_two, rank_three, work_id, entry
         FROM factory_phase_pool_entries CROSS JOIN generate_series(0, $4 - 1) n WHERE id = $5
         RETURNING id, policy_id, run_id, flow_run_id, cycle_id, node_key, generation
       ), candidates AS (
         SELECT id, policy_id, run_id, flow_run_id, cycle_id, node_key, generation FROM history
         UNION ALL
         SELECT id, policy_id, run_id, flow_run_id, cycle_id, node_key, generation
         FROM factory_phase_pool_entries WHERE id = $5
       )
       INSERT INTO factory_phase_pool_selections
         (entry_id, pass_id, policy_id, run_id, flow_run_id, cycle_id, node_key, claim_id, selection, generation)
       SELECT candidates.id, pass.id, policy_id, run_id, flow_run_id, cycle_id, node_key, $6, $7, generation
       FROM candidates CROSS JOIN pass",
    )
    .bind(digest(83).as_bytes().as_slice())
    .bind(entry.policy_digest.as_bytes().as_slice())
    .bind(historical_cycle)
    .bind(HISTORY)
    .bind(entry.id.as_bytes().as_slice())
    .bind(owner.record.id.as_bytes().as_slice())
    .bind(Json(serde_json::json!({"entry": &entry})))
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_node_attempts
         (id, run_id, flow_run_id, workflow_cycle_id, node_key, attempt_number, node_kind, input_digest, node_attempt, created_at)
       VALUES ($1, $2, $3, $4, $5, 1, 'trusted_action', $6, '{}', to_timestamp(1))",
    )
    .bind(uuid::Uuid::new_v4())
    .bind(run.id().as_uuid())
    .bind(entry.input.flow_run_id.as_uuid())
    .bind(historical_cycle)
    .bind(entry.input.node.as_str())
    .bind(entry.input.phase_input_digest.as_bytes().as_slice())
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_flow_profile_selections (run_id, id, input_digest, document) VALUES ($1, $2, $3, $4)",
    )
    .bind(run.id().as_uuid())
    .bind(digest(84).as_bytes().as_slice())
    .bind(entry.input.phase_input_digest.as_bytes().as_slice())
    .bind(br#"{"deadline":100}"#.as_slice())
    .execute(&mut *transaction)
    .await
    .unwrap();
    transaction.commit().await.unwrap();
    migrate(&setup.database.pool).await.unwrap();
    sqlx::raw_sql(
      "ANALYZE factory_phase_pool_selections; ANALYZE factory_phase_pool_active_reservations; ANALYZE factory_runs;",
    )
    .execute(&setup.database.pool)
    .await
    .unwrap();

    // The older cycle has one open attempt. Count it both before and after the
    // current cycle's undispatched reservation expires.
    for expected in [2.0, 1.0] {
      let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(concat!(
        "EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF) ",
        include_str!("../src/factory/execution/factory_run/active_phase_reservations.sql")
      ))
      .bind(entry.policy_digest.as_bytes().as_slice())
      .bind(i64::from(octacity_server_factory::MAX_PHASE_POOL_WIP) + 1)
      .fetch_one(&setup.database.pool)
      .await
      .unwrap();
      assert_eq!(plan[0]["Plan"]["Actual Rows"].as_f64(), Some(expected));
      let examined = phase_pool_plan_rows(&plan[0]["Plan"], RESERVATIONS);
      assert!(
        examined <= 64.0,
        "counting active reservations examined {examined} rows for {HISTORY} historical selections: {plan}"
      );

      let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(concat!(
        "EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF) ",
        include_str!("../src/factory/execution/factory_run/expire_phase_reservations.sql")
      ))
      .bind(entry.policy_digest.as_bytes().as_slice())
      .bind(100_i64)
      .bind(i64::from(octacity_server_factory::MAX_PHASE_POOL_WIP))
      .fetch_one(&setup.database.pool)
      .await
      .unwrap();
      let examined = phase_pool_plan_rows(&plan[0]["Plan"], RESERVATIONS);
      assert!(
        examined <= 64.0,
        "expiry examined {examined} rows for {HISTORY} historical selections: {plan}"
      );
      let due_remains: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM factory_phase_pool_active_reservations WHERE entry_id = $1)")
          .bind(entry.id.as_bytes().as_slice())
          .fetch_one(&setup.database.pool)
          .await
          .unwrap();
      assert!(!due_remains, "the pass must release the due legacy selection");
    }
    assert_eq!(
      sqlx::query_scalar::<_, i64>("SELECT count(*) FROM factory_phase_pool_selections")
        .fetch_one(&setup.database.pool)
        .await
        .unwrap(),
      i64::from(HISTORY) + 1
    );
    setup.cleanup().await;
  }

  #[derive(PartialEq, Eq)]
  enum ProfileAdmission {
    Undispatched,
    BeforeDeadline,
    BlockedPastDeadline,
    BudgetWriteBlockedPastDeadline,
    LegacyReceipt,
    LegacyDispatch,
    LegacyLateCommit,
    LegacyRetry { pooled: bool, late: bool },
    RollbackDuringExpiry,
  }

  async fn append_legacy_profile_build(
    writer: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    intent: &octacity_server_factory::FlowBuildIntent,
  ) {
    let node = intent.node();
    let run = node.factory_run_id().as_uuid();
    let input_digest = node.input_digest();
    sqlx::query(
      "INSERT INTO factory_node_attempts
         (id,run_id,flow_run_id,workflow_cycle_id,node_key,attempt_number,node_kind,input_digest,node_attempt,created_at)
       VALUES ($1,$2,$3,$4,$5,$6,'build_command',$7,$8,to_timestamp($9::double precision / 1000))",
    )
    .bind(node.id().as_uuid())
    .bind(run)
    .bind(node.flow_run_id().as_uuid())
    .bind(node.workflow_cycle_id().as_uuid())
    .bind(node.node_key().as_str())
    .bind(i64::try_from(node.number().get()).unwrap())
    .bind(input_digest.as_bytes().as_slice())
    .bind(Json(node))
    .bind(node.started_at().unix_millis())
    .execute(&mut **writer)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_flow_build_intents (run_id,node_attempt_id,operation_id,input_digest,document)
       VALUES ($1,$2,$3,$4,$5)",
    )
    .bind(run)
    .bind(node.id().as_uuid())
    .bind(intent.operation_id().unwrap().as_bytes().as_slice())
    .bind(input_digest.as_bytes().as_slice())
    .bind(serde_json::to_vec(intent).unwrap())
    .execute(&mut **writer)
    .await
    .unwrap();
  }

  async fn check_legacy_profile_retry(
    database: &TestDatabase,
    previous_entry: Option<FactoryDigest>,
    retry: &octacity_server_factory::FlowBuildIntent,
    original_deadline: Timestamp,
    late: bool,
  ) {
    let node = retry.node();
    let run = node.factory_run_id().as_uuid();
    let input = retry.input();
    let input_digest = input.digest().unwrap();
    let entry = digest(90);
    let mut selector = database.pool.begin().await.unwrap();
    sqlx::query(
      "INSERT INTO factory_flow_inputs (run_id,id,flow_run_id,cycle_id,generation,schema_reference,document)
       VALUES ($1,$2,$3,$4,$5,$6,$7)",
    )
    .bind(run)
    .bind(input_digest.as_bytes().as_slice())
    .bind(input.flow_run_id().as_uuid())
    .bind(input.cycle_id().as_uuid())
    .bind(i64::from(input.generation()))
    .bind(Json(input.payload().schema()))
    .bind(serde_json::to_vec(input).unwrap())
    .execute(&mut *selector)
    .await
    .unwrap();
    if let Some(previous_entry) = previous_entry {
      sqlx::query(
        "WITH ready AS (
         INSERT INTO factory_phase_pool_entries
           (id,policy_id,run_id,run_version,flow_run_id,cycle_id,node_key,generation,rank_one,rank_two,rank_three,work_id,entry)
         SELECT $2,e.policy_id,e.run_id,r.version,e.flow_run_id,e.cycle_id,e.node_key,$3,
                e.rank_one,e.rank_two,e.rank_three,e.work_id,e.entry
         FROM factory_phase_pool_entries e JOIN factory_runs r ON r.id=e.run_id WHERE e.id=$1
         RETURNING id
       )
       INSERT INTO factory_phase_pool_selections (entry_id,pass_id,policy_id,run_id,flow_run_id,cycle_id,node_key,claim_id,selection,generation)
       SELECT ready.id,s.pass_id,s.policy_id,s.run_id,s.flow_run_id,s.cycle_id,s.node_key,s.claim_id,
              jsonb_set(s.selection,'{entry,input,phase_input_digest}',to_jsonb(encode($4,'hex'))),$3
       FROM factory_phase_pool_selections s CROSS JOIN ready WHERE s.entry_id=$1",
      )
      .bind(previous_entry.as_bytes().as_slice())
      .bind(entry.as_bytes().as_slice())
      .bind(i64::from(input.generation()))
      .bind(input_digest.as_bytes().as_slice())
      .execute(&mut *selector)
      .await
      .unwrap();
    }
    selector.commit().await.unwrap();

    let mut writer = database.pool.begin().await.unwrap();
    append_legacy_profile_build(&mut writer, retry).await;
    let next_version: i64 =
      sqlx::query_scalar("UPDATE factory_runs SET version = version + 1 WHERE id = $1 RETURNING version")
        .bind(run)
        .fetch_one(&mut *writer)
        .await
        .unwrap();

    assert!(database.database_time_millis().await < node.deadline().unix_millis());
    let cutoff = if late { node.deadline() } else { original_deadline };
    sqlx::query("SELECT pg_sleep(GREATEST(0, $1::double precision / 1000 - EXTRACT(EPOCH FROM clock_timestamp())))")
      .bind(cutoff.unix_millis() + 1)
      .execute(&mut *writer)
      .await
      .unwrap();
    let result = writer.commit().await;
    if late {
      assert!(
        matches!(&result, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("23514")),
        "committing an expired legacy profile retry must fail: {result:?}"
      );
    } else {
      result.expect("the first attempt's deadline must not expire its retry");
    }
    let (attempt_present, intent_document, version): (bool, Option<Vec<u8>>, i64) = sqlx::query_as(
      "SELECT EXISTS(SELECT 1 FROM factory_node_attempts WHERE id = $1),
              (SELECT document FROM factory_flow_build_intents WHERE node_attempt_id = $1), version
       FROM factory_runs WHERE id = $2",
    )
    .bind(node.id().as_uuid())
    .bind(run)
    .fetch_one(&database.pool)
    .await
    .unwrap();
    assert_eq!(
      (attempt_present, intent_document, version),
      (
        !late,
        (!late).then(|| serde_json::to_vec(retry).unwrap()),
        next_version - i64::from(late)
      )
    );
    if previous_entry.is_some() {
      let dispatched: bool =
        sqlx::query_scalar("SELECT dispatched FROM factory_phase_pool_active_reservations WHERE entry_id = $1")
          .bind(entry.as_bytes().as_slice())
          .fetch_one(&database.pool)
          .await
          .unwrap();
      assert_eq!(dispatched, !late);
    }
  }

  async fn stop_phase_pool_attempt(
    store: &PostgresStore,
    run: FactoryRunId,
    claim: &FactoryRunClaimRecord,
    stopped_at: Timestamp,
  ) {
    use octacity_server_factory::{FactoryClaimOwnership, FlowNodeStop, FlowNodeStopReason};
    use octacity_server_store::testing::factory_flow_contract_transition;

    let snapshot = store.factory_run_snapshot(run).await.unwrap();
    let mut stop = factory_flow_contract_transition(&snapshot, claim, stopped_at.unix_millis());
    stop.next_run = FactoryRun::restore(
      run,
      snapshot.run.configuration().clone(),
      &snapshot.work,
      snapshot.run.subject().clone(),
      FactoryRunState::Stopped,
      stop.next_run.version(),
    )
    .unwrap();
    stop.append.flow.data.stops.push(
      FlowNodeStop::new(
        &snapshot.flow.attempts[0],
        FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
        FlowNodeStopReason::ExecutionFailed,
        stopped_at,
        BudgetUsage::default(),
        None,
      )
      .unwrap(),
    );
    store.commit_factory_run_transition(stop).await.unwrap();
  }

  async fn check_phase_pool_profile_expiry(admission_case: ProfileAdmission) {
    use octacity_server_factory::{
      ContextManifest, ContextManifestId, FactoryClaimOwnership, FindingSeverity, FlowBuildIntent, FlowDataSchema,
      FlowProfileSelectionRecord, FlowValueSchema, MAX_PHASE_POOL_BATCH, NodeAttempt, NodeAttemptId, NodeAttemptInput,
      NodeAttemptNumber, NodeExecutionIdentity,
    };
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::*};

    let pooled = !matches!(admission_case, ProfileAdmission::LegacyRetry { pooled: false, .. });
    let batch = if admission_case == ProfileAdmission::Undispatched {
      usize::from(MAX_PHASE_POOL_BATCH)
    } else {
      0
    };
    let setup = Setup::with_capacity(u32::from(MAX_PHASE_POOL_BATCH) + 2).await;
    let custom_input = (!pooled).then(|| {
      let schema = FlowDataSchema::new(
        key("custom.text"),
        key("v1"),
        FlowValueSchema::String {
          min_bytes: 0,
          max_bytes: 64,
        },
      )
      .unwrap();
      (schema, Value::String("before\0after, literal \\u0000".into()))
    });
    let (profile, profile_input, _) =
      factory_profile_selection_contract_fixture_with_input(Some("baseline"), custom_input);
    let reservation = profile.flow.closure().definitions()[0].nodes()[0].budget();
    let policy = octacity_server_factory::PhasePoolPolicy {
      max_wip: 2,
      budget: reservation,
      ..pool_policy()
    };
    let settings = |severity| octacity_server_factory::FlowPoolSettings {
      policy: policy.clone(),
      ..pool_settings(severity)
    };
    let (store, repository, configuration) = projection_configuration_with_draft(&setup.database, &profile, |draft| {
      if pooled {
        octacity_server_factory::testing::with_contract_pool(draft, settings(FindingSeverity::Low), reservation)
      } else {
        draft
      }
    })
    .await;
    let admission = admission_from_configuration(
      733,
      744,
      "phase-profile-timeout",
      1,
      &configuration.configuration,
      &repository,
    );
    store
      .create_factory_configuration(management_mutation_with_request(
        configuration,
        "phase-profile-configuration",
      ))
      .await
      .unwrap();
    let reserved_run = admission.run.id();
    store
      .admit_factory_work(management_mutation_with_request(admission, "phase-profile-intake"))
      .await
      .unwrap();
    let origin = setup.database.database_time_millis().await + 3_000;
    let at = |millis| time(origin + millis);
    let snapshot = store.factory_run_snapshot(reserved_run).await.unwrap();
    let owner_until = if pooled { at(90) } else { at(60_000) };
    let owner = claim(
      &snapshot.run,
      "profile.selector",
      81,
      origin + 10,
      owner_until.unix_millis(),
    );
    store.claim_factory_run(owner.clone()).await.unwrap();
    let input = octacity_server_factory::FlowNodeInput::new(
      &snapshot.work,
      &snapshot.admitted_flow,
      snapshot.admitted_flow.root_run(),
      snapshot.admitted_flow.initial_cycle(),
      profile_input.node().clone(),
      profile_input.payload().clone(),
    )
    .unwrap();
    let context = ContextManifest::new(
      ContextManifestId::generate(),
      input.context_subject().unwrap(),
      digest(131),
      vec![],
    )
    .unwrap();
    let input = input.with_context(context, vec![]).unwrap();
    let choice = FlowProfileSelectionRecord::select(&input, &snapshot.admitted_flow, at(11)).unwrap();
    assert!(choice.candidate().is_some());
    let deadline = choice.deadline();
    let mut transition = factory_flow_contract_transition(&snapshot, &owner.record, origin + 11);
    transition.append.flow.data.inputs.push(input.clone());
    transition.append.flow.data.profile_selections.push(choice.clone());
    store.commit_factory_run_transition(transition).await.unwrap();
    let snapshot = store.factory_run_snapshot(reserved_run).await.unwrap();
    let request = |byte, observed_at| octacity_server_store::SelectPhasePool {
      policy_digest: policy.digest(),
      observed_at,
      expires_at: if byte == 127 && admission_case == ProfileAdmission::LegacyReceipt {
        at(110)
      } else {
        time(deadline.unix_millis() + 10_000)
      },
      ..pool_request(byte)
    };
    let (reserved, claim) = if pooled {
      store
        .publish_phase_ready(
          policy.clone(),
          phase_pool_contract_input(&snapshot, FindingSeverity::Low),
        )
        .await
        .unwrap();
      let reserved = store.select_phase_ready(request(127, at(100))).await.unwrap();
      assert_eq!(reserved[0].entry.input.run_id, reserved_run);
      let claim = reserved[0].run_claim();
      (reserved, claim)
    } else {
      (Vec::new(), owner.record)
    };
    if matches!(
      admission_case,
      ProfileAdmission::LegacyReceipt | ProfileAdmission::LegacyDispatch | ProfileAdmission::LegacyLateCommit
    ) {
      let entry = reserved[0].entry.id;
      let mut legacy = setup.database.pool.begin().await.unwrap();
      sqlx::query("DELETE FROM factory_phase_pool_active_reservations WHERE entry_id = $1")
        .bind(entry.as_bytes().as_slice())
        .execute(&mut *legacy)
        .await
        .unwrap();
      // Re-create the same receipt using only the columns written by the
      // previous binary. Its pass, owner and frozen profile remain intact.
      sqlx::query(
        "WITH previous AS (
           DELETE FROM factory_phase_pool_selections WHERE entry_id = $1
           RETURNING entry_id, pass_id, policy_id, run_id, flow_run_id, cycle_id, node_key, claim_id, selection, generation
         )
         INSERT INTO factory_phase_pool_selections
           (entry_id, pass_id, policy_id, run_id, flow_run_id, cycle_id, node_key, claim_id, selection, generation)
         SELECT * FROM previous",
      )
      .bind(entry.as_bytes().as_slice())
      .execute(&mut *legacy)
      .await
      .unwrap();
      legacy.commit().await.unwrap();
    }
    let admitted = &snapshot.admitted_flow;
    let definition = admitted.closure().definition(input.definition()).unwrap();
    let node = definition.node(input.node()).unwrap();
    let profile = &node.profile_selection().unwrap().candidates[choice.candidate().unwrap()];
    let execution = admitted
      .execution_binding(definition.reference(), node.key(), Some(profile.profile.reference()))
      .unwrap();
    let make_attempt = |number, input_digest, started_at, deadline| {
      NodeAttempt::new(
        admitted.root_run(),
        admitted.initial_cycle(),
        definition,
        NodeAttemptInput {
          id: NodeAttemptId::generate(),
          node_key: node.key().clone(),
          node_kind: node.kind(),
          number,
          input_digest,
          budget: node.budget(),
          started_at,
          deadline,
          execution: NodeExecutionIdentity::External(execution.tool.clone()),
          ownership: FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
        },
      )
      .unwrap()
    };
    let attempt = make_attempt(NodeAttemptNumber::INITIAL, input.digest().unwrap(), at(101), deadline);
    let intent = FlowBuildIntent::selected(
      input,
      admitted,
      attempt.clone(),
      BudgetUsage::default(),
      i64::from(snapshot.work.priority().get()),
      &choice,
    )
    .unwrap();
    let current = store.factory_run_snapshot(reserved_run).await.unwrap();
    if matches!(
      admission_case,
      ProfileAdmission::LegacyDispatch | ProfileAdmission::LegacyLateCommit
    ) {
      // The old binary appends the attempt and advances Run without changing
      // the reservation table. Capacity reads must see the same commit.
      let mut legacy = setup.database.pool.begin().await.unwrap();
      if admission_case == ProfileAdmission::LegacyLateCommit {
        sqlx::query(
          "INSERT INTO factory_run_budgets (id, run_id, run_version, usage, recorded_at)
           SELECT $1, id, version + 1, $2, clock_timestamp() FROM factory_runs WHERE id = $3",
        )
        .bind(digest(89).as_bytes().as_slice())
        .bind(Json(BudgetUsage {
          attempts: 1,
          ..Default::default()
        }))
        .bind(reserved_run.as_uuid())
        .execute(&mut *legacy)
        .await
        .unwrap();
      }
      append_legacy_profile_build(&mut legacy, &intent).await;
      sqlx::query("UPDATE factory_runs SET version = version + 1 WHERE id = $1")
        .bind(reserved_run.as_uuid())
        .execute(&mut *legacy)
        .await
        .unwrap();
      if admission_case == ProfileAdmission::LegacyLateCommit {
        sqlx::query(
          "SELECT pg_sleep(GREATEST(0, $1::double precision / 1000 - EXTRACT(EPOCH FROM clock_timestamp())))",
        )
        .bind(deadline.unix_millis() + 1)
        .execute(&mut *legacy)
        .await
        .unwrap();
        let result = legacy.commit().await;
        assert!(
          matches!(&result, Err(sqlx::Error::Database(error)) if error.code().as_deref() == Some("23514")),
          "committing an expired legacy attempt must fail: {result:?}"
        );
        assert_eq!(store.factory_run_snapshot(reserved_run).await.unwrap(), current);
        setup.cleanup().await;
        return;
      }
      legacy.commit().await.unwrap();
    }
    let mut dispatch = factory_flow_contract_transition(&current, &claim, origin + 101);
    dispatch.budget = FactoryBudgetRecord::new(
      reserved_run,
      dispatch.next_run.version(),
      BudgetUsage {
        attempts: 1,
        ..Default::default()
      },
      at(101),
    );
    dispatch.current.budget_id = dispatch.budget.id;
    dispatch.append.flow.attempts.push(attempt);
    dispatch.append.flow.data.build_intents.push(intent);
    if let ProfileAdmission::LegacyRetry { late, .. } = admission_case {
      let attempt = &dispatch.append.flow.attempts[0];
      let intent = &dispatch.append.flow.data.build_intents[0];
      store.commit_factory_run_transition(dispatch.clone()).await.unwrap();
      stop_phase_pool_attempt(&store, reserved_run, &claim, at(102)).await;

      let input = intent.input().retry().unwrap();
      let retry = make_attempt(
        NodeAttemptNumber::new(2).unwrap(),
        input.digest().unwrap(),
        at(3_101),
        time(deadline.unix_millis() + 3_000),
      )
      .with_retry_of(attempt)
      .unwrap();
      let retry = intent
        .retry(
          input,
          admitted,
          retry,
          BudgetUsage {
            attempts: 1,
            ..Default::default()
          },
          i64::from(current.work.priority().get()),
        )
        .unwrap();
      check_legacy_profile_retry(
        &setup.database,
        reserved.first().map(|row| row.entry.id),
        &retry,
        deadline,
        late,
      )
      .await;
      if !late {
        let restarted = PostgresStore::new(setup.database.pool.clone());
        let mut expected = [intent, &retry];
        expected.sort_by_key(|intent| intent.node().id().as_uuid());
        let mut after = None;
        for (intent, has_next) in expected.into_iter().zip([true, false]) {
          let page = restarted
            .list_factory_run_diagnostics(
              ListFactoryRunDiagnostics::new(reserved_run, FactoryRunDiagnosticKind::Call, after, 1).unwrap(),
            )
            .await
            .unwrap();
          let [
            FactoryRunDiagnosticRecord::Call {
              node,
              profile: Some(profile),
            },
          ] = page.items.as_slice()
          else {
            panic!("each page must contain one call with frozen profile metadata");
          };
          let context = intent.input().context().unwrap();
          assert_eq!(node.as_ref(), intent.node());
          assert_eq!(profile.selected_profile.as_ref(), intent.selected_profile());
          assert_eq!(profile.operation_id, intent.operation_id().unwrap());
          assert_eq!(profile.context_id, context.id());
          assert_eq!(profile.context_digest, context.digest().unwrap());
          assert_eq!(profile.permission_digest, intent.permissions().digest());
          assert_eq!(profile.task_digest, intent.profile().task_digest);
          assert_eq!(page.next, has_next.then(|| page.items[0].cursor()));
          after = page.next;
        }
      }
      setup.cleanup().await;
      return;
    }
    if matches!(
      admission_case,
      ProfileAdmission::BlockedPastDeadline | ProfileAdmission::BudgetWriteBlockedPastDeadline
    ) {
      let mut blocker = setup.database.pool.begin().await.unwrap();
      if admission_case == ProfileAdmission::BudgetWriteBlockedPastDeadline {
        // The reservation check can read through SHARE, but INSERT cannot.
        sqlx::query("LOCK TABLE factory_run_budgets IN SHARE MODE")
          .execute(&mut *blocker)
          .await
          .unwrap();
      } else {
        sqlx::query("SELECT entry_id FROM factory_phase_pool_active_reservations WHERE entry_id = $1 FOR UPDATE")
          .bind(reserved[0].entry.id.as_bytes().as_slice())
          .fetch_one(&mut *blocker)
          .await
          .unwrap();
      }
      assert!(setup.database.database_time_millis().await < deadline.unix_millis());
      let (dispatch, released) = tokio::time::timeout(std::time::Duration::from_secs(15), async {
        tokio::join!(
          store.commit_factory_run_transition(dispatch),
          setup
            .database
            .release_blocker_at(blocker, deadline.unix_millis() + 1, None)
        )
      })
      .await
      .unwrap();
      released.unwrap();
      assert!(matches!(dispatch, Err(StoreError::Conflict { .. })), "{dispatch:?}");
      assert_eq!(store.factory_run_snapshot(reserved_run).await.unwrap(), current);
      setup.cleanup().await;
      return;
    }
    if admission_case == ProfileAdmission::BeforeDeadline {
      store.commit_factory_run_transition(dispatch.clone()).await.unwrap();
    }

    let mut first = None;
    for index in 0..=batch {
      let severity = if index == batch {
        FindingSeverity::Low
      } else {
        FindingSeverity::High
      };
      let run = setup
        .pool_run(index, settings(severity), BudgetLimit::new(1, 1, 1, 1, 1).unwrap())
        .await
        .run
        .id();
      first.get_or_insert(run);
      let snapshot = freeze_phase_pool_contract_input(&store, run).await;
      store
        .publish_phase_ready(policy.clone(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
    }
    assert!(
      store
        .select_phase_ready(request(128, time(deadline.unix_millis() - 1)))
        .await
        .unwrap()
        .is_empty()
    );
    let restarted = PostgresStore::new(setup.database.pool.clone());
    if admission_case == ProfileAdmission::LegacyReceipt {
      let after_lease = claim.claim.expires_at().unix_millis();
      let current = restarted.factory_run_snapshot(reserved_run).await.unwrap();
      let replacement =
        crate::run_contract::claim(&current.run, "pool.recovered", 84, after_lease, after_lease + 5_000);
      restarted.claim_factory_run(replacement.clone()).await.unwrap();
      assert_eq!(
        restarted
          .phase_pool_selection_for_claim(reserved_run, replacement.record.id)
          .await
          .unwrap(),
        Some(reserved[0].clone()),
      );
      let next = restarted.select_phase_ready(request(129, deadline)).await.unwrap();
      assert_eq!(
        next[0].entry.input.run_id,
        first.unwrap(),
        "the old receipt keeps its original deadline"
      );
      setup.cleanup().await;
      return;
    }
    if admission_case == ProfileAdmission::LegacyDispatch {
      assert!(
        restarted
          .select_phase_ready(request(129, deadline))
          .await
          .unwrap()
          .is_empty()
      );
      sqlx::query("UPDATE factory_runs SET state = 'cancelled', version = version + 1 WHERE id = $1")
        .bind(reserved_run.as_uuid())
        .execute(&setup.database.pool)
        .await
        .unwrap();
      let selected = restarted.select_phase_ready(request(130, deadline)).await.unwrap();
      assert_eq!(selected[0].entry.input.run_id, first.unwrap());
      let active: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM factory_phase_pool_active_reservations WHERE run_id = $1)")
          .bind(reserved_run.as_uuid())
          .fetch_one(&setup.database.pool)
          .await
          .unwrap();
      assert!(!active, "the old Run writer also releases the physical reservation");
      setup.cleanup().await;
      return;
    }
    if admission_case == ProfileAdmission::BeforeDeadline {
      assert!(
        restarted
          .select_phase_ready(request(129, deadline))
          .await
          .unwrap()
          .is_empty()
      );
      let stopped_at = time(deadline.unix_millis() + 1);
      stop_phase_pool_attempt(&restarted, reserved_run, &claim, stopped_at).await;
      let mut blocker = setup.database.pool.begin().await.unwrap();
      sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
        .bind(reserved_run.as_uuid())
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
      let selected = restarted.select_phase_ready(request(130, stopped_at)).await.unwrap();
      assert_eq!(selected[0].entry.input.run_id, first.unwrap());
      blocker.rollback().await.unwrap();
      setup.cleanup().await;
      return;
    }
    if admission_case == ProfileAdmission::RollbackDuringExpiry {
      // Stop the capacity read after the expiry sweep, before it locks the
      // reservation. The dispatcher is still holding the row during the sweep.
      sqlx::raw_sql(
        "CREATE SCHEMA expiry_race;
         CREATE FUNCTION expiry_race.wait_for_dispatch_rollback() RETURNS BOOLEAN LANGUAGE SQL VOLATILE
         AS 'SELECT TRUE FROM pg_advisory_xact_lock(48072)';
         CREATE VIEW expiry_race.factory_runs AS
         SELECT * FROM public.factory_runs WHERE expiry_race.wait_for_dispatch_rollback();",
      )
      .execute(&setup.database.pool)
      .await
      .unwrap();
      let race_pool = sqlx::PgPool::connect_with(
        (*setup.database.pool.connect_options())
          .clone()
          .options([("search_path", "expiry_race,public")]),
      )
      .await
      .unwrap();
      let mut gate = setup.database.pool.begin().await.unwrap();
      let gate_pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
        .fetch_one(&mut *gate)
        .await
        .unwrap();
      sqlx::query("SELECT pg_advisory_xact_lock(48072)")
        .execute(&mut *gate)
        .await
        .unwrap();
      let mut admission = setup.database.pool.begin().await.unwrap();
      sqlx::query("UPDATE factory_phase_pool_active_reservations SET dispatched = TRUE WHERE entry_id = $1")
        .bind(reserved[0].entry.id.as_bytes().as_slice())
        .execute(&mut *admission)
        .await
        .unwrap();
      let selector = PostgresStore::new(race_pool.clone());
      let at_deadline = request(129, deadline);
      let passing = tokio::spawn(async move { selector.select_phase_ready(at_deadline).await });
      setup.database.wait_for_blocked_backend(gate_pid).await;
      admission.rollback().await.unwrap();
      gate.commit().await.unwrap();
      let selected = passing.await.unwrap().unwrap();
      race_pool.close().await;
      setup.cleanup().await;
      assert_eq!(selected.len(), 1, "the rolled-back dispatch must not occupy capacity");
      assert_eq!(selected[0].entry.input.run_id, first.unwrap());
      return;
    }
    let mut blocker = setup.database.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
      .bind(reserved_run.as_uuid())
      .fetch_one(&mut *blocker)
      .await
      .unwrap();
    let mut admission_lock = setup.database.pool.begin().await.unwrap();
    sqlx::query("SELECT entry_id FROM factory_phase_pool_active_reservations WHERE entry_id = $1 FOR UPDATE")
      .bind(reserved[0].entry.id.as_bytes().as_slice())
      .fetch_one(&mut *admission_lock)
      .await
      .unwrap();
    let select = || {
      tokio::time::timeout(
        std::time::Duration::from_secs(5),
        restarted.select_phase_ready(request(129, deadline)),
      )
    };
    assert!(matches!(select().await.unwrap(), Err(StoreError::CapacityUnavailable)));
    admission_lock.rollback().await.unwrap();
    let selected = select().await.unwrap().unwrap();
    assert_eq!(
      selected[0].entry.input.run_id,
      first.unwrap(),
      "an expired profile releases capacity at the front of the queue even when its Run is locked"
    );
    blocker.rollback().await.unwrap();
    assert!(matches!(
      restarted.commit_factory_run_transition(dispatch).await,
      Err(StoreError::Conflict { .. })
    ));
    assert!(
      restarted
        .factory_run_snapshot(reserved_run)
        .await
        .unwrap()
        .flow
        .attempts
        .is_empty()
    );
    assert_eq!(
      restarted.select_phase_ready(request(127, at(100))).await.unwrap(),
      reserved
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn phase_pool_continuation_ignores_retention_of_completed_selections() {
    use octacity_server_factory::{FindingSeverity, MAX_PHASE_POOL_BATCH};
    use octacity_server_store::{
      FactoryPhasePoolStore as _,
      testing::{FactoryPhasePoolContractScenario, phase_pool_contract_input},
    };

    let batch = usize::from(MAX_PHASE_POOL_BATCH);
    let setup = Setup::with_capacity(u32::from(MAX_PHASE_POOL_BATCH) + 3).await;
    let scenario = FactoryPhasePoolContractScenario::ScanInvalidation { lease_blocked: false };
    let policy = scenario.policy();
    let request = |byte| octacity_server_store::SelectPhasePool {
      policy_digest: policy.digest(),
      ..pool_request(byte)
    };
    let mut archived = Vec::new();
    for (index, severity) in [FindingSeverity::High, FindingSeverity::Critical]
      .into_iter()
      .enumerate()
    {
      let mut settings = pool_settings(severity);
      settings.policy = policy.clone();
      settings.project_priority += 1;
      let run = setup
        .pool_run(batch + 1 + index, settings, BudgetLimit::new(1, 1, 1, 1, 1).unwrap())
        .await
        .run
        .id();
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, run).await;
      setup
        .postgres
        .publish_phase_ready(policy.clone(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
      let selection = setup
        .postgres
        .select_phase_ready(request(123 + index as u8))
        .await
        .unwrap();
      assert_eq!(selection[0].entry.input.run_id, run);
      sqlx::query("UPDATE factory_runs SET state='cancelled' WHERE id=$1")
        .bind(run.as_uuid())
        .execute(&setup.database.pool)
        .await
        .unwrap();
      archived.push(run.as_uuid());
    }

    let runs = phase_pool_runs(&setup, batch + 1, scenario).await;
    for (index, run) in runs.iter().enumerate() {
      let snapshot = octacity_server_store::testing::freeze_phase_pool_contract_input(&setup.postgres, *run).await;
      let severity = if index == batch {
        FindingSeverity::Low
      } else {
        FindingSeverity::Critical
      };
      setup
        .postgres
        .publish_phase_ready(policy.clone(), phase_pool_contract_input(&snapshot, severity))
        .await
        .unwrap();
    }
    assert!(
      setup
        .postgres
        .select_phase_ready(request(125))
        .await
        .unwrap()
        .is_empty()
    );
    sqlx::query("UPDATE factory_runs SET visible=false, hidden_at=clock_timestamp() WHERE id=ANY($1)")
      .bind(archived)
      .execute(&setup.database.pool)
      .await
      .unwrap();

    let restarted = PostgresStore::new(setup.database.pool.clone());
    let selected = restarted.select_phase_ready(request(126)).await.unwrap();
    assert_eq!(
      selected.len(),
      1,
      "hiding completed selections must not reset queue progress"
    );
    assert_eq!(selected[0].entry.input.run_id, runs[batch]);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn durable_phase_pool_contract_matches_memory_and_survives_client_restart() {
    use octacity_server_store::{FactoryPhasePoolStore as _, testing::verify_factory_phase_pool_contract};
    let setup = Setup::new().await;
    let runs = phase_pool_runs(
      &setup,
      5,
      octacity_server_store::testing::FactoryPhasePoolContractScenario::Contract,
    )
    .await;
    verify_factory_phase_pool_contract(&setup.postgres, &runs).await;
    let restarted = PostgresStore::new(setup.database.pool.clone());
    let policy = octacity_server_factory::PhasePoolPolicy {
      phase: key("research.v1"),
      order: vec![
        octacity_server_factory::PhasePoolOrder::Severity,
        octacity_server_factory::PhasePoolOrder::ProjectPriority,
        octacity_server_factory::PhasePoolOrder::Age,
      ],
      max_wip: 2,
      max_project_wip: 2,
      budget: BudgetLimit::new(10, 1_000, 10, 1_000, 1_000).unwrap(),
    };
    let request = octacity_server_store::SelectPhasePool {
      policy_digest: policy.digest(),
      request_id: digest(10),
      owner: key("worker.one"),
      observed_at: time(100),
      expires_at: time(200),
      capabilities: BTreeSet::new(),
      limit: 2,
    };
    let replay = restarted.select_phase_ready(request).await.unwrap();
    assert_eq!(
      replay.iter().map(|row| row.entry.input.run_id).collect::<Vec<_>>(),
      [runs[2], runs[4]]
    );
    use octacity_server_store::{
      AdvanceFactoryRetentionWork, ClaimFactoryRetentionWork, FactoryRetentionStore as _, WorkerOwner,
    };
    // A terminal Run with a stale projection must still retire in bounded
    // pages. One page removes the reservation before another removes its receipt.
    sqlx::query(
      "INSERT INTO factory_phase_pool_active_reservations (entry_id,policy_id,run_id)
       SELECT entry_id,policy_id,run_id FROM factory_phase_pool_selections WHERE run_id=$1",
    )
    .bind(runs[2].as_uuid())
    .execute(&setup.database.pool)
    .await
    .unwrap();
    let mut removed_reservation_first = false;
    let owner = WorkerOwner::new("pool.retention").unwrap();
    for observed in 410..460 {
      let claims = setup
        .postgres
        .claim_factory_retention_work(
          ClaimFactoryRetentionWork::new(owner.clone(), time(observed), time(observed + 1), 10).unwrap(),
        )
        .await
        .unwrap();
      if claims.is_empty() {
        break;
      }
      for claim in claims {
        setup
          .postgres
          .advance_factory_retention_work(
            AdvanceFactoryRetentionWork::new(claim.run_id, owner.clone(), time(observed), 4).unwrap(),
          )
          .await
          .unwrap();
        if claim.run_id == runs[2] {
          removed_reservation_first |= sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS (SELECT 1 FROM factory_phase_pool_selections WHERE run_id=$1)
              AND NOT EXISTS (SELECT 1 FROM factory_phase_pool_active_reservations WHERE run_id=$1)",
          )
          .bind(claim.run_id.as_uuid())
          .fetch_one(&setup.database.pool)
          .await
          .unwrap();
        }
      }
    }
    assert!(
      removed_reservation_first,
      "a retention page must release the projection before deleting the receipt"
    );
    for run in [runs[2], runs[4]] {
      let retained: i64 = sqlx::query_scalar("SELECT (SELECT COUNT(*) FROM factory_phase_pool_entries WHERE run_id = $1) + (SELECT COUNT(*) FROM factory_phase_pool_selections WHERE run_id = $1) + (SELECT COUNT(*) FROM factory_run_claims WHERE run_id = $1)").bind(run.as_uuid()).fetch_one(&setup.database.pool).await.unwrap();
      assert_eq!(
        retained, 0,
        "retention must remove pool rows before their referenced Flow history and claims"
      );
    }
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn concurrent_reconcilers_claim_one_run_once_and_replay_exact_claims() {
    let setup = Setup::new().await;
    let exact = claim(&setup.admission.run, "worker.replay", 10, 10, 100);
    assert_eq!(
      setup
        .postgres
        .claim_factory_run(exact.clone())
        .await
        .unwrap()
        .disposition,
      MutationDisposition::Applied
    );
    assert_eq!(
      setup.postgres.claim_factory_run(exact).await.unwrap().disposition,
      MutationDisposition::Replayed
    );
    setup.cleanup().await;

    let setup = Setup::new().await;
    let first = setup.postgres.clone();
    let second = setup.postgres.clone();
    let (first, second) = tokio::join!(
      first.claim_factory_runs(ClaimFactoryRuns::new(key("worker.one"), time(10), time(20), 1).unwrap()),
      second.claim_factory_runs(ClaimFactoryRuns::new(key("worker.two"), time(10), time(20), 1).unwrap()),
    );
    assert_eq!(first.unwrap().len() + second.unwrap().len(), 1);
    let snapshot = setup
      .postgres
      .factory_run_snapshot(setup.admission.run.id())
      .await
      .unwrap();
    let claims = setup
      .postgres
      .list_factory_run_diagnostics(
        ListFactoryRunDiagnostics::new(snapshot.run.id(), FactoryRunDiagnosticKind::Claim, None, 100).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(claims.items.len(), 1);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn expired_claim_takeover_fences_the_previous_writer() {
    let setup = Setup::new().await;
    let first = setup
      .postgres
      .claim_factory_runs(ClaimFactoryRuns::new(key("worker.one"), time(10), time(20), 1).unwrap())
      .await
      .unwrap()
      .pop()
      .unwrap();
    let stale = transition(
      &setup.admission,
      &first.record,
      19,
      "factory.transition",
      "dispatch.stale",
    );
    let replacement = setup
      .postgres
      .claim_factory_runs(ClaimFactoryRuns::new(key("worker.two"), time(20), time(30), 1).unwrap())
      .await
      .unwrap();
    assert_eq!(replacement.len(), 1);
    assert!(matches!(
      setup.postgres.commit_factory_run_transition(stale).await,
      Err(StoreError::Conflict { .. })
    ));
    let snapshot = setup
      .postgres
      .factory_run_snapshot(setup.admission.run.id())
      .await
      .unwrap();
    assert_eq!(snapshot.run.version(), FactoryRunVersion::INITIAL);
    assert_eq!(snapshot.current_claim, Some(replacement[0].record.clone()));
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_review_publication_checkpoint_preserves_the_target_and_longest_cooldown() {
    use octacity_server_store::FactoryReviewPublicationCheckpoint;

    let setup = Setup::new().await;
    let run = setup.admission.run.id();
    let operation = digest(81);
    let restarted = PostgresStore::new(setup.database.pool.clone());
    assert_eq!(
      restarted
        .factory_review_publication_checkpoint(run, operation)
        .await
        .unwrap(),
      None
    );
    let mut checkpoint = FactoryReviewPublicationCheckpoint {
      review: octacity_server_factory::FactorySafeText::new("23").unwrap(),
      retry_at: None,
    };
    setup
      .postgres
      .save_factory_review_publication_checkpoint(run, operation, &checkpoint)
      .await
      .unwrap();
    checkpoint.retry_at = Some(time(1_234_567));
    restarted
      .save_factory_review_publication_checkpoint(run, operation, &checkpoint)
      .await
      .unwrap();
    let mut earlier = checkpoint.clone();
    earlier.retry_at = Some(time(10));
    setup
      .postgres
      .save_factory_review_publication_checkpoint(run, operation, &earlier)
      .await
      .unwrap();
    earlier.review = octacity_server_factory::FactorySafeText::new("24").unwrap();
    assert!(matches!(
      setup
        .postgres
        .save_factory_review_publication_checkpoint(run, operation, &earlier)
        .await,
      Err(StoreError::Conflict { .. })
    ));
    assert_eq!(
      restarted
        .factory_review_publication_checkpoint(run, operation)
        .await
        .unwrap(),
      Some(checkpoint)
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn review_summary_history_does_not_exhaust_the_run_snapshot() {
    let setup = Setup::new().await;
    let run = setup.admission.run.id();
    let kind = key("delivery.review-summary.capacity");
    let initial = FactoryOutboxRecord::pending(digest(80), run, kind.clone(), digest(81), time(10), time(10));
    let mut pending = initial.clone();
    let limit = octacity_server_store::MAX_FACTORY_RUN_SNAPSHOT_RECORDS;
    let mut ids = Vec::with_capacity(limit + 1);
    for _ in 0..=limit {
      ids.push(pending.id.as_bytes().to_vec());
      pending = FactoryOutboxRecord::retry(&pending, time(10), time(10)).unwrap();
    }
    let mut batch = setup.database.pool.begin().await.unwrap();
    sqlx::query(crate::support::project_outbox_append(
      "INSERT INTO factory_outbox_records \
         (id, operation_id, run_id, kind, input_digest, state, attempt, available_at, recorded_at) \
       SELECT id, $1, $2, $3, $4, 'pending', ordinality - 1, to_timestamp(0.01), to_timestamp(0.01) \
       FROM unnest($5::bytea[]) WITH ORDINALITY AS history(id, ordinality)",
    ))
    .bind(pending.operation_id.as_bytes().to_vec())
    .bind(run.as_uuid())
    .bind(kind.as_str())
    .bind(pending.input_digest.as_bytes().to_vec())
    .bind(ids)
    .execute(&mut *batch)
    .await
    .unwrap();
    let queue_writes: i64 = sqlx::query_scalar(
      "SELECT n_tup_ins + n_tup_upd FROM pg_stat_xact_user_tables WHERE relname = 'factory_outbox_current'",
    )
    .fetch_one(&mut *batch)
    .await
    .unwrap();
    assert_eq!(queue_writes, 1, "one journal batch projects only its last state");
    batch.commit().await.unwrap();
    let current = setup
      .postgres
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(key("summary"), time(11), time(20), 1)
          .unwrap()
          .only_kind(kind),
      )
      .await
      .unwrap()
      .pop()
      .unwrap()
      .record;
    let snapshot = setup.postgres.factory_run_snapshot(run).await.unwrap();
    assert_eq!(
      snapshot.outbox.len(),
      3,
      "admission, plus the initial and current summary rows"
    );
    assert!(snapshot.outbox.contains(&initial));
    assert!(snapshot.outbox.contains(&current));
    let history: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM factory_outbox_records WHERE operation_id=$1")
      .bind(current.operation_id.as_bytes().to_vec())
      .fetch_one(&setup.database.pool)
      .await
      .unwrap();
    assert_eq!(history, (limit + 2) as i64);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn an_outbox_claim_keeps_a_run_at_its_snapshot_capacity_readable() {
    let setup = Setup::new().await;
    let run = setup.admission.run.id();
    let kind = key("delivery.review-summary.capacity");
    // Admission has one outbox event plus its budget, lifecycle, root Flow and initial cycle.
    let count = octacity_server_store::MAX_FACTORY_RUN_SNAPSHOT_RECORDS - 5;
    let (ids, operations): (Vec<_>, Vec<_>) = (0..count)
      .map(|index| {
        let operation = FactoryDigest::content_sha256(&index.to_be_bytes());
        let pending = FactoryOutboxRecord::pending(operation, run, kind.clone(), digest(81), time(10), time(10));
        (pending.id.as_bytes().to_vec(), operation.as_bytes().to_vec())
      })
      .unzip();
    sqlx::query(crate::support::project_outbox_append(
      "INSERT INTO factory_outbox_records \
         (id, operation_id, run_id, kind, input_digest, state, attempt, available_at, recorded_at) \
       SELECT id, operation_id, $1, $2, $3, 'pending', 0, to_timestamp(0.01), to_timestamp(0.01) \
       FROM unnest($4::bytea[], $5::bytea[]) AS events(id, operation_id)",
    ))
    .bind(run.as_uuid())
    .bind(kind.as_str())
    .bind(digest(81).as_bytes().to_vec())
    .bind(ids)
    .bind(operations)
    .execute(&setup.database.pool)
    .await
    .unwrap();
    let before = setup.postgres.factory_run_snapshot(run).await.unwrap();
    assert_eq!(before.outbox.len(), count + 1);
    let claims = setup
      .postgres
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(key("summary"), time(11), time(20), 1)
          .unwrap()
          .only_kind(kind),
      )
      .await
      .unwrap();
    let after = setup.postgres.factory_run_snapshot(run).await.unwrap();
    assert_eq!(after.outbox.len(), before.outbox.len() + 1);
    assert!(after.outbox.contains(&claims[0].record));
    let cancel = octacity_server_store::testing::management_mutation(octacity_server_store::ApplyFactoryRunControl {
      run_id: run,
      expected_version: after.run.version(),
      intent: octacity_server_store::FactoryRunControlIntent::Cancel,
      idempotency_key: idempotency("cancel-run-at-snapshot-capacity"),
      requested_at: time(12),
    });
    assert!(matches!(
      octacity_server_store::FactoryRunControlStore::apply_factory_run_control(&setup.postgres, cancel).await,
      Err(StoreError::InvalidInput { .. })
    ));
    assert!(
      setup
        .postgres
        .factory_run_snapshot(run)
        .await
        .unwrap()
        .controls
        .is_empty()
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn outbox_settlement_checks_lease_after_waiting_for_the_subject_lock() {
    let setup = Setup::new().await;
    let now = setup.database.database_time_millis().await;
    let until = now + 1500;
    let first = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("dispatcher.one"), time(now), time(until), 1).unwrap())
      .await
      .unwrap()
      .pop()
      .unwrap()
      .record;
    let mut blocker = setup.database.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
      .bind(setup.admission.run.id().as_uuid())
      .execute(&mut *blocker)
      .await
      .unwrap();
    let observed = setup.database.database_time_millis().await;
    assert!(observed < until);
    let (result, release) = tokio::join!(
      setup.postgres.settle_factory_outbox(SettleFactoryOutbox {
        operation_id: first.operation_id,
        owner: first.owner.clone().unwrap(),
        fence: first.claim.unwrap().fence(),
        observed_at: time(observed),
        settlement: FactoryOutboxSettlement::Delivered,
      }),
      setup.database.release_blocker_at(blocker, until + 1, None),
    );
    release.unwrap();
    assert!(matches!(result, Err(StoreError::Conflict { .. })));
    let now = setup.database.database_time_millis().await;
    let next = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("dispatcher.two"), time(now), time(now + 10000), 1).unwrap())
      .await
      .unwrap();
    assert_eq!(next[0].record.operation_id, first.operation_id);
    assert_eq!(next[0].record.attempt, 1);
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn outbox_kind_selection_does_not_consume_another_workers_event() {
    let setup = Setup::new().await;
    let unrelated = setup
      .postgres
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(key("reporter"), time(10), time(20), 1)
          .unwrap()
          .only_kind(key("work.status.projection")),
      )
      .await
      .unwrap();
    assert!(unrelated.is_empty(), "a reporter must leave admission events pending");
    let admission = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("admission"), time(10), time(20), 1).unwrap())
      .await
      .unwrap();
    assert_eq!(admission.len(), 1);
    assert_eq!(
      admission[0].record.attempt, 0,
      "the admission worker's budget was not consumed by reporting"
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn expired_outbox_work_is_retried_and_terminal_settlement_replays() {
    let setup = Setup::new().await;
    let start = setup.database.database_time_millis().await + 60_000;
    let first = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("dispatcher.one"), time(start), time(start + 10), 1).unwrap())
      .await
      .unwrap()
      .pop()
      .unwrap();
    let second = setup
      .postgres
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(key("dispatcher.two"), time(start + 10), time(start + 20), 1).unwrap(),
      )
      .await
      .unwrap()
      .pop()
      .unwrap();
    assert_eq!(second.record.operation_id, first.record.operation_id);
    assert_eq!(second.record.attempt, 1);
    assert!(matches!(
      setup
        .postgres
        .settle_factory_outbox(SettleFactoryOutbox {
          operation_id: first.record.operation_id,
          owner: key("dispatcher.one"),
          fence: first.record.claim.unwrap().fence(),
          observed_at: time(start + 11),
          settlement: FactoryOutboxSettlement::Delivered,
        })
        .await,
      Err(StoreError::Conflict { .. })
    ));
    let settlement = SettleFactoryOutbox {
      operation_id: second.record.operation_id,
      owner: key("dispatcher.two"),
      fence: second.record.claim.unwrap().fence(),
      observed_at: time(start + 11),
      settlement: FactoryOutboxSettlement::Delivered,
    };
    let delivered = setup.postgres.settle_factory_outbox(settlement.clone()).await.unwrap();
    assert_eq!(
      setup.postgres.settle_factory_outbox(settlement).await.unwrap(),
      delivered
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn an_uncertain_outbox_write_cannot_be_authorized_again_after_takeover() {
    let setup = Setup::new().await;
    let now = sqlx::query_scalar::<_, i64>("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
      .fetch_one(&setup.database.pool)
      .await
      .unwrap();
    let until = now + 10_000;
    let first = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("dispatcher.one"), time(now), time(until), 1).unwrap())
      .await
      .unwrap()
      .pop()
      .unwrap()
      .record;
    let (a, b) = tokio::join!(
      setup.postgres.reserve_factory_outbox_write(&first, time(now)),
      setup.postgres.reserve_factory_outbox_write(&first, time(now)),
    );
    assert_ne!(a.unwrap(), b.unwrap());
    let restarted = PostgresStore::new(setup.database.pool.clone());
    let second = restarted
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(key("dispatcher.two"), time(until), time(until + 10_000), 1).unwrap(),
      )
      .await
      .unwrap()
      .pop()
      .unwrap()
      .record;
    assert_eq!(first.operation_id, second.operation_id);
    assert!(
      !restarted
        .reserve_factory_outbox_write(&second, time(until + 1))
        .await
        .unwrap()
    );
    assert!(matches!(
      restarted.reserve_factory_outbox_write(&first, time(until + 1)).await,
      Err(StoreError::Conflict { .. })
    ));
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn outbox_write_reservation_keeps_its_permit_when_a_waiting_claim_expires() {
    let setup = Setup::new().await;
    let pool = &setup.database.pool;
    let db_now = || async {
      sqlx::query_scalar::<_, i64>("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
        .fetch_one(pool)
        .await
        .unwrap()
    };
    let now = db_now().await;
    let until = now + 1500;
    let first = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("dispatcher.one"), time(now), time(until), 1).unwrap())
      .await
      .unwrap()
      .pop()
      .unwrap()
      .record;

    let mut blocker = pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
      .bind(setup.admission.run.id().as_uuid())
      .execute(&mut *blocker)
      .await
      .unwrap();
    let stale_at = db_now().await;
    assert!(stale_at < until);
    {
      let stale = setup.postgres.reserve_factory_outbox_write(&first, time(stale_at));
      tokio::pin!(stale);
      assert!(
        tokio::time::timeout(std::time::Duration::from_millis(50), &mut stale)
          .await
          .is_err()
      );
      sqlx::query(
        "SELECT pg_sleep(GREATEST(0, ($1::double precision / 1000.0) - EXTRACT(EPOCH FROM clock_timestamp())))",
      )
      .bind(until + 1)
      .execute(&mut *blocker)
      .await
      .unwrap();
      blocker.commit().await.unwrap();
      assert!(matches!(stale.await, Err(StoreError::Conflict { .. })));
    }

    let now = db_now().await;
    let next = setup
      .postgres
      .claim_factory_outbox(ClaimFactoryOutbox::new(key("dispatcher.two"), time(now), time(now + 10_000), 1).unwrap())
      .await
      .unwrap()
      .pop()
      .unwrap()
      .record;
    assert_eq!(next.operation_id, first.operation_id);
    assert!(
      setup
        .postgres
        .reserve_factory_outbox_write(&next, time(now))
        .await
        .unwrap()
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn subscription_usage_preserves_unknown_cost_and_known_subtotal_after_restart() {
    let setup = Setup::new().await;
    let claimed = claim(&setup.admission.run, "worker.subscription", 30, 10, 100);
    setup.postgres.claim_factory_run(claimed.clone()).await.unwrap();
    let mut request = transition(
      &setup.admission,
      &claimed.record,
      20,
      "factory.subscription",
      "dispatch.accepted",
    );
    let usage: BudgetUsage = serde_json::from_value(serde_json::json!({
      "attempts":1,"elapsed_millis":2,"tokens":3,"output_bytes":5,
      "cost_micro_units":{"status":"unknown","known_micro_units":4}
    }))
    .unwrap();
    request.budget = FactoryBudgetRecord::new(setup.admission.run.id(), request.next_run.version(), usage, time(20));
    request.current.budget_id = request.budget.id;
    setup.postgres.commit_factory_run_transition(request).await.unwrap();
    let restarted = PostgresStore::new(setup.database.pool.clone());
    let snapshot = restarted.factory_run_snapshot(setup.admission.run.id()).await.unwrap();
    let retained = snapshot
      .budgets
      .iter()
      .find(|record| record.id == snapshot.current.budget_id)
      .unwrap();
    assert_eq!(retained.usage, usage);
    assert_eq!(
      serde_json::to_value(retained.usage).unwrap()["cost_micro_units"],
      serde_json::json!({"status":"unknown","known_micro_units":4})
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn transition_commits_all_authority_or_rolls_everything_back() {
    let setup = Setup::new().await;
    let transition_claim = claim(&setup.admission.run, "worker.transition", 30, 10, 100);
    setup
      .postgres
      .claim_factory_run(transition_claim.clone())
      .await
      .unwrap();
    let outcome = setup
      .postgres
      .commit_factory_run_transition(transition(
        &setup.admission,
        &transition_claim.record,
        20,
        "factory.transition",
        "dispatch.accepted",
      ))
      .await
      .unwrap();
    assert_eq!(outcome.version, FactoryRunVersion::new(2).unwrap());
    let committed = setup
      .postgres
      .factory_run_snapshot(setup.admission.run.id())
      .await
      .unwrap();
    assert_eq!(committed.budgets.len(), 2);
    assert_eq!(committed.lifecycle_checkpoints.len(), 2);
    assert_eq!(
      setup
        .postgres
        .list_factory_run_diagnostics(
          octacity_server_store::ListFactoryRunDiagnostics::new(
            committed.run.id(),
            octacity_server_store::FactoryRunDiagnosticKind::Audit,
            None,
            100
          )
          .unwrap()
        )
        .await
        .unwrap()
        .items
        .len(),
      3
    );
    assert_eq!(committed.outbox.len(), 2);

    let setup = Setup::new().await;
    let rollback_claim = claim(&setup.admission.run, "worker.rollback", 40, 10, 100);
    setup.postgres.claim_factory_run(rollback_claim.clone()).await.unwrap();
    sqlx::query(
      "ALTER TABLE factory_outbox_records ADD CONSTRAINT factory_outbox_test_rollback \
       CHECK (kind <> 'rollback.fail')",
    )
    .execute(&setup.database.pool)
    .await
    .unwrap();
    let before = setup
      .postgres
      .factory_run_snapshot(setup.admission.run.id())
      .await
      .unwrap();
    assert!(
      setup
        .postgres
        .commit_factory_run_transition(transition(
          &setup.admission,
          &rollback_claim.record,
          20,
          "factory.rollback",
          "rollback.fail",
        ))
        .await
        .is_err()
    );
    assert_eq!(
      setup
        .postgres
        .factory_run_snapshot(setup.admission.run.id())
        .await
        .unwrap(),
      before
    );
    setup.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn common_node_diagnostics_round_trip_and_page_after_restart() {
    let setup = Setup::new().await;
    let claimed = claim(&setup.admission.run, "worker.history", 50, 10, 100);
    setup.postgres.claim_factory_run(claimed.clone()).await.unwrap();
    for index in 0..2 {
      let snapshot = setup
        .postgres
        .factory_run_snapshot(setup.admission.run.id())
        .await
        .unwrap();
      let admitted = &snapshot.admitted_flow;
      let root = admitted.root_run();
      let cycle = admitted.initial_cycle();
      let validated = admitted.validated().unwrap();
      let octacity_server_factory::FlowProgress::Node(node) = FlowInterpreter::new(&validated)
        .progress(root, cycle, snapshot.flow.runtime())
        .unwrap()
      else {
        panic!("fixture has another configured node");
      };
      let ownership =
        octacity_server_factory::FactoryClaimOwnership::new(claimed.record.owner.clone(), claimed.record.claim);
      let (input, attempt) = octacity_server_factory::testing::contract_node_attempt(
        &snapshot.work,
        admitted,
        snapshot.flow.runtime(),
        &snapshot.flow.data,
        node,
        octacity_server_factory::NodeAttemptId::generate(),
        ownership.clone(),
        time(10 + index * 10),
      )
      .unwrap();
      let (record, completion) = octacity_server_factory::testing::contract_node_result(
        admitted,
        &input,
        &attempt,
        key("succeeded"),
        ownership,
        time(20 + index * 10),
      )
      .unwrap();
      let mut request =
        octacity_server_store::testing::factory_flow_contract_transition(&snapshot, &claimed.record, 20 + index * 10);
      request.append.flow.attempts.push(attempt);
      request.append.flow.completions.push(completion);
      request.append.flow.data.inputs.push(input);
      request.append.flow.data.records.push(record);
      request.budget = FactoryBudgetRecord::new(
        snapshot.run.id(),
        request.next_run.version(),
        BudgetUsage {
          attempts: (index + 1) as u32,
          ..Default::default()
        },
        request.committed_at,
      );
      request.current.budget_id = request.budget.id;
      setup.postgres.commit_factory_run_transition(request).await.unwrap();
    }
    let restarted = PostgresStore::new(setup.database.pool.clone());
    let snapshot = restarted.factory_run_snapshot(setup.admission.run.id()).await.unwrap();
    assert_eq!(snapshot.flow.data.inputs.len(), 2);
    assert_eq!(snapshot.flow.data.records.len(), 2);
    for (kind, mut expected) in [
      (
        FactoryRunDiagnosticKind::NodeAttempt,
        snapshot
          .flow
          .attempts
          .into_iter()
          .map(|node| FactoryRunDiagnosticRecord::NodeAttempt(Box::new(node)))
          .collect::<Vec<_>>(),
      ),
      (
        FactoryRunDiagnosticKind::NodeAttemptCompletion,
        snapshot
          .flow
          .completions
          .into_iter()
          .map(|node| FactoryRunDiagnosticRecord::NodeAttemptCompletion(Box::new(node)))
          .collect::<Vec<_>>(),
      ),
    ] {
      expected.sort_by_key(FactoryRunDiagnosticRecord::cursor);
      let first = restarted
        .list_factory_run_diagnostics(ListFactoryRunDiagnostics::new(snapshot.run.id(), kind, None, 1).unwrap())
        .await
        .unwrap();
      assert_eq!(first.items, vec![expected[0].clone()]);
      let last = restarted
        .list_factory_run_diagnostics(ListFactoryRunDiagnostics::new(snapshot.run.id(), kind, first.next, 1).unwrap())
        .await
        .unwrap();
      assert_eq!(last.items, vec![expected[1].clone()]);
      assert!(last.next.is_none());
    }
    setup.cleanup().await;
  }

  struct Setup {
    database: TestDatabase,
    postgres: PostgresStore,
    admission: AdmitFactoryWork,
  }

  impl Setup {
    async fn new() -> Self {
      Self::with_capacity(20).await
    }

    async fn with_capacity(max_runs: u32) -> Self {
      Self::with_database(TestDatabase::migrated().await, max_runs).await
    }

    async fn with_database(database: TestDatabase, max_runs: u32) -> Self {
      let postgres = PostgresStore::new(database.pool.clone());
      let owner_project_id = project_id(uuid::Uuid::new_v4().as_u128());
      let foreign_project_id = project_id(uuid::Uuid::new_v4().as_u128());
      seed_projects(&database.pool, owner_project_id, foreign_project_id).await;
      let mut fixture = fixture(owner_project_id);
      fixture.draft.wip_limits = FactoryWipLimits::new(max_runs, 20).unwrap();
      let configuration_id = configuration_id(uuid::Uuid::new_v4().as_u128());
      let configuration = FactoryConfiguration::publish(
        configuration_id,
        FactoryConfigurationVersion::INITIAL,
        owner_project_id,
        digest(20),
        fixture.draft.clone(),
        &fixture.choices,
      )
      .unwrap();
      postgres
        .create_factory_configuration(management_mutation_with_request(
          CreateFactoryConfiguration {
            intent: FactoryConfigurationMutationIntent::Create {
              id: configuration_id,
              project_id: owner_project_id,
              definition_digest: digest(20),
              draft: fixture.draft,
            },
            configuration: configuration.clone(),
            idempotency_key: idempotency("factory-run-configuration"),
            published_at: time(1),
          },
          "factory-run-configuration",
        ))
        .await
        .unwrap();
      let repository = repository(owner_project_id, repository_id(uuid::Uuid::new_v4().as_u128()));
      seed_repository(&database.pool, &repository).await;
      let admission = admission_from_configuration(
        uuid::Uuid::new_v4().as_u128(),
        uuid::Uuid::new_v4().as_u128(),
        &format!("work-{}", uuid::Uuid::new_v4()),
        2,
        &configuration,
        &repository,
      );
      postgres
        .admit_factory_work(management_mutation_with_request(
          admission.clone(),
          "factory-run-admission",
        ))
        .await
        .unwrap();
      Self {
        database,
        postgres,
        admission,
      }
    }

    async fn pool_run(
      &self,
      index: usize,
      settings: octacity_server_factory::FlowPoolSettings,
      reservation: BudgetLimit,
    ) -> AdmitFactoryWork {
      let project = self.admission.run.subject().project_id();
      let mut fixture = fixture(project);
      fixture.draft = octacity_server_factory::testing::with_contract_pool(fixture.draft, settings, reservation);
      let configuration_id = configuration_id(4000 + index as u128);
      let configuration = FactoryConfiguration::publish(
        configuration_id,
        FactoryConfigurationVersion::INITIAL,
        project,
        digest(20),
        fixture.draft.clone(),
        &fixture.choices,
      )
      .unwrap();
      self
        .postgres
        .create_factory_configuration(management_mutation_with_request(
          CreateFactoryConfiguration {
            intent: FactoryConfigurationMutationIntent::Create {
              id: configuration_id,
              project_id: project,
              definition_digest: digest(20),
              draft: fixture.draft,
            },
            configuration: configuration.clone(),
            idempotency_key: idempotency(&format!("pool-config-{index}")),
            published_at: time(1),
          },
          format!("pool-config-{index}"),
        ))
        .await
        .unwrap();
      let repo = repository(
        project,
        self.admission.run.subject().repository().unwrap().repository_id(),
      );
      let admission = admission_from_configuration(
        800 + index as u128,
        900 + index as u128,
        &format!("configured-pool-{index}"),
        2,
        &configuration,
        &repo,
      );
      self
        .postgres
        .admit_factory_work(management_mutation_with_request(
          admission.clone(),
          format!("configured-pool-{index}"),
        ))
        .await
        .unwrap();
      admission
    }

    async fn cleanup(self) {
      self.database.cleanup().await;
    }
  }

  fn claim(run: &FactoryRun, owner: &str, fence: u8, claimed_at: i64, expires_at: i64) -> ClaimFactoryRun {
    let claim = FactoryClaim::new(
      FactoryClaimFence::new(digest(fence)),
      time(claimed_at),
      time(expires_at),
    )
    .unwrap();
    let record = FactoryRunClaimRecord::new(run.id(), key(owner), claim);
    ClaimFactoryRun {
      run_id: run.id(),
      expected_version: run.version(),
      audit: audit(run.id(), "factory.claimed", fence.wrapping_add(1), claimed_at),
      record,
    }
  }

  fn transition(
    admission: &AdmitFactoryWork,
    claim: &FactoryRunClaimRecord,
    committed_at: i64,
    operation: &str,
    outbox_kind: &str,
  ) -> CommitFactoryRunTransition {
    let version = FactoryRunVersion::new(2).unwrap();
    let budget = FactoryBudgetRecord::new(
      admission.run.id(),
      version,
      BudgetUsage {
        attempts: 1,
        elapsed_millis: 2,
        tokens: 3,
        cost_micro_units: 4.into(),
        output_bytes: 5,
      },
      time(committed_at),
    );
    let lifecycle_checkpoint = FactoryLifecycleCheckpoint::new(
      admission.run.id(),
      version,
      FactoryLifecycleProgress::FlowRunning {
        root: admission.flow.root_run().id(),
      },
      false,
      time(committed_at),
    );
    let current = octacity_server_store::FactoryRunCurrentProjection {
      budget_id: budget.id,
      lifecycle_checkpoint_id: lifecycle_checkpoint.id,
    };
    let next_run = FactoryRun::restore(
      admission.run.id(),
      admission.run.configuration().clone(),
      &admission.work,
      admission.run.subject().repository().unwrap().clone(),
      FactoryRunState::Running,
      version,
    )
    .unwrap();
    CommitFactoryRunTransition {
      run_id: admission.run.id(),
      expected_version: FactoryRunVersion::INITIAL,
      claim_id: claim.id,
      owner: claim.owner.clone(),
      fence: claim.claim.fence(),
      release_publication_write: None,
      committed_at: time(committed_at),
      next_run,
      budget,
      lifecycle_checkpoint,
      append: FactoryRunHistoryAppend::default(),
      current,
      audit: audit(admission.run.id(), operation, 70, committed_at),
      outbox: vec![FactoryOutboxRecord::pending(
        digest(71),
        admission.run.id(),
        key(outbox_kind),
        digest(72),
        time(committed_at),
        time(committed_at),
      )],
    }
  }

  fn audit(run_id: FactoryRunId, operation: &str, value: u8, recorded_at: i64) -> FactoryAuditFact {
    FactoryAuditFact::new(
      run_id,
      AuditActorKind::Worker,
      Some(digest(value)),
      key(operation),
      digest(value.wrapping_add(1)),
      key("accepted"),
      time(recorded_at),
    )
  }
}

use support::factory_build::seed_factory_build;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn empty_factory_visibility_does_not_resolve_a_missing_project() {
  let database = TestDatabase::migrated().await;
  let postgres = PostgresStore::new(database.pool.clone());
  let memory = InMemoryFactoryConfigurationStore::new();
  let project = ProjectId::generate();
  for store in [&postgres as &dyn octacity_server_store::FactoryDiscoveryStore, &memory] {
    let runs = store
      .list_factory_runs(
        ListFactoryRuns::new(
          Some(project),
          FactoryRunFilter::default(),
          None,
          1,
          FactoryRunListVisibility::none(),
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(runs.total, 0);
    assert!(runs.items.is_empty());
    assert!(runs.next_cursor.is_none());
    let configurations = store
      .list_project_factory_configurations(
        ListProjectFactoryConfigurations::new(project, None, 1, FactoryConfigurationListVisibility::none()).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(configurations.total, 0);
    assert!(configurations.items.is_empty());
    assert!(configurations.next_cursor.is_none());
  }
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires explicitly configured disposable PostgreSQL service"]
async fn diagnostic_snapshot_reads_do_not_wait_for_a_run_writer() {
  use octacity_server_store::FactoryRunStore as _;
  let database = TestDatabase::migrated().await;
  let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let (store, _) = seed_projection_admission(&database, &fixture.admission).await;
  let run_id = fixture.admission.run.id();
  let before = store.factory_run_snapshot(run_id).await.unwrap();
  let mut writer = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE")
    .bind(run_id.as_uuid())
    .execute(&mut *writer)
    .await
    .unwrap();
  let read = tokio::time::timeout(std::time::Duration::from_secs(2), store.factory_run_snapshot(run_id)).await;
  writer.rollback().await.unwrap();
  database.cleanup().await;
  let snapshot = read
    .expect("a diagnostic read must not wait for the Run writer")
    .unwrap();
  assert_eq!(snapshot, before, "readers see the consistent committed Run history");
}

async fn seed_projection_admission(
  database: &TestDatabase,
  admission: &octacity_server_store::PublishedFactoryAdmission,
) -> (PostgresStore, PublishedRepository) {
  let (postgres, repository) = seed_projection_configuration(database, admission).await;
  let work = &admission.work;
  postgres
    .admit_factory_work(management_mutation_with_request(
      AdmitFactoryWork {
        incoming: None,
        probe: FactoryAdmissionProbe {
          source_scope: FactoryWorkSourceScope {
            source: key("manual"),
            security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
          },
          external_identity: work.external_identity().clone(),
          intent_digest: digest(1),
          idempotency_key: idempotency(&format!("generic-node-intake-{}", work.id())),
        },
        repository_version: Some(repository.version),
        work: work.clone(),
        run: admission.run.clone(),
        flow: admission.flow.clone(),
        admitted_at: time(1),
      },
      "generic-node-intake",
    ))
    .await
    .unwrap();
  (postgres, repository)
}

async fn seed_projection_configuration(
  database: &TestDatabase,
  admission: &octacity_server_store::PublishedFactoryAdmission,
) -> (PostgresStore, PublishedRepository) {
  let (store, repository, request) = projection_configuration(database, admission).await;
  store
    .create_factory_configuration(management_mutation_with_request(request, "generic-node-configuration"))
    .await
    .unwrap();
  (store, repository)
}

async fn seed_legacy_projection_configuration(
  database: &TestDatabase,
  admission: &octacity_server_store::PublishedFactoryAdmission,
) -> (PostgresStore, PublishedRepository) {
  let (store, repository, request) = projection_configuration(database, admission).await;
  support::legacy_factory_admission::seed_configuration(&database.pool, &request.configuration).await;
  (store, repository)
}

async fn projection_configuration(
  database: &TestDatabase,
  admission: &octacity_server_store::PublishedFactoryAdmission,
) -> (PostgresStore, PublishedRepository, CreateFactoryConfiguration) {
  projection_configuration_with_draft(database, admission, |draft| draft).await
}

async fn projection_configuration_with_draft(
  database: &TestDatabase,
  admission: &octacity_server_store::PublishedFactoryAdmission,
  configure: impl FnOnce(
    octacity_server_factory::FactoryConfigurationDraft,
  ) -> octacity_server_factory::FactoryConfigurationDraft,
) -> (PostgresStore, PublishedRepository, CreateFactoryConfiguration) {
  use octacity_server_factory::FactoryFlowConfiguration;
  let postgres = PostgresStore::new(database.pool.clone());
  let work = &admission.work;
  let project = work.subject().project_id();
  seed_projects(&database.pool, project, ProjectId::generate()).await;
  let repository = repository(project, work.subject().repository().unwrap().repository_id());
  seed_repository(&database.pool, &repository).await;
  let mut configured = fixture(project);
  configured.draft.wip_limits = admission.flow.wip_limits();
  configured.draft.flow = Some(
    FactoryFlowConfiguration::new(
      admission.flow.closure().clone(),
      admission.flow.limits().clone(),
      admission.flow.data_schemas().to_vec(),
      Default::default(),
    )
    .unwrap(),
  );
  configured.draft = configure(configured.draft);
  let selection_choices = octacity_server_store::testing::factory_profile_selection_capabilities(&admission.flow);
  let mut entries = configured.choices.entries();
  let selection_entries = selection_choices.entries();
  entries.references.extend(selection_entries.references);
  entries
    .build_configurations
    .extend(selection_entries.build_configurations);
  let mut choices = octacity_server_factory::FactoryConfigurationChoices::try_new(entries).unwrap();
  for (alias, capability) in selection_choices.role_profile_capabilities() {
    choices = choices
      .with_role_profile_capability(alias.clone(), capability.clone())
      .unwrap();
  }
  let configuration = FactoryConfiguration::publish(
    work.configuration().id(),
    work.configuration().version(),
    project,
    work.configuration().definition_digest(),
    configured.draft.clone(),
    &choices,
  )
  .unwrap();
  let request = CreateFactoryConfiguration {
    idempotency_key: idempotency(&format!("generic-node-configuration-{}", work.id())),
    published_at: time(0),
    intent: FactoryConfigurationMutationIntent::Create {
      id: configuration.reference().id(),
      project_id: project,
      definition_digest: configuration.reference().definition_digest(),
      draft: configured.draft,
    },
    configuration,
  };
  (postgres, repository, request)
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn profile_selections_survive_restart_without_execution() {
  use octacity_server_factory::*;
  use octacity_server_store::testing::{
    factory_flow_contract_transition, factory_profile_selection_capabilities,
    factory_profile_selection_failure_contract_fixture,
  };
  use octacity_server_store::*;
  let rule = |path: &str| {
    serde_json::from_value(serde_json::json!({"mode":"rules","rules":[{
    "when":{"operation":"exists","operand":{"source":"path","path":path}},"candidate":"advanced"
  }],"otherwise":"baseline"}))
    .unwrap()
  };
  let manual = FlowProfileSelectionFailure::ManualSelection;
  let reserve = FlowProfileSelectionFailure::ReserveProfile {
    candidate: key("specialized"),
  };
  for (policy, failure, recover, available, candidate, admission_override) in [
    (
      FlowProfileSelectionPolicy::Manual { candidate: None },
      manual.clone(),
      false,
      false,
      None,
      None,
    ),
    (
      FlowProfileSelectionPolicy::Manual {
        candidate: Some(key("specialized")),
      },
      manual.clone(),
      false,
      false,
      Some("specialized"),
      None,
    ),
    (rule("/count"), manual.clone(), false, false, Some("advanced"), None),
    (rule("/complexity"), manual.clone(), false, false, None, None),
    (rule("/complexity"), manual.clone(), true, false, None, None),
    (
      rule("/complexity"),
      reserve.clone(),
      true,
      true,
      Some("specialized"),
      None,
    ),
    (rule("/complexity"), reserve, true, false, None, None),
    (
      rule("/count"),
      manual,
      false,
      false,
      Some("specialized"),
      Some("specialized"),
    ),
  ] {
    let database = TestDatabase::migrated().await;
    let (mut admission, mut input, ownership) = factory_profile_selection_failure_contract_fixture(policy, failure);
    if let Some(candidate) = admission_override {
      let node = &admission.flow.closure().definitions()[0].nodes()[0];
      let overrides = vec![FlowProfileAdmissionOverride {
        stage: FlowStageAddress {
          root: admission.flow.closure().root(),
          calls: vec![],
          node: node.key().clone(),
        },
        profile: node.profile_selection().unwrap().candidates[&key(candidate)]
          .profile
          .reference()
          .clone(),
      }]
      .try_into()
      .unwrap();
      admission.work = admission
        .work
        .clone()
        .with_profile_overrides(overrides, admission.flow.closure())
        .unwrap();
      input = FlowNodeInput::new(
        &admission.work,
        &admission.flow,
        admission.flow.root_run(),
        admission.flow.initial_cycle(),
        node.key().clone(),
        input.payload().clone(),
      )
      .unwrap();
    }
    let (store, _) = seed_projection_admission(&database, &admission).await;
    let run = admission.run.id();
    let claim = FactoryRunClaimRecord::new(run, ownership.owner().clone(), ownership.claim());
    store
      .claim_factory_run(ClaimFactoryRun {
        run_id: run,
        expected_version: admission.run.version(),
        record: claim.clone(),
        audit: FactoryAuditFact::new(
          run,
          AuditActorKind::Worker,
          None,
          key("factory.claimed"),
          digest(1),
          key("accepted"),
          claim.claim.claimed_at(),
        ),
      })
      .await
      .unwrap();
    let snapshot = store.factory_run_snapshot(run).await.unwrap();
    let selection = FlowProfileSelectionRecord::select(&input, &admission.flow, time(11)).unwrap();
    let choices = available.then(|| factory_profile_selection_capabilities(&admission.flow));
    let selection = if recover {
      selection.recover(&input, &admission.flow, choices.as_ref()).unwrap()
    } else {
      selection
    };
    assert_eq!(selection.recovery().is_some(), recover);
    assert_eq!(selection.candidate().map(FactoryKey::as_str), candidate);
    let mut transition = factory_flow_contract_transition(&snapshot, &claim, 11);
    transition.append.flow.data.inputs.push(input.clone());
    transition.append.flow.data.profile_selections.push(selection.clone());
    store.commit_factory_run_transition(transition).await.unwrap();
    let restored = PostgresStore::new(database.pool.clone())
      .factory_run_snapshot(run)
      .await
      .unwrap();
    assert_eq!(restored.flow.data.profile_selections, vec![selection]);
    assert_eq!(restored.work, admission.work);
    assert_eq!(restored.flow.data.inputs, vec![input]);
    assert!(restored.flow.attempts.is_empty());
    assert!(restored.flow.data.build_intents.is_empty());
    assert_eq!(restored.budgets.last().unwrap().usage, BudgetUsage::default());
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn live_profile_control_survives_response_loss_and_restart() {
  use octacity_server_store::testing::{factory_profile_selection_contract_fixture, verify_factory_profile_control};
  use octacity_server_store::{FactoryRunControlStore, FactoryRunStore, MutationDisposition};
  let database = TestDatabase::migrated().await;
  let (admission, input, ownership) = factory_profile_selection_contract_fixture(None);
  let (store, _) = seed_projection_admission(&database, &admission).await;
  let (request, accepted) = verify_factory_profile_control(&store, &admission, &input, &ownership).await;
  let before = store.factory_run_snapshot(admission.run.id()).await.unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  assert_eq!(
    before,
    restarted.factory_run_snapshot(admission.run.id()).await.unwrap()
  );
  let replay = restarted.apply_factory_run_control(request).await.unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.version, accepted.version);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn profile_supersession_and_races_recover_the_same_shared_journal() {
  use octacity_server_store::{FactoryRunStore, testing::*};
  for case in 0..6 {
    let database = TestDatabase::migrated().await;
    let (admission, input, ownership) = if case >= 4 {
      factory_profile_recovery_race_contract_fixture()
    } else {
      factory_profile_supersession_contract_fixture()
    };
    let (store, _) = seed_projection_admission(&database, &admission).await;
    match case {
      0 => verify_factory_profile_supersession(&store, &admission, &input, &ownership).await,
      1 => verify_factory_profile_selection_fencing(&store, &admission, &input, &ownership).await,
      2 | 3 => verify_factory_profile_dispatch_race(&store, &admission, &input, &ownership, case == 3).await,
      _ => verify_factory_profile_automatic_race(&store, &admission, &input, &ownership, case == 5).await,
    }
    let before = store.factory_run_snapshot(admission.run.id()).await.unwrap();
    let restarted = PostgresStore::new(database.pool.clone());
    assert_eq!(
      before,
      restarted.factory_run_snapshot(admission.run.id()).await.unwrap()
    );
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn profile_wait_controls_preserve_closed_bounds_after_restart() {
  use octacity_server_store::{FactoryRunStore, testing::*};
  let database = TestDatabase::migrated().await;
  let (admission, input, ownership) = factory_profile_selection_contract_fixture(None);
  let (store, _) = seed_projection_admission(&database, &admission).await;
  verify_factory_profile_wait_controls(&store, &admission, &input, &ownership).await;
  let before = store.factory_run_snapshot(admission.run.id()).await.unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  assert_eq!(
    before,
    restarted.factory_run_snapshot(admission.run.id()).await.unwrap()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn deleted_agents_cannot_receive_new_live_profile_choices_and_keep_run_history() {
  use octacity_server_store::testing::factory_profile_selection_contract_fixture;
  let database = TestDatabase::migrated().await;
  let (admission, input, ownership) = factory_profile_selection_contract_fixture(None);
  let (store, _) = seed_projection_admission(&database, &admission).await;
  octacity_server_store::testing::verify_factory_role_deletion_blocks_live_selection(
    &store, &admission, &input, &ownership,
  )
  .await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn deleted_agents_cannot_receive_new_automatic_profile_choices() {
  let database = TestDatabase::migrated().await;
  let (admission, input, ownership) =
    octacity_server_store::testing::factory_profile_selection_contract_fixture(Some("baseline"));
  let (store, _) = seed_projection_admission(&database, &admission).await;
  octacity_server_store::testing::verify_factory_role_deletion_blocks_automatic_selection(
    &store, &admission, &input, &ownership,
  )
  .await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn repository_free_admission_persists_and_replays_without_repository_rows() {
  assert_project_input_admission(false).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn per_step_code_pins_survive_postgres_restart_snapshot_and_identity_recovery() {
  assert_project_input_admission(true).await;
}

async fn assert_project_input_admission(with_code: bool) {
  use octacity_server_store::FactoryRunStore as _;
  let database = TestDatabase::migrated().await;
  let postgres = PostgresStore::new(database.pool.clone());
  let project = ProjectId::generate();
  seed_projects(&database.pool, project, ProjectId::generate()).await;
  let mut fixture = fixture(project);
  let pins = if with_code {
    use octacity_server_factory::{
      FactoryFlowConfiguration, FlowCodePin, FlowDefinition, FlowDefinitionInput, PinnedFlowDefinitionClosure,
    };
    let repository = repository(project, RepositoryId::generate());
    seed_repository(&database.pool, &repository).await;
    let flow = fixture.draft.flow.as_ref().unwrap();
    let original = flow.closure.definition(flow.closure.root()).unwrap();
    let nodes = original
      .nodes()
      .iter()
      .enumerate()
      .map(|(index, node)| {
        let mut wire = serde_json::to_value(node).unwrap();
        wire["code"] = if index == 0 {
          serde_json::json!({
            "kind":"source","source":"reviewed","access":"read_only",
            "scope":{"kind":"repository"},"revision":{"kind":"admitted_base"}
          })
        } else {
          serde_json::json!({"kind":"none"})
        };
        serde_json::from_value(wire).unwrap()
      })
      .collect();
    let root = FlowDefinition::new(FlowDefinitionInput {
      id: original.reference().id(),
      version: original.reference().version(),
      input_schema: original.input_schema().cloned(),
      entry: original.entry().clone(),
      nodes,
      transitions: original.transitions().to_vec(),
      terminals: original.terminals().to_vec(),
      context_projections: original.context_projections().to_vec(),
      data_projections: original.data_projections().to_vec(),
      execution: original.execution().clone(),
    })
    .unwrap()
    .with_code_sources(
      serde_json::from_value(serde_json::json!({"reviewed":{
        "repository":{"project_id":project,"id":repository.id,"version":repository.version,
        "definition_digest":FactoryDigest::content_sha256(&serde_json::to_vec(&repository.definition).unwrap())},
        "selection":{"kind":"default_reference"},"access":"read_only","scope":{"kind":"repository"}
      }}))
      .unwrap(),
    )
    .unwrap();
    let pins = vec![FlowCodePin {
      definition: root.reference(),
      source: key("reviewed"),
      subject: ExactSubject::new(project, repository.id, "frozen-before-admission".parse().unwrap()),
    }];
    fixture.draft.flow = Some(
      FactoryFlowConfiguration::new(
        PinnedFlowDefinitionClosure::new(root.reference(), vec![root]).unwrap(),
        flow.limits.clone(),
        flow.data_schemas.clone(),
        flow.pools.clone(),
      )
      .unwrap(),
    );
    pins
  } else {
    vec![]
  };
  let configuration = FactoryConfiguration::publish(
    FactoryConfigurationId::generate(),
    FactoryConfigurationVersion::INITIAL,
    project,
    digest(20),
    fixture.draft.clone(),
    &fixture.choices,
  )
  .unwrap();
  postgres
    .create_factory_configuration(management_mutation_with_request(
      CreateFactoryConfiguration {
        intent: FactoryConfigurationMutationIntent::Create {
          id: configuration.reference().id(),
          project_id: project,
          definition_digest: configuration.reference().definition_digest(),
          draft: fixture.draft,
        },
        configuration: configuration.clone(),
        idempotency_key: idempotency("project-input-config"),
        published_at: time(1),
      },
      "project-input-config",
    ))
    .await
    .unwrap();
  let selected = postgres
    .factory_admission_context(octacity_server_store::ReadFactoryAdmissionContext {
      project_id: project,
      configuration_id: configuration.reference().id(),
      configuration_version: configuration.reference().version(),
      repository_id: None,
      repository_version: None,
    })
    .await
    .expect("Project/input admission must not look up a Repository");
  assert_eq!(selected.configuration.configuration, configuration);
  assert!(selected.repository.is_none());
  let artifacts = WorkArtifacts::new(artifact(90), artifact(91), vec![]).unwrap();
  let work = WorkEnvelope::new(
    WorkEnvelopeId::generate(),
    configuration.reference().clone(),
    ExternalWorkIdentity::new("manual/project-input").unwrap(),
    octacity_server_factory::WorkSubject::project_input(project, &artifacts).unwrap(),
    artifacts,
    WorkClassification::new(
      WorkPriority::new(1).unwrap(),
      RiskClass::Low,
      FactoryMetadata::default(),
    ),
  )
  .unwrap();
  let run = FactoryRun::admitted(FactoryRunId::generate(), &work);
  let request = AdmitFactoryWork {
    incoming: None,
    probe: FactoryAdmissionProbe {
      source_scope: FactoryWorkSourceScope {
        source: key("manual"),
        security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
      },
      external_identity: work.external_identity().clone(),
      intent_digest: digest(21),
      idempotency_key: idempotency("project-input-work"),
    },
    repository_version: None,
    flow: octacity_server_factory::AdmittedFlow::from_configuration(&configuration, &run)
      .unwrap()
      .with_code_pins(pins, project)
      .unwrap(),
    work,
    run,
    admitted_at: time(2),
  };
  let admitted = postgres
    .admit_factory_work(management_mutation_with_request(request.clone(), "project-input-work"))
    .await
    .unwrap();
  let reread = PostgresStore::new(database.pool.clone());
  let replay = reread.replay_factory_admission(&request.probe).await.unwrap().unwrap();
  assert_eq!(admitted.admission, replay.admission);
  let snapshot = reread.factory_run_snapshot(request.run.id()).await.unwrap();
  assert_eq!(snapshot.work, request.work);
  assert_eq!(snapshot.run, request.run);
  assert_eq!(
    snapshot.admitted_flow, request.flow,
    "snapshot must retain exact resource revisions"
  );
  let recovered = reread
    .recover_factory_admission(&FactoryAdmissionIdentity {
      source_scope: request.probe.source_scope.clone(),
      external_identity: request.work.external_identity().clone(),
    })
    .await
    .unwrap()
    .unwrap();
  assert_eq!(
    recovered.flow, request.flow,
    "identity recovery must not reconstruct unpinned resources"
  );
  let mut conflicting = request.probe;
  conflicting.intent_digest = digest(22);
  assert!(reread.replay_factory_admission(&conflicting).await.is_err());
  database.cleanup().await;
}
