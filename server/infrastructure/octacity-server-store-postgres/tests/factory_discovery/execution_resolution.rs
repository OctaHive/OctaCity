//! The Run owner must recover the same dependencies after restart and a lost acknowledgement.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::FactoryRunStore as _;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn issue_stop_seeks_current_nested_failures_without_reading_other_runs() {
  let database = TestDatabase::empty().await;
  let mut tx = database.pool.begin().await.unwrap();
  sqlx::raw_sql(
    "CREATE TABLE factory_runs (id bigint PRIMARY KEY, state text);
     CREATE TABLE factory_flow_runs (id bigint PRIMARY KEY, factory_run_id bigint,
       parent_flow_run_id bigint, parent_node_attempt_id bigint);
     CREATE INDEX factory_flow_runs_diagnostics_idx ON factory_flow_runs (factory_run_id, id);
     CREATE TABLE factory_workflow_cycles (id bigint, flow_run_id bigint, cycle_number bigint);
     CREATE UNIQUE INDEX ON factory_workflow_cycles (flow_run_id, cycle_number);
     CREATE TABLE factory_node_attempts (id bigint PRIMARY KEY, run_id bigint, flow_run_id bigint,
       workflow_cycle_id bigint, node_key text, node_attempt jsonb);
     CREATE TABLE factory_node_stops (run_id bigint, node_attempt_id bigint, execution_id bigint, document bytea);
     INSERT INTO factory_runs VALUES (1,'stopped');
     INSERT INTO factory_flow_runs VALUES (10,1,NULL,NULL), (11,1,10,100), (12,1,10,90);
     INSERT INTO factory_flow_runs SELECT n,n,NULL,NULL FROM generate_series(1000,13000) n;
     INSERT INTO factory_workflow_cycles VALUES (1,10,1),(2,10,2),(3,11,1),(4,11,2),(5,12,1);
     INSERT INTO factory_node_attempts VALUES
       (90,1,10,1,'call','{}'), (100,1,10,2,'call','{}'),
       (101,1,11,4,'retryable','{}'), (102,1,11,4,'retryable','{\"retry_of\":\"101\"}'),
       (103,1,11,4,'verifier','{}'), (104,1,11,3,'old_cycle','{}'), (105,1,12,5,'old_call','{}');
     INSERT INTO factory_node_stops
       SELECT 1,id,NULL,convert_to(jsonb_build_object('reason',jsonb_build_object('kind','execution_failed'),
         'observed_at', observed)::text,'UTF8')
       FROM (VALUES (101,200),(103,100),(104,300),(105,400)) stop(id,observed);
     ANALYZE; SET LOCAL plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  const QUERY: &str = concat!(
    "SELECT stop.failure ->> 'observed_at' \
     FROM factory_runs run LEFT JOIN LATERAL (",
    include_str!("../../src/factory/authoring/issue_pr_current_stop.sql"),
    ") stop ON TRUE WHERE run.id=$1"
  );
  let selected: String = sqlx::query_scalar(QUERY).bind(1_i64).fetch_one(&mut *tx).await.unwrap();
  assert_eq!(
    selected, "100",
    "old cycles, old calls and retried attempts are superseded"
  );
  let prepare = format!("PREPARE issue_stop_plan(bigint) AS {QUERY}");
  sqlx::raw_sql(sqlx::AssertSqlSafe(prepare.as_str()))
    .execute(&mut *tx)
    .await
    .unwrap();
  let plan: Json<serde_json::Value> =
    sqlx::query_scalar("EXPLAIN (ANALYZE,FORMAT JSON,TIMING OFF) EXECUTE issue_stop_plan(1)")
      .fetch_one(&mut *tx)
      .await
      .unwrap();
  let visited = visited_flow_runs(&plan[0]["Plan"]);
  assert!(visited <= 12.0, "stopped Run lookup inspected {visited} Flow Runs");
  tx.rollback().await.unwrap();
  database.cleanup().await;
}

fn visited_flow_runs(plan: &serde_json::Value) -> f64 {
  let rows = |key| plan[key].as_f64().unwrap_or_default();
  let visited = if plan["Relation Name"] == "factory_flow_runs" {
    (rows("Actual Rows") + rows("Rows Removed by Filter") + rows("Rows Removed by Index Recheck"))
      * rows("Actual Loops")
  } else {
    0.0
  };
  visited
    + plan["Plans"]
      .as_array()
      .into_iter()
      .flatten()
      .map(visited_flow_runs)
      .sum::<f64>()
}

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
  let mut original = admission();
  let mut pins = original.flow.execution_bindings().to_vec();
  pins[0].environment = Some(octacity_server_factory::FlowEnvironmentPin {
    project_policy_version: octacity_server_domain::ProjectPolicyVersion::INITIAL,
    contracts_digest: digest(87),
  });
  original.flow = original.flow.with_execution_bindings(pins).unwrap();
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
  pins[0].environment.as_mut().unwrap().contracts_digest = digest(88);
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
  let intent = &snapshot.flow.data.build_intents[0];
  let operation = intent.operation_id().unwrap();
  let artifact = octacity_server_domain::ArtifactId::generate();
  let upload = octacity_server_domain::ArtifactUploadId::generate();
  let publication = PublishFactoryExecutionInputs {
    dependency_cache_key: None,
    dependency_fetch_owner: None,
    intent: intent.clone(),
    ownership: octacity_server_factory::FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
    inputs: vec![FactoryExecutionInputPublication {
      input: octacity_protocol::ProtectedInputV3 {
        artifact_id: artifact.to_string(),
        size_bytes: 20,
        sha256: digest(90).to_string(),
        media_type: FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE.to_owned(),
        destination: format!("{}/environment-inputs.json", octacity_protocol::PROTECTED_INPUT_ROOT),
      },
      upload_id: upload,
    }],
    published_at: time(11),
  };
  assert_eq!(
    store
      .reserve_factory_execution_inputs(publication.clone())
      .await
      .unwrap(),
    FactoryExecutionInputDisposition::Pending
  );
  assert_eq!(
    store
      .authorize_factory_execution_input_write(&publication, artifact)
      .await
      .unwrap(),
    FactoryExecutionInputDisposition::Pending
  );
  assert!(
    store
      .authorize_factory_execution_input_write(&publication, octacity_server_domain::ArtifactId::generate())
      .await
      .is_err()
  );
  let mut expired = publication.clone();
  expired.published_at = intent.node().deadline();
  assert!(
    store
      .authorize_factory_execution_input_write(&expired, artifact)
      .await
      .is_err()
  );
  assert!(
    store
      .published_factory_environment_input(operation)
      .await
      .unwrap()
      .is_none()
  );
  assert!(
    store
      .published_factory_dependency(operation, artifact)
      .await
      .unwrap()
      .is_none()
  );
  store
    .publish_factory_execution_inputs(publication.clone())
    .await
    .unwrap();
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
  let prepared = restarted
    .published_factory_environment_input(operation)
    .await
    .unwrap()
    .unwrap();
  assert_eq!(prepared.artifact_id, artifact);
  assert_eq!(prepared.upload_id, upload);
  assert_eq!(prepared.digest.as_bytes(), digest(90).as_bytes());
  assert_eq!(
    restarted
      .published_factory_dependency(operation, artifact)
      .await
      .unwrap(),
    Some(prepared)
  );
  assert!(
    restarted
      .published_factory_dependency(digest(91), artifact)
      .await
      .unwrap()
      .is_none()
  );
  assert_eq!(
    restarted
      .reserve_factory_execution_inputs(publication.clone())
      .await
      .unwrap(),
    FactoryExecutionInputDisposition::Published
  );
  let mut conflicting = publication;
  conflicting.inputs[0].input.sha256 = digest(91).to_string();
  assert!(restarted.reserve_factory_execution_inputs(conflicting).await.is_err());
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

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn pr_rework_admission_is_atomic_per_pr_and_recovers_lost_acknowledgement() {
  Box::pin(pr_rework_admission_with_optional_blocker(false, false)).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn pr_rework_admission_freezes_feedback_for_the_executable_contract_without_inventing_missing_tests() {
  Box::pin(pr_rework_admission_with_optional_blocker(false, true)).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn fresh_pr_rework_admission_waiting_for_configuration_cannot_use_an_expired_lease() {
  Box::pin(pr_rework_admission_with_optional_blocker(true, false)).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn executable_pr_rework_admission_takes_configuration_before_origin_run() {
  Box::pin(pr_rework_admission_with_optional_blocker(true, true)).await;
}

async fn pr_rework_admission_with_optional_blocker(block_admission: bool, executable: bool) {
  use octacity_server_store::*;

  // Keep the transaction future off the stack of this multi-step test,
  // including when two admissions race on the same thread.
  fn admit_rework<'a>(
    store: &'a PostgresStore,
    claim: &'a PrMonitorClaim,
    intent: &'a PrReworkIntent,
    at: Timestamp,
    request: ManagementMutation<AdmitFactoryWork>,
  ) -> impl Future<Output = Result<FactoryAdmissionMutationOutcome, StoreError>> + 'a {
    Box::pin(store.admit_pr_rework(claim, intent, at, request))
  }

  let database = TestDatabase::migrated().await;
  let time = database.future_times().await;
  let mut origin = admission();
  let flow = &origin.flow;
  let root = flow.closure().definition(flow.closure().root()).unwrap();
  let input = if executable {
    let placeholder = FlowValueSchema::Object {
      fields: Default::default(),
    };
    PrReworkIntent::execution_schema(placeholder.clone(), placeholder.clone(), placeholder).unwrap()
  } else {
    PrReworkIntent::schema()
  };
  let incoming_reference = input.reference().clone();
  let binding = serde_json::from_value(serde_json::json!({
    "sources": {"rework": {"source":"incoming","schema":input.reference(),"path":"/head"}},
    "mapping": {"value":{"mapping":"constant","value":{"count":1}}}
  }))
  .unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: vec![root.nodes()[0].clone().with_input_binding(binding).unwrap()],
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: root.execution().clone(),
  })
  .unwrap();
  let root = FlowRun::root(&origin.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&root).unwrap();
  let mut schemas = flow.data_schemas().to_vec();
  schemas.push(input);
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    flow.limits().clone(),
    root,
    cycle,
    flow.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(schemas)
  .unwrap();
  let mut pins = flow.execution_requirements();
  pins[0].binding.task_digest = digest(83);
  origin.flow = flow.with_execution_bindings(pins).unwrap();
  let (store, repository) = seed_projection_admission(&database, &origin).await;
  let project = origin.work.subject().project_id();
  let issue = store
    .create_issue(management_mutation_with_request(
      CreateIssue {
        assignees: Default::default(),
        id: octacity_server_domain::IssueId::generate(),
        intent: CreateIssueIntent {
          planning: Default::default(),
          project_id: project,
          content: IssueContent {
            title: "PR follow-up".into(),
            description: String::new(),
            acceptance: None,
            priority: None,
          },
        },
        idempotency_key: idempotency("rework-issue"),
        created_at: time(2),
      },
      "create-rework-issue",
    ))
    .await
    .unwrap()
    .issue;
  let selection: IssueCodeReviewSelection = serde_json::from_value(serde_json::json!({
    "source": {
      "installation":{"identity":"forge","version":"v1","digest":digest(1)},
      "capability":{"identity":"reviews","version":"v1","digest":digest(2)},
      "configuration":{"identity":"review-config","version":"v1","digest":digest(3)},
      "resource":{"identity":"review-repository","version":"v1","digest":digest(4)}
    }, "item":{"resource":"native-repository","item":"42"}
  }))
  .unwrap();
  let observation = IssueCodeReviewObservation {
    selection: selection.clone(),
    observed_at: if block_admission { super::time(10) } else { time(10) },
    title: None,
    number: None,
    url: None,
    author: None,
    state: Some(IssueCodeReviewState::Open),
    draft: Some(false),
    head: Some("reviewed-head".parse().unwrap()),
    base: None,
    changed_files: None,
    additions: None,
    deletions: None,
    review: None,
    checks: None,
    check_details: None,
  };
  let association = store
    .attach_issue_code_review(management_mutation_with_request(
      AttachIssueCodeReview {
        intent: AttachIssueCodeReviewIntent {
          project_id: project,
          issue_id: issue.id,
          expected_version: issue.version,
          selection,
          binding: Some(IssueCodeReviewBinding {
            association: IssueWorkAssociation {
              project_id: project,
              issue_id: issue.id,
              request_id: None,
              requirements_version: Some(issue.version),
              work_id: origin.work.id(),
              run_id: origin.run.id(),
            },
            record: digest(70),
            candidate: CandidateSubject::new(
              origin.work.subject().repository().unwrap().clone(),
              observation.head.clone().unwrap(),
              digest(71),
            ),
          }),
        },
        observation: observation.clone(),
        provenance: IssueCodeReviewProvenance::Delivery { receipt: digest(72) },
        idempotency_key: idempotency("attach-rework"),
        attached_at: time(10),
      },
      "attach-rework",
    ))
    .await
    .unwrap()
    .association;
  let scope = ManagementSecurityScope::trusted_network();
  store
    .enroll_pr_monitor(
      &scope,
      &association,
      digest(73),
      &"refs/heads/delivery".parse().unwrap(),
      std::num::NonZeroU16::new(2),
      super::time(10),
    )
    .await
    .unwrap();
  let (claimed_at, expires, observed_at) = if block_admission {
    let now = database.database_time_millis().await;
    (super::time(now), super::time(now + 3_000), super::time(now))
  } else {
    (time(10), time(20), time(11))
  };
  let claim = store
    .claim_pr_monitors(&scope, claimed_at, expires, 1)
    .await
    .unwrap()
    .pop()
    .unwrap();
  let trigger = |id| PrReworkTrigger::HumanReview { id };
  let failed_check = PrReworkTrigger::RequiredCheck {
    id: "200".parse().unwrap(),
  };
  let mut observation = observation;
  observation.observed_at = observed_at;
  observation.review = Some("changes_requested".parse().unwrap());
  observation.checks = Some("failed".parse().unwrap());
  if !block_admission {
    let reviews = (200..=200 + u64::from(MAX_REWORK_FINDINGS))
      .map(trigger)
      .collect::<Vec<_>>();
    let mixed = std::iter::once(failed_check.clone())
      .chain(reviews.iter().cloned())
      .collect::<Vec<_>>();
    let without_notes = PrReworkFeedback::new();
    let with_notes = mixed
      .iter()
      .map(|trigger| (trigger.digest(), vec!["Description from the provider".parse().unwrap()]))
      .collect();
    let signals = if executable { &reviews } else { &mixed };
    let PrReworkDecision::Ready(no_text) = store
      .reconcile_pr_rework_with_feedback(&scope, &claim, &observation, signals, &without_notes, observed_at)
      .await
      .unwrap()
    else {
      panic!("missing prose must not discard an authorized review")
    };
    let PrReworkDecision::Ready(text) = store
      .reconcile_pr_rework_with_feedback(&scope, &claim, &observation, &mixed, &with_notes, observed_at)
      .await
      .unwrap()
    else {
      panic!("authorized reviews and checks must remain eligible")
    };
    if executable {
      assert_eq!(no_text.trigger_digests().count(), usize::from(MAX_REWORK_FINDINGS));
      assert_eq!(
        serde_json::to_value(no_text).unwrap()["remediation"][0],
        "Human review 200 requested changes without a usable note."
      );
      assert!(text.trigger_digests().any(|digest| digest == failed_check.digest()));
      assert!(
        !text.trigger_digests().any(|digest| digest == trigger(211).digest()),
        "leave unrepresented events available for a later round"
      );
    } else {
      assert_eq!(text.trigger_digests().count(), mixed.len());
      assert_eq!(
        text.probe(&scope).unwrap(),
        no_text.probe(&scope).unwrap(),
        "review prose must not change the v1 admission identity"
      );
      assert!(serde_json::to_value(text).unwrap().get("remediation").is_none());
    }
  }
  let feedback = [
    (trigger(100).digest(), vec!["Preserve stable ordering".parse().unwrap()]),
    (
      failed_check.digest(),
      vec!["Required check failed: unit".parse().unwrap()],
    ),
    (
      trigger(102).digest(),
      vec!["Unrelated review must stay out".parse().unwrap()],
    ),
  ]
  .into();
  let PrReworkDecision::Ready(intent) = store
    .reconcile_pr_rework_with_feedback(
      &scope,
      &claim,
      &observation,
      &[trigger(100), failed_check.clone()],
      &feedback,
      observed_at,
    )
    .await
    .unwrap()
  else {
    panic!("both triggers should yield one admission intent")
  };
  let review_page = octacity_server_store::ReadIssueCodeReviews {
    run_id: None,
    project_id: project,
    issue_id: issue.id,
    scope: scope.clone(),
    visibility: octacity_server_store::IssueCodeReviewRepositoryVisibility::all(),
    run_visibility: octacity_server_store::FactoryRunListVisibility::all(),
    boundary: None,
    after: None,
    limit: 1,
  };
  let page = store.issue_code_reviews(review_page.clone()).await.unwrap();
  let monitor = serde_json::to_value(page.items[0].monitor.as_ref().unwrap()).unwrap();
  assert_eq!(monitor["pending"]["reason"], "ready");
  assert_eq!(
    monitor["pending"]["reasons"],
    serde_json::json!(["human_review", "required_check"])
  );
  assert!(monitor["pending"].get("intent").is_none());
  assert!(monitor["runs"].as_array().unwrap().is_empty());
  let wire = serde_json::to_value(&intent).unwrap();
  if executable {
    assert_eq!(
      wire["remediation"],
      serde_json::json!(["Preserve stable ordering", "Required check failed: unit"])
    );
  } else {
    assert!(wire.get("remediation").is_none());
  }
  assert_eq!(
    store
      .latest_issue_code_review_observation(&association, &scope)
      .await
      .unwrap(),
    Some(observation.clone()),
    "the evidence must be durable before starting background preparation"
  );
  let later = PrReworkIntent::new(&claim, &observation, [trigger(101)]).unwrap();
  let request = |intent: &PrReworkIntent, label: &str, admitted_at: Timestamp| {
    let probe = intent.probe(&scope).unwrap();
    let mut work = serde_json::to_value(&origin.work).unwrap();
    work["id"] = serde_json::json!(WorkEnvelopeId::generate());
    work["external_identity"] = serde_json::json!(&probe.external_identity);
    work["subject"] = serde_json::json!(WorkSubject::from(ExactSubject::new(
      project,
      repository.id,
      intent.head().clone()
    )));
    let work = serde_json::from_value(work).unwrap();
    let run = FactoryRun::admitted(FactoryRunId::generate(), &work);
    let root = FlowRun::root(&run, origin.flow.closure().root()).unwrap();
    let cycle = WorkflowCycle::initial(&root).unwrap();
    let flow = AdmittedFlow::new(
      origin.flow.closure().clone(),
      origin.flow.limits().clone(),
      root,
      cycle,
      origin.flow.wip_limits(),
    )
    .unwrap()
    .with_data_schemas(origin.flow.data_schemas().to_vec())
    .unwrap()
    .with_execution_bindings(origin.flow.execution_bindings().to_vec())
    .unwrap();
    management_mutation_with_request(
      AdmitFactoryWork {
        probe,
        repository_version: Some(repository.version),
        work,
        run,
        flow,
        incoming: None,
        admitted_at,
      },
      label,
    )
  };
  if block_admission {
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query("SELECT id FROM factory_configurations WHERE id=$1 FOR UPDATE")
      .bind(origin.work.configuration().id().as_uuid())
      .execute(&mut *blocker)
      .await
      .unwrap();
    let admission = request(&intent, "expired-admission", observed_at);
    let run = admission.mutation().run.id();
    let probe = admission.mutation().probe.clone();
    let (result, order) = tokio::join!(
      admit_rework(&store, &claim, &intent, observed_at, admission),
      database.release_blocker_at(blocker, expires.unix_millis(), executable.then_some(origin.run.id())),
    );
    assert!(
      order.is_ok(),
      "an admission waiting for configuration must leave the origin Run lock available"
    );
    assert!(
      matches!(result, Err(StoreError::Conflict { .. })),
      "expired lease must reject fresh admission: {result:?}"
    );
    assert!(store.factory_run_snapshot(run).await.is_err());
    assert!(store.replay_factory_admission(&probe).await.unwrap().is_none());
    let pending: bool = sqlx::query_scalar("SELECT pending_rework IS NOT NULL FROM delivery_pr_monitors WHERE id=$1")
      .bind(claim.id)
      .fetch_one(&database.pool)
      .await
      .unwrap();
    assert!(pending, "a rejected admission must preserve the prepared reasons");
    database.cleanup().await;
    return;
  }
  let first = request(&intent, "first", time(11));
  let second = request(&intent, "second", time(11));
  let first_run = first.mutation().run.id();
  let second_run = second.mutation().run.id();
  assert!(
    store.admit_factory_work(first.clone()).await.is_err(),
    "ordinary clients cannot bypass the PR guard"
  );
  sqlx::query(
    "INSERT INTO repository_versions \
     (repository_id, version, vcs_integration_id, repository_locator, selection_policy, published_at) \
     SELECT repository_id, version+1, vcs_integration_id, 'https://example.test/other.git', selection_policy, published_at \
     FROM repository_versions WHERE repository_id=$1 AND version=1",
  )
  .bind(repository.id.as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  let (mut retargeted, audit) = first.clone().into_parts();
  retargeted.repository_version = Some(RepositoryVersion::new(2).unwrap());
  assert!(
    admit_rework(
      &store,
      &claim,
      &intent,
      time(11),
      ManagementMutation::new(retargeted, audit)
    )
    .await
    .is_err(),
    "a newer Repository version must not retarget a published PR's rework"
  );

  // Model an original Delivery admitted from a pinned Issue snapshot. This
  // fixture seeds the historical association without resubmitting its documents.
  let retained = intent.origin();
  sqlx::query(
    "INSERT INTO issue_work_associations(work_id,run_id,project_id,issue_id,document) VALUES ($1,$2,$3,$4,$5)",
  )
  .bind(retained.work_id.as_uuid())
  .bind(retained.run_id.as_uuid())
  .bind(retained.project_id.as_uuid())
  .bind(retained.issue_id.as_uuid())
  .bind(sqlx::types::Json(retained))
  .execute(&database.pool)
  .await
  .unwrap();
  let snapshot_input = FlowIssueSnapshotInput {
    version: 1,
    schema: incoming_reference,
    definition_version: 0,
    admission: None,
    fields: [(
      key("head"),
      FlowIssueFieldSelection {
        source: FlowIssueFieldSource::Title,
        required: true,
      },
    )]
    .into(),
    materials: Default::default(),
    evidence: Default::default(),
  };
  sqlx::query("UPDATE factory_configuration_versions SET definition=jsonb_set(definition,'{flow,issue_snapshot}',$2) WHERE factory_configuration_id=$1 AND version=1")
    .bind(origin.work.configuration().id().as_uuid())
    .bind(sqlx::types::Json(snapshot_input))
    .execute(&database.pool)
    .await
    .unwrap();
  let edited = store
    .edit_issue(management_mutation_with_request(
      EditIssue {
        intent: EditIssueIntent {
          project_id: project,
          id: issue.id,
          expected_version: issue.version,
          content: IssueContent {
            description: "New requirements after the original publication".into(),
            ..issue.content.clone()
          },
        },
        idempotency_key: idempotency("rework-issue-edit"),
        edited_at: time(11),
      },
      "edit-rework-issue",
    ))
    .await
    .unwrap();
  assert_ne!(edited.issue.version, issue.version);

  sqlx::query("ALTER TABLE delivery_pr_rework_triggers ADD CONSTRAINT reject_trigger CHECK (FALSE) NOT VALID")
    .execute(&database.pool)
    .await
    .unwrap();
  assert!(
    admit_rework(&store, &claim, &intent, time(11), first.clone())
      .await
      .is_err(),
    "a failure after inserting ordinary Work must abort the complete admission"
  );
  assert!(store.factory_run_snapshot(first_run).await.is_err());
  assert!(
    store
      .replay_factory_admission(&first.mutation().probe)
      .await
      .unwrap()
      .is_none()
  );
  sqlx::query("ALTER TABLE delivery_pr_rework_triggers DROP CONSTRAINT reject_trigger")
    .execute(&database.pool)
    .await
    .unwrap();
  let (a, b) = tokio::join!(
    admit_rework(&store, &claim, &intent, time(11), first),
    admit_rework(&store, &claim, &intent, time(11), second),
  );
  let (a, b) = (a.unwrap(), b.unwrap());
  assert_ne!(a.disposition, b.disposition);
  assert_eq!(a.admission, b.admission);
  let winner = a.admission.run.id();
  let loser = if winner == first_run { second_run } else { first_run };
  assert!(store.factory_run_snapshot(loser).await.is_err());
  assert!(
    admit_rework(&store, &claim, &later, time(11), request(&later, "later", time(11)))
      .await
      .is_err()
  );

  let new_pool = sqlx::PgPool::connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let restarted = PostgresStore::new(new_pool.clone());
  assert_eq!(
    restarted
      .latest_issue_code_review_observation(&association, &scope)
      .await
      .unwrap(),
    Some(observation.clone()),
    "accepted admission and restart must retain the originating observation even without finishing the poll"
  );
  let mut recovered_claim = restarted
    .claim_pr_monitors(&scope, time(20), time(30), 1)
    .await
    .unwrap()
    .pop()
    .unwrap();
  assert_ne!(claim.fence, recovered_claim.fence);
  let canonical_policy = digest(74);
  assert!(
    restarted
      .rekey_pr_monitor_policy(&scope, &recovered_claim, canonical_policy, time(21))
      .await
      .unwrap()
  );
  recovered_claim.policy = canonical_policy;
  let recorded_replay = admit_rework(
    &restarted,
    &recovered_claim,
    &intent,
    time(21),
    request(&intent, "recorded-retry", time(21)),
  )
  .await
  .expect("an accepted intent must replay after an equivalent policy is rekeyed");
  assert_eq!(recorded_replay.disposition, MutationDisposition::Replayed);
  assert_eq!(recorded_replay.admission.run.id(), winner);
  let removed = sqlx::query("DELETE FROM idempotency_records WHERE scope='admit-factory-work' AND idempotency_key=$1")
    .bind(intent.probe(&scope).unwrap().idempotency_key.as_str())
    .execute(&database.pool)
    .await
    .unwrap();
  assert_eq!(removed.rows_affected(), 1);
  let original_claim_replay = admit_rework(
    &restarted,
    &claim,
    &intent,
    time(21),
    request(&intent, "original-claim-retry", time(21)),
  )
  .await
  .expect("an accepted intent's receipt outlives the original lease and policy pin");
  assert_eq!(original_claim_replay.disposition, MutationDisposition::Replayed);
  assert_eq!(original_claim_replay.admission.run.id(), winner);
  let replay = admit_rework(
    &restarted,
    &recovered_claim,
    &intent,
    time(21),
    request(&intent, "retry", time(21)),
  )
  .await
  .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.admission.run.id(), winner);
  let snapshot = restarted.factory_run_snapshot(winner).await.unwrap();
  assert_eq!(snapshot.flow.data.incoming.len(), 1);
  let payload = snapshot.flow.data.incoming[0].payload().value();
  let IssueCodeReviewProvenance::Delivery { receipt } = association.provenance else {
    panic!("expected the original publication receipt");
  };
  assert_eq!(payload["head"], "reviewed-head");
  assert_eq!(payload["origin_run"], serde_json::json!(origin.run.id()));
  assert_eq!(payload["publication"], serde_json::json!(receipt));
  assert_eq!(snapshot.work.artifacts(), origin.work.artifacts());
  if executable {
    assert_eq!(
      payload["remediation"],
      serde_json::json!(["Preserve stable ordering", "Required check failed: unit"])
    );
    assert!(payload.get("material").is_none());
  } else {
    assert!(payload.get("remediation").is_none());
  }
  let retained_triggers = payload["triggers"].as_array().unwrap().as_slice();
  assert_eq!(
    retained_triggers,
    &[
      serde_json::json!(trigger(100).digest()),
      serde_json::json!(failed_check.digest())
    ]
  );
  let mut later_observation = observation.clone();
  later_observation.observed_at = time(21);
  assert!(matches!(
    restarted
      .reconcile_pr_rework(
        &scope,
        &recovered_claim,
        &later_observation,
        &[trigger(100), trigger(101)],
        time(21),
      )
      .await
      .unwrap(),
    PrReworkDecision::Pending
  ));
  let pending: serde_json::Value = sqlx::query_scalar("SELECT pending_rework FROM delivery_pr_monitors WHERE id=$1")
    .bind(claim.id)
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!(pending["intent"]["head"], "reviewed-head");
  assert_eq!(pending["intent"]["triggers"], serde_json::json!([trigger(101)]));
  let link = restarted
    .issue_work_association(project, replay.admission.work.id())
    .await
    .unwrap()
    .unwrap();
  assert_eq!(
    (link.issue_id, link.requirements_version),
    (issue.id, Some(issue.version))
  );
  let page = restarted.issue_code_reviews(review_page.clone()).await.unwrap();
  let monitor = serde_json::to_value(page.items[0].monitor.as_ref().unwrap()).unwrap();
  assert_eq!(monitor["runs"][0]["association"]["run_id"], serde_json::json!(winner));
  assert_eq!(monitor["runs"][0]["head"], "reviewed-head");
  assert_eq!(
    monitor["runs"][0]["reasons"],
    serde_json::json!(["human_review", "required_check"])
  );
  assert!(monitor["runs"][0].get("intent").is_none());
  let exact = |run_id| ReadIssueCodeReviews {
    run_id: Some(run_id),
    ..review_page.clone()
  };
  assert!(
    restarted
      .issue_code_reviews(exact(loser))
      .await
      .unwrap()
      .items
      .is_empty()
  );
  let history = restarted.issue_code_reviews(exact(winner)).await.unwrap();
  assert_eq!(
    history.items[0].monitor.as_ref().unwrap().runs[0].head.as_str(),
    "reviewed-head"
  );

  sqlx::query("UPDATE factory_runs SET state='cancelled' WHERE id=$1")
    .bind(winner.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  assert!(
    admit_rework(
      &restarted,
      &recovered_claim,
      &later,
      time(21),
      request(&later, "old-poll", time(21))
    )
    .await
    .is_err(),
    "a previous lease's unaccepted observation cannot fill a newly available slot"
  );
  let mut fresh_observation = observation.clone();
  fresh_observation.observed_at = time(22);
  fresh_observation.head = Some("amended-head".parse().unwrap());
  let PrReworkDecision::Ready(reassessed) = restarted
    .reconcile_pr_rework(
      &scope,
      &recovered_claim,
      &fresh_observation,
      &[trigger(100), trigger(103)],
      time(22),
    )
    .await
    .unwrap()
  else {
    panic!("a new head should have one round left");
  };
  assert_eq!(
    reassessed.trigger_digests().collect::<Vec<_>>(),
    [trigger(103).digest()]
  );

  let mut passed = fresh_observation.clone();
  passed.checks = Some("passed".parse().unwrap());
  assert!(matches!(
    restarted
      .reconcile_pr_rework(&scope, &recovered_claim, &passed, &[], time(22))
      .await
      .unwrap(),
    PrReworkDecision::Idle
  ));
  assert_eq!(
    restarted
      .latest_issue_code_review_observation(&association, &scope)
      .await
      .unwrap(),
    Some(passed),
    "clearing the final trigger must retain the passing result before settling the poll"
  );
  assert!(
    admit_rework(
      &restarted,
      &recovered_claim,
      &reassessed,
      time(22),
      request(&reassessed, "cleared", time(22))
    )
    .await
    .is_err()
  );

  // JSON escaping can double the encoded width of a valid native identity.
  let latest = (0..MAX_REWORK_TRIGGERS)
    .map(|index| PrReworkTrigger::RequiredCheck {
      id: format!("{index:02}{}", "\\".repeat(MAX_EXTERNAL_WORK_IDENTITY_BYTES - 2))
        .parse()
        .unwrap(),
    })
    .collect::<Vec<_>>();
  let PrReworkDecision::Ready(distinct) = restarted
    .reconcile_pr_rework(&scope, &recovered_claim, &fresh_observation, &latest, time(22))
    .await
    .unwrap()
  else {
    panic!("the maximum supported set should yield one intent");
  };
  assert!(
    admit_rework(
      &restarted,
      &recovered_claim,
      &reassessed,
      time(22),
      request(&reassessed, "superseded", time(22))
    )
    .await
    .is_err(),
    "a newer reconciliation supersedes a previously ready intent"
  );
  let mut verified_observation = fresh_observation.clone();
  verified_observation.checks = Some("verified checks".parse().unwrap());
  let PrReworkDecision::Ready(verified) = restarted
    .reconcile_pr_rework(&scope, &recovered_claim, &verified_observation, &latest, time(22))
    .await
    .unwrap()
  else {
    panic!("unchanged signals must remain eligible after verification");
  };
  assert_eq!(verified.probe(&scope).unwrap(), distinct.probe(&scope).unwrap());
  sqlx::query("ALTER TABLE delivery_pr_rework_intents ADD CONSTRAINT refuse_admission CHECK (false) NOT VALID")
    .execute(&database.pool)
    .await
    .unwrap();
  assert_eq!(
    admit_rework(
      &restarted,
      &recovered_claim,
      &distinct,
      time(22),
      request(&distinct, "refused", time(22))
    )
    .await
    .unwrap_err(),
    StoreError::Unavailable
  );
  assert_eq!(
    restarted
      .latest_issue_code_review_observation(&association, &scope)
      .await
      .unwrap(),
    Some(verified_observation),
    "admission failure must preserve the recently verified checks"
  );
  sqlx::query("ALTER TABLE delivery_pr_rework_intents DROP CONSTRAINT refuse_admission")
    .execute(&database.pool)
    .await
    .unwrap();
  let next_run = admit_rework(
    &restarted,
    &recovered_claim,
    &distinct,
    time(22),
    request(&distinct, "amended", time(22)),
  )
  .await
  .unwrap()
  .admission
  .run
  .id();
  assert_ne!(next_run, winner);
  let latest_reviews = restarted.issue_code_reviews(review_page.clone()).await.unwrap();
  let runs = &latest_reviews.items[0].monitor.as_ref().unwrap().runs;
  assert_eq!(runs[0].association.run_id, next_run);
  let historical = restarted.issue_code_reviews(exact(winner)).await.unwrap();
  let historical_monitor = historical.items[0].monitor.as_ref().unwrap();
  assert_eq!(
    serde_json::to_value(historical_monitor).unwrap()["current_run"]["association"]["run_id"],
    serde_json::json!(next_run),
    "an exact historical request must retain the current Run independently of the selected result"
  );
  let runs = &historical_monitor.runs;
  assert_eq!(runs.len(), 1);
  assert_eq!(runs[0].association.run_id, winner);
  assert_eq!(runs[0].head.as_str(), "reviewed-head");
  let second_snapshot = restarted.factory_run_snapshot(next_run).await.unwrap();
  let selected = if executable {
    MAX_REWORK_FINDINGS
  } else {
    MAX_REWORK_TRIGGERS
  };
  let expected = latest
    .iter()
    .take(usize::from(selected))
    .map(PrReworkTrigger::digest)
    .collect::<Vec<_>>();
  assert_eq!(
    second_snapshot.flow.data.incoming[0].payload().value()["triggers"],
    serde_json::json!(expected)
  );
  let claimed: i64 =
    sqlx::query_scalar("SELECT count(*) FROM delivery_pr_rework_triggers WHERE monitor_id=$1 AND intent_digest=$2")
      .bind(claim.id)
      .bind(distinct.probe(&scope).unwrap().intent_digest.as_bytes().as_slice())
      .fetch_one(&database.pool)
      .await
      .unwrap();
  assert_eq!(claimed, i64::from(selected), "only the frozen batch may claim triggers");

  sqlx::query("UPDATE factory_runs SET state='completed' WHERE id=$1")
    .bind(next_run.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  fresh_observation.observed_at = time(23);
  fresh_observation.head = Some("third-head".parse().unwrap());
  assert!(matches!(
    restarted
      .reconcile_pr_rework(&scope, &recovered_claim, &fresh_observation, &[trigger(105)], time(23),)
      .await
      .unwrap(),
    PrReworkDecision::LimitReached
  ));
  let pending: serde_json::Value = sqlx::query_scalar("SELECT pending_rework FROM delivery_pr_monitors WHERE id=$1")
    .bind(claim.id)
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!(pending["intent"]["head"], "third-head");
  assert_eq!(pending["reason"], "round_limit");
  let excess = PrReworkIntent::new(&recovered_claim, &fresh_observation, [trigger(105)]).unwrap();
  assert!(
    admit_rework(
      &restarted,
      &recovered_claim,
      &excess,
      time(23),
      request(&excess, "excess", time(23))
    )
    .await
    .is_err()
  );
  let mut current = fresh_observation.clone();
  current.head = Some("fourth-head".parse().unwrap());
  current.observed_at = time(24);
  assert!(
    restarted
      .finish_pr_monitor(
        &scope,
        &recovered_claim,
        time(24),
        time(25),
        PrMonitorPoll::Rechecked {
          earlier: Box::new(fresh_observation),
          current: Box::new(current.clone()),
        }
      )
      .await
      .unwrap()
  );
  let cleared: bool = sqlx::query_scalar("SELECT pending_rework IS NULL FROM delivery_pr_monitors WHERE id=$1")
    .bind(claim.id)
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert!(cleared, "the previous head's intent must be cleared during settlement");
  let claims = restarted
    .claim_pr_monitors(&scope, time(25), time(35), 1)
    .await
    .unwrap();
  current.state = Some(IssueCodeReviewState::Closed);
  current.observed_at = time(26);
  assert!(
    restarted
      .finish_pr_monitor(
        &scope,
        &claims[0],
        time(26),
        time(31),
        PrMonitorPoll::Observed(Box::new(current))
      )
      .await
      .unwrap()
  );
  assert!(
    restarted
      .claim_pr_monitors(&scope, time(40), time(50), 1)
      .await
      .unwrap()
      .is_empty()
  );
  let run_count: i64 = sqlx::query_scalar("SELECT count(*) FROM factory_runs WHERE project_id=$1")
    .bind(project.as_uuid())
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!(run_count, 3, "the original Run and exactly two follow-ups");
  new_pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn discovery_remembers_terminal_runs_without_a_publication_for_the_same_policy() {
  use octacity_server_store::*;
  let database = TestDatabase::migrated().await;
  let original = admission();
  let (store, _) = seed_projection_admission(&database, &original).await;
  let configuration = original.work.configuration().clone();
  let project_id = configuration.project_id();
  let issue = store
    .create_issue(management_mutation_with_request(
      CreateIssue {
        assignees: Default::default(),
        id: octacity_server_domain::IssueId::generate(),
        intent: CreateIssueIntent {
          planning: Default::default(),
          project_id,
          content: IssueContent {
            title: "No publication".into(),
            description: String::new(),
            acceptance: None,
            priority: None,
          },
        },
        idempotency_key: idempotency("rework-ineligible-issue"),
        created_at: time(2),
      },
      "create-issue",
    ))
    .await
    .unwrap()
    .issue;
  let run = original.run.id();
  store
    .associate_issue_work(management_mutation_with_request(
      AssociateIssueWork {
        project_id,
        issue_id: issue.id,
        request_id: None,
        admission: original,
      },
      "link-issue",
    ))
    .await
    .unwrap();
  sqlx::query("UPDATE factory_runs SET state='completed' WHERE id=$1")
    .bind(run.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  let scope = ManagementSecurityScope::trusted_network();
  let policy = digest(90);
  assert_eq!(
    store
      .pr_monitor_sources(&scope, &configuration, policy, None, 5)
      .await
      .unwrap()[0]
      .run_id,
    run
  );
  store.record_pr_monitor_ineligible(&scope, policy, run).await.unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  assert!(
    restarted
      .pr_monitor_sources(&scope, &configuration, policy, None, 5)
      .await
      .unwrap()
      .is_empty()
  );
  assert_eq!(
    restarted
      .pr_monitor_sources(&scope, &configuration, digest(91), None, 5)
      .await
      .unwrap()[0]
      .run_id,
    run
  );
  database.cleanup().await;
}
