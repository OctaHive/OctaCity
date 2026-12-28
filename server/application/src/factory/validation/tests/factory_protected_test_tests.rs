use crate::factory_node_test_support::{Builds, document_kind, fixtures::*};
use crate::*;
use octacity_server_factory::*;

fn time(n: i64) -> octacity_server_domain::Timestamp {
  octacity_server_domain::Timestamp::from_unix_millis(n).unwrap()
}

#[test]
fn protected_validation_dispatches_the_verifier_frozen_at_admission() {
  assert_protected_verifier_dispatch(true);
}

#[test]
fn protected_validation_reports_incompatible_facts_before_dispatch() {
  assert_protected_verifier_dispatch(false);
}

fn assert_protected_verifier_dispatch(compatible_facts: bool) {
  use crate::factory_node_test_support::{Outputs, clock};
  use octacity_server_domain::{BuildConfigurationId, BuildConfigurationVersion};
  use std::sync::Arc;

  let work = work();
  let project = work.subject().project_id();
  let mut declared = binding(project);
  declared.execution_contract = Some(FactoryExecutionContractRef {
    identity: key("protected-verifier"),
    major: 1.try_into().unwrap(),
    digest: FactoryDigest::from_bytes([71; 32]),
  });
  let facts = EvidenceRequirement::new(
    key("validation.facts"),
    EvidenceOutputKind::Report,
    reference("validation.facts"),
    declared.tool.clone(),
    declared.plugin.clone(),
  );
  declared.evidence.push(facts.clone());
  let (work, admitted, schema, input, original) =
    execution_fixture_for_work_with_binding(FlowNodeKind::BuildCommand, work, declared.clone(), None, None);
  let replacement = BuildConfigurationRef::new(
    BuildConfigurationId::generate(),
    BuildConfigurationVersion::INITIAL,
    project,
    FactoryDigest::from_bytes([72; 32]),
  );
  let tool = ImmutableReference::new(
    declared.tool.identity().clone(),
    key("v2"),
    FactoryDigest::from_bytes([73; 32]),
  );
  let mut pins = admitted.execution_requirements();
  pins[0].binding = declared
    .with_execution_implementation(replacement.clone(), tool.clone())
    .unwrap();
  let admitted_facts = pins[0].binding.evidence[0].clone();
  let admitted = admitted.with_execution_bindings(pins).unwrap();
  let ownership = FactoryClaimOwnership::new(original.owner().clone(), original.claim());
  let attempt = NodeAttempt::new(
    admitted.root_run(),
    admitted.initial_cycle(),
    admitted.closure().definition(input.definition()).unwrap(),
    NodeAttemptInput {
      id: original.id(),
      node_key: input.node().clone(),
      node_kind: original.node_kind(),
      number: original.number(),
      input_digest: input.digest().unwrap(),
      budget: original.budget(),
      started_at: original.started_at(),
      deadline: original.deadline(),
      execution: NodeExecutionIdentity::External(tool.clone()),
      ownership: ownership.clone(),
    },
  )
  .unwrap();
  let intent = FlowBuildIntent::new(input.clone(), &admitted, attempt.clone(), BudgetUsage::default(), 0).unwrap();
  let report = EvidenceRequirement::new(
    declared.result_output,
    EvidenceOutputKind::Report,
    schema.reference().clone(),
    tool,
    declared.plugin,
  );
  struct UnreadInputs;
  #[async_trait::async_trait]
  impl FactoryProtectedValidationInputSource for UnreadInputs {
    async fn materialization(
      &self,
      _: &FlowBuildIntent,
    ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
      panic!("a pending or refused Build cannot read validation results")
    }
  }
  let builds = Arc::new(Builds::new());
  let adapter = FactoryProtectedValidationAdapter::new(
    builds.clone(),
    Arc::new(Outputs(None)),
    Arc::new(UnreadInputs),
    report,
    if compatible_facts { admitted_facts } else { facts },
    clock(),
  );
  let result = crate::factory::admission::tests::factory_admission_tests::run_ready(adapter.observe(
    FactoryNodeExecutionRequest {
      run_id: input.factory_run_id(),
      admitted: &admitted,
      work: &work,
      input: &input,
      attempt: &attempt,
      build: Some(&intent),
      ownership,
      observed_at: time(31),
    },
  ));
  let requests = builds.requests.lock().unwrap();
  if compatible_facts {
    assert!(matches!(
      result.unwrap(),
      FactoryNodeExecutionStep::Waiting { execution: Some(_) }
    ));
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].build_configuration, replacement);
  } else {
    assert!(requests.is_empty());
    let Err(ApplicationError::FactoryPreparationRejected(failure)) = result else {
      panic!("the verifier contract mismatch must produce a preparation failure");
    };
    assert_eq!(
      serde_json::to_value(failure).unwrap(),
      "protected_verifier_output_mismatch"
    );
  }
}

#[test]
fn publication_requires_an_installed_scoped_tester_and_protected_verifier() {
  let (_, admitted, schema, _, _) = execution_fixture(FlowNodeKind::BuildCommand);
  let original = admitted.closure().definition(admitted.closure().root()).unwrap();
  let output = schema.reference().clone();
  let outcome = || FlowOutcomeDefinition::new(key("observed"), FlowOutcomeKind::Success, output.clone());
  let node = |name, kind| {
    FlowNodeDefinition::new(FlowNodeDefinitionInput {
      key: key(name),
      kind,
      input_schema: Some(output.clone()),
      outcomes: vec![outcome()],
      budget: original.execution().budget(),
      permissions: FactoryPermissionSet::deny_all(),
      required: true,
      subflow: None,
    })
    .unwrap()
  };
  let checks = original.nodes()[0].clone();
  let verifier = checks.build_bindings().next().unwrap().clone();
  let mut caller = verifier.clone();
  caller.result_outcome = key("observed");
  caller.model_or_tool = ImmutableReference::new(key("scoped-tester"), key("v1"), FactoryDigest::from_bytes([15; 32]));
  let transition = |from, to| FlowTransition::new(from, key("observed"), to);
  let finish = FlowTransitionTarget::Terminal(key("done"));
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: original.reference().id(),
    version: original.reference().version(),
    input_schema: None,
    entry: key("split"),
    nodes: vec![
      node("split", FlowNodeKind::FanOut),
      node("tester", FlowNodeKind::Reasoning)
        .with_build(caller.clone())
        .unwrap()
        .with_scoped_validation_runner(checks.key().clone())
        .unwrap(),
      checks.clone(),
    ],
    transitions: vec![
      transition(key("split"), FlowTransitionTarget::Node(key("tester"))),
      transition(key("split"), FlowTransitionTarget::Node(checks.key().clone())),
      transition(key("tester"), finish.clone()),
      transition(checks.key().clone(), finish),
    ],
    terminals: vec![FlowTerminalDefinition::new(key("done"), output.clone())],
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(
      original.execution().budget(),
      original.execution().permissions().clone(),
      2,
    )
    .unwrap(),
  })
  .unwrap();
  let reference = definition.reference();
  let flow = FactoryFlowConfiguration {
    closure: PinnedFlowDefinitionClosure::new(reference, vec![definition]).unwrap(),
    limits: admitted.limits().clone(),
    data_schemas: vec![schema],
    pools: Default::default(),
    accepted_predecessor: None,
    issue_snapshot: None,
  };
  let choices = FactoryConfigurationChoices::try_new(Default::default()).unwrap();
  // This exact-only fixture has no logical contracts to qualify.
  let bindings = flow
    .closure
    .definitions()
    .iter()
    .flat_map(|definition| {
      definition.nodes().iter().map(move |node| {
        (
          (definition.reference(), node.key().clone()),
          node.build_bindings().cloned().collect(),
        )
      })
    })
    .collect();
  let result =
    super::super::factory_verification_supplement::validate_verification_capabilities(&flow, &choices, &bindings);
  let Err(ApplicationError::FactoryValidation(report)) = result else {
    panic!("the scoped runner would otherwise be dispatched as an ordinary direct step");
  };
  assert_eq!(report.errors[0].definition, Some(reference));
  assert_eq!(report.errors[0].node, Some(key("tester")));
  assert_eq!(report.errors[0].field, "/scoped_validation_runner");

  for (scoped, protected) in [(false, true), (true, false), (true, true)] {
    let mut entries = FactoryConfigurationChoiceEntries::default();
    entries
      .build_configurations
      .push((key("worker"), caller.build_configuration.clone()));
    for (name, reference) in [
      ("tool", &caller.tool),
      ("plugin", &caller.plugin),
      ("model", &caller.model_or_tool),
      ("verifier", &verifier.model_or_tool),
    ] {
      entries.references.push(FactoryReferenceChoice {
        alias: key(name),
        kind: FactoryChoiceKind::NodeCapability,
        reference: reference.clone(),
      });
    }
    let mut installed = FactoryConfigurationChoices::try_new(entries).unwrap();
    for (binding, is_caller) in [(&caller, true), (&verifier, false)] {
      installed = installed
        .with_build_pipeline_contract(FactoryBuildPipelineContract {
          execution_contract: None,
          build_configuration: binding.build_configuration.clone(),
          tool: binding.tool.clone(),
          plugin: binding.plugin.clone(),
          model_or_tool: binding.model_or_tool.clone(),
          pipeline_node: octacity_server_domain::PipelineNodeId::new("worker").unwrap(),
          command: None,
          compilation: Some(FactoryBuildCompilationContract {
            capture_commit_style: None,
            permissions: None,
            capture_write_paths: None,
            scoped_validation: is_caller && scoped,
            role_profiles: false,
            task_digest: binding.task_digest,
            requires_task_context: false,
            result_output: binding.result_output.clone(),
            result_output_kind: binding.result_output_kind,
            mcp_result_tool: None,
            evidence: vec![],
          }),
          protected_tests: (!is_caller && protected).then(|| FactoryProtectedTestBuildContract::Verifier {
            author_profile: caller.model_or_tool.clone(),
            accepts_supplement: true,
            inventory: EvidenceRequirement::new(
              key("inventory"),
              EvidenceOutputKind::Artifact,
              output.clone(),
              caller.tool.clone(),
              caller.plugin.clone(),
            ),
          }),
        })
        .unwrap();
    }
    assert_eq!(
      super::super::factory_verification_supplement::validate_verification_capabilities(&flow, &installed, &bindings)
        .is_ok(),
      scoped && protected
    );
  }
}

#[test]
fn configured_test_policy_accepts_all_declared_families_and_new_project_classes() {
  let policy: FactoryProtectedTestPolicy = serde_json::from_str(include_str!(
    "../../../../../../config/factory/profiles/protected-tests.json"
  ))
  .unwrap();
  let mut wire = serde_json::to_value(policy).unwrap();
  let classes = wire["classes"].as_array().unwrap();
  for class in [
    "integration",
    "end_to_end",
    "performance",
    "ui_visual",
    "security_negative",
    "migration",
    "compatibility",
    "project.custom",
  ] {
    assert!(
      classes.contains(&serde_json::json!(class)),
      "the profile must declare {class} without a Rust stage/class enum"
    );
  }
  wire["classes"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!("new.operator.check"));
  let extended: FactoryProtectedTestPolicy = serde_json::from_value(wire.clone()).unwrap();
  assert_eq!(
    serde_json::to_value(extended).unwrap()["classes"]
      .as_array()
      .unwrap()
      .len(),
    9
  );
  wire["classes"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!("new.operator.check"));
  assert!(serde_json::from_value::<FactoryProtectedTestPolicy>(wire).is_err());
}

#[test]
fn protected_policy_reserves_input_slots_before_accepting_authoring_limits() {
  let make = |files, reserved| {
    serde_json::json!({
      "classes":["custom"], "max_files":files, "max_bytes":9000,
      "retention_millis":1000, "reserved_inputs":reserved
    })
  };
  assert!(serde_json::from_value::<FactoryProtectedTestPolicy>(make(249, 7)).is_ok());
  assert!(serde_json::from_value::<FactoryProtectedTestPolicy>(make(250, 7)).is_err());
  assert!(serde_json::from_value::<FactoryProtectedTestPolicy>(make(252, 4)).is_ok());
  assert!(serde_json::from_value::<FactoryProtectedTestPolicy>(make(253, 4)).is_err());
  assert!(serde_json::from_value::<FactoryProtectedTestPolicy>(make(255, 0)).is_err());
}

#[test]
fn protected_capture_verifies_actual_files_and_frozen_plan_before_public_handoff() {
  let (_, admitted, _, input, node) = execution_fixture(FlowNodeKind::Reasoning);
  let intent = FlowBuildIntent::new(input, &admitted, node, BudgetUsage::default(), 7).unwrap();
  let builds = Builds::new();
  let execution = FlowBuildExecution::new(
    &intent,
    builds.acceptance.build_id,
    builds.acceptance.attempt_id,
    builds.acceptance.job_ids.clone(),
  )
  .unwrap();
  let plan = ProtectedTestPlan::new(
    intent.input().digest().unwrap(),
    intent.input().context().unwrap().subject().clone(),
    ProtectedTestCoverage::new(vec![key("project.contract")], 4, 9000, 4).unwrap(),
    time(900),
  )
  .unwrap();
  let tool = reference("tests.capture");
  let schema = reference("tests.inventory");
  let mut file = document_kind(
    &builds,
    &key("hidden.assertions"),
    &schema,
    b"assert_eq!(result, SECRET_EXPECTED_VALUE);".to_vec(),
    tool.clone(),
    EvidenceOutputKind::Artifact,
  );
  file.plugin = intent.profile().plugin.clone();
  let manifest = FactoryProtectedTestInventory {
    supplement: None,
    transcript: None,
    plan_digest: plan.digest().unwrap(),
    input_digest: intent.input().digest().unwrap(),
    node_attempt_id: intent.node().id(),
    files: vec![ProtectedTestFile {
      class: key("project.contract"),
      path: FactoryRepositoryPath::new("contract.rs").unwrap(),
      artifact: crate::factory::execution::factory_node_build::artifact_reference(&file).unwrap(),
    }],
  };
  let mut inventory = document_kind(
    &builds,
    &key("private.inventory"),
    &schema,
    serde_json::to_vec(&manifest).unwrap(),
    tool.clone(),
    EvidenceOutputKind::Artifact,
  );
  inventory.plugin = intent.profile().plugin.clone();
  let requirement = EvidenceRequirement::new(
    key("private.inventory"),
    EvidenceOutputKind::Artifact,
    schema,
    tool.clone(),
    intent.profile().plugin.clone(),
  );
  let mut identity = inventory.record.identity().clone();
  identity.lease_id = file.record.identity().lease_id;
  let record = octacity_server_artifacts::ArtifactRecord::pending(identity.clone(), time(30)).unwrap();
  let record = record
    .transition(
      &identity,
      record.version(),
      octacity_server_artifacts::ArtifactEvent::BeginVerification,
      time(30),
    )
    .unwrap();
  inventory.record = record
    .transition(
      &identity,
      record.version(),
      octacity_server_artifacts::ArtifactEvent::Publish,
      time(30),
    )
    .unwrap();
  let outputs = FactoryNodeBuildOutputs {
    execution: FactoryNodeBuildExecutionFacts {
      profile: intent.profile().clone(),
      input_digest: intent.input().digest().unwrap(),
      permissions: intent.permissions().clone(),
      budget: intent.budget(),
      deadline: intent.node().deadline(),
    },
    usage: BudgetUsage {
      attempts: 1,
      output_bytes: (file.bytes.len() + inventory.bytes.len()) as u64,
      ..Default::default()
    },
    documents: vec![inventory, file],
    verified_at: time(30),
    fresh_until: time(900),
  };
  let bundle =
    verify_factory_protected_test_bundle(&intent, &execution, &outputs, &plan, &requirement, time(31)).unwrap();
  assert_eq!(bundle.plan(), &plan);
  let public = serde_json::to_string(&bundle.public_handoff()).unwrap();
  assert!(!public.contains("SECRET_EXPECTED_VALUE") && !public.contains("contract.rs") && !public.contains("artifact"));
  let restored: ProtectedTestBundle = serde_json::from_slice(&bundle.canonical_bytes().unwrap()).unwrap();
  assert_eq!(restored, bundle);
  let mut changed = outputs.clone();
  changed.documents[1].bytes[0] ^= 1;
  assert!(verify_factory_protected_test_bundle(&intent, &execution, &changed, &plan, &requirement, time(31)).is_err());
  let mut missing = outputs.clone();
  missing.documents.pop();
  assert!(verify_factory_protected_test_bundle(&intent, &execution, &missing, &plan, &requirement, time(31)).is_err());
  let foreign = ProtectedTestPlan::new(
    FactoryDigest::from_bytes([98; 32]),
    plan.subject().clone(),
    ProtectedTestCoverage::new(plan.classes().to_vec(), 4, 9000, 4).unwrap(),
    time(900),
  )
  .unwrap();
  assert!(
    verify_factory_protected_test_bundle(&intent, &execution, &outputs, &foreign, &requirement, time(31)).is_err()
  );
}

#[test]
fn protected_materialization_requires_an_explicit_exact_selection_and_retained_files() {
  // The implementation context deliberately contains only its declared task.
  let (_, admitted, _, input, node) = execution_fixture(FlowNodeKind::BuildCommand);
  let intent = FlowBuildIntent::new(input.clone(), &admitted, node, BudgetUsage::default(), 7).unwrap();
  let builds = Builds::new();
  let doc = document_kind(
    &builds,
    &key("tests"),
    &reference("private.inventory"),
    b"private assertions".to_vec(),
    reference("capture"),
    EvidenceOutputKind::Artifact,
  );
  let mut manifest = document_kind(
    &builds,
    &key("inventory"),
    &reference("private.inventory"),
    b"private inventory".to_vec(),
    reference("capture"),
    EvidenceOutputKind::Artifact,
  );
  let mut identity = manifest.record.identity().clone();
  identity.lease_id = doc.record.identity().lease_id;
  let row = octacity_server_artifacts::ArtifactRecord::pending(identity.clone(), time(30)).unwrap();
  let row = row
    .transition(
      &identity,
      row.version(),
      octacity_server_artifacts::ArtifactEvent::BeginVerification,
      time(30),
    )
    .unwrap();
  manifest.record = row
    .transition(
      &identity,
      row.version(),
      octacity_server_artifacts::ArtifactEvent::Publish,
      time(30),
    )
    .unwrap();
  let plan = ProtectedTestPlan::new(
    intent.input().digest().unwrap(),
    intent.input().context().unwrap().subject().clone(),
    ProtectedTestCoverage::new(vec![key("custom")], 2, 9000, 4).unwrap(),
    time(900),
  )
  .unwrap();
  let bundle = ProtectedTestBundle::new(
    plan,
    crate::factory::execution::factory_node_build::artifact_reference(&manifest).unwrap(),
    vec![ProtectedTestFile {
      class: key("custom"),
      path: FactoryRepositoryPath::new("acceptance.rs").unwrap(),
      artifact: crate::factory::execution::factory_node_build::artifact_reference(&doc).unwrap(),
    }],
    crate::factory::execution::factory_node_build::document_producer(&manifest),
    time(30),
    time(900),
  )
  .unwrap();
  assert!(
    factory_protected_test_materialization(
      &input,
      &bundle,
      &manifest.record,
      std::slice::from_ref(&doc.record),
      time(31)
    )
    .is_err(),
    "a sequenced implementation Job cannot acquire hidden files from an unselected bundle"
  );
  let prior = input.context().unwrap();
  let subject = prior.subject().clone();
  let artifact = bundle.artifact().clone();
  let entry = ContextManifestEntry::new(
    ContextSourceKind::Evidence,
    key("selected.tests"),
    subject.clone(),
    FactoryContextReference::Artifact(artifact.clone()),
    artifact.content_digest(),
    artifact.encoded_size(),
    FactorySafeText::new("Exact validation-only selection").unwrap(),
    FactoryDigest::from_bytes([1; 32]),
  )
  .unwrap();
  let context = ContextManifest::new(
    ContextManifestId::generate(),
    subject,
    prior.construction_policy_digest(),
    vec![entry],
  )
  .unwrap();
  let validator = input.clone().with_context(context, vec![]).unwrap();
  let inputs = factory_protected_test_materialization(
    &validator,
    &bundle,
    &manifest.record,
    std::slice::from_ref(&doc.record),
    time(31),
  )
  .unwrap();
  let baseline = FactoryProtectedTestObservationInputs::new(
    &validator,
    &bundle,
    &manifest.record,
    std::slice::from_ref(&doc.record),
    time(31),
  )
  .unwrap();
  assert_eq!(baseline.inputs(), inputs);
  assert!(baseline.matches(&validator).unwrap());
  assert!(
    !baseline.matches(&input).unwrap(),
    "a different invocation cannot reuse the private input proof"
  );
  assert!(
    FactoryProtectedTestObservationInputs::new(
      &input,
      &bundle,
      &manifest.record,
      std::slice::from_ref(&doc.record),
      time(31),
    )
    .is_err(),
    "an invocation without the private selection cannot acquire it"
  );
  assert_eq!(inputs.len(), 2);
  assert!(
    inputs
      .iter()
      .any(|file| file.destination == "/octacity/protected/tests/acceptance.rs"
        && file.sha256 == FactoryDigest::content_sha256(&doc.bytes).to_string())
  );
  assert_eq!(
    factory_protected_test_materialization(
      &validator,
      &bundle,
      &manifest.record,
      std::slice::from_ref(&doc.record),
      time(32)
    )
    .unwrap(),
    inputs
  );
  assert!(factory_protected_test_materialization(&validator, &bundle, &manifest.record, &[], time(31)).is_err());
  assert!(
    factory_protected_test_materialization(
      &validator,
      &bundle,
      &manifest.record,
      std::slice::from_ref(&doc.record),
      time(901)
    )
    .is_ok(),
    "actual retained files remain usable beyond the minimum plan guarantee"
  );
  assert!(
    factory_protected_test_materialization(&validator, &bundle, &manifest.record, &[doc.record], time(10001)).is_err(),
    "the actual Artifact deletion policy still bounds every signed input"
  );
}

#[test]
fn author_executor_keeps_private_inventory_out_of_the_common_result_and_restores_it_after_restart() {
  retained_author_fixture();
}
pub(crate) struct RetainedAuthorFixture {
  pub(crate) work: WorkEnvelope,
  pub(crate) admitted: AdmittedFlow,
  pub(crate) intent: FlowBuildIntent,
  pub(crate) execution: FlowBuildExecution,
  pub(crate) record: FlowNodeRecord,
  pub(crate) completion: NodeAttemptCompletion,
  pub(crate) manifest: FactoryNodeBuildOutputDocument,
  pub(crate) file: FactoryNodeBuildOutputDocument,
  pub(crate) bundle: ProtectedTestBundle,
  pub(crate) requirement: EvidenceRequirement,
  pub(crate) builds: std::sync::Arc<Builds>,
}
pub(crate) fn retained_author_fixture() -> RetainedAuthorFixture {
  retained_author_fixture_with_flow(work(), |admitted, input, node| {
    (admitted, input, node, BudgetUsage::default())
  })
}
pub(crate) fn retained_author_fixture_with_flow(
  work: WorkEnvelope,
  extend: impl FnOnce(AdmittedFlow, FlowNodeInput, NodeAttempt) -> (AdmittedFlow, FlowNodeInput, NodeAttempt, BudgetUsage),
) -> RetainedAuthorFixture {
  retained_author_fixture_with_contract(work, None, extend)
}
pub(crate) fn retained_author_fixture_with_contract(
  work: WorkEnvelope,
  accepted_contract: Option<FactoryDigest>,
  extend: impl FnOnce(AdmittedFlow, FlowNodeInput, NodeAttempt) -> (AdmittedFlow, FlowNodeInput, NodeAttempt, BudgetUsage),
) -> RetainedAuthorFixture {
  retained_author_fixture_with_contract_and_reserved_inputs(work, accepted_contract, 4, time(900), extend)
}
pub(crate) fn retained_author_fixture_with_contract_and_reserved_inputs(
  work: WorkEnvelope,
  accepted_contract: Option<FactoryDigest>,
  reserved_inputs: u16,
  valid_until: octacity_server_domain::Timestamp,
  extend: impl FnOnce(AdmittedFlow, FlowNodeInput, NodeAttempt) -> (AdmittedFlow, FlowNodeInput, NodeAttempt, BudgetUsage),
) -> RetainedAuthorFixture {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    use std::sync::Arc;
    let tool = reference("tests.capture");
    let requirement = EvidenceRequirement::new(
      key("private.inventory"),
      EvidenceOutputKind::Artifact,
      reference("tests.inventory"),
      tool.clone(),
      reference("runner"),
    );
    let text = || FlowValueSchema::String {
      min_bytes: 1,
      max_bytes: 64,
    };
    let schema = FlowDataSchema::new(
      key("public.coverage"),
      key("v1"),
      FlowValueSchema::Object {
        fields: std::collections::BTreeMap::from([
          (key("accepted_contract"), FlowFieldSchema::required(text())),
          (
            key("classes"),
            FlowFieldSchema::required(FlowValueSchema::Array {
              item: Box::new(text()),
              min_items: 1,
              max_items: 4,
            }),
          ),
        ]),
      },
    )
    .unwrap();
    let mut binding = binding(work.subject().project_id());
    binding.result_tool = Some(tool.clone());
    binding.result_output = key("public.coverage");
    binding.evidence = vec![requirement.clone()];
    let (work, admitted, schema, input, node) =
      execution_fixture_for_work_with_binding(FlowNodeKind::Reasoning, work, binding, None, Some(schema));
    let (admitted, input, node, usage_before) = extend(admitted, input, node);
    let intent = FlowBuildIntent::new(
      input.clone(),
      &admitted,
      node.clone(),
      usage_before,
      i64::from(work.priority().get()),
    )
    .unwrap();
    let plan = ProtectedTestPlan::new(
      accepted_contract.unwrap_or_else(|| input.digest().unwrap()),
      input.context().unwrap().subject().clone(),
      ProtectedTestCoverage::new(vec![key("custom")], 4, 9000, reserved_inputs).unwrap(),
      valid_until,
    )
    .unwrap();
    struct Plan(ProtectedTestPlan);
    #[async_trait::async_trait]
    impl FactoryProtectedTestPlanSource for Plan {
      async fn frozen_plan(&self, _: &FlowBuildIntent) -> Result<ProtectedTestPlan, ApplicationError> {
        Ok(self.0.clone())
      }
    }
    let builds = Arc::new(Builds::new());
    *builds.state.lock().unwrap() = octacity_server_orchestrator::BuildState::Succeeded;
    let mut file = document_kind(
      &builds,
      &key("hidden.file"),
      requirement.schema(),
      b"PRIVATE_EXPECTATION".to_vec(),
      tool.clone(),
      EvidenceOutputKind::Artifact,
    );
    file.plugin = intent.profile().plugin.clone();
    let inventory = FactoryProtectedTestInventory {
      supplement: None,
      transcript: None,
      plan_digest: plan.digest().unwrap(),
      input_digest: input.digest().unwrap(),
      node_attempt_id: node.id(),
      files: vec![ProtectedTestFile {
        class: key("custom"),
        path: FactoryRepositoryPath::new("hidden.rs").unwrap(),
        artifact: crate::factory::execution::factory_node_build::artifact_reference(&file).unwrap(),
      }],
    };
    let mut manifest = document_kind(
      &builds,
      requirement.kind(),
      requirement.schema(),
      serde_json::to_vec(&inventory).unwrap(),
      tool.clone(),
      EvidenceOutputKind::Artifact,
    );
    let mut identity = manifest.record.identity().clone();
    identity.lease_id = file.record.identity().lease_id;
    let row = octacity_server_artifacts::ArtifactRecord::pending(identity.clone(), time(30)).unwrap();
    let row = row
      .transition(
        &identity,
        row.version(),
        octacity_server_artifacts::ArtifactEvent::BeginVerification,
        time(30),
      )
      .unwrap();
    manifest.record = row
      .transition(
        &identity,
        row.version(),
        octacity_server_artifacts::ArtifactEvent::Publish,
        time(30),
      )
      .unwrap();
    let public = ProtectedTestHandoff {
      accepted_contract: plan.accepted_contract(),
      classes: plan.classes().to_vec(),
    };
    let mut handoff = document_kind(
      &builds,
      &intent.profile().result_output,
      schema.reference(),
      serde_json::to_vec(&public).unwrap(),
      tool,
      EvidenceOutputKind::Report,
    );
    let publication_at = time(30).max(node.started_at());
    for document in [&mut file, &mut manifest, &mut handoff] {
      let identity = document.record.identity().clone();
      let pending = octacity_server_artifacts::ArtifactRecord::pending(identity.clone(), publication_at).unwrap();
      let verifying = pending
        .transition(
          &identity,
          pending.version(),
          octacity_server_artifacts::ArtifactEvent::BeginVerification,
          publication_at,
        )
        .unwrap();
      document.record = verifying
        .transition(
          &identity,
          verifying.version(),
          octacity_server_artifacts::ArtifactEvent::Publish,
          publication_at,
        )
        .unwrap();
    }
    let outputs = FactoryNodeBuildOutputs {
      execution: FactoryNodeBuildExecutionFacts {
        profile: intent.profile().clone(),
        input_digest: input.digest().unwrap(),
        permissions: intent.permissions().clone(),
        budget: intent.budget(),
        deadline: node.deadline(),
      },
      usage: BudgetUsage {
        attempts: 1,
        output_bytes: (file.bytes.len() + manifest.bytes.len() + handoff.bytes.len()) as u64,
        ..Default::default()
      },
      documents: vec![manifest.clone(), file.clone(), handoff],
      verified_at: publication_at,
      fresh_until: valid_until,
    };
    let source = Arc::new(crate::factory_node_test_support::Outputs(Some(outputs)));
    let executor = FactoryProtectedTestAuthoringAdapter::new(
      builds.clone(),
      source,
      Arc::new(Plan(plan.clone())),
      requirement.clone(),
    );
    let request = || FactoryNodeExecutionRequest {
      run_id: input.factory_run_id(),
      admitted: &admitted,
      work: &work,
      input: &input,
      attempt: &node,
      build: Some(&intent),
      ownership: FactoryClaimOwnership::new(node.owner().clone(), node.claim()),
      observed_at: time(31),
    };
    let FactoryNodeExecutionStep::Waiting {
      execution: Some(accepted),
    } = executor.observe(request()).await.unwrap()
    else {
      panic!("author admission must retain execution before observing outputs");
    };
    assert_eq!(accepted.build_id(), builds.acceptance.build_id);
    assert_eq!(accepted.attempt_id(), builds.acceptance.attempt_id);
    let step = executor.observe(request()).await.unwrap();
    assert_eq!(builds.requests.lock().unwrap().len(), 1);

    let FactoryNodeExecutionStep::Completed {
      record,
      execution: Some(execution),
      usage,
      ..
    } = step
    else {
      panic!("author must complete through ordinary Build")
    };
    assert_eq!(record.payload().value(), &serde_json::to_value(public).unwrap());
    let metadata = record.metadata().unwrap();
    assert!(metadata["build"]["outputs"]["private.inventory"]["data"].is_null());
    assert!(!serde_json::to_string(&record).unwrap().contains("PRIVATE_EXPECTATION"));
    let definition = admitted.closure().definition(input.definition()).unwrap();
    let completion = record
      .completion(
        &node,
        definition,
        FactoryClaimOwnership::new(node.owner().clone(), node.claim()),
        usage,
        time(31),
      )
      .unwrap();
    let recovered = FlowNodeRecord::restore(
      &serde_json::to_vec(&record).unwrap(),
      &input,
      &node,
      &admitted,
      &schema,
      &completion,
    )
    .unwrap();
    assert_eq!(&recovered, record.as_ref());
    let recovered_intent = FlowBuildIntent::restore(
      &serde_json::to_vec(&intent).unwrap(),
      &input,
      &admitted,
      &node,
      intent.operation_id().unwrap(),
    )
    .unwrap();
    let recovered_plan: ProtectedTestPlan = serde_json::from_slice(&serde_json::to_vec(&plan).unwrap()).unwrap();
    let restored = restore_factory_protected_test_bundle(
      &recovered,
      &recovered_intent,
      &execution,
      &manifest,
      &recovered_plan,
      &requirement,
      time(32),
    )
    .unwrap();
    assert_eq!(restored.files(), inventory.files);
    assert_eq!(
      restored.public_handoff(),
      serde_json::from_value(record.payload().value().clone()).unwrap()
    );
    RetainedAuthorFixture {
      work,
      admitted,
      intent,
      execution: *execution,
      record: *record,
      completion,
      manifest,
      file,
      bundle: restored,
      requirement,
      builds,
    }
  })
}

#[test]
fn validation_freezes_both_inputs_and_rejects_replayed_or_incomplete_reports() {
  verify_validation_materialization(false);
}

#[test]
fn candidate_preparation_reasons_are_closed_and_cannot_turn_into_passed_assertions() {
  let fixture = verify_validation_materialization(false);
  let mut value: serde_json::Value = serde_json::from_slice(&fixture.document.bytes).unwrap();
  value["classes"][0]["outcome"] = serde_json::json!("indeterminate");
  for reason in [
    "dependency_mismatch",
    "generated_contract_mismatch",
    "toolchain_unavailable",
    "preparation_timed_out",
    "check_execution_failed",
    "check_timed_out",
    "check_output_limit_exceeded",
    "check_dependency_unavailable",
    "check_browser_unavailable",
    "assertion_result_missing",
  ] {
    value["classes"][0]["preparation_failure"] = serde_json::json!(reason);
    let report: FactoryProtectedValidationReport = serde_json::from_value(value.clone()).unwrap();
    assert_eq!(
      fixture.materialized.verify_report(&report).unwrap(),
      DeterministicGateOutcome::Indeterminate
    );
    for outcome in [DeterministicGateOutcome::Passed, DeterministicGateOutcome::Failed] {
      let mut forged = report.clone();
      forged.classes[0].outcome = outcome;
      assert!(fixture.materialized.verify_report(&forged).is_err());
    }
  }
  value["classes"][0]["preparation_failure"] = serde_json::json!("private-process-error");
  assert!(serde_json::from_value::<FactoryProtectedValidationReport>(value).is_err());
}

#[test]
fn candidate_assertion_feedback_is_numeric_closed_bounded_and_only_describes_failed_assertions() {
  let fixture = verify_validation_materialization(false);
  let mut value: serde_json::Value = serde_json::from_slice(&fixture.document.bytes).unwrap();
  value["classes"][0]["outcome"] = serde_json::json!("failed");
  let assertion = serde_json::json!({"acceptance_line":2,"comparison":"greater","expected":20,"actual":10});
  value["classes"][0]["assertions"] = serde_json::json!([assertion.clone()]);
  let report: FactoryProtectedValidationReport = serde_json::from_value(value.clone()).unwrap();
  assert_eq!(
    fixture.materialized.verify_report(&report).unwrap(),
    DeterministicGateOutcome::Failed
  );
  for (field, private) in [
    ("source", serde_json::json!("private-test-code")),
    ("actual", serde_json::json!("private-stack")),
  ] {
    let mut forged = value.clone();
    forged["classes"][0]["assertions"][0][field] = private;
    assert!(serde_json::from_value::<FactoryProtectedValidationReport>(forged).is_err());
  }
  for invalid in [
    serde_json::json!({"acceptance_line":0,"comparison":"greater","expected":20,"actual":10}),
    serde_json::json!({"acceptance_line":2,"comparison":"greater","expected":20,"actual":30}),
  ] {
    let mut forged = value.clone();
    forged["classes"][0]["assertions"] = serde_json::json!([invalid]);
    let report = serde_json::from_value(forged).unwrap();
    assert!(fixture.materialized.verify_report(&report).is_err());
  }
  value["classes"][0]["assertions"] = serde_json::json!(vec![assertion; 33]);
  assert!(
    fixture
      .materialized
      .verify_report(&serde_json::from_value(value).unwrap())
      .is_err()
  );
}

#[test]
fn protected_class_cannot_supply_repository_target_evidence() {
  let fixture = verify_validation_materialization(false);
  let mut report: serde_json::Value = serde_json::from_slice(&fixture.document.bytes).unwrap();
  report["classes"][0]["repository_targets"] = serde_json::json!([{"target":"private_canary","outcome":"passed"}]);
  let report = serde_json::from_value(report).unwrap();
  assert!(fixture.materialized.verify_report(&report).is_err());
}

#[test]
fn validation_requires_captured_public_deliverables_and_rejects_protected_file_copying() {
  verify_validation_materialization(true);
}

#[test]
fn legacy_verifier_without_target_results_retains_the_exact_stop_reason() {
  let published = crate::delivery_v7_template_fixture().data_schemas().unwrap();
  let FlowValueSchema::Object { fields } = published[&key("protected_validation_input")].shape() else {
    panic!("expected the published validation input object");
  };
  let checks = key("repository_checks");
  let schema = FlowDataSchema::new(
    key("factory.base.protected_validation_input"),
    key("v3"),
    FlowValueSchema::Object {
      fields: std::collections::BTreeMap::from([(checks.clone(), fields[&checks].clone())]),
    },
  )
  .unwrap();
  let fixture = validation_fixture_with_input(
    false,
    Some((
      schema,
      serde_json::json!({
        "repository_checks":[{"class":"repository.unit","argv":["python3","-m","unittest","test_project"]}]
      }),
    )),
    |_, admitted, input, node| (admitted, input, node),
  );
  let report_schema = fixture.admitted.data_schema(fixture.requirement.schema()).unwrap();
  let mut report: serde_json::Value = serde_json::from_slice(&fixture.document.bytes).unwrap();
  assert!(FlowVerifiedBuildData::new(report_schema.clone(), report.clone()).is_ok());
  report["classes"][1]["repository_targets"] = serde_json::json!([]);
  assert!(FlowVerifiedBuildData::new(report_schema.clone(), report.clone()).is_err());
  assert_ne!(fixture.requirement.kind(), &fixture.intent.profile().result_output);
  use crate::factory::commands::factory_command_output_source::protected_validation_output_rejection;
  assert_eq!(
    protected_validation_output_rejection(
      &fixture.requirement,
      &fixture.requirement,
      &fixture.materialized,
      report_schema,
      &report,
    ),
    Some(FlowResultRejection::RepositoryCheckTargets)
  );
  assert_eq!(
    protected_validation_output_rejection(
      &fixture.requirement,
      &fixture.facts_requirement,
      &fixture.materialized,
      report_schema,
      &report,
    ),
    None
  );
  let mut duplicated = report.clone();
  let repeated = duplicated["classes"][1].clone();
  duplicated["classes"].as_array_mut().unwrap().push(repeated);
  assert_eq!(
    fixture
      .materialized
      .empty_repository_targets_rejection(report_schema, &duplicated),
    Some(FlowResultRejection::RepositoryChecks {
      missing: vec![],
      duplicated: vec![key("repository.unit")],
      unexpected: 0,
    })
  );
  report["input_digest"] = serde_json::json!("a".repeat(64));
  assert_eq!(
    fixture
      .materialized
      .empty_repository_targets_rejection(report_schema, &report),
    None
  );
}
pub(crate) struct ValidationFixture {
  pub(crate) work: WorkEnvelope,
  pub(crate) admitted: AdmittedFlow,
  pub(crate) schema: FlowDataSchema,
  pub(crate) intent: FlowBuildIntent,
  pub(crate) materialized: FactoryProtectedValidationMaterialization,
  pub(crate) completed: FactoryNodeBuildCompletion,
  pub(crate) document: FactoryNodeBuildOutputDocument,
  pub(crate) requirement: EvidenceRequirement,
  pub(crate) facts_requirement: EvidenceRequirement,
  pub(crate) builds: std::sync::Arc<Builds>,
  pub(crate) evidence: EvidenceManifest,
  outputs: FactoryNodeBuildOutputs,
}

#[test]
fn validation_projects_the_server_expiry_for_legacy_deadline_facts() {
  let mut fixture = verify_validation_materialization(false);
  let intent = &fixture.intent;
  let deadline = intent.node().deadline();
  let observed_at = time(deadline.unix_millis() + 1);
  let ownership = FactoryClaimOwnership::new(
    intent.node().owner().clone(),
    FactoryClaim::new(
      FactoryClaimFence::new(FactoryDigest::from_bytes([82; 32])),
      observed_at,
      time(observed_at.unix_millis() + 20),
    )
    .unwrap(),
  );
  let document = &mut fixture.outputs.documents[2];
  let mut raw: serde_json::Value = serde_json::from_slice(&document.bytes).unwrap();
  raw["fresh_until"] = serde_json::json!(deadline);
  *document = document_kind(
    &fixture.builds,
    fixture.facts_requirement.kind(),
    fixture.facts_requirement.schema(),
    serde_json::to_vec(&raw).unwrap(),
    fixture.facts_requirement.tool().clone(),
    EvidenceOutputKind::Report,
  );
  let digest = FactoryDigest::content_sha256(&document.bytes);
  fixture.outputs.usage.output_bytes = fixture.outputs.documents.iter().map(|doc| doc.bytes.len() as u64).sum();
  struct Inputs(FactoryProtectedValidationMaterialization);
  #[async_trait::async_trait]
  impl FactoryProtectedValidationInputSource for Inputs {
    async fn materialization(
      &self,
      _: &FlowBuildIntent,
    ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
      Ok(self.0.clone())
    }
  }
  let adapter = FactoryProtectedValidationAdapter::new(
    fixture.builds.clone(),
    std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(fixture.outputs))),
    std::sync::Arc::new(Inputs(fixture.materialized)),
    fixture.requirement,
    fixture.facts_requirement,
    crate::factory_node_test_support::clock(),
  );
  let observation = crate::factory::admission::tests::factory_admission_tests::run_ready(adapter.observe(
    FactoryNodeExecutionRequest {
      run_id: intent.input().factory_run_id(),
      admitted: &fixture.admitted,
      work: &fixture.work,
      input: intent.input(),
      attempt: intent.node(),
      build: Some(intent),
      ownership,
      observed_at,
    },
  ))
  .unwrap();
  let FactoryNodeExecutionStep::Completed { record, .. } = observation else {
    panic!("the Flow must be able to consume the result after the verifier deadline: {observation:?}");
  };
  let metadata = record.metadata().unwrap();
  assert_eq!(
    metadata.pointer("/build/outputs/validation.facts/data/payload/value/fresh_until"),
    Some(&serde_json::json!(900))
  );
  let evidence = record
    .build_provenance()
    .unwrap()
    .outputs()
    .iter()
    .find(|row| row.name == key("validation.facts"))
    .unwrap();
  assert_eq!(evidence.artifact.content_digest(), digest);
  assert_eq!(
    ValidationFacts::from_record(&fixture.completed.record, "validation.facts")
      .unwrap()
      .fresh_until,
    time(500)
  );
}

pub(crate) fn verify_validation_materialization(require_deliverables: bool) -> ValidationFixture {
  validation_fixture_with_flow(require_deliverables, |_, admitted, input, node| (admitted, input, node))
}
pub(crate) fn validation_fixture_with_flow(
  require_deliverables: bool,
  extend: impl FnOnce(&WorkEnvelope, AdmittedFlow, FlowNodeInput, NodeAttempt) -> (AdmittedFlow, FlowNodeInput, NodeAttempt),
) -> ValidationFixture {
  validation_fixture_with_input(require_deliverables, None, extend)
}

fn validation_fixture_with_input(
  require_deliverables: bool,
  check_input: Option<(FlowDataSchema, serde_json::Value)>,
  extend: impl FnOnce(&WorkEnvelope, AdmittedFlow, FlowNodeInput, NodeAttempt) -> (AdmittedFlow, FlowNodeInput, NodeAttempt),
) -> ValidationFixture {
  let template = if check_input.is_some() {
    crate::delivery_v7_template_fixture()
  } else {
    crate::factory_node_test_support::fixtures::supplied_base_flow_template()
  };
  let report_schema = template
    .data_schemas()
    .unwrap()
    .remove(&key("protected_validation_report"))
    .unwrap();
  let work = work();
  let mut binding = binding(work.subject().project_id());
  if require_deliverables {
    binding = crate::factory::artifacts::tests::factory_node_capture_tests::deliverable_binding(binding);
  }
  let requirement = EvidenceRequirement::new(
    key("validation.report"),
    EvidenceOutputKind::Report,
    report_schema.reference().clone(),
    binding.tool.clone(),
    binding.plugin.clone(),
  );
  let facts_schema = template
    .data_schemas()
    .unwrap()
    .remove(&key("protected_validation_facts"))
    .unwrap();
  let facts_requirement = EvidenceRequirement::new(
    key("validation.facts"),
    EvidenceOutputKind::Report,
    facts_schema.reference().clone(),
    binding.tool.clone(),
    binding.plugin.clone(),
  );
  binding.evidence.push(requirement.clone());
  binding.evidence.push(facts_requirement.clone());
  let input_schema = check_input.as_ref().map(|(schema, _)| schema.clone());
  let (_, admitted, schema, input, node) = match check_input {
    Some((schema, value)) => command_fixture_with_input(work.clone(), binding.clone(), schema, value),
    None => {
      execution_fixture_for_work_with_binding(FlowNodeKind::BuildCommand, work.clone(), binding.clone(), None, None)
    }
  };
  let repository_targets_required = input.payload().schema().version() == &key("v3");
  let mut schemas = vec![schema.clone(), report_schema, facts_schema];
  schemas.extend(input_schema);
  let admitted = admitted.with_data_schemas(schemas).unwrap();
  let (admitted, input, node) = extend(&work, admitted, input, node);
  let capture_intent = FlowBuildIntent::new(
    input.clone(),
    &admitted,
    node.clone(),
    BudgetUsage::default(),
    i64::from(work.priority().get()),
  )
  .unwrap();
  let builds = Builds::new();
  let execution = FlowBuildExecution::new(
    &capture_intent,
    builds.acceptance.build_id,
    builds.acceptance.attempt_id,
    builds.acceptance.job_ids.clone(),
  )
  .unwrap();
  let mut captured =
    crate::factory::artifacts::tests::factory_node_capture_tests::capture_outputs(&capture_intent, &builds, "base");
  if require_deliverables {
    crate::factory::artifacts::tests::factory_node_capture_tests::complete_deliverable_outputs(
      &mut captured,
      FactoryDigest::content_sha256(b"public unit test"),
    );
  }
  let candidate = verify_factory_node_change_set(
    &capture_intent,
    &execution,
    &captured,
    &reference("git.capture"),
    time(31),
  )
  .unwrap();
  let author = Builds::new();
  let file = document_kind(
    &author,
    &key("private.file"),
    &reference("tests.inventory"),
    b"PRIVATE_VALUE".to_vec(),
    reference("capture"),
    EvidenceOutputKind::Artifact,
  );
  let mut manifest = document_kind(
    &author,
    &key("private.inventory"),
    &reference("tests.inventory"),
    b"inventory".to_vec(),
    reference("capture"),
    EvidenceOutputKind::Artifact,
  );
  let mut identity = manifest.record.identity().clone();
  identity.lease_id = file.record.identity().lease_id;
  let row = octacity_server_artifacts::ArtifactRecord::pending(identity.clone(), time(30)).unwrap();
  let row = row
    .transition(
      &identity,
      row.version(),
      octacity_server_artifacts::ArtifactEvent::BeginVerification,
      time(30),
    )
    .unwrap();
  manifest.record = row
    .transition(
      &identity,
      row.version(),
      octacity_server_artifacts::ArtifactEvent::Publish,
      time(30),
    )
    .unwrap();
  let plan = ProtectedTestPlan::new(
    if require_deliverables {
      "a".repeat(64).parse().unwrap()
    } else {
      input.digest().unwrap()
    },
    input.context().unwrap().subject().clone(),
    ProtectedTestCoverage::new(vec![key("project.custom")], 4, 9000, 4).unwrap(),
    time(900),
  )
  .unwrap();
  let bundle = ProtectedTestBundle::new(
    plan,
    crate::factory::execution::factory_node_build::artifact_reference(&manifest).unwrap(),
    vec![ProtectedTestFile {
      class: key("project.custom"),
      path: FactoryRepositoryPath::new("acceptance.rs").unwrap(),
      artifact: crate::factory::execution::factory_node_build::artifact_reference(&file).unwrap(),
    }],
    crate::factory::execution::factory_node_build::document_producer(&manifest),
    time(30),
    time(900),
  )
  .unwrap();
  let deliverables = if require_deliverables {
    let checked = verify_factory_node_candidate_deliverables(
      &capture_intent,
      &execution,
      &captured,
      &reference("git.capture"),
      time(31),
    )
    .unwrap();
    checked.verify_protected(&bundle).unwrap();
    let mut copied = captured.clone();
    crate::factory::artifacts::tests::factory_node_capture_tests::complete_deliverable_outputs(
      &mut copied,
      FactoryDigest::content_sha256(b"PRIVATE_VALUE"),
    );
    let copied = verify_factory_node_candidate_deliverables(
      &capture_intent,
      &execution,
      &copied,
      &reference("git.capture"),
      time(31),
    )
    .unwrap();
    assert!(
      copied.verify_protected(&bundle).is_err(),
      "public-path disclosure must fail despite model success"
    );
    Some(checked)
  } else {
    None
  };
  let subject = FactoryTaskSubject::Candidate(candidate.subject().clone());
  let entries = captured
    .documents
    .iter()
    .chain([&manifest])
    .map(|doc| {
      let artifact = crate::factory::execution::factory_node_build::artifact_reference(doc).unwrap();
      ContextManifestEntry::new(
        ContextSourceKind::Evidence,
        key(doc.record.identity().logical_name.as_str()),
        subject.clone(),
        FactoryContextReference::Artifact(artifact.clone()),
        artifact.content_digest(),
        artifact.encoded_size(),
        FactorySafeText::new("Explicit exact validator input").unwrap(),
        FactoryDigest::from_bytes([1; 32]),
      )
      .unwrap()
    })
    .collect();
  let context = ContextManifest::new(
    ContextManifestId::generate(),
    subject,
    FactoryDigest::from_bytes([1; 32]),
    entries,
  )
  .unwrap();
  let (selected, node) = crate::factory_node_test_support::input_with_candidate_context(
    &admitted,
    input,
    &node,
    candidate.subject().clone(),
  );
  let selected = selected.with_context(context.clone(), vec![]).unwrap();
  let mut wire = serde_json::to_value(&node).unwrap();
  wire["input_digest"] = serde_json::to_value(selected.digest().unwrap()).unwrap();
  let node: NodeAttempt = serde_json::from_value(wire).unwrap();
  let intent = FlowBuildIntent::new(
    selected,
    &admitted,
    node,
    BudgetUsage::default(),
    i64::from(work.priority().get()),
  )
  .unwrap();
  let request = || FactoryProtectedValidationRequest {
    deliverables: deliverables.as_ref(),
    intent: &intent,
    candidate: &candidate,
    candidate_bundle: &captured.documents[0].record,
    candidate_manifest: &captured.documents[1].record,
    tests: &bundle,
    test_manifest: &manifest.record,
    test_files: std::slice::from_ref(&file.record),
    observed_at: time(31),
  };
  let materialized = factory_protected_validation_materialization(request()).unwrap();
  if require_deliverables {
    assert!(
      factory_protected_validation_materialization(FactoryProtectedValidationRequest {
        deliverables: None,
        ..request()
      })
      .is_err()
    );
  }
  for root in [octacity_protocol::FACTORY_SOURCE_ROOT, "/workspace", "/octacity", "/"] {
    let permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
      mounts: vec![MountPermission::new(
        FactoryPath::new(root).unwrap(),
        MountMode::ReadWrite,
      )],
      ..Default::default()
    })
    .unwrap();
    let (_, unsafe_admitted, _, unsafe_input, unsafe_node) = execution_fixture_with_permissions(
      FlowNodeKind::BuildCommand,
      work.clone(),
      binding.clone(),
      None,
      permissions,
    );
    let unsafe_input = unsafe_input.with_context(context.clone(), vec![]).unwrap();
    let (unsafe_input, unsafe_node) = crate::factory_node_test_support::input_with_candidate_context(
      &unsafe_admitted,
      unsafe_input,
      &unsafe_node,
      candidate.subject().clone(),
    );
    let unsafe_intent =
      FlowBuildIntent::new(unsafe_input, &unsafe_admitted, unsafe_node, BudgetUsage::default(), 7).unwrap();
    let unsafe_request = FactoryProtectedValidationRequest {
      intent: &unsafe_intent,
      ..request()
    };
    assert!(
      factory_protected_validation_materialization(unsafe_request).is_err(),
      "writable {root} must not alter the exact candidate or protected tests"
    );
  }
  let managed = octacity_protocol::ProtectedInputV3 {
    artifact_id: octacity_server_domain::ArtifactId::generate().to_string(),
    size_bytes: 1,
    sha256: "ab".repeat(32),
    media_type: "application/json".to_owned(),
    destination: "/octacity/protected/managed.json".to_owned(),
  };
  assert_eq!(
    materialized
      .wire_inputs(std::slice::from_ref(&managed))
      .unwrap()
      .1
      .len(),
    5
  );
  let mut extra = managed.clone();
  extra.artifact_id = octacity_server_domain::ArtifactId::generate().to_string();
  extra.destination = "/octacity/protected/extra.json".to_owned();
  assert!(
    materialized.wire_inputs(&[managed, extra]).is_err(),
    "compiler-owned documents must fit the same reserved capacity as candidate and inventory"
  );
  let repeated = factory_protected_validation_materialization(request()).unwrap();
  assert_eq!(
    materialized.wire_inputs(&[]).unwrap(),
    repeated.wire_inputs(&[]).unwrap()
  );
  assert_eq!(materialized.input_digest().unwrap(), repeated.input_digest().unwrap());
  let mut report = FactoryProtectedValidationReport {
    changeset_id: candidate.id(),
    candidate: candidate.subject().clone(),
    tests: bundle.artifact().clone(),
    input_digest: materialized.input_digest().unwrap(),
    classes: vec![FactoryProtectedValidationClassResult {
      preparation_failure: None,
      assertions: vec![],
      repository_failure: None,
      repository_targets: vec![],
      class: key("project.custom"),
      outcome: DeterministicGateOutcome::Passed,
    }],
  };
  if repository_targets_required {
    report.classes.push(
      serde_json::from_value(serde_json::json!({
        "class":"repository.unit","outcome":"passed",
        "repository_targets":[{"target":"test_project","outcome":"passed"}]
      }))
      .unwrap(),
    );
  }
  materialized.verify_report(&report).unwrap();
  assert_eq!(
    repeated.verify_report(&report).unwrap(),
    DeterministicGateOutcome::Passed
  );
  let mut changed = report.clone();
  changed.tests = FactoryArtifactReference::new(
    report.tests.artifact_id(),
    FactoryDigest::from_bytes([89; 32]),
    report.tests.encoded_size(),
  )
  .unwrap();
  assert!(materialized.verify_report(&changed).is_err());
  let mut changed = report.clone();
  changed.candidate = CandidateSubject::new(
    candidate.subject().exact().clone(),
    octacity_server_domain::ImmutableRevision::new("other").unwrap(),
    FactoryDigest::from_bytes([88; 32]),
  );
  assert!(materialized.verify_report(&changed).is_err());
  let mut missing = report.clone();
  missing.classes.clear();
  assert!(materialized.verify_report(&missing).is_err());
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let validator = std::sync::Arc::new(Builds::new());
    *validator.state.lock().unwrap() = octacity_server_orchestrator::BuildState::Succeeded;
    let report_doc = document_kind(
      &validator,
      requirement.kind(),
      requirement.schema(),
      serde_json::to_vec(&report).unwrap(),
      requirement.tool().clone(),
      EvidenceOutputKind::Report,
    );
    let facts = serde_json::json!({"accepted":true,"input_digest":intent.input().digest().unwrap(),"report_digest":FactoryDigest::content_sha256(&report_doc.bytes),
      "candidate_revision":candidate.subject().candidate_revision(),"candidate_digest":candidate.subject().changeset_digest(),"protected_inventory":bundle.artifact(),
      "covered_classes":bundle.plan().classes(),"fresh_until":500});
    let facts_doc = document_kind(
      &validator,
      facts_requirement.kind(),
      facts_requirement.schema(),
      serde_json::to_vec(&facts).unwrap(),
      facts_requirement.tool().clone(),
      EvidenceOutputKind::Report,
    );
    let public = document_kind(
      &validator,
      &intent.profile().result_output,
      schema.reference(),
      br#"{"count":9}"#.to_vec(),
      intent.profile().tool.clone(),
      EvidenceOutputKind::Report,
    );
    let outputs = FactoryNodeBuildOutputs {
      execution: FactoryNodeBuildExecutionFacts {
        profile: intent.profile().clone(),
        input_digest: intent.input().digest().unwrap(),
        permissions: intent.permissions().clone(),
        budget: intent.budget(),
        deadline: intent.node().deadline(),
      },
      usage: BudgetUsage {
        attempts: 1,
        output_bytes: (public.bytes.len() + report_doc.bytes.len() + facts_doc.bytes.len()) as u64,
        ..Default::default()
      },
      documents: vec![public, report_doc.clone(), facts_doc],
      verified_at: time(30),
      fresh_until: time(900),
    };
    #[derive(Clone)]
    struct Selected(
      FactoryProtectedValidationMaterialization,
      Option<std::sync::Arc<std::sync::atomic::AtomicUsize>>,
    );
    #[async_trait::async_trait]
    impl FactoryProtectedValidationInputSource for Selected {
      async fn materialization(
        &self,
        _: &FlowBuildIntent,
      ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
        if let Some(reads) = &self.1 {
          reads.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        Ok(self.0.clone())
      }
    }
    let request = || FactoryNodeExecutionRequest {
      run_id: intent.input().factory_run_id(),
      admitted: &admitted,
      work: &work,
      input: intent.input(),
      attempt: intent.node(),
      build: Some(&intent),
      ownership: FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
      observed_at: time(31),
    };
    use octacity_server_domain::{AgentId, AttemptNumber, JobId, LeaseId};
    use octacity_server_store::{FactoryScopedBuildCaller, LeaseAccess, LeaseFence, RegistrationEpoch};
    let caller = FactoryScopedBuildCaller {
      lease: LeaseAccess {
        lease_id: LeaseId::generate(),
        fence: LeaseFence::from_bytes([31; 32]),
        agent_id: AgentId::generate(),
        registration_epoch: RegistrationEpoch::new(1).unwrap(),
      },
      job_id: JobId::generate(),
      attempt: AttemptNumber::FIRST,
    };
    let reads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let scoped = std::sync::Arc::new(
      FactoryProtectedValidationAdapter::new(
        validator.clone(),
        std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(outputs.clone()))),
        std::sync::Arc::new(Selected(materialized.clone(), Some(reads.clone()))),
        requirement.clone(),
        facts_requirement.clone(),
        crate::factory_node_test_support::clock(),
      )
      .with_scoped_launch(),
    );
    let registry = FactoryNodeExecutorRegistry::new(vec![(
      FlowNodeKind::BuildCommand,
      intent.node().execution().clone(),
      scoped.clone(),
    )])
    .unwrap();
    *validator.state.lock().unwrap() = octacity_server_orchestrator::BuildState::Queued;
    for _ in 0..2 {
      assert!(
        matches!(
          scoped.observe(request()).await.unwrap(),
          FactoryNodeExecutionStep::Waiting { execution: Some(_) }
        ),
        "Factory must dispatch the mandatory verifier even when Tester never calls its tool"
      );
    }
    assert_eq!(validator.requests.lock().unwrap().len(), 1);
    assert!(validator.scoped_callers.lock().unwrap().is_empty());
    assert_eq!(
      serde_json::to_value(
        registry
          .scoped_validation(FactoryScopedValidationCall::Status, request())
          .await
          .unwrap()
      )
      .unwrap(),
      serde_json::json!({"status":"waiting"}),
    );
    assert_eq!(reads.load(std::sync::atomic::Ordering::Relaxed), 0);
    let deadline = intent.node().deadline();
    let expired_request = || FactoryNodeExecutionRequest {
      observed_at: deadline,
      ownership: FactoryClaimOwnership::new(
        intent.node().owner().clone(),
        FactoryClaim::new(
          FactoryClaimFence::new(FactoryDigest::from_bytes([37; 32])),
          deadline,
          time(deadline.unix_millis() + 10),
        )
        .unwrap(),
      ),
      ..request()
    };
    let absent = std::sync::Arc::new(Builds::new());
    let expired = FactoryProtectedValidationAdapter::new(
      absent.clone(),
      std::sync::Arc::new(crate::factory_node_test_support::Outputs(None)),
      std::sync::Arc::new(Selected(materialized.clone(), None)),
      requirement.clone(),
      facts_requirement.clone(),
      crate::factory_node_test_support::clock(),
    )
    .with_scoped_launch();
    assert_eq!(
      serde_json::to_value(expired.scoped_verdict(expired_request()).await.unwrap()).unwrap(),
      serde_json::json!({"status":"stopped"}),
    );
    assert!(expired.launch_scoped(expired_request(), caller).await.is_err());
    assert!(absent.requests.lock().unwrap().is_empty());
    struct ExpiredInputs;
    #[async_trait::async_trait]
    impl FactoryProtectedValidationInputSource for ExpiredInputs {
      async fn materialization(
        &self,
        _: &FlowBuildIntent,
      ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
        Err(ApplicationError::invalid())
      }
    }
    let expired = FactoryProtectedValidationAdapter::new(
      absent.clone(),
      std::sync::Arc::new(crate::factory_node_test_support::Outputs(None)),
      std::sync::Arc::new(ExpiredInputs),
      requirement.clone(),
      facts_requirement.clone(),
      crate::factory_node_test_support::clock(),
    );
    assert!(
      matches!(
        expired.observe(expired_request()).await,
        Err(ApplicationError::FactoryPreparationRejected(
          FlowPreparationFailure::DispatchDeadlineExceeded
        ))
      ),
      "an undispatched expired verifier must settle without reading expired private inputs"
    );
    assert!(absent.requests.lock().unwrap().is_empty());
    let installed = FactoryProtectedValidationAdapter::new(
      validator.clone(),
      std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(outputs.clone()))),
      std::sync::Arc::new(Selected(materialized.clone(), None)),
      requirement.clone(),
      facts_requirement.clone(),
      crate::factory_node_test_support::clock(),
    );
    assert!(installed.launch_scoped(request(), caller).await.is_err());
    for _ in 0..2 {
      registry
        .scoped_validation(FactoryScopedValidationCall::Start(caller), request())
        .await
        .unwrap();
    }
    assert!(
      validator.scoped_callers.lock().unwrap().is_empty(),
      "the optional Tester call must not replace Factory's mandatory dispatch"
    );
    *validator.state.lock().unwrap() = octacity_server_orchestrator::BuildState::Succeeded;
    assert!(matches!(
      installed.observe(request()).await.unwrap(),
      FactoryNodeExecutionStep::Completed { .. }
    ));
    assert_eq!(
      scoped.observe(request()).await.unwrap(),
      installed.observe(request()).await.unwrap(),
      "both paths must recover the same independently verified Build result"
    );
    assert_eq!(reads.load(std::sync::atomic::Ordering::Relaxed), 1);
    assert_eq!(
      serde_json::to_value(scoped.scoped_verdict(request()).await.unwrap()).unwrap(),
      serde_json::json!({"status":"verified","outcome":"passed", "classes":report.classes}),
      "the Tester receives bounded class results without private inputs or artifact references"
    );
    assert_eq!(reads.load(std::sync::atomic::Ordering::Relaxed), 2);
    assert_eq!(validator.requests.lock().unwrap().len(), 1);
    let mut substituted = outputs.clone();
    let mut replayed = report.clone();
    replayed.input_digest = FactoryDigest::from_bytes([99; 32]);
    substituted.documents[1] = document_kind(
      &validator,
      requirement.kind(),
      requirement.schema(),
      serde_json::to_vec(&replayed).unwrap(),
      requirement.tool().clone(),
      EvidenceOutputKind::Report,
    );
    let installed = FactoryProtectedValidationAdapter::new(
      validator.clone(),
      std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(substituted.clone()))),
      std::sync::Arc::new(Selected(materialized.clone(), None)),
      requirement.clone(),
      facts_requirement.clone(),
      crate::factory_node_test_support::clock(),
    );
    assert!(
      installed.observe(request()).await.is_err(),
      "a replayed command result must be rejected before the common owner can commit it"
    );
    let scoped = FactoryProtectedValidationAdapter::new(
      validator.clone(),
      std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(substituted))),
      std::sync::Arc::new(Selected(materialized.clone(), None)),
      requirement.clone(),
      facts_requirement.clone(),
      crate::factory_node_test_support::clock(),
    )
    .with_scoped_launch();
    assert!(scoped.scoped_verdict(request()).await.is_err());
    if repository_targets_required {
      struct MissingHistory;
      #[async_trait::async_trait]
      impl FactoryProtectedValidationInputSource for MissingHistory {
        async fn materialization(
          &self,
          _: &FlowBuildIntent,
        ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
          Err(ApplicationError::FactoryPreparationRejected(
            FlowPreparationFailure::PrReworkVerificationUnavailable,
          ))
        }
      }
      struct FinalUsage(BudgetUsage);
      #[async_trait::async_trait]
      impl FactoryNodeBuildOutputSource for FinalUsage {
        async fn terminal_usage(
          &self,
          _: octacity_server_domain::BuildId,
          _: octacity_server_domain::AttemptId,
        ) -> Result<BudgetUsage, OrdinaryBuildApplicationError> {
          Ok(self.0)
        }

        async fn published_outputs(
          &self,
          _: octacity_server_domain::BuildId,
          _: octacity_server_domain::AttemptId,
          _: u64,
        ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
          panic!("missing inputs cannot authorize reading results for publication");
        }
      }
      let missing = FactoryProtectedValidationAdapter::new(
        validator.clone(),
        std::sync::Arc::new(FinalUsage(BudgetUsage {
          attempts: 0,
          ..outputs.usage
        })),
        std::sync::Arc::new(MissingHistory),
        requirement.clone(),
        facts_requirement.clone(),
        crate::factory_node_test_support::clock(),
      );
      *validator.state.lock().unwrap() = octacity_server_orchestrator::BuildState::Running;
      assert!(
        matches!(
          missing.observe(request()).await,
          Ok(FactoryNodeExecutionStep::Waiting { execution: Some(_) })
        ),
        "a known accepted Build must keep its execution while still active"
      );
      for state in [
        octacity_server_orchestrator::BuildState::Failed,
        octacity_server_orchestrator::BuildState::Succeeded,
      ] {
        *validator.state.lock().unwrap() = state;
        let result = missing.observe(request()).await;
        let Ok(FactoryNodeExecutionStep::ExecutionStopped {
          rejection: Some(rejection),
          execution: Some(execution),
          usage,
          ..
        }) = result
        else {
          panic!("an accepted {state:?} verifier must retain its Build, usage and diagnostic: {result:?}");
        };
        assert_eq!(execution.build_id(), validator.acceptance.build_id);
        assert_eq!(usage.output_bytes, outputs.usage.output_bytes);
        assert_eq!(
          serde_json::to_value(rejection).unwrap(),
          serde_json::json!({"kind":"pr_rework_verification_unavailable"})
        );
      }
    }
    if repository_targets_required {
      let mut legacy = report.clone();
      legacy.classes[1].repository_targets.clear();
      let mut legacy_outputs = outputs.clone();
      legacy_outputs.documents[1] = document_kind(
        &validator,
        requirement.kind(),
        requirement.schema(),
        serde_json::to_vec(&legacy).unwrap(),
        requirement.tool().clone(),
        EvidenceOutputKind::Report,
      );
      let retained = FactoryProtectedValidationAdapter::new(
        validator.clone(),
        std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(legacy_outputs))),
        std::sync::Arc::new(Selected(materialized.clone(), None)),
        requirement.clone(),
        facts_requirement.clone(),
        crate::factory_node_test_support::clock(),
      );
      let step = retained.observe(request()).await;
      let Ok(FactoryNodeExecutionStep::ExecutionStopped {
        rejection: Some(rejection),
        execution,
        usage,
        ..
      }) = step
      else {
        panic!("missing target results must stop with a saved reason");
      };
      let stop = FlowNodeStop::new(
        intent.node(),
        request().ownership,
        FlowNodeStopReason::ExecutionFailed,
        time(31),
        usage,
        execution.as_deref(),
      )
      .unwrap()
      .with_rejection(Some(rejection))
      .unwrap();
      let restored = FlowNodeStop::restore(
        &serde_json::to_vec(&stop).unwrap(),
        intent.node(),
        execution.as_deref(),
        stop.digest().unwrap(),
      )
      .unwrap();
      assert_eq!(
        serde_json::to_value(restored.rejection()).unwrap(),
        serde_json::json!({"kind":"repository_check_targets"})
      );
    }
    let adapter = FactoryNodeBuildAdapter::new(
      validator.clone(),
      std::sync::Arc::new(crate::factory_node_test_support::Outputs(Some(outputs.clone()))),
    );
    let step = adapter
      .observe_or_dispatch(
        &intent,
        &admitted,
        &schema,
        FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
        time(31),
      )
      .await
      .unwrap();
    let FactoryNodeBuildStep::Completed(completed) = step else {
      panic!("validation must complete as an ordinary Build")
    };
    let id = EvidenceManifestId::generate();
    let evidence = construct_factory_protected_validation_evidence_manifest(
      id,
      &materialized,
      &completed,
      &report_doc,
      &requirement,
      &facts_requirement,
      time(33),
    )
    .unwrap();
    assert_eq!(evidence.inputs().len(), 4);
    assert_eq!(evidence.items()[0].outcome(), DeterministicGateOutcome::Passed);
    assert_eq!(evidence.items()[0].fresh_until(), time(500));
    assert!(
      construct_factory_protected_validation_evidence_manifest(
        id,
        &materialized,
        &completed,
        &report_doc,
        &requirement,
        &facts_requirement,
        time(600)
      )
      .is_err(),
      "expired validation qualification cannot be republished as fresh evidence"
    );
    let repeated = construct_factory_protected_validation_evidence_manifest(
      id,
      &repeated,
      &completed,
      &report_doc,
      &requirement,
      &facts_requirement,
      time(33),
    )
    .unwrap();
    assert_eq!(repeated.digest().unwrap(), evidence.digest().unwrap());
    let mut drift = report_doc.clone();
    drift.bytes[0] ^= 1;
    assert!(
      construct_factory_protected_validation_evidence_manifest(
        id,
        &materialized,
        &completed,
        &drift,
        &requirement,
        &facts_requirement,
        time(33)
      )
      .is_err()
    );
    ValidationFixture {
      work,
      admitted,
      schema,
      intent,
      materialized,
      completed: *completed,
      document: report_doc,
      requirement,
      facts_requirement,
      builds: validator,
      evidence,
      outputs,
    }
  })
}
