//! Completed is technical state; both discovery routes retain a failed business outcome.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::{
  FactoryActionProjectionCoverage, FactoryActionProjectionQuery, FactoryActionProjectionStore,
  FactoryActionQueueStore as _, FactoryRunStore, FactoryRunSummaryDiagnostics, IssueListVisibility,
  ProjectListVisibility, ReadFactoryActionQueue, testing,
};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn unavailable_command_terminal_with_an_untrusted_schema_keeps_only_the_closed_cause_after_restart() {
  let database = TestDatabase::migrated().await;
  let mut fixture = failed_command_fixture(untrusted_schema(), false);
  fixture.observation = Some(serde_json::json!({
    "status":"environment_unavailable", "preparation_failure":"check_execution_failed",
    "public_check_failures":[{"command":"project-check","exit_code":-1,"diagnostic":"local service unavailable"}],
    "private":"protected-source-and-secret-canary"
  }));
  let (store, repository) = seed_projection_admission(&database, &fixture.admission).await;
  let build_configuration = fixture
    .admission
    .flow
    .closure()
    .definition(fixture.input.definition())
    .unwrap()
    .node(fixture.input.node())
    .unwrap()
    .build()
    .unwrap()
    .build_configuration
    .id();
  seed_factory_build(
    &database.pool,
    fixture.admission.work.subject().repository().unwrap(),
    repository.version,
    build_configuration,
    fixture.execution.build_id(),
    fixture.execution.attempt_id(),
    fixture.execution.jobs()[0],
  )
  .await;
  let restarted = PostgresStore::new(database.pool.clone());
  testing::verify_factory_node_journal_contract(&store, &restarted, &fixture).await;
  let run = fixture.admission.run.id();
  resolve_generic_node_journal(&store, run).await;
  let restarted = PostgresStore::new(database.pool.clone());
  let summary = restarted
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(summary.state, FactoryRunState::Completed);
  assert!(
    restarted
      .factory_action_projection_work(1)
      .await
      .unwrap()
      .items
      .is_empty(),
    "an archived Run does not need index work"
  );
  let action_page = restarted
    .read_factory_action_projection(FactoryActionProjectionQuery::new(run, time(10_000), None, 1).unwrap())
    .await
    .unwrap();
  assert_eq!(action_page.run_version, summary.version);
  assert_eq!(action_page.coverage, FactoryActionProjectionCoverage::Complete);
  assert!(action_page.items.is_empty());
  let memory = testing::InMemoryFactoryConfigurationStore::new();
  memory
    .seed_factory_run(
      fixture.admission.clone(),
      digest(1),
      testing::management_mutation(()).audit(),
    )
    .unwrap();
  testing::verify_factory_node_journal_contract(&memory, &memory, &fixture).await;
  resolve_generic_node_journal(&memory, run).await;
  assert!(memory.factory_action_projection_work(1).await.unwrap().items.is_empty());
  for store in [&memory as &dyn FactoryActionProjectionStore, &restarted] {
    let page = store
      .read_factory_action_projection(FactoryActionProjectionQuery::new(run, time(10_001), None, 1).unwrap())
      .await
      .unwrap();
    assert_eq!(page.run_version, summary.version);
    assert_eq!(page.coverage, FactoryActionProjectionCoverage::Complete);
    assert!(page.items.is_empty() && page.next.is_none());
    assert_eq!(page.observed_at, None, "terminal coverage required no indexing");
  }
  let queue = restarted
    .read_factory_action_queue(ReadFactoryActionQueue {
      project_id: None,
      issue_id: None,
      after: None,
      limit: 1,
      observed_at: time(10_000),
      runs: FactoryRunListVisibility::all(),
      issues: IssueListVisibility::all(),
      projects: ProjectListVisibility::all(),
    })
    .await
    .unwrap();
  assert_eq!(queue.coverage, FactoryActionProjectionCoverage::Complete);
  assert_eq!(queue.total, 0);
  let completion = summary
    .diagnostics
    .completion
    .as_ref()
    .expect("completed business outcome");
  assert_eq!(completion.kind, FlowOutcomeKind::Failure);
  assert_eq!(completion.node, key("accessibility_audit"));
  assert_eq!(completion.node_attempt_id, fixture.attempt.id());
  assert_eq!(
    completion.command_status,
    Some(octacity_server_store::FactoryRunCommandStatus::EnvironmentUnavailable)
  );
  assert_eq!(
    completion.preparation_failure,
    Some(CommandPreparationFailure::CheckExecutionFailed)
  );
  assert!(completion.public_check_failures.is_empty());
  assert!(
    !serde_json::to_string(&summary.diagnostics)
      .unwrap()
      .contains("protected-source-and-secret-canary")
  );
  assert!(
    !serde_json::to_string(&summary.diagnostics)
      .unwrap()
      .contains("project-check")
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
      .find(|item| item.id == run)
      .unwrap()
      .diagnostics
      .completion,
    summary.diagnostics.completion
  );
  // Model an imported legacy row with mismatched payload/envelope schema.
  // The diagnostic read must check both even if a normal journal write cannot
  // produce this inconsistency.
  sqlx::query("UPDATE factory_flow_records SET document=convert_to(jsonb_set(convert_from(document,'UTF8')::jsonb,'{payload,schema,digest}',to_jsonb(repeat('a',64)))::text,'UTF8') WHERE node_attempt_id=$1")
    .bind(fixture.attempt.id().as_uuid()).execute(&database.pool).await.unwrap();
  let summary = restarted
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert!(
    summary.diagnostics.completion.is_none(),
    "a mismatched payload cannot be projected as the admitted result"
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn terminal_diagnostics_require_disclosure_even_for_the_exact_public_schema() {
  let config = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config/factory");
  let template = FlowDefinitionTemplate::from_manifest(
    &std::fs::read(config.join("presets/ticket-delivery/v3.json")).unwrap(),
    |part| Ok(std::fs::read(config.join(part.as_str())).unwrap()),
  )
  .unwrap();
  let schema = template.data_schemas().unwrap()[&key("review_environment_diagnostic")].clone();
  for public in [false, true] {
    let database = TestDatabase::migrated().await;
    let mut fixture = failed_command_fixture(schema.clone(), public);
    fixture.observation = Some(serde_json::json!({
      "status":"environment_unavailable", "preparation_failure":"check_execution_failed",
      "public_check_failures":[{"command":"project-check","exit_code":-1,"diagnostic":"retained explanation"}]
    }));
    let (store, repository) = seed_projection_admission(&database, &fixture.admission).await;
    let node = fixture
      .admission
      .flow
      .closure()
      .definition(fixture.input.definition())
      .unwrap()
      .node(fixture.input.node())
      .unwrap();
    seed_factory_build(
      &database.pool,
      fixture.admission.work.subject().repository().unwrap(),
      repository.version,
      node.build().unwrap().build_configuration.id(),
      fixture.execution.build_id(),
      fixture.execution.attempt_id(),
      fixture.execution.jobs()[0],
    )
    .await;
    let restarted = PostgresStore::new(database.pool.clone());
    testing::verify_factory_node_journal_contract(&store, &restarted, &fixture).await;
    let memory = testing::InMemoryFactoryConfigurationStore::new();
    memory
      .seed_factory_run(
        fixture.admission.clone(),
        digest(1),
        testing::management_mutation(()).audit(),
      )
      .unwrap();
    testing::verify_factory_node_journal_contract(&memory, &memory, &fixture).await;
    let run = fixture.admission.run.id();
    resolve_generic_node_journal(&memory, run).await;
    resolve_generic_node_journal(&store, run).await;
    let restored = memory.factory_run_snapshot(run).await.unwrap();
    let memory_diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&restored).unwrap();
    let postgres = restarted
      .factory_run_summary(run, FactoryRunListVisibility::all())
      .await
      .unwrap();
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
    let listed = page.items.into_iter().find(|item| item.id == run).unwrap();
    for diagnostics in [memory_diagnostics, postgres.diagnostics, listed.diagnostics] {
      let completion = diagnostics.completion.unwrap();
      assert_eq!(
        completion.preparation_failure,
        Some(CommandPreparationFailure::CheckExecutionFailed)
      );
      assert_eq!(completion.public_check_failures.len(), usize::from(public));
      if public {
        assert_eq!(
          completion.public_check_failures[0].diagnostic.as_deref(),
          Some("retained explanation")
        );
      }
    }
    database.cleanup().await;
  }
}

fn untrusted_schema() -> FlowDataSchema {
  FlowDataSchema::new(
    key("factory.review-environment"),
    key("v1"),
    serde_json::from_value(serde_json::json!({"type":"object", "fields": {
      "status":{"required":true,"value":{"type":"enum","values":["environment_unavailable"]}},
      "preparation_failure":{"required":true,"value":{"type":"enum","values":["check_execution_failed"]}},
      "public_check_failures":{"required":true,"value":{"type":"array","min_items":1,"max_items":32,
        "item":{"type":"object","fields":{
          "command":{"required":true,"value":{"type":"string","min_bytes":1,"max_bytes":2048}},
          "exit_code":{"required":true,"value":{"type":"integer","minimum":-1,"maximum":255}},
          "diagnostic":{"required":false,"value":{"type":"string","min_bytes":1,"max_bytes":2048}}
        }}}},
      "private":{"required":true,"value":{"type":"string","min_bytes":1,"max_bytes":128}}
    }}))
    .unwrap(),
  )
  .unwrap()
}

fn failed_command_fixture(schema: FlowDataSchema, public: bool) -> testing::FactoryNodeJournalContractFixture {
  let mut fixture = testing::factory_public_result_journal_fixture(schema, public);
  let previous = &fixture.admission.flow;
  let old = previous.closure().definition(previous.closure().root()).unwrap();
  let mut node = serde_json::to_value(&old.nodes()[0]).unwrap();
  node["outcomes"][0]["kind"] = serde_json::json!("failure");
  let mut definition = FlowDefinition::new(FlowDefinitionInput {
    id: old.reference().id(),
    version: old.reference().version(),
    input_schema: old.input_schema().cloned(),
    entry: old.entry().clone(),
    nodes: vec![serde_json::from_value(node).unwrap()],
    transitions: old.transitions().to_vec(),
    terminals: old.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: old.execution().clone(),
  })
  .unwrap();
  if let Some(sources) = old.code_sources() {
    definition = definition.with_code_sources(sources.clone()).unwrap();
  }
  let root = FlowRun::root(&fixture.admission.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&root).unwrap();
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition.clone()]).unwrap(),
    previous.limits().clone(),
    root.clone(),
    cycle.clone(),
    previous.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(previous.data_schemas().to_vec())
  .unwrap();
  fixture.input = FlowNodeInput::new(
    &fixture.admission.work,
    &flow,
    &root,
    &cycle,
    fixture.input.node().clone(),
    fixture.input.payload().clone(),
  )
  .unwrap()
  .with_context(fixture.input.context().unwrap().clone(), vec![])
  .unwrap();
  let old = &fixture.attempt;
  fixture.attempt = NodeAttempt::new(
    &root,
    &cycle,
    &definition,
    NodeAttemptInput {
      id: old.id(),
      node_key: old.node_key().clone(),
      node_kind: old.node_kind(),
      number: old.number(),
      input_digest: fixture.input.digest().unwrap(),
      budget: old.budget(),
      started_at: old.started_at(),
      deadline: old.deadline(),
      execution: old.execution().clone(),
      ownership: FactoryClaimOwnership::new(old.owner().clone(), old.claim()),
    },
  )
  .unwrap();
  fixture.execution = FlowBuildExecution::new(
    &FlowBuildIntent::new(
      fixture.input.clone(),
      &flow,
      fixture.attempt.clone(),
      BudgetUsage::default(),
      i64::from(fixture.admission.work.priority().get()),
    )
    .unwrap(),
    fixture.execution.build_id(),
    fixture.execution.attempt_id(),
    fixture.execution.jobs().to_vec(),
  )
  .unwrap();
  fixture.admission.flow = flow;
  fixture
}
