use octacity_delivery_protocol::decode_request;

#[test]
fn public_review_metadata_requires_a_meaningful_title_and_allows_multiline_summary() {
  let mut request: serde_json::Value = serde_json::from_slice(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  request["command"]["payload"]["review"]["summary"] = serde_json::json!("First paragraph\n\tSecond paragraph");
  assert!(decode_request(&serde_json::to_vec(&request).unwrap()).is_ok());
  request["command"]["payload"]["review"]["title"] = serde_json::json!(" \u{00a0} ");
  assert!(decode_request(&serde_json::to_vec(&request).unwrap()).is_err());
}

#[test]
fn delivery_requires_its_write_credential_class_and_rejects_read_only_callers() {
  let bytes = include_bytes!("../fixtures/publish-v1.json");
  assert!(
    decode_request(bytes).is_ok(),
    "the canonical publication contract must be supported"
  );
  for class in ["vcs_read", "repository_job", "work_reporter"] {
    let mut request: serde_json::Value = serde_json::from_slice(bytes).unwrap();
    request["command"]["payload"]["repository"]["credential"]["class"] = serde_json::json!(class);
    assert!(
      decode_request(&serde_json::to_vec(&request).unwrap()).is_err(),
      "{class} cannot authorize publication"
    );
  }
}

#[test]
fn delivery_observation_must_match_the_exact_accepted_scope_and_remote_head() {
  use octacity_delivery_protocol::decode_response;
  let request = decode_request(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  let original: serde_json::Value = serde_json::from_slice(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  let intent = &original["command"]["payload"];
  let response = serde_json::json!({
    "protocol_version":1,"request_id":"request-1","outcome":{"status":"observed","payload":{
      "delivery_id":intent["delivery_id"],"repository_id":"repository-1",
      "base_revision":intent["base_revision"],"candidate_revision":intent["candidate_revision"],
      "changeset_digest":intent["changeset_digest"],"decision_digest":intent["decision_digest"],
      "configuration_digest":intent["configuration_digest"],
      "target":intent["target"],"branch_reference":"refs/heads/review/accepted-candidate",
      "remote_head":intent["candidate_revision"],
      "review":{"identity":"review-23","state":"open","head":intent["candidate_revision"],"base":intent["base_revision"]}
    }}
  });
  assert!(decode_response(&serde_json::to_vec(&response).unwrap(), &request).is_ok());
  let mut repair = response.clone();
  repair["outcome"]["status"] = serde_json::json!("repair_required");
  let octacity_delivery_protocol::Command::Publish(intent) = request.command.clone() else {
    unreachable!()
  };
  let observation = octacity_delivery_protocol::Request {
    command: octacity_delivery_protocol::Command::Observe(intent),
    ..request.clone()
  };
  assert!(decode_response(&serde_json::to_vec(&repair).unwrap(), &observation).is_ok());
  assert!(
    decode_response(&serde_json::to_vec(&repair).unwrap(), &request).is_err(),
    "repair is not publication success"
  );
  repair["outcome"]["payload"]["review"]["state"] = serde_json::json!("closed");
  assert!(decode_response(&serde_json::to_vec(&repair).unwrap(), &observation).is_err());

  for (pointer, value) in [
    ("/request_id", serde_json::json!("foreign-request")),
    ("/outcome/payload/delivery_id", serde_json::json!("e".repeat(64))),
    ("/outcome/payload/remote_head", serde_json::json!("3".repeat(40))),
    ("/outcome/payload/decision_digest", serde_json::json!("f".repeat(64))),
    (
      "/outcome/payload/configuration_digest",
      serde_json::json!("f".repeat(64)),
    ),
    ("/outcome/payload/review/head", serde_json::json!("4".repeat(40))),
  ] {
    let mut replaced = response.clone();
    *replaced.pointer_mut(pointer).unwrap() = value;
    assert!(
      decode_response(&serde_json::to_vec(&replaced).unwrap(), &request).is_err(),
      "substitution at {pointer} cannot claim delivery"
    );
  }
}

#[test]
fn a_pre_write_timeout_cannot_describe_a_pull_request_write() {
  use octacity_delivery_protocol::decode_response;

  let request = decode_request(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  for (phase, allowed) in [
    ("create_pull_request", false),
    ("update_pull_request", false),
    ("read_pull_request", true),
    ("push_branch", true),
  ] {
    let reply = serde_json::json!({
      "protocol_version": 1, "request_id": "request-1",
      "outcome": {"status": "failure", "payload": {"class": {"before_write_timeout": phase}}}
    });
    let wire = serde_json::to_vec(&reply).unwrap();
    assert_eq!(decode_response(&wire, &request).is_ok(), allowed, "{phase}");
  }
}

#[test]
fn a_write_acknowledgment_is_correlated_and_cannot_answer_an_observe_request() {
  use octacity_delivery_protocol::{Command, Request, decode_response};

  let request = decode_request(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  let Command::Publish(intent) = &request.command else {
    unreachable!()
  };
  let mut response = serde_json::json!({
    "protocol_version": request.protocol_version,
    "request_id": request.request_id,
    "outcome": {"status":"write_accepted", "payload": {
      "delivery_id": intent.delivery_id, "review_identity": "23"
    }}
  });
  let decode =
    |response: &serde_json::Value, request: &Request| decode_response(&serde_json::to_vec(response).unwrap(), request);
  assert!(decode(&response, &request).is_ok());
  let observe = Request {
    command: Command::Observe(intent.clone()),
    ..request.clone()
  };
  assert!(decode(&response, &observe).is_err());
  response["outcome"]["payload"]["delivery_id"] = serde_json::json!("e".repeat(64));
  assert!(decode(&response, &request).is_err());
  response["outcome"]["payload"]["delivery_id"] = serde_json::json!(intent.delivery_id);
  response["outcome"]["payload"]["review_identity"] = serde_json::json!("https://unrelated.invalid/pull/23");
  assert!(decode(&response, &request).is_err());
}

#[test]
fn a_write_adapter_must_advertise_observe_before_retry_and_the_delivery_credential_class() {
  use octacity_delivery_protocol::AdapterManifest;
  let value = serde_json::json!({
    "adapter_id":"provider-plugin", "executable_sha256":"a".repeat(64),
    "protocol":{"min":1,"max":1},
    "capabilities":{"observe":true,"publish":true,"cancel":true,
      "idempotency":"observe_before_retry","credential_class":"delivery_write","configuration_digest":"e".repeat(64)}
  });
  let selected: AdapterManifest = serde_json::from_value(value.clone()).unwrap();
  selected.validate().unwrap();
  let mut unsafe_choice = value.clone();
  unsafe_choice["capabilities"]["observe"] = serde_json::json!(false);
  let selected: AdapterManifest = serde_json::from_value(unsafe_choice).unwrap();
  assert!(
    selected.validate().is_err(),
    "publication without observation cannot be safely replayed"
  );
  let mut read_only = value;
  read_only["capabilities"]["credential_class"] = serde_json::json!("vcs_read");
  assert!(serde_json::from_value::<AdapterManifest>(read_only).is_err());
}

#[test]
fn network_ceilings_admit_only_bounded_unique_exact_hosts() {
  let original: serde_json::Value = serde_json::from_slice(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  for hosts in [
    serde_json::json!([]),
    serde_json::json!(["forge.invalid", "forge.invalid"]),
    serde_json::json!(["forge.invalid", "*"]),
    serde_json::json!(["https://forge.invalid"]),
    serde_json::json!(["forge.invalid:443"]),
  ] {
    let mut request = original.clone();
    request["command"]["payload"]["network_hosts"] = hosts;
    assert!(
      decode_request(&serde_json::to_vec(&request).unwrap()).is_err(),
      "invalid network ceilings cannot be admitted"
    );
  }
}

#[test]
fn production_publication_does_not_accept_merge_or_auto_merge() {
  let mut request: serde_json::Value = serde_json::from_slice(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  request["command"]["payload"]["target"]["base_reference"] = serde_json::json!("refs/heads/production");
  assert!(decode_request(&serde_json::to_vec(&request).unwrap()).is_ok());

  let mut merge = request.clone();
  merge["command"]["operation"] = serde_json::json!("merge");
  assert!(decode_request(&serde_json::to_vec(&merge).unwrap()).is_err());

  request["command"]["payload"]["review"]["auto_merge"] = serde_json::json!(true);
  assert!(decode_request(&serde_json::to_vec(&request).unwrap()).is_err());
}

#[test]
fn the_review_branch_update_has_its_own_version_and_requires_an_expected_head() {
  let bytes = include_bytes!("../fixtures/update-review-branch-v2.json");
  assert!(
    decode_request(bytes).is_ok(),
    "trusted review branch update must be supported"
  );
  let original: serde_json::Value = serde_json::from_slice(bytes).unwrap();
  for (path, value) in [
    ("/protocol_version", serde_json::json!(1)),
    ("/command/payload/expected_head", serde_json::json!("")),
    (
      "/command/payload/expected_head",
      original["command"]["payload"]["candidate_revision"].clone(),
    ),
    (
      "/command/payload/target/candidate_reference",
      original["command"]["payload"]["target"]["base_reference"].clone(),
    ),
    (
      "/command/payload/repository/credential/class",
      serde_json::json!("review_reader"),
    ),
  ] {
    let mut invalid = original.clone();
    *invalid.pointer_mut(path).unwrap() = value;
    assert!(
      decode_request(&serde_json::to_vec(&invalid).unwrap()).is_err(),
      "{path}"
    );
  }

  let mut legacy: serde_json::Value = serde_json::from_slice(include_bytes!("../fixtures/publish-v1.json")).unwrap();
  legacy["protocol_version"] = serde_json::json!(2);
  assert!(decode_request(&serde_json::to_vec(&legacy).unwrap()).is_err());
}

#[test]
fn the_update_receipt_correlates_to_the_exact_original_pr_and_commit() {
  let bytes = include_bytes!("../fixtures/update-review-branch-v2.json");
  let request = decode_request(bytes).unwrap();
  let original: serde_json::Value = serde_json::from_slice(bytes).unwrap();
  let intent = &original["command"]["payload"];
  let receipt = serde_json::json!({
    "protocol_version":2, "request_id":"request-1", "outcome":{"status":"review_branch_updated","payload":{
      "delivery_id":intent["delivery_id"], "publication_id":intent["publication_id"],
      "repository_id":intent["repository"]["repository_id"], "native_repository_id":intent["native_repository_id"],
      "review_identity":intent["review_identity"], "target":intent["target"], "previous_head":intent["expected_head"],
      "remote_head":intent["candidate_revision"], "decision_digest":intent["decision_digest"],
      "verification_digest":intent["verification_digest"], "manifest_digest":intent["manifest"]["sha256"],
      "configuration_digest":intent["configuration_digest"]
    }}
  });
  let decode = |value: &serde_json::Value| {
    octacity_delivery_protocol::decode_response(&serde_json::to_vec(value).unwrap(), &request)
  };
  assert!(decode(&receipt).is_ok());
  for key in [
    "publication_id",
    "native_repository_id",
    "review_identity",
    "previous_head",
    "remote_head",
    "verification_digest",
  ] {
    let mut unmatched = receipt.clone();
    unmatched["outcome"]["payload"][key] = serde_json::json!("unmatched");
    assert!(decode(&unmatched).is_err(), "{key}");
  }
}

#[test]
fn summary_replies_require_a_qualified_status_on_v3_and_keep_v2_compatibility() {
  use octacity_delivery_protocol::{
    Command, Outcome, Response, ReviewBranchObservation, ReviewBranchReconciliation, ReviewBranchUpdateReceipt,
    ReviewState, ReviewSummaryStatus,
  };
  let mut request =
    octacity_delivery_protocol::decode_request(include_bytes!("../fixtures/update-review-branch-v2.json")).unwrap();
  let Command::UpdateReviewBranch(update) = request.command else {
    panic!("conditional append fixture")
  };
  let update = ReviewBranchReconciliation {
    update,
    summary: "Protected checks passed".into(),
  };
  let mut observation = ReviewBranchObservation {
    receipt: ReviewBranchUpdateReceipt::acknowledged(&update.update),
    state: ReviewState::Open,
    summary_confirmed: false,
    summary_status: None,
  };
  let response = |request: &octacity_delivery_protocol::Request, observation: ReviewBranchObservation| Response {
    protocol_version: request.protocol_version,
    request_id: request.request_id.clone(),
    outcome: Outcome::ReviewBranchObserved(Box::new(observation)),
  };
  request.command = Command::ObserveReviewBranchUpdate(update.clone());
  assert!(response(&request, observation.clone()).validate_for(&request).is_ok());

  request.protocol_version = 3;
  for command in [
    Command::ObserveReviewBranchSummary(update.clone()),
    Command::ReconcileReviewBranchSummary(update),
  ] {
    request.command = command;
    assert!(response(&request, observation.clone()).validate_for(&request).is_err());
    let mut qualified = observation.clone();
    qualified.summary_status = Some(ReviewSummaryStatus::Missing);
    assert!(response(&request, qualified).validate_for(&request).is_ok());
  }
  observation.summary_confirmed = true;
  observation.summary_status = Some(ReviewSummaryStatus::Missing);
  assert!(response(&request, observation).validate_for(&request).is_err());
}
