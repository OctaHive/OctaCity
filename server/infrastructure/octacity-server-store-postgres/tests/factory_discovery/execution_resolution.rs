//! The Run owner must recover the same dependencies after restart and a lost acknowledgement.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::FactoryRunStore as _;

fn admission() -> octacity_server_store::PublishedFactoryAdmission {
  let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let mut admission = fixture.admission;
  let original = &admission.flow;
  let root = original.closure().definition(original.closure().root()).unwrap();
  let mut binding = root.nodes()[0].build().unwrap().clone();
  binding.execution_contract = Some(FactoryExecutionContractRef {
    identity: key("installed.audit"),
    major: std::num::NonZeroU16::new(1).unwrap(),
    digest: digest(82),
  });
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: vec![root.nodes()[0].clone().with_build(binding).unwrap()],
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: root.execution().clone(),
  })
  .unwrap();
  let run = FlowRun::root(&admission.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&run).unwrap();
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    original.limits().clone(),
    run,
    cycle,
    original.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(original.data_schemas().to_vec())
  .unwrap();
  let mut pins = flow.execution_requirements();
  pins[0].binding.task_digest = digest(83);
  admission.flow = flow.with_execution_bindings(pins).unwrap();
  admission
}

#[test]
fn recovered_admission_cannot_drop_or_widen_its_execution_resolution() {
  let original = admission();
  original.validate().unwrap();
  for drop in [true, false] {
    let mut wire = serde_json::to_value(&original).unwrap();
    if drop {
      wire["flow"].as_object_mut().unwrap().remove("execution_bindings");
    } else {
      wire["flow"]["execution_bindings"][0]["binding"]["execution_permissions"] = serde_json::json!(
        FactoryPermissionSet::try_new(FactoryPermissionDraft {
          secret_profiles: vec![key("unreviewed-secret")],
          ..Default::default()
        })
        .unwrap()
      );
    }
    let recovered: octacity_server_store::PublishedFactoryAdmission = serde_json::from_value(wire).unwrap();
    assert!(
      recovered.validate().is_err(),
      "receipt recovery cannot replace pins with hints or widen their authority"
    );
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn execution_resolution_survives_restart_recovery_and_lost_admission_acknowledgement() {
  let database = TestDatabase::migrated().await;
  let original = admission();
  let (store, repository) = seed_projection_configuration(&database, &original).await;
  let request = AdmitFactoryWork {
    incoming: None,
    probe: FactoryAdmissionProbe {
      source_scope: FactoryWorkSourceScope {
        source: key("manual"),
        security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
      },
      external_identity: original.work.external_identity().clone(),
      intent_digest: digest(81),
      idempotency_key: idempotency("resolved-admission"),
    },
    repository_version: Some(repository.version),
    work: original.work.clone(),
    run: original.run.clone(),
    flow: original.flow.clone(),
    admitted_at: time(1),
  };
  let accepted = store
    .admit_factory_work(management_mutation_with_request(request.clone(), "first-admission"))
    .await
    .unwrap();
  assert_eq!(accepted.admission.flow, original.flow);
  let restarted = PostgresStore::new(database.pool.clone());
  let recovered = restarted
    .recover_factory_admission(&FactoryAdmissionIdentity {
      source_scope: request.probe.source_scope.clone(),
      external_identity: request.probe.external_identity.clone(),
    })
    .await
    .unwrap()
    .unwrap();
  assert_eq!(recovered.flow, original.flow);
  assert_eq!(
    restarted
      .factory_run_snapshot(original.run.id())
      .await
      .unwrap()
      .admitted_flow,
    original.flow
  );
  let mut competing = request.clone();
  let mut pins = competing.flow.execution_bindings().to_vec();
  pins[0].binding.task_digest = digest(84);
  competing.flow = competing.flow.with_execution_bindings(pins).unwrap();
  let replay = restarted
    .admit_factory_work(management_mutation_with_request(competing, "lost-ack-retry"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, octacity_server_store::MutationDisposition::Replayed);
  assert_eq!(replay.admission, accepted.admission);

  // Contenders may resolve different valid installations before either commits.
  // The existing admission identity still selects one complete Work/Run/package.
  let mut left = request.clone();
  left.probe.external_identity = ExternalWorkIdentity::new("contended-execution").unwrap();
  left.probe.idempotency_key = idempotency("contended-execution");
  let mut work = serde_json::to_value(&left.work).unwrap();
  work["id"] = serde_json::to_value(WorkEnvelopeId::generate()).unwrap();
  work["external_identity"] = serde_json::to_value(&left.probe.external_identity).unwrap();
  left.work = serde_json::from_value(work).unwrap();
  left.run = FactoryRun::admitted(FactoryRunId::generate(), &left.work);
  let mut right = left.clone();
  let mut work = serde_json::to_value(&right.work).unwrap();
  work["id"] = serde_json::to_value(WorkEnvelopeId::generate()).unwrap();
  right.work = serde_json::from_value(work).unwrap();
  right.run = FactoryRun::admitted(FactoryRunId::generate(), &right.work);
  for (request, task) in [(&mut left, 85), (&mut right, 86)] {
    let root = FlowRun::root(&request.run, original.flow.closure().root()).unwrap();
    let cycle = WorkflowCycle::initial(&root).unwrap();
    let mut pins = original.flow.execution_bindings().to_vec();
    pins[0].binding.task_digest = digest(task);
    request.flow = AdmittedFlow::new(
      original.flow.closure().clone(),
      original.flow.limits().clone(),
      root,
      cycle,
      original.flow.wip_limits(),
    )
    .unwrap()
    .with_data_schemas(original.flow.data_schemas().to_vec())
    .unwrap()
    .with_execution_bindings(pins)
    .unwrap();
  }
  let (left_outcome, right_outcome) = tokio::join!(
    store.admit_factory_work(management_mutation_with_request(left.clone(), "concurrent-a")),
    store.admit_factory_work(management_mutation_with_request(right.clone(), "concurrent-b"))
  );
  let left_outcome = left_outcome.unwrap();
  let right_outcome = right_outcome.unwrap();
  assert_ne!(left_outcome.disposition, right_outcome.disposition);
  assert_eq!(left_outcome.admission, right_outcome.admission);
  let retained = &left_outcome.admission;
  assert!(retained.flow == left.flow || retained.flow == right.flow);
  assert_eq!(
    store
      .factory_run_snapshot(retained.run.id())
      .await
      .unwrap()
      .admitted_flow,
    retained.flow
  );
  let loser = if retained.run.id() == left.run.id() {
    right.run.id()
  } else {
    left.run.id()
  };
  assert!(
    store.factory_run_snapshot(loser).await.is_err(),
    "a losing admission cannot leave a second Run"
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn missing_execution_checkpoint_survives_restart_and_reaches_run_summary() {
  use octacity_server_store::testing::*;
  use octacity_server_store::*;
  let database = TestDatabase::migrated().await;
  let fixture = factory_node_journal_contract_fixture();
  let (store, _) = seed_projection_admission(&database, &fixture.admission).await;
  let run = &fixture.admission.run;
  let claim = FactoryRunClaimRecord::new(run.id(), fixture.attempt.owner().clone(), fixture.attempt.claim());
  store
    .claim_factory_run(ClaimFactoryRun {
      run_id: run.id(),
      expected_version: run.version(),
      record: claim.clone(),
      audit: FactoryAuditFact::new(
        run.id(),
        AuditActorKind::Worker,
        None,
        key("factory.claimed"),
        digest(45),
        key("accepted"),
        time(10),
      ),
    })
    .await
    .unwrap();
  let snapshot = store.factory_run_snapshot(run.id()).await.unwrap();
  let mut start = factory_flow_contract_transition(&snapshot, &claim, 11);
  start.append.flow.attempts.push(fixture.attempt.clone());
  start.append.flow.data.inputs.push(fixture.input.clone());
  start.append.flow.data.build_intents.push(
    FlowBuildIntent::new(
      fixture.input.clone(),
      &fixture.admission.flow,
      fixture.attempt.clone(),
      BudgetUsage::default(),
      i64::from(fixture.admission.work.priority().get()),
    )
    .unwrap(),
  );
  start.budget = FactoryBudgetRecord::new(
    run.id(),
    start.next_run.version(),
    BudgetUsage {
      attempts: 1,
      ..Default::default()
    },
    time(11),
  );
  start.current.budget_id = start.budget.id;
  store.commit_factory_run_transition(start).await.unwrap();
  let snapshot = store.factory_run_snapshot(run.id()).await.unwrap();
  let mut waiting = factory_flow_contract_transition(&snapshot, &claim, 12);
  waiting.next_run = FactoryRun::restore(
    run.id(),
    run.configuration().clone(),
    &snapshot.work,
    run.subject().clone(),
    FactoryRunState::Waiting,
    waiting.next_run.version(),
  )
  .unwrap();
  waiting.lifecycle_checkpoint.unavailable_executions = vec![fixture.attempt.id()];
  store.commit_factory_run_transition(waiting).await.unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  let retained = restarted.factory_run_snapshot(run.id()).await.unwrap();
  assert_eq!(retained.flow, snapshot.flow);
  let summary = restarted
    .factory_run_summary(run.id(), FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(
    summary.diagnostics.execution_unavailable.unwrap().id,
    fixture.attempt.id()
  );
  assert_eq!(
    serde_json::to_value(&summary.diagnostics.current_nodes[0]).unwrap()["node_kind"],
    fixture.attempt.node_kind().as_str(),
  );
  let mut forged = factory_flow_contract_transition(&retained, &claim, 13);
  forged.lifecycle_checkpoint.unavailable_executions = vec![NodeAttemptId::generate()];
  assert!(store.commit_factory_run_transition(forged).await.is_err());
  assert_eq!(restarted.factory_run_snapshot(run.id()).await.unwrap(), retained);
  let cancel = ApplyFactoryRunControl {
    run_id: run.id(),
    expected_version: retained.run.version(),
    idempotency_key: idempotency("cancel-keeps-retained-execution-wait"),
    intent: FactoryRunControlIntent::Cancel,
    requested_at: time(13),
  };
  let accepted = store
    .apply_factory_run_control(management_mutation_with_request(cancel.clone(), "cancel-waiting-run"))
    .await
    .unwrap();
  assert!(accepted.cancellation_requested);
  let after_control = restarted.factory_run_snapshot(run.id()).await.unwrap();
  assert_eq!(after_control.flow, retained.flow);
  let summary = restarted
    .factory_run_summary(run.id(), FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(summary.state, FactoryRunState::Waiting);
  assert_eq!(
    summary.diagnostics.execution_unavailable.unwrap().id,
    fixture.attempt.id(),
    "a pending control must preserve the current blocker in SQL Run discovery"
  );
  let replay = restarted
    .apply_factory_run_control(management_mutation_with_request(cancel, "cancel-response-lost"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(restarted.factory_run_snapshot(run.id()).await.unwrap(), after_control);
  database.cleanup().await;
}
