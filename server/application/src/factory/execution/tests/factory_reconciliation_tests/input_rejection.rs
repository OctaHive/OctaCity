//! A retained producer may be wider than an older consumer. Never fabricate a consumer attempt.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::IdempotencyKey;

fn fixture() -> (octacity_server_store::PublishedFactoryAdmission, FlowDataSchema) {
  let schema = FlowDataSchema::new(
    key("report"),
    key("v1"),
    FlowValueSchema::Object {
      fields: std::collections::BTreeMap::from([(
        key("status"),
        FlowFieldSchema::required(FlowValueSchema::Enum {
          values: vec![serde_json::json!("environment_unavailable")],
        }),
      )]),
    },
  )
  .unwrap();
  let mut fields = match schema.shape().clone() {
    FlowValueSchema::Object { fields } => fields,
    _ => unreachable!(),
  };
  fields.insert(
    key("preparation_failure"),
    FlowFieldSchema::optional(FlowValueSchema::Enum {
      values: vec![serde_json::json!("check_execution_failed")],
    }),
  );
  let report = FlowDataSchema::new(key("report"), key("v2"), FlowValueSchema::Object { fields }).unwrap();
  let original =
    crate::factory::execution::tests::factory_flow_control_tests::human_fixture_with_response(report.clone());
  let root = original.flow.closure().definitions()[0].clone();
  let producer = root.nodes()[0].clone();
  let gate = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: key("route-report"),
    kind: FlowNodeKind::DeterministicGate,
    input_schema: Some(schema.reference().clone()),
    outcomes: vec![FlowOutcomeDefinition::new(
      key("blocked"),
      FlowOutcomeKind::Failure,
      schema.reference().clone(),
    )],
    budget: producer.budget(),
    permissions: FactoryPermissionSet::deny_all(),
    required: true,
    subflow: None,
  })
  .unwrap()
  .with_input_binding(
    FlowInputBinding::new(
      std::collections::BTreeMap::from([(
        key("report"),
        FlowInputSource::Predecessor {
          view: FlowRecordView::Payload,
          path: String::new(),
        },
      )]),
      FlowDataMapping::new(FlowValueMapping::Pointer { path: "/report".into() }).unwrap(),
    )
    .unwrap(),
  )
  .unwrap()
  .with_gate(
    serde_json::from_value::<FlowGateProgram>(serde_json::json!({
      "rules":[],"fallback":"blocked","default_output":{"value":{"mapping":"pointer","path":""}}
    }))
    .unwrap()
    .binding()
    .unwrap(),
  )
  .unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: producer.key().clone(),
    nodes: vec![producer.clone(), gate],
    transitions: vec![
      FlowTransition::new(
        producer.key().clone(),
        key("approved"),
        FlowTransitionTarget::Node(key("route-report")),
      ),
      FlowTransition::new(
        key("route-report"),
        key("blocked"),
        FlowTransitionTarget::Terminal(key("blocked")),
      ),
    ],
    terminals: vec![FlowTerminalDefinition::new(key("blocked"), schema.reference().clone())],
    context_projections: vec![],
    data_projections: vec![],
    execution: root.execution().clone(),
  })
  .unwrap();
  let flow_run = FlowRun::root(&original.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&flow_run).unwrap();
  let mut schemas = original.flow.data_schemas().to_vec();
  schemas.push(schema);
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    original.flow.limits().clone(),
    flow_run,
    cycle,
    FactoryWipLimits::new(8, 16).unwrap(),
  )
  .unwrap()
  .with_data_schemas(schemas)
  .unwrap();
  (
    octacity_server_store::PublishedFactoryAdmission { flow, ..original },
    report,
  )
}

#[test]
fn reconciler_retains_rejected_input_as_blocked_without_retrying_or_fabricating_an_attempt() {
  run_to_completion(async {
    let (admission, report) = fixture();
    let run = admission.run.id();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(41),
        octacity_server_store::testing::management_mutation_with_request((), "rejected-input").audit(),
      )
      .unwrap();
    let shutdown = FactoryReconciliationShutdown::new();
    let make_worker = || reconciler(store.clone(), "worker.schema", 1, 1, 11);
    assert_eq!(
      make_worker()
        .run_once(time(10), time(20), &shutdown)
        .await
        .unwrap()
        .actions_committed,
      1
    );
    let snapshot = store.factory_run_snapshot(run).await.unwrap();
    crate::ManagementCommandUseCase::execute_management_command(
      &crate::FactoryControlHandlers::new(store.clone()),
      &crate::factory::admission::tests::factory_admission_tests::context(),
      &crate::ManagementAuthorizationGrant::new(crate::ManagementVisibility::all()),
      crate::ResolveFactoryNodeCommand {
        run_id: run,
        node_attempt_id: snapshot.flow.attempts[0].id(),
        expected_version: snapshot.run.version(),
        outcome: key("approved"),
        payload: FlowPayload::new(
          &report,
          serde_json::json!({"status":"environment_unavailable","preparation_failure":"check_execution_failed"}),
        )
        .unwrap(),
        idempotency_key: IdempotencyKey::new("approved-rejected-report").unwrap(),
        requested_at: time(11),
      },
    )
    .await
    .unwrap();
    assert_eq!(
      make_worker()
        .run_once(time(10), time(20), &shutdown)
        .await
        .unwrap()
        .actions_committed,
      1
    );
    let before = store.factory_run_snapshot(run).await.unwrap();
    let mut forged = octacity_server_store::testing::factory_flow_contract_transition(
      &before,
      before.current_claim.as_ref().unwrap(),
      11,
    );
    forged.next_run = FactoryRun::restore(
      before.run.id(),
      before.run.configuration().clone(),
      &before.work,
      before.run.subject().clone(),
      FactoryRunState::Stopped,
      forged.next_run.version(),
    )
    .unwrap();
    // The producer's input was valid. An arbitrary blocker cannot stop that node or
    // change usage, frozen schemas, or create an attempt as a side effect.
    forged.lifecycle_checkpoint.input_rejection = Some(octacity_server_store::FactoryFlowInputRejection {
      flow_run_id: before.flow.runs[0].id(),
      cycle_id: before.flow.cycles[0].id(),
      node: key("legal_review"),
      schema: admission.flow.closure().definitions()[0].nodes()[0]
        .input_schema()
        .unwrap()
        .clone(),
    });
    assert!(store.commit_factory_run_transition(forged).await.is_err());
    assert_eq!(store.factory_run_snapshot(run).await.unwrap(), before);
    let blocked = make_worker().run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      blocked.failed, 0,
      "a deterministic input rejection must be persisted, not retried until claim expiry"
    );
    let retained = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(retained.run.state(), FactoryRunState::Stopped);
    assert_eq!(
      retained.flow, before.flow,
      "no fabricated input, attempt, Build, result or usage is allowed"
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
    assert_eq!(wire["input_rejection"]["node"], "route-report");
    assert_eq!(
      wire["input_rejection"]["schema"],
      serde_json::to_value(
        admission.flow.closure().definitions()[0].nodes()[1]
          .input_schema()
          .unwrap()
      )
      .unwrap()
    );
    assert_eq!(
      make_worker()
        .run_once(time(10), time(20), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    assert_eq!(
      store.factory_run_snapshot(run).await.unwrap(),
      retained,
      "restart must preserve the blocker without duplicate diagnostics"
    );
    crate::ManagementCommandUseCase::execute_management_command(
      &crate::FactoryControlHandlers::new(store.clone()),
      &crate::factory::admission::tests::factory_admission_tests::context(),
      &crate::ManagementAuthorizationGrant::new(crate::ManagementVisibility::all()),
      crate::CancelFactoryRunCommand {
        run_id: run,
        expected_version: retained.run.version(),
        idempotency_key: IdempotencyKey::new("cancel-blocked-input").unwrap(),
        requested_at: time(12),
      },
    )
    .await
    .unwrap();
    let cancelling = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(
      cancelling
        .lifecycle_checkpoints
        .iter()
        .find(|row| row.id == cancelling.current.lifecycle_checkpoint_id)
        .unwrap()
        .input_rejection,
      retained
        .lifecycle_checkpoints
        .iter()
        .find(|row| row.id == retained.current.lifecycle_checkpoint_id)
        .unwrap()
        .input_rejection,
      "accepting cancellation must retain the reason until cancellation commits"
    );
    assert_eq!(
      reconciler(store.clone(), "worker.schema", 1, 1, 13)
        .run_once(time(12), time(20), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    let cancelled = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(cancelled.run.state(), FactoryRunState::Cancelled);
    assert!(
      cancelled
        .lifecycle_checkpoints
        .iter()
        .find(|row| row.id == cancelled.current.lifecycle_checkpoint_id)
        .unwrap()
        .input_rejection
        .is_none()
    );
    assert_eq!(cancelled.flow, before.flow);
  });
}

mod active_cancellation;
