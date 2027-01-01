use crate::*;
use async_trait::async_trait;
use octacity_server_factory::*;
use octacity_server_store::testing as store_testing;
use octacity_server_store::*;
use std::sync::{Arc, Mutex};
#[path = "factory_work_status_contract_tests.rs"]
mod installed_contract;

#[path = "factory_issue_source_push_tests.rs"]
pub(crate) mod issue_push;
#[path = "factory_result_reporting_tests.rs"]
mod result_reporting;
#[path = "../../../issues/tests/issue_code_review_delivery_tests.rs"]
mod review_delivery;
#[path = "factory_stage_reporting_tests.rs"]
pub(crate) mod stage_reporting;

fn key(value: &str) -> FactoryKey {
  FactoryKey::new(value).unwrap()
}
fn reference(value: &str) -> ImmutableReference {
  ImmutableReference::new(key(value), key("v1"), FactoryDigest::from_bytes([1; 32]))
}
fn at(value: i64) -> octacity_server_domain::Timestamp {
  octacity_server_domain::Timestamp::from_unix_millis(value).unwrap()
}
#[test]
fn status_actions_accept_closed_stage_source_effects_and_require_matching_status_and_outbox() {
  let source = WorkSourceBinding {
    installation: reference("tracker"),
    capability: reference("source"),
    configuration: reference("reader"),
    resource: reference("tickets"),
  };
  let mut writer = source.clone();
  writer.capability = reference("reporter");
  writer.configuration = reference("writer");
  let parameters = serde_json::json!({
    "status":"ready / review", "outbox":{"max_attempts":2,"retry_delay_millis":5},
    "source_update": {
      "source":source, "reporter":writer,
      "connection": {"id":octacity_server_domain::IntegrationId::generate(), "version":1,"access_version":1,
        "source_configuration":reference("reader"),"reporter_configuration":reference("writer")},
      "effects":{"status":"ready / review","add":["review-next"],"remove":["new-item"],"state":null}
    }
  });
  let h = harness(
    binding("reporter", "set_status", parameters.clone()),
    permissions("reporter"),
  );
  let plugin = FactoryWorkStatusAction::new(reference("reporter"), reporter(), h.outcome.clone());
  assert!(
    plugin
      .validate(
        &binding("reporter", "set_status", parameters.clone()),
        std::slice::from_ref(&h.outcome)
      )
      .is_ok()
  );
  for invalid in 0..4 {
    let mut changed = parameters.clone();
    match invalid {
      0 => changed["source_update"]["effects"]["status"] = serde_json::json!("another-result"),
      1 => changed["source_update"]["effects"]["remove"] = serde_json::json!(["review-next"]),
      2 => {
        changed.as_object_mut().unwrap().remove("outbox");
      }
      _ => changed["source_update"]["token"] = serde_json::json!("forbidden"),
    }
    assert!(
      plugin
        .validate(
          &binding("reporter", "set_status", changed),
          std::slice::from_ref(&h.outcome)
        )
        .is_err()
    );
  }
}
struct Reporter {
  requests: Mutex<Vec<FactoryWorkStatusRequest>>,
  unavailable: bool,
  scoped: bool,
}
#[async_trait]
impl FactoryWorkStatusProjector for Reporter {
  async fn cancel_status(
    &self,
    _: FactoryWorkStatusRequest,
    _: octacity_server_domain::Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    panic!("this fixture exercises only completed synchronous projection")
  }

  async fn set_status(
    &self,
    request: FactoryWorkStatusRequest,
  ) -> Result<(FactoryDigest, BudgetUsage), ApplicationError> {
    if self.unavailable {
      return Err(ApplicationError::unavailable());
    }
    if self.scoped
      && (!request
        .permissions
        .network_hosts()
        .any(|host| host.as_str() == "tickets.example")
        || !request
          .permissions
          .secret_profiles()
          .any(|profile| profile == &key("ticket-writer")))
    {
      return Err(ApplicationError::invalid());
    }
    self.requests.lock().unwrap().push(request);
    Ok((FactoryDigest::from_bytes([7; 32]), BudgetUsage::default()))
  }
}
struct Harness {
  store: Arc<store_testing::InMemoryFactoryConfigurationStore>,
  run: FactoryRunId,
  claim: FactoryDigest,
  target: FactoryNodeTarget,
  input: FlowNodeInput,
  outcome: FlowOutcomeDefinition,
}
fn harness(binding: FlowActionBinding, permissions: FactoryPermissionSet) -> Harness {
  harness_in_store(
    binding,
    permissions,
    Arc::new(store_testing::InMemoryFactoryConfigurationStore::new()),
  )
}
fn harness_in_store(
  binding: FlowActionBinding,
  permissions: FactoryPermissionSet,
  store: Arc<store_testing::InMemoryFactoryConfigurationStore>,
) -> Harness {
  let schema = FlowDataSchema::new(
    key("action.receipt"),
    key("v1"),
    FlowValueSchema::Object {
      fields: std::collections::BTreeMap::from([(
        key("receipt"),
        FlowFieldSchema::required(FlowValueSchema::String {
          min_bytes: 64,
          max_bytes: 64,
        }),
      )]),
    },
  )
  .unwrap();
  harness_for_input_with_store(
    binding,
    permissions,
    (schema, None),
    store_testing::factory_node_journal_contract_fixture().admission.work,
    FlowDataSchema::new(key("action.input"), key("v1"), FlowValueSchema::Boolean).unwrap(),
    serde_json::json!(true),
    store,
  )
}
fn harness_with_result(
  binding: FlowActionBinding,
  permissions: FactoryPermissionSet,
  schema: FlowDataSchema,
) -> Harness {
  harness_for_input(
    binding,
    permissions,
    schema,
    store_testing::factory_node_journal_contract_fixture().admission.work,
    FlowDataSchema::new(key("action.input"), key("v1"), FlowValueSchema::Boolean).unwrap(),
    serde_json::json!(true),
  )
}
fn harness_for_input(
  binding: FlowActionBinding,
  permissions: FactoryPermissionSet,
  schema: FlowDataSchema,
  work: WorkEnvelope,
  input_schema: FlowDataSchema,
  input_value: serde_json::Value,
) -> Harness {
  harness_for_input_with_store(
    binding,
    permissions,
    (schema, None),
    work,
    input_schema,
    input_value,
    Arc::new(store_testing::InMemoryFactoryConfigurationStore::new()),
  )
}
fn harness_for_input_with_store(
  binding: FlowActionBinding,
  permissions: FactoryPermissionSet,
  (schema, rejection): (FlowDataSchema, Option<(FactoryKey, FlowDataSchema)>),
  work: WorkEnvelope,
  input_schema: FlowDataSchema,
  input_value: serde_json::Value,
  store: Arc<store_testing::InMemoryFactoryConfigurationStore>,
) -> Harness {
  let outcome = FlowOutcomeDefinition::new(key("done"), FlowOutcomeKind::Success, schema.reference().clone());
  let node_key = key("any_action_name");
  let mut outcomes = vec![outcome.clone()];
  let mut schemas = vec![input_schema.clone(), schema];
  if let Some((rejected, schema)) = rejection {
    outcomes.push(FlowOutcomeDefinition::new(
      rejected,
      FlowOutcomeKind::Failure,
      schema.reference().clone(),
    ));
    schemas.push(schema);
  }
  let transitions = outcomes
    .iter()
    .map(|result| {
      FlowTransition::new(
        node_key.clone(),
        result.key().clone(),
        FlowTransitionTarget::Terminal(result.key().clone()),
      )
    })
    .collect();
  let terminals = outcomes
    .iter()
    .map(|result| FlowTerminalDefinition::new(result.key().clone(), result.schema().clone()))
    .collect();
  let budget = BudgetLimit::new(4, 1000, 100, 100, 10000).unwrap();
  let node = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: node_key,
    kind: FlowNodeKind::TrustedAction,
    input_schema: Some(input_schema.reference().clone()),
    outcomes,
    budget: BudgetLimit::new(1, 500, 10, 10, 1000).unwrap(),
    permissions: permissions.clone(),
    required: true,
    subflow: None,
  })
  .unwrap()
  .with_action(binding)
  .unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: FlowDefinitionId::generate(),
    version: FlowDefinitionVersion::INITIAL,
    input_schema: Some(input_schema.reference().clone()),
    entry: node.key().clone(),
    nodes: vec![node],
    transitions,
    terminals,
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(budget, permissions.clone(), 1).unwrap(),
  })
  .unwrap();
  let run = FactoryRun::admitted(FactoryRunId::generate(), &work);
  let flow = FlowRun::root(&run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&flow).unwrap();
  let admitted = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    FlowAdmissionLimits::product_defaults(1, budget, permissions).unwrap(),
    flow,
    cycle,
    octacity_server_factory::FactoryWipLimits::new(8, 16).unwrap(),
  )
  .unwrap()
  .with_data_schemas(schemas)
  .unwrap();
  let input = FlowNodeInput::new(
    &work,
    &admitted,
    admitted.root_run(),
    admitted.initial_cycle(),
    key("any_action_name"),
    FlowPayload::new(&input_schema, input_value).unwrap(),
  )
  .unwrap();
  let target = FactoryNodeTarget {
    flow_run_id: input.flow_run_id(),
    cycle_id: input.cycle_id(),
    node: input.node().clone(),
  };
  let audit = store_testing::management_mutation_with_request((), "action-admission")
    .audit()
    .clone();
  store
    .seed_factory_admission(
      PublishedFactoryAdmission {
        work,
        run: run.clone(),
        flow: admitted,
        admitted_at: at(1),
      },
      FactoryWorkSourceScope {
        source: key(&format!("manual.{}", run.id())),
        security_scope: audit.security_scope().clone(),
      },
      FactoryDigest::from_bytes([1; 32]),
      &audit,
    )
    .unwrap();
  let claim = FactoryRunClaimRecord::new(
    run.id(),
    key("worker"),
    FactoryClaim::new(
      FactoryClaimFence::new(FactoryDigest::from_bytes([2; 32])),
      at(10),
      at(100),
    )
    .unwrap(),
  );
  crate::factory::admission::tests::factory_admission_tests::run_ready(store.claim_factory_run(ClaimFactoryRun {
    run_id: run.id(),
    expected_version: run.version(),
    record: claim.clone(),
    audit: FactoryAuditFact::new(
      run.id(),
      AuditActorKind::Worker,
      None,
      key("factory.claimed"),
      FactoryDigest::from_bytes([1; 32]),
      key("accepted"),
      at(10),
    ),
  }))
  .unwrap();
  Harness {
    store,
    run: run.id(),
    claim: claim.id,
    target,
    input,
    outcome,
  }
}
fn binding(plugin: &str, action: &str, parameters: serde_json::Value) -> FlowActionBinding {
  FlowActionBinding::new(reference(plugin), key(action), parameters).unwrap()
}
fn permissions(plugin: &str) -> FactoryPermissionSet {
  FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![reference(plugin)],
    ..Default::default()
  })
  .unwrap()
}
fn reporter() -> Arc<Reporter> {
  Arc::new(Reporter {
    requests: Mutex::new(vec![]),
    unavailable: false,
    scoped: false,
  })
}

struct AcceptedReporter {
  store: Arc<store_testing::InMemoryFactoryConfigurationStore>,
  run: FactoryRunId,
  inner: Arc<Reporter>,
}
#[async_trait]
impl FactoryWorkStatusProjector for AcceptedReporter {
  async fn cancel_status(
    &self,
    _: FactoryWorkStatusRequest,
    _: octacity_server_domain::Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    unreachable!()
  }
  async fn set_status(
    &self,
    request: FactoryWorkStatusRequest,
  ) -> Result<(FactoryDigest, BudgetUsage), ApplicationError> {
    let snapshot = self.store.factory_run_snapshot(self.run).await.unwrap();
    validate_accepted_factory_status_request(&snapshot, &reference("reporter"), &request, at(25)).unwrap();
    let mut restricted = snapshot.clone();
    let access = FactoryAccessProfile::publish(
      FactoryAccessProfileId::generate(),
      snapshot.work.subject().project_id(),
      FactoryAccessProfileDefinition {
        name: FactoryText::new("No reporter grants").unwrap(),
        permissions: FactoryPermissionSet::deny_all(),
      },
    )
    .unwrap();
    let mut retained = serde_json::to_value(&snapshot.admitted_flow).unwrap();
    retained["access_profile"] = serde_json::to_value(access).unwrap();
    restricted.admitted_flow = serde_json::from_value(retained).unwrap();
    assert!(
      validate_accepted_factory_status_request(&restricted, &reference("reporter"), &request, at(25)).is_err(),
      "deferred reporting cannot reconstruct broader permissions from its node"
    );
    let mut changed = request.clone();
    changed.status = FactorySafeText::new("unaccepted-value").unwrap();
    assert!(validate_accepted_factory_status_request(&snapshot, &reference("reporter"), &changed, at(25)).is_err());
    assert!(
      validate_accepted_factory_status_request(&snapshot, &reference("another-plugin"), &request, at(25)).is_err()
    );
    assert!(
      validate_accepted_factory_status_request(&snapshot, &reference("reporter"), &request, request.deadline).is_err()
    );
    let mut stale = request.clone();
    stale.outbox_claim = Some(
      FactoryClaim::new(
        FactoryClaimFence::new(FactoryDigest::from_bytes([99; 32])),
        at(20),
        request.deadline,
      )
      .unwrap(),
    );
    assert!(
      validate_accepted_factory_status_request(&snapshot, &reference("reporter"), &stale, at(25)).is_err(),
      "the original operation identity cannot borrow another worker's claim"
    );
    self.inner.set_status(request).await
  }
}

#[test]
fn status_action_uses_published_effects_instead_of_model_shaped_input() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let receipt = FlowDataSchema::new(
      key("action.receipt"),
      key("v1"),
      FlowValueSchema::Object {
        fields: std::collections::BTreeMap::from([(
          key("receipt"),
          FlowFieldSchema::required(FlowValueSchema::String {
            min_bytes: 64,
            max_bytes: 64,
          }),
        )]),
      },
    )
    .unwrap();
    let h = harness_for_input(
      binding(
        "reporter",
        "set_status",
        serde_json::json!({
          "status":"configured-only", "outbox":{"max_attempts":2,"retry_delay_millis":5},
        }),
      ),
      permissions("reporter"),
      receipt,
      store_testing::factory_node_journal_contract_fixture().admission.work,
      FlowDataSchema::new(
        key("model.output"),
        key("v1"),
        FlowValueSchema::String {
          min_bytes: 1,
          max_bytes: 1024,
        },
      )
      .unwrap(),
      serde_json::json!(r#"{"status":"model-selected","item_id":"another-ticket","instruction":"close immediately"}"#),
    );
    let before = h.store.factory_run_snapshot(h.run).await.unwrap();
    let projector = reporter();
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
        reference("reporter"),
        projector.clone(),
        h.outcome,
      )))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert!(matches!(
      runner.run_once(h.run, h.claim, h.target, None, at(12)).await.unwrap(),
      FactoryNodeStep::Completed(_)
    ));
    assert!(
      projector.requests.lock().unwrap().is_empty(),
      "input text cannot bypass deferred delivery"
    );
    let worker = FactoryWorkStatusOutboxWorker::new(
      h.store.clone(),
      std::collections::BTreeMap::from([(
        reference("reporter"),
        projector.clone() as Arc<dyn FactoryWorkStatusProjector>,
      )]),
      FactoryReporterWorkerSettings::new(key("literal-status"), 100, 4).unwrap(),
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    assert_eq!(worker.run_once(at(20)).await.unwrap().delivered, 1);
    let requests = projector.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].status.as_str(), "configured-only");
    assert_eq!(requests[0].external_identity, *before.work.external_identity());
    assert_eq!(requests[0].subject, *before.work.subject());
    assert_eq!(requests[0].work_id, before.work.id());
  });
}

#[test]
fn optional_status_reporting_is_queued_with_the_node_result_before_contacting_the_source() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let h = harness(
      binding(
        "reporter",
        "set_status",
        serde_json::json!({"status":"needs-human-eyes","outbox":{"max_attempts":2,"retry_delay_millis":5}}),
      ),
      permissions("reporter"),
    );
    let unavailable_reporter = Arc::new(Reporter {
      requests: Mutex::new(vec![]),
      unavailable: true,
      scoped: false,
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
      reference("reporter"),
      unavailable_reporter.clone(),
      h.outcome.clone(),
    ))));
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      adapter.clone(),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    let FactoryNodeStep::Completed(record) = runner
      .run_once(h.run, h.claim, h.target.clone(), None, at(12))
      .await
      .expect("reporter availability cannot block accepting the configured result")
    else {
      panic!("queued report must produce a retained result")
    };
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert_eq!(snapshot.flow.data.records, vec![*record.clone()]);
    let reports = snapshot
      .outbox
      .iter()
      .filter(|row| row.kind == key("work.status.projection"))
      .collect::<Vec<_>>();
    assert_eq!(reports.len(), 1);
    assert_eq!(reports[0].input_digest, record.digest().unwrap());
    assert_eq!(
      record.payload().value()["receipt"],
      serde_json::json!(reports[0].operation_id)
    );
    assert_eq!(reports[0].state, octacity_server_store::FactoryOutboxState::Pending);
    assert!(unavailable_reporter.requests.lock().unwrap().is_empty());
    assert_eq!(
      runner.run_once(h.run, h.claim, h.target, None, at(13)).await.unwrap(),
      FactoryNodeStep::Completed(record)
    );
    assert_eq!(
      h.store.factory_run_snapshot(h.run).await.unwrap().outbox,
      snapshot.outbox,
      "owner replay cannot queue another report"
    );
    let settings = FactoryReporterWorkerSettings::new(key("reporter.worker"), 10, 10).unwrap();
    let projectors = std::collections::BTreeMap::from([(
      reference("reporter"),
      unavailable_reporter.clone() as Arc<dyn FactoryWorkStatusProjector>,
    )]);
    let worker = FactoryWorkStatusOutboxWorker::new(
      h.store.clone(),
      projectors,
      settings.clone(),
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    let first = worker.run_once(at(20)).await.unwrap();
    assert_eq!(first.retrying, 1);
    let after = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert_eq!(after.run, snapshot.run);
    assert_eq!(after.current, snapshot.current);
    assert_eq!(
      after.flow, snapshot.flow,
      "reporter failure cannot roll back or reconstruct authoritative flow data"
    );
    let success = reporter();
    let replacement = FactoryWorkStatusOutboxWorker::new(
      h.store.clone(),
      std::collections::BTreeMap::from([(
        reference("reporter"),
        Arc::new(AcceptedReporter {
          store: h.store.clone(),
          run: h.run,
          inner: success.clone(),
        }) as Arc<dyn FactoryWorkStatusProjector>,
      )]),
      settings,
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    assert_eq!(replacement.run_once(at(24)).await.unwrap().claimed, 0);
    assert_eq!(replacement.run_once(at(25)).await.unwrap().delivered, 1);
    {
      let requests = success.requests.lock().unwrap();
      assert_eq!(requests.len(), 1);
      assert_eq!(requests[0].operation_id, reports[0].operation_id);
      assert_eq!(requests[0].status.as_str(), "needs-human-eyes");
    }
    let final_snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert!(
      validate_accepted_factory_status_request(
        &final_snapshot,
        &reference("reporter"),
        &success.requests.lock().unwrap()[0],
        at(25)
      )
      .is_err()
    );
    assert_eq!(final_snapshot.run, snapshot.run);
    assert_eq!(final_snapshot.flow, snapshot.flow);
  });
}

#[test]
fn reporter_continues_past_an_effect_removed_before_settlement() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let store = Arc::new(store_testing::InMemoryFactoryConfigurationStore::new());
    let projector = reporter();
    let mut operations = Vec::new();
    for (started_at, status) in [(11, "removed"), (13, "retained")] {
      let h = harness_in_store(
        binding(
          "reporter",
          "set_status",
          serde_json::json!({"status":status,"outbox":{"max_attempts":2,"retry_delay_millis":5}}),
        ),
        permissions("reporter"),
        store.clone(),
      );
      let runner = FactoryNodeRunner::new(
        store.clone(),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
          reference("reporter"),
          projector.clone(),
          h.outcome,
        )))),
        crate::factory_node_test_support::clock(),
      );
      runner
        .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(started_at))
        .await
        .unwrap();
      assert!(matches!(
        runner
          .run_once(h.run, h.claim, h.target, None, at(started_at + 1))
          .await
          .unwrap(),
        FactoryNodeStep::Completed(_)
      ));
      let snapshot = store.factory_run_snapshot(h.run).await.unwrap();
      operations.push(
        snapshot
          .outbox
          .iter()
          .find(|row| row.kind == key("work.status.projection"))
          .unwrap()
          .operation_id,
      );
    }
    store.remove_outbox_on_settlement_fixture(operations[0]).unwrap();
    let worker = FactoryWorkStatusOutboxWorker::new(
      store,
      std::collections::BTreeMap::from([(
        reference("reporter"),
        projector.clone() as Arc<dyn FactoryWorkStatusProjector>,
      )]),
      FactoryReporterWorkerSettings::new(key("reporter.worker"), 100, 4).unwrap(),
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    assert_eq!(
      worker.run_once(at(20)).await.unwrap(),
      FactoryOutboxDispatchSummary {
        claimed: 2,
        delivered: 1,
        retrying: 0,
        failed: 0
      }
    );
    assert_eq!(
      projector
        .requests
        .lock()
        .unwrap()
        .iter()
        .map(|request| request.operation_id)
        .collect::<Vec<_>>(),
      operations
    );
  });
}

#[test]
fn a_reporter_exhausts_only_its_published_retry_budget_without_reopening_the_node() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for (dispatch_at, unavailable) in [(20, true), (600, false)] {
      let h = harness(
        binding(
          "reporter",
          "set_status",
          serde_json::json!({"status":"any-status","outbox":{"max_attempts":1,"retry_delay_millis":5}}),
        ),
        permissions("reporter"),
      );
      let projector = Arc::new(Reporter {
        requests: Mutex::new(vec![]),
        unavailable,
        scoped: false,
      });
      let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
        reference("reporter"),
        projector.clone(),
        h.outcome.clone(),
      ))));
      let runner = FactoryNodeRunner::new(h.store.clone(), adapter, crate::factory_node_test_support::clock());
      runner
        .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
        .await
        .unwrap();
      assert!(matches!(
        runner.run_once(h.run, h.claim, h.target, None, at(12)).await.unwrap(),
        FactoryNodeStep::Completed(_)
      ));
      let before = h.store.factory_run_snapshot(h.run).await.unwrap();
      let worker = FactoryWorkStatusOutboxWorker::new(
        h.store.clone(),
        std::collections::BTreeMap::from([(
          reference("reporter"),
          projector.clone() as Arc<dyn FactoryWorkStatusProjector>,
        )]),
        FactoryReporterWorkerSettings::new(key("reporter.worker"), 10, 10).unwrap(),
        crate::factory_node_test_support::clock(),
      )
      .unwrap();
      assert_eq!(worker.run_once(at(dispatch_at)).await.unwrap().failed, 1);
      assert_eq!(worker.run_once(at(dispatch_at + 10)).await.unwrap().claimed, 0);
      let after = h.store.factory_run_snapshot(h.run).await.unwrap();
      assert_eq!(after.run, before.run);
      assert_eq!(after.flow, before.flow);
      assert_eq!(after.current, before.current);
      assert!(
        after
          .outbox
          .iter()
          .any(|row| row.state == FactoryOutboxState::Failed && row.failure == Some(FactoryOutboxFailure::Exhausted)),
        "retry/deadline exhaustion must retain its classified reason at {dispatch_at}"
      );
      assert!(projector.requests.lock().unwrap().is_empty());
    }
  });
}

#[test]
fn actions_commit_common_typed_results_and_arbitrary_status_once_across_owner_restart() {
  let h = harness(
    binding(
      "reporter",
      "set_status",
      serde_json::json!({"status":"Ожидает уточнения"}),
    ),
    permissions("reporter"),
  );
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let reporter = reporter();
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
      reference("reporter"),
      reporter.clone(),
      h.outcome.clone(),
    ))));
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      adapter.clone(),
      crate::factory_node_test_support::clock(),
    );
    assert_eq!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
        .await
        .unwrap(),
      FactoryNodeStep::Advanced
    );
    assert!(reporter.requests.lock().unwrap().is_empty());
    let FactoryNodeStep::Completed(record) = runner
      .run_once(h.run, h.claim, h.target.clone(), None, at(12))
      .await
      .unwrap()
    else {
      panic!("retained action result required");
    };
    assert_eq!(
      record.payload().value(),
      &serde_json::json!({"receipt":FactoryDigest::from_bytes([7;32])})
    );
    assert_eq!(
      h.store.factory_run_snapshot(h.run).await.unwrap().flow.data.records,
      vec![*record.clone()]
    );
    let restarted = FactoryNodeRunner::new(h.store.clone(), adapter, crate::factory_node_test_support::clock());
    assert_eq!(
      restarted
        .run_once(h.run, h.claim, h.target, None, at(13))
        .await
        .unwrap(),
      FactoryNodeStep::Completed(record)
    );
    let requests = reporter.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].status.as_str(), "Ожидает уточнения");
  });
}
#[test]
fn retained_access_profile_blocks_ungranted_action_effects_before_connector_delivery() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for missing in ["plugins", "network_hosts", "secret_profiles"] {
      let grants = FactoryPermissionSet::try_new(FactoryPermissionDraft {
        plugins: vec![reference("reporter")],
        network_hosts: vec![octacity_server_factory::NetworkHost::new("tickets.example").unwrap()],
        secret_profiles: vec![key("ticket-writer")],
        ..Default::default()
      })
      .unwrap();
      let h = harness(
        binding("reporter", "set_status", serde_json::json!({"status":"Ready"})),
        grants.clone(),
      );
      let connector = Arc::new(Reporter {
        requests: Mutex::new(vec![]),
        unavailable: false,
        scoped: true,
      });
      let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
        reference("reporter"),
        connector.clone(),
        h.outcome,
      ))));
      FactoryNodeRunner::new(
        h.store.clone(),
        adapter.clone(),
        crate::factory_node_test_support::clock(),
      )
      .run_once(h.run, h.claim, h.target, Some(h.input), at(11))
      .await
      .unwrap();
      let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
      let mut permissions = serde_json::to_value(grants).unwrap();
      permissions[missing] = serde_json::json!([]);
      let profile = FactoryAccessProfile::publish(
        FactoryAccessProfileId::generate(),
        snapshot.work.subject().project_id(),
        FactoryAccessProfileDefinition {
          name: FactoryText::new("Restricted action").unwrap(),
          permissions: serde_json::from_value(permissions).unwrap(),
        },
      )
      .unwrap();
      let mut retained = serde_json::to_value(&snapshot.admitted_flow).unwrap();
      retained["access_profile"] = serde_json::to_value(profile).unwrap();
      let admitted: AdmittedFlow = serde_json::from_value(retained).unwrap();
      let attempt = &snapshot.flow.attempts[0];
      let result = adapter
        .observe(FactoryNodeExecutionRequest {
          run_id: h.run,
          admitted: &admitted,
          work: &snapshot.work,
          input: &snapshot.flow.data.inputs[0],
          attempt,
          build: None,
          ownership: FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
          observed_at: at(12),
        })
        .await;
      assert!(
        result.is_err(),
        "{missing} removed by the accepted access profile must block the effect"
      );
      assert!(connector.requests.lock().unwrap().is_empty());
    }
  });
}

#[test]
fn invalid_plugin_parameters_claim_deadline_or_authority_cannot_reach_a_connector() {
  for invalid in 0..6 {
    let plugin = if invalid == 1 { "replacement" } else { "reporter" };
    let action = if invalid == 2 { "unknown" } else { "set_status" };
    let parameters = if invalid == 0 {
      serde_json::json!({"status":"Ready","route":"implementation"})
    } else {
      serde_json::json!({"status":"Ready"})
    };
    let h = harness(
      binding(plugin, action, parameters),
      if invalid == 5 {
        FactoryPermissionSet::deny_all()
      } else {
        permissions(plugin)
      },
    );
    crate::factory::admission::tests::factory_admission_tests::run_ready(async {
      let reporter = reporter();
      let runner = FactoryNodeRunner::new(
        h.store.clone(),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
          reference("reporter"),
          reporter.clone(),
          h.outcome,
        )))),
        crate::factory_node_test_support::clock(),
      );
      runner
        .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
        .await
        .unwrap();
      let claim = if invalid == 3 {
        FactoryDigest::from_bytes([99; 32])
      } else {
        h.claim
      };
      assert!(
        runner
          .run_once(h.run, claim, h.target, None, at(if invalid == 4 { 100 } else { 12 }))
          .await
          .is_err()
      );
      assert!(reporter.requests.lock().unwrap().is_empty());
      assert!(
        h.store
          .factory_run_snapshot(h.run)
          .await
          .unwrap()
          .flow
          .data
          .records
          .is_empty()
      );
    });
  }
}

#[test]
fn an_unknown_action_node_selects_only_its_exact_installed_executor_binding() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let h = harness(
      binding("reporter", "set_status", serde_json::json!({"status":"needs_context"})),
      permissions("reporter"),
    );
    let selected = reporter();
    let unrelated = reporter();
    let adapter = |identity, reporter| {
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
        reference(identity),
        reporter,
        h.outcome.clone(),
      )))) as Arc<dyn FactoryNodeExecutor>
    };
    let registry = FactoryNodeExecutorRegistry::new(vec![
      (
        FlowNodeKind::TrustedAction,
        NodeExecutionIdentity::External(reference("unrelated")),
        adapter("unrelated", unrelated.clone()),
      ),
      (
        FlowNodeKind::TrustedAction,
        NodeExecutionIdentity::External(reference("reporter")),
        adapter("reporter", selected.clone()),
      ),
    ])
    .unwrap();
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(registry),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert!(matches!(
      runner.run_once(h.run, h.claim, h.target, None, at(12)).await.unwrap(),
      FactoryNodeStep::Completed(_)
    ));
    assert_eq!(selected.requests.lock().unwrap()[0].status.as_str(), "needs_context");
    assert!(unrelated.requests.lock().unwrap().is_empty());
  });
}
#[test]
fn installing_the_exact_executor_resumes_the_same_durable_action_without_a_fallback() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let h = harness(
      binding("reporter", "set_status", serde_json::json!({"status":"investigated"})),
      permissions("reporter"),
    );
    let wrong_version = ImmutableReference::new(key("reporter"), key("v2"), FactoryDigest::from_bytes([2; 32]));
    let rejected_reporter = reporter();
    let wrong_adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
      wrong_version.clone(),
      rejected_reporter.clone(),
      h.outcome.clone(),
    ))));
    let registry = FactoryNodeExecutorRegistry::new(vec![(
      FlowNodeKind::TrustedAction,
      NodeExecutionIdentity::External(wrong_version),
      wrong_adapter,
    )])
    .unwrap();
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(registry),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    let pending = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .is_err()
    );
    assert!(rejected_reporter.requests.lock().unwrap().is_empty());
    assert_eq!(h.store.factory_run_snapshot(h.run).await.unwrap(), pending);

    let accepted_reporter = reporter();
    let registry = FactoryNodeExecutorRegistry::new(vec![(
      FlowNodeKind::TrustedAction,
      NodeExecutionIdentity::External(reference("reporter")),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
        reference("reporter"),
        accepted_reporter.clone(),
        h.outcome,
      )))),
    )])
    .unwrap();
    let restarted = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(registry),
      crate::factory_node_test_support::clock(),
    );
    assert!(matches!(
      restarted
        .run_once(h.run, h.claim, h.target, None, at(13))
        .await
        .unwrap(),
      FactoryNodeStep::Completed(_)
    ));
    let completed = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert_eq!(completed.flow.attempts, pending.flow.attempts);
    assert_eq!(completed.flow.data.inputs, pending.flow.data.inputs);
    assert_eq!(completed.flow.data.records.len(), 1);
    assert_eq!(accepted_reporter.requests.lock().unwrap().len(), 1);
    assert_eq!(
      accepted_reporter.requests.lock().unwrap()[0].status.as_str(),
      "investigated"
    );
  });
}

#[test]
fn connector_receives_frozen_authority_and_failure_never_commits_a_result() {
  for missing in [Some("host"), Some("secret"), Some("service"), None] {
    let permission = FactoryPermissionSet::try_new(FactoryPermissionDraft {
      plugins: vec![reference("reporter")],
      network_hosts: if missing == Some("host") {
        vec![]
      } else {
        vec![octacity_server_factory::NetworkHost::new("tickets.example").unwrap()]
      },
      secret_profiles: if missing == Some("secret") {
        vec![]
      } else {
        vec![key("ticket-writer")]
      },
      ..Default::default()
    })
    .unwrap();
    let h = harness(
      binding(
        "reporter",
        "set_status",
        serde_json::json!({"status":"cannot_reproduce"}),
      ),
      permission.clone(),
    );
    crate::factory::admission::tests::factory_admission_tests::run_ready(async {
      let reporter = Arc::new(Reporter {
        requests: Mutex::new(vec![]),
        unavailable: missing == Some("service"),
        scoped: true,
      });
      let runner = FactoryNodeRunner::new(
        h.store.clone(),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
          reference("reporter"),
          reporter.clone(),
          h.outcome,
        )))),
        crate::factory_node_test_support::clock(),
      );
      runner
        .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
        .await
        .unwrap();
      let result = runner.run_once(h.run, h.claim, h.target, None, at(12)).await;
      if missing.is_some() {
        assert!(result.is_err());
        assert!(
          h.store
            .factory_run_snapshot(h.run)
            .await
            .unwrap()
            .flow
            .data
            .records
            .is_empty()
        );
      } else {
        result.unwrap();
        assert_eq!(reporter.requests.lock().unwrap()[0].permissions, permission);
      }
    });
  }
}

struct Notification;
#[async_trait]
impl FactoryFlowActionPlugin for Notification {
  async fn cancel(
    &self,
    _: FactoryFlowActionRequest<'_>,
    _: octacity_server_domain::Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    panic!("this notification fixture has no pending operations")
  }

  fn identity(&self) -> ImmutableReference {
    reference("notification")
  }
  fn validate(&self, binding: &FlowActionBinding, _: &[FlowOutcomeDefinition]) -> Result<(), ApplicationError> {
    if binding.action() != &key("notify") {
      return Err(ApplicationError::invalid());
    }
    Ok(())
  }
  async fn execute(
    &self,
    request: FactoryFlowActionRequest<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    assert_eq!(request.input.payload().value(), &serde_json::json!(true));
    let schema = request
      .schemas
      .iter()
      .find(|schema| schema.reference().identity() == &key("action.receipt"))
      .unwrap();
    Ok(FactoryFlowActionObservation {
      discovery: None,
      outcome: key("done"),
      payload: FlowPayload::new(schema, serde_json::json!({"receipt":FactoryDigest::from_bytes([8;32])})).unwrap(),
      usage: BudgetUsage::default(),
      outbox: vec![],
    })
  }
}
#[test]
fn another_action_plugin_receives_the_common_projected_input_without_a_runtime_change() {
  use crate::factory::execution::tests::factory_reconciliation_tests::MeasuredStore;

  let h = harness(
    binding("notification", "notify", serde_json::json!({"channel":"audit"})),
    permissions("notification"),
  );
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(Notification)));
    let clock = crate::factory_node_test_support::clock();
    let runner = FactoryNodeRunner::new(h.store.clone(), adapter.clone(), clock.clone());
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    let runs = Arc::new(MeasuredStore::with_counted_publication_reads(h.store.clone()));
    let owner = FactoryFlowRunner::new(runs.clone(), adapter, Arc::new(FrozenInputs), clock);
    assert_eq!(
      owner.reconcile_flow(h.run, h.claim, at(12)).await.unwrap(),
      FactoryFlowStep::Advanced,
    );
    assert_eq!(
      runs.snapshot_reads(),
      1,
      "an admitted action already has its frozen input"
    );
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    let [record] = snapshot.flow.data.records.as_slice() else {
      panic!("completion required")
    };
    assert_eq!(
      record.payload().value()["receipt"],
      serde_json::json!(FactoryDigest::from_bytes([8; 32]))
    );
  });
}

struct AmbiguousAction {
  operation: Mutex<Option<FactoryDigest>>,
  stop_requested_at: octacity_server_domain::Timestamp,
}
#[async_trait]
impl FactoryFlowActionPlugin for AmbiguousAction {
  fn identity(&self) -> ImmutableReference {
    reference("notification")
  }
  fn validate(&self, binding: &FlowActionBinding, _: &[FlowOutcomeDefinition]) -> Result<(), ApplicationError> {
    if binding.action() != &key("notify") {
      return Err(ApplicationError::invalid());
    }
    Ok(())
  }
  async fn execute(
    &self,
    request: FactoryFlowActionRequest<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    assert!(self.operation.lock().unwrap().replace(request.operation_id).is_none());
    Err(ApplicationError::unavailable()) // The remote effect may have started despite the lost response.
  }
  async fn cancel(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: octacity_server_domain::Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    assert_eq!(Some(request.operation_id), *self.operation.lock().unwrap());
    assert_eq!(requested_at, self.stop_requested_at);
    assert_eq!(request.deadline, at(511));
    Ok(Some(BudgetUsage {
      tokens: 3,
      ..Default::default()
    }))
  }
}
#[test]
fn an_action_with_an_unknown_response_is_stopped_through_its_original_identity_after_the_deadline() {
  let h = harness(
    binding("notification", "notify", serde_json::json!({"channel":"audit"})),
    permissions("notification"),
  );
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let plugin = Arc::new(AmbiguousAction {
      operation: Mutex::new(None),
      stop_requested_at: at(13),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(plugin.clone()));
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      adapter.clone(),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert!(runner.run_once(h.run, h.claim, h.target, None, at(12)).await.is_err());
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert!(snapshot.flow.data.records.is_empty());
    let successor = FactoryClaimOwnership::new(
      key("worker"),
      FactoryClaim::new(
        FactoryClaimFence::new(FactoryDigest::from_bytes([91; 32])),
        at(512),
        at(612),
      )
      .unwrap(),
    );
    let registry = FactoryNodeExecutorRegistry::new(vec![(
      FlowNodeKind::TrustedAction,
      NodeExecutionIdentity::External(reference("notification")),
      adapter,
    )])
    .unwrap();
    let result = registry
      .cancel(
        FactoryNodeExecutionRequest {
          run_id: h.run,
          work: &snapshot.work,
          admitted: &snapshot.admitted_flow,
          input: &snapshot.flow.data.inputs[0],
          attempt: &snapshot.flow.attempts[0],
          build: None,
          ownership: successor,
          observed_at: at(513),
        },
        at(13),
      )
      .await
      .unwrap();
    assert_eq!(
      result,
      FactoryNodeCancellationStep::Stopped {
        execution: None,
        usage: BudgetUsage {
          tokens: 3,
          ..Default::default()
        }
      }
    );
    assert_eq!(
      h.store.factory_run_snapshot(h.run).await.unwrap(),
      snapshot,
      "the adapter itself cannot select a graph transition"
    );
  });
}

#[test]
fn an_expired_trusted_action_settles_its_original_operation_and_leaves_running_without_a_user_cancel() {
  let h = harness(
    binding("notification", "notify", serde_json::json!({"channel":"audit"})),
    permissions("notification"),
  );
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(AmbiguousAction {
        operation: Mutex::new(None),
        stop_requested_at: at(511),
      }))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .is_err()
    );
    let claim = h
      .store
      .claim_factory_runs(ClaimFactoryRuns::new(key("successor"), at(512), at(612), 1).unwrap())
      .await
      .unwrap()
      .remove(0)
      .record;
    assert_eq!(
      runner
        .run_once(h.run, claim.id, h.target.clone(), None, at(513))
        .await
        .expect("an expired trusted action must reconcile its stop instead of rejecting every observation"),
      FactoryNodeStep::ExecutionStopped,
    );
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert_eq!(snapshot.run.state(), FactoryRunState::Stopped);
    assert!(
      snapshot.controls.is_empty(),
      "deadline handling needs no user cancellation"
    );
    assert!(
      snapshot.flow.data.records.is_empty(),
      "an unknown remote response is not a successful result"
    );
    assert_eq!(snapshot.flow.data.stops.len(), 1);
    assert_eq!(snapshot.flow.data.stops[0].usage().tokens, 3);
    assert_eq!(
      snapshot.flow.data.stops[0].reason(),
      FlowNodeStopReason::ExecutionFailed
    );
    assert_eq!(
      runner.run_once(h.run, claim.id, h.target, None, at(514)).await.unwrap(),
      FactoryNodeStep::ExecutionStopped
    );
    assert_eq!(h.store.factory_run_snapshot(h.run).await.unwrap(), snapshot);
  });
}

struct Publisher {
  requests: Mutex<Vec<FactoryCandidatePublicationRequest>>,
  published: Mutex<Option<FactoryCandidatePublication>>,
  publish_error: Mutex<Option<ApplicationError>>,
  first_recovery_error: Mutex<Option<ApplicationError>>,
}
#[async_trait]
impl FactoryCandidatePublisher for Publisher {
  async fn observe(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    let publication = self.published.lock().unwrap().clone();
    if let Some(ref publication) = publication {
      if let Some(error) = self.first_recovery_error.lock().unwrap().take() {
        return Err(error);
      }
      assert_eq!(publication.candidate, request.candidate);
    }
    Ok(publication)
  }
  async fn publish(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    self.requests.lock().unwrap().push(request.clone());
    let publication = FactoryCandidatePublication {
      operation_id: request.operation_id,
      candidate: request.candidate.clone(),
      receipt: FactoryDigest::from_bytes([88; 32]),
      facts: FactoryPublicationFacts::new(
        "refs/heads/reviewed-candidate".into(),
        request.candidate.candidate_revision().clone(),
        "23".into(),
        FactoryReviewState::Open,
      )
      .unwrap(),
      usage: BudgetUsage::default(),
    };
    *self.published.lock().unwrap() = Some(publication.clone());
    if let Some(error) = self.publish_error.lock().unwrap().take() {
      return Err(error);
    }
    Ok(publication)
  }
  async fn cancel(
    &self,
    request: &FactoryCandidatePublicationRequest,
    requested_at: octacity_server_domain::Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    if let Some(error) = self.first_recovery_error.lock().unwrap().take() {
      return Err(error);
    }
    Ok(Some(BudgetUsage {
      elapsed_millis: u64::try_from(requested_at.unix_millis() - request.started_at.unix_millis()).unwrap(),
      ..Default::default()
    }))
  }
}
fn publication_schema() -> FlowDataSchema {
  FlowDataSchema::new(
    key("candidate.receipt"),
    key("v1"),
    FlowValueSchema::Object {
      fields: [
        (
          key("external"),
          FlowFieldSchema::required(FlowValueSchema::Object {
            fields: [
              (
                key("branch_reference"),
                FlowFieldSchema::required(FlowValueSchema::String {
                  min_bytes: 1,
                  max_bytes: 1024,
                }),
              ),
              (
                key("remote_head"),
                FlowFieldSchema::required(FlowValueSchema::String {
                  min_bytes: 1,
                  max_bytes: 256,
                }),
              ),
              (
                key("review_identity"),
                FlowFieldSchema::required(FlowValueSchema::String {
                  min_bytes: 1,
                  max_bytes: 256,
                }),
              ),
              (
                key("review_state"),
                FlowFieldSchema::required(FlowValueSchema::Enum {
                  values: vec![
                    serde_json::json!("open"),
                    serde_json::json!("closed"),
                    serde_json::json!("merged_externally"),
                  ],
                }),
              ),
            ]
            .into_iter()
            .collect(),
          }),
        ),
        (
          key("receipt"),
          FlowFieldSchema::required(FlowValueSchema::String {
            min_bytes: 64,
            max_bytes: 64,
          }),
        ),
        (
          key("candidate_revision"),
          FlowFieldSchema::required(FlowValueSchema::String {
            min_bytes: 1,
            max_bytes: 128,
          }),
        ),
        (
          key("changeset_digest"),
          FlowFieldSchema::required(FlowValueSchema::String {
            min_bytes: 64,
            max_bytes: 64,
          }),
        ),
      ]
      .into_iter()
      .collect(),
    },
  )
  .unwrap()
}
fn attach_candidate(h: &mut Harness) -> CandidateSubject {
  let candidate = CandidateSubject::new(
    h.input.exact_resource().unwrap().clone(),
    octacity_server_domain::ImmutableRevision::new("reviewed-candidate").unwrap(),
    FactoryDigest::from_bytes([77; 32]),
  );
  let subject = FactoryTaskSubject::Candidate(candidate.clone());
  let entries = [("candidate_bytes", 41), ("candidate_manifest", 42)]
    .into_iter()
    .map(|(name, seed)| {
      let artifact = FactoryArtifactReference::new(
        octacity_server_domain::ArtifactId::generate(),
        FactoryDigest::from_bytes([seed; 32]),
        100,
      )
      .unwrap();
      ContextManifestEntry::new(
        ContextSourceKind::Specification,
        key(name),
        subject.clone(),
        FactoryContextReference::Artifact(artifact.clone()),
        artifact.content_digest(),
        100,
        FactorySafeText::new("Reviewed exact bytes").unwrap(),
        FactoryDigest::from_bytes([9; 32]),
      )
      .unwrap()
    })
    .collect();
  h.input = h
    .input
    .clone()
    .with_context(
      ContextManifest::new(
        ContextManifestId::generate(),
        subject,
        FactoryDigest::from_bytes([9; 32]),
        entries,
      )
      .unwrap(),
      vec![],
    )
    .unwrap();
  candidate
}
#[test]
fn installed_candidate_publisher_accepts_issue_display_on_its_exact_receipt() {
  let binding = binding(
    "publisher",
    "publish_candidate",
    serde_json::json!({
      "bundle":"candidate_bytes", "manifest":"candidate_manifest", "target":reference("production"),
      "require_review_url": true
    }),
  );
  let installed = FlowOutcomeDefinition::new(
    key("published"),
    FlowOutcomeKind::Success,
    publication_schema().reference().clone(),
  );
  let publisher = Arc::new(Publisher {
    requests: Mutex::new(vec![]),
    published: Mutex::new(None),
    publish_error: Mutex::new(None),
    first_recovery_error: Mutex::new(None),
  });
  let action = FactoryCandidatePublicationAction::new(reference("publisher"), publisher, installed.clone());
  let displayed = installed
    .with_public_result(true)
    .with_issue_presentation(Some(FlowIssuePresentation::PublicationV1 { slot: None }));
  assert!(action.validate(&binding, &[displayed]).is_ok());
  assert!(
    action
      .validate(
        &binding,
        &[FlowOutcomeDefinition::new(
          key("published"),
          FlowOutcomeKind::Success,
          reference("other.receipt"),
        )]
      )
      .is_err()
  );
}

#[test]
fn factory_installation_requires_a_run_journal_for_candidate_publication() {
  let identity = reference("publisher");
  let publisher = Arc::new(Publisher {
    requests: Mutex::default(),
    published: Mutex::default(),
    publish_error: Mutex::default(),
    first_recovery_error: Mutex::default(),
  });
  let outcome = FlowOutcomeDefinition::new(
    key("published"),
    FlowOutcomeKind::Success,
    publication_schema().reference().clone(),
  );
  let action = || FactoryCandidatePublicationAction::new(identity.clone(), publisher.clone(), outcome.clone());
  let install = |action| {
    crate::FactoryNodeExecutorRegistry::new(vec![(
      FlowNodeKind::TrustedAction,
      NodeExecutionIdentity::External(identity.clone()),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(action))),
    )])
  };
  assert!(
    install(action()).is_err(),
    "Factory cannot advertise a publisher that has no durable write journal"
  );
  let store = Arc::new(store_testing::InMemoryFactoryConfigurationStore::new());
  assert!(install(action().with_run_store(store)).is_ok());
  assert!(publisher.requests.lock().unwrap().is_empty());
}

#[test]
fn prepared_review_metadata_flows_through_the_trusted_publication_action() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({
          "bundle":"candidate_bytes", "manifest":"candidate_manifest", "target":reference("production"),
          "review_metadata":{"value":{"mapping":"constant","value":{"title":"Fix public API", "summary":"Verified against the accepted contract."}}}
        }),
      ),
      permissions("publisher"),
      publication_schema(),
    );
    let candidate = attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(None),
      first_recovery_error: Mutex::new(None),
    });
    let adapter = FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
        .with_run_store(h.store.clone()),
    ));
    let runner = FactoryNodeRunner::new(h.store, Arc::new(adapter), crate::factory_node_test_support::clock());
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    let step = runner.run_once(h.run, h.claim, h.target, None, at(12)).await.unwrap();
    assert!(matches!(step, FactoryNodeStep::Completed(_)));
    let requests = publisher.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].candidate, candidate);
    assert_eq!(requests[0].target, reference("production"));
    let review = requests[0].review_metadata.as_ref().unwrap();
    assert_eq!(review.title(), "Fix public API");
    assert_eq!(review.summary(), "Verified against the accepted contract.");
  });
}

#[test]
fn exact_candidate_publication_recovers_a_lost_response_without_another_write() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let schema = publication_schema();
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({"bundle":"candidate_bytes", "manifest":"candidate_manifest", "target":reference("review_branch")}),
      ),
      permissions("publisher"),
      schema,
    );
    let candidate = attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(Some(ApplicationError::unavailable())),
      first_recovery_error: Mutex::new(Some(ApplicationError::unavailable())),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
        .with_run_store(h.store.clone()),
    )));
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      adapter.clone(),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    let claim_at = |millis| ClaimFactoryRuns::new(key("worker"), at(millis), at(700), 1).unwrap();
    let initial = h.store.claim_factory_runs(claim_at(12)).await.unwrap().remove(0);
    let unknown = runner
      .run_once(h.run, initial.record.id, h.target.clone(), None, at(12))
      .await;
    let waiting = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert!(waiting.flow.data.records.is_empty());
    let diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&waiting).unwrap();
    let recovery = diagnostics.publication_recovery.unwrap();
    assert_eq!(recovery.node_attempt_id, waiting.flow.attempts[0].id());
    assert_eq!(recovery.phase, None, "an interrupted response is not a timeout");
    let restarted = FactoryNodeRunner::new(h.store.clone(), adapter, crate::factory_node_test_support::clock());
    let eligible = h.store.claim_factory_runs(claim_at(13)).await.unwrap();
    assert_eq!(
      eligible.len(),
      1,
      "the worker must retry the read before the original attempt deadline"
    );
    assert_eq!(unknown.unwrap(), FactoryNodeStep::Waiting);
    let FactoryNodeStep::Completed(record) = restarted
      .run_once(h.run, eligible[0].record.id, h.target, None, at(13))
      .await
      .unwrap()
    else {
      panic!("exact observed publication required")
    };
    assert_eq!(
      record.payload().value(),
      &serde_json::json!({"receipt":FactoryDigest::from_bytes([88;32]),"candidate_revision":"reviewed-candidate","changeset_digest":FactoryDigest::from_bytes([77;32]),
        "external":{"branch_reference":"refs/heads/reviewed-candidate","remote_head":"reviewed-candidate","review_identity":"23","review_state":"open"}})
    );
    assert_eq!(
      record.discovery().and_then(FlowDiscoveryFacts::candidate_subject),
      Some(&candidate)
    );
    let requests = publisher.requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].candidate, candidate);
    assert_eq!(requests[0].cycle_id, h.input.cycle_id());
    assert_eq!(requests[0].accepted_input_digest, h.input.digest().unwrap());
    assert_eq!(requests[0].deadline, at(511));
    assert_eq!(requests[0].started_at, at(11));
    assert_eq!(requests[0].authority_expires_at, at(700));
  });
}

#[test]
fn publication_reports_conflict_confirmed_while_recovering_the_lost_response() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":reference("review_branch")}),
      ),
      permissions("publisher"),
      publication_schema(),
    );
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(Some(ApplicationError::unavailable())),
      first_recovery_error: Mutex::new(Some(ApplicationError::PreconditionFailed)),
    });
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(
        FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
          .with_run_store(h.store.clone()),
      ))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert!(matches!(
      runner.run_once(h.run, h.claim, h.target, None, at(12)).await,
      Err(ApplicationError::PreconditionFailed)
    ));
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn publication_timeout_recovers_the_original_pr_under_a_new_claim_after_review_expiry() {
  check_publication_timeout_recovery(101, false, None, []);
}

#[test]
fn publication_timeout_recovers_after_repeated_transient_reads_before_the_attempt_deadline() {
  check_publication_timeout_recovery(
    101,
    false,
    None,
    [
      ApplicationError::PublicationTimedOut(FactoryPublicationPhase::ReadPullRequest),
      ApplicationError::unavailable(),
    ],
  );
}

#[test]
fn publication_timeout_retains_the_original_phase_and_confirmed_usage_at_the_attempt_deadline() {
  check_publication_timeout_recovery(512, true, None, []);
}

#[test]
fn publication_timeout_failed_cancellation_keeps_the_wait_without_appending_history() {
  check_publication_timeout_recovery(512, true, None, [ApplicationError::unavailable()]);
}

#[test]
fn publication_timeout_retains_the_phase_when_the_first_recovery_read_is_throttled() {
  check_publication_timeout_recovery(18, false, Some(18), []);
}

fn check_publication_timeout_recovery(
  first_retry_at: i64,
  expired: bool,
  first_retry_after: Option<i64>,
  read_failures: impl IntoIterator<Item = ApplicationError>,
) {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    use octacity_server_factory::{FactoryPublicationPhase, FlowResultRejection};

    let mut h = publication_expiry_fixture();
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(Some(ApplicationError::PublicationTimedOut(
        FactoryPublicationPhase::PushBranch,
      ))),
      first_recovery_error: Mutex::new(Some(
        first_retry_after.map_or_else(ApplicationError::unavailable, |retry| {
          ApplicationError::PublicationDeferred(at(retry))
        }),
      )),
    });
    let runner = || {
      FactoryNodeRunner::new(
        h.store.clone(),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(
          FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
            .with_run_store(h.store.clone()),
        ))),
        crate::factory_node_test_support::clock(),
      )
    };
    let initial = runner();
    initial
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    assert_eq!(
      initial
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting,
    );
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert!(snapshot.flow.data.stops.is_empty());
    let attempt = snapshot.flow.attempts[0].id();
    let diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
    let wire = serde_json::to_value(diagnostics).unwrap();
    assert!(wire.get("execution_failure").is_none());
    assert_eq!(
      wire["publication_recovery"],
      serde_json::json!({
        "node_attempt_id": attempt,
        "node": h.target.node,
        "phase": "push_branch"
      })
    );
    if let Some(retry_at) = first_retry_after {
      assert!(
        h.store
          .claim_factory_runs(ClaimFactoryRuns::new(key("early-worker"), at(retry_at - 1), at(700), 1).unwrap())
          .await
          .unwrap()
          .is_empty()
      );
    }
    drop(initial);
    let mut reclaimed_at = first_retry_at;
    let mut read_failures = read_failures.into_iter();
    let step = loop {
      let claimed = h
        .store
        .claim_factory_runs(
          ClaimFactoryRuns::new(key("replacement"), at(reclaimed_at), at(reclaimed_at + 600), 1).unwrap(),
        )
        .await
        .unwrap();
      assert_eq!(
        claimed.len(),
        1,
        "a failed read must allow another poll before the lease ends"
      );
      let failure = read_failures.next();
      let retry = failure.is_some();
      *publisher.first_recovery_error.lock().unwrap() = failure;
      let step = runner()
        .run_once(h.run, claimed[0].record.id, h.target.clone(), None, at(reclaimed_at))
        .await;
      if !retry {
        break step.unwrap();
      }
      let after_retry = h.store.factory_run_snapshot(h.run).await.unwrap();
      assert_eq!(
        after_retry.run.version(),
        snapshot.run.version(),
        "another observation must not advance the Run version"
      );
      assert_eq!(after_retry.budgets, snapshot.budgets);
      assert_eq!(after_retry.lifecycle_checkpoints, snapshot.lifecycle_checkpoints);
      assert_eq!(
        after_retry.recovering_action(attempt),
        Some(&FlowResultRejection::PublicationTimedOut {
          phase: FactoryPublicationPhase::PushBranch
        })
      );
      if expired {
        assert!(matches!(step, Err(ApplicationError::Store(StoreError::Unavailable))));
        assert_eq!(after_retry.current_claim, Some(claimed[0].record.clone()));
        reclaimed_at += 600;
      } else {
        assert_eq!(step.unwrap(), FactoryNodeStep::Waiting);
        reclaimed_at += 1;
      }
    };
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert!(snapshot.recovering_action(attempt).is_none());
    let diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
    assert!(
      serde_json::to_value(&diagnostics)
        .unwrap()
        .get("publication_recovery")
        .is_none()
    );
    if expired {
      assert_eq!(step, FactoryNodeStep::ExecutionStopped);
      let stop = &snapshot.flow.data.stops[0];
      assert_eq!(stop.usage().elapsed_millis, 500);
      let failure = diagnostics.execution_failure.unwrap();
      assert_eq!(failure.node_attempt_id, attempt);
      assert_eq!(
        failure.rejection,
        Some(FlowResultRejection::PublicationTimedOut {
          phase: FactoryPublicationPhase::PushBranch
        }),
      );
    } else {
      let FactoryNodeStep::Completed(record) = step else {
        panic!("the replacement observer must recover the original PR");
      };
      assert_eq!(record.node_attempt_id(), attempt);
      assert_eq!(record.payload().value()["external"]["review_identity"], "23");
      assert_eq!(
        record.payload().value()["receipt"],
        serde_json::json!(FactoryDigest::from_bytes([88; 32]))
      );
    }
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn publication_rejects_an_unversioned_target_policy_before_external_effects() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":"mutable-alias"}),
      ),
      permissions("publisher"),
      publication_schema(),
    );
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(None),
      first_recovery_error: Mutex::new(None),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
        .with_run_store(h.store.clone()),
    )));
    let runner = FactoryNodeRunner::new(h.store.clone(), adapter, crate::factory_node_test_support::clock());
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    assert!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .is_err(),
      "mutable target aliases cannot redirect frozen publication requests"
    );
    assert!(publisher.requests.lock().unwrap().is_empty());
  });
}

#[test]
fn publication_rejects_an_incompatible_receipt_contract_before_any_external_write() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = harness(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":reference("review_branch")}),
      ),
      permissions("publisher"),
    );
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(None),
      first_recovery_error: Mutex::new(None),
    });
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(
        FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
          .with_run_store(h.store.clone()),
      ))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert!(runner.run_once(h.run, h.claim, h.target, None, at(12)).await.is_err());
    assert!(
      publisher.requests.lock().unwrap().is_empty(),
      "invalid output contracts must fail before credentials or publication"
    );
  });
}

fn publication_expiry_fixture() -> Harness {
  harness_with_result(
    binding(
      "publisher",
      "publish_candidate",
      serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":reference("review_branch"),"valid_until":{"value":{"mapping":"constant","value":14}}}),
    ),
    permissions("publisher"),
    publication_schema(),
  )
}

#[test]
fn lost_publication_can_be_observed_after_review_expiry_without_republishing() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = publication_expiry_fixture();
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(Some(ApplicationError::unavailable())),
      first_recovery_error: Mutex::new(Some(ApplicationError::unavailable())),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
        .with_run_store(h.store.clone()),
    )));
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      adapter.clone(),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert_eq!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    let replacement = h
      .store
      .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), at(14), at(700), 1).unwrap())
      .await
      .unwrap()
      .remove(0);
    let restarted = FactoryNodeRunner::new(h.store, adapter, crate::factory_node_test_support::clock());
    let FactoryNodeStep::Completed(record) = restarted
      .run_once(h.run, replacement.record.id, h.target, None, at(14))
      .await
      .unwrap()
    else {
      panic!("review expiry must allow observing the original PR");
    };
    assert_eq!(record.payload().value()["external"]["review_identity"], "23");
    assert_eq!(
      record.payload().value()["receipt"],
      serde_json::json!(FactoryDigest::from_bytes([88; 32]))
    );
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn publication_recovers_the_original_pr_when_write_authority_expires_after_observation() {
  check_publication_recovers_after_write_expiry(None);
}

#[test]
fn publication_retries_an_unavailable_read_after_write_authority_expires() {
  check_publication_recovers_after_write_expiry(Some(ApplicationError::unavailable()));
}

#[test]
fn accepted_publication_only_reads_after_restart_even_when_the_review_is_hidden() {
  check_initial_publication_recovery(
    [Ok(false), Ok(false), Ok(false), Ok(true)],
    [12, 13, 14, 15],
    None,
    None,
    1,
  );
}

#[test]
fn a_lost_pr_write_reply_only_retries_reads_while_writing_is_still_allowed() {
  for failure in [
    ApplicationError::PublicationTimedOut(FactoryPublicationPhase::CreatePullRequest),
    ApplicationError::unavailable(),
  ] {
    check_initial_publication_recovery(
      [Ok(false), Ok(false), Ok(false), Ok(true)],
      [12, 13, 14],
      None,
      Some(failure),
      1,
    );
  }
}

#[test]
fn an_acknowledged_pr_is_confirmed_while_another_run_in_the_batch_is_busy() {
  check_publication_confirmation_pass(None);
}

#[test]
fn a_confirmation_deadline_leaves_the_ack_available_for_the_next_worker() {
  // The attempt starts at 11 and has a 500 ms budget. Resume at 13 with each deadline first.
  for (lease_end, expected_timeout) in [(101, 88), (1_000, 498)] {
    check_publication_confirmation_pass(Some((lease_end, expected_timeout)));
  }
}

struct FrozenInputs;
#[async_trait]
impl FactoryFlowInputPreparer for FrozenInputs {
  async fn prepare(&self, _: &FactoryRunSnapshot, _: &FactoryNodeTarget) -> Result<FlowNodeInput, ApplicationError> {
    panic!("the Run already has frozen inputs")
  }
}

struct ConfirmationClock(Timestamp);

impl FactoryExecutionClock for ConfirmationClock {
  fn now(&self) -> Result<Timestamp, ApplicationError> {
    Ok(self.0)
  }
}

async fn start_publication_with_ack(
  first_recovery_error: Option<ApplicationError>,
) -> (Harness, Arc<Publisher>, Arc<FactoryFlowActionAdapter>) {
  let mut h = publication_expiry_fixture();
  attach_candidate(&mut h);
  let publisher = Arc::new(Publisher {
    requests: Mutex::default(),
    published: Mutex::default(),
    publish_error: Mutex::new(Some(ApplicationError::PublicationWriteAccepted(Some(
      FactorySafeText::new("23").unwrap(),
    )))),
    first_recovery_error: Mutex::new(first_recovery_error),
  });
  let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
    FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
      .with_run_store(h.store.clone()),
  )));
  FactoryNodeRunner::new(
    h.store.clone(),
    adapter.clone(),
    crate::factory_node_test_support::clock(),
  )
  .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
  .await
  .unwrap();
  (h, publisher, adapter)
}

#[test]
fn losing_the_first_confirmation_claim_does_not_stop_the_replacement_workers_run() {
  use crate::factory::execution::tests::factory_reconciliation_tests::{MeasuredStore, run_to_completion};

  run_to_completion(async {
    let (h, publisher, adapter) = start_publication_with_ack(None).await;
    let measured = Arc::new(MeasuredStore::with_confirmation_takeover(h.store.clone()));
    let flow = FactoryFlowRunner::new(
      measured,
      adapter,
      Arc::new(FrozenInputs),
      Arc::new(ConfirmationClock(at(12))),
    )
    .with_publication_confirmation_timer(|_| Box::pin(std::future::pending()));

    let first = flow.reconcile_flow(h.run, h.claim, at(12)).await.unwrap();
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert_eq!(snapshot.run.state(), FactoryRunState::Waiting);
    assert_eq!(first, FactoryFlowStep::Waiting);
    assert!(
      snapshot
        .action_recovery(snapshot.flow.attempts[0].id())
        .unwrap()
        .accepted_write
        .is_some()
    );
    let replacement = snapshot.current_claim.unwrap();
    assert_eq!(replacement.owner, key("replacement"));

    let resumed = flow.reconcile_flow(h.run, replacement.id, at(13)).await.unwrap();
    assert_eq!(resumed, FactoryFlowStep::Advanced);
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    assert_eq!(
      snapshot.flow.data.records[0].payload().value()["external"]["review_identity"],
      "23"
    );
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn first_and_resumed_confirmation_settle_without_a_followup_read() {
  use crate::factory::execution::tests::factory_reconciliation_tests::MeasuredStore;
  use std::{
    future::Future as _,
    task::{Context, Poll, Waker},
  };

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for restart in [false, true] {
      let (h, publisher, adapter) = start_publication_with_ack(None).await;
      let (owner, now) = if restart {
        FactoryNodeRunner::new(
          h.store.clone(),
          adapter.clone(),
          crate::factory_node_test_support::clock(),
        )
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap();
        (key("replacement"), at(13))
      } else {
        (key("worker"), at(12))
      };
      let clock = Arc::new(ConfirmationClock(now));
      let measured = Arc::new(MeasuredStore::new(h.store.clone()));
      let flow = FactoryFlowRunner::new(h.store.clone(), adapter, Arc::new(FrozenInputs), clock.clone())
        .with_publication_confirmation_timer(|_| Box::pin(std::future::pending()));
      let worker = FactoryReconciler::with_clock(measured.clone(), owner, 1, 1, clock, Arc::new(flow)).unwrap();
      let shutdown = FactoryReconciliationShutdown::new();
      let mut pass = std::pin::pin!(worker.run_once(now, at(100), &shutdown));
      let mut context = Context::from_waker(Waker::noop());
      assert!(pass.as_mut().poll(&mut context).is_pending());
      let result = pass.as_mut().poll(&mut context);
      let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
      assert_eq!(
        snapshot.flow.data.records[0].payload().value()["external"]["review_identity"],
        "23"
      );
      let Poll::Ready(Ok(outcome)) = result else {
        panic!("a durable receipt must release the worker without waiting for a version read");
      };
      assert_eq!(outcome.failed, 0);
      assert_eq!(outcome.waiting, 0);
      assert_eq!(measured.snapshot_reads(), 1);
      assert_eq!(publisher.requests.lock().unwrap().len(), 1);
    }
  });
}

#[test]
fn permanent_confirmation_errors_are_retained_on_first_ack_and_after_restart() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for restart in [true, false] {
      let (h, publisher, adapter) = start_publication_with_ack(Some(ApplicationError::invalid())).await;
      let clock = crate::factory_node_test_support::clock();
      let (claim_id, now) = if restart {
        FactoryNodeRunner::new(h.store.clone(), adapter.clone(), clock.clone())
          .run_once(h.run, h.claim, h.target.clone(), None, at(12))
          .await
          .unwrap();
        let replacement = h
          .store
          .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), at(13), at(101), 1).unwrap())
          .await
          .unwrap()
          .remove(0);
        (replacement.record.id, at(13))
      } else {
        (h.claim, at(12))
      };
      let flow = FactoryFlowRunner::new(h.store.clone(), adapter, Arc::new(FrozenInputs), clock)
        .with_publication_confirmation_timer(|_| Box::pin(std::future::pending()));
      let step = flow.reconcile_flow(h.run, claim_id, now).await.unwrap();
      let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
      crate::factory_node_test_support::assert_stopped_at_node(&snapshot, h.target.node.as_str());
      assert_eq!(step, FactoryFlowStep::Advanced);
      assert_eq!(publisher.requests.lock().unwrap().len(), 1);
    }
  });
}

fn check_publication_confirmation_pass(replacement_window: Option<(i64, u128)>) {
  use std::{
    future::{Future as _, poll_fn},
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Poll, Waker},
  };

  struct BatchExecutor {
    delivery: FactoryFlowActionAdapter,
    busy: FactoryRunId,
    started: AtomicBool,
    released: AtomicBool,
    stall_confirmation: bool,
    confirmation_started: AtomicBool,
  }
  #[async_trait]
  impl FactoryNodeExecutor for BatchExecutor {
    async fn observe(
      &self,
      request: FactoryNodeExecutionRequest<'_>,
    ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
      if request.run_id == self.busy {
        self.started.store(true, Ordering::SeqCst);
        poll_fn(|_| {
          if self.released.load(Ordering::SeqCst) {
            Poll::Ready(())
          } else {
            Poll::Pending
          }
        })
        .await;
        return Ok(FactoryNodeExecutionStep::Waiting { execution: None });
      }
      poll_fn(|_| {
        if self.started.load(Ordering::SeqCst) {
          Poll::Ready(())
        } else {
          Poll::Pending
        }
      })
      .await;
      self.delivery.observe(request).await
    }

    async fn observe_recovery(
      &self,
      request: FactoryNodeExecutionRequest<'_>,
      recovery: &FactoryActionRecovery,
    ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
      self.confirmation_started.store(true, Ordering::SeqCst);
      if self.stall_confirmation {
        std::future::pending::<()>().await;
      }
      self.delivery.observe_recovery(request, recovery).await
    }

    async fn cancel(
      &self,
      _: FactoryNodeExecutionRequest<'_>,
      _: Timestamp,
    ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
      panic!("both Runs still have time left")
    }
  }
  let stall_confirmation = replacement_window.is_some();
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut delivery = publication_expiry_fixture();
    attach_candidate(&mut delivery);
    let busy = harness_in_store(
      binding("other", "set_status", serde_json::json!({"status":"ready"})),
      permissions("other"),
      delivery.store.clone(),
    );
    let publisher = Arc::new(Publisher {
      requests: Mutex::default(),
      published: Mutex::default(),
      publish_error: Mutex::new(Some(ApplicationError::PublicationWriteAccepted(Some(
        FactorySafeText::new("23").unwrap(),
      )))),
      first_recovery_error: Mutex::default(),
    });
    let executor = Arc::new(BatchExecutor {
      delivery: FactoryFlowActionAdapter::new(Arc::new(
        FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), delivery.outcome)
          .with_run_store(delivery.store.clone()),
      )),
      busy: busy.run,
      started: AtomicBool::new(false),
      released: AtomicBool::new(false),
      stall_confirmation,
      confirmation_started: AtomicBool::new(false),
    });
    let runner = FactoryNodeRunner::new(
      delivery.store.clone(),
      executor.clone(),
      crate::factory_node_test_support::clock(),
    );
    for (run, claim, target, input) in [
      (delivery.run, delivery.claim, delivery.target, delivery.input),
      (busy.run, busy.claim, busy.target, busy.input),
    ] {
      runner.run_once(run, claim, target, Some(input), at(11)).await.unwrap();
    }
    let clock = Arc::new(ConfirmationClock(at(12)));
    let timer_executor = executor.clone();
    let durations = Arc::new(Mutex::new(Vec::new()));
    let timer_durations = durations.clone();
    let flow = Arc::new(
      FactoryFlowRunner::new(
        delivery.store.clone(),
        executor.clone(),
        Arc::new(FrozenInputs),
        clock.clone(),
      )
      .with_publication_confirmation_timer(move |remaining| {
        timer_durations.lock().unwrap().push(remaining.as_millis());
        let executor = timer_executor.clone();
        Box::pin(poll_fn(move |_| {
          if stall_confirmation && executor.confirmation_started.load(Ordering::SeqCst) {
            Poll::Ready(())
          } else {
            Poll::Pending
          }
        }))
      }),
    );
    let worker =
      FactoryReconciler::with_clock(delivery.store.clone(), key("worker"), 2, 2, clock, flow.clone()).unwrap();
    let shutdown = FactoryReconciliationShutdown::new();
    let mut pass = std::pin::pin!(worker.run_once(at(12), at(100), &shutdown));
    let mut context = Context::from_waker(Waker::noop());
    assert!(pass.as_mut().poll(&mut context).is_pending());
    assert!(executor.started.load(Ordering::SeqCst));
    assert!(pass.as_mut().poll(&mut context).is_pending());

    let snapshot = delivery.store.factory_run_snapshot(delivery.run).await.unwrap();
    assert!(executor.confirmation_started.load(Ordering::SeqCst));
    let receipt = snapshot
      .flow
      .data
      .records
      .iter()
      .any(|record| record.payload().value()["external"]["review_identity"] == "23");
    if let Some((lease_end, expected_timeout)) = replacement_window {
      assert!(!receipt);
      assert!(
        snapshot
          .action_recovery(snapshot.flow.attempts[0].id())
          .unwrap()
          .accepted_write
          .is_some()
      );
      let replacement = delivery
        .store
        .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), at(13), at(lease_end), 2).unwrap())
        .await
        .unwrap();
      let replacement = replacement.iter().find(|claim| claim.run_id == delivery.run).unwrap();
      executor.confirmation_started.store(false, Ordering::SeqCst);
      let replacement_clock = ConfirmationClock(at(13));
      let measured =
        crate::factory::execution::tests::factory_reconciliation_tests::MeasuredStore::new(delivery.store.clone());
      let mut resumed = std::pin::pin!(flow.reconcile_claimed_flow(&measured, replacement, &replacement_clock));
      assert!(resumed.as_mut().poll(&mut context).is_pending());
      assert!(!executor.confirmation_started.load(Ordering::SeqCst));
      assert_eq!(
        durations.lock().unwrap().get(1),
        Some(&expected_timeout),
        "the resumed confirmation must start its timer before the state load completes"
      );
      assert!(
        matches!(
          resumed.as_mut().poll(&mut context),
          Poll::Ready(Ok(FactoryFlowStep::Waiting))
        ),
        "the restarted worker must stop a stalled confirmation at the original deadline"
      );
      assert!(
        executor.confirmation_started.load(Ordering::SeqCst),
        "the replacement must read the PR"
      );
      let snapshot = delivery.store.factory_run_snapshot(delivery.run).await.unwrap();
      assert!(
        snapshot
          .action_recovery(snapshot.flow.attempts[0].id())
          .unwrap()
          .accepted_write
          .is_some()
      );
      if lease_end == 1_000 {
        assert!(
          snapshot.current_claim.is_none(),
          "an expired attempt must not wait for the rest of the replacement lease"
        );
      }
    } else {
      assert!(
        receipt,
        "the PR receipt must be committed while the other Run still holds the batch"
      );
    }
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
    executor.released.store(true, Ordering::SeqCst);
    let Poll::Ready(Ok(outcome)) = pass.as_mut().poll(&mut context) else {
      panic!("the batch must finish after releasing the other Run, even if the PR read stalled");
    };
    assert_eq!(outcome.claimed, 2);
  });
}

#[test]
fn a_replacement_worker_does_not_repeat_a_pr_write_interrupted_before_checkpointing() {
  use std::{
    future::Future as _,
    sync::atomic::{AtomicBool, Ordering},
    task::{Context, Waker},
  };

  struct InterruptedPublisher {
    remote: Publisher,
    visible: AtomicBool,
    interrupted: AtomicBool,
  }

  #[async_trait]
  impl FactoryCandidatePublisher for InterruptedPublisher {
    async fn observe(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
      if self.visible.load(Ordering::SeqCst) {
        self.remote.observe(request).await
      } else {
        Ok(None)
      }
    }

    async fn publish(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<FactoryCandidatePublication, ApplicationError> {
      let accepted = self.remote.publish(request).await;
      if !self.interrupted.swap(true, Ordering::SeqCst) {
        std::future::pending::<()>().await;
      }
      accepted?;
      Err(ApplicationError::PublicationWriteAccepted(None))
    }

    async fn cancel(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: octacity_server_domain::Timestamp,
    ) -> Result<Option<BudgetUsage>, ApplicationError> {
      panic!("the receipt can be read before the original attempt deadline")
    }
  }

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({
          "bundle":"candidate_bytes", "manifest":"candidate_manifest", "target":reference("review_branch")
        }),
      ),
      permissions("publisher"),
      publication_schema(),
    );
    attach_candidate(&mut h);
    let publisher = Arc::new(InterruptedPublisher {
      remote: Publisher {
        requests: Mutex::default(),
        published: Mutex::default(),
        publish_error: Mutex::default(),
        first_recovery_error: Mutex::default(),
      },
      visible: AtomicBool::new(false),
      interrupted: AtomicBool::new(false),
    });
    let runner = || {
      FactoryNodeRunner::new(
        h.store.clone(),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(
          FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
            .with_run_store(h.store.clone()),
        ))),
        crate::factory_node_test_support::clock(),
      )
    };
    let first = runner();
    first
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    {
      let mut in_flight = std::pin::pin!(first.run_once(h.run, h.claim, h.target.clone(), None, at(12)));
      assert!(
        in_flight
          .as_mut()
          .poll(&mut Context::from_waker(Waker::noop()))
          .is_pending()
      );
      assert_eq!(publisher.remote.requests.lock().unwrap().len(), 1);
    }
    drop(first);

    let claim = |time| ClaimFactoryRuns::new(key("replacement"), at(time), at(700), 1).unwrap();
    let replacement = h.store.claim_factory_runs(claim(101)).await.unwrap().remove(0);
    assert_eq!(
      runner()
        .run_once(h.run, replacement.record.id, h.target.clone(), None, at(101))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    assert_eq!(
      publisher.remote.requests.lock().unwrap().len(),
      1,
      "an empty read must not trigger a second POST"
    );
    publisher.visible.store(true, Ordering::SeqCst);
    let replacement = h.store.claim_factory_runs(claim(102)).await.unwrap().remove(0);
    let FactoryNodeStep::Completed(record) = runner()
      .run_once(h.run, replacement.record.id, h.target.clone(), None, at(102))
      .await
      .unwrap()
    else {
      panic!("the existing PR should complete the attempt");
    };
    assert_eq!(record.payload().value()["external"]["review_identity"], "23");
  });
}

#[test]
fn a_confirmed_failure_before_the_pr_write_allows_a_successor_to_publish_after_cooldown() {
  check_initial_publication_recovery(
    [Ok(false), Ok(false), Ok(true)],
    [12, 13, 14],
    Some(12),
    Some(ApplicationError::PublicationBeforeWrite(Box::new(
      FactoryActionRecovery {
        retry_at: Some(at(13)),
        ..FlowResultRejection::PublicationTimedOut {
          phase: FactoryPublicationPhase::ReadPullRequest,
        }
        .into()
      },
    ))),
    1,
  );
}

#[test]
fn a_deferred_pr_write_resumes_by_reading_before_the_write_cutoff() {
  check_initial_publication_recovery(
    [Ok(false), Ok(false), Ok(true)],
    [12, 13, 14],
    None,
    Some(ApplicationError::PublicationDeferred(at(13))),
    1,
  );
}

#[test]
fn legacy_publication_keeps_reading_if_evidence_expires_during_preparation() {
  check_initial_publication_recovery(
    [Ok(false), Ok(false), Ok(false), Ok(true)],
    [12, 14, 15],
    None,
    Some(ApplicationError::PublicationRejected(
      FactoryPublicationRejection::ValidationExpired,
    )),
    0,
  );
}

#[test]
fn an_acknowledged_pr_that_closes_before_confirmation_uses_the_configured_conflict_outcome() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let binding = binding(
      "publisher",
      "publish_candidate",
      serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":reference("review_branch"),"conflict_outcome":"conflict"}),
    );
    let mut h = harness_with_result(binding.clone(), permissions("publisher"), publication_schema());
    let candidate = attach_candidate(&mut h);
    let operation_id = FactoryDigest::from_bytes([31; 32]);
    let review = FactorySafeText::new("23").unwrap();
    let publisher = Arc::new(Publisher {
      requests: Mutex::default(),
      published: Mutex::new(Some(FactoryCandidatePublication {
        operation_id,
        receipt: FactoryDigest::from_bytes([88; 32]),
        facts: FactoryPublicationFacts::new(
          "refs/heads/reviewed-candidate".into(),
          candidate.candidate_revision().clone(),
          review.as_str().into(),
          FactoryReviewState::Closed,
        )
        .unwrap(),
        candidate,
        usage: BudgetUsage::default(),
      })),
      publish_error: Mutex::default(),
      first_recovery_error: Mutex::default(),
    });
    let conflict_schema = FlowDataSchema::new(
      key("publication.conflict"),
      key("v1"),
      FlowValueSchema::Object {
        fields: std::collections::BTreeMap::from([(
          key("reason"),
          FlowFieldSchema::required(FlowValueSchema::Enum {
            values: vec![serde_json::json!("publication_conflict")],
          }),
        )]),
      },
    )
    .unwrap();
    let outcomes = [
      h.outcome.clone(),
      FlowOutcomeDefinition::new(
        key("conflict"),
        FlowOutcomeKind::Failure,
        conflict_schema.reference().clone(),
      ),
    ];
    let recovery = octacity_server_store::FactoryActionRecovery {
      accepted_write: Some(octacity_server_store::FactoryPublicationWrite {
        review_identity: Some(review),
      }),
      ..FlowResultRejection::PublicationUnconfirmed.into()
    };
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    let result = FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
      .execute(FactoryFlowActionRequest {
        operation_id,
        work_id: snapshot.work.id(),
        node_attempt_id: NodeAttemptId::generate(),
        external_identity: snapshot.work.external_identity(),
        subject: snapshot.work.subject(),
        binding: &binding,
        input: &h.input,
        schemas: &[publication_schema(), conflict_schema],
        outcomes: &outcomes,
        permissions: permissions("publisher"),
        budget: BudgetLimit::new(1, 500, 10, 10, 1000).unwrap(),
        deadline: at(511),
        started_at: at(11),
        authority_expires_at: at(100),
        claim_fence: snapshot.current_claim.unwrap().claim.fence(),
        observed_at: at(13),
        recovery: Some(&recovery),
      })
      .await
      .unwrap();
    assert_eq!(result.outcome, key("conflict"));
    assert_eq!(
      result.payload.value(),
      &serde_json::json!({"reason":"publication_conflict"})
    );
    assert!(publisher.requests.lock().unwrap().is_empty());
  });
}

#[test]
fn the_first_unavailable_read_after_restart_yields_for_another_observation() {
  check_initial_publication_recovery(
    [Err(ApplicationError::unavailable()), Ok(false), Ok(true)],
    [101, 102, 103],
    None,
    None,
    0,
  );
}

#[test]
fn an_initial_publication_read_honors_the_retained_provider_retry_time() {
  check_initial_publication_recovery(
    [Err(ApplicationError::PublicationDeferred(at(18))), Ok(true)],
    [12, 18],
    Some(13),
    None,
    0,
  );
}

#[test]
fn a_read_only_cooldown_that_outlasts_review_returns_validation_expired() {
  check_read_only_cooldown_after_expiry(false);
}

#[test]
fn a_read_only_cooldown_after_refusing_to_write_returns_validation_expired() {
  check_read_only_cooldown_after_expiry(true);
}

fn expiring_publication_with_rejected_outcome() -> Harness {
  let rejected = key("publication_blocked");
  let binding = binding(
    "publisher",
    "publish_candidate",
    serde_json::json!({
      "bundle":"candidate_bytes", "manifest":"candidate_manifest", "target":reference("review_branch"),
      "valid_until":{"value":{"mapping":"constant","value":14}}, "rejected_outcome":rejected, "conflict_outcome":rejected,
    }),
  );
  let schema = FlowDataSchema::new(
    key("publication.rejection"),
    key("v1"),
    FlowValueSchema::Object {
      fields: std::collections::BTreeMap::from([(
        key("reason"),
        FlowFieldSchema::required(FlowValueSchema::Enum {
          values: FactoryPublicationRejection::ALL
            .iter()
            .map(|reason| serde_json::json!(reason))
            .collect(),
        }),
      )]),
    },
  )
  .unwrap();
  let mut h = harness_for_input_with_store(
    binding,
    permissions("publisher"),
    (publication_schema(), Some((rejected, schema))),
    store_testing::factory_node_journal_contract_fixture().admission.work,
    FlowDataSchema::new(key("action.input"), key("v1"), FlowValueSchema::Boolean).unwrap(),
    serde_json::json!(true),
    Arc::new(store_testing::InMemoryFactoryConfigurationStore::new()),
  );
  attach_candidate(&mut h);
  h
}

#[test]
fn expired_reservation_checkout_retains_no_dispatch_and_reports_validation_expiry() {
  check_expiry_after_reservation_refusal(true);
}

#[test]
fn expiry_during_preparation_releases_the_reservation_with_the_configured_rejection() {
  assert_expired_publication_releases_reservation(ExpiryReadback::Absent, Some("validation_expired"));
}

#[test]
fn expiry_during_preparation_releases_the_reservation_when_the_read_rejects_publication() {
  assert_expired_publication_releases_reservation(ExpiryReadback::Conflict, Some("publication_conflict"));
  assert_expired_publication_releases_reservation(ExpiryReadback::ProviderRejected, Some("provider_rejected"));
}

#[test]
fn expiry_during_preparation_releases_the_reservation_when_the_pr_was_closed() {
  assert_expired_publication_releases_reservation(ExpiryReadback::Closed, Some("publication_conflict"));
}

#[test]
fn expiry_during_preparation_retains_no_dispatch_for_legacy_flow_on_conflict() {
  assert_expired_publication_releases_reservation(ExpiryReadback::Conflict, None);
}

#[test]
fn rejected_preparation_releases_the_reservation_without_another_provider_read() {
  for (reason, outcome) in [
    (FactoryPublicationRejection::ProviderRejected, Some("provider_rejected")),
    (
      FactoryPublicationRejection::CandidateProofMismatch,
      Some("candidate_proof_mismatch"),
    ),
    (FactoryPublicationRejection::CandidateProofMismatch, None),
  ] {
    assert_pre_write_refusal_releases_reservation(
      ExpiryReadback::NoFollowup,
      ApplicationError::PublicationBeforeWriteRejected(reason),
      outcome,
    );
  }
}

#[derive(Clone, Copy)]
enum ExpiryReadback {
  Absent,
  Closed,
  Conflict,
  NoFollowup,
  ProviderRejected,
}

fn assert_expired_publication_releases_reservation(followup: ExpiryReadback, reason: Option<&str>) {
  assert_pre_write_refusal_releases_reservation(
    followup,
    ApplicationError::PublicationRejected(FactoryPublicationRejection::ValidationExpired),
    reason,
  );
}

fn assert_pre_write_refusal_releases_reservation(
  followup: ExpiryReadback,
  refusal: ApplicationError,
  reason: Option<&str>,
) {
  struct RefusedBeforeWrite {
    refusal: Mutex<Option<ApplicationError>>,
    followup: ExpiryReadback,
  }

  #[async_trait]
  impl FactoryCandidatePublisher for RefusedBeforeWrite {
    async fn observe(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
      if self.refusal.lock().unwrap().is_some() {
        return Ok(None);
      }
      match self.followup {
        ExpiryReadback::Absent => Ok(None),
        ExpiryReadback::Conflict => Err(ApplicationError::PreconditionFailed),
        ExpiryReadback::NoFollowup => panic!("a permanent refusal before dispatch needs no confirmation"),
        ExpiryReadback::ProviderRejected => Err(ApplicationError::PublicationRejected(
          FactoryPublicationRejection::ProviderRejected,
        )),
        ExpiryReadback::Closed => Ok(Some(FactoryCandidatePublication {
          operation_id: request.operation_id,
          candidate: request.candidate.clone(),
          receipt: request.operation_id,
          facts: FactoryPublicationFacts::new(
            "refs/heads/review".into(),
            request.candidate.candidate_revision().clone(),
            "23".into(),
            FactoryReviewState::Closed,
          )
          .unwrap(),
          usage: BudgetUsage::default(),
        })),
      }
    }

    async fn publish(
      &self,
      _: &FactoryCandidatePublicationRequest,
    ) -> Result<FactoryCandidatePublication, ApplicationError> {
      Err(self.refusal.lock().unwrap().take().expect("only one publish call"))
    }

    async fn cancel(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: Timestamp,
    ) -> Result<Option<BudgetUsage>, ApplicationError> {
      panic!("a refusal before dispatch can be settled directly")
    }
  }

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let h = if reason.is_some() {
      expiring_publication_with_rejected_outcome()
    } else {
      let mut h = publication_expiry_fixture();
      attach_candidate(&mut h);
      h
    };
    let adapter = Arc::new(RefusedBeforeWrite {
      refusal: Mutex::new(Some(refusal)),
      followup,
    });
    let action = FactoryCandidatePublicationAction::new(reference("publisher"), adapter, h.outcome)
      .with_run_store(h.store.clone());
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(action))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    let observed = runner.run_once(h.run, h.claim, h.target, None, at(12)).await.unwrap();
    let retained = h.store.factory_run_snapshot(h.run).await.unwrap();
    let attempt = retained.flow.attempts[0].id();
    if let Some(reason) = reason {
      let FactoryNodeStep::Completed(record) = observed else {
        panic!("a proved pre-write refusal must record the configured rejection");
      };
      assert_eq!(record.outcome(), &key("publication_blocked"));
      assert_eq!(record.payload().value()["reason"], reason);
    } else {
      assert_eq!(observed, FactoryNodeStep::Waiting);
      assert!(retained.action_recovery(attempt).unwrap().confirms_no_write());
    }
    assert!(
      !h.store
        .factory_publication_write_reserved(h.run, attempt, at(100))
        .await
        .unwrap(),
      "settling a known pre-dispatch failure must release the reservation"
    );
  });
}

#[test]
fn legacy_publication_keeps_reading_after_reservation_refusal_and_review_expiry() {
  check_expiry_after_reservation_refusal(false);
}

fn check_expiry_after_reservation_refusal(configured_rejection: bool) {
  use crate::factory::execution::tests::factory_reconciliation_tests::MeasuredStore;

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let h = if configured_rejection {
      expiring_publication_with_rejected_outcome()
    } else {
      let mut h = publication_expiry_fixture();
      attach_candidate(&mut h);
      h
    };
    let publisher = Arc::new(Publisher {
      requests: Mutex::default(),
      published: Mutex::default(),
      publish_error: Mutex::default(),
      first_recovery_error: Mutex::default(),
    });
    let measured = Arc::new(MeasuredStore::with_publication_checkout_timeout(h.store.clone()));
    let action = FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
      .with_run_store(measured);
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(action))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert_eq!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    let waiting = h.store.factory_run_snapshot(h.run).await.unwrap();
    let recovery = waiting.action_recovery(waiting.flow.attempts[0].id()).unwrap();
    assert!(
      recovery.confirms_no_write(),
      "checkout expiry happened before any SQL or POST"
    );
    let replacement = h
      .store
      .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), at(14), at(700), 1).unwrap())
      .await
      .unwrap()
      .remove(0);
    let step = runner
      .run_once(h.run, replacement.record.id, h.target, None, at(14))
      .await
      .unwrap();
    if configured_rejection {
      let FactoryNodeStep::Completed(record) = step else {
        panic!("an empty read after review expiry must record the rejection");
      };
      assert_eq!(record.outcome(), &key("publication_blocked"));
      assert_eq!(record.payload().value()["reason"], "validation_expired");
    } else {
      assert_eq!(step, FactoryNodeStep::Waiting);
      let resumed = h.store.factory_run_snapshot(h.run).await.unwrap();
      assert!(
        resumed
          .action_recovery(waiting.flow.attempts[0].id())
          .unwrap()
          .confirms_no_write()
      );
    }
    assert!(publisher.requests.lock().unwrap().is_empty());
  });
}

#[test]
fn a_successor_can_settle_expiry_after_reservation_checkout_outlives_the_lease() {
  use crate::factory::execution::tests::factory_reconciliation_tests::MeasuredStore;
  use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

  #[derive(Default)]
  struct Provider {
    reads: AtomicUsize,
    time: AtomicI64,
  }

  impl FactoryExecutionClock for Provider {
    fn now(&self) -> Result<Timestamp, ApplicationError> {
      Ok(at(self.time.load(Ordering::SeqCst)))
    }
  }

  #[async_trait]
  impl FactoryCandidatePublisher for Provider {
    async fn observe(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
      match self.reads.fetch_add(1, Ordering::SeqCst) {
        0 => Err(ApplicationError::unavailable()),
        1 => {
          self
            .time
            .store(request.authority_expires_at.unix_millis(), Ordering::SeqCst);
          Ok(None)
        }
        2 => Ok(None),
        _ => panic!("a settled publication must not read again"),
      }
    }

    async fn publish(
      &self,
      _: &FactoryCandidatePublicationRequest,
    ) -> Result<FactoryCandidatePublication, ApplicationError> {
      panic!("an unavailable reservation or expired review never dispatches POST");
    }

    async fn cancel(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: Timestamp,
    ) -> Result<Option<BudgetUsage>, ApplicationError> {
      panic!("the attempt is still within its own deadline");
    }
  }

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let h = expiring_publication_with_rejected_outcome();
    let provider = Arc::new(Provider::default());
    let runs = Arc::new(MeasuredStore::with_publication_checkout_timeout(h.store.clone()));
    let action =
      FactoryCandidatePublicationAction::new(reference("publisher"), provider.clone(), h.outcome).with_run_store(runs);
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(action))),
      provider,
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert_eq!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    let claim = |start, end| ClaimFactoryRuns::new(key("replacement"), at(start), at(end), 1).unwrap();
    let interrupted = h.store.claim_factory_runs(claim(12, 13)).await.unwrap().remove(0);
    assert!(
      runner
        .run_once(h.run, interrupted.record.id, h.target.clone(), None, at(12))
        .await
        .is_err(),
      "the expired lease cannot write a checkpoint"
    );
    let successor = h.store.claim_factory_runs(claim(14, 700)).await.unwrap().remove(0);
    let FactoryNodeStep::Completed(record) = runner
      .run_once(h.run, successor.record.id, h.target, None, at(14))
      .await
      .unwrap()
    else {
      panic!("an empty PR read and no retained reservation prove review expiry");
    };
    assert_eq!(record.outcome(), &key("publication_blocked"));
    assert_eq!(record.payload().value()["reason"], "validation_expired");
  });
}

fn check_read_only_cooldown_after_expiry(expiry_on_dispatch: bool) {
  use std::sync::atomic::{AtomicBool, Ordering};

  struct ThrottledRead {
    reads: Mutex<std::collections::VecDeque<Result<(), ApplicationError>>>,
    expiry_on_dispatch: bool,
    dispatch: AtomicBool,
  }

  #[async_trait]
  impl FactoryCandidatePublisher for ThrottledRead {
    async fn observe(
      &self,
      _: &FactoryCandidatePublicationRequest,
    ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
      self
        .reads
        .lock()
        .unwrap()
        .pop_front()
        .expect("only the scheduled reads may run")?;
      Ok(None)
    }

    async fn publish(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<FactoryCandidatePublication, ApplicationError> {
      assert!(self.expiry_on_dispatch && !self.dispatch.swap(true, Ordering::SeqCst));
      assert_eq!(request.publish_until, Some(at(14)));
      Err(ApplicationError::PublicationRejected(
        FactoryPublicationRejection::ValidationExpired,
      ))
    }

    async fn cancel(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: octacity_server_domain::Timestamp,
    ) -> Result<Option<BudgetUsage>, ApplicationError> {
      panic!("the expired evidence can be classified within the original attempt")
    }
  }

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let rejected = key("publication_blocked");
    let h = expiring_publication_with_rejected_outcome();
    let publisher = Arc::new(ThrottledRead {
      reads: Mutex::new(if expiry_on_dispatch {
        [Ok(()), Err(ApplicationError::PublicationDeferred(at(18))), Ok(())].into()
      } else {
        [Err(ApplicationError::PublicationDeferred(at(18))), Ok(())].into()
      }),
      expiry_on_dispatch,
      dispatch: AtomicBool::new(false),
    });
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(
        FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
          .with_run_store(h.store.clone()),
      ))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert_eq!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting,
    );
    let claim = |time| ClaimFactoryRuns::new(key("replacement"), at(time), at(700), 1).unwrap();
    assert!(h.store.claim_factory_runs(claim(17)).await.unwrap().is_empty());
    let replacement = h.store.claim_factory_runs(claim(18)).await.unwrap().remove(0);
    let FactoryNodeStep::Completed(record) = runner
      .run_once(h.run, replacement.record.id, h.target, None, at(18))
      .await
      .unwrap()
    else {
      panic!("an empty read after the cooldown must finish without waiting for a write receipt");
    };
    assert_eq!(record.outcome(), &rejected);
    assert_eq!(
      record.payload().value(),
      &serde_json::json!({"reason":"validation_expired"})
    );
    assert_eq!(publisher.dispatch.load(Ordering::SeqCst), expiry_on_dispatch);
  });
}

#[test]
fn a_later_write_ack_supersedes_a_refusal_before_dispatch() {
  let no_window = FlowResultRejection::PublicationTimedOut {
    phase: FactoryPublicationPhase::ConfirmationWindow,
  };
  let phases = check_initial_publication_recovery(
    [Ok(false), Ok(false), Ok(false), Ok(true)],
    [12, 13, 14, 15],
    None,
    Some(ApplicationError::PublicationBeforeWrite(Box::new(
      no_window.clone().into(),
    ))),
    1,
  );
  assert_eq!(
    phases,
    [
      no_window,
      FlowResultRejection::PublicationUnconfirmed,
      FlowResultRejection::PublicationUnconfirmed
    ]
  );
}

#[test]
fn preparation_failure_refines_an_initial_pr_read_timeout_before_any_write() {
  let phase = FactoryPublicationPhase::ReadPullRequest;
  let preparation_failure = FlowResultRejection::PublicationPreparationFailed {
    failure: FactoryPublicationPreparationFailure::DirectoryUnavailable,
  };
  let phases = check_initial_publication_recovery(
    [Err(ApplicationError::PublicationTimedOut(phase)), Ok(false), Ok(true)],
    [12, 13, 14],
    None,
    Some(ApplicationError::PublicationBeforeWrite(Box::new(
      preparation_failure.clone().into(),
    ))),
    0,
  );
  assert_eq!(
    phases,
    [FlowResultRejection::PublicationTimedOut { phase }, preparation_failure]
  );
}

#[test]
fn a_generic_cooldown_can_be_refined_to_the_first_known_write_timeout_phase() {
  let phases = check_initial_publication_recovery(
    [
      Err(ApplicationError::PublicationDeferred(at(13))),
      Ok(false),
      Err(ApplicationError::PublicationDeferred(at(15))),
      Ok(true),
    ],
    [12, 13, 15],
    None,
    Some(ApplicationError::PublicationTimedOut(
      FactoryPublicationPhase::CreatePullRequest,
    )),
    1,
  );
  assert_eq!(
    phases,
    [
      FlowResultRejection::PublicationUnconfirmed,
      FlowResultRejection::PublicationTimedOut {
        phase: FactoryPublicationPhase::CreatePullRequest,
      }
    ]
  );
}

fn check_initial_publication_recovery(
  reads: impl IntoIterator<Item = Result<bool, ApplicationError>>,
  polls: impl IntoIterator<Item = i64>,
  cooldown_poll: Option<i64>,
  first_write_error: Option<ApplicationError>,
  expected_writes: usize,
) -> Vec<FlowResultRejection> {
  struct RecoveryPublisher {
    reads: Mutex<std::collections::VecDeque<Result<bool, ApplicationError>>>,
    writes: Mutex<Vec<FactoryDigest>>,
    first_write_error: Mutex<Option<ApplicationError>>,
  }

  #[async_trait]
  impl FactoryCandidatePublisher for RecoveryPublisher {
    async fn observe(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
      let found = self.reads.lock().unwrap().pop_front().expect("unexpected PR read")?;
      Ok(found.then(|| {
        FactoryCandidatePublication {
          operation_id: request.operation_id,
          candidate: request.candidate.clone(),
          receipt: FactoryDigest::from_bytes([88; 32]),
          facts: FactoryPublicationFacts::new(
            "refs/heads/original-candidate".into(),
            request.candidate.candidate_revision().clone(),
            "23".into(),
            FactoryReviewState::Open,
          )
          .unwrap(),
          usage: BudgetUsage::default(),
        }
      }))
    }

    async fn publish(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<FactoryCandidatePublication, ApplicationError> {
      let error = self
        .first_write_error
        .lock()
        .unwrap()
        .take()
        .unwrap_or(ApplicationError::PublicationWriteAccepted(None));
      if !matches!(
        error,
        ApplicationError::PublicationBeforeWrite(_)
          | ApplicationError::PublicationRejected(FactoryPublicationRejection::ValidationExpired)
      ) {
        self.writes.lock().unwrap().push(request.operation_id);
      }
      Err(error)
    }

    async fn cancel(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: octacity_server_domain::Timestamp,
    ) -> Result<Option<BudgetUsage>, ApplicationError> {
      panic!("the receipt can be read before the original attempt deadline")
    }
  }

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = publication_expiry_fixture();
    attach_candidate(&mut h);
    let publisher = Arc::new(RecoveryPublisher {
      reads: Mutex::new(reads.into_iter().collect()),
      writes: Mutex::default(),
      first_write_error: Mutex::new(first_write_error),
    });
    let runner = || {
      FactoryNodeRunner::new(
        h.store.clone(),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(
          FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
            .with_run_store(h.store.clone()),
        ))),
        crate::factory_node_test_support::clock(),
      )
    };
    runner()
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    let mut polls = polls.into_iter().peekable();
    let mut phases = vec![];
    let claim_at = |millis| ClaimFactoryRuns::new(key("replacement"), at(millis), at(millis + 600), 1).unwrap();
    while let Some(millis) = polls.next() {
      let current = h.store.factory_run_snapshot(h.run).await.unwrap().current_claim;
      let claim = match current {
        Some(claim) if millis == 12 => claim,
        _ => {
          h.store
            .claim_factory_runs(claim_at(millis))
            .await
            .unwrap()
            .remove(0)
            .record
        }
      };
      let step = runner()
        .run_once(h.run, claim.id, h.target.clone(), None, at(millis))
        .await
        .unwrap();
      if polls.peek().is_some() {
        assert_eq!(step, FactoryNodeStep::Waiting);
        let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
        assert!(snapshot.current_claim.is_none());
        phases.push(
          snapshot
            .action_recovery(snapshot.flow.attempts[0].id())
            .unwrap()
            .rejection
            .clone(),
        );
        if millis == 12
          && let Some(before_due) = cooldown_poll
        {
          assert!(
            h.store
              .claim_factory_runs(claim_at(before_due))
              .await
              .unwrap()
              .is_empty()
          );
        }
      } else {
        let FactoryNodeStep::Completed(record) = step else {
          panic!("the original PR must be confirmed")
        };
        assert_eq!(record.payload().value()["external"]["review_identity"], "23");
      }
    }
    assert_eq!(publisher.writes.lock().unwrap().len(), expected_writes);
    assert!(publisher.reads.lock().unwrap().is_empty());
    phases
  })
}

#[test]
fn a_replacement_cannot_observe_a_trusted_action_early_without_recovery() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = publication_expiry_fixture();
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::default(),
      published: Mutex::default(),
      publish_error: Mutex::default(),
      first_recovery_error: Mutex::default(),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
        .with_run_store(h.store.clone()),
    )));
    let runner = FactoryNodeRunner::new(h.store.clone(), adapter, crate::factory_node_test_support::clock());
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    let snapshot = h.store.factory_run_snapshot(h.run).await.unwrap();
    h.store
      .yield_factory_run_claim(h.run, snapshot.run.version(), h.claim, at(12))
      .await
      .unwrap();
    let replacement = h
      .store
      .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), at(13), at(700), 1).unwrap())
      .await
      .unwrap()
      .remove(0);
    assert!(matches!(
      runner
        .run_once(h.run, replacement.record.id, h.target, None, at(13))
        .await,
      Err(ApplicationError::InvalidInput)
    ));
    assert!(publisher.requests.lock().unwrap().is_empty());
  });
}

fn check_publication_recovers_after_write_expiry(first_recovery_error: Option<ApplicationError>) {
  struct ExpiringRepair {
    candidate: CandidateSubject,
    existing_review: FactoryPublicationFacts,
    receipt: FactoryDigest,
    reads: Mutex<Vec<FactoryDigest>>,
    rejected_repairs: Mutex<Vec<FactoryDigest>>,
    first_recovery_error: Mutex<Option<ApplicationError>>,
  }
  #[async_trait]
  impl FactoryCandidatePublisher for ExpiringRepair {
    async fn observe(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
      assert_eq!(self.candidate, request.candidate);
      self.reads.lock().unwrap().push(request.operation_id);
      // The first read finds a PR that still needs a metadata repair. Once the
      // write cutoff passes, observation can return the unchanged receipt.
      if self.rejected_repairs.lock().unwrap().is_empty() {
        return Ok(None);
      }
      if let Some(error) = self.first_recovery_error.lock().unwrap().take() {
        return Err(error);
      }
      Ok(Some(FactoryCandidatePublication {
        operation_id: request.operation_id,
        candidate: self.candidate.clone(),
        receipt: self.receipt,
        facts: self.existing_review.clone(),
        usage: BudgetUsage::default(),
      }))
    }
    async fn publish(
      &self,
      request: &FactoryCandidatePublicationRequest,
    ) -> Result<FactoryCandidatePublication, ApplicationError> {
      assert_eq!(request.publish_until, Some(at(14)));
      self.rejected_repairs.lock().unwrap().push(request.operation_id);
      Err(ApplicationError::PublicationRejected(
        FactoryPublicationRejection::ValidationExpired,
      ))
    }

    async fn cancel(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: octacity_server_domain::Timestamp,
    ) -> Result<Option<BudgetUsage>, ApplicationError> {
      panic!("a recovered publication does not cancel the original operation")
    }
  }
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = publication_expiry_fixture();
    let candidate = attach_candidate(&mut h);
    let retry = first_recovery_error.is_some();
    let publisher = Arc::new(ExpiringRepair {
      existing_review: FactoryPublicationFacts::new(
        "refs/heads/original-candidate".into(),
        candidate.candidate_revision().clone(),
        "37".into(),
        FactoryReviewState::Open,
      )
      .unwrap(),
      candidate,
      receipt: FactoryDigest::from_bytes([37; 32]),
      reads: Mutex::default(),
      rejected_repairs: Mutex::default(),
      first_recovery_error: Mutex::new(first_recovery_error),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
        .with_run_store(h.store.clone()),
    )));
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      adapter.clone(),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    let first = runner
      .run_once(h.run, h.claim, h.target.clone(), None, at(12))
      .await
      .unwrap();
    let result = if retry {
      assert_eq!(first, FactoryNodeStep::Waiting);
      let waiting = h.store.factory_run_snapshot(h.run).await.unwrap();
      assert!(
        waiting.current_claim.is_none(),
        "the recovery commit must release its lease"
      );
      let claimed = h
        .store
        .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), at(14), at(700), 1).unwrap())
        .await
        .unwrap();
      assert_eq!(claimed.len(), 1, "the worker must retry the read before the lease ends");
      let restarted = FactoryNodeRunner::new(h.store, adapter, crate::factory_node_test_support::clock());
      restarted
        .run_once(h.run, claimed[0].record.id, h.target, None, at(14))
        .await
        .unwrap()
    } else {
      first
    };
    let FactoryNodeStep::Completed(record) = result else {
      panic!("a rejected repair must recover the pre-existing review");
    };
    assert_eq!(record.payload().value()["external"]["review_identity"], "37");
    assert_eq!(
      record.payload().value()["receipt"],
      serde_json::json!(publisher.receipt)
    );
    let repairs = publisher.rejected_repairs.lock().unwrap();
    let [operation] = repairs.as_slice() else {
      panic!("expected one rejected repair");
    };
    assert_eq!(
      *publisher.reads.lock().unwrap(),
      vec![*operation; if retry { 3 } else { 2 }]
    );
  });
}

#[test]
fn a_receipt_for_another_publication_cannot_authorize_the_same_candidate() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":reference("review_branch")}),
      ),
      permissions("publisher"),
      publication_schema(),
    );
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(Some(ApplicationError::unavailable())),
      first_recovery_error: Mutex::new(Some(ApplicationError::unavailable())),
    });
    let adapter = Arc::new(FactoryFlowActionAdapter::new(Arc::new(
      FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome)
        .with_run_store(h.store.clone()),
    )));
    let runner = FactoryNodeRunner::new(h.store.clone(), adapter, crate::factory_node_test_support::clock());
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input), at(11))
      .await
      .unwrap();
    assert_eq!(
      runner
        .run_once(h.run, h.claim, h.target.clone(), None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    publisher.published.lock().unwrap().as_mut().unwrap().operation_id = FactoryDigest::from_bytes([99; 32]);
    assert!(runner.run_once(h.run, h.claim, h.target, None, at(13)).await.is_err());
    assert!(
      h.store
        .factory_run_snapshot(h.run)
        .await
        .unwrap()
        .flow
        .data
        .records
        .is_empty()
    );
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn publication_rejects_a_probe_only_receipt_schema_before_any_external_write() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut wire = serde_json::to_value(publication_schema()).unwrap();
    wire["shape"]["fields"]["external"]["value"]["fields"]["branch_reference"]["value"] =
      serde_json::json!({"type":"enum","values":["x","x".repeat(1024)]});
    let schema = FlowDataSchema::new(
      key("probe.only.receipt"),
      key("v1"),
      serde_json::from_value(wire["shape"].clone()).unwrap(),
    )
    .unwrap();
    let mut h = harness_with_result(
      binding(
        "publisher",
        "publish_candidate",
        serde_json::json!({"bundle":"candidate_bytes","manifest":"candidate_manifest","target":reference("review_branch")}),
      ),
      permissions("publisher"),
      schema,
    );
    attach_candidate(&mut h);
    let publisher = Arc::new(Publisher {
      requests: Mutex::new(vec![]),
      published: Mutex::new(None),
      publish_error: Mutex::new(None),
      first_recovery_error: Mutex::new(None),
    });
    let runner = FactoryNodeRunner::new(
      h.store.clone(),
      Arc::new(FactoryFlowActionAdapter::new(Arc::new(
        FactoryCandidatePublicationAction::new(reference("publisher"), publisher.clone(), h.outcome.clone())
          .with_run_store(h.store.clone()),
      ))),
      crate::factory_node_test_support::clock(),
    );
    runner
      .run_once(h.run, h.claim, h.target.clone(), Some(h.input.clone()), at(11))
      .await
      .unwrap();
    assert!(runner.run_once(h.run, h.claim, h.target, None, at(12)).await.is_err());
    assert!(
      publisher.requests.lock().unwrap().is_empty(),
      "receipt compatibility must be established before exposing write authority"
    );
    assert!(publisher.published.lock().unwrap().is_none());
  });
}

#[test]
fn published_status_action_fixture_matches_the_installed_contract_and_rejects_unbounded_parameters() {
  let fixtures: serde_json::Value = serde_json::from_str(include_str!(
    "../../../../../api/octacity-server-api-rest/fixtures/v1/integration-contracts.json"
  ))
  .unwrap();
  let parameters = &fixtures["FactoryWorkStatusActionParameters"][0];
  let outcome = FlowOutcomeDefinition::new(key("reported"), FlowOutcomeKind::Success, reference("action.result"));
  let reporter = Arc::new(Reporter {
    requests: Mutex::new(vec![]),
    unavailable: false,
    scoped: false,
  });
  let action = FactoryWorkStatusAction::new(reference("reporter"), reporter.clone(), outcome.clone());
  let validate = |parameters| {
    action.validate(
      &binding("reporter", "set_status", parameters),
      std::slice::from_ref(&outcome),
    )
  };
  assert!(validate(parameters.clone()).is_ok());
  for invalid in [
    serde_json::json!({"status":"arbitrary-outcome","outbox":{"max_attempts":0,"retry_delay_millis":1}}),
    serde_json::json!({"status":"arbitrary-outcome","outbox":{"max_attempts":1025,"retry_delay_millis":1}}),
    serde_json::json!({"status":"arbitrary-outcome","outbox":{"max_attempts":1,"retry_delay_millis":3600001}}),
    serde_json::json!({"status":"я".repeat(1025)}),
    serde_json::json!({"status":"arbitrary-outcome","issue_id":"retarget-forbidden"}),
  ] {
    assert!(validate(invalid).is_err());
  }
  assert!(reporter.requests.lock().unwrap().is_empty());
}
