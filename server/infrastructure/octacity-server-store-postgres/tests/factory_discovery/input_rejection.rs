//! Input blockers survive adapter restart without appending fabricated node facts.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::testing;
use octacity_server_store::{FactoryRunStore as _, *};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn rejected_input_survives_postgres_restart_and_public_discovery() {
  let database = TestDatabase::migrated().await;
  let fixture = testing::factory_node_journal_contract_fixture();
  let original = &fixture.admission.flow;
  let root = original.closure().definition(original.closure().root()).unwrap();
  // A structurally valid mapping can still select data rejected at execution.
  let node = root.nodes()[0]
    .clone()
    .with_input_binding(
      serde_json::from_value(
        serde_json::json!({"sources":{},"mapping":{"value":{"mapping":"constant","value":{"count":"invalid"}}}}),
      )
      .unwrap(),
    )
    .unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: vec![node.clone()],
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: root.execution().clone(),
  })
  .unwrap();
  let flow_run = FlowRun::root(&fixture.admission.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&flow_run).unwrap();
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    original.limits().clone(),
    flow_run.clone(),
    cycle.clone(),
    original.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(original.data_schemas().to_vec())
  .unwrap();
  let admission = PublishedFactoryAdmission {
    flow,
    ..fixture.admission.clone()
  };
  let (store, _) = seed_projection_admission(&database, &admission).await;
  let run = admission.run.id();
  let claim = FactoryRunClaimRecord::new(run, fixture.attempt.owner().clone(), fixture.attempt.claim());
  store
    .claim_factory_run(ClaimFactoryRun {
      run_id: run,
      expected_version: admission.run.version(),
      record: claim.clone(),
      audit: testing::factory_flow_contract_transition(&store.factory_run_snapshot(run).await.unwrap(), &claim, 10)
        .audit,
    })
    .await
    .unwrap();
  let before = store.factory_run_snapshot(run).await.unwrap();
  let mut transition = testing::factory_flow_contract_transition(&before, &claim, 11);
  transition.next_run = FactoryRun::restore(
    run,
    before.run.configuration().clone(),
    &before.work,
    before.run.subject().clone(),
    FactoryRunState::Stopped,
    transition.next_run.version(),
  )
  .unwrap();
  let reason = FactoryFlowInputRejection {
    flow_run_id: flow_run.id(),
    cycle_id: cycle.id(),
    node: node.key().clone(),
    schema: node.input_schema().unwrap().clone(),
  };
  transition.lifecycle_checkpoint.input_rejection = Some(reason.clone());
  store.commit_factory_run_transition(transition).await.unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  let retained = restarted.factory_run_snapshot(run).await.unwrap();
  assert_eq!(retained.run.state(), FactoryRunState::Stopped);
  assert_eq!(retained.flow, before.flow);
  assert_eq!(
    retained.budgets.last().unwrap().usage,
    before.budgets.last().unwrap().usage
  );
  assert_eq!(
    retained
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == retained.current.lifecycle_checkpoint_id)
      .unwrap()
      .input_rejection,
    Some(reason.clone())
  );
  let summary = restarted
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(summary.diagnostics.input_rejection, Some(reason));
  assert_eq!(summary.diagnostics.active_node_count, 0);
  database.cleanup().await;
}
