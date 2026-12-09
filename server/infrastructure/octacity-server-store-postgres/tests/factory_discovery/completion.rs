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
