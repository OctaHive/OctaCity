//! Stage-local source effects through the ordinary graph, accepted records and reporting outbox.
use super::*;
use std::collections::BTreeMap;
#[path = "factory_stage_reporting_test_support.rs"]
pub(super) mod support;
use support::*;

#[test]
fn candidate_preparation_cause_survives_the_verification_gate_and_run_summary() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for reason in [
      "workspace_exhausted",
      "dependency_mismatch",
      "check_execution_failed",
      "check_timed_out",
      "check_output_limit_exceeded",
      "check_dependency_unavailable",
      "check_browser_unavailable",
      "assertion_result_missing",
    ] {
      let fixture =
        crate::factory::validation::tests::factory_protected_test_tests::verify_validation_materialization(false);
      let mut report: serde_json::Value = serde_json::from_slice(&fixture.document.bytes).unwrap();
      report["classes"][0]["outcome"] = serde_json::json!("indeterminate");
      report["classes"][0]["preparation_failure"] = serde_json::json!(reason);
      let digest = FactoryDigest::content_sha256(&serde_json::to_vec(&report).unwrap());
      let input_digest = fixture.intent.input().digest().unwrap();
      let candidate = &report["candidate"];
      let classes = vec![report["classes"][0]["class"].clone()];
      let input = serde_json::json!({"summary":{"work_kind":"feature_request","size":"small","risk":"low",
      "admission_risk":"low","recommended_route":"implementation","research_required":false,
      "research_accepted":true,"component":"console","severity":"low","dependencies":[]},
      "report":report,"expected_input":input_digest,"expected_report":digest,
      "candidate_revision":candidate["candidate_revision"],"candidate_digest":candidate["changeset_digest"],
      "protected_inventory":report["tests"],"classes":classes,
      "facts":{"accepted":true,"input_digest":input_digest,"report_digest":digest,
        "candidate_revision":candidate["candidate_revision"],"candidate_digest":candidate["changeset_digest"],
        "protected_inventory":report["tests"],"covered_classes":classes,"fresh_until":1000000}});
      let mut template = crate::factory_node_test_support::fixtures::supplied_base_flow_template();
      let mut gate = template
        .nodes
        .iter()
        .find(|node| node.key == key("protected_validation_gate"))
        .unwrap()
        .clone();
      FlowPayload::new(&template.data_schemas().unwrap()[&gate.input_schema], input.clone())
        .expect("the verified class reason belongs to the gate's published input contract");
      gate.input_binding = FlowInputBinding::new(
        Default::default(),
        FlowDataMapping::new(FlowValueMapping::Constant { value: input }).unwrap(),
      )
      .unwrap();
      template.entry = gate.key.clone();
      template.input_schema = gate.input_schema.clone();
      template.transitions = gate
        .outcomes
        .iter()
        .map(|outcome| {
          FlowTransition::new(
            gate.key.clone(),
            outcome.key.clone(),
            FlowTransitionTarget::Terminal(outcome.key.clone()),
          )
        })
        .collect();
      template.terminals = gate
        .outcomes
        .iter()
        .map(|outcome| (outcome.key.clone(), outcome.schema.clone()))
        .collect();
      template.nodes = vec![gate];
      template.execution =
        FlowExecutionPolicy::new(template.execution.budget(), template.execution.permissions().clone(), 1).unwrap();
      template.context_projections.clear();
      template.data_projections.clear();
      let published = template
        .instantiate(
          FlowDefinitionId::generate(),
          FlowDefinitionVersion::INITIAL,
          &BTreeMap::new(),
        )
        .unwrap();
      let (store, run, claim) =
        support::admitted_closure_with_work(vec![published.definition], published.schemas, fixture.work).await;
      let runner = FactoryFlowRunner::new(
        store.clone(),
        Arc::new(crate::factory_flow_tests::FakePending),
        Arc::new(crate::factory_flow_tests::Inputs),
        crate::factory_node_test_support::clock(),
      );
      for tick in 11..35 {
        runner.reconcile_flow(run, claim, at(tick)).await.unwrap();
        if store.factory_run_snapshot(run).await.unwrap().run.state() == FactoryRunState::Completed {
          break;
        }
      }
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      assert_eq!(snapshot.run.state(), FactoryRunState::Completed);
      let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot)
        .unwrap()
        .completion
        .unwrap();
      assert_eq!(summary.outcome, key("failed"));
      assert_eq!(summary.kind, FlowOutcomeKind::Failure);
      assert_eq!(
        summary.preparation_failure,
        Some(serde_json::from_value(serde_json::json!(reason)).unwrap())
      );
      assert_eq!(summary.node, key("protected_validation_gate"));
    }
  });
}

#[test]
fn downstream_reads_the_result_of_the_exact_completed_terminal() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(accepted_stage_record());
}

pub(crate) async fn accepted_stage_record() -> FlowNodeRecord {
  let definition = stage_definition("approved");
  let source = definition.reference();
  let (store, run, claim) = admitted(definition).await;
  let owner = FactoryFlowRunner::new(
    store.clone(),
    Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
      reference("reporter"),
      reporter(),
      reported(),
    )))),
    Arc::new(crate::factory_flow_tests::Inputs),
    crate::factory_node_test_support::clock(),
  );
  let pending = store.factory_run_snapshot(run).await.unwrap();
  assert!(
    pending
      .accepted_terminal_result(source, &key("done"), &[key("finished")].into())
      .unwrap()
      .is_none()
  );
  for tick in 11..30 {
    owner.reconcile_flow(run, claim, at(tick)).await.unwrap();
    let current = store.factory_run_snapshot(run).await.unwrap();
    if current.run.state() == FactoryRunState::Completed {
      let result = current
        .accepted_terminal_result(source, &key("done"), &[key("finished")].into())
        .unwrap()
        .unwrap();
      assert_eq!(result.input().node(), &key("continue-work"));
      assert_eq!(result.outcome(), &key("finished"));
      assert_eq!(result.payload().value(), &serde_json::json!(true));
      assert!(
        current
          .accepted_terminal_result(source, &key("done"), &[key("other-decision")].into())
          .unwrap()
          .is_none()
      );
      assert!(
        current
          .accepted_terminal_result(source, &key("ask-human"), &[key("finished")].into())
          .unwrap()
          .is_none()
      );
      assert!(
        current
          .accepted_terminal_result(
            stage_definition("approved").reference(),
            &key("done"),
            &[key("finished")].into()
          )
          .unwrap()
          .is_none()
      );
      return result.clone();
    }
  }
  panic!("the configured producing Flow did not finish");
}

#[test]
fn stage_routes_queue_reporting_before_pipeline_completion_for_each_declared_outcome() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for (route, _, status) in ROUTES {
      let (store, run, claim) = admitted(stage_definition(route)).await;
      let reporter = reporter();
      let executor = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
        reference("reporter"),
        reporter.clone(),
        reported(),
      ))));
      let mut queued = None;
      for tick in 11..30 {
        // A new owner object on every pass exercises reconstruction from the journal.
        let owner = FactoryFlowRunner::new(
          store.clone(),
          executor.clone(),
          Arc::new(crate::factory_flow_tests::Inputs),
          crate::factory_node_test_support::clock(),
        );
        assert_eq!(
          owner.reconcile_flow(run, claim, at(tick)).await.unwrap(),
          FactoryFlowStep::Advanced
        );
        let snapshot = store.factory_run_snapshot(run).await.unwrap();
        if snapshot
          .outbox
          .iter()
          .any(|row| row.kind == key("work.status.projection"))
        {
          queued = Some(snapshot);
          break;
        }
      }
      let snapshot = queued.expect("a nonterminal stage must queue its configured source action");
      let records = &snapshot.flow.data.records;
      assert_eq!(records.len(), 2);
      let source = records
        .iter()
        .find(|r| r.input().node() == &key("inspect-ticket"))
        .unwrap();
      let action = records
        .iter()
        .find(|r| r.input().node() == &key(&format!("notify-{route}")))
        .unwrap();
      assert_eq!(source.metadata().unwrap()["outcome"], route);
      assert_eq!(action.input().sources().len(), 1);
      assert_eq!(action.input().sources()[0].node_attempt_id(), source.node_attempt_id());
      assert_eq!(action.input().sources()[0].digest(), source.digest().unwrap());
      assert!(!snapshot.run.state().is_terminal());
      assert!(
        !snapshot
          .lifecycle_checkpoints
          .iter()
          .any(|row| matches!(row.progress, FactoryLifecycleProgress::FlowResolved { .. }))
      );
      assert!(reporter.requests.lock().unwrap().is_empty());
      let row = snapshot
        .outbox
        .iter()
        .find(|row| row.kind == key("work.status.projection"))
        .unwrap();
      assert_eq!(row.input_digest, action.digest().unwrap());
      let worker = FactoryWorkStatusOutboxWorker::new(
        store.clone(),
        BTreeMap::from([(
          reference("reporter"),
          reporter.clone() as Arc<dyn FactoryWorkStatusProjector>,
        )]),
        FactoryReporterWorkerSettings::new(key("stage-reporter"), 100, 4).unwrap(),
        crate::factory_node_test_support::clock(),
      )
      .unwrap();
      assert_eq!(worker.run_once(at(40)).await.unwrap().delivered, 1);
      {
        let requests = reporter.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].status.as_str(), status);
        assert_eq!(requests[0].operation_id, row.operation_id);
        assert_eq!(requests[0].work_id, snapshot.work.id());
      }
      let after = store.factory_run_snapshot(run).await.unwrap();
      assert_eq!(after.work, snapshot.work);
      assert_eq!(after.run, snapshot.run);
      assert_eq!(after.flow, snapshot.flow);
    }
  });
}

#[test]
fn nested_stage_reporting_keeps_exact_child_provenance_across_outbox_retry_and_owner_restart() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let child = stage_definition("ask-human");
    let child_reference = child.reference();
    let root = nested_definition(&child);
    let (store, run, claim) = admitted_closure(vec![root, child]).await;
    let unavailable = Arc::new(Reporter {
      requests: Mutex::new(vec![]),
      unavailable: true,
      scoped: false,
    });
    let executor = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
      reference("reporter"),
      unavailable.clone(),
      reported(),
    ))));
    let mut queued = None;
    for tick in 11..40 {
      let owner = FactoryFlowRunner::new(
        store.clone(),
        executor.clone(),
        Arc::new(crate::factory_flow_tests::Inputs),
        crate::factory_node_test_support::clock(),
      );
      assert_eq!(
        owner.reconcile_flow(run, claim, at(tick)).await.unwrap(),
        FactoryFlowStep::Advanced
      );
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      if snapshot
        .outbox
        .iter()
        .any(|row| row.kind == key("work.status.projection"))
      {
        queued = Some(snapshot);
        break;
      }
    }
    let snapshot = queued.expect("nested stage reporting must not wait for its child to return");
    assert_eq!(snapshot.flow.runs.len(), 2);
    assert_eq!(
      snapshot.flow.data.records.len(),
      2,
      "parent call and child tail are not complete"
    );
    let source = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|r| r.input().node() == &key("inspect-ticket"))
      .unwrap();
    let action = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|r| r.input().node() == &key("notify-ask-human"))
      .unwrap();
    assert_eq!(source.input().definition(), child_reference);
    assert_eq!(action.input().definition(), child_reference);
    assert_eq!(action.input().flow_run_id(), source.input().flow_run_id());
    assert_eq!(action.input().cycle_id(), source.input().cycle_id());
    assert_ne!(action.input().flow_run_id(), snapshot.admitted_flow.root_run().id());
    assert_eq!(action.input().sources()[0].digest(), source.digest().unwrap());
    assert_eq!(action.input().sources()[0].node_attempt_id(), source.node_attempt_id());
    assert_eq!(source.metadata().unwrap()["outcome"], "ask-human");
    let child_run = snapshot
      .flow
      .runs
      .iter()
      .find(|r| r.id() == action.input().flow_run_id())
      .unwrap();
    let parent = child_run.parent().unwrap();
    let caller = snapshot
      .flow
      .attempts
      .iter()
      .find(|a| a.id() == parent.node_attempt_id())
      .unwrap();
    assert_eq!(caller.node_key(), &key("inspect-ticket"));
    assert_eq!(caller.flow_run_id(), snapshot.admitted_flow.root_run().id());
    let row = snapshot
      .outbox
      .iter()
      .find(|row| row.kind == key("work.status.projection"))
      .unwrap();
    assert_eq!(row.input_digest, action.digest().unwrap());
    let settings = FactoryReporterWorkerSettings::new(key("nested-reporter"), 100, 4).unwrap();
    let first = FactoryWorkStatusOutboxWorker::new(
      store.clone(),
      BTreeMap::from([(
        reference("reporter"),
        unavailable as Arc<dyn FactoryWorkStatusProjector>,
      )]),
      settings.clone(),
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    assert_eq!(first.run_once(at(50)).await.unwrap().retrying, 1);
    let retried = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(retried.flow, snapshot.flow);
    let queued_retry = retried
      .outbox
      .iter()
      .find(|r| r.operation_id == row.operation_id && r.attempt == 1 && r.state == FactoryOutboxState::Pending)
      .unwrap();
    assert_eq!(queued_retry.input_digest, row.input_digest);
    assert_eq!(queued_retry.available_at, at(55));
    let success = reporter();
    let restarted = FactoryWorkStatusOutboxWorker::new(
      store.clone(),
      BTreeMap::from([(
        reference("reporter"),
        success.clone() as Arc<dyn FactoryWorkStatusProjector>,
      )]),
      settings,
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    assert_eq!(restarted.run_once(at(54)).await.unwrap().claimed, 0);
    assert_eq!(restarted.run_once(at(55)).await.unwrap().delivered, 1);
    {
      let requests = success.requests.lock().unwrap();
      assert_eq!(requests.len(), 1);
      assert_eq!(requests[0].operation_id, row.operation_id);
      assert_eq!(requests[0].status.as_str(), "context requested");
      assert_eq!(requests[0].work_id, snapshot.work.id());
    }
    let confirmed = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(confirmed.work, snapshot.work);
    assert_eq!(confirmed.run, snapshot.run);
    assert_eq!(confirmed.flow, snapshot.flow);
    // The enclosing graph continues normally; no stage result or action is rerun.
    let mut resolved = false;
    for tick in 60..90 {
      let owner = FactoryFlowRunner::new(
        store.clone(),
        executor.clone(),
        Arc::new(crate::factory_flow_tests::Inputs),
        crate::factory_node_test_support::clock(),
      );
      if owner.reconcile_flow(run, claim, at(tick)).await.unwrap() == FactoryFlowStep::Resolved(key("root-done")) {
        resolved = true;
        break;
      }
    }
    assert!(resolved);
    let finished = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(
      finished
        .flow
        .data
        .records
        .iter()
        .filter(|r| r.input().node() == &key("notify-ask-human"))
        .count(),
      1
    );
    assert_eq!(
      finished
        .outbox
        .iter()
        .filter(|r| r.kind == key("work.status.projection") && r.state == FactoryOutboxState::Pending && r.attempt == 0)
        .count(),
      1
    );
    assert_eq!(restarted.run_once(at(90)).await.unwrap().claimed, 0);
  });
}

#[test]
fn stage_and_pipeline_completion_without_a_selected_source_action_never_write() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (store, run, claim) = admitted(stage_definition("approved")).await;
    let reporter = reporter();
    let executor = Arc::new(FactoryFlowActionAdapter::new(Arc::new(FactoryWorkStatusAction::new(
      reference("reporter"),
      reporter.clone(),
      reported(),
    ))));
    let mut resolved = false;
    for tick in 11..35 {
      let owner = FactoryFlowRunner::new(
        store.clone(),
        executor.clone(),
        Arc::new(crate::factory_flow_tests::Inputs),
        crate::factory_node_test_support::clock(),
      );
      if owner.reconcile_flow(run, claim, at(tick)).await.unwrap() == FactoryFlowStep::Resolved(key("done")) {
        resolved = true;
        break;
      }
    }
    assert!(resolved);
    let snapshot = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(snapshot.flow.data.records.len(), 2);
    assert!(
      snapshot
        .flow
        .data
        .records
        .iter()
        .all(|r| !r.input().node().as_str().starts_with("notify-"))
    );
    assert!(
      !snapshot
        .outbox
        .iter()
        .any(|row| row.kind == key("work.status.projection"))
    );
    let worker = FactoryWorkStatusOutboxWorker::new(
      store.clone(),
      BTreeMap::from([(
        reference("reporter"),
        reporter.clone() as Arc<dyn FactoryWorkStatusProjector>,
      )]),
      FactoryReporterWorkerSettings::new(key("silent-reporter"), 100, 4).unwrap(),
      crate::factory_node_test_support::clock(),
    )
    .unwrap();
    assert_eq!(worker.run_once(at(40)).await.unwrap().claimed, 0);
    assert!(
      reporter.requests.lock().unwrap().is_empty(),
      "the spelling approved grants no implicit effect"
    );
    assert_eq!(store.factory_run_snapshot(run).await.unwrap().flow, snapshot.flow);
  });
}
