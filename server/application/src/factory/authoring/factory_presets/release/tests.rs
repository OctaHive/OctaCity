use super::*;

#[test]
fn octacity_pr_rework_retains_the_original_repository_check_plan() {
  let (original, _) = ISSUE_DELIVERY_GATE_BUDGET.load().unwrap();
  let (rework, _) = RELEASES
    .iter()
    .find(|release| release.identity == "ticket-delivery" && release.version == "v13")
    .expect("offer an executable rework preset with OctaCity's required repository checks")
    .load()
    .unwrap();
  let verifier = |template: &FlowDefinitionTemplate| {
    let node = template
      .nodes
      .iter()
      .find(|node| node.key.as_str() == "protected_validation")
      .unwrap();
    let schemas = template.data_schemas().unwrap();
    crate::factory::execution::factory_code_sources::required_check_source(
      Some(&node.input_binding),
      Some(schemas[&node.input_schema].reference()),
    )
    .unwrap()
    .expect("trusted repository checks")
    .to_owned()
  };
  assert_eq!(verifier(&original), verifier(&rework));
  assert_eq!(
    original.data_schemas().unwrap()[&"protected_validation_report".parse().unwrap()],
    rework.data_schemas().unwrap()[&"protected_validation_report".parse().unwrap()]
  );
}

#[test]
fn delivery_v8_extends_only_the_baseline_gate_deadline() {
  let (mut previous, previous_reference) = ISSUE_DELIVERY_CHECK_PLAN.load().unwrap();
  let release = RELEASES
    .iter()
    .find(|release| release.identity == "ticket-delivery" && release.version == "v8")
    .expect("Delivery v8 must be available alongside v7");
  let (mut current, current_reference) = release.load().unwrap();
  assert_eq!(
    previous_reference.digest().to_string(),
    "9ed254f9dec934b8c62c533471a4422c13bd5e82cba4090da00c8032bc47a226"
  );
  assert_eq!(
    current_reference.digest().to_string(),
    "ef51c23c69fae8eb99635320760e796fad0262dacc445ade627309dc0b2f2809"
  );
  fn baseline(template: &mut FlowDefinitionTemplate) -> &mut FlowTemplateNode {
    template
      .nodes
      .iter_mut()
      .find(|node| node.key.as_str() == "baseline_result")
      .unwrap()
  }
  let previous_budget = baseline(&mut previous).budget;
  assert_eq!(previous_budget.max_elapsed_millis(), 1_000);
  let current_budget = &mut baseline(&mut current).budget;
  assert_eq!(current_budget.max_elapsed_millis(), 60_000);
  assert_eq!(current_budget.max_attempts(), previous_budget.max_attempts());
  assert_eq!(current_budget.max_tokens(), previous_budget.max_tokens());
  assert_eq!(
    current_budget.max_cost_micro_units(),
    previous_budget.max_cost_micro_units()
  );
  assert_eq!(current_budget.max_output_bytes(), previous_budget.max_output_bytes());
  *current_budget = previous_budget;
  assert_eq!(current, previous);
}

#[test]
fn delivery_v9_extends_all_one_second_server_gates() {
  assert_only_one_second_server_gates_are_extended("v9", ISSUE_DELIVERY_BASELINE_BUDGET);
}

#[test]
fn repository_neutral_delivery_extends_all_one_second_server_gates() {
  assert_only_one_second_server_gates_are_extended("v10", ISSUE_DELIVERY_CHECK_BLOCKERS);
}

fn assert_only_one_second_server_gates_are_extended(version: &str, previous: Release) {
  let (mut current, reference) = RELEASES
    .iter()
    .find(|release| release.identity == "ticket-delivery" && release.version == version)
    .unwrap_or_else(|| panic!("Delivery {version} must be available alongside the older releases"))
    .load()
    .unwrap();
  let (previous, previous_reference) = previous.load().unwrap();
  assert_ne!(reference.digest(), previous_reference.digest());

  let mut extended = Vec::new();
  for node in &mut current.nodes {
    let old = previous.nodes.iter().find(|old| old.key == node.key).unwrap();
    if node.budget != old.budget {
      assert_eq!(node.kind, FlowNodeKind::DeterministicGate);
      assert_eq!(old.budget.max_elapsed_millis(), 1_000);
      assert_eq!(
        node.budget,
        BudgetLimit::new(
          old.budget.max_attempts(),
          60_000,
          old.budget.max_tokens(),
          old.budget.max_cost_micro_units(),
          old.budget.max_output_bytes(),
        )
        .unwrap()
      );
      extended.push(node.key.clone());
      node.budget = old.budget;
    } else if node.kind == FlowNodeKind::DeterministicGate {
      assert_ne!(node.budget.max_elapsed_millis(), 1_000, "{}", node.key);
    }
  }
  assert!(extended.iter().any(|key| key.as_str() == "implementation_rework_entry"));
  assert!(extended.iter().any(|key| key.as_str() == "reproduction-needed"));
  assert_eq!(current, previous);
}

#[test]
fn delivery_v7_manifest_freezes_the_plan_for_the_candidate_verifier() {
  let release = ISSUE_DELIVERY_CHECK_PLAN;
  let direct = FlowDefinitionTemplate::from_manifest(release.manifest.1, |path| {
    Ok(bundled_part(path.as_str()).unwrap().to_vec())
  })
  .unwrap();
  let (resolved, _) = release.load().unwrap();
  assert_eq!(direct, resolved);
  let validator = direct
    .nodes
    .iter()
    .find(|node| node.key.as_str() == "protected_validation")
    .unwrap();
  assert!(
    matches!(validator.input_binding.mapping().value(), FlowValueMapping::Object { fields } if
    fields.contains_key(&"repository_checks".parse::<FactoryKey>().unwrap()))
  );
  let schemas = direct.data_schemas().unwrap();
  let report = schemas[&"protected_validation_report".parse::<FactoryKey>().unwrap()].reference();
  assert_eq!(report.version().as_str(), "v3");
  assert_eq!(
    report.digest().to_string(),
    "3ccc4595c80796accaf490a8439b08141be86ea4c20b1956f0a2b8eb76a38629",
    "the released schema and the installer must pin the same expanded evidence fields"
  );
}

#[test]
fn delivery_rejects_duplicate_classes_and_unsupported_commands_during_resolution() {
  use crate::factory_node_test_support::fixtures::key;
  let release = ISSUE_DELIVERY_CHECK_PLAN;
  for plan in [
    serde_json::json!([{"class":"public.unit","argv":["python3","-m","unittest","test_one"]},
      {"class":"public.unit","argv":["python3","-m","unittest","test_two"]}]),
    serde_json::json!([{"class":"public.unit","argv":["node","test.mjs"]}]),
  ] {
    let template = FlowDefinitionTemplate::from_manifest(release.manifest.1, |path| {
      let bytes = bundled_part(path.as_str()).unwrap();
      if path.as_str() != "presets/ticket-delivery/public-check-plan-v1.json" {
        return Ok(bytes.to_vec());
      }
      let mut part: serde_json::Value = serde_json::from_slice(bytes).unwrap();
      part["node_input_constants"]["protected_validation"]["repository_checks"] = plan.clone();
      Ok(serde_json::to_vec(&part).unwrap())
    })
    .unwrap();
    let node = template
      .nodes
      .iter()
      .find(|node| node.key == key("protected_validation"))
      .unwrap();
    let schemas = template.data_schemas().unwrap();
    let result = crate::factory::execution::factory_code_sources::required_check_source(
      Some(&node.input_binding),
      Some(schemas[&node.input_schema].reference()),
    );
    assert!(matches!(result, Err(crate::ApplicationError::FactoryValidation(_))));
  }
}

#[test]
fn factory_context_catalog_covers_every_bundled_release() {
  let catalog: serde_json::Value = serde_json::from_slice(asset!("presets/releases.json")).unwrap();
  let mut listed: Vec<String> = serde_json::from_value(catalog["manifests"].clone()).unwrap();
  let mut bundled: Vec<&str> = RELEASES.iter().map(|release| release.manifest.0).collect();
  listed.sort_unstable();
  bundled.sort_unstable();
  bundled.dedup();
  assert_eq!(listed, bundled);
  let mut listed_assets: Vec<String> = serde_json::from_value(catalog["supplemental_assets"].clone()).unwrap();
  let mut bundled_assets: Vec<&str> = RELEASES
    .iter()
    .flat_map(|release| [release.elapsed_limit, release.rework_entry].into_iter().flatten())
    .map(|(path, _)| path)
    .collect();
  listed_assets.sort_unstable();
  bundled_assets.sort_unstable();
  bundled_assets.dedup();
  assert_eq!(listed_assets, bundled_assets);
}

#[test]
fn triage_recovery_preserves_the_published_v4_identity() {
  let (_, reference) = TRIAGE.load().unwrap();
  assert_eq!(
    reference.digest().to_string(),
    "60847aa162584601f7c03c2b55e84698777da0f62bf54368fbc78f5e06e932cc"
  );
  assert_eq!(TRIAGE_RETRY_SEARCH.load().unwrap().1.version().as_str(), "v5");
}

#[test]
fn triage_manifest_requires_its_coverage_predicates() {
  for (release, checks) in [
    (TRIAGE, "presets/triage/eligibility-strict-capture.json"),
    (TRIAGE_RETRY_SEARCH, "presets/triage/eligibility-issue-search.json"),
  ] {
    for empty in [false, true] {
      let result = FlowDefinitionTemplate::from_manifest(release.manifest.1, |path| {
        let bytes = bundled_part(path.as_str()).unwrap();
        if path.as_str() != checks {
          return Ok(bytes.to_vec());
        }
        let mut part: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        if empty {
          part["gate_precondition_checks"]["eligibility_gate"]["predicates"] = serde_json::json!([]);
        } else {
          part.as_object_mut().unwrap().remove("gate_precondition_checks");
        }
        Ok(serde_json::to_vec(&part).unwrap())
      });
      assert!(
        result.is_err(),
        "{} accepted missing or empty scope checks",
        release.version
      );
    }
  }
}

#[test]
fn rejected_preset_contract_identifies_the_schema_choice() {
  let (mut template, _) = ISSUE_DELIVERY_DIAGNOSTICS.load().unwrap();
  template
    .schemas
    .get_mut(&"review_environment_diagnostic".parse().unwrap())
    .unwrap()
    .shape = FlowValueSchema::Enum { values: vec![] };
  let Err(error) = template.data_schemas() else {
    panic!("an empty enum cannot be compiled");
  };
  let ApplicationError::FactoryValidation(diagnostics) = FactoryValidationDiagnostics::from_factory_error(error) else {
    panic!("expected structured Flow validation");
  };
  assert_eq!(
    diagnostics.errors[0].field,
    "/flow/data_schemas/review_environment_diagnostic"
  );
}

#[test]
fn delivery_public_check_contract_shares_text_bounds_and_retains_reviewer_requiredness() {
  use crate::factory_node_test_support::fixtures::key;
  use serde_json::json;
  for release in [PREDECESSOR_DELIVERY_DIAGNOSTICS, ISSUE_DELIVERY_DIAGNOSTICS] {
    let (mut template, _) = release.load().unwrap();
    let schema = key("public_check_text");
    if let Some(text) = template.schemas.get_mut(&schema) {
      text.shape = FlowValueSchema::String {
        min_bytes: 1,
        max_bytes: 4,
      };
    }
    let schemas = template.data_schemas().unwrap();
    let checks = |schema: &str, field: &str| {
      let FlowValueSchema::Object { fields } = schemas[&key(schema)].shape() else {
        panic!("report object")
      };
      fields[&key(field)].value()
    };
    let reviewer = checks("code_review", "public_check_failures");
    let coder = checks("summary", "public_checks");
    let terminal = checks("review_environment_diagnostic", "public_check_failures");
    for shape in [reviewer, coder, terminal] {
      let FlowValueSchema::Array { max_items, .. } = shape else {
        panic!("bounded check list")
      };
      assert_eq!(*max_items, crate::FactoryPublicCheckDiagnostic::max_items());
      assert!(shape.accepts_value(&json!([{"command":"test","exit_code":1,"diagnostic":"fail"}])));
      assert!(!shape.accepts_value(&json!([{"command":"tests","exit_code":1,"diagnostic":"fail"}])));
      assert!(!shape.accepts_value(&json!([{"command":"test","exit_code":1,"diagnostic":"error"}])));
    }
    let previous_report = json!([{"command":"test","exit_code":1}]);
    assert!(!reviewer.accepts_value(&previous_report));
    assert!(coder.accepts_value(&previous_report));
    assert!(terminal.accepts_value(&previous_report));
  }
}

#[test]
fn delivery_diagnostics_releases_keep_the_published_review_preparation_reasons() {
  use crate::factory_node_test_support::fixtures::key;
  use CommandPreparationFailure::{
    ApiExportFailed, OctaSourceUnavailable, RepositoryCheckPlanMismatch, SourcePreparationRejected,
  };
  let (outside_review, review): (Vec<_>, Vec<_>) = CommandPreparationFailure::ALL.into_iter().partition(|reason| {
    matches!(
      reason,
      ApiExportFailed | OctaSourceUnavailable | RepositoryCheckPlanMismatch | SourcePreparationRejected
    )
  });
  let reasons = serde_json::to_value(review).unwrap();
  let outside_review = serde_json::to_value(outside_review).unwrap();
  for release in [PREDECESSOR_DELIVERY_DIAGNOSTICS, ISSUE_DELIVERY_DIAGNOSTICS] {
    let template = release.load().unwrap().0;
    let schemas = template.data_schemas().unwrap();
    let FlowValueSchema::Object { fields } = schemas[&key("code_review")].shape() else {
      panic!("review object")
    };
    let FlowValueSchema::Object { fields: gate } = schemas[&key("review_environment_diagnostic")].shape() else {
      panic!("gate object")
    };
    let reviewer = &fields[&key("preparation_failure")];
    let terminal = &gate[&key("preparation_failure")];
    for field in [reviewer, terminal] {
      let FlowValueSchema::Enum { values } = field.value() else {
        panic!("closed vocabulary")
      };
      assert_eq!(values.len(), reasons.as_array().unwrap().len());
      assert!(reasons.as_array().unwrap().iter().all(|reason| values.contains(reason)));
      assert!(
        outside_review
          .as_array()
          .unwrap()
          .iter()
          .all(|reason| !values.contains(reason))
      );
    }
    assert!(!reviewer.is_required());
    assert!(terminal.is_required());
  }
}

#[test]
fn current_delivery_preset_accepts_precise_candidate_preparation_without_changing_published_presets() {
  use crate::factory_node_test_support::fixtures::key;
  use serde_json::json;
  let latest = RELEASES
    .into_iter()
    .find(|release| release.identity == "ticket-delivery" && release.version == "v5")
    .expect("Delivery has a release that can retain precise candidate diagnostics");
  let schemas = latest.load().unwrap().0.data_schemas().unwrap();
  let results = schemas[&key("validation_class_result")].shape();
  let old = ISSUE_DELIVERY_DIAGNOSTICS.load().unwrap().0.data_schemas().unwrap();
  for reason in ["octa_source_unavailable", "api_export_failed"] {
    let report = json!({"class":"acceptance","outcome":"indeterminate","preparation_failure":reason});
    assert!(results.accepts_value(&report));
    assert!(!old[&key("validation_class_result")].shape().accepts_value(&report));
  }
  assert_ne!(
    schemas[&key("protected_validation_report")].reference(),
    old[&key("protected_validation_report")].reference()
  );
  assert_eq!(
    schemas[&key("protected_validation_report")]
      .reference()
      .digest()
      .to_string(),
    "5020c3222d16244e37a239a804faaa3fea4a7ad5d9e07cdd2ae792cb43fe972e",
    "the released graph and stand-installed verifier use the same report pin"
  );
  assert_eq!(
    schemas[&key("protected_validation_facts")].reference(),
    old[&key("protected_validation_facts")].reference()
  );
}

#[test]
fn delivery_routes_unresolved_baseline_and_environment_checks_to_blocked() {
  use crate::factory_node_test_support::fixtures::key;
  use octacity_server_domain::Timestamp;
  use serde_json::json;

  let release = RELEASES
    .into_iter()
    .find(|release| release.identity == "ticket-delivery" && release.version == "v6")
    .expect("Delivery publishes the public-check classification contract");
  let (template, _) = release.load().unwrap();
  let schemas = template.data_schemas().unwrap();
  let result_schema = &schemas[&key("summary")];
  let input_schema = &schemas[&key("implementation_capture_gate_input")];
  let node = template
    .nodes
    .iter()
    .find(|node| node.key == key("implementation_result_gate"))
    .unwrap();
  let gate = node.gate.as_ref().unwrap();
  let binding = serde_json::to_value(&node.input_binding).unwrap();
  let mapping: FlowDataMapping = serde_json::from_value(binding["mapping"].clone()).unwrap();
  let accepted = json!({
    "work_kind":"defect", "size":"small", "risk":"low", "recommended_route":"requirements",
    "component":"api", "severity":"low", "priority":"low", "reproducibility":"unknown", "dependencies":[]
  });
  let at = Timestamp::from_unix_millis(50).unwrap();
  for (blocker, code, expected) in [
    (Some("baseline_failure"), 1, "blocked"),
    (Some("environment_failure"), 127, "blocked"),
    (Some("baseline_failure"), 0, "continue"),
    (None, 1, "changes_required"),
    (None, -1, "blocked"),
    (None, 0, "continue"),
  ] {
    let mut check = json!({"command":"project test", "exit_code":code});
    if let Some(blocker) = blocker {
      check["blocker_reason"] = json!(blocker);
    }
    let checks = json!([check]);
    let mut report = accepted.clone();
    report["public_checks"] = checks.clone();
    let report = FlowPayload::new(result_schema, report).unwrap();
    let input_digest = "a".repeat(64);
    let capture = json!({
      "candidate_revision":"new-revision", "candidate_digest":"b".repeat(64),
      "input_digest":input_digest, "fresh_until":100
    });
    let input = mapping
      .project_value(
        &json!({
          "result":report.value(), "accepted":accepted,
          "metadata":{"input_digest":input_digest, "build":{
            "profile":{"result_output":"codex-run-result"}, "primary_fresh_until":100,
            "outputs":{"candidate_facts":{"data":{"payload":{"value":capture}}}}
          }}
        }),
        input_schema,
      )
      .unwrap();
    assert_eq!(gate.select_at(&input, at).unwrap(), key(expected));
    if expected == "blocked" {
      let policy = serde_json::to_value(gate).unwrap();
      let output: FlowDataMapping = serde_json::from_value(policy["outputs"]["blocked"].clone()).unwrap();
      let diagnostic = output
        .project(&input, &schemas[&key("review_environment_diagnostic")])
        .unwrap();
      assert_eq!(diagnostic.value()["public_check_failures"], checks);
    }
  }
}

#[test]
fn ticket_delivery_retains_preupgrade_release_pins() {
  for (release, digest) in [
    (
      TICKET_DELIVERY,
      "89bc956b558ac691e5758afa4b12c48d738429752f5d6df22b0b6890386ca15d",
    ),
    (
      ISSUE_DELIVERY,
      "202257378dba094b8ef086edbd2dc665ec2c7382a09fb0485ab9a8fff2b938bf",
    ),
  ] {
    assert_eq!(
      release.load().unwrap().1.digest().to_string(),
      digest,
      "{}",
      release.version
    );
  }
}

#[test]
fn ticket_delivery_releases_accept_coder_public_check_diagnostics() {
  use crate::factory_node_test_support::fixtures::key;
  use serde_json::json;
  let issue = json!({"work_kind":"defect", "size":"small", "risk":"low",
    "recommended_route":"requirements", "component":"api", "severity":"low",
    "dependencies":[], "public_checks":[{"command":"project-check", "exit_code":-1,
      "diagnostic":"local service unavailable"}]});
  let mut predecessor = issue.clone();
  predecessor["admission_risk"] = json!("low");
  predecessor["research_required"] = json!(false);
  predecessor["research_accepted"] = json!(false);
  let mut issue = issue;
  issue["priority"] = json!("low");
  issue["reproducibility"] = json!("unknown");
  for (release, result) in [
    (PREDECESSOR_DELIVERY_DIAGNOSTICS, predecessor),
    (ISSUE_DELIVERY_DIAGNOSTICS, issue),
  ] {
    let (template, _) = release.load().unwrap();
    let node = template
      .nodes
      .iter()
      .find(|node| node.key == key("implementation"))
      .unwrap();
    let schemas = template.data_schemas().unwrap();
    FlowPayload::new(&schemas[&node.outcomes[0].schema], result)
      .unwrap_or_else(|error| panic!("Coder diagnostic rejected by {}: {error}", release.version));
  }
}

#[test]
fn ticket_delivery_manifest_contains_the_same_graph_as_the_resolved_example() {
  let direct = FlowDefinitionTemplate::from_manifest(TICKET_DELIVERY.manifest.1, |path| {
    Ok(bundled_part(path.as_str()).unwrap().to_vec())
  })
  .unwrap();
  let (released, _) = TICKET_DELIVERY.load().unwrap();
  assert!(
    serde_json::to_value(direct).unwrap() == serde_json::to_value(released).unwrap(),
    "the released manifest must describe the complete graph, including routes, queues and tasks"
  );
}

#[test]
fn ticket_delivery_release_has_one_route_from_each_successful_stage() {
  let (template, _) = TICKET_DELIVERY.load().unwrap();
  for (stage, outcome, next) in [
    ("reproduction-needed", "bypass", "requirements_needed"),
    ("reproduction-result", "reproduced", "requirements_needed"),
    ("requirements_review_policy", "automatic", "protected_tests"),
    ("requirements_approved", "accepted", "protected_tests"),
    ("protected_validation_gate", "passed", "prepare_pull_request"),
  ] {
    let routes: Vec<_> = template
      .transitions
      .iter()
      .filter(|edge| edge.predecessor().as_str() == stage && edge.outcome().as_str() == outcome)
      .map(FlowTransition::target)
      .collect();
    assert_eq!(routes, [&FlowTransitionTarget::Node(next.parse().unwrap())], "{stage}");
  }
  assert!(
    template
      .terminals
      .keys()
      .any(|key| key.as_str() == "delivered_for_review")
  );
}

#[test]
fn ticket_delivery_consumes_only_selected_fields_of_the_exact_published_triage_schema() {
  use crate::factory_node_test_support::fixtures::key;
  use serde_json::json;
  let (mut template, _) = TICKET_DELIVERY.load().unwrap();
  let triage = TRIAGE.predecessor_fixture().unwrap();
  let triage = triage.data_schemas().unwrap().remove(&key("summary")).unwrap();
  let incompatible = FlowDataSchema::new(
    key("text-only"),
    key("v1"),
    FlowValueSchema::String {
      min_bytes: 0,
      max_bytes: 4096,
    },
  )
  .unwrap();
  let parameters = TICKET_DELIVERY.parameters().unwrap();
  let incoming = parameters.incoming.as_ref().unwrap();
  assert!(super::super::delivery::bind_predecessor(&mut template, &incompatible, incoming).is_err());
  super::super::delivery::bind_predecessor(&mut template, &triage, incoming).unwrap();
  let entry = template.nodes.iter().find(|node| node.key == template.entry).unwrap();
  let requirements = template
    .nodes
    .iter()
    .find(|node| node.key == key("requirements_needed"))
    .unwrap();
  let shape = template.data_schemas().unwrap();
  let projected = |node: &FlowTemplateNode| {
    let encoded = serde_json::to_value(&node.input_binding).unwrap();
    let mapping: FlowDataMapping = serde_json::from_value(encoded["mapping"].clone()).unwrap();
    let triage = json!({"accepted":true,"admission_risk":"low","assessment":{
      "work_kind":"defect","reproducibility":"unknown","size":"small","risk":"low","component":"server",
      "recommended_route":"requirements","severity":"low","dependencies":[],"priority_assessment":30,
      "private":"must not propagate"
    }});
    assert!(
      node
        .input_binding
        .incoming_schemas()
        .all(|schema| schema == shape.get(&key("predecessor")).unwrap().reference())
    );
    mapping
      .project_value(&json!({"triage":triage}), &shape[&node.input_schema])
      .unwrap()
  };
  assert_eq!(
    projected(entry).value(),
    &json!({"work_kind":"defect","reproducibility":"unknown","triage_accepted":true})
  );
  assert_eq!(
    projected(requirements).value(),
    &json!({"summary":{
    "work_kind":"defect","size":"small","risk":"low","admission_risk":"low","recommended_route":"requirements",
    "component":"server","severity":"low","dependencies":[],"research_required":false,"research_accepted":false
  },"priority_assessment":30})
  );
  assert_eq!(shape[&key("predecessor")], triage);
}

#[test]
fn ticket_delivery_publishes_exact_installed_commands_and_review_target_as_ordinary_nodes() {
  use crate::factory_node_test_support::{fixtures, probe_observation_contract};
  let (mut template, _) = TICKET_DELIVERY.load().unwrap();
  let project = octacity_server_domain::ProjectId::generate();
  let mut profiles = std::collections::BTreeMap::new();
  let mut commands = std::collections::BTreeMap::new();
  let schemas = template.data_schemas().unwrap();
  for node in &template.nodes {
    let Some(alias) = &node.build_profile else { continue };
    let mut build = fixtures::binding(project);
    build.result_outcome = node.outcomes[0].key.clone();
    if node.kind == FlowNodeKind::BuildCommand {
      let result = schemas
        .get(&node.outcomes[0].schema)
        .cloned()
        .unwrap_or_else(|| probe_observation_contract().report_schema().unwrap());
      commands.insert(
        alias.clone(),
        super::super::FactoryPresetCommandSelection {
          build,
          result,
          permissions: node.permissions.clone(),
        },
      );
    } else {
      profiles.insert(alias.clone(), build);
    }
  }
  let publication = super::super::FactoryPresetPublicationSelection {
    plugin: fixtures::reference("installed-publisher"),
    target: fixtures::reference("installed-review-target"),
    permissions: FactoryPermissionSet::try_new(FactoryPermissionDraft {
      plugins: vec![fixtures::reference("installed-publisher")],
      ..Default::default()
    })
    .unwrap(),
  };
  let receipt = schemas[&fixtures::key("pull_request_receipt")].clone();
  let choice = FactoryCandidatePublicationChoice {
    plugin: publication.plugin.clone(),
    target: publication.target.clone(),
    repository_id: octacity_server_domain::RepositoryId::generate(),
    outcome: FlowOutcomeDefinition::new(
      fixtures::key("published"),
      FlowOutcomeKind::Success,
      receipt.reference().clone(),
    ),
    receipt_schema: Some(receipt),
    review_url: true,
    review_branch_update: true,
    permissions: Default::default(),
  };
  let command_bindings = super::super::delivery::bind_installed_steps(
    &mut template,
    &commands,
    &publication,
    &choice,
    TICKET_DELIVERY.parameters().unwrap().publication.as_ref().unwrap(),
  )
  .unwrap();
  let implementation = template
    .nodes
    .iter_mut()
    .find(|node| node.key.as_str() == "implementation")
    .unwrap();
  let build = profiles.remove(&implementation.build_profile.take().unwrap()).unwrap();
  let role = FactoryRole::publish(
    FactoryRoleId::generate(),
    project,
    FactoryRoleDefinition {
      name: FactoryText::new("Coder").unwrap(),
      instructions: "Implement the accepted requirements.".into(),
      template: None,
      skills: Default::default(),
      icon: None,
      avatar: None,
      description: String::new(),
      concurrency_limit: None,
    },
  )
  .unwrap();
  let mut profile = octacity_server_store::testing::role_profile_contract_definition(project);
  profile.toolchain = FactoryTaskToolchain {
    executable: build.tool.clone(),
    plugin: build.plugin.clone(),
    model: build.model_or_tool.clone(),
  };
  profile.build_configuration = build.build_configuration.clone();
  profile.budget = implementation.budget;
  profile.permissions = implementation.permissions.clone();
  profile.execution = Default::default();
  profile.context_requirements.clear();
  let profile = FactoryRoleProfile::publish(FactoryRoleProfileId::generate(), project, &role, profile).unwrap();
  let candidate = fixtures::key("selected");
  implementation.profile_selection = Some(FlowProfileSelectionBinding {
    role: role.reference().clone(),
    candidates: [(candidate.clone(), FlowProfileCandidate { profile, build })].into(),
    policy: FlowProfileSelectionPolicy::Manual {
      candidate: Some(candidate.clone()),
    },
    failure: FlowProfileSelectionFailure::ManualSelection,
    selection_budget: BudgetUsage::default(),
  });
  template.execution = FlowExecutionPolicy::new(
    template.execution.budget(),
    publication.permissions.clone(),
    template.execution.max_active_nodes(),
  )
  .unwrap();
  profiles.extend(command_bindings);
  let published = template
    .instantiate(FlowDefinitionId::generate(), FlowDefinitionVersion::INITIAL, &profiles)
    .unwrap();
  let limits = FlowAdmissionLimits::product_defaults(
    template.execution.max_active_nodes(),
    template.execution.budget(),
    publication.permissions.clone(),
  )
  .unwrap();
  let published = FactoryFlowConfiguration::new(
    PinnedFlowDefinitionClosure::new(published.definition.reference(), vec![published.definition]).unwrap(),
    limits,
    published.schemas,
    Default::default(),
  )
  .unwrap();
  let published = published.closure.definition(published.closure.root()).unwrap();
  let implementation = published.node(&fixtures::key("implementation")).unwrap();
  let build = &implementation.profile_selection().unwrap().candidates[&candidate].build;
  assert!(build.capture_deliverables.is_some());
  for (node, alias) in [
    ("reproduction", "reproduction"),
    ("tests_on_base", "tests_on_base"),
    ("protected_validation", "protected.validation"),
  ] {
    let node = published.node(&fixtures::key(node)).unwrap();
    let command = &commands[&fixtures::key(alias)];
    assert_eq!(
      node.build().unwrap().build_configuration,
      command.build.build_configuration
    );
    assert_eq!(node.outcomes()[0].schema(), command.result.reference());
  }
  let action = published
    .node(&fixtures::key("publish_pull_request"))
    .unwrap()
    .action()
    .unwrap();
  assert_eq!(action.plugin(), &publication.plugin);
  assert_eq!(
    action.parameters()["target"],
    serde_json::to_value(publication.target).unwrap()
  );
}

#[test]
fn review_branch_publication_is_opt_in_for_new_presets() {
  let load = |version| {
    RELEASES
      .iter()
      .find(|release| release.identity == "ticket-delivery" && release.version == version)
      .unwrap_or_else(|| panic!("missing Delivery {version}"))
      .load()
      .unwrap()
      .0
  };
  let publisher = |template: &FlowDefinitionTemplate| {
    template
      .nodes
      .iter()
      .find(|node| node.key.as_str() == "publish_pull_request")
      .unwrap()
      .action
      .clone()
      .unwrap()
  };
  for (old, new) in [("v12", "v14"), ("v13", "v15")] {
    let old = load(old);
    let new = load(new);
    assert!(publisher(&old).parameters().get("rework_outcome").is_none());
    assert_eq!(publisher(&new).parameters()["rework_outcome"], "reworked");
    assert!(
      old
        .transitions
        .iter()
        .any(|edge| edge.outcome().as_str() == "rework_verified")
    );
    assert!(
      !new
        .transitions
        .iter()
        .any(|edge| edge.outcome().as_str() == "rework_verified")
    );
    assert!(
      new
        .transitions
        .iter()
        .any(|edge| edge.predecessor().as_str() == "publish_pull_request" && edge.outcome().as_str() == "reworked")
    );
    assert!(
      new
        .transitions
        .iter()
        .any(|edge| edge.predecessor().as_str() == "publish_pull_request" && edge.outcome().as_str() == "published")
    );
  }
}
