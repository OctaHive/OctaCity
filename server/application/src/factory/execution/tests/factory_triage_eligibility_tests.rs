//! Native evidence crosses the released triage result contract and declarative policy.
use super::*;
use octacity_server_factory::{FlowDefinitionTemplate, FlowGateProgram, FlowPayload};

fn template() -> FlowDefinitionTemplate {
  fixtures::supplied_triage_template().unwrap()
}

fn assessment() -> Value {
  json!({"fit":"fits","uncertainty":"clear","reason":"Same documented symptom and affected component.",
    "duplicate": true})
}

fn conclusion() -> Value {
  json!({"assessment":assessment(),"claims":[
    {"connection":"issues","tool":"lookup","arguments_json":"{\"query\":\"candidate\"}","pointer":"/candidate","json_text":0,"value_json":"{\"id\":\"ISSUE-42\",\"version\":3}"},
    {"connection":"issues","tool":"lookup","arguments_json":"{\"query\":\"candidate\"}","pointer":"/coverage/has_more","json_text":0,"value_json":"false"}
  ]})
}

// A reviewed finite external server uses its native lookup contract. Only policy
// literals change; it needs no provider query adapter or different result verifier.
fn reviewed_gate(template: &FlowDefinitionTemplate) -> FlowGateProgram {
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key.as_str() == "eligibility_gate")
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  let wire = serde_json::to_string(gate)
    .unwrap()
    .replace("read_issue", "lookup")
    .replace("search_issues", "lookup")
    .replace("/issue\"", "/candidate\"");
  serde_json::from_str(&wire).unwrap()
}

#[test]
fn triage_eligibility_accepts_only_a_reviewed_observed_duplicate_and_skips_the_analyst() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let retained = bound.verify_conclusion(conclusion()).unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  let result = FlowPayload::new(&schemas[&key("eligibility_observations")], retained)
    .expect("the triage result must accept independently retained MCP evidence and bounded assessment");
  let input = FlowPayload::new(
    &schemas[&key("eligibility_gate_input")],
    owner_input(&f, result.value().clone()),
  )
  .unwrap();
  let selected = reviewed_gate(&template)
    .select_at(&input, Timestamp::from_unix_millis(1006).unwrap())
    .unwrap();
  assert_eq!(selected.as_str(), "duplicate");
  let transition = template
    .transitions
    .iter()
    .find(|transition| transition.predecessor().as_str() == "eligibility_gate" && transition.outcome() == &selected)
    .unwrap();
  assert_eq!(
    serde_json::to_value(transition.target()).unwrap(),
    json!({"kind":"terminal","key":"rejected"})
  );
  assert_eq!(
    input.value()["conclusion"]["verification"]["duplicate_proven"],
    false,
    "the reviewed business policy owns acceptance, not the generic observation verifier"
  );
}

#[test]
fn triage_eligibility_candidate_formatting_does_not_change_the_observed_duplicate_decision() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  for candidate in [
    r#"{"id":"ISSUE-42","version":3}"#,
    "{\n  \"version\": 3,\n  \"id\": \"ISSUE-42\"\n}",
  ] {
    let mut model = conclusion();
    model["assessment"] =
      json!({"fit":"fits","uncertainty":"clear","reason":"Same documented symptom.","duplicate":true});
    model["claims"][0]["value_json"] = json!(candidate);
    let verified = bound.verify_conclusion(model).unwrap();
    let result = FlowPayload::new(&schemas[&key("eligibility_observations")], verified)
      .expect("the candidate is selected by its verified detail claim, without a second JSON representation");
    assert!(result.value()["assessment"].get("duplicate_candidate_json").is_none());
    assert_eq!(
      serde_json::from_str::<Value>(result.value()["claims"][0]["value_json"].as_str().unwrap()).unwrap(),
      json!({"id":"ISSUE-42","version":3})
    );
    let input = FlowPayload::new(
      &schemas[&key("eligibility_gate_input")],
      owner_input(&f, result.value().clone()),
    )
    .unwrap();
    assert_eq!(
      reviewed_gate(&template)
        .select_at(&input, Timestamp::from_unix_millis(1012).unwrap())
        .unwrap()
        .as_str(),
      "duplicate"
    );
  }
}

#[test]
fn triage_eligibility_keeps_one_candidate_claim_and_one_coverage_claim() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let schema = template()
    .data_schemas()
    .unwrap()
    .remove(&key("eligibility_observations"))
    .unwrap();
  let mut model = conclusion();
  let additional_candidate = model["claims"][0].clone();
  model["claims"].as_array_mut().unwrap().push(additional_candidate);
  let verified = bound.verify_conclusion(model).unwrap();
  assert!(
    FlowPayload::new(&schema, verified).is_err(),
    "the two-claim contract leaves only one candidate when the required coverage claim is present"
  );
}

#[test]
fn triage_eligibility_routes_clear_fit_and_out_of_scope_without_inventing_global_absence() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  for (fit, expected) in [("fits", "classify"), ("out_of_scope", "out_of_scope")] {
    let mut model = conclusion();
    model["assessment"]["duplicate"] = json!(false);
    model["assessment"]["fit"] = json!(fit);
    let retained = bound.verify_conclusion(model).unwrap();
    let result = FlowPayload::new(&schemas[&key("eligibility_observations")], retained).unwrap();
    let input = FlowPayload::new(
      &schemas[&key("eligibility_gate_input")],
      owner_input(&f, result.value().clone()),
    )
    .unwrap();
    let outcome = reviewed_gate(&template)
      .select_at(&input, Timestamp::from_unix_millis(1006).unwrap())
      .unwrap();
    assert_eq!(outcome.as_str(), expected, "{fit}");
    let transition = template
      .transitions
      .iter()
      .find(|t| t.predecessor().as_str() == "eligibility_gate" && t.outcome() == &outcome)
      .unwrap();
    assert_eq!(
      serde_json::to_value(transition.target()).unwrap(),
      if expected == "classify" {
        json!({"kind":"node","key":"classification"})
      } else {
        json!({"kind":"terminal","key":"rejected"})
      }
    );
    assert_eq!(result.value()["verification"]["global_absence_proven"], false);
    assert_eq!(result.value()["verification"]["coverage"], "unknown");
  }
}

#[test]
fn triage_eligibility_waits_for_declared_input_or_review_and_never_dispatches_the_analyst() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  for (fit, uncertainty, expected) in [
    ("fits", "needs_input", "needs_input"),
    ("fits", "review", "review"),
    ("inconclusive", "clear", "review"),
  ] {
    let mut model = conclusion();
    model["assessment"]["fit"] = json!(fit);
    model["assessment"]["uncertainty"] = json!(uncertainty);
    let result = FlowPayload::new(
      &schemas[&key("eligibility_observations")],
      bound.verify_conclusion(model).unwrap(),
    )
    .unwrap();
    let input = FlowPayload::new(
      &schemas[&key("eligibility_gate_input")],
      owner_input(&f, result.value().clone()),
    )
    .unwrap();
    let outcome = reviewed_gate(&template)
      .select_at(&input, Timestamp::from_unix_millis(1006).unwrap())
      .unwrap();
    assert_eq!(outcome.as_str(), expected, "{fit}/{uncertainty}");
    let transition = template
      .transitions
      .iter()
      .find(|t| t.predecessor().as_str() == "eligibility_gate" && t.outcome() == &outcome)
      .unwrap();
    assert_eq!(
      serde_json::to_value(transition.target()).unwrap(),
      json!({"kind":"terminal","key":"project_review"})
    );
  }
}

fn owner_input(f: &EvidenceFixture, conclusion: Value) -> Value {
  let identity = &f.native.documents[0].identity;
  json!({"conclusion":conclusion,"producer":{"build_id":identity.build_id,"attempt_id":identity.attempt_id,
    "job_id":identity.job_id,"tool":factory_mcp_evidence_verifier(),"plugin":f.role.package().inputs().task.plugin()},
    "fresh_until":1020})
}

#[test]
fn triage_eligibility_requires_the_actual_result_verifier_execution_and_freshness() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  let original = owner_input(&f, bound.verify_conclusion(conclusion()).unwrap());
  for case in [
    "valid",
    "unverified",
    "substituted_build",
    "substituted_attempt",
    "substituted_job",
    "stale",
  ] {
    let mut value = original.clone();
    match case {
      "unverified" => value["producer"]["tool"] = json!(reference("model-output", 44)),
      "substituted_build" => value["producer"]["build_id"] = json!(octacity_server_domain::BuildId::generate()),
      "substituted_attempt" => value["producer"]["attempt_id"] = json!(octacity_server_domain::AttemptId::generate()),
      "substituted_job" => value["producer"]["job_id"] = json!(octacity_server_domain::JobId::generate()),
      "stale" => value["fresh_until"] = json!(1005),
      _ => {}
    }
    let payload = FlowPayload::new(&schemas[&key("eligibility_gate_input")], value)
      .expect("the gate contract must carry independently owned output provenance and freshness");
    assert_eq!(
      reviewed_gate(&template)
        .select_at(&payload, Timestamp::from_unix_millis(1006).unwrap())
        .unwrap()
        .as_str(),
      if case == "valid" { "duplicate" } else { "review" },
      "{case}"
    );
  }
}

#[test]
fn triage_eligibility_rejects_forged_candidates_references_and_model_control_fields() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  for case in [
    "candidate",
    "reference",
    "write_tool",
    "ambient_connection",
    "route",
    "effect",
    "oversized_reason",
    "unknown_fit",
  ] {
    let mut model = conclusion();
    match case {
      "candidate" => model["claims"][0]["value_json"] = json!("{\"id\":\"HIDDEN-99\",\"version\":3}"),
      "reference" => {
        model["evidence"] = json!([capture.mcp_calls()[0].reference()]);
        model["evidence"][0]["sequence"] = json!(999);
      }
      "write_tool" => model["claims"][0]["tool"] = json!("close_issue"),
      "ambient_connection" => model["claims"][0]["connection"] = json!("reporter"),
      "route" => model["assessment"]["route"] = json!("classification"),
      "effect" => model["assessment"]["close_issue"] = json!(true),
      "oversized_reason" => model["assessment"]["reason"] = json!("x".repeat(2049)),
      _ => model["assessment"]["fit"] = json!("definitely"),
    }
    let observed = bound.verify_conclusion(model).and_then(|value| {
      FlowPayload::new(&schemas[&key("eligibility_observations")], value)
        .map_err(|_| crate::ApplicationError::invalid())
    });
    assert!(observed.is_err(), "{case} cannot reach an accepted triage result");
  }
}

#[test]
fn triage_eligibility_keeps_incomplete_unknown_and_unclaimed_coverage_in_review() {
  let template = template();
  let schemas = template.data_schemas().unwrap();
  for case in [
    "more_pages",
    "unknown",
    "truncated",
    "no_claims",
    "unresolved_candidate",
    "untrusted_verification",
  ] {
    let result = if case == "more_pages" {
      r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":true}}"#
    } else if case == "truncated" {
      r#"{"candidate":{"id":"ISSUE-42","version":3},"truncated":true}"#
    } else {
      r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#
    };
    let f = fixture(result);
    let capture = f.capture();
    let bound = capture
      .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
      .unwrap();
    let mut model = conclusion();
    match case {
      "more_pages" => model["claims"][1]["value_json"] = json!("true"),
      "unknown" | "truncated" => {
        model["claims"].as_array_mut().unwrap().truncate(1);
      }
      "no_claims" => model["claims"] = json!([]),
      "unresolved_candidate" => {
        model["claims"].as_array_mut().unwrap().remove(0);
      }
      _ => {
        model["claims"] = json!([]);
        model["verification"] = json!({"status":"observed","duplicate_proven":true,"coverage":"complete"});
      }
    }
    let value = bound.verify_conclusion(model).unwrap();
    let payload = FlowPayload::new(&schemas[&key("eligibility_observations")], value).unwrap();
    let input = FlowPayload::new(
      &schemas[&key("eligibility_gate_input")],
      owner_input(&f, payload.value().clone()),
    )
    .unwrap();
    assert_eq!(
      reviewed_gate(&template)
        .select_at(&input, Timestamp::from_unix_millis(1006).unwrap())
        .unwrap()
        .as_str(),
      "review",
      "{case}"
    );
    assert_eq!(payload.value()["verification"]["global_absence_proven"], false);
  }
}

#[test]
fn triage_eligibility_release_uses_the_shared_native_conclusion_contract() {
  let schemas = template().data_schemas().unwrap();
  let retained = schemas[&key("eligibility_observations")].shape();
  let octacity_server_factory::FlowValueSchema::Object { fields } = retained else {
    panic!("closed conclusion")
  };
  let mut shared = factory_mcp_conclusion_shape(fields[&key("assessment")].value().clone());
  let FlowValueSchema::Object { fields } = &mut shared else {
    panic!("closed shared conclusion")
  };
  let mut claims = fields[&key("claims")].value().clone();
  let FlowValueSchema::Array { max_items, .. } = &mut claims else {
    panic!("bounded claims")
  };
  *max_items = 2; // One selected entity and one required coverage value; the shared wire grammar is unchanged.
  fields.insert(key("claims"), FlowFieldSchema::required(claims));
  assert_eq!(*retained, shared);
}

fn native_issue_fixture() -> (EvidenceFixture, Value) {
  native_issue_search_fixture(None, false)
}

enum SearchFailure {
  BeforeRetry(Value),
  BetweenIdenticalSearches,
  LaterPartialSearch,
  OverlappingSuccess,
  BeforeMalformedRetry,
  DetachedPage,
  PaginatedRetry { linked: bool },
  ReadOnly,
  RepairedSearchAndFailedRead,
  MultipleRepairedSearches,
  AfterSearch,
  IssueRead,
}

fn native_issue_search_fixture(failure: Option<SearchFailure>, has_more: bool) -> (EvidenceFixture, Value) {
  let mut f = fixture_with_tools("{}", vec!["read_issue".into(), "search_issues".into()]);
  let mut rows = std::str::from_utf8(&f.native.documents[1].bytes)
    .unwrap()
    .lines()
    .map(|line| serde_json::from_str::<Value>(line).unwrap())
    .collect::<Vec<_>>();
  let id = "00000000-0000-0000-0000-000000000042";
  let entity = json!({"id":id,"project_id":"00000000-0000-0000-0000-000000000001","number":42,"version":3,"applicability_version":2,
    "content_available":true,"content":{"title":"Authentication cancellation","description":"Cancellation interrupts the request.","acceptance":"Reproduce and triage.","priority":3},
    "workflow_id":"00000000-0000-0000-0000-000000000010","workflow_version":1,"status_id":"00000000-0000-0000-0000-000000000011","created_at":1000,"updated_at":1005});
  for row in &mut rows[..2] {
    row["event"]["item"]["tool"] = json!("read_issue");
    row["event"]["item"]["arguments"] = json!({"issue_id":id});
  }
  rows[1]["event"]["item"]["result"] = json!({"content":[{"type":"text","text":json!({"issue":entity}).to_string()}]});
  let terminal = rows.pop().unwrap();
  for (sequence, event, status) in [(2, "item.started", "in_progress"), (3, "item.completed", "completed")] {
    rows.push(json!({"format_version":2,"sequence":sequence,"observed_at_unix_millis":1004+sequence,
      "event":{"type":event,"item":{"id":"call-2","type":"mcp_tool_call","server":"issues","tool":"search_issues","arguments":{"query":"candidate"},
        "status":status,"result":if sequence==3 {json!({"content":[{"type":"text","text":json!({"coverage":{"has_more":has_more},"next_cursor":has_more.then_some("additional-page")}).to_string()}]})} else {Value::Null},"error":null}}}));
  }
  let mut terminal = terminal;
  terminal["sequence"] = json!(4);
  terminal["observed_at_unix_millis"] = json!(1008);
  rows.push(terminal);
  if matches!(failure, Some(SearchFailure::ReadOnly)) {
    rows.drain(2..4);
    rows[2]["sequence"] = json!(2);
  }
  if let Some(failure) = failure {
    let late_partial = matches!(failure, SearchFailure::LaterPartialSearch);
    let overlapping_success = matches!(failure, SearchFailure::OverlappingSuccess);
    let malformed = matches!(failure, SearchFailure::BeforeMalformedRetry);
    if matches!(failure, SearchFailure::DetachedPage) {
      for row in &mut rows[2..4] {
        row["event"]["item"]["arguments"]["cursor"] = json!("detached");
      }
    }
    if late_partial {
      let mut latest = rows[2..4].to_vec();
      for row in &mut latest {
        row["event"]["item"]["id"] = json!("latest-search");
      }
      latest[1]["event"]["item"]["result"]["content"][0]["text"] =
        json!(json!({"next_cursor":"additional-page","coverage":{"has_more":true}}).to_string());
      rows.splice(4..4, latest);
    }
    if let SearchFailure::PaginatedRetry { linked } = failure {
      let mut continuation = rows[2..4].to_vec();
      for row in &mut continuation {
        row["event"]["item"]["id"] = json!("next-page");
        row["event"]["item"]["arguments"]["cursor"] = if linked { json!("next-page") } else { json!("unrelated") };
      }
      rows[3]["event"]["item"]["result"]["content"][0]["text"] =
        json!(json!({"next_cursor":"next-page","coverage":{"has_more":true}}).to_string());
      rows.splice(4..4, continuation);
    }
    if matches!(failure, SearchFailure::MultipleRepairedSearches) {
      let mut alternate = rows[2..4].to_vec();
      for row in &mut alternate {
        row["event"]["item"]["id"] = json!("alternate");
        row["event"]["item"]["arguments"]["query"] = json!("alternate");
      }
      let mut failed = alternate.clone();
      for row in &mut failed {
        row["event"]["item"]["id"] = json!("failed-alternate");
        row["event"]["item"]["arguments"]["limit"] = json!(100);
      }
      failed[1]["event"]["item"]["status"] = json!("failed");
      failed[1]["event"]["item"]["result"] = Value::Null;
      failed[1]["event"]["item"]["error"] = json!({"message":"Invalid tool arguments"});
      rows.splice(4..4, failed.into_iter().chain(alternate));
    }
    if matches!(failure, SearchFailure::BetweenIdenticalSearches) {
      let mut earlier = rows[2..4].to_vec();
      for row in &mut earlier {
        row["event"]["item"]["id"] = json!("earlier-search");
      }
      rows.splice(2..2, earlier);
    }
    if matches!(failure, SearchFailure::RepairedSearchAndFailedRead) {
      let mut failed_read = rows[0..2].to_vec();
      for row in &mut failed_read {
        row["event"]["item"]["id"] = json!("failed-read");
      }
      failed_read[1]["event"]["item"]["status"] = json!("failed");
      failed_read[1]["event"]["item"]["result"] = Value::Null;
      failed_read[1]["event"]["item"]["error"] = json!({"message":"Read unavailable"});
      rows.splice(4..4, failed_read);
    }
    let (source, position, arguments) = match failure {
      SearchFailure::ReadOnly | SearchFailure::DetachedPage => (0..0, 0, None),
      SearchFailure::BeforeRetry(arguments) => (2..4, 2, Some(arguments)),
      SearchFailure::BetweenIdenticalSearches => (2..4, 4, Some(json!({"query":"candidate"}))),
      SearchFailure::PaginatedRetry { .. }
      | SearchFailure::LaterPartialSearch
      | SearchFailure::OverlappingSuccess
      | SearchFailure::BeforeMalformedRetry
      | SearchFailure::RepairedSearchAndFailedRead
      | SearchFailure::MultipleRepairedSearches => (2..4, 2, Some(json!({"query":"candidate","limit":100}))),
      SearchFailure::AfterSearch => (2..4, 4, Some(json!({"query":"candidate","limit":100}))),
      SearchFailure::IssueRead => (0..2, 4, None),
    };
    let mut invalid = rows[source].to_vec();
    for row in &mut invalid {
      row["event"]["item"]["id"] = json!("failed-call");
      if let Some(arguments) = &arguments {
        row["event"]["item"]["arguments"] = arguments.clone();
      }
    }
    if let Some(completion) = invalid.get_mut(1) {
      completion["event"]["item"]["status"] = json!(if malformed { "completed" } else { "failed" });
      completion["event"]["item"]["result"] = Value::Null;
      completion["event"]["item"]["error"] = if malformed {
        Value::Null
      } else {
        json!({"message":"Invalid tool arguments"})
      };
    }
    rows.splice(position..position, invalid);
    if late_partial {
      // The partial response starts before the successful retry and arrives after it.
      let late_start = rows.remove(6);
      rows.insert(4, late_start);
    }
    if overlapping_success {
      let retry_start = rows.remove(4);
      rows.insert(3, retry_start);
    }
    for (sequence, row) in rows.iter_mut().enumerate() {
      row["sequence"] = json!(sequence);
      row["observed_at_unix_millis"] = json!(1000 + sequence);
    }
  }
  let trace = rows
    .iter()
    .flat_map(|row| {
      let mut bytes = serde_json::to_vec(row).unwrap();
      bytes.push(b'\n');
      bytes
    })
    .collect::<Vec<_>>();
  let mut provenance: Value = serde_json::from_slice(&f.native.documents[2].bytes).unwrap();
  provenance["capture"]["trace_digest"]["value"] = json!(FactoryDigest::content_blake3(&trace));
  provenance["capture"]["record_count"] = json!(rows.len());
  f.native.replace_document_bytes("codex-run-trace", trace);
  f.native.replace_document("codex-run-provenance", provenance);
  (f, entity)
}

#[test]
fn v5_eligibility_distinguishes_unchecked_and_detached_searches_from_a_failed_read() {
  let template = fixtures::supplied_triage_template_variant("v5.json").unwrap();
  let schemas = template.data_schemas().unwrap();
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key == key("eligibility_gate"))
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  for (scenario, claims, coverage, failure) in [
    (SearchFailure::ReadOnly, json!([]), "not_checked", Value::Null),
    (
      SearchFailure::DetachedPage,
      json!([{
        "connection":"issues","tool":"search_issues","arguments_json":"{\"query\":\"candidate\",\"cursor\":\"detached\"}",
        "pointer":"/coverage/has_more","json_text":0,"value_json":"false"
      }]),
      "unknown",
      Value::Null,
    ),
    (
      SearchFailure::RepairedSearchAndFailedRead,
      json!([{
        "connection":"issues","tool":"search_issues","arguments_json":"{\"query\":\"candidate\"}",
        "pointer":"/coverage/has_more","json_text":0,"value_json":"false"
      }]),
      "complete",
      json!("issue_read_failed"),
    ),
  ] {
    let (f, _) = native_issue_search_fixture(Some(scenario), false);
    let capture = f.capture();
    let bound = capture
      .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
      .unwrap();
    let value = bound
      .verify_conclusion_for_schema(
        json!({"assessment":{"fit":"fits","uncertainty":"clear","reason":"Fits.","duplicate":false},"claims":claims}),
        schemas[&key("eligibility_observations")].reference(),
      )
      .unwrap();
    let input = FlowPayload::new(&schemas[&key("eligibility_gate_input")], owner_input(&f, value)).unwrap();
    let at = Timestamp::from_unix_millis(1012).unwrap();
    assert_eq!(gate.select_at(&input, at).unwrap(), key("review"));
    let wire = serde_json::to_value(gate).unwrap();
    let mapping: FlowDataMapping = serde_json::from_value(wire["precondition_failure_output"].clone()).unwrap();
    let accepted = mapping.project(&input, &schemas[&key("eligibility_accepted")]).unwrap();
    assert_eq!(accepted.value()["duplicate_coverage"], coverage);
    assert_eq!(accepted.value()["lookup"]["failure"], failure);
  }
}

#[test]
fn triage_named_schema_with_a_different_digest_keeps_generic_mcp_verification() {
  let (f, _) = native_issue_search_fixture(Some(SearchFailure::IssueRead), false);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let pin = ImmutableReference::new(
    key("factory.triage.eligibility_observations"),
    key("v3"),
    FactoryDigest::from_bytes([91; 32]),
  );
  let value = bound
    .verify_conclusion_for_schema(
      json!({
        "assessment":{"fit":"fits","uncertainty":"clear","reason":"Fits.","duplicate":false},
        "claims":[{"connection":"issues","tool":"search_issues","arguments_json":"{\"query\":\"candidate\"}",
          "pointer":"/coverage/has_more","json_text":0,"value_json":"false"}]
      }),
      &pin,
    )
    .unwrap();
  assert_eq!(value["verification"]["status"], "observed");
  assert_eq!(value["verification"]["coverage"], "unknown");
}

#[test]
fn triage_eligibility_accepts_only_verified_coverage_after_a_failed_search() {
  let template = fixtures::supplied_triage_template_variant("v5.json").unwrap();
  let schemas = template.data_schemas().unwrap();
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key == key("eligibility_gate"))
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  for (case, failure, has_more, expected) in [
    (
      "same search",
      SearchFailure::BeforeRetry(json!({"query":" Candidate ","limit":100})),
      false,
      "classify",
    ),
    (
      "incomplete retry",
      SearchFailure::BeforeRetry(json!({"query":"candidate","limit":100})),
      true,
      "review",
    ),
    (
      "different query",
      SearchFailure::BeforeRetry(json!({"query":"different","limit":100})),
      false,
      "review",
    ),
    (
      "different page",
      SearchFailure::BeforeRetry(json!({"query":"candidate","cursor":"other-page","limit":100})),
      false,
      "review",
    ),
    (
      "a verified retry replaces a malformed reply",
      SearchFailure::BeforeMalformedRetry,
      false,
      "classify",
    ),
    ("failure after success", SearchFailure::AfterSearch, false, "review"),
    (
      "a newer full reply repairs an overlapping failed request",
      SearchFailure::OverlappingSuccess,
      false,
      "classify",
    ),
    (
      "a newer partial reply supersedes the earlier complete retry",
      SearchFailure::LaterPartialSearch,
      false,
      "review",
    ),
    (
      "the repeated result identifies the latest successful call",
      SearchFailure::BetweenIdenticalSearches,
      false,
      "classify",
    ),
    (
      "identical partial replies allow a review result",
      SearchFailure::BetweenIdenticalSearches,
      true,
      "review",
    ),
    ("failed read", SearchFailure::IssueRead, false, "review"),
    (
      "retry continues to a verified last page",
      SearchFailure::PaginatedRetry { linked: true },
      false,
      "classify",
    ),
    (
      "unrelated cursor is not a continuation",
      SearchFailure::PaginatedRetry { linked: false },
      false,
      "review",
    ),
  ] {
    let arguments = if let SearchFailure::PaginatedRetry { linked } = failure {
      json!({"query":"candidate","cursor":if linked {"next-page"} else {"unrelated"}})
    } else {
      json!({"query":"candidate"})
    };
    let failure_status = if matches!(failure, SearchFailure::BeforeMalformedRetry) {
      "malformed"
    } else {
      "failed"
    };
    let (f, _) = native_issue_search_fixture(Some(failure), has_more);
    let capture = f.capture();
    let bound = capture
      .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
      .unwrap();
    let value = bound
      .verify_conclusion_for_schema(
        json!({
          "assessment":{"fit":"fits","uncertainty":"clear","reason":"Fits the project.","duplicate":false},
          "claims":[{"connection":"issues","tool":"search_issues","arguments_json":arguments.to_string(),
            "pointer":"/coverage/has_more","json_text":0,"value_json":has_more.to_string()}]
        }),
        schemas[&key("eligibility_observations")].reference(),
      )
      .unwrap_or_else(|error| panic!("{case}: {error:?}"));
    assert!(
      value["verification"]["observations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|call| call["status"] == failure_status)
    );
    let input = FlowPayload::new(&schemas[&key("eligibility_gate_input")], owner_input(&f, value)).unwrap();
    let selected = gate
      .select_at(&input, Timestamp::from_unix_millis(1012).unwrap())
      .unwrap();
    assert_eq!(selected.as_str(), expected, "{case}");
  }
}

#[test]
fn v5_recovers_multiple_searches_without_displacing_the_candidate_claim() {
  let template = fixtures::supplied_triage_template_variant("v5.json").unwrap();
  let schemas = template.data_schemas().unwrap();
  let (f, entity) = native_issue_search_fixture(Some(SearchFailure::MultipleRepairedSearches), false);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let value = bound
    .verify_conclusion_for_schema(
      json!({"assessment":assessment(),"claims":[
        {"connection":"issues","tool":"read_issue","arguments_json":json!({"issue_id":entity["id"]}).to_string(),
          "pointer":"/issue","json_text":0,"value_json":entity.to_string()},
        {"connection":"issues","tool":"search_issues","arguments_json":"{\"query\":\"candidate\"}",
          "pointer":"/coverage/has_more","json_text":0,"value_json":"false"}
      ]}),
      schemas[&key("eligibility_observations")].reference(),
    )
    .unwrap();
  assert_eq!(value["claims"].as_array().unwrap().len(), 2);
  let input = FlowPayload::new(&schemas[&key("eligibility_gate_input")], owner_input(&f, value)).unwrap();
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key == key("eligibility_gate"))
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  assert_eq!(
    gate
      .select_at(&input, Timestamp::from_unix_millis(1012).unwrap())
      .unwrap(),
    key("duplicate")
  );
}

#[test]
fn triage_eligibility_default_policy_consumes_native_issue_detail_and_search_contracts() {
  let (f, entity) = native_issue_fixture();
  let id = entity["id"].as_str().unwrap();
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let mut model = conclusion();
  model["claims"][0]["tool"] = json!("read_issue");
  model["claims"][0]["arguments_json"] = json!(json!({"issue_id":id}).to_string());
  model["claims"][0]["pointer"] = json!("/issue");
  model["claims"][0]["value_json"] = json!(entity.to_string());
  model["claims"][1]["tool"] = json!("search_issues");
  let result = bound.verify_conclusion(model).unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  let result = FlowPayload::new(&schemas[&key("eligibility_observations")], result).unwrap();
  assert_eq!(result.value()["evidence"].as_array().unwrap().len(), 2);
  let input = FlowPayload::new(
    &schemas[&key("eligibility_gate_input")],
    owner_input(&f, result.value().clone()),
  )
  .unwrap();
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key.as_str() == "eligibility_gate")
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  assert_eq!(
    gate
      .select_at(&input, Timestamp::from_unix_millis(1012).unwrap())
      .unwrap()
      .as_str(),
    "duplicate"
  );
}

#[test]
fn triage_eligibility_compiled_project_prompt_supplies_the_evidence_contract_and_a_verified_example() {
  let seed: FactoryRoleTemplate = serde_json::from_slice(
    &std::fs::read(
      std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/factory/presets/triage/project-role-v1.json"),
    )
    .unwrap(),
  )
  .unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  let schema = &schemas[&key("eligibility_observations")];
  let verifier = factory_mcp_evidence_verifier();
  let configuration = FactoryMcpConfiguration::new(
    key("issues"),
    key("v1"),
    FactoryMcpServer::Http {
      url: "https://octacity.example/mcp/issues".into(),
      bearer_token_env_var: None,
      enabled_tools: Some(vec!["read_issue".into(), "search_issues".into()]),
    },
    None,
  )
  .unwrap();
  let (intent, admitted, installed, package, context) = fixture_for_work_mode_with_context(
    fixtures::work(),
    |profile| {
      profile.instructions = seed.profiles[&key("default")].instructions.clone();
      profile.execution.mcp_servers.insert(
        key("issues"),
        FactoryRoleMcpBinding {
          configuration: configuration.reference().clone(),
          integration: None,
        },
      );
    },
    Default::default(),
    factory_role_task_digest,
    false,
    RoleFixtureOptions {
      role_definition: Some(&seed.role),
      result_contract: Some((schema, &verifier)),
      ..Default::default()
    },
  );
  let role = FactoryRoleInvocation::new(package, None, Default::default()).unwrap();
  let configurations = [FactoryCodexMcpConfiguration::try_from(configuration).unwrap()];
  let compiled = compile_codex_flow_task_with_options(
    &intent,
    &admitted,
    &installed.instructions,
    &installed.credentials,
    installed.consumer,
    &installed.usage_policy,
    FactoryCodexFlowCompilationOptions {
      role: Some(&role),
      context: Some(&context),
      mcp_configurations: Some(&configurations),
      ..Default::default()
    },
  )
  .unwrap();
  let prompt = std::str::from_utf8(compiled.document(FactoryProtectedDocumentKind::Prompt).bytes()).unwrap();
  for required in [
    "assessment.duplicate",
    "claims",
    "read_issue",
    "/issue",
    "search_issues",
    "/coverage/has_more",
    "json_text",
    "value_json",
  ] {
    assert!(
      prompt.contains(required),
      "the compiled Project invocation must explain {required}"
    );
  }
  let model_schema: Value =
    serde_json::from_slice(compiled.document(FactoryProtectedDocumentKind::ResultSchema).bytes()).unwrap();
  assert_eq!(model_schema["properties"]["claims"]["maxItems"], 2);
  assert_eq!(
    model_schema["properties"]["assessment"]["properties"]["duplicate"]["type"],
    "boolean"
  );
  assert!(model_schema["properties"].get("verification").is_none());
  let example: Value = serde_json::from_str(
    prompt
      .lines()
      .find_map(|line| line.strip_prefix("Example result: "))
      .expect("the executed seed must include a complete model-facing result example"),
  )
  .unwrap();
  assert!(example.get("evidence").is_none());
  assert!(example.get("verification").is_none());
  let (observed, entity) = native_issue_fixture();
  let capture = observed.capture();
  let bound = capture
    .bind_mcp_connections(&observed.role, &observed.compiled, &observed.configurations)
    .unwrap();
  let result = bound
    .verify_conclusion(example)
    .expect("the prompt example must cite independently specified native Issue observations");
  assert_eq!(
    serde_json::from_str::<Value>(result["claims"][0]["value_json"].as_str().unwrap()).unwrap(),
    entity
  );
  let result = FlowPayload::new(schema, result).unwrap();
  let input = FlowPayload::new(
    &schemas[&key("eligibility_gate_input")],
    owner_input(&observed, result.value().clone()),
  )
  .unwrap();
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key.as_str() == "eligibility_gate")
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  assert_eq!(
    gate
      .select_at(&input, Timestamp::from_unix_millis(1012).unwrap())
      .unwrap()
      .as_str(),
    "duplicate"
  );
}

#[test]
fn triage_eligibility_failed_malformed_and_cancelled_calls_cannot_authorize_rejection() {
  let template = template();
  let schemas = template.data_schemas().unwrap();
  for case in ["failed", "malformed", "cancelled"] {
    let mut f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
    let mut rows = std::str::from_utf8(&f.native.documents[1].bytes)
      .unwrap()
      .lines()
      .map(|line| serde_json::from_str::<Value>(line).unwrap())
      .collect::<Vec<_>>();
    match case {
      "failed" => {
        rows[1]["event"]["item"]["status"] = json!("failed");
        rows[1]["event"]["item"]["error"] = json!("unavailable");
      }
      "malformed" => rows[1]["event"]["item"]["result"]["content"]
        .as_array_mut()
        .unwrap()
        .push(json!({"type":"text","text":false})),
      _ => rows.truncate(1),
    }
    let trace = rows
      .iter()
      .flat_map(|row| {
        let mut bytes = serde_json::to_vec(row).unwrap();
        bytes.push(b'\n');
        bytes
      })
      .collect::<Vec<_>>();
    let mut provenance: Value = serde_json::from_slice(&f.native.documents[2].bytes).unwrap();
    provenance["capture"]["trace_digest"]["value"] = json!(FactoryDigest::content_blake3(&trace));
    provenance["capture"]["record_count"] = json!(rows.len());
    if case == "cancelled" {
      provenance["capture"]["status"] = json!("cancelled");
      provenance["capture"]["terminal_observed"] = json!(false);
      provenance["outcome"] = json!("failed");
    }
    f.native.replace_document_bytes("codex-run-trace", trace);
    f.native.replace_document("codex-run-provenance", provenance);
    let capture = f.capture();
    let bound = capture
      .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
      .unwrap();
    if case == "cancelled" {
      assert!(bound.verify_conclusion(conclusion()).is_err());
      continue;
    }
    let result = bound.verify_conclusion(conclusion()).unwrap();
    assert_eq!(result["verification"]["status"], "needs_review");
    let payload = FlowPayload::new(&schemas[&key("eligibility_gate_input")], owner_input(&f, result)).unwrap();
    assert_eq!(
      reviewed_gate(&template)
        .select_at(&payload, Timestamp::from_unix_millis(1012).unwrap())
        .unwrap()
        .as_str(),
      "review"
    );
  }
}

#[test]
fn triage_eligibility_committed_results_prepare_the_gate_and_only_the_declared_successor() {
  // The capture verifier is tested above; this owner fixture exercises retained
  // records, metadata-only provenance projections and actual interpreter progress.
  for (decision, fit, uncertainty, duplicate, verified_search) in [
    ("duplicate", "fits", "clear", true, true),
    ("out_of_scope", "out_of_scope", "clear", false, true),
    ("needs_input", "fits", "needs_input", false, true),
    ("review", "inconclusive", "clear", false, true),
    ("review", "inconclusive", "clear", false, false),
    ("eligible", "fits", "clear", false, true),
  ] {
    let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
    let capture = f.capture();
    let bound = capture
      .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
      .unwrap();
    let mut model = conclusion();
    model["assessment"]["fit"] = json!(fit);
    model["assessment"]["uncertainty"] = json!(uncertainty);
    if !duplicate {
      model["assessment"]["duplicate"] = json!(false);
    }
    if !verified_search {
      model["claims"].as_array_mut().unwrap().truncate(1);
    }
    let value = bound.verify_conclusion(model).unwrap();
    let mut template = template();
    let policy = reviewed_gate(&template);
    template
      .nodes
      .iter_mut()
      .find(|node| node.key.as_str() == "eligibility_gate")
      .unwrap()
      .gate = Some(policy);
    let work = fixtures::work();
    let profiles = template
      .nodes
      .iter()
      .filter_map(|node| node.build_profile.as_ref())
      .map(|name| {
        let mut build = fixtures::binding(work.subject().project_id());
        build.result_outcome = key("observed");
        build.result_output = key("codex-run-result");
        if name.as_str() == "eligibility" {
          build.result_tool = Some(factory_mcp_evidence_verifier());
        }
        (name.clone(), build)
      })
      .collect();
    let published = template
      .instantiate(FlowDefinitionId::generate(), FlowDefinitionVersion::INITIAL, &profiles)
      .unwrap();
    let definition = published.definition;
    let run = FactoryRun::admitted(FactoryRunId::generate(), &work);
    let flow = FlowRun::root(&run, definition.reference()).unwrap();
    let cycle = WorkflowCycle::initial(&flow).unwrap();
    let admitted = AdmittedFlow::new(
      PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition.clone()]).unwrap(),
      FlowAdmissionLimits::new(
        1,
        4,
        1,
        7,
        1,
        template.execution.budget(),
        FactoryPermissionSet::deny_all(),
      )
      .unwrap(),
      flow,
      cycle,
      FactoryWipLimits::new(1, 1).unwrap(),
    )
    .unwrap()
    .with_data_schemas(published.schemas)
    .unwrap();
    let at = |value| Timestamp::from_unix_millis(value).unwrap();
    let ownership = FactoryClaimOwnership::new(
      key("worker"),
      FactoryClaim::new(
        FactoryClaimFence::new(FactoryDigest::from_bytes([72; 32])),
        at(1000),
        at(2000),
      )
      .unwrap(),
    );
    let mut attempts = vec![];
    let mut completions = vec![];
    let mut records = vec![];
    let mut inputs = vec![];
    for (index, name) in ["eligibility", "eligibility_gate"].into_iter().enumerate() {
      let history = FlowRuntimeHistory {
        stops: &[],
        flow_runs: std::slice::from_ref(admitted.root_run()),
        cycles: std::slice::from_ref(admitted.initial_cycle()),
        attempts: &attempts,
        completions: &completions,
      };
      let node = definition.node(&key(name)).unwrap();
      let mut input = FlowNodeInput::prepare(FlowInputPreparation {
        work: &work,
        admitted: &admitted,
        flow: admitted.root_run(),
        cycle: admitted.initial_cycle(),
        node: node.key().clone(),
        schema: admitted.data_schema(node.input_schema().unwrap()).unwrap(),
        history,
        records: &records,
        inputs: &inputs,
        incoming: None,
      })
      .unwrap();
      if index == 0 {
        let subject = FactoryTaskSubject::Exact(work.subject().repository().unwrap().clone());
        // The supplied template explicitly requires the admitted Work task.
        // A hand-made Project document cannot replace that frozen Context binding.
        let artifact = work.artifacts().task().clone();
        let entry = ContextManifestEntry::new(
          ContextSourceKind::Task,
          key("task"),
          subject.clone(),
          FactoryContextReference::Artifact(artifact.clone()),
          artifact.content_digest(),
          artifact.encoded_size(),
          FactorySafeText::new("Admitted task").unwrap(),
          FactoryDigest::from_bytes([73; 32]),
        )
        .unwrap();
        input = input
          .with_context(
            ContextManifest::new(
              ContextManifestId::generate(),
              subject,
              FactoryDigest::from_bytes([74; 32]),
              vec![entry],
            )
            .unwrap(),
            vec![],
          )
          .unwrap();
      }
      let attempt = NodeAttempt::new(
        admitted.root_run(),
        admitted.initial_cycle(),
        &definition,
        NodeAttemptInput {
          id: NodeAttemptId::generate(),
          node_key: node.key().clone(),
          node_kind: node.kind(),
          number: NodeAttemptNumber::new((index + 1) as u64).unwrap(),
          input_digest: input.digest().unwrap(),
          budget: node.budget(),
          started_at: at(1010 + index as i64 * 3),
          deadline: at(1100),
          execution: node.build().map_or(NodeExecutionIdentity::BuiltIn, |build| {
            NodeExecutionIdentity::External(build.tool.clone())
          }),
          ownership: ownership.clone(),
        },
      )
      .unwrap();
      let record = if index == 0 {
        let output = admitted
          .data_schema(node.outcome(&key("observed")).unwrap().schema())
          .unwrap();
        let intent =
          FlowBuildIntent::new(input.clone(), &admitted, attempt.clone(), BudgetUsage::default(), 1).unwrap();
        let identity = &f.native.documents[0].identity;
        FlowNodeRecord::new(
          &input,
          &attempt,
          &definition,
          FlowRecordObservation {
            outcome: key("observed"),
            payload: FlowPayload::new(output, value.clone()).unwrap(),
            producer: attempt.execution().clone(),
            observed_at: at(1011),
          },
        )
        .unwrap()
        .with_build_provenance(
          FlowBuildProvenance::new(
            intent.profile().clone(),
            vec![FlowVerifiedBuildOutput {
              name: key("codex-run-result"),
              output_kind: EvidenceOutputKind::Report,
              schema: output.reference().clone(),
              artifact: FactoryArtifactReference::new(
                identity.artifact_id,
                FactoryDigest::from_bytes(identity.digest.as_bytes()),
                identity.size_bytes,
              )
              .unwrap(),
              producer: EvidenceProducer::new(
                identity.build_id,
                identity.attempt_id,
                identity.job_id,
                factory_mcp_evidence_verifier(),
                intent.profile().plugin.clone(),
              ),
              verified_at: at(1011),
              fresh_until: at(1020),
              data: Some(FlowVerifiedBuildData::new(output.clone(), value.clone()).unwrap()),
            }],
          )
          .unwrap(),
          &admitted,
        )
        .unwrap()
      } else {
        assert_eq!(input.payload().value()["conclusion"], value);
        assert_eq!(
          input.payload().value()["producer"]["tool"],
          json!(factory_mcp_evidence_verifier())
        );
        assert_eq!(
          input.sources().len(),
          1,
          "all three views retain one exact predecessor record"
        );
        let gate = FlowGateProgram::from_node(node).unwrap();
        let selected = gate.select_at(input.payload(), at(1014)).unwrap();
        let schema = admitted.data_schema(node.outcome(&selected).unwrap().schema()).unwrap();
        gate.record(&input, &attempt, &definition, schema, at(1014)).unwrap()
      };
      completions.push(
        record
          .completion(
            &attempt,
            &definition,
            ownership.clone(),
            BudgetUsage::default(),
            at(1012 + index as i64 * 3),
          )
          .unwrap(),
      );
      inputs.push(input);
      attempts.push(attempt);
      records.push(record);
    }
    let history = FlowRuntimeHistory {
      stops: &[],
      flow_runs: std::slice::from_ref(admitted.root_run()),
      cycles: std::slice::from_ref(admitted.initial_cycle()),
      attempts: &attempts,
      completions: &completions,
    };
    let validated = admitted.validated().unwrap();
    let progress = FlowInterpreter::new(&validated)
      .progress(admitted.root_run(), admitted.initial_cycle(), history)
      .unwrap();
    let record = records.last().unwrap();
    if decision == "review" {
      assert_eq!(record.outcome().as_str(), "review");
    }
    let accepted = record.payload().value();
    assert!(accepted.get("reason").is_none());
    assert_eq!(accepted["conclusion"], assessment()["reason"]);
    if decision == "eligible" {
      assert!(accepted.get("duplicate_coverage").is_none());
    } else {
      assert_eq!(
        accepted["duplicate_coverage"],
        if verified_search { "complete" } else { "unknown" },
        "search coverage for {decision}"
      );
    }
    assert_eq!(
      FlowNodeRecord::restore(
        &serde_json::to_vec(record).unwrap(),
        inputs.last().unwrap(),
        attempts.last().unwrap(),
        &admitted,
        admitted.data_schema(record.payload().schema()).unwrap(),
        completions.last().unwrap(),
      )
      .unwrap(),
      *record,
    );
    assert_eq!(accepted["decision"], decision);
    assert_eq!(accepted["accepted"], decision == "eligible");
    assert!(accepted.get("claims").is_none());
    assert!(accepted.get("verification").is_none());
    if decision == "eligible" {
      assert_eq!(progress, FlowProgress::Node(key("classification")));
      let analyst = FlowNodeInput::prepare(FlowInputPreparation {
        work: &work,
        admitted: &admitted,
        flow: admitted.root_run(),
        cycle: admitted.initial_cycle(),
        node: key("classification"),
        schema: admitted
          .data_schema(definition.node(&key("classification")).unwrap().input_schema().unwrap())
          .unwrap(),
        history,
        records: &records,
        inputs: &inputs,
        incoming: None,
      })
      .unwrap();
      assert_eq!(
        analyst.payload().value()["eligibility"],
        json!({"accepted":true,"decision":"eligible",
        "reason":"Same documented symptom and affected component.","evidence":value["evidence"]})
      );
      assert!(analyst.payload().value()["eligibility"].get("lookup").is_none());
      assert_eq!(analyst.payload().value()["task"], json!(work.artifacts().task()));
      assert_eq!(
        analyst.payload().value()["completion"],
        json!(work.artifacts().acceptance())
      );
      assert!(analyst.context().is_none());
    } else {
      assert!(
        matches!(progress, FlowProgress::Terminal { .. }),
        "{decision} cannot dispatch the analyst"
      );
    }
  }
}

#[test]
fn reviewed_eligibility_publishes_lookup_scope_but_analyst_receives_only_selected_decision_fields() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let verified = bound.verify_conclusion(conclusion()).unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  let gate = template
    .nodes
    .iter()
    .find(|n| n.key.as_str() == "eligibility_gate")
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  let wire = serde_json::to_value(gate).unwrap();
  let mapping: octacity_server_factory::FlowDataMapping =
    serde_json::from_value(wire["outputs"]["classify"].clone()).unwrap();
  let accepted = mapping
    .project_value(
      &owner_input(&f, verified.clone()),
      &schemas[&key("eligibility_accepted")],
    )
    .unwrap();
  assert_eq!(accepted.value()["lookup"]["coverage"], "unknown");
  assert_eq!(
    accepted.value()["lookup"]["observations"],
    verified["verification"]["observations"]
  );
  assert!(accepted.value().get("claims").is_none());
  assert!(accepted.value().get("reason").is_none(), "handoff keeps one conclusion");
  assert!(
    accepted.value().get("duplicate_coverage").is_none(),
    "handoff carries lookup evidence"
  );
  let analyst = template
    .nodes
    .iter()
    .find(|n| n.key.as_str() == "classification")
    .unwrap();
  let binding = serde_json::to_value(&analyst.input_binding).unwrap();
  let selected: octacity_server_factory::FlowDataMapping =
    serde_json::from_value(json!({"value": binding["mapping"]["value"]["fields"]["eligibility"]})).unwrap();
  let payload = selected
    .project_value(
      &json!({"eligibility":accepted.value()}),
      &schemas[&key("eligibility_handoff")],
    )
    .unwrap();
  assert_eq!(
    payload.value(),
    &json!({"accepted":true,"decision":"eligible","reason":assessment()["reason"],"evidence":verified["evidence"]})
  );
}

#[test]
fn triage_eligibility_distinguishes_no_duplicate_check_from_unknown_coverage() {
  let f = fixture(r#"{"candidate":{"id":"ISSUE-42","version":3},"coverage":{"has_more":false}}"#);
  let capture = f.capture();
  let bound = capture
    .bind_mcp_connections(&f.role, &f.compiled, &f.configurations)
    .unwrap();
  let mut retained = bound.verify_conclusion(conclusion()).unwrap();
  let template = template();
  let schemas = template.data_schemas().unwrap();
  let wire = serde_json::to_value(reviewed_gate(&template)).unwrap();
  let mapping: octacity_server_factory::FlowDataMapping =
    serde_json::from_value(wire["precondition_failure_output"].clone()).unwrap();
  let project = |retained| {
    mapping
      .project_value(&owner_input(&f, retained), &schemas[&key("eligibility_accepted")])
      .unwrap()
  };
  assert_eq!(project(retained.clone()).value()["duplicate_coverage"], "unknown");
  retained["verification"]["observations"] = json!([]);
  retained["verification"]["status"] = json!("needs_review");
  retained["evidence"] = json!([]);
  retained["claims"] = json!([]);
  assert_eq!(project(retained).value()["duplicate_coverage"], "not_checked");
}
