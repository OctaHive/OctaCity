//! A child-only control error must retain the child coordinates under the ordinary store fence.
use super::*;
use octacity_server_factory::*;

struct ChildOverrun(AtomicUsize);
#[async_trait]
impl crate::FactoryNodeExecutor for ChildOverrun {
  async fn observe(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, crate::ApplicationError> {
    if self.0.fetch_add(1, Ordering::SeqCst) == 0 {
      let definition = request
        .admitted
        .closure()
        .definition(request.input.definition())
        .unwrap();
      Ok(crate::FactoryNodeExecutionStep::Completed {
        execution: None,
        record: Box::new(
          FlowNodeRecord::new(
            request.input,
            request.attempt,
            definition,
            FlowRecordObservation {
              outcome: key("observed"),
              payload: request.input.payload().clone(),
              producer: request.attempt.execution().clone(),
              observed_at: request.observed_at,
            },
          )
          .unwrap(),
        ),
        usage: BudgetUsage::default(),
        outbox: vec![],
      })
    } else {
      Ok(crate::FactoryNodeExecutionStep::ExecutionStopped {
        execution_timed_out: false,
        execution: None,
        execution_not_started: false,
        credential_check_failed: false,
        credential_check_failure: None,
        environment_failure: None,
        rejection: None,
        usage: BudgetUsage {
          elapsed_millis: 10_001,
          ..Default::default()
        },
      })
    }
  }
  async fn cancel(
    &self,
    _: crate::FactoryNodeExecutionRequest<'_>,
    _: crate::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, crate::ApplicationError> {
    panic!("this test never cancels an external operation")
  }
}

fn admission() -> octacity_server_store::PublishedFactoryAdmission {
  let original = crate::factory_flow_tests::nested_fixture();
  let root = original
    .flow
    .closure()
    .definition(original.flow.closure().root())
    .unwrap();
  let child = original
    .flow
    .closure()
    .definitions()
    .iter()
    .find(|row| row.reference() != root.reference())
    .unwrap();
  let original_node = &child.nodes()[0];
  let child_budget = child.execution().budget();
  let root_budget = BudgetLimit::new(16, 20_000, 1000, 10000, 10000).unwrap();
  let node = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: original_node.key().clone(),
    kind: FlowNodeKind::TrustedAction,
    input_schema: original_node.input_schema().cloned(),
    outcomes: original_node.outcomes().to_vec(),
    budget: child_budget,
    permissions: FactoryPermissionSet::deny_all(),
    required: true,
    subflow: None,
  })
  .unwrap()
  .with_input_binding(original_node.input_binding().unwrap().clone())
  .unwrap()
  .with_action(
    FlowActionBinding::new(
      ImmutableReference::new(key("checker"), key("v1"), digest(54)),
      key("check"),
      serde_json::json!({}),
    )
    .unwrap(),
  )
  .unwrap();
  let child = FlowDefinition::new(FlowDefinitionInput {
    id: child.reference().id(),
    version: child.reference().version(),
    input_schema: child.input_schema().cloned(),
    entry: node.key().clone(),
    nodes: vec![node.clone()],
    transitions: vec![
      FlowTransition::repeated(
        node.key().clone(),
        key("observed"),
        FlowTransitionTarget::Node(node.key().clone()),
        1,
        key("returned"),
      )
      .unwrap(),
    ],
    terminals: child.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: child.execution().clone(),
  })
  .unwrap();
  let call = &root.nodes()[0];
  let call = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: call.key().clone(),
    kind: FlowNodeKind::SubflowCall,
    input_schema: call.input_schema().cloned(),
    outcomes: call.outcomes().to_vec(),
    budget: root_budget,
    permissions: FactoryPermissionSet::deny_all(),
    required: true,
    subflow: Some(child.reference()),
  })
  .unwrap()
  .with_input_binding(call.input_binding().unwrap().clone())
  .unwrap();
  let root = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: vec![call],
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(root_budget, FactoryPermissionSet::deny_all(), 1).unwrap(),
  })
  .unwrap();
  let run = FlowRun::root(&original.run, root.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&run).unwrap();
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(root.reference(), vec![root, child]).unwrap(),
    FlowAdmissionLimits::product_defaults(1, root_budget, FactoryPermissionSet::deny_all()).unwrap(),
    run,
    cycle,
    FactoryWipLimits::new(8, 16).unwrap(),
  )
  .unwrap()
  .with_data_schemas(original.flow.data_schemas().to_vec())
  .unwrap();
  octacity_server_store::PublishedFactoryAdmission { flow, ..original }
}

#[test]
fn child_only_control_failure_survives_store_validation_and_reaches_run_details() {
  run_to_completion(async {
    let admission = admission();
    let run = admission.run.id();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(53),
        octacity_server_store::testing::management_mutation_with_request((), "child-control").audit(),
      )
      .unwrap();
    let claim = store
      .claim_factory_runs(ClaimFactoryRuns::new(key("child-worker"), time(10), time(100), 1).unwrap())
      .await
      .unwrap()
      .remove(0)
      .record;
    let owner = crate::FactoryFlowRunner::new(
      store.clone(),
      Arc::new(ChildOverrun(AtomicUsize::new(0))),
      Arc::new(ConfiguredInputs),
      Arc::new(FixedClock(time(11))),
    );
    for _ in 0..12 {
      crate::FactoryFlowCoordinator::reconcile_flow(&owner, run, claim.id, time(11))
        .await
        .unwrap();
      if !store
        .factory_run_snapshot(run)
        .await
        .unwrap()
        .flow
        .data
        .stops
        .is_empty()
      {
        break;
      }
    }
    let before = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(
      before.flow.data.stops.len(),
      1,
      "the measured failure must already be accepted"
    );
    validate_flow_runtime_history(&admission.flow, before.flow.runtime()).unwrap();
    let child = before.flow.runs.iter().find(|flow| flow.parent().is_some()).unwrap();
    let child_cycle = before
      .flow
      .cycles
      .iter()
      .find(|cycle| cycle.flow_run_id() == child.id())
      .unwrap();
    let validated = admission.flow.validated().unwrap();
    let interpreter = FlowInterpreter::new(&validated);
    assert!(
      interpreter
        .progress(
          admission.flow.root_run(),
          admission.flow.initial_cycle(),
          before.flow.runtime()
        )
        .is_ok()
    );
    assert!(interpreter.progress(child, child_cycle, before.flow.runtime()).is_err());
    let result = crate::FactoryFlowCoordinator::reconcile_flow(&owner, run, claim.id, time(11)).await;
    assert!(
      result.is_ok(),
      "a child failure must be persisted under its own coordinates: {result:?}"
    );
    let queries = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store.clone())),
    );
    let details = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery { run_id: run },
      )
      .await
      .unwrap();
    let wire = serde_json::to_value(details.diagnostics).unwrap();
    assert_eq!(wire["flow_failure"]["flow_run_id"], child.id().to_string());
    assert_eq!(wire["flow_failure"]["cycle_id"], child_cycle.id().to_string());
    assert_eq!(wire["flow_failure"]["phase"], "control");
    let blocked = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(blocked.run.state(), FactoryRunState::Stopped);
    assert_eq!(
      blocked.flow, before.flow,
      "diagnostics cannot manufacture execution history"
    );
    let restarted = crate::FactoryFlowRunner::new(
      store.clone(),
      Arc::new(ChildOverrun(AtomicUsize::new(0))),
      Arc::new(ConfiguredInputs),
      Arc::new(FixedClock(time(12))),
    );
    assert_eq!(
      crate::FactoryFlowCoordinator::reconcile_flow(&restarted, run, claim.id, time(12))
        .await
        .unwrap(),
      crate::FactoryFlowStep::Waiting
    );
    assert_eq!(store.factory_run_snapshot(run).await.unwrap(), blocked);
  });
}
