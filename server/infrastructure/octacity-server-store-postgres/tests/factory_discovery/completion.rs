//! Completed is technical state; both discovery routes retain a failed business outcome.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::{
  FactoryActionProjectionCoverage, FactoryActionProjectionQuery, FactoryActionProjectionStore,
  FactoryActionQueueStore as _, FactoryPublicationReservation, FactoryRunStore, FactoryRunSummaryDiagnostics,
  IssueListVisibility, ProjectListVisibility, ReadFactoryActionQueue, testing,
};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_repeat_uses_the_exhausting_gate_and_its_evidence_window() {
  check_triage_evidence_window("v5.json", ReviewGate::Released, "evidence_expired").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_legacy_discovery_replays_the_archived_json_number_type() {
  check_triage_evidence_window("v5.json", ReviewGate::ArchivedFloat, "assessment_uncertain").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_historical_gate_retains_the_expiry_reason() {
  check_triage_evidence_window("v4.json", ReviewGate::Released, "evidence_expired").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_schemas_without_a_gate_deadline_do_not_imply_expiry() {
  check_triage_evidence_window("v5.json", ReviewGate::Unconditional, "coverage_unverified").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_does_not_blame_deadline_after_an_unavailable_condition() {
  check_triage_evidence_window("v5.json", ReviewGate::MissingOperand, "coverage_unverified").await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_explains_a_negated_deadline_comparison() {
  check_triage_evidence_window("v5.json", ReviewGate::NegatedDeadline, "evidence_expired").await;
}

enum ReviewGate {
  Released,
  ArchivedFloat,
  Unconditional,
  MissingOperand,
  NegatedDeadline,
}

async fn check_triage_evidence_window(manifest: &str, gate_fixture: ReviewGate, expected_reason: &str) {
  use octacity_server_store::{
    AuditActorKind, ClaimFactoryRun, FactoryAuditFact, FactoryBudgetRecord, FactoryRunClaimRecord,
  };
  use serde_json::json;

  let database = TestDatabase::migrated().await;
  let config = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config/factory");
  let template = FlowDefinitionTemplate::from_manifest(
    &std::fs::read(config.join("presets/triage").join(manifest)).unwrap(),
    |part| Ok(std::fs::read(config.join(part.as_str())).unwrap()),
  )
  .unwrap();
  let schemas = template.data_schemas().unwrap();
  let gate = key("eligibility_gate");
  let input_schema = &schemas[&key("eligibility_gate_input")];
  let output_schema = &schemas[&key("eligibility_accepted")];
  let reviewed = template.nodes.iter().find(|node| node.key == gate).unwrap();
  let id = uuid::Uuid::new_v4().to_string();
  let producer = json!({"build_id":id,"attempt_id":id,"job_id":id});
  let plugin = json!({"identity":"fixture","version":"v1","digest":digest(1).to_string()});
  let reference = json!({
    "trace":{"artifact_id":id,"content_digest":digest(2).to_string(),"encoded_size":1},
    "sequence":2,"call_id":"search"
  });
  let input_value = json!({
    "fresh_until":16,
    "producer": {
      "build_id":id, "attempt_id":id, "job_id":id,
      "tool":{"identity":"native-mcp-evidence","version":"v1","digest":"6921e3ae725944f5f3969ea11dc7a264d12e205774e4b92195f2f82933c08886"},
      "plugin":plugin
    },
    "conclusion": {
      "assessment":{"reason":"Retained assessment","fit":"fits","uncertainty":"review","duplicate":false},
      "claims":[{"reference":reference,"connection":"issues","tool":"search_issues",
        "arguments_json":"{}", "pointer":"/coverage/has_more","json_text":0,"value_json":"false"}],
      "evidence":[reference],
      "verification": {
        "status":"observed","coverage":if manifest == "v4.json" {"unknown"} else {"complete"},
        "global_absence_proven":false,"duplicate_proven":false,"invocation":"fixture","node_attempt_id":id,
        "producer":producer,"trace_artifact_id":id,"trace_digest":digest(2).to_string(),
        "provenance_artifact_id":id,"provenance_digest":digest(3).to_string(),"capture_status":"complete",
        "observations":[{"reference":reference,"connection":"issues","configuration":plugin,
          "tool":"search_issues","arguments_digest":digest(4).to_string(),"started_sequence":1,
          "observed_at":10,"status":"completed","coverage":"unknown"}]
      }
    }
  });
  let outcome = key("review");
  let terminal = key("project_review");
  let budget = BudgetLimit::new(4, 1000, 100, 1000, 10000).unwrap();
  let permissions = FactoryPermissionSet::deny_all();
  let constant = |value| FlowDataMapping::new(FlowValueMapping::Constant { value }).unwrap();
  let program = match &gate_fixture {
    ReviewGate::Released | ReviewGate::ArchivedFloat => reviewed.gate.clone().unwrap(),
    other => {
      let program = FlowGateProgram::new(vec![], outcome.clone()).unwrap().with_default_output_mapping(constant(json!({
        "accepted":false,"decision":"review","conclusion":"Other review policy","evidence":[],"duplicate_coverage":"unknown"
      }))).unwrap();
      let deadline = |comparison| {
        json!({"operation":"compare","left":{"source":"path","path":"/fresh_until"},
        "comparison":comparison,"right":{"source":"observation_time"}})
      };
      let precondition = match other {
        ReviewGate::MissingOperand => json!({"operation":"all","predicates":[
          {"operation":"compare","left":{"source":"path","path":"/conclusion/verification/failure"},
            "comparison":"equal","right":{"source":"literal","value":"search_failed"}},
          deadline("greater")
        ]}),
        ReviewGate::NegatedDeadline => json!({"operation":"not","predicate":deadline("less_or_equal")}),
        _ => serde_json::Value::Null,
      };
      if precondition.is_null() {
        program
      } else {
        program
          .with_precondition(serde_json::from_value(precondition).unwrap())
          .unwrap()
      }
    }
  };
  let outcomes = reviewed
    .outcomes
    .iter()
    .map(|value| {
      FlowOutcomeDefinition::new(value.key.clone(), value.kind, output_schema.reference().clone())
        .with_public_result(value.public_result)
    })
    .collect();
  let mut transitions = reviewed
    .outcomes
    .iter()
    .filter(|value| value.key != outcome)
    .map(|value| {
      FlowTransition::new(
        gate.clone(),
        value.key.clone(),
        FlowTransitionTarget::Terminal(terminal.clone()),
      )
    })
    .collect::<Vec<_>>();
  let node = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: gate.clone(),
    kind: FlowNodeKind::DeterministicGate,
    input_schema: Some(input_schema.reference().clone()),
    outcomes,
    budget,
    permissions: permissions.clone(),
    required: true,
    subflow: None,
  })
  .unwrap()
  .with_input_binding(FlowInputBinding::new(Default::default(), constant(input_value.clone())).unwrap())
  .unwrap()
  .with_gate(program.binding().unwrap())
  .unwrap();
  let mut edge = serde_json::to_value(
    FlowTransition::repeated(
      gate.clone(),
      outcome,
      FlowTransitionTarget::Node(gate.clone()),
      1,
      terminal.clone(),
    )
    .unwrap(),
  )
  .unwrap();
  edge["starts_cycle"] = json!(true);
  transitions.push(serde_json::from_value(edge).unwrap());
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: FlowDefinitionId::generate(),
    version: FlowDefinitionVersion::INITIAL,
    input_schema: Some(input_schema.reference().clone()),
    entry: gate,
    nodes: vec![node.clone()],
    transitions,
    terminals: vec![FlowTerminalDefinition::new(
      terminal.clone(),
      output_schema.reference().clone(),
    )],
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(budget, permissions.clone(), 1).unwrap(),
  })
  .unwrap();
  let mut admission = testing::factory_node_journal_contract_fixture().admission;
  let run = admission.run.id();
  let root = FlowRun::root(&admission.run, definition.reference()).unwrap();
  let first = WorkflowCycle::initial(&root).unwrap();
  admission.flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition.clone()]).unwrap(),
    FlowAdmissionLimits::new(1, 4, 2, 1, 2, budget, permissions).unwrap(),
    root.clone(),
    first.clone(),
    admission.flow.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(vec![input_schema.clone(), output_schema.clone()])
  .unwrap();
  let (store, _) = seed_projection_admission(&database, &admission).await;
  let claim = FactoryRunClaimRecord::new(
    run,
    key("repeat.owner"),
    FactoryClaim::new(FactoryClaimFence::new(digest(2)), time(10), time(1000)).unwrap(),
  );
  store
    .claim_factory_run(ClaimFactoryRun {
      run_id: run,
      expected_version: admission.run.version(),
      record: claim.clone(),
      audit: FactoryAuditFact::new(
        run,
        AuditActorKind::Worker,
        None,
        key("factory.claimed"),
        digest(2),
        key("accepted"),
        time(10),
      ),
    })
    .await
    .unwrap();

  let mut cycle = first;
  let mut exhausted_attempt = None;
  for (number, started_at) in [(1_u32, 11), (2, 15)] {
    let snapshot = store.factory_run_snapshot(run).await.unwrap();
    let input = FlowNodeInput::new(
      &admission.work,
      &admission.flow,
      &root,
      &cycle,
      node.key().clone(),
      FlowPayload::new(input_schema, input_value.clone()).unwrap(),
    )
    .unwrap();
    let ownership = FactoryClaimOwnership::new(claim.owner.clone(), claim.claim);
    let attempt = NodeAttempt::new(
      &root,
      &cycle,
      &definition,
      NodeAttemptInput {
        id: NodeAttemptId::generate(),
        node_key: node.key().clone(),
        node_kind: node.kind(),
        number: NodeAttemptNumber::new(u64::from(number)).unwrap(),
        input_digest: input.digest().unwrap(),
        budget,
        started_at: time(started_at),
        deadline: time(100),
        execution: NodeExecutionIdentity::BuiltIn,
        ownership: ownership.clone(),
      },
    )
    .unwrap();
    let mut start = testing::factory_flow_contract_transition(&snapshot, &claim, started_at);
    start.append.flow.data.inputs.push(input.clone());
    start.append.flow.attempts.push(attempt.clone());
    start.budget = FactoryBudgetRecord::new(
      run,
      start.next_run.version(),
      BudgetUsage {
        attempts: number,
        ..Default::default()
      },
      time(started_at),
    );
    start.current.budget_id = start.budget.id;
    store.commit_factory_run_transition(start).await.unwrap();

    let snapshot = store.factory_run_snapshot(run).await.unwrap();
    let observed_at = time(started_at + 1);
    let record = program
      .record(&input, &attempt, &definition, output_schema, observed_at)
      .unwrap();
    let completion = record
      .completion(&attempt, &definition, ownership, BudgetUsage::default(), observed_at)
      .unwrap();
    let mut finish = testing::factory_flow_contract_transition(&snapshot, &claim, started_at + 1);
    finish.append.flow.completions.push(completion);
    finish.append.flow.data.records.push(record);
    store.commit_factory_run_transition(finish).await.unwrap();
    if number == 1 {
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      assert!(snapshot.resolved_terminal_result().unwrap().is_none());
      cycle = WorkflowCycle::restart(WorkflowCycleId::generate(), &cycle, &attempt).unwrap();
      let mut restart = testing::factory_flow_contract_transition(&snapshot, &claim, started_at + 2);
      restart.append.flow.cycles.push(cycle.clone());
      store.commit_factory_run_transition(restart).await.unwrap();
    } else {
      exhausted_attempt = Some(attempt.id());
    }
  }

  resolve_generic_node_journal(&store, run).await;
  let restarted = PostgresStore::new(database.pool.clone());
  let snapshot = restarted.factory_run_snapshot(run).await.unwrap();
  if matches!(gate_fixture, ReviewGate::ArchivedFloat) {
    // Exercise the discovery reader with an archival float lexeme independently
    // of the current Triage schema's validation of a newly produced deadline.
    let document: Vec<u8> = sqlx::query_scalar(
      "UPDATE factory_flow_records SET review_observation = NULL, document = convert_to(\
        replace(convert_from(document, 'UTF8'), '\"fresh_until\":16', '\"fresh_until\":1.6e1'), 'UTF8') \
       WHERE node_attempt_id = $1 RETURNING document",
    )
    .bind(exhausted_attempt.unwrap().as_uuid())
    .fetch_one(&database.pool)
    .await
    .unwrap();
    let archive: serde_json::Value = serde_json::from_slice(&document).unwrap();
    assert!(archive["input"]["payload"]["value"]["fresh_until"].is_f64());
  }
  let list_request = || {
    ListFactoryRuns::new(
      None,
      FactoryRunFilter::default(),
      None,
      10,
      FactoryRunListVisibility::all(),
    )
    .unwrap()
  };
  let summary = restarted
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  let listing = restarted.list_factory_runs(list_request()).await.unwrap();
  let diagnostics = [
    summary.diagnostics,
    listing.items.into_iter().find(|row| row.id == run).unwrap().diagnostics,
  ];
  for diagnostic in diagnostics.into_iter().chain(
    (!matches!(gate_fixture, ReviewGate::ArchivedFloat))
      .then(|| FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap()),
  ) {
    let completion = diagnostic.completion.unwrap();
    assert_eq!(completion.terminal, terminal);
    assert_eq!(Some(completion.node_attempt_id), exhausted_attempt);
    assert_eq!(
      serde_json::to_value(completion).unwrap()["triage_review_reason"],
      expected_reason
    );
  }
  if matches!(gate_fixture, ReviewGate::Released) {
    // At the list boundary a recorded fact is sufficient even without the archived payload.
    let document: Vec<u8> = sqlx::query_scalar("SELECT document FROM factory_flow_records WHERE node_attempt_id = $1")
      .bind(exhausted_attempt.unwrap().as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap();
    sqlx::query(
      "UPDATE factory_flow_records SET document = convert_to(\
        json_build_object('observed_at', observed_at_millis)::text, 'UTF8') WHERE node_attempt_id = $1",
    )
    .bind(exhausted_attempt.unwrap().as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
    let page = restarted.list_factory_runs(list_request()).await.unwrap();
    let completion = page
      .items
      .into_iter()
      .find(|row| row.id == run)
      .unwrap()
      .diagnostics
      .completion
      .unwrap();
    assert_eq!(
      serde_json::to_value(completion).unwrap()["triage_review_reason"],
      "evidence_expired"
    );

    sqlx::query("UPDATE factory_flow_records SET document = $2, review_observation = NULL WHERE node_attempt_id = $1")
      .bind(exhausted_attempt.unwrap().as_uuid())
      .bind(document)
      .execute(&database.pool)
      .await
      .unwrap();
    let legacy = restarted
      .factory_run_summary(run, FactoryRunListVisibility::all())
      .await
      .unwrap();
    assert_eq!(
      serde_json::to_value(legacy.diagnostics.completion.unwrap()).unwrap()["triage_review_reason"],
      "evidence_expired"
    );
  }
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_triage_discovery_retains_the_public_review_reason() {
  for (version, public, lookup_failure, expected) in [
    ("v3", true, None, Some("search_failed")),
    ("v3", false, None, None),
    ("v1", true, None, None),
    ("v4", true, Some("issue_read_failed"), Some("issue_read_failed")),
    ("v4", true, Some("lookup-failure-canary"), Some("assessment_uncertain")),
  ] {
    let database = TestDatabase::migrated().await;
    let mut fields = serde_json::json!({
      "decision": {"required":true,"value":{"type":"enum","values":["review"]}},
      "private":{"required":true,"value":{"type":"string","min_bytes":1,"max_bytes":128}}
    });
    let mut value = serde_json::json!({"decision":"review","private":"triage-discovery-canary"});
    if matches!(version, "v3" | "v4") {
      let coverage = if version == "v4" { "complete" } else { "unknown" };
      fields["duplicate_coverage"] = serde_json::json!({"required":true,"value":{"type":"enum","values":[coverage]}});
      fields["lookup"] = serde_json::json!({"required":true,"value":{"type":"object","fields":{
        "observations":{"required":true,"value":{"type":"array","min_items":1,"max_items":1,"item":{
          "type":"object","fields":{
            "connection":{"required":true,"value":{"type":"enum","values":["issues"]}},
            "tool":{"required":true,"value":{"type":"enum","values":["search_issues"]}},
            "status":{"required":true,"value":{"type":"enum","values":["failed"]}}
          }
        }}}
      }}});
      value["duplicate_coverage"] = coverage.into();
      value["lookup"] =
        serde_json::json!({"observations":[{"connection":"issues","tool":"search_issues","status":"failed"}]});
      if let Some(failure) = lookup_failure {
        fields["lookup"]["value"]["fields"]["failure"] =
          serde_json::json!({"required":true,"value":{"type":"enum","values":[failure]}});
        value["lookup"]["failure"] = failure.into();
      }
    }
    let schema = FlowDataSchema::new(
      key("factory.triage.eligibility_accepted"),
      key(version),
      serde_json::from_value(serde_json::json!({"type":"object","fields":fields})).unwrap(),
    )
    .unwrap();
    let mut fixture = testing::factory_public_result_journal_fixture(schema, public, key("review"));
    fixture.observation = Some(value);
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
    let run = fixture.admission.run.id();
    resolve_generic_node_journal(&store, run).await;
    let snapshot = restarted.factory_run_snapshot(run).await.unwrap();
    let restored = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
    if expected.is_some() {
      // Imported archives can have a stale completion in the cycle. Ranking
      // must first establish that the node/outcome leads to the retained terminal.
      let stale = uuid::Uuid::new_v4();
      sqlx::query("INSERT INTO factory_node_attempts
        (id, run_id, flow_run_id, workflow_cycle_id, node_key, attempt_number, node_kind, input_digest, node_attempt, created_at)
        SELECT $1, run_id, flow_run_id, workflow_cycle_id, 'eligibility', attempt_number + 1,
          node_kind, input_digest, node_attempt, created_at FROM factory_node_attempts WHERE id = $2")
        .bind(stale)
        .bind(fixture.attempt.id().as_uuid())
        .execute(&database.pool).await.unwrap();
      sqlx::query(
        "INSERT INTO factory_node_attempt_completions
        (id, node_attempt_id, run_id, outcome, output_schema_digest, output_digest, completion, completed_at)
        SELECT $1, $2, run_id, outcome, output_schema_digest, output_digest, completion, completed_at
        FROM factory_node_attempt_completions WHERE node_attempt_id = $3",
      )
      .bind(vec![199u8; 32])
      .bind(stale)
      .bind(fixture.attempt.id().as_uuid())
      .execute(&database.pool)
      .await
      .unwrap();
    }
    let summary = restarted
      .factory_run_summary(run, FactoryRunListVisibility::all())
      .await
      .unwrap();
    assert_eq!(summary.state, FactoryRunState::Completed);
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
    assert_eq!(listed.diagnostics.completion, summary.diagnostics.completion);
    assert_eq!(summary.diagnostics.completion, restored.completion);
    let completion = summary
      .diagnostics
      .completion
      .expect("the authoritative terminal is still discoverable");
    assert_eq!(completion.node_attempt_id, fixture.attempt.id());
    let completion = serde_json::to_value(completion).unwrap();
    assert_eq!(completion["triage_review_reason"].as_str(), expected);
    assert!(!completion.to_string().contains("triage-discovery-canary"));
    assert!(!completion.to_string().contains("lookup-failure-canary"));
    database.cleanup().await;
  }
}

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
async fn batch_claim_replay_does_not_restore_a_yielded_fence() {
  use octacity_server_store::{ClaimFactoryRuns, MutationDisposition};

  let database = TestDatabase::migrated().await;
  let admission = testing::factory_node_journal_contract_fixture().admission;
  let (store, _) = seed_projection_admission(&database, &admission).await;
  let run = admission.run.id();
  let request = ClaimFactoryRuns::new(key("worker"), time(10), time(90), 1).unwrap();
  let claim = store.claim_factory_runs(request.clone()).await.unwrap().remove(0);
  let replayed = store.claim_factory_runs(request.clone()).await.unwrap().remove(0);
  assert_eq!(replayed.disposition, MutationDisposition::Replayed);
  assert_eq!(replayed.record, claim.record);

  let snapshot = store.factory_run_snapshot(run).await.unwrap();
  let transition = testing::factory_flow_contract_transition(&snapshot, &claim.record, 11);
  let advanced = store.commit_factory_run_transition(transition).await.unwrap();
  assert_ne!(advanced.version, claim.expected_version);
  let still_current = store.claim_factory_runs(request.clone()).await.unwrap().remove(0);
  assert_eq!(still_current.disposition, MutationDisposition::Replayed);
  assert_eq!(still_current.record, claim.record);
  store
    .yield_factory_run_claim(run, advanced.version, claim.record.id, time(12))
    .await
    .unwrap();

  assert!(store.claim_factory_runs(request).await.unwrap().is_empty());
  let yielded = store.factory_run_snapshot(run).await.unwrap();
  assert!(yielded.current_claim.is_none());
  assert_eq!(yielded.run.version(), advanced.version);

  let fresh = ClaimFactoryRuns::new(key("worker"), time(13), time(90), 1).unwrap();
  let next = store.claim_factory_runs(fresh).await.unwrap().remove(0);
  assert_ne!(next.record.id, claim.record.id);
  assert_eq!(next.disposition, MutationDisposition::Applied);
  database.cleanup().await;
}

async fn start_publication_attempt(
  database: &TestDatabase,
  origin: i64,
  lease_millis: i64,
) -> (
  PostgresStore,
  octacity_server_store::FactoryRunClaimRecord,
  octacity_server_store::FactoryPublicationWriteClaim,
  FlowDefinition,
  FlowDataSchema,
  FactoryKey,
  NodeAttempt,
) {
  use octacity_server_store::{ClaimFactoryRuns, FactoryBudgetRecord};

  let time = |offset| octacity_server_domain::Timestamp::from_unix_millis(origin + offset).unwrap();
  let schema = FlowDataSchema::new(key("publication_result"), key("v1"), FlowValueSchema::Boolean).unwrap();
  let step = key("publish_pull_request");
  let done = key("published");
  let blocked = key("publication_blocked");
  let plugin = ImmutableReference::new(key("publisher"), key("v1"), digest(7));
  let budget = BudgetLimit::new(1, 10_000, 0, 0, 0).unwrap();
  let permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![plugin.clone()],
    ..Default::default()
  })
  .unwrap();
  let node = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: step.clone(),
    kind: FlowNodeKind::TrustedAction,
    input_schema: Some(schema.reference().clone()),
    outcomes: vec![
      FlowOutcomeDefinition::new(done.clone(), FlowOutcomeKind::Success, schema.reference().clone()),
      FlowOutcomeDefinition::new(blocked.clone(), FlowOutcomeKind::Failure, schema.reference().clone()),
    ],
    budget,
    permissions: permissions.clone(),
    required: true,
    subflow: None,
  })
  .unwrap()
  .with_action(FlowActionBinding::new(plugin.clone(), key("publish_candidate"), serde_json::json!({})).unwrap())
  .unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: FlowDefinitionId::generate(),
    version: FlowDefinitionVersion::INITIAL,
    input_schema: Some(schema.reference().clone()),
    entry: step.clone(),
    nodes: vec![node],
    transitions: [&done, &blocked]
      .into_iter()
      .map(|outcome| {
        FlowTransition::new(
          step.clone(),
          outcome.clone(),
          FlowTransitionTarget::Terminal(outcome.clone()),
        )
      })
      .collect(),
    terminals: vec![
      FlowTerminalDefinition::new(done, schema.reference().clone()),
      FlowTerminalDefinition::new(blocked, schema.reference().clone()),
    ],
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(budget, permissions.clone(), 1).unwrap(),
  })
  .unwrap();
  let mut admission = testing::factory_node_journal_contract_fixture().admission;
  let run = admission.run.id();
  let root = FlowRun::root(&admission.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&root).unwrap();
  admission.flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition.clone()]).unwrap(),
    FlowAdmissionLimits::product_defaults(1, budget, permissions).unwrap(),
    root.clone(),
    cycle.clone(),
    admission.flow.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(vec![schema.clone()])
  .unwrap();
  let (store, _) = seed_projection_admission(database, &admission).await;
  let claim = store
    .claim_factory_runs(ClaimFactoryRuns::new(key("worker"), time(10), time(lease_millis), 1).unwrap())
    .await
    .unwrap()
    .remove(0)
    .record;
  let snapshot = store.factory_run_snapshot(run).await.unwrap();
  let input = FlowNodeInput::new(
    &admission.work,
    &admission.flow,
    &root,
    &cycle,
    step.clone(),
    FlowPayload::new(&schema, serde_json::json!(true)).unwrap(),
  )
  .unwrap();
  let attempt = NodeAttempt::new(
    &root,
    &cycle,
    &definition,
    NodeAttemptInput {
      id: NodeAttemptId::generate(),
      node_key: step.clone(),
      node_kind: FlowNodeKind::TrustedAction,
      number: NodeAttemptNumber::new(1).unwrap(),
      input_digest: input.digest().unwrap(),
      budget,
      started_at: time(11),
      deadline: time(9_000),
      execution: NodeExecutionIdentity::External(plugin),
      ownership: FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
    },
  )
  .unwrap();
  let mut start = testing::factory_flow_contract_transition(&snapshot, &claim, origin + 11);
  start.append.flow.data.inputs.push(input);
  start.append.flow.attempts.push(attempt.clone());
  start.budget = FactoryBudgetRecord::new(
    run,
    start.next_run.version(),
    BudgetUsage {
      attempts: 1,
      ..Default::default()
    },
    time(11),
  );
  start.current.budget_id = start.budget.id;
  store.commit_factory_run_transition(start).await.unwrap();

  let write = octacity_server_store::FactoryPublicationWriteClaim {
    run_id: run,
    attempt_id: attempt.id(),
    fence: claim.claim.fence(),
    reservation_id: digest(42),
    observed_at: time(11),
  };
  (store, claim, write, definition, schema, step, attempt)
}

fn publication_release_transition(
  snapshot: &octacity_server_store::FactoryRunSnapshot,
  claim: &octacity_server_store::FactoryRunClaimRecord,
  write: octacity_server_store::FactoryPublicationWriteClaim,
  at: Timestamp,
  recovery: octacity_server_store::FactoryActionRecovery,
) -> octacity_server_store::CommitFactoryRunTransition {
  let mut waiting = testing::factory_flow_contract_transition(snapshot, claim, at.unix_millis());
  waiting.next_run = FactoryRun::restore(
    write.run_id,
    snapshot.run.configuration().clone(),
    &snapshot.work,
    snapshot.run.subject().clone(),
    FactoryRunState::Waiting,
    waiting.next_run.version(),
  )
  .unwrap();
  waiting
    .lifecycle_checkpoint
    .recovering_actions
    .insert(write.attempt_id, recovery);
  waiting.release_publication_write = Some(write);
  waiting
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn review_update_handoff_serializes_with_run_cancellation() {
  use octacity_server_store::{ApplyFactoryRunControl, FactoryRunControlIntent, FactoryRunControlStore, StoreError};
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await + 60_000;
  let (store, _, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 20_000).await;
  let version = store.factory_run_snapshot(write.run_id).await.unwrap().run.version();
  let dispatch_pool = octacity_server_store_postgres::factory_pool_options()
    .max_connections(1)
    .connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let dispatcher = PostgresStore::new(dispatch_pool.clone());
  let backend: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
    .fetch_one(&dispatch_pool)
    .await
    .unwrap();
  let entered = tokio::sync::Notify::new();
  let sent = tokio::sync::Notify::new();
  let handoff = dispatcher.dispatch_factory_review_update(
    write,
    attempt.deadline(),
    Box::pin(async {
      entered.notify_one();
      sent.notified().await;
    }),
  );
  let cancel = store.apply_factory_run_control(testing::management_mutation(ApplyFactoryRunControl {
    run_id: write.run_id,
    expected_version: version,
    intent: FactoryRunControlIntent::Cancel,
    idempotency_key: "cancel-during-review-handoff".parse().unwrap(),
    requested_at: time(origin + 13),
  }));
  let cancel_while_sending = async {
    entered.notified().await;
    let mut cancel = std::pin::pin!(cancel);
    tokio::select! {
      result = &mut cancel => panic!("cancellation completed before the guarded handoff: {result:?}"),
      () = database.wait_for_blocked_backend(backend) => {}
    }
    sent.notify_one();
    cancel.await.unwrap()
  };
  let (handed_off, cancelled) = tokio::time::timeout(Duration::from_secs(5), async {
    tokio::join!(handoff, cancel_while_sending)
  })
  .await
  .expect("handoff and cancellation must both finish");
  handed_off.unwrap();
  assert!(cancelled.cancellation_requested);
  let late = store
    .dispatch_factory_review_update(
      write,
      attempt.deadline(),
      Box::pin(async { panic!("a cancelled Run cannot send another write") }),
    )
    .await;
  assert!(matches!(late, Err(StoreError::Conflict { .. })), "{late:?}");
  dispatch_pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn review_update_handoff_does_not_poll_a_ready_write_after_the_attempt_deadline() {
  use octacity_server_store::StoreError;
  use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
  };
  use tokio::{sync::Notify, time::Instant};

  let database = TestDatabase::migrated().await;
  let measured_at = Instant::now();
  let now = database.database_time_millis().await;
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, now - 5_000, 20_000).await;
  let attempt_remaining = u64::try_from(attempt.deadline().unix_millis() - now).unwrap();
  let entered = Notify::new();
  let ready = Notify::new();
  let sent = AtomicBool::new(false);
  let dispatch = store.dispatch_factory_review_update(
    write,
    claim.claim.expires_at(),
    Box::pin(async {
      entered.notify_one();
      ready.notified().await;
      sent.store(true, Ordering::Relaxed);
    }),
  );
  let make_ready_after_deadline = async {
    entered.notified().await;
    // Keep the single test thread busy until both the write and the attempt deadline are ready.
    let after_attempt = measured_at + Duration::from_millis(attempt_remaining) + Duration::from_millis(200);
    std::thread::sleep(after_attempt.saturating_duration_since(Instant::now()));
    ready.notify_one();
  };
  let (result, ()) = tokio::time::timeout(Duration::from_secs(7), async {
    tokio::join!(dispatch, make_ready_after_deadline)
  })
  .await
  .expect("the deadline must bound the protected handoff");
  assert!(!sent.load(Ordering::Relaxed), "an expired attempt dispatched an update");
  assert!(matches!(result, Err(StoreError::Unavailable)), "{result:?}");
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn review_update_handoff_fences_cancellation_and_claim_yield_after_postgres_disconnects() {
  use octacity_server_store::{
    ApplyFactoryRunControl, ClaimFactoryRuns, FactoryRunControlIntent, FactoryRunControlStore, StoreError,
  };
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, _) = start_publication_attempt(&database, origin, 20_000).await;
  let mut unrelated = testing::factory_node_journal_contract_fixture().admission;
  let mut unrelated_work = serde_json::to_value(&unrelated.work).unwrap();
  unrelated_work["external_identity"] = serde_json::json!("unrelated-publication");
  unrelated.work = serde_json::from_value(unrelated_work).unwrap();
  seed_projection_admission(&database, &unrelated).await;
  store.factory_run_snapshot(unrelated.run.id()).await.unwrap();
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let version = snapshot.run.version();
  let mut waiting = publication_release_transition(
    &snapshot,
    &claim,
    write,
    time(origin + 13),
    FlowResultRejection::PublicationUnconfirmed.into(),
  );
  // An ordinary recovery transition can yield the same lease without an initial-POST reservation.
  waiting.release_publication_write = None;
  let dispatch_pool = octacity_server_store_postgres::factory_pool_options()
    .max_connections(1)
    .connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let dispatcher = PostgresStore::new(dispatch_pool.clone());
  let backend: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
    .fetch_one(&dispatch_pool)
    .await
    .unwrap();
  let entered = tokio::sync::Notify::new();
  let sent = tokio::sync::Notify::new();
  let expires_at = database.database_time_millis().await + 2_500;
  let handoff = dispatcher.dispatch_factory_review_update(
    write,
    time(expires_at),
    Box::pin(async {
      entered.notify_one();
      sent.notified().await;
    }),
  );
  let cancel = testing::management_mutation(ApplyFactoryRunControl {
    run_id: write.run_id,
    expected_version: version,
    intent: FactoryRunControlIntent::Cancel,
    idempotency_key: "cancel-during-disconnected-review-handoff".parse().unwrap(),
    requested_at: time(origin + 13),
  });
  let competing_mutations = async {
    entered.notified().await;
    let terminated: bool = sqlx::query_scalar("SELECT pg_terminate_backend($1, 2000)")
      .bind(backend)
      .fetch_one(&database.pool)
      .await
      .unwrap();
    assert!(terminated);
    let transition = store.commit_factory_run_transition(waiting.clone()).await;
    let cancellation = store.apply_factory_run_control(cancel.clone()).await;
    let batch = ClaimFactoryRuns::new(claim.owner, claim.claim.claimed_at(), claim.claim.expires_at(), 8).unwrap();
    let selected = store.claim_factory_runs(batch).await.unwrap();
    sent.notify_one();
    (transition, cancellation, selected)
  };
  let (_, (transition, cancellation, selected)) = tokio::time::timeout(Duration::from_secs(5), async {
    tokio::join!(handoff, competing_mutations)
  })
  .await
  .expect("the disconnected handoff must finish");
  assert!(
    matches!(transition, Err(StoreError::Conflict { .. })),
    "the transition tried to yield the protected claim: {transition:?}",
  );
  assert!(
    matches!(cancellation, Err(StoreError::Conflict { .. })),
    "{cancellation:?}"
  );
  assert_eq!(
    selected.iter().map(|row| row.run_id).collect::<Vec<_>>(),
    [unrelated.run.id()]
  );
  sqlx::query("SELECT pg_sleep(GREATEST(0, $1::bigint / 1000.0 - EXTRACT(EPOCH FROM clock_timestamp())))")
    .bind(expires_at + 1)
    .execute(&database.pool)
    .await
    .unwrap();
  assert!(
    store
      .apply_factory_run_control(cancel)
      .await
      .unwrap()
      .cancellation_requested
  );
  dispatch_pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn restored_publication_run_can_be_claimed_before_its_old_handoff_expires() {
  use octacity_server_store::{ClaimFactoryRuns, RestoreInventoryStore as _};

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, _) = start_publication_attempt(&database, origin, 60_000).await;
  sqlx::query(
    "INSERT INTO factory_review_update_handoffs (run_id,handoff_id,expires_at) \
     VALUES($1,$2,to_timestamp($3::double precision / 1000.0))",
  )
  .bind(write.run_id.as_uuid())
  .bind(write.reservation_id.as_bytes().as_slice())
  .bind(claim.claim.expires_at().unix_millis())
  .execute(&database.pool)
  .await
  .unwrap();

  let restored_at = time(origin + 20);
  let recovered = store.recover_restored_factory_state(restored_at, 1).await.unwrap();
  assert_eq!(recovered.expired_claims, 1);
  assert!(!recovered.has_more);
  let claim = ClaimFactoryRuns::new(key("restored-worker"), restored_at, time(origin + 30_000), 1).unwrap();
  let claimed = store.claim_factory_runs(claim).await.unwrap();
  assert_eq!(
    claimed.iter().map(|record| record.run_id).collect::<Vec<_>>(),
    [write.run_id]
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_rejection_and_exact_reservation_release_commit_together() {
  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await + 60_000;
  let (store, claim, write, definition, schema, _, attempt) =
    start_publication_attempt(&database, origin, 20_000).await;
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let observed_at = time(origin + 13);
  let mut finish = testing::factory_flow_contract_transition(&snapshot, &claim, observed_at.unix_millis());
  let record = FlowNodeRecord::new(
    &snapshot.flow.data.inputs[0],
    &attempt,
    &definition,
    FlowRecordObservation {
      outcome: key("publication_blocked"),
      payload: FlowPayload::new(&schema, serde_json::json!(false)).unwrap(),
      producer: attempt.execution().clone(),
      observed_at,
    },
  )
  .unwrap();
  finish.append.flow.completions.push(
    record
      .completion(
        &attempt,
        &definition,
        FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
        BudgetUsage::default(),
        observed_at,
      )
      .unwrap(),
  );
  finish.append.flow.data.records.push(record.clone());
  finish.release_publication_write = Some(write);
  let mut foreign = finish.clone();
  foreign.release_publication_write = Some(octacity_server_store::FactoryPublicationWriteClaim {
    reservation_id: digest(99),
    ..write
  });
  let rejected = store.commit_factory_run_transition(foreign).await;
  let before = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert_eq!(before.run.version(), snapshot.run.version());
  assert!(before.flow.completions.is_empty());
  assert!(
    store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  store.commit_factory_run_transition(finish).await.unwrap();
  assert!(matches!(
    rejected,
    Err(octacity_server_store::StoreError::Conflict { .. })
  ));
  let after = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert!(after.flow.data.records.contains(&record));
  assert!(
    !store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_upgrade_requires_read_back_for_an_unresolved_old_attempt() {
  use octacity_server_store::ClaimFactoryRuns;
  use octacity_server_store_postgres::{MIGRATOR, migrate, run_migrator};

  let database = TestDatabase::empty().await;
  let previous = sqlx::migrate::Migrator::with_migrations(
    MIGRATOR
      .iter()
      .filter(|migration| migration.version < 169 || migration.version == 171)
      .cloned()
      .collect(),
  );
  run_migrator(&database.pool, &previous).await.unwrap();
  let origin = database.database_time_millis().await + 60_000;
  // A legacy adapter could have sent POST with no durable write marker or receipt.
  let (_, _, old, _, _, _, attempt) = start_publication_attempt(&database, origin, 100).await;

  migrate(&database.pool).await.unwrap();
  let store = PostgresStore::new(database.pool.clone());
  let resumed_at = time(origin + 101);
  let replacement = store
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), resumed_at, time(origin + 500), 1).unwrap())
    .await
    .unwrap()
    .remove(0);
  assert_eq!(replacement.run_id, old.run_id);
  assert!(
    store
      .factory_publication_write_reserved(old.run_id, old.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  let successor = octacity_server_store::FactoryPublicationWriteClaim {
    fence: replacement.record.claim.fence(),
    observed_at: resumed_at,
    ..old
  };
  assert_eq!(
    store
      .reserve_factory_publication_write(successor, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::AlreadyReserved
  );
  let snapshot = store.factory_run_snapshot(successor.run_id).await.unwrap();
  let release = publication_release_transition(
    &snapshot,
    &replacement.record,
    successor,
    time(origin + 102),
    octacity_server_store::FactoryActionRecovery {
      write_ruled_out: true,
      ..FlowResultRejection::PublicationUnconfirmed.into()
    },
  );
  assert!(matches!(
    store.commit_factory_run_transition(release).await,
    Err(octacity_server_store::StoreError::Conflict { .. })
  ));
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_reservation_lookup_returns_at_the_deadline_while_the_table_is_locked() {
  use octacity_server_store::StoreError;
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, _, write, _, _, _, _) = start_publication_attempt(&database, origin, 20_000).await;
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("LOCK TABLE factory_publication_write_reservations IN ACCESS EXCLUSIVE MODE")
    .execute(&mut *blocker)
    .await
    .unwrap();
  let expires_at = time(database.database_time_millis().await + 250);
  let result = tokio::time::timeout(
    Duration::from_secs(2),
    store.factory_publication_write_reserved(write.run_id, write.attempt_id, expires_at),
  )
  .await;
  blocker.rollback().await.unwrap();
  assert!(matches!(result, Ok(Err(StoreError::Unavailable))), "{result:?}");
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_reservation_reports_no_dispatch_when_checkout_reaches_the_deadline() {
  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (_, _, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 20_000).await;
  let pool = octacity_server_store_postgres::factory_pool_options()
    .max_connections(1)
    .connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let occupied = pool.acquire().await.unwrap();
  let store = PostgresStore::new(pool.clone());
  let expires_at = time(database.database_time_millis().await + 250);
  let result = store.reserve_factory_publication_write(write, expires_at).await;
  drop(occupied);
  assert_eq!(result.unwrap(), FactoryPublicationReservation::NotDispatched);
  assert!(
    !store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_reservation_returns_at_the_deadline_while_the_run_is_locked() {
  use octacity_server_store::StoreError;
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 1_500).await;
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
    .bind(write.run_id.as_uuid())
    .execute(&mut *blocker)
    .await
    .unwrap();
  let reserved = tokio::time::timeout(
    Duration::from_secs(3),
    store.reserve_factory_publication_write(write, claim.claim.expires_at()),
  )
  .await;
  blocker.rollback().await.unwrap();
  assert!(matches!(reserved, Ok(Err(StoreError::Unavailable))), "{reserved:?}");
  assert!(
    !store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_reservation_rechecks_lease_after_waiting_for_the_run_lock() {
  use octacity_server_store::{ClaimFactoryRuns, StoreError};

  let database = TestDatabase::migrated().await;
  let now = database.database_time_millis().await;
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, now, 3000).await;
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
    .bind(write.run_id.as_uuid())
    .execute(&mut *blocker)
    .await
    .unwrap();
  let until = claim.claim.expires_at().unix_millis();
  let (reserved, released) = tokio::join!(
    store.reserve_factory_publication_write(write, attempt.deadline()),
    database.release_blocker_at(blocker, until + 1, None),
  );
  released.unwrap();
  assert!(matches!(reserved, Err(StoreError::Conflict { .. })));
  assert!(
    !store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  let next = store
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(until + 1), time(until + 10_000), 1).unwrap())
    .await
    .unwrap()
    .remove(0)
    .record;
  assert_eq!(
    store
      .reserve_factory_publication_write(
        octacity_server_store::FactoryPublicationWriteClaim {
          fence: next.claim.fence(),
          observed_at: time(until + 1),
          ..write
        },
        attempt.deadline(),
      )
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_reservation_release_commits_the_provider_cooldown_atomically() {
  use octacity_server_store::{ClaimFactoryRuns, FactoryActionRecovery};

  let database = TestDatabase::migrated().await;
  // Give synthetic ticks a live lease throughout the test, independently of CI speed.
  let origin = database.database_time_millis().await + 60_000;
  let time = |offset| super::time(origin + offset);
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 100).await;
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    retry_at: Some(time(25)),
    ..FlowResultRejection::PublicationUnconfirmed.into()
  };
  let waiting = publication_release_transition(&snapshot, &claim, write, time(12), recovery.clone());
  assert!(
    matches!(
      store.commit_factory_run_transition(waiting.clone()).await,
      Err(octacity_server_store::StoreError::InvalidInput { .. })
    ),
    "a cooldown without proof that the PR request was never sent must not clear its reservation"
  );
  let unchanged = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert!(unchanged.action_recovery(write.attempt_id).is_none());
  assert!(
    store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  let proven = FactoryActionRecovery {
    write_ruled_out: true,
    ..recovery
  };
  let waiting = publication_release_transition(&snapshot, &claim, write, time(12), proven.clone());

  // Fail the transition after it has started mutating the Run.
  sqlx::query(
    "CREATE FUNCTION fail_publication_checkpoint() RETURNS trigger LANGUAGE plpgsql AS
    $$ BEGIN RAISE EXCEPTION 'checkpoint interrupted'; END; $$",
  )
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query(
    "CREATE CONSTRAINT TRIGGER fail_publication_checkpoint AFTER UPDATE ON factory_runs
    DEFERRABLE INITIALLY DEFERRED
    FOR EACH ROW EXECUTE FUNCTION fail_publication_checkpoint()",
  )
  .execute(&database.pool)
  .await
  .unwrap();
  assert!(store.commit_factory_run_transition(waiting.clone()).await.is_err());
  assert!(
    store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  let unchanged = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert!(unchanged.action_recovery(write.attempt_id).is_none());
  sqlx::query("DROP TRIGGER fail_publication_checkpoint ON factory_runs")
    .execute(&database.pool)
    .await
    .unwrap();

  store.commit_factory_run_transition(waiting).await.unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  assert!(
    !restarted
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  let claim_at = |now| ClaimFactoryRuns::new(key("replacement"), time(now), time(90), 1).unwrap();
  assert!(restarted.claim_factory_runs(claim_at(24)).await.unwrap().is_empty());
  let replacement = restarted
    .claim_factory_runs(claim_at(25))
    .await
    .unwrap()
    .remove(0)
    .record;
  let current = octacity_server_store::FactoryPublicationWriteClaim {
    reservation_id: digest(43),
    fence: replacement.claim.fence(),
    observed_at: time(25),
    ..write
  };
  assert_eq!(
    restarted
      .reserve_factory_publication_write(current, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  let stale = octacity_server_store::FactoryPublicationWriteClaim {
    reservation_id: write.reservation_id,
    ..current
  };
  let snapshot = restarted.factory_run_snapshot(write.run_id).await.unwrap();
  let release = publication_release_transition(&snapshot, &replacement, stale, time(26), proven);
  assert!(matches!(
    restarted.commit_factory_run_transition(release).await,
    Err(octacity_server_store::StoreError::Conflict { .. })
  ));
  assert!(
    restarted
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_pre_dispatch_timeout_can_settle_after_the_attempt_under_a_live_lease() {
  use octacity_server_store::{FactoryActionRecovery, FactoryPublicationWriteClaim, StoreError};

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await + 60_000;
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 12_000).await;
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  let late = FactoryPublicationWriteClaim {
    observed_at: attempt.deadline(),
    ..write
  };
  assert!(matches!(
    store.reserve_factory_publication_write(late, attempt.deadline()).await,
    Err(StoreError::Conflict { .. })
  ));
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    write_ruled_out: true,
    ..FlowResultRejection::PublicationTimedOut {
      phase: FactoryPublicationPhase::PrepareCandidate,
    }
    .into()
  };
  let waiting = publication_release_transition(&snapshot, &claim, late, late.observed_at, recovery.clone());
  store.commit_factory_run_transition(waiting).await.unwrap();
  let retained = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert_eq!(retained.action_recovery(attempt.id()), Some(&recovery));
  assert!(
    !store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_cannot_commit_a_receipt_after_its_lease_expires_behind_a_lock() {
  assert_publication_confirmation_rejects_late_settlement(ConfirmationSettlement::ImmediateReceipt).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_after_restart_keeps_the_attempt_deadline() {
  assert_publication_confirmation_rejects_late_settlement(ConfirmationSettlement::ResumedReceipt).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_after_restart_cannot_record_a_late_flow_failure() {
  assert_publication_confirmation_rejects_late_settlement(ConfirmationSettlement::ResumedFailure).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_stop_after_attempt_expiry_requires_a_live_lease() {
  assert_publication_confirmation_rejects_late_settlement(ConfirmationSettlement::ResumedStop).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_pool_keeps_the_operator_lock_timeout() {
  let database = TestDatabase::empty().await;
  let mut first = database.pool.acquire().await.unwrap();
  let mut second = database.pool.acquire().await.unwrap();
  for connection in [&mut first, &mut second] {
    let unchanged: bool = sqlx::query_scalar("SELECT setting = reset_val FROM pg_settings WHERE name = 'lock_timeout'")
      .fetch_one(&mut **connection)
      .await
      .unwrap();
    assert!(unchanged, "the shared session must keep the operator's lock timeout");
  }
  drop((first, second));
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_yields_without_waiting_for_run_locks() {
  use octacity_server_store::StoreError;
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, _) = start_publication_attempt(&database, origin, 20_000).await;
  let version = store.factory_run_snapshot(write.run_id).await.unwrap().run.version();
  for lock in [
    "SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE",
    "SELECT run_id FROM factory_run_current WHERE run_id = $1 FOR UPDATE",
  ] {
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query(lock)
      .bind(write.run_id.as_uuid())
      .execute(&mut *blocker)
      .await
      .unwrap();
    let result = tokio::time::timeout(
      Duration::from_secs(2),
      store.yield_factory_run_claim(write.run_id, version, claim.id, time(origin + 12)),
    )
    .await;
    blocker.rollback().await.unwrap();
    assert!(
      matches!(result, Ok(Err(StoreError::Conflict { .. }))),
      "{lock}: {result:?}"
    );
    let retained = store.factory_run_snapshot(write.run_id).await.unwrap();
    assert_eq!(retained.current_claim.as_ref().map(|record| record.id), Some(claim.id));
  }
  for lock in [
    "LOCK TABLE factory_runs IN ACCESS EXCLUSIVE MODE",
    "LOCK TABLE factory_runs IN SHARE MODE",
  ] {
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query(lock).execute(&mut *blocker).await.unwrap();
    let result = tokio::time::timeout(
      Duration::from_secs(2),
      store.yield_factory_run_claim(write.run_id, version, claim.id, time(origin + 12)),
    )
    .await;
    blocker.rollback().await.unwrap();
    assert!(
      matches!(result, Ok(Err(StoreError::Conflict { .. } | StoreError::Unavailable))),
      "{lock}: {result:?}"
    );
    let retained = store.factory_run_snapshot(write.run_id).await.unwrap();
    assert_eq!(retained.current_claim.as_ref().map(|record| record.id), Some(claim.id));
  }
  let busy_pool = octacity_server_store_postgres::factory_pool_options()
    .max_connections(1)
    .connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let busy_store = PostgresStore::new(busy_pool.clone());
  let occupied = busy_pool.acquire().await.unwrap();
  let busy = tokio::time::timeout(
    Duration::from_secs(2),
    busy_store.yield_factory_run_claim(write.run_id, version, claim.id, time(origin + 12)),
  )
  .await;
  assert!(matches!(busy, Ok(Err(StoreError::Unavailable))), "{busy:?}");
  drop(occupied);
  busy_pool.close().await;
  store
    .yield_factory_run_claim(write.run_id, version, claim.id, time(origin + 12))
    .await
    .unwrap();
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert!(snapshot.current_claim.is_none());
  assert_eq!(snapshot.run.version(), version);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_reuses_its_connection_after_contention() {
  use octacity_server_store::{ClaimFactoryRun, StoreError};
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, _) = start_publication_attempt(&database, origin, 20_000).await;
  let version = store.factory_run_snapshot(write.run_id).await.unwrap().run.version();
  let pool = octacity_server_store_postgres::factory_pool_options()
    .max_connections(1)
    .connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let backend: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
    .fetch_one(&pool)
    .await
    .unwrap();
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
    .bind(write.run_id.as_uuid())
    .execute(&mut *blocker)
    .await
    .unwrap();
  tokio::time::timeout(Duration::from_secs(2), async {
    while pool.num_idle() == 0 {
      tokio::task::yield_now().await;
    }
  })
  .await
  .unwrap();
  let contender = PostgresStore::new(pool.clone());
  let yielded = contender
    .yield_factory_run_claim(write.run_id, version, claim.id, time(origin + 12))
    .await;
  assert!(matches!(yielded, Err(StoreError::Conflict { .. })), "{yielded:?}");
  let next_backend: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
    .fetch_one(&pool)
    .await
    .unwrap();
  let fast = ClaimFactoryRun::for_publication_confirmation(
    write.run_id,
    version,
    &key("confirmation"),
    time(origin + 13),
    time(origin + 8_000),
  )
  .unwrap();
  let acquired = contender
    .try_claim_publication_confirmation(fast, Duration::from_secs(2))
    .await;
  assert!(matches!(acquired, Err(StoreError::Conflict { .. })), "{acquired:?}");
  let after_acquisition: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
    .fetch_one(&pool)
    .await
    .unwrap();
  blocker.rollback().await.unwrap();
  assert_eq!(
    next_backend, backend,
    "expected contention must not replace the connection"
  );
  assert_eq!(
    after_acquisition, backend,
    "expected claim contention must not replace the connection"
  );
  let current = store.factory_run_snapshot(write.run_id).await.unwrap();
  let mut stale = testing::factory_flow_contract_transition(&current, &claim, origin + 14);
  stale.claim_id = digest(99);
  let rejected = contender.commit_factory_run_transition(stale).await;
  assert!(matches!(rejected, Err(StoreError::Conflict { .. })), "{rejected:?}");
  let after_transition: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
    .fetch_one(&pool)
    .await
    .unwrap();
  assert_eq!(
    after_transition, backend,
    "a rejected transition must return its connection"
  );
  assert_eq!(
    contender
      .factory_run_snapshot(write.run_id)
      .await
      .unwrap()
      .current_claim,
    Some(claim)
  );
  pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_fallback_bounds_only_the_run_transaction() {
  use octacity_server_store::StoreError;
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, _) = start_publication_attempt(&database, origin, 20_000).await;
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let transition = testing::factory_flow_contract_transition(&snapshot, &claim, origin + 12);
  let pool = pool_without_disconnect_polling(&database).await;
  let store = PostgresStore::new(pool.clone());
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
    .bind(write.run_id.as_uuid())
    .execute(&mut *blocker)
    .await
    .unwrap();
  let result = tokio::time::timeout(
    Duration::from_secs(7),
    store.commit_factory_run_transition(transition.clone()),
  )
  .await;
  assert!(matches!(result, Ok(Err(StoreError::Unavailable))), "{result:?}");
  let lock_timeout: String = sqlx::query_scalar("SHOW lock_timeout").fetch_one(&pool).await.unwrap();
  assert_eq!(lock_timeout, "0");
  blocker.rollback().await.unwrap();
  store.commit_factory_run_transition(transition).await.unwrap();
  let lock_timeout: String = sqlx::query_scalar("SHOW lock_timeout").fetch_one(&pool).await.unwrap();
  assert_eq!(lock_timeout, "0");
  pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_fallback_bounds_the_write_reservation() {
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (_, _, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 20_000).await;
  let pool = pool_without_disconnect_polling(&database).await;
  let store = PostgresStore::new(pool.clone());
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE")
    .bind(write.run_id.as_uuid())
    .execute(&mut *blocker)
    .await
    .unwrap();
  let result = tokio::time::timeout(
    Duration::from_secs(7),
    store.reserve_factory_publication_write(write, attempt.deadline()),
  )
  .await;
  blocker.rollback().await.unwrap();
  assert!(
    matches!(result, Ok(Ok(FactoryPublicationReservation::NotDispatched))),
    "a reported rollback must retain definite no-dispatch evidence: {result:?}"
  );
  assert!(
    !store
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  let lock_timeout: String = sqlx::query_scalar("SHOW lock_timeout").fetch_one(&pool).await.unwrap();
  assert_eq!(lock_timeout, "0");
  pool.close().await;
  database.cleanup().await;
}

async fn pool_without_disconnect_polling(database: &TestDatabase) -> sqlx::PgPool {
  // Exercise the fallback even on PostgreSQL builds that support disconnect polling.
  sqlx::postgres::PgPoolOptions::new()
    .max_connections(1)
    .connect_with(
      (*database.pool.connect_options())
        .clone()
        .options([("client_connection_check_interval", "0"), ("lock_timeout", "0")]),
    )
    .await
    .unwrap()
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_claim_batch_ignores_an_unreadable_deadline_hint() {
  use octacity_server_store::{ClaimFactoryRuns, FactoryActionRecovery, FactoryPublicationWrite};

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await;
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 9_000).await;
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    accepted_write: Some(FactoryPublicationWrite {
      review_identity: Some(FactorySafeText::new("23").unwrap()),
    }),
    ..FlowResultRejection::PublicationUnconfirmed.into()
  };
  let mut waiting = publication_release_transition(&snapshot, &claim, write, time(origin + 12), recovery);
  waiting.release_publication_write = None;
  store.commit_factory_run_transition(waiting).await.unwrap();
  let mut neighbor = testing::factory_node_journal_contract_fixture().admission;
  let work = &neighbor.work;
  neighbor.work = WorkEnvelope::new(
    work.id(),
    work.configuration().clone(),
    ExternalWorkIdentity::new("neighboring-ticket").unwrap(),
    work.subject().clone(),
    work.artifacts().clone(),
    WorkClassification::new(work.priority(), work.risk(), work.metadata().clone()),
  )
  .unwrap();
  seed_projection_admission(&database, &neighbor).await;
  assert!(
    store
      .factory_run_snapshot(neighbor.run.id())
      .await
      .unwrap()
      .current_claim
      .is_none()
  );

  // PostgreSQL accepts a nested deadline that exceeds serde_json's decoder depth.
  sqlx::query(
    "UPDATE factory_node_attempts SET node_attempt = \
     jsonb_build_object('deadline', (repeat('[', 129) || '0' || repeat(']', 129))::jsonb) WHERE id = $1",
  )
  .bind(attempt.id().as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  let batch = store
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(origin + 13), time(origin + 8_000), 2).unwrap())
    .await
    .expect("one unreadable attempt must not roll back neighboring claims");
  assert_eq!(batch.len(), 2);
  let unreadable = batch.iter().find(|claimed| claimed.run_id == write.run_id).unwrap();
  assert_eq!(unreadable.publication_confirmation_deadline, None);
  assert!(store.factory_run_snapshot(write.run_id).await.is_err());
  let healthy = batch
    .iter()
    .find(|claimed| claimed.run_id == neighbor.run.id())
    .unwrap();
  let snapshot = store.factory_run_snapshot(healthy.run_id).await.unwrap();
  assert_eq!(snapshot.current_claim, Some(healthy.record.clone()));
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_cancellation_releases_the_configuration_lock() {
  use octacity_server_store::{ClaimFactoryRun, FactoryActionRecovery, FactoryPublicationWrite};
  use std::time::Duration;

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await - 1_000;
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 9_000).await;
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    accepted_write: Some(FactoryPublicationWrite {
      review_identity: Some(FactorySafeText::new("23").unwrap()),
    }),
    ..FlowResultRejection::PublicationUnconfirmed.into()
  };
  let mut waiting =
    publication_release_transition(&snapshot, &claim, write, super::time(origin + 12), recovery.clone());
  waiting.release_publication_write = None;
  let version = store.commit_factory_run_transition(waiting).await.unwrap().version;
  let fast_claim = ClaimFactoryRun::for_publication_confirmation(
    write.run_id,
    version,
    &key("worker"),
    super::time(origin + 12),
    attempt.deadline(),
  )
  .unwrap();
  let fast_claim = store
    .try_claim_publication_confirmation(fast_claim, Duration::from_secs(2))
    .await
    .unwrap()
    .record;
  let resumed = store.factory_run_snapshot(write.run_id).await.unwrap();
  let transition = testing::factory_flow_contract_transition(&resumed, &fast_claim, origin + 13);

  let mut blocker = database.pool.begin().await.unwrap();
  let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid() FROM factory_runs WHERE id = $1 FOR UPDATE")
    .bind(write.run_id.as_uuid())
    .fetch_one(&mut *blocker)
    .await
    .unwrap();
  tokio::select! {
    _ = database.wait_for_blocked_backend(pid) => {}
    result = store.commit_factory_run_transition(transition) => panic!("write must wait for the Run row: {result:?}"),
  }
  // The Run is still locked. Another Run on the same configuration must be able to acquire its configuration lock.
  let available = tokio::time::timeout(Duration::from_secs(5), async {
    loop {
      let available = sqlx::query_scalar::<_, i32>(
        "SELECT 1 FROM factory_configuration_versions configuration JOIN factory_runs run \
         ON run.factory_configuration_id = configuration.factory_configuration_id \
         AND run.factory_configuration_version = configuration.version WHERE run.id = $1 \
         FOR UPDATE OF configuration SKIP LOCKED",
      )
      .bind(write.run_id.as_uuid())
      .fetch_optional(&database.pool)
      .await
      .unwrap();
      if available.is_some() {
        break;
      }
      tokio::time::sleep(Duration::from_millis(20)).await;
    }
  })
  .await;
  blocker.rollback().await.unwrap();
  available.expect("abandoning confirmation must release the configuration lock while the Run stays blocked");
  assert_eq!(
    store
      .factory_run_snapshot(write.run_id)
      .await
      .unwrap()
      .action_recovery(attempt.id()),
    Some(&recovery)
  );
  database.cleanup().await;
}

enum ConfirmationSettlement {
  ImmediateReceipt,
  ResumedReceipt,
  ResumedFailure,
  ResumedStop,
}

async fn assert_publication_confirmation_rejects_late_settlement(settlement: ConfirmationSettlement) {
  use octacity_server_store::{
    ClaimFactoryRun, ClaimFactoryRuns, FactoryActionRecovery, FactoryFlowFailure, FactoryFlowFailurePhase,
    FactoryPublicationWrite, StoreError,
  };

  let database = TestDatabase::migrated().await;
  let stop = matches!(settlement, ConfirmationSettlement::ResumedStop);
  let origin = database.database_time_millis().await - if stop { 10_000 } else { 6_000 };
  let time = |offset| super::time(origin + offset);
  let lease_millis = if stop { 20_000 } else { 9_000 };
  let (store, claim, write, definition, schema, _, attempt) =
    start_publication_attempt(&database, origin, lease_millis).await;
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    accepted_write: Some(FactoryPublicationWrite {
      review_identity: Some(FactorySafeText::new("23").unwrap()),
    }),
    ..FlowResultRejection::PublicationUnconfirmed.into()
  };
  let mut waiting = publication_release_transition(&snapshot, &claim, write, time(12), recovery.clone());
  waiting.release_publication_write = None;
  let version = store.commit_factory_run_transition(waiting).await.unwrap().version;

  let store = PostgresStore::new(database.pool.clone());
  let (successor, cutoff, observed_at) = if stop {
    // The restarted worker settles an already expired attempt. A fast confirmation
    // cannot run at this point, and the replacement gets a lease from the DB clock.
    let now = database.database_time_millis().await;
    let cutoff = now + 2_000;
    let observed_at = super::time(now);
    assert!(observed_at >= attempt.deadline());
    let request = ClaimFactoryRuns::new(key("replacement"), observed_at, super::time(cutoff), 1).unwrap();
    let replacement = store.claim_factory_runs(request).await.unwrap().remove(0);
    assert_eq!(replacement.publication_confirmation_deadline, Some(attempt.deadline()));
    (replacement.record, cutoff, observed_at)
  } else {
    let restart = !matches!(settlement, ConfirmationSettlement::ImmediateReceipt);
    let cutoff = if restart {
      attempt.deadline().unix_millis()
    } else {
      database.database_time_millis().await + 1_500
    };
    let request = ClaimFactoryRun::for_publication_confirmation(
      write.run_id,
      version,
      &key("worker"),
      time(12),
      super::time(cutoff),
    )
    .unwrap();
    let fast_claim = store
      .try_claim_publication_confirmation(request, std::time::Duration::from_secs(2))
      .await
      .unwrap()
      .record;
    let successor = if restart {
      let request = ClaimFactoryRuns::new(key("replacement"), time(13), super::time(cutoff + 5_000), 1).unwrap();
      let replacement = store.claim_factory_runs(request).await.unwrap().remove(0);
      assert_eq!(replacement.publication_confirmation_deadline, Some(attempt.deadline()));
      assert_ne!(replacement.record.id, fast_claim.id);
      replacement.record
    } else {
      fast_claim
    };
    (successor, cutoff, time(13))
  };
  let resumed = store.factory_run_snapshot(write.run_id).await.unwrap();
  let mut finish = testing::factory_flow_contract_transition(&resumed, &successor, observed_at.unix_millis());
  let node_stop = |claim: &octacity_server_store::FactoryRunClaimRecord, observed_at| {
    FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
      FlowNodeStopReason::ExecutionFailed,
      observed_at,
      BudgetUsage::default(),
      None,
    )
    .unwrap()
    .with_rejection(Some(FlowResultRejection::PublicationUnconfirmed))
    .unwrap()
  };
  if stop || matches!(settlement, ConfirmationSettlement::ResumedFailure) {
    finish.next_run = FactoryRun::restore(
      resumed.run.id(),
      resumed.run.configuration().clone(),
      &resumed.work,
      resumed.run.subject().clone(),
      FactoryRunState::Stopped,
      finish.next_run.version(),
    )
    .unwrap();
  }
  if stop {
    finish.append.flow.data.stops.push(node_stop(&successor, observed_at));
  } else if matches!(settlement, ConfirmationSettlement::ResumedFailure) {
    finish.lifecycle_checkpoint.flow_failure = Some(FactoryFlowFailure {
      flow_run_id: attempt.flow_run_id(),
      cycle_id: attempt.workflow_cycle_id(),
      node: Some(attempt.node_key().clone()),
      phase: FactoryFlowFailurePhase::NodeExecution,
      reason: None,
    });
    finish
      .lifecycle_checkpoint
      .recovering_actions
      .insert(attempt.id(), recovery.clone());
  } else {
    let record = FlowNodeRecord::new(
      &resumed.flow.data.inputs[0],
      &attempt,
      &definition,
      FlowRecordObservation {
        outcome: key("published"),
        payload: FlowPayload::new(&schema, serde_json::json!(true)).unwrap(),
        producer: attempt.execution().clone(),
        observed_at: time(13),
      },
    )
    .unwrap();
    let completion = record
      .completion(
        &attempt,
        &definition,
        FactoryClaimOwnership::new(successor.owner.clone(), successor.claim),
        BudgetUsage::default(),
        time(13),
      )
      .unwrap();
    finish.append.flow.completions.push(completion);
    finish.append.flow.data.records.push(record);
  }

  let blocked_relation = match settlement {
    ConfirmationSettlement::ImmediateReceipt => Some("LOCK TABLE factory_node_attempts IN ACCESS EXCLUSIVE MODE"),
    ConfirmationSettlement::ResumedStop => Some("LOCK TABLE factory_flow_records IN ACCESS EXCLUSIVE MODE"),
    _ => None,
  };
  let history_lock = if let Some(lock) = blocked_relation {
    let mut history = database.pool.begin().await.unwrap();
    sqlx::query(lock).execute(&mut *history).await.unwrap();
    Some(history)
  } else {
    None
  };
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT 1 FROM factory_configuration_versions configuration JOIN factory_runs run ON run.factory_configuration_id = configuration.factory_configuration_id AND run.factory_configuration_version = configuration.version WHERE run.id = $1 FOR UPDATE OF configuration")
    .bind(write.run_id.as_uuid()).execute(&mut *blocker).await.unwrap();
  let release = database.release_blocker_at(blocker, cutoff + 1, None);
  let settle = store.commit_factory_run_transition(finish.clone());
  let result = if let Some(history) = history_lock {
    let (result, released) = tokio::join!(tokio::time::timeout(std::time::Duration::from_secs(5), settle), release);
    released.unwrap();
    history.rollback().await.unwrap();
    result.expect("an expired claim must conflict without accessing the locked history")
  } else {
    let (result, released) = tokio::join!(settle, release);
    released.unwrap();
    result
  };
  assert!(matches!(result, Err(StoreError::Conflict { .. })), "{result:?}");
  let retained = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert!(retained.flow.completions.is_empty());
  assert!(retained.flow.data.stops.is_empty());
  assert_ne!(retained.run.state(), FactoryRunState::Stopped);
  assert_eq!(retained.action_recovery(attempt.id()), Some(&recovery));
  if stop {
    let observed_at = super::time(database.database_time_millis().await);
    let request = ClaimFactoryRuns::new(
      key("live-successor"),
      observed_at,
      super::time(observed_at.unix_millis() + 30_000),
      1,
    )
    .unwrap();
    let next = store.claim_factory_runs(request).await.unwrap().remove(0).record;
    let mut settle = testing::factory_flow_contract_transition(&retained, &next, observed_at.unix_millis());
    settle.next_run = finish.next_run;
    settle.append.flow.data.stops.push(node_stop(&next, observed_at));
    store.commit_factory_run_transition(settle).await.unwrap();
    let settled = store.factory_run_snapshot(write.run_id).await.unwrap();
    assert_eq!(settled.run.state(), FactoryRunState::Stopped);
    assert_eq!(settled.flow.data.stops.len(), 1);
  }
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_declines_contended_and_expired_claims_without_hiding_the_ack() {
  use octacity_server_store::{ClaimFactoryRuns, FactoryActionRecovery, FactoryPublicationWrite, StoreError};

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await + 60_000;
  let time = |offset| super::time(origin + offset);
  let (store, claim, write, _, _, _, attempt) = start_publication_attempt(&database, origin, 9_000).await;
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    accepted_write: Some(FactoryPublicationWrite {
      review_identity: Some(FactorySafeText::new("23").unwrap()),
    }),
    ..FlowResultRejection::PublicationUnconfirmed.into()
  };
  let mut waiting = publication_release_transition(&snapshot, &claim, write, time(12), recovery.clone());
  waiting.release_publication_write = None;
  let version = store.commit_factory_run_transition(waiting).await.unwrap().version;
  let request = |deadline| {
    octacity_server_store::ClaimFactoryRun::for_publication_confirmation(
      write.run_id,
      version,
      &key("worker"),
      time(12),
      deadline,
    )
    .unwrap()
  };
  for lock in [
    "SELECT id FROM factory_runs WHERE id = $1 FOR UPDATE",
    "SELECT run_id FROM factory_run_current WHERE run_id = $1 FOR UPDATE",
  ] {
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query(lock)
      .bind(write.run_id.as_uuid())
      .execute(&mut *blocker)
      .await
      .unwrap();
    let result = tokio::time::timeout(
      std::time::Duration::from_secs(2),
      store.try_claim_publication_confirmation(request(attempt.deadline()), std::time::Duration::from_secs(5)),
    )
    .await;
    blocker.rollback().await.unwrap();
    assert!(
      matches!(result, Ok(Err(StoreError::Conflict { .. }))),
      "{lock}: {result:?}"
    );
  }
  let database_now = database.database_time_millis().await;
  let expired = octacity_server_store::ClaimFactoryRun::for_publication_confirmation(
    write.run_id,
    version,
    &key("worker"),
    super::time(database_now - 1),
    super::time(database_now),
  )
  .unwrap();
  assert!(matches!(
    store
      .try_claim_publication_confirmation(expired, std::time::Duration::from_secs(5))
      .await,
    Err(StoreError::Conflict { .. })
  ));
  let retained = store.factory_run_snapshot(write.run_id).await.unwrap();
  assert!(retained.current_claim.is_none());
  assert_eq!(retained.action_recovery(attempt.id()), Some(&recovery));
  let timeout = std::time::Duration::from_secs(5);
  let successor = request(attempt.deadline());
  // Lose the reply after the commit and restart with a different process owner before expiry.
  store
    .try_claim_publication_confirmation(successor.clone(), timeout)
    .await
    .unwrap();
  let restarted = PostgresStore::new(database.pool.clone());
  let mut recovered = restarted
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(3_000), time(8_000), 1).unwrap())
    .await
    .unwrap();
  assert_eq!(
    recovered.len(),
    1,
    "another process must be able to confirm the PR before the attempt expires"
  );
  let recovered = recovered.remove(0);
  assert_ne!(recovered.record.id, successor.record.id);
  let retained = restarted.factory_run_snapshot(write.run_id).await.unwrap();
  assert_eq!(retained.action_recovery(attempt.id()), Some(&recovery));
  assert!(
    restarted
      .factory_publication_write_reserved(write.run_id, write.attempt_id, attempt.deadline())
      .await
      .unwrap()
  );
  assert!(matches!(
    store
      .yield_factory_run_claim(write.run_id, version, successor.record.id, time(3_100))
      .await,
    Err(StoreError::Conflict { .. })
  ));
  store
    .yield_factory_run_claim(write.run_id, version, recovered.record.id, time(3_200))
    .await
    .unwrap();
  let next = store
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(3_500), time(8_500), 1).unwrap())
    .await
    .unwrap();
  assert_eq!(next[0].run_id, write.run_id);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_confirmation_projects_a_retained_ack_without_a_stale_pre_write_refusal() {
  use octacity_server_store::{FactoryActionRecovery, FactoryPublicationWrite};

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await + 60_000;
  let (store, claim, write, _, _, step, attempt) = start_publication_attempt(&database, origin, 100).await;
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    accepted_write: Some(FactoryPublicationWrite {
      review_identity: Some(FactorySafeText::new("23").unwrap()),
    }),
    ..FlowResultRejection::PublicationTimedOut {
      phase: FactoryPublicationPhase::ConfirmationWindow,
    }
    .into()
  };
  let mut waiting = publication_release_transition(&snapshot, &claim, write, super::time(origin + 12), recovery);
  waiting.release_publication_write = None;
  store.commit_factory_run_transition(waiting).await.unwrap();

  let restarted = PostgresStore::new(database.pool.clone());
  let summary = restarted
    .factory_run_summary(write.run_id, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(
    serde_json::to_value(summary.diagnostics).unwrap()["publication_recovery"],
    serde_json::json!({"node_attempt_id": attempt.id(), "node": step})
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_preparation_failure_refines_a_pre_write_timeout_after_restart() {
  for phase in [
    FactoryPublicationPhase::PrepareCandidate,
    FactoryPublicationPhase::ReadPullRequest,
    FactoryPublicationPhase::Adapter,
  ] {
    check_preparation_failure_after_pre_write_timeout(phase).await;
  }
}

async fn check_preparation_failure_after_pre_write_timeout(phase: FactoryPublicationPhase) {
  use octacity_server_factory::FactoryPublicationPreparationFailure;
  use octacity_server_store::{ClaimFactoryRuns, FactoryActionRecovery};

  let database = TestDatabase::migrated().await;
  let origin = database.database_time_millis().await + 60_000;
  let time = |offset| super::time(origin + offset);
  let (store, claim, write, _, _, step, attempt) = start_publication_attempt(&database, origin, 100).await;
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved,
  );
  let snapshot = store.factory_run_snapshot(write.run_id).await.unwrap();
  let first = FactoryActionRecovery {
    write_ruled_out: true,
    ..FlowResultRejection::PublicationTimedOut { phase }.into()
  };
  store
    .commit_factory_run_transition(publication_release_transition(
      &snapshot,
      &claim,
      write,
      time(12),
      first,
    ))
    .await
    .unwrap();

  let restarted = PostgresStore::new(database.pool.clone());
  let claim = restarted
    .claim_factory_runs(ClaimFactoryRuns::new(key("preparation-retry"), time(13), time(100), 1).unwrap())
    .await
    .unwrap()
    .remove(0)
    .record;
  let write = octacity_server_store::FactoryPublicationWriteClaim {
    fence: claim.claim.fence(),
    observed_at: time(13),
    ..write
  };
  assert_eq!(
    restarted
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved,
  );
  let snapshot = restarted.factory_run_snapshot(write.run_id).await.unwrap();
  let recovery = FactoryActionRecovery {
    write_ruled_out: true,
    ..FlowResultRejection::PublicationPreparationFailed {
      failure: FactoryPublicationPreparationFailure::DirectoryUnavailable,
    }
    .into()
  }
  .after(snapshot.action_recovery(attempt.id()).unwrap());
  restarted
    .commit_factory_run_transition(publication_release_transition(
      &snapshot,
      &claim,
      write,
      time(14),
      recovery,
    ))
    .await
    .unwrap();

  let summary = PostgresStore::new(database.pool.clone())
    .factory_run_summary(write.run_id, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(
    serde_json::to_value(summary.diagnostics).unwrap()["publication_recovery"],
    serde_json::json!({"node_attempt_id": attempt.id(), "node": step, "preparation_failure": "directory_unavailable"}),
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn waiting_publication_exposes_its_original_phase_after_restart() {
  use octacity_server_store::ClaimFactoryRuns;

  let database = TestDatabase::migrated().await;
  // Give synthetic ticks a live lease throughout the test, independently of CI speed.
  let origin = database.database_time_millis().await + 60_000;
  let time = |offset| super::time(origin + offset);
  let (store, claim, write, definition, schema, step, attempt) =
    start_publication_attempt(&database, origin, 100).await;
  let run = write.run_id;
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::Reserved
  );
  assert_eq!(
    store
      .reserve_factory_publication_write(write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::AlreadyReserved
  );

  let summary = store
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert!(
    serde_json::to_value(summary.diagnostics)
      .unwrap()
      .get("publication_recovery")
      .is_none()
  );
  let snapshot = store.factory_run_snapshot(run).await.unwrap();
  let mut waiting = testing::factory_flow_contract_transition(&snapshot, &claim, origin + 12);
  waiting.next_run = FactoryRun::restore(
    run,
    snapshot.run.configuration().clone(),
    &snapshot.work,
    snapshot.run.subject().clone(),
    FactoryRunState::Waiting,
    waiting.next_run.version(),
  )
  .unwrap();
  waiting.lifecycle_checkpoint.recovering_actions.insert(
    attempt.id(),
    octacity_server_store::FactoryActionRecovery {
      rejection: FlowResultRejection::PublicationTimedOut {
        phase: FactoryPublicationPhase::CreatePullRequest,
      },
      accepted_write: Some(octacity_server_store::FactoryPublicationWrite {
        review_identity: Some(FactorySafeText::new("23").unwrap()),
      }),
      write_may_have_applied: false,
      write_ruled_out: false,
      retry_at: Some(time(13)),
    },
  );
  store.commit_factory_run_transition(waiting).await.unwrap();

  let restarted = PostgresStore::new(database.pool.clone());
  let summary = restarted
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  assert_eq!(summary.state, FactoryRunState::Waiting);
  let wire = serde_json::to_value(summary.diagnostics).unwrap();
  assert_eq!(
    wire["publication_recovery"],
    serde_json::json!({
      "node_attempt_id": attempt.id(), "node": step, "phase": "create_pull_request"
    })
  );
  assert!(wire.get("execution_failure").is_none());

  let retained = restarted.factory_run_snapshot(run).await.unwrap();
  let version = retained.run.version();
  assert!(
    retained.current_claim.is_none(),
    "recovery must commit without a current lease"
  );
  assert_eq!(
    retained
      .action_recovery(attempt.id())
      .unwrap()
      .accepted_write
      .as_ref()
      .unwrap()
      .review_identity
      .as_ref()
      .unwrap()
      .as_str(),
    "23"
  );
  assert!(
    restarted
      .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(12), time(90), 1).unwrap())
      .await
      .unwrap()
      .is_empty()
  );
  let replacement = restarted
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(13), time(90), 1).unwrap())
    .await
    .unwrap()
    .remove(0)
    .record;
  assert!(
    restarted
      .factory_publication_write_reserved(run, attempt.id(), attempt.deadline())
      .await
      .unwrap()
  );
  let successor_write = octacity_server_store::FactoryPublicationWriteClaim {
    fence: replacement.claim.fence(),
    observed_at: time(13),
    ..write
  };
  assert_eq!(
    restarted
      .reserve_factory_publication_write(successor_write, attempt.deadline())
      .await
      .unwrap(),
    FactoryPublicationReservation::AlreadyReserved
  );
  restarted
    .yield_factory_run_claim(run, version, replacement.id, time(14))
    .await
    .unwrap();
  let yielded = restarted.factory_run_snapshot(run).await.unwrap();
  assert!(yielded.current_claim.is_none());
  assert_eq!(yielded.run.version(), version);
  assert_eq!(yielded.budgets, retained.budgets);
  assert_eq!(yielded.lifecycle_checkpoints, retained.lifecycle_checkpoints);
  let next = restarted
    .claim_factory_runs(ClaimFactoryRuns::new(key("replacement"), time(15), time(90), 1).unwrap())
    .await
    .unwrap()
    .remove(0)
    .record;
  assert!(matches!(
    restarted
      .yield_factory_run_claim(run, version, replacement.id, time(16))
      .await,
    Err(octacity_server_store::StoreError::Conflict { .. })
  ));
  let resumed = restarted.factory_run_snapshot(run).await.unwrap();
  assert_eq!(resumed.current_claim.as_ref(), Some(&next));
  let observed_at = time(16);
  let record = FlowNodeRecord::new(
    &resumed.flow.data.inputs[0],
    &attempt,
    &definition,
    FlowRecordObservation {
      outcome: key("published"),
      payload: FlowPayload::new(&schema, serde_json::json!(true)).unwrap(),
      producer: attempt.execution().clone(),
      observed_at,
    },
  )
  .unwrap();
  let completion = record
    .completion(
      &attempt,
      &definition,
      FactoryClaimOwnership::new(next.owner.clone(), next.claim),
      BudgetUsage::default(),
      observed_at,
    )
    .unwrap();
  let mut finish = testing::factory_flow_contract_transition(&resumed, &next, origin + 16);
  finish.append.flow.completions.push(completion.clone());
  finish.append.flow.data.records.push(record);
  restarted.commit_factory_run_transition(finish).await.unwrap();
  let completed = restarted.factory_run_snapshot(run).await.unwrap();
  assert_eq!(completed.flow.completions, vec![completion]);
  assert!(completed.recovering_action(attempt.id()).is_none());
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_publication_exposes_only_its_closed_reason_after_restart() {
  let database = TestDatabase::migrated().await;
  let schema = FlowDataSchema::new(
    key("factory.ticket-delivery.pull-request-blocked"),
    key("v1"),
    serde_json::from_value(serde_json::json!({"type":"object","fields":{
      "reason":{"required":true,"value":{"type":"enum","values":["validation_expired"]}},
      "private":{"required":true,"value":{"type":"string","min_bytes":1,"max_bytes":128}}
    }}))
    .unwrap(),
  )
  .unwrap();
  let mut fixture = failed_command_fixture(schema, false);
  fixture.observation = Some(serde_json::json!({"reason":"validation_expired","private":"private-publication-canary"}));
  let (store, repository) = seed_projection_admission(&database, &fixture.admission).await;
  let node = fixture.admission.flow.closure().definitions()[0]
    .nodes()
    .first()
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
  let run = fixture.admission.run.id();
  resolve_generic_node_journal(&store, run).await;
  let summary = restarted
    .factory_run_summary(run, FactoryRunListVisibility::all())
    .await
    .unwrap();
  let wire = serde_json::to_value(summary.diagnostics).unwrap();
  assert_eq!(wire["completion"]["publication_failure"], "validation_expired");
  assert!(!wire.to_string().contains("private-publication-canary"));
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
  let mut fixture = testing::factory_public_result_journal_fixture(schema, public, key("observed"));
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
