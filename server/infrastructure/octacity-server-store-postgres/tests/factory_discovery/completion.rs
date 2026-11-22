//! Completed is technical state; both discovery routes retain a failed business outcome.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::testing;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn unavailable_command_terminal_keeps_its_reason_after_restart_without_private_result_text() {
  let database = TestDatabase::migrated().await;
  let mut fixture = failed_command_fixture();
  fixture.observation = Some(serde_json::json!({
    "status":"environment_unavailable", "preparation_failure":"check_execution_failed",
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
  assert!(
    !serde_json::to_string(&summary.diagnostics)
      .unwrap()
      .contains("protected-source-and-secret-canary")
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
  database.cleanup().await;
}

fn failed_command_fixture() -> testing::FactoryNodeJournalContractFixture {
  let schema = FlowDataSchema::new(
    key("factory.command-observation"),
    key("v1"),
    serde_json::from_value(serde_json::json!({"type":"object", "fields": {
      "status":{"required":true,"value":{"type":"enum","values":["environment_unavailable"]}},
      "preparation_failure":{"required":true,"value":{"type":"enum","values":["check_execution_failed"]}},
      "private":{"required":true,"value":{"type":"string","min_bytes":1,"max_bytes":128}}
    }}))
    .unwrap(),
  )
  .unwrap();
  let mut fixture = testing::factory_public_result_journal_fixture(schema, false);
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
