use crate::*;
use factory::*;
use octacity_server_factory as factory;

#[allow(dead_code)] // Shared fixture consumers select different configured output contracts.
#[path = "../../../../../octacity-server-factory/src/flow_test_support.rs"]
mod fixtures;
use fixtures::*;

/// Immutable fixture shared by memory and PostgreSQL node-journal contracts.
#[derive(Clone)]
pub struct FactoryNodeJournalContractFixture {
  /// Optional verified safe facts used to exercise discovery over the common journal.
  pub discovery: Option<FlowDiscoveryFacts>,
  /// Optional typed check observation used by read-projection contracts.
  pub observation: Option<serde_json::Value>,
  /// Actual ordinary execution identities provided by the Build boundary.
  pub execution: FlowBuildExecution,
  /// Immutable Work and initial generic Flow admission.
  pub admission: PublishedFactoryAdmission,
  /// Exact observation data contract.
  pub schema: FlowDataSchema,
  /// Frozen input whose identity the attempt consumes.
  pub input: FlowNodeInput,
  /// First command/reasoning attempt under a bounded owner claim.
  pub attempt: NodeAttempt,
}
/// Constructs an unknown named node without a dedicated phase type.
#[must_use]
pub fn factory_node_journal_contract_fixture() -> FactoryNodeJournalContractFixture {
  factory_node_journal_contract_fixture_with_retries(0)
}

/// Retained node whose five-artifact request can exceed an ordinary worker ceiling.
#[must_use]
pub fn factory_output_capacity_journal_fixture() -> FactoryNodeJournalContractFixture {
  let work = work();
  let binding = binding(work.subject().project_id());
  let mut requested = serde_json::to_value(FactoryPermissionSet::deny_all()).unwrap();
  requested["outputs"] = serde_json::json!({"kinds":[binding.result_output.as_str()],
    "max_artifact_count":5, "max_artifact_bytes":1024, "max_report_count":1, "max_report_bytes":1024});
  journal_fixture(execution_fixture_with_permissions(
    FlowNodeKind::Reasoning,
    work,
    binding,
    None,
    serde_json::from_value(requested).unwrap(),
  ))
}

/// Historical admitted operation whose pinned Project ceiling excludes its plugin.
/// This intentionally represents state accepted before access compatibility checks.
#[must_use]
pub fn factory_access_conflict_journal_fixture() -> FactoryNodeJournalContractFixture {
  let work = work();
  let binding = binding(work.subject().project_id());
  let requested = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![binding.plugin.clone()],
    executables: vec![binding.tool.clone()],
    ..Default::default()
  })
  .unwrap();
  let (work, admitted, schema, input, attempt) =
    execution_fixture_with_permissions(FlowNodeKind::Reasoning, work, binding, None, requested);
  let profile = FactoryAccessProfile::publish(
    FactoryAccessProfileId::generate(),
    work.subject().project_id(),
    FactoryAccessProfileDefinition {
      name: FactoryText::new("Delivery").unwrap(),
      permissions: FactoryPermissionSet::deny_all(),
    },
  )
  .unwrap();
  let mut frozen = serde_json::to_value(&admitted).unwrap();
  frozen["access_profile"] = serde_json::to_value(profile).unwrap();
  let admitted: AdmittedFlow = serde_json::from_value(frozen).unwrap();
  admitted.validated().unwrap();
  journal_fixture((work, admitted, schema, input, attempt))
}

#[test]
fn execution_diagnostics_keep_the_admitted_access_profile_and_actual_resource_ceiling() {
  crate::test_support::run_ready(
    async {
      let mut grants = serde_json::to_value(FactoryPermissionSet::deny_all()).unwrap();
      grants["resources"] = serde_json::json!({"cpu_millis":1000,"memory_bytes":1048576,
      "disk_bytes":1048576,"process_count":256,"elapsed_millis":1000});
      grants["max_descendants"] = 255.into();
      let requested: FactoryPermissionSet = serde_json::from_value(grants.clone()).unwrap();
      grants["resources"]["process_count"] = 64.into();
      grants["max_descendants"] = 63.into();
      let original = work();
      let access = FactoryAccessProfile::publish(
        FactoryAccessProfileId::generate(),
        original.subject().project_id(),
        FactoryAccessProfileDefinition {
          name: FactoryText::new("Delivery").unwrap(),
          permissions: serde_json::from_value(grants).unwrap(),
        },
      )
      .unwrap();
      let mut fixture = journal_fixture(execution_fixture_with_permissions(
        FlowNodeKind::BuildCommand,
        original.clone(),
        binding(original.subject().project_id()),
        None,
        requested,
      ));
      let flow = &fixture.admission.flow;
      let choices = FactoryConfigurationChoices::try_new(FactoryConfigurationChoiceEntries {
        references: vec![
          FactoryReferenceChoice {
            kind: FactoryChoiceKind::AdmissionPolicy,
            alias: key("launch"),
            reference: reference("launch"),
          },
          FactoryReferenceChoice {
            kind: FactoryChoiceKind::PermissionCeiling,
            alias: key("access"),
            reference: reference("access"),
          },
        ],
        build_configurations: vec![],
      })
      .unwrap();
      let reference = fixture.admission.run.configuration();
      let configuration = FactoryConfiguration::publish(
        reference.id(),
        reference.version(),
        reference.project_id(),
        reference.definition_digest(),
        FactoryConfigurationDraft {
          admission_policy: key("launch").into(),
          permission_ceiling: key("access").into(),
          enabled: true,
          hard_budget: flow.limits().budget(),
          wip_limits: FactoryWipLimits::new(4, 4).unwrap(),
          flow: Some(
            FactoryFlowConfiguration::new(
              flow.closure().clone(),
              flow.limits().clone(),
              flow.data_schemas().to_vec(),
              Default::default(),
            )
            .unwrap(),
          ),
        },
        &choices,
      )
      .unwrap();
      fixture.admission.flow = fixture
        .admission
        .flow
        .clone()
        .with_access_profile(&configuration, access.clone())
        .unwrap();
      let store = crate::testing::InMemoryFactoryConfigurationStore::new();
      store
        .seed_factory_admission(
          fixture.admission.clone(),
          FactoryWorkSourceScope {
            source: key("manual"),
            security_scope: ManagementSecurityScope::trusted_network(),
          },
          FactoryDigest::from_bytes([1; 32]),
          crate::testing::management_mutation_with_request((), "diagnostic-admission").audit(),
        )
        .unwrap();
      let mut snapshot = store.factory_run_snapshot(fixture.admission.run.id()).await.unwrap();
      let intent = FlowBuildIntent::new(
        fixture.input.clone(),
        &snapshot.admitted_flow,
        fixture.attempt.clone(),
        BudgetUsage::default(),
        0,
      )
      .unwrap();
      let execution = FlowBuildExecution::new(
        &intent,
        octacity_server_domain::BuildId::generate(),
        octacity_server_domain::AttemptId::generate(),
        vec![octacity_server_domain::JobId::generate()],
      )
      .unwrap();
      snapshot.flow.attempts.push(fixture.attempt.clone());
      snapshot.flow.data.inputs.push(fixture.input);
      snapshot.flow.data.build_intents.push(intent);
      snapshot.flow.data.build_executions.push(execution.clone());
      let value =
        serde_json::to_value(FactoryExecutionFailureContext::from_snapshot(&snapshot, fixture.attempt.id()).unwrap())
          .unwrap();
      let process = value["limits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["resource"] == "process_count")
        .expect("a failed execution must expose its frozen process allocation");
      assert_eq!(process["requested"], 256);
      assert_eq!(process["effective"], 64);
      assert_eq!(process["sources"][0]["kind"], "access_profile");
      assert_eq!(process["sources"][0]["name"], "Delivery");
      assert_eq!(
        process["sources"][0]["reference"],
        serde_json::json!(access.reference())
      );
      assert_eq!(value["build_id"], serde_json::json!(execution.build_id()));
    },
    "execution permission diagnosis is ready",
  );
}
/// Frozen selected code visibility exercised through the ordinary node journal.
#[must_use]
pub fn factory_selected_source_journal_fixture() -> FactoryNodeJournalContractFixture {
  let work = work();
  let binding = binding(work.subject().project_id());
  let scope = serde_json::from_value(serde_json::json!({"kind":"selected","entries":[
    {"kind":"path","path":"docs/public"},
    {"kind":"range","path":"src/config.rs","lines":{"first_line":3,"last_line":4}}
  ]}))
  .unwrap();
  journal_fixture(execution_fixture_with_code_scope(
    FlowNodeKind::Reasoning,
    work,
    binding,
    FactoryPermissionSet::deny_all(),
    scope,
  ))
}
/// Qualifies explicit disclosure using an arbitrary configured result schema.
#[must_use]
pub fn factory_public_result_journal_fixture(
  schema: FlowDataSchema,
  public: bool,
  outcome: FactoryKey,
) -> FactoryNodeJournalContractFixture {
  journal_fixture(public_result_execution_fixture(schema, public, outcome))
}
/// Ordinary agent writing one Project-derived form, with no manually authored action node.
#[must_use]
pub fn factory_issue_field_journal_fixture() -> FactoryNodeJournalContractFixture {
  factory_issue_field_journal_fixture_for_work(work())
}
/// Same ordinary form over a reviewed Issue Work identity.
#[must_use]
pub fn factory_issue_field_journal_fixture_for_work(work: WorkEnvelope) -> FactoryNodeJournalContractFixture {
  let form = IssueFieldForm {
    project_id: work.subject().project_id(),
    definition_version: 0,
    fields: vec![IssueFormField {
      field: IssueFieldTarget::Priority,
      required: true,
    }],
  };
  let catalog = PublishedIssueProperties {
    project_id: form.project_id,
    version: 0,
    definition: IssuePropertyDefinitionSet::default(),
    published_at: time(1),
  };
  let schema = FlowDataSchema::new(key("selected.priority"), key("1"), form.form_schema(&catalog).unwrap()).unwrap();
  journal_fixture(issue_field_execution_fixture(
    work,
    schema,
    FlowIssueFieldWrite {
      writer: reference("issue-fields.writer"),
      policy: key("issue-fields"),
      form,
    },
  ))
}
/// Constructs the existing typed verification contract for projection qualification.
#[must_use]
pub fn factory_verification_journal_contract_fixture() -> FactoryNodeJournalContractFixture {
  journal_fixture(verification_execution_fixture(FlowNodeKind::BuildCommand))
}
/// Constructs a qualified typed verification report using the supplied common schema.
#[must_use]
pub fn factory_verified_check_journal_fixture(outcome: DeterministicGateOutcome) -> FactoryNodeJournalContractFixture {
  let template = supplied_verification_flow_template();
  let contract = template
    .schemas
    .values()
    .find(|s| s.identity.as_str() == "verification.observation")
    .unwrap();
  let schema = FlowDataSchema::new(
    contract.identity.clone(),
    contract.version.clone(),
    contract.shape.clone(),
  )
  .unwrap();
  let mut fixture = journal_fixture(verification_execution_fixture_with_schema(
    FlowNodeKind::BuildCommand,
    FactoryPermissionSet::deny_all(),
    Some(schema),
  ));
  let check = VerificationCheckInput::new(&fixture.admission.flow, &fixture.input).unwrap();
  fixture.observation = Some(
    serde_json::to_value(VerificationObservation {
      plan_digest: check.plan().digest().unwrap(),
      input_digest: fixture.input.digest().unwrap(),
      check: fixture.input.node().clone(),
      outcome,
      measurements: vec![],
    })
    .unwrap(),
  );
  fixture
}
/// Two declared checks sharing one candidate, used to qualify missing/active/failed observations.
#[must_use]
pub fn factory_two_check_journal_fixture() -> FactoryNodeJournalContractFixture {
  let (work, old, schema, previous, attempt) = verification_execution_fixture(FlowNodeKind::BuildCommand);
  let original = old.closure().definition(old.closure().root()).unwrap();
  let mut second = serde_json::to_value(&original.nodes()[0]).unwrap();
  second["key"] = serde_json::json!("second_check");
  second["input_binding"] = serde_json::json!({"sources":{"result":{"source":"predecessor","view":"payload","path":""}},"mapping":{"value":{"mapping":"pointer","path":"/result"}}});
  let mut execution = serde_json::to_value(original.execution()).unwrap();
  execution["verification"]["checks"]["second_check"] =
    execution["verification"]["checks"]["accessibility_audit"].clone();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: original.reference().id(),
    version: original.reference().version(),
    input_schema: original.input_schema().cloned(),
    entry: original.entry().clone(),
    nodes: vec![original.nodes()[0].clone(), serde_json::from_value(second).unwrap()],
    transitions: vec![
      FlowTransition::new(
        original.entry().clone(),
        key("observed"),
        FlowTransitionTarget::Node(key("second_check")),
      ),
      FlowTransition::new(
        key("second_check"),
        key("observed"),
        FlowTransitionTarget::Terminal(key("done")),
      ),
    ],
    terminals: original.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: serde_json::from_value(execution).unwrap(),
  })
  .unwrap();
  let run = FactoryRun::admitted(old.root_run().factory_run_id(), &work);
  let flow = FlowRun::root(&run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&flow).unwrap();
  let admitted = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    old.limits().clone(),
    flow,
    cycle,
    old.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(old.data_schemas().to_vec())
  .unwrap();
  let input = FlowNodeInput::new(
    &work,
    &admitted,
    admitted.root_run(),
    admitted.initial_cycle(),
    previous.node().clone(),
    previous.payload().clone(),
  )
  .unwrap()
  .with_context(previous.context().unwrap().clone(), vec![])
  .unwrap();
  let definition = admitted.closure().definition(admitted.closure().root()).unwrap();
  let node = definition.node(input.node()).unwrap();
  let attempt = NodeAttempt::new(
    admitted.root_run(),
    admitted.initial_cycle(),
    definition,
    NodeAttemptInput {
      id: NodeAttemptId::generate(),
      node_key: input.node().clone(),
      node_kind: node.kind(),
      number: NodeAttemptNumber::INITIAL,
      input_digest: input.digest().unwrap(),
      budget: node.budget(),
      started_at: attempt.started_at(),
      deadline: attempt.deadline(),
      execution: attempt.execution().clone(),
      ownership: FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
    },
  )
  .unwrap();
  journal_fixture((work, admitted, schema, input, attempt))
}
/// Constructs a generic node with an explicit operator-controlled retry allowance.
#[must_use]
pub fn factory_node_journal_contract_fixture_with_retries(maximum: u16) -> FactoryNodeJournalContractFixture {
  journal_fixture(execution_fixture_with_retries(FlowNodeKind::Reasoning, maximum))
}

/// Exercises valid maximum-length signal provenance, including escaped revision bytes.
#[must_use]
pub fn factory_node_journal_contract_fixture_with_large_signal() -> FactoryNodeJournalContractFixture {
  let mut work = serde_json::to_value(work()).unwrap();
  work["subject"]["base_revision"] =
    serde_json::json!("\\".repeat(octacity_server_domain::MAX_IMMUTABLE_REVISION_BYTES));
  let mut fixture = journal_fixture(execution_fixture_for_work(
    FlowNodeKind::Reasoning,
    serde_json::from_value(work).unwrap(),
    vec![],
    None,
  ));
  let reference = ImmutableReference::new(
    key(&"a".repeat(MAX_FACTORY_KEY_BYTES)),
    key(&"v".repeat(MAX_FACTORY_KEY_BYTES)),
    digest(9),
  );
  let route = serde_json::json!({"Route":"r".repeat(MAX_FACTORY_KEY_BYTES)});
  fixture.discovery = Some(
    serde_json::from_value(serde_json::json!({
      "kind":"decision_signal", "subject":fixture.admission.work.subject(),
      "id":"00000000-0000-0000-0000-000000000003", "request_id":"00000000-0000-0000-0000-000000000004",
      "receipt_digest":digest(9), "input_digest":digest(9), "frozen_input_digest":digest(9),
      "question_set":reference, "probability_semantics":reference, "provider":reference,
      "adapter":reference, "model":reference, "policy":reference, "purpose":"routing", "mode":"bounded_control", "fallback":"escalate",
      "answers":vec![serde_json::json!({"question":reference,"value":{"FiniteChoice":{"selected":"r".repeat(MAX_FACTORY_KEY_BYTES),"selected_probability":1_000_000,"runner_up_probability":0}}});octacity_server_factory::MAX_DECISION_SIGNAL_QUESTIONS], "state":"completed",
      "consumption":{"baseline":route,"recommendation":route,"final_disposition":route,"kind":"BoundedControl"}
    }))
    .unwrap(),
  );
  assert!(serde_json::to_vec(fixture.discovery.as_ref().unwrap()).unwrap().len() > 4096);
  fixture
}

fn journal_fixture(
  (work, admitted, schema, input, attempt): (WorkEnvelope, AdmittedFlow, FlowDataSchema, FlowNodeInput, NodeAttempt),
) -> FactoryNodeJournalContractFixture {
  let mut schemas = admitted.data_schemas().to_vec();
  if !schemas.contains(&schema) {
    schemas.push(schema.clone());
  }
  let admitted = admitted.with_data_schemas(schemas).unwrap();
  let run = FactoryRun::admitted(admitted.root_run().factory_run_id(), &work);
  FactoryNodeJournalContractFixture {
    discovery: None,
    observation: None,
    execution: FlowBuildExecution::new(
      &FlowBuildIntent::new(
        input.clone(),
        &admitted,
        attempt.clone(),
        BudgetUsage::default(),
        i64::from(work.priority().get()),
      )
      .unwrap(),
      octacity_server_domain::BuildId::generate(),
      octacity_server_domain::AttemptId::generate(),
      vec![octacity_server_domain::JobId::generate()],
    )
    .unwrap(),
    admission: PublishedFactoryAdmission {
      work,
      run,
      flow: admitted,
      admitted_at: time(1),
    },
    schema,
    input,
    attempt,
  }
}
/// Verifies atomic retained input/result commits and restart reads using the same public store contract.
pub async fn verify_factory_node_journal_contract<S: FactoryRunStore, R: FactoryRunStore>(
  store: &S,
  restarted: &R,
  fixture: &FactoryNodeJournalContractFixture,
) {
  for kind in [
    FactoryRunDiagnosticKind::FlowRun,
    FactoryRunDiagnosticKind::WorkflowCycle,
    FactoryRunDiagnosticKind::NodeAttempt,
    FactoryRunDiagnosticKind::Call,
    FactoryRunDiagnosticKind::BuildExecution,
    FactoryRunDiagnosticKind::Budget,
    FactoryRunDiagnosticKind::Audit,
    FactoryRunDiagnosticKind::NodeAttemptCompletion,
  ] {
    assert!(
      ListFactoryRunDiagnostics::new(fixture.admission.run.id(), kind, Some(key("not-an-identity")), 1).is_err(),
      "{kind:?}"
    );
  }
  let run = &fixture.admission.run;
  let admitted = &fixture.admission.flow;
  let schema = &fixture.schema;
  let input = &fixture.input;
  let attempt = &fixture.attempt;
  let claim = FactoryRunClaimRecord::new(run.id(), attempt.owner().clone(), attempt.claim());
  store
    .claim_factory_run(ClaimFactoryRun {
      run_id: run.id(),
      expected_version: run.version(),
      record: claim.clone(),
      audit: fact(run.id(), "factory.claimed", 10),
    })
    .await
    .unwrap();
  let snapshot = store.factory_run_snapshot(run.id()).await.unwrap();
  let work_page = store
    .list_factory_run_diagnostics(
      ListFactoryRunDiagnostics::new(run.id(), FactoryRunDiagnosticKind::Work, None, 1).unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(
    work_page.items,
    vec![FactoryRunDiagnosticRecord::Work(Box::new(
      fixture.admission.work.clone()
    ))]
  );
  assert!(work_page.next.is_none());
  let flows = store
    .list_factory_run_diagnostics(
      ListFactoryRunDiagnostics::new(run.id(), FactoryRunDiagnosticKind::FlowRun, None, 1).unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(flows.items.len(), 1);
  let FactoryRunDiagnosticRecord::FlowRun(root) = &flows.items[0] else {
    panic!("the Flow collection must contain typed Flow records")
  };
  assert_eq!(root.id(), admitted.root_run().id());
  assert_eq!(root.definition(), admitted.closure().root());
  assert!(flows.next.is_none());
  let cycles = store
    .list_factory_run_diagnostics(
      ListFactoryRunDiagnostics::new(run.id(), FactoryRunDiagnosticKind::WorkflowCycle, None, 1).unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(
    cycles.items,
    vec![FactoryRunDiagnosticRecord::WorkflowCycle(Box::new(
      admitted.initial_cycle().clone()
    ))]
  );
  assert!(cycles.next.is_none());
  // A worker cannot manufacture completion before a configured root result exists.
  let mut forged_terminal = factory_flow_contract_transition(&snapshot, &claim, 11);
  forged_terminal.next_run = FactoryRun::restore(
    run.id(),
    run.configuration().clone(),
    &snapshot.work,
    run.subject().clone(),
    FactoryRunState::Completed,
    forged_terminal.next_run.version(),
  )
  .unwrap();
  forged_terminal.lifecycle_checkpoint = FactoryLifecycleCheckpoint::new(
    run.id(),
    forged_terminal.next_run.version(),
    FactoryLifecycleProgress::FlowResolved {
      root: admitted.root_run().id(),
      terminal: key("done"),
    },
    false,
    time(11),
  );
  forged_terminal.current.lifecycle_checkpoint_id = forged_terminal.lifecycle_checkpoint.id;
  assert!(store.commit_factory_run_transition(forged_terminal).await.is_err());
  assert_eq!(store.factory_run_snapshot(run.id()).await.unwrap(), snapshot);
  let mut start = factory_flow_contract_transition(&snapshot, &claim, 11);
  start.append.flow.attempts.push(attempt.clone());
  start.append.flow.data.inputs.push(input.clone());
  let intent = FlowBuildIntent::new(
    input.clone(),
    admitted,
    attempt.clone(),
    BudgetUsage::default(),
    i64::from(fixture.admission.work.priority().get()),
  )
  .unwrap();
  start.append.flow.data.build_intents.push(intent.clone());
  start.budget.usage.attempts = 1;
  start.budget = FactoryBudgetRecord::new(run.id(), start.next_run.version(), start.budget.usage, time(11));
  start.current.budget_id = start.budget.id;
  let mut uncharged = start.clone();
  uncharged.budget = FactoryBudgetRecord::new(run.id(), uncharged.next_run.version(), BudgetUsage::default(), time(11));
  uncharged.current.budget_id = uncharged.budget.id;
  assert!(store.commit_factory_run_transition(uncharged).await.is_err());
  for (priority, usage) in [
    (99, BudgetUsage::default()),
    (
      i64::from(fixture.admission.work.priority().get()),
      BudgetUsage {
        tokens: 1,
        ..Default::default()
      },
    ),
  ] {
    let mut forged = start.clone();
    forged.append.flow.data.build_intents =
      vec![FlowBuildIntent::new(input.clone(), admitted, attempt.clone(), usage, priority).unwrap()];
    assert!(
      store.commit_factory_run_transition(forged).await.is_err(),
      "node intent must freeze authoritative usage and Work priority"
    );
  }
  store.commit_factory_run_transition(start).await.unwrap();
  let snapshot = restarted.factory_run_snapshot(run.id()).await.unwrap();
  assert_eq!(snapshot.flow.data.inputs, vec![(*input).clone()]);
  assert_eq!(snapshot.flow.data.build_intents, vec![intent.clone()]);
  assert_eq!(
    snapshot.flow.data.build_intents[0].operation_id().unwrap(),
    intent.operation_id().unwrap()
  );
  assert!(snapshot.flow.data.records.is_empty());
  assert!(snapshot.flow.data.build_executions.is_empty());
  let calls = restarted
    .list_factory_run_diagnostics(
      ListFactoryRunDiagnostics::new(run.id(), FactoryRunDiagnosticKind::Call, None, 1).unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(calls.items.len(), 1);
  let FactoryRunDiagnosticRecord::Call {
    node,
    profile: Some(profile),
  } = &calls.items[0]
  else {
    panic!("a Build-backed call retains safe frozen task metadata")
  };
  assert_eq!(node.id(), attempt.id());
  assert_eq!(profile.operation_id, intent.operation_id().unwrap());
  assert_eq!(profile.task_digest, intent.profile().task_digest);
  assert_eq!(profile.model_or_tool, intent.profile().model_or_tool);
  assert_eq!(profile.context_digest, input.context().unwrap().digest().unwrap());
  assert!(calls.next.is_none());

  let mut observed = factory_flow_contract_transition(&snapshot, &claim, 12);
  observed
    .append
    .flow
    .data
    .build_executions
    .push(fixture.execution.clone());
  store.commit_factory_run_transition(observed).await.unwrap();
  let snapshot = restarted.factory_run_snapshot(run.id()).await.unwrap();
  assert_eq!(snapshot.flow.data.build_executions, vec![fixture.execution.clone()]);
  let definition = admitted.closure().definition(admitted.closure().root()).unwrap();
  let profile = FlowBuildIntent::new(
    input.clone(),
    admitted,
    attempt.clone(),
    BudgetUsage::default(),
    i64::from(fixture.admission.work.priority().get()),
  )
  .unwrap()
  .profile()
  .clone();
  let outcome = profile.admitted_binding(admitted).unwrap().result_outcome.clone();
  let payload = fixture
    .observation
    .clone()
    .unwrap_or_else(|| serde_json::json!({"count":9}));
  let bytes = serde_json::to_vec(&payload).unwrap();
  let artifact = FactoryArtifactReference::new(
    octacity_server_domain::ArtifactId::generate(),
    FactoryDigest::content_sha256(&bytes),
    bytes.len() as u64,
  )
  .unwrap();
  let provenance = FlowBuildProvenance::new(
    profile.clone(),
    vec![FlowVerifiedBuildOutput {
      name: profile.result_output,
      output_kind: EvidenceOutputKind::Report,
      schema: schema.reference().clone(),
      artifact,
      producer: EvidenceProducer::new(
        fixture.execution.build_id(),
        fixture.execution.attempt_id(),
        fixture.execution.jobs()[0],
        profile.tool,
        profile.plugin,
      ),
      verified_at: time(20),
      fresh_until: time(1000),
      data: fixture
        .observation
        .as_ref()
        .map(|value| FlowVerifiedBuildData::new(schema.clone(), value.clone()).unwrap()),
    }],
  )
  .unwrap();
  let record = FlowNodeRecord::new(
    input,
    attempt,
    definition,
    FlowRecordObservation {
      outcome,
      payload: FlowPayload::new(schema, payload).unwrap(),
      producer: attempt.execution().clone(),
      observed_at: time(20),
    },
  )
  .unwrap()
  .with_build_provenance(provenance, &fixture.admission.flow)
  .unwrap();
  let record = if let Some(facts) = &fixture.discovery {
    record.with_discovery(facts.clone()).unwrap()
  } else {
    record
  };
  let completion = record
    .completion(
      attempt,
      definition,
      FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
      BudgetUsage::default(),
      time(21),
    )
    .unwrap();
  let mut finish = factory_flow_contract_transition(&snapshot, &claim, 21);
  finish.append.flow.completions.push(completion.clone());
  assert!(store.commit_factory_run_transition(finish.clone()).await.is_err());
  assert!(
    store
      .factory_run_snapshot(run.id())
      .await
      .unwrap()
      .flow
      .completions
      .is_empty()
  );
  finish.append.flow.data.records.push(record.clone());
  store.commit_factory_run_transition(finish).await.unwrap();
  let restored = restarted.factory_run_snapshot(run.id()).await.unwrap();
  assert_eq!(restored.flow.data.records, vec![record]);
  assert_eq!(restored.flow.completions, vec![completion]);
  if let Some(facts) = &fixture.discovery {
    let page = restarted
      .list_factory_run_diagnostics(
        ListFactoryRunDiagnostics::new(run.id(), FactoryRunDiagnosticKind::DomainFact(facts.kind()), None, 1).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(page.items.len(), 1);
    let FactoryRunDiagnosticRecord::DomainFact(projection) = &page.items[0] else {
      panic!("typed domain projection required")
    };
    assert_eq!(&projection.facts, facts);
    assert_eq!(projection.node_attempt_id, attempt.id());
    assert_eq!(projection.input_digest, input.digest().unwrap());
    assert_eq!(projection.id, restored.flow.data.records[0].digest().unwrap());
    assert!(page.next.is_none());
  }

  let before_read = restarted.factory_run_snapshot(run.id()).await.unwrap();
  let mut expected_effects: Vec<_> = before_read.outbox.iter().map(|row| row.operation_id).collect();
  expected_effects.sort();
  expected_effects.dedup();
  let mut after = None;
  let mut effects = Vec::new();
  loop {
    let page = restarted
      .list_factory_run_diagnostics(
        ListFactoryRunDiagnostics::new(run.id(), FactoryRunDiagnosticKind::EffectDelivery, after, 1).unwrap(),
      )
      .await
      .unwrap();
    for item in page.items {
      let FactoryRunDiagnosticRecord::EffectDelivery(receipt) = item else {
        panic!("safe effect receipt")
      };
      let latest = before_read
        .outbox
        .iter()
        .filter(|row| row.operation_id == receipt.id)
        .max_by_key(|row| row.order_key())
        .unwrap();
      assert_eq!(*receipt, FactoryEffectDeliveryDiagnostic::from(latest));
      effects.push(receipt.id);
    }
    match page.next {
      Some(next) => after = Some(next),
      None => break,
    }
  }
  assert_eq!(effects, expected_effects);
  assert_eq!(
    restarted.factory_run_snapshot(run.id()).await.unwrap(),
    before_read,
    "diagnostic traversal cannot claim or dispatch effects"
  );
  for (kind, expected) in [
    (
      FactoryRunDiagnosticKind::BuildExecution,
      FactoryRunDiagnosticRecord::BuildExecution(Box::new(FactoryBuildExecutionDiagnostic::from(&fixture.execution))),
    ),
    (
      FactoryRunDiagnosticKind::Budget,
      FactoryRunDiagnosticRecord::Budget(Box::new(
        restored.budgets.iter().min_by_key(|row| row.id).unwrap().clone(),
      )),
    ),
    (
      FactoryRunDiagnosticKind::NodeAttempt,
      FactoryRunDiagnosticRecord::NodeAttempt(Box::new(attempt.clone())),
    ),
    (
      FactoryRunDiagnosticKind::NodeAttemptCompletion,
      FactoryRunDiagnosticRecord::NodeAttemptCompletion(Box::new(restored.flow.completions[0].clone())),
    ),
  ] {
    let page = restarted
      .list_factory_run_diagnostics(ListFactoryRunDiagnostics::new(run.id(), kind, None, 1).unwrap())
      .await
      .unwrap();
    assert_eq!(page.items, vec![expected.clone()]);
    if kind != FactoryRunDiagnosticKind::Budget {
      assert!(page.next.is_none());
    }
    let next = restarted
      .list_factory_run_diagnostics(ListFactoryRunDiagnostics::new(run.id(), kind, Some(expected.cursor()), 1).unwrap())
      .await
      .unwrap();
    if kind != FactoryRunDiagnosticKind::Budget {
      assert!(next.items.is_empty());
    }
    if kind != FactoryRunDiagnosticKind::Budget {
      assert!(next.next.is_none());
    }
  }
  // A live owner must resume committed progress without waiting for lease expiry.
  let request = ClaimFactoryRuns::new(claim.owner.clone(), time(22), time(100), 1).unwrap();
  let resumed = restarted.claim_factory_runs(request.clone()).await.unwrap();
  assert_eq!(resumed.len(), 1, "the same owner resumes committed progress");
  assert_eq!(resumed[0].expected_version, restored.run.version());
  assert_ne!(resumed[0].record.id, claim.id);
  let replay = restarted.claim_factory_runs(request).await.unwrap();
  assert_eq!(replay[0].record, resumed[0].record);
  assert_eq!(replay[0].disposition, MutationDisposition::Replayed);
  assert!(
    restarted
      .claim_factory_runs(ClaimFactoryRuns::new(key("peer.owner"), time(23), time(101), 1).unwrap())
      .await
      .unwrap()
      .is_empty()
  );
  let stale = factory_flow_contract_transition(&restored, &claim, 23);
  assert!(store.commit_factory_run_transition(stale).await.is_err());
  assert_eq!(
    restarted.factory_run_snapshot(run.id()).await.unwrap().run,
    restored.run
  );
}

#[cfg(test)]
#[test]
fn maximum_signal_provenance_survives_completion_and_diagnostic_reads() {
  let fixture = factory_node_journal_contract_fixture_with_large_signal();
  let store = crate::testing::InMemoryFactoryConfigurationStore::new();
  let audit = crate::testing::management_mutation_with_request((), "large-signal-admission")
    .audit()
    .clone();
  store
    .seed_factory_run(fixture.admission.clone(), digest(1), &audit)
    .unwrap();
  crate::test_support::run_ready(
    verify_factory_node_journal_contract(&store, &store, &fixture),
    "large signal contract yielded",
  );
}

#[cfg(test)]
#[test]
fn frozen_node_data_and_completions_are_committed_atomically_and_survive_snapshot_reads() {
  let mut fixture = factory_node_journal_contract_fixture();
  fixture.discovery = Some(FlowDiscoveryFacts::candidate(CandidateSubject::new(
    fixture.admission.work.subject().repository().unwrap().clone(),
    octacity_server_domain::ImmutableRevision::new("safe-candidate").unwrap(),
    FactoryDigest::from_bytes([91; 32]),
  )));
  let store = crate::testing::InMemoryFactoryConfigurationStore::new();
  let audit = crate::testing::management_mutation_with_request((), "generic-node-admission")
    .audit()
    .clone();
  store
    .seed_factory_run(fixture.admission.clone(), digest(1), &audit)
    .unwrap();
  crate::test_support::run_ready(
    verify_factory_node_journal_contract(&store, &store, &fixture),
    "node journal contract yielded",
  );
}

#[cfg(test)]
#[test]
fn arbitrary_configured_pools_reconstruct_frozen_inputs_and_reject_caller_supplied_priority_facts() {
  crate::test_support::run_ready(
    async {
      let (work, admitted, schema, input, attempt) =
        execution_fixture_with_pool(FlowNodeKind::Reasoning, vec![], Some(key("audit.queue")));
      let policy = PhasePoolPolicy {
        phase: key("audit.queue"),
        order: vec![
          PhasePoolOrder::Severity,
          PhasePoolOrder::ProjectPriority,
          PhasePoolOrder::Age,
        ],
        max_wip: 2,
        max_project_wip: 1,
        budget: admitted.limits().budget(),
      };
      let settings = FlowPoolSettings {
        policy: policy.clone(),
        project_priority: 42,
        capabilities: Default::default(),
        selection: FlowDataMapping::new(FlowValueMapping::Constant {
          value: serde_json::json!({"severity":"high","dependencies":[]}),
        })
        .unwrap(),
      };
      let admitted = admitted
        .with_data_schemas(vec![schema])
        .unwrap()
        .with_pool_settings(std::collections::BTreeMap::from([(key("audit.queue"), settings)]))
        .unwrap();
      let run = FactoryRun::admitted(admitted.root_run().factory_run_id(), &work);
      let store = crate::testing::InMemoryFactoryConfigurationStore::new();
      let audit = crate::testing::management_mutation_with_request((), "pool-node-admission")
        .audit()
        .clone();
      store
        .seed_factory_run(
          PublishedFactoryAdmission {
            work,
            run: run.clone(),
            flow: admitted.clone(),
            admitted_at: time(1),
          },
          digest(1),
          &audit,
        )
        .unwrap();
      let claim = FactoryRunClaimRecord::new(run.id(), attempt.owner().clone(), attempt.claim());
      store
        .claim_factory_run(ClaimFactoryRun {
          run_id: run.id(),
          expected_version: run.version(),
          record: claim.clone(),
          audit: fact(run.id(), "factory.claimed", 10),
        })
        .await
        .unwrap();
      let snapshot = store.factory_run_snapshot(run.id()).await.unwrap();
      let mut prepare = factory_flow_contract_transition(&snapshot, &claim, 11);
      prepare.append.flow.data.inputs.push(input.clone());
      store.commit_factory_run_transition(prepare).await.unwrap();
      let snapshot = store.factory_run_snapshot(run.id()).await.unwrap();
      let ready = PhasePoolInput {
        generation: 0,
        run_id: run.id(),
        run_version: snapshot.run.version(),
        flow_run_id: input.flow_run_id(),
        cycle_id: input.cycle_id(),
        node: input.node().clone(),
        severity: FindingSeverity::High,
        project_priority: 42,
        phase_input_digest: input.digest().unwrap(),
        capabilities: Default::default(),
        dependencies: vec![],
        reservation: BudgetUsage {
          attempts: 1,
          elapsed_millis: 1000,
          tokens: 100,
          cost_micro_units: 1000.into(),
          output_bytes: 10000,
        },
      };
      assert_eq!(configured_phase_pool_input(&snapshot, &input).unwrap(), ready);
      let mut under_reserved = ready.clone();
      under_reserved.reservation = BudgetUsage {
        attempts: 1,
        ..Default::default()
      };
      assert!(store.publish_phase_ready(policy.clone(), under_reserved).await.is_err());
      let mut unselected = factory_flow_contract_transition(&snapshot, &claim, 12);
      unselected.append.flow.attempts.push(attempt.clone());
      unselected.append.flow.data.build_intents.push(
        FlowBuildIntent::new(
          input.clone(),
          &admitted,
          attempt.clone(),
          BudgetUsage::default(),
          i64::from(snapshot.work.priority().get()),
        )
        .unwrap(),
      );
      unselected.budget = FactoryBudgetRecord::new(
        run.id(),
        unselected.next_run.version(),
        BudgetUsage {
          attempts: 1,
          ..Default::default()
        },
        time(12),
      );
      unselected.current.budget_id = unselected.budget.id;
      assert!(
        store.commit_factory_run_transition(unselected).await.is_err(),
        "a queued node cannot bypass pool selection"
      );
      let mut forged = ready.clone();
      forged.severity = FindingSeverity::Critical;
      assert!(store.publish_phase_ready(policy.clone(), forged).await.is_err());
      let mut forged = ready.clone();
      forged.project_priority = 43;
      assert!(store.publish_phase_ready(policy.clone(), forged).await.is_err());
      let mut forged = ready.clone();
      forged.phase_input_digest = digest(200);
      assert!(store.publish_phase_ready(policy.clone(), forged).await.is_err());
      let entry = store.publish_phase_ready(policy.clone(), ready).await.unwrap();
      assert_eq!(
        store.phase_ready_entries(policy.digest(), None, 10).await.unwrap(),
        vec![entry.clone()]
      );
      let selected = store
        .select_phase_ready(SelectPhasePool {
          policy_digest: policy.digest(),
          request_id: digest(100),
          owner: key("queue.worker"),
          observed_at: time(101),
          expires_at: time(201),
          capabilities: Default::default(),
          limit: 1,
        })
        .await
        .unwrap();
      assert_eq!(selected.len(), 1);
      assert_eq!(selected[0].entry, entry);
      assert_eq!(
        store
          .phase_pool_selection_for_claim(run.id(), selected[0].run_claim().id)
          .await
          .unwrap(),
        Some(selected[0].clone())
      );
      assert_eq!(selected[0].entry.input.project_priority, 42);
    },
    "configured pool contract yielded",
  );
}
fn time(value: i64) -> octacity_server_domain::Timestamp {
  octacity_server_domain::Timestamp::from_unix_millis(value).unwrap()
}
fn digest(value: u8) -> FactoryDigest {
  FactoryDigest::from_bytes([value; 32])
}
fn fact(run: FactoryRunId, operation: &str, at: i64) -> FactoryAuditFact {
  FactoryAuditFact::new(
    run,
    AuditActorKind::Worker,
    None,
    key(operation),
    digest(1),
    key("accepted"),
    time(at),
  )
}
/// Builds one fenced neutral Flow transition for adapter contract fixtures.
pub fn factory_flow_contract_transition(
  snapshot: &FactoryRunSnapshot,
  claim: &FactoryRunClaimRecord,
  at: i64,
) -> CommitFactoryRunTransition {
  let version = FactoryRunVersion::new(snapshot.run.version().get() + 1).unwrap();
  let usage = snapshot
    .budgets
    .iter()
    .find(|row| row.id == snapshot.current.budget_id)
    .unwrap()
    .usage;
  let budget = FactoryBudgetRecord::new(snapshot.run.id(), version, usage, time(at));
  let lifecycle = FactoryLifecycleCheckpoint::new(
    snapshot.run.id(),
    version,
    FactoryLifecycleProgress::FlowRunning {
      root: snapshot.admitted_flow.root_run().id(),
    },
    false,
    time(at),
  );
  let mut current = snapshot.current.clone();
  current.budget_id = budget.id;
  current.lifecycle_checkpoint_id = lifecycle.id;
  CommitFactoryRunTransition {
    run_id: snapshot.run.id(),
    expected_version: snapshot.run.version(),
    claim_id: claim.id,
    owner: claim.owner.clone(),
    fence: claim.claim.fence(),
    release_publication_write: None,
    committed_at: time(at),
    next_run: FactoryRun::restore(
      snapshot.run.id(),
      snapshot.run.configuration().clone(),
      &snapshot.work,
      snapshot.run.subject().clone(),
      FactoryRunState::Running,
      version,
    )
    .unwrap(),
    budget,
    lifecycle_checkpoint: lifecycle,
    append: FactoryRunHistoryAppend::default(),
    current,
    audit: fact(snapshot.run.id(), "factory.node", at),
    outbox: vec![],
  }
}

mod profile_selection;
pub use profile_selection::{
  factory_profile_selection_capabilities, factory_profile_selection_configured_contract_fixture,
  factory_profile_selection_contract_fixture, factory_profile_selection_contract_fixture_with_input,
  factory_profile_selection_failure_contract_fixture, factory_profile_selection_permission_contract_fixture,
  factory_profile_selection_policy_contract_fixture, factory_profile_signal_contract_fixture,
};

mod profile_control;
pub use profile_control::{
  freeze_profile_selection, verify_factory_profile_control, verify_factory_profile_wait_controls,
};

mod profile_supersession;
pub use profile_supersession::{
  factory_profile_recovery_race_contract_fixture, factory_profile_supersession_contract_fixture,
  verify_factory_profile_automatic_race, verify_factory_profile_dispatch_race,
  verify_factory_profile_selection_fencing, verify_factory_profile_supersession,
};
