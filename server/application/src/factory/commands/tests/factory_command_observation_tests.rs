//! Criteria are fixed by installation; reports cannot choose their own verdict.
use crate::factory_node_test_support::probe_observation_contract as contract;
use crate::*;
use octacity_server_factory::*;
use serde_json::json;
use std::collections::BTreeMap;

fn key(value: &str) -> FactoryKey {
  FactoryKey::new(value).unwrap()
}
fn reference(name: &str) -> ImmutableReference {
  ImmutableReference::new(key(name), key("v1"), FactoryDigest::from_bytes([91; 32]))
}

#[test]
fn historical_observation_contract_rejects_new_reasons_without_changing_its_wire() {
  let mut wire = serde_json::to_value(contract()).unwrap();
  wire.as_object_mut().unwrap().remove("report_version");
  let historical: FactoryCommandObservationContract = serde_json::from_value(wire.clone()).unwrap();
  assert_eq!(serde_json::to_value(&historical).unwrap(), wire);
  assert_ne!(
    historical.report_schema().unwrap().reference(),
    contract().report_schema().unwrap().reference()
  );
  let (intent, _, _) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let mut value = report(&intent, &historical);
  value["status"] = json!("environment_unavailable");
  value["finding"] = json!("indeterminate");
  value.as_object_mut().unwrap().remove("observations");
  value["preparation_failure"] = json!("check_timed_out");
  assert!(verify_factory_command_observation(&historical, &intent, &value).is_err());
  assert_eq!(
    verify_factory_command_observation(&contract(), &intent, &value).unwrap(),
    FactoryCommandFinding::Indeterminate
  );
  wire["report_version"] = json!("v999");
  assert!(serde_json::from_value::<FactoryCommandObservationContract>(wire).is_err());
}
#[test]
fn new_preparation_reasons_preserve_historical_observation_contracts() {
  let old = contract();
  let retained = serde_json::to_value(&old).unwrap();
  let old_schema = old.report_schema().unwrap().reference().clone();
  let mut wire = retained.clone();
  wire["report_version"] = json!("v3");
  let workspace: FactoryCommandObservationContract = serde_json::from_value(wire.clone()).unwrap();
  let (intent, _, _) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let mut value = report(&intent, &workspace);
  value["status"] = json!("environment_unavailable");
  value["finding"] = json!("indeterminate");
  value["preparation_failure"] = json!("workspace_exhausted");
  value.as_object_mut().unwrap().remove("observations");
  assert_eq!(
    verify_factory_command_observation(&workspace, &intent, &value).unwrap(),
    FactoryCommandFinding::Indeterminate
  );
  assert!(verify_factory_command_observation(&old, &intent, &value).is_err());
  assert_ne!(workspace.report_schema().unwrap().reference(), &old_schema);
  wire["report_version"] = json!("v4");
  let current: FactoryCommandObservationContract = serde_json::from_value(wire).unwrap();
  let workspace_schema = workspace.report_schema().unwrap();
  let current_schema = current.report_schema().unwrap();
  for reason in ["octa_source_unavailable", "api_export_failed"] {
    value["preparation_failure"] = json!(reason);
    assert!(verify_factory_command_observation(&workspace, &intent, &value).is_err());
    assert!(FlowPayload::new(&workspace_schema, value.clone()).is_err());
    assert!(FlowPayload::new(&current_schema, value.clone()).is_ok());
    assert_eq!(
      verify_factory_command_observation(&current, &intent, &value).unwrap(),
      FactoryCommandFinding::Indeterminate
    );
  }
  let restored: FactoryCommandObservationContract = serde_json::from_value(retained.clone()).unwrap();
  assert_eq!(serde_json::to_value(restored).unwrap(), retained);
  assert_eq!(old.report_schema().unwrap().reference(), &old_schema);
}

#[test]
fn rejected_source_has_a_diagnostic_in_the_new_observation_contract() {
  let mut old = contract();
  old.report_version = FactoryCommandObservationReportVersion::V4;
  let mut wire = serde_json::to_value(&old).unwrap();
  wire["report_version"] = "v5".into();
  let current: FactoryCommandObservationContract = serde_json::from_value(wire).unwrap();
  let (intent, _, _) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let mut value = report(&intent, &current);
  value["status"] = "needs_input".into();
  value["finding"] = "indeterminate".into();
  value["preparation_failure"] = "source_preparation_rejected".into();
  value.as_object_mut().unwrap().remove("observations");
  assert!(FlowPayload::new(&old.report_schema().unwrap(), value.clone()).is_err());
  assert!(FlowPayload::new(&current.report_schema().unwrap(), value.clone()).is_ok());
  assert_eq!(
    verify_factory_command_observation(&current, &intent, &value).unwrap(),
    FactoryCommandFinding::Indeterminate
  );
  value["status"] = "environment_unavailable".into();
  assert!(verify_factory_command_observation(&current, &intent, &value).is_err());
}

#[test]
fn installed_v4_project_baseline_retains_its_published_check_plan() {
  use crate::factory::commands::factory_command::{FactoryCommandOctafile, FactoryCommandProgram};
  let mut observation = contract();
  observation.report_version = FactoryCommandObservationReportVersion::V4;
  let report = observation.report_schema().unwrap();
  let (_, _, mut profile) =
    crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation(Some(observation));
  let checks = json!([{"class":"repository.ui","argv":["node","--test"]}]);
  let policy = json!({"isolate_checks":true,"ui_environment":"/opt/verification","project_checks":checks});
  let shell = format!(
    "/usr/local/bin/node --input-type=module - baseline '{policy}' {} {} {} <<'DELIVERY_COMMAND'\nretained baseline runner\nDELIVERY_COMMAND",
    octacity_protocol::PROTECTED_INPUT_ROOT,
    octacity_protocol::FACTORY_SOURCE_ROOT,
    octacity_protocol::FACTORY_OUTPUT_ROOT,
  );
  profile.program = FactoryCommandProgram {
    octafile: FactoryCommandOctafile::new(json!({"tasks":{"test":{"shell":shell}}}).to_string()).unwrap(),
    tasks: vec!["test".into()],
    workspace_root: None,
    credential_profile: None,
  };
  let installed = profile.pipeline_contract().command.unwrap();
  assert_eq!(installed.observation_schema.as_ref(), Some(&report));
  let plan = installed
    .project_verification
    .expect("published baseline still has installed checks");
  assert!(plan.baseline);
  assert_eq!(plan.checks, checks);
}

pub(crate) fn report(intent: &FlowBuildIntent, contract: &FactoryCommandObservationContract) -> serde_json::Value {
  json!({"input_digest":intent.input().digest().unwrap(), "subject":intent.input().subject(),
    "command":intent.profile().model_or_tool,"environment":contract.environment,"criterion":contract.criterion,
    "status":"completed","observations":{"probe":"GET /health","requests":1,"unexpected_statuses":1},"finding":"matched"})
}

#[test]
fn command_observation_requires_a_complete_applicable_symptom_check() {
  let (intent, _, _) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let contract = contract();
  let valid = report(&intent, &contract);
  assert_eq!(
    verify_factory_command_observation(&contract, &intent, &valid).unwrap(),
    FactoryCommandFinding::Matched
  );
  let mut negative = valid.clone();
  negative["observations"]["unexpected_statuses"] = 0.into();
  negative["finding"] = "not_matched".into();
  assert_eq!(
    verify_factory_command_observation(&contract, &intent, &negative).unwrap(),
    FactoryCommandFinding::NotMatched
  );
  for (path, replacement) in [
    ("/input_digest", json!("ab".repeat(32))),
    ("/subject/base_revision", json!("another-revision")),
    ("/command", json!(reference("another-command"))),
    ("/environment", json!(reference("another-environment"))),
    ("/criterion", json!(reference("another-symptom"))),
    ("/observations/requests", json!(0)),
    ("/observations/probe", json!("GET /unrelated")),
    ("/observations/unexpected_statuses", json!(0)),
    ("/status", json!("environment_unavailable")),
  ] {
    let mut forged = valid.clone();
    *forged.pointer_mut(path).unwrap() = replacement;
    assert!(
      verify_factory_command_observation(&contract, &intent, &forged).is_err(),
      "must reject {path}"
    );
  }
  let (_, admitted, _, input, node) =
    crate::factory_node_test_support::fixtures::execution_fixture(FlowNodeKind::Reasoning);
  let model = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
  let mut prose = valid;
  prose["input_digest"] = json!(model.input().digest().unwrap());
  prose["subject"] = json!(model.input().subject());
  prose["command"] = json!(model.profile().model_or_tool);
  assert!(
    verify_factory_command_observation(&contract, &model, &prose).is_err(),
    "model output is not an independent command observation"
  );
}

#[test]
fn unavailable_command_conditions_preserve_an_indeterminate_finding_without_fabricated_observations() {
  let (intent, _, _) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let contract = contract();
  for status in ["environment_unavailable", "needs_input"] {
    let mut value = report(&intent, &contract);
    value["status"] = status.into();
    value["finding"] = "indeterminate".into();
    value.as_object_mut().unwrap().remove("observations");
    assert_eq!(
      verify_factory_command_observation(&contract, &intent, &value).unwrap(),
      FactoryCommandFinding::Indeterminate
    );
    if status == "environment_unavailable" {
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
        value["preparation_failure"] = reason.into();
        assert_eq!(
          verify_factory_command_observation(&contract, &intent, &value).unwrap(),
          FactoryCommandFinding::Indeterminate
        );
      }
      value["preparation_failure"] = "private-error-text".into();
      assert!(verify_factory_command_observation(&contract, &intent, &value).is_err());
      value.as_object_mut().unwrap().remove("preparation_failure");
    }
    for forged in ["matched", "not_matched"] {
      value["finding"] = forged.into();
      assert!(verify_factory_command_observation(&contract, &intent, &value).is_err());
    }
  }
  let mut incomplete = report(&intent, &contract);
  incomplete["observations"]["requests"] = 0.into();
  incomplete["finding"] = "indeterminate".into();
  assert_eq!(
    verify_factory_command_observation(&contract, &intent, &incomplete).unwrap(),
    FactoryCommandFinding::Indeterminate
  );
  incomplete["finding"] = "not_matched".into();
  assert!(verify_factory_command_observation(&contract, &intent, &incomplete).is_err());
}

#[test]
fn installed_observation_contract_is_part_of_the_frozen_command_identity() {
  let (intent, admitted, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let legacy = profile.task_digest();
  profile.observation_contract = Some(contract());
  let reviewed = profile.task_digest();
  assert_ne!(
    reviewed, legacy,
    "observation policy is immutable execution configuration"
  );
  assert!(
    compile_factory_command_task(&intent, &admitted, &profile).is_err(),
    "old intent cannot acquire new criteria"
  );
  profile.observation_contract.as_mut().unwrap().environment = reference("changed-environment");
  assert_ne!(profile.task_digest(), reviewed);
  profile.observation_contract = None;
  assert_eq!(
    profile.task_digest(),
    legacy,
    "unconfigured commands preserve their identity"
  );
  assert!(compile_factory_command_task(&intent, &admitted, &profile).is_ok());
}

#[test]
fn an_unbounded_observation_policy_is_rejected_before_command_dispatch() {
  let mut invalid = contract();
  invalid.completion = FlowPredicate::Any {
    predicates: vec![invalid.symptom.clone(); 128],
  };
  let (intent, admitted, profile) =
    crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation(Some(invalid));
  assert!(
    compile_factory_command_task(&intent, &admitted, &profile).is_err(),
    "invalid installed criteria must fail before dispatch"
  );
}

#[test]
fn command_observation_rejects_candidate_checkout_as_exact_base_evidence() {
  let (_, admitted, _, input, node) =
    crate::factory_node_test_support::fixtures::verification_execution_fixture(FlowNodeKind::BuildCommand);
  let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
  let contract = contract();
  assert!(
    verify_factory_command_observation(&contract, &intent, &report(&intent, &contract)).is_err(),
    "a check executed against a candidate cannot attest to the unchanged base revision"
  );
}

#[test]
fn command_report_schema_preserves_the_selected_observation_shape_and_common_bounds() {
  let (intent, _, _) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let contract = contract();
  let schema = contract.report_schema().unwrap();
  let valid = report(&intent, &contract);
  FlowPayload::new(&schema, valid.clone()).unwrap();
  for (field, value) in [
    ("context", json!("private")),
    ("producer", json!({"job_id":"invented"})),
  ] {
    let mut forged = valid.clone();
    forged[field] = value;
    assert!(FlowPayload::new(&schema, forged).is_err());
  }
  let mut wrong_probe = valid.clone();
  wrong_probe["observations"]["probe"] = "GET /unrelated".into();
  assert!(FlowPayload::new(&schema, wrong_probe).is_err());
  let mut unavailable = valid;
  unavailable["status"] = "environment_unavailable".into();
  unavailable["finding"] = "indeterminate".into();
  unavailable.as_object_mut().unwrap().remove("observations");
  FlowPayload::new(&schema, unavailable).unwrap();
  let mut shape = FlowValueSchema::Boolean;
  for _ in 0..MAX_FLOW_SCHEMA_DEPTH {
    shape = FlowValueSchema::Object {
      fields: BTreeMap::from([(key("nested"), FlowFieldSchema::required(shape))]),
    };
  }
  let mut too_deep = contract;
  too_deep.observations = FlowDataSchema::new(key("deep-observations"), key("v1"), shape).unwrap();
  assert!(
    too_deep.validate().is_err(),
    "the complete report must fit the common schema depth ceiling"
  );
}

#[test]
fn plain_command_cannot_bind_an_observation_report_without_a_criterion() {
  let schema = contract().report_schema().unwrap();
  let (intent, admitted, profile) =
    crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation_and_schema(
      None,
      Some(schema),
    );
  assert!(
    compile_factory_command_task(&intent, &admitted, &profile).is_err(),
    "an ordinary report declaration cannot attest to independently verified observations"
  );
}

#[test]
fn observation_command_refuses_an_incompatible_output_schema_before_dispatch() {
  let (intent, admitted, profile) =
    crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation_and_schema(
      Some(contract()),
      None,
    );
  assert!(
    compile_factory_command_task(&intent, &admitted, &profile).is_err(),
    "a bounded criterion cannot qualify an unrelated declared JSON result"
  );
}

#[test]
fn observation_bindings_expose_only_frozen_report_metadata() {
  let (_, _, profile) =
    crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation(Some(contract()));
  let bindings = profile.observation_bindings().unwrap();
  assert_eq!(bindings.len(), 1);
  let binding = &bindings[0];
  assert_eq!(binding.command, profile.identity);
  assert_eq!(binding.tool, profile.executor);
  assert_eq!(binding.plugin, profile.plugin);
  assert_eq!(binding.task_digest, profile.task_digest());
  assert_eq!(binding.build_configuration, profile.build_configuration);
  assert_eq!(binding.result_output, profile.outputs[0].kind().clone());
  assert_eq!(&binding.schema, profile.outputs[0].schema());
  let value = serde_json::to_value(binding).unwrap();
  for private in ["program", "parameters", "credentials", "permissions"] {
    assert!(value.get(private).is_none());
  }
  let (_, _, legacy) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  assert!(
    legacy.observation_bindings().unwrap().is_empty(),
    "plain JSON reports advertise no observation capability"
  );
}

#[test]
fn triage_optional_command_publishes_exact_selected_report_before_the_two_reasoning_stages() {
  use crate::factory_node_test_support::fixtures;
  let mut template = fixtures::supplied_triage_template_variant("with-reproduction-v1.json").unwrap();
  assert!(
    !template.schemas.contains_key(&key("reproduction_report")),
    "no invented probe schema is bundled"
  );
  let (_, _, mut profile) =
    crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation(Some(contract()));
  let original = profile.outputs[0].clone();
  profile.outputs[0] = EvidenceRequirement::new(
    key("reproduction-report"),
    original.output_kind(),
    original.schema().clone(),
    original.tool().clone(),
    original.plugin().clone(),
  );
  let choice = profile.observation_bindings().unwrap().remove(0);
  let schema = profile.observation_contract.as_ref().unwrap().report_schema().unwrap();
  template.schemas.insert(
    key("reproduction_report"),
    FlowTemplateSchema {
      identity: schema.reference().identity().clone(),
      version: schema.reference().version().clone(),
      shape: schema.shape().clone(),
    },
  );
  let mut wire = serde_json::to_value(&template).unwrap();
  let analyst = wire["nodes"]
    .as_array_mut()
    .unwrap()
    .iter_mut()
    .find(|n| n["key"] == "classification")
    .unwrap();
  analyst["input_binding"]["mapping"]["value"]["fields"]["command_policy"]["value"] = json!([choice]);
  template = serde_json::from_value(wire).unwrap();
  let project = choice.build_configuration.project_id();
  let mut command = fixtures::binding(project);
  command.tool = choice.tool.clone();
  command.plugin = choice.plugin.clone();
  command.model_or_tool = choice.command.clone();
  command.task_digest = choice.task_digest;
  command.build_configuration = choice.build_configuration.clone();
  command.result_output = choice.result_output.clone();
  command.result_outcome = key("observed");
  let profiles = BTreeMap::from([
    (key("reproduction"), command.clone()),
    (key("eligibility"), fixtures::binding(project)),
    (key("classification"), fixtures::binding(project)),
  ]);
  let published = template
    .instantiate(FlowDefinitionId::generate(), FlowDefinitionVersion::INITIAL, &profiles)
    .unwrap();
  assert_eq!(published.definition.nodes().len(), 5);
  assert_eq!(
    published
      .definition
      .nodes()
      .iter()
      .filter(|n| n.kind() == FlowNodeKind::Reasoning)
      .count(),
    2
  );
  let node = published.definition.node(&key("reproduction")).unwrap();
  assert_eq!(node.kind(), FlowNodeKind::BuildCommand);
  assert_eq!(node.build(), Some(&command));
  assert_eq!(
    node.max_execution_retries(),
    1,
    "technical stops require an explicit bounded operator retry"
  );
  assert!(serde_json::to_value(node.context_binding().unwrap()).unwrap()["candidate_revision"].is_null());
  for (from, to) in [("eligibility_gate", "reproduction"), ("reproduction", "classification")] {
    assert!(
      published
        .definition
        .transitions()
        .iter()
        .any(|e| e.predecessor().as_str() == from
          && matches!(e.target(),FlowTransitionTarget::Node(target) if target.as_str()==to))
    );
  }
}
