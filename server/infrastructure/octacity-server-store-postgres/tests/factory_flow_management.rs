mod support;

use octacity_server_domain::{ProjectId, Timestamp};
use octacity_server_factory::FactoryFlowConfiguration;
use octacity_server_store::{
  FactoryFlowDefinitionStore as _, FlowDefinitionListVisibility, IdempotencyKey, MutationDisposition,
  PublishFactoryFlowDefinition, PublishedFactoryFlowDefinition,
  testing::{factory_node_journal_contract_fixture, management_mutation_with_request},
};
use octacity_server_store_postgres::PostgresStore;
use support::TestDatabase;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn deleted_subflow_blocks_new_parent_publication_but_preserves_history_and_replay() {
  use octacity_server_factory::FactoryDigest;
  use octacity_server_store::{
    DeleteFactoryDefinition, FactoryDefinitionKind, FactoryDefinitionStore as _, ReplaceFactoryConfigurationError,
    StoreError,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id,name,version,created_at,updated_at) VALUES ($1,'parent owner',1,to_timestamp(0),to_timestamp(0))").bind(project.as_uuid()).execute(&database.pool).await.unwrap();
  let child = support::factory_configuration::fixture(project).draft.flow.unwrap();
  let parent = parent_flow(&child);
  let pending = parent_flow(&child);
  let request = |flow, key: &str| PublishFactoryFlowDefinition {
    intent_digest: FactoryDigest::content_sha256(key.as_bytes()),
    publication: PublishedFactoryFlowDefinition {
      project_id: project,
      flow,
      published_at: Timestamp::from_unix_millis(1).unwrap(),
    },
    expected_current_version: None,
    idempotency_key: IdempotencyKey::new(key).unwrap(),
  };
  let store = PostgresStore::new(database.pool.clone());
  store
    .publish_factory_flow_definition(management_mutation_with_request(
      request(child.clone(), "child"),
      "child",
    ))
    .await
    .unwrap();
  let original = request(parent, "parent");
  let published = store
    .publish_factory_flow_definition(management_mutation_with_request(original.clone(), "parent"))
    .await
    .unwrap();
  store
    .delete_factory_definition(management_mutation_with_request(
      DeleteFactoryDefinition {
        project_id: project,
        kind: FactoryDefinitionKind::Flow,
        id: child.closure.root().id().as_uuid(),
        expected_current_version: 1,
        idempotency_key: IdempotencyKey::new("delete-child").unwrap(),
        deleted_at: Timestamp::from_unix_millis(2).unwrap(),
      },
      "delete-child",
    ))
    .await
    .unwrap();
  let replay = store
    .publish_factory_flow_definition(management_mutation_with_request(original, "parent-replay"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.publication, published.publication);
  assert_eq!(
    store
      .factory_flow_definition(child.closure.root().id(), Some(child.closure.root().version()))
      .await
      .unwrap()
      .flow,
    child
  );
  assert!(
    matches!(
      store
        .publish_factory_flow_definition(management_mutation_with_request(
          request(pending, "new-parent"),
          "new-parent"
        ))
        .await,
      Err(ReplaceFactoryConfigurationError::Store(StoreError::Conflict {
        entity: octacity_server_domain::EntityKind::FlowDefinition
      }))
    ),
    "a new parent must reject an exact reference to a deleted subflow"
  );
  database.cleanup().await;
}

fn parent_flow(child: &FactoryFlowConfiguration) -> FactoryFlowConfiguration {
  use octacity_server_factory::*;
  let child_root = child.closure.definition(child.closure.root()).unwrap();
  let call = FactoryKey::new("nested").unwrap();
  let node = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: call.clone(),
    kind: FlowNodeKind::SubflowCall,
    input_schema: child_root.input_schema().cloned(),
    outcomes: child_root
      .terminals()
      .iter()
      .map(|terminal| {
        FlowOutcomeDefinition::new(
          terminal.key().clone(),
          if terminal.key().as_str() == "succeeded" {
            FlowOutcomeKind::Success
          } else {
            FlowOutcomeKind::Failure
          },
          terminal.schema().clone(),
        )
      })
      .collect(),
    budget: child_root.execution().budget(),
    permissions: child_root.execution().permissions().clone(),
    required: true,
    subflow: Some(child.closure.root()),
  })
  .unwrap();
  let parent = FlowDefinition::new(FlowDefinitionInput {
    id: FlowDefinitionId::generate(),
    version: FlowDefinitionVersion::INITIAL,
    input_schema: child_root.input_schema().cloned(),
    entry: call.clone(),
    nodes: vec![node],
    transitions: child_root
      .terminals()
      .iter()
      .map(|terminal| {
        FlowTransition::new(
          call.clone(),
          terminal.key().clone(),
          FlowTransitionTarget::Terminal(terminal.key().clone()),
        )
      })
      .collect(),
    terminals: child_root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: child_root.execution().clone(),
  })
  .unwrap();
  let reference = parent.reference();
  let mut definitions = vec![parent];
  definitions.extend_from_slice(child.closure.definitions());
  FactoryFlowConfiguration::new(
    PinnedFlowDefinitionClosure::new(reference, definitions).unwrap(),
    child.limits.clone(),
    child.data_schemas.clone(),
    child.pools.clone(),
  )
  .unwrap()
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn deleted_pipeline_is_not_selectable_but_keeps_exact_history_and_replay() {
  use octacity_server_store::{
    DeleteFactoryDefinition, FactoryDefinitionKind, FactoryDefinitionStore as _, ReplaceFactoryConfigurationError,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id,name,version,created_at,updated_at) VALUES ($1,'pipeline owner',1,to_timestamp(0),to_timestamp(0))")
    .bind(project.as_uuid()).execute(&database.pool).await.unwrap();
  let fixture = factory_node_journal_contract_fixture();
  let flow = FactoryFlowConfiguration::new(
    fixture.admission.flow.closure().clone(),
    fixture.admission.flow.limits().clone(),
    vec![fixture.schema],
    Default::default(),
  )
  .unwrap();
  let reference = flow.closure.root();
  let publication = PublishedFactoryFlowDefinition {
    project_id: project,
    flow,
    published_at: Timestamp::from_unix_millis(7).unwrap(),
  };
  let store = PostgresStore::new(database.pool.clone());
  store
    .publish_factory_flow_definition(management_mutation_with_request(
      PublishFactoryFlowDefinition {
        intent_digest: octacity_server_factory::FactoryDigest::from_bytes([9; 32]),
        publication: publication.clone(),
        expected_current_version: None,
        idempotency_key: IdempotencyKey::new("create-before-delete").unwrap(),
      },
      "create-before-delete",
    ))
    .await
    .unwrap();
  let delete = DeleteFactoryDefinition {
    project_id: project,
    kind: FactoryDefinitionKind::Flow,
    id: reference.id().as_uuid(),
    expected_current_version: 1,
    idempotency_key: IdempotencyKey::new("delete-pipeline").unwrap(),
    deleted_at: Timestamp::from_unix_millis(10).unwrap(),
  };
  let mut stale = delete.clone();
  stale.expected_current_version = 2;
  assert!(matches!(
    store
      .delete_factory_definition(management_mutation_with_request(stale, "stale"))
      .await,
    Err(ReplaceFactoryConfigurationError::PreconditionFailed)
  ));
  let mut foreign = delete.clone();
  foreign.project_id = ProjectId::generate();
  assert!(
    store
      .delete_factory_definition(management_mutation_with_request(foreign, "foreign"))
      .await
      .is_err()
  );
  let deleted = store
    .delete_factory_definition(management_mutation_with_request(delete.clone(), "delete"))
    .await
    .unwrap();
  assert_eq!(deleted.disposition, MutationDisposition::Applied);
  assert_eq!(
    store
      .list_factory_flow_definitions(project, None, 25, FlowDefinitionListVisibility::all())
      .await
      .unwrap()
      .total,
    0
  );
  assert!(store.factory_flow_definition(reference.id(), None).await.is_err());
  assert_eq!(
    store
      .factory_flow_definition(reference.id(), Some(reference.version()))
      .await
      .unwrap(),
    publication
  );
  let replay = PostgresStore::new(database.pool.clone())
    .delete_factory_definition(management_mutation_with_request(delete, "lost-ack"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.deleted_at, deleted.deleted_at);
  let next_flow = next_flow_version(&publication.flow);
  let next = PublishFactoryFlowDefinition {
    intent_digest: octacity_server_factory::FactoryDigest::from_bytes([8; 32]),
    publication: PublishedFactoryFlowDefinition {
      flow: next_flow,
      published_at: Timestamp::from_unix_millis(20).unwrap(),
      ..publication
    },
    expected_current_version: Some(reference.version()),
    idempotency_key: IdempotencyKey::new("publish-after-delete").unwrap(),
  };
  assert!(
    store
      .publish_factory_flow_definition(management_mutation_with_request(next, "publish-after-delete"))
      .await
      .is_err(),
    "a new publication cannot resurrect a deleted pipeline"
  );
  database.cleanup().await;
}

fn next_flow_version(flow: &FactoryFlowConfiguration) -> FactoryFlowConfiguration {
  use octacity_server_factory::{
    FlowDefinition, FlowDefinitionInput, FlowDefinitionVersion, PinnedFlowDefinitionClosure,
  };
  let root = flow.closure.definition(flow.closure.root()).unwrap();
  let root = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: FlowDefinitionVersion::new(2).unwrap(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: root.nodes().to_vec(),
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: root.context_projections().to_vec(),
    data_projections: root.data_projections().to_vec(),
    execution: root.execution().clone(),
  })
  .unwrap();
  FactoryFlowConfiguration::new(
    PinnedFlowDefinitionClosure::new(root.reference(), vec![root]).unwrap(),
    flow.limits.clone(),
    flow.data_schemas.clone(),
    flow.pools.clone(),
  )
  .unwrap()
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn referenced_flow_requires_removing_its_configuration_before_deletion() {
  use octacity_server_factory::{
    FactoryConfiguration, FactoryConfigurationId, FactoryConfigurationVersion, FactoryDigest,
  };
  use octacity_server_store::{
    CreateFactoryConfiguration, DeleteFactoryDefinition, FactoryConfigurationMutationIntent,
    FactoryConfigurationStore as _, FactoryDefinitionKind, FactoryDefinitionStore as _, StoreError,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id,name,version,created_at,updated_at) VALUES ($1,'owner',1,to_timestamp(0),to_timestamp(0))").bind(project.as_uuid()).execute(&database.pool).await.unwrap();
  let fixture = support::factory_configuration::fixture(project);
  let flow = fixture.draft.flow.clone().unwrap();
  let store = PostgresStore::new(database.pool.clone());
  store
    .publish_factory_flow_definition(management_mutation_with_request(
      PublishFactoryFlowDefinition {
        intent_digest: FactoryDigest::from_bytes([3; 32]),
        publication: PublishedFactoryFlowDefinition {
          project_id: project,
          flow: flow.clone(),
          published_at: Timestamp::from_unix_millis(1).unwrap(),
        },
        expected_current_version: None,
        idempotency_key: IdempotencyKey::new("flow").unwrap(),
      },
      "flow",
    ))
    .await
    .unwrap();
  let id = FactoryConfigurationId::generate();
  let configuration = FactoryConfiguration::publish(
    id,
    FactoryConfigurationVersion::INITIAL,
    project,
    FactoryDigest::from_bytes([4; 32]),
    fixture.draft.clone(),
    &fixture.choices,
  )
  .unwrap();
  store
    .create_factory_configuration(management_mutation_with_request(
      CreateFactoryConfiguration {
        intent: FactoryConfigurationMutationIntent::Create {
          id,
          project_id: project,
          definition_digest: configuration.reference().definition_digest(),
          draft: fixture.draft,
        },
        configuration,
        idempotency_key: IdempotencyKey::new("config").unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      },
      "config",
    ))
    .await
    .unwrap();
  let request = DeleteFactoryDefinition {
    project_id: project,
    kind: FactoryDefinitionKind::Flow,
    id: flow.closure.root().id().as_uuid(),
    expected_current_version: 1,
    idempotency_key: IdempotencyKey::new("remove").unwrap(),
    deleted_at: Timestamp::from_unix_millis(3).unwrap(),
  };
  assert!(matches!(
    store
      .delete_factory_definition(management_mutation_with_request(request.clone(), "referenced"))
      .await,
    Err(octacity_server_store::ReplaceFactoryConfigurationError::Store(
      StoreError::Conflict { .. }
    ))
  ));
  store
    .delete_factory_definition(management_mutation_with_request(
      DeleteFactoryDefinition {
        kind: FactoryDefinitionKind::Configuration,
        id: id.as_uuid(),
        idempotency_key: IdempotencyKey::new("remove-config").unwrap(),
        ..request.clone()
      },
      "remove-config",
    ))
    .await
    .unwrap();
  assert!(
    store
      .delete_factory_definition(management_mutation_with_request(request, "unreferenced"))
      .await
      .is_ok()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publishes_and_discovers_an_exact_immutable_flow_with_replay_after_restart() {
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id, name, version, created_at, updated_at) VALUES ($1, 'flow owner', 1, to_timestamp(0), to_timestamp(0))").bind(project.as_uuid()).execute(&database.pool).await.unwrap();
  let fixture = factory_node_journal_contract_fixture();
  let flow = FactoryFlowConfiguration::new(
    fixture.admission.flow.closure().clone(),
    fixture.admission.flow.limits().clone(),
    vec![fixture.schema],
    Default::default(),
  )
  .unwrap();
  let reference = flow.closure.root();
  let publication = PublishedFactoryFlowDefinition {
    project_id: project,
    flow,
    published_at: Timestamp::from_unix_millis(7).unwrap(),
  };
  let request = PublishFactoryFlowDefinition {
    intent_digest: octacity_server_factory::FactoryDigest::from_bytes([9; 32]),
    publication: publication.clone(),
    expected_current_version: None,
    idempotency_key: IdempotencyKey::new("flow-create").unwrap(),
  };
  let store = PostgresStore::new(database.pool.clone());
  let applied = store
    .publish_factory_flow_definition(management_mutation_with_request(request.clone(), "create-flow"))
    .await
    .unwrap();
  assert_eq!(applied.disposition, MutationDisposition::Applied);
  assert_eq!(
    store
      .factory_flow_definition(reference.id(), Some(reference.version()))
      .await
      .unwrap(),
    publication
  );
  let page = store
    .list_factory_flow_definitions(project, None, 1, FlowDefinitionListVisibility::all())
    .await
    .unwrap();
  assert_eq!(page.total, 1);
  assert_eq!(page.items, [publication]);
  assert_eq!(page.next_cursor, None);
  let replay = PostgresStore::new(database.pool.clone())
    .publish_factory_flow_definition(management_mutation_with_request(request, "replayed-flow"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.publication, applied.publication);
  let hidden = store
    .list_factory_flow_definitions(project, None, 1, FlowDefinitionListVisibility::none())
    .await
    .unwrap();
  assert_eq!(hidden.total, 0);
  assert!(hidden.items.is_empty());
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn flow_replacement_preserves_history_and_rejects_stale_versions() {
  use octacity_server_factory::{
    FlowDefinition, FlowDefinitionInput, FlowDefinitionVersion, PinnedFlowDefinitionClosure,
  };
  let database = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id, name, version, created_at, updated_at) VALUES ($1, 'flow owner', 1, to_timestamp(0), to_timestamp(0))").bind(project.as_uuid()).execute(&database.pool).await.unwrap();
  let fixture = factory_node_journal_contract_fixture();
  let flow = FactoryFlowConfiguration::new(
    fixture.admission.flow.closure().clone(),
    fixture.admission.flow.limits().clone(),
    vec![fixture.schema],
    Default::default(),
  )
  .unwrap();
  let root = flow.closure.definition(flow.closure.root()).unwrap();
  let version_two = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: FlowDefinitionVersion::new(2).unwrap(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: root.nodes().to_vec(),
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: root.context_projections().to_vec(),
    data_projections: root.data_projections().to_vec(),
    execution: root.execution().clone(),
  })
  .unwrap();
  let next = FactoryFlowConfiguration::new(
    PinnedFlowDefinitionClosure::new(version_two.reference(), vec![version_two]).unwrap(),
    flow.limits.clone(),
    flow.data_schemas.clone(),
    flow.pools.clone(),
  )
  .unwrap();
  let store = PostgresStore::new(database.pool.clone());
  let original = PublishedFactoryFlowDefinition {
    project_id: project,
    flow,
    published_at: Timestamp::from_unix_millis(1).unwrap(),
  };
  store
    .publish_factory_flow_definition(management_mutation_with_request(
      PublishFactoryFlowDefinition {
        intent_digest: octacity_server_factory::FactoryDigest::from_bytes([9; 32]),
        publication: original.clone(),
        expected_current_version: None,
        idempotency_key: IdempotencyKey::new("first").unwrap(),
      },
      "first",
    ))
    .await
    .unwrap();
  let request = PublishFactoryFlowDefinition {
    intent_digest: octacity_server_factory::FactoryDigest::from_bytes([9; 32]),
    publication: PublishedFactoryFlowDefinition {
      project_id: project,
      flow: next,
      published_at: Timestamp::from_unix_millis(2).unwrap(),
    },
    expected_current_version: Some(FlowDefinitionVersion::INITIAL),
    idempotency_key: IdempotencyKey::new("next").unwrap(),
  };
  let replaced = store
    .publish_factory_flow_definition(management_mutation_with_request(request.clone(), "next"))
    .await
    .unwrap();
  assert_eq!(
    store
      .factory_flow_definition(original.flow.closure.root().id(), None)
      .await
      .unwrap(),
    replaced.publication
  );
  assert_eq!(
    store
      .factory_flow_definition(original.flow.closure.root().id(), Some(FlowDefinitionVersion::INITIAL))
      .await
      .unwrap(),
    original
  );
  let mut stale = request.clone();
  stale.idempotency_key = IdempotencyKey::new("stale").unwrap();
  assert!(matches!(
    store
      .publish_factory_flow_definition(management_mutation_with_request(stale, "stale"))
      .await,
    Err(octacity_server_store::ReplaceFactoryConfigurationError::PreconditionFailed)
  ));
  let replay = store
    .publish_factory_flow_definition(management_mutation_with_request(request, "lost-response"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.publication, replaced.publication);
  let evidence: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM audit_facts WHERE target_kind='flow_definition'")
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!(evidence, 2);
  database.cleanup().await;
}
