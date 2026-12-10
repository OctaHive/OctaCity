//! Contract coverage for head-scoped review and check evidence.
use super::*;

fn feedback_request(installation: &Installation, operation: &str, cursor: Option<&str>) -> Request {
  let mut wire = serde_json::to_value(check_request(installation)).unwrap();
  wire["message"]["protocol_version"] = json!(2);
  wire["message"]["command"]["operation"] = json!(operation);
  wire["message"]["command"]["payload"]["cursor"] = json!(cursor);
  decode_request(&serde_json::to_vec(&wire).unwrap()).expect("head-scoped review protocol request")
}

fn current_pull() -> Value {
  let mut pull = native_review();
  pull["head"]["repo"] = json!({"id": 1234});
  pull
}

fn submitted_review(forge: &Forge, id: u64, actor: Value) -> Value {
  json!({"id": id, "state": "CHANGES_REQUESTED", "commit_id": "a".repeat(40),
    "submitted_at": "2026-10-16T08:30:00Z", "user": actor,
    "pull_request_url": format!("{}repos/owner/tickets/pulls/23", forge.endpoint),
    "body": "Validate input before persisting it.\nCover the missing-value case."})
}

fn review_comment(forge: &Forge, id: u64, reviewer: u64) -> Value {
  json!({"id":id,"pull_request_review_id":41,"user":{"id":reviewer,"type":"User"},
    "commit_id":"a".repeat(40),"original_commit_id":"a".repeat(40),
    "pull_request_url":format!("{}repos/owner/tickets/pulls/23",forge.endpoint),
    "path":"src/main.rs","line":22,"side":"RIGHT","body":"Handle the missing value.","diff_hunk":"PRIVATE-DIFF"})
}

#[tokio::test]
async fn review_feedback_reads_inline_findings_without_a_summary_and_validates_their_scope() {
  for case in ["scoped", "wrong_review", "continued"] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut review = submitted_review(&forge, 41, json!({"id":7,"login":"human-reviewer","type":"User"}));
    review["body"] = Value::Null;
    let mut inline = review_comment(&forge, 50, 7);
    inline["pull_request_url"] = json!(format!("{}repos/OWNER/Tickets/pulls/23", forge.endpoint));
    if case == "wrong_review" {
      inline["pull_request_review_id"] = json!(42);
    }
    let mut reply = review_comment(&forge, 51, 8);
    reply["in_reply_to_id"] = json!(50);
    reply["body"] = json!("UNRELATED-REPLY");
    let mut last = review_comment(&forge, 52, 7);
    last["line"] = json!(40);
    last["side"] = json!("LEFT");
    last["body"] = json!("Retain the fallback.");
    let mut stale = review_comment(&forge, 53, 7);
    stale["original_commit_id"] = json!("b".repeat(40));
    stale["body"] = json!("STALE-COMMENT");
    let mut no_author = review_comment(&forge, 54, 7);
    no_author["user"] = Value::Null;
    no_author["body"] = json!("UNATTRIBUTED-COMMENT");
    let mut different_author = review_comment(&forge, 55, 8);
    different_author["body"] = json!("OTHER-AUTHOR");
    let mut comments = Reply::json(json!([inline, reply, last, stale, no_author, different_author]));
    if case == "continued" {
      comments.headers.push((
        "link".into(),
        format!(
          "<{}repositories/1234/pulls/23/reviews/41/comments?per_page=100&page=2>; rel=\"next last\"",
          forge.endpoint
        ),
      ));
    }
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      Reply::json(json!([review])),
      Reply::json(json!({"permission":"write","user":{"id":7,"type":"User"}})),
      comments,
      Reply::json(current_pull()),
    ]);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "reviews", None),
        CancellationToken::new(),
      )
      .await;
    if case == "wrong_review" {
      failure(response, FailureClass::Conflict);
      continue;
    }
    if case == "continued" {
      failure(response, FailureClass::ProtocolFault);
      assert_eq!(forge.requests.lock().await.len(), 5);
      continue;
    }
    let wire = serde_json::to_value(response).unwrap();
    assert_eq!(wire["message"]["outcome"]["status"], "reviews", "{wire}");
    let review = &wire["message"]["outcome"]["payload"]["items"][0];
    assert!(review["body"].is_null());
    assert_eq!(
      review["findings"],
      json!([
        {"id":"50","path":"src/main.rs","line":22,"side":"right","body":"Handle the missing value."},
        {"id":"52","path":"src/main.rs","line":40,"side":"left","body":"Retain the fallback."}
      ])
    );
    assert!(!wire.to_string().contains("PRIVATE-DIFF"));
    assert!(!wire.to_string().contains("UNRELATED-REPLY"));
    assert!(!wire.to_string().contains("STALE-COMMENT"));
    assert!(!wire.to_string().contains("UNATTRIBUTED-COMMENT"));
    assert!(!wire.to_string().contains("OTHER-AUTHOR"));
  }
}

#[tokio::test]
async fn review_feedback_preserves_other_decisions_when_a_review_has_a_null_user() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let mut approved = submitted_review(&forge, 42, json!({"id":7,"login":"human-reviewer","type":"User"}));
  approved["state"] = json!("APPROVED");
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    Reply::json(json!([submitted_review(&forge, 41, Value::Null), approved])),
    Reply::json(json!({"permission":"write","user":{"id":7,"type":"User"}})),
    Reply::json(current_pull()),
  ]);
  let response = installation
    .provider()
    .execute(
      &feedback_request(&installation, "reviews", None),
      CancellationToken::new(),
    )
    .await;
  let wire = serde_json::to_value(response).unwrap();
  assert_eq!(wire["message"]["outcome"]["status"], "reviews", "{wire}");
  let page = &wire["message"]["outcome"]["payload"];
  let items = page["items"].as_array().unwrap();
  assert_eq!(items.len(), 1);
  assert_eq!(items[0]["id"], "42");
  assert_eq!(items[0]["state"], "approved");
  assert!(page["next_cursor"].is_null());
  assert_eq!(forge.requests.lock().await.len(), 5);
}

#[tokio::test]
async fn review_feedback_refuses_incomplete_authors_of_inline_findings() {
  for field in ["user", "type", "id"] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut review = submitted_review(&forge, 41, json!({"id":7,"login":"human-reviewer","type":"User"}));
    review["body"] = Value::Null;
    let mut comment = review_comment(&forge, 50, 7);
    let record = if field == "user" {
      &mut comment
    } else {
      &mut comment["user"]
    };
    record.as_object_mut().unwrap().remove(field).unwrap();
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      Reply::json(json!([review])),
      Reply::json(json!({"permission":"write","user":{"id":7,"type":"User"}})),
      Reply::json(json!([comment])),
      Reply::json(current_pull()),
    ]);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "reviews", None),
        CancellationToken::new(),
      )
      .await;
    failure(response, FailureClass::ProtocolFault);
  }
}

#[tokio::test]
async fn review_feedback_requires_a_submitted_human_with_current_repository_permission() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    Reply::json(json!([
      submitted_review(&forge, 41, json!({"id": 7, "login": "human-reviewer", "type": "User"})),
      submitted_review(&forge, 42, json!({"id": 8, "login": "automation[bot]", "type": "Bot"}))
    ])),
    Reply::json(json!({"permission": "write", "user": {"id": 7, "type": "User"}})),
    Reply::json(json!([])),
    Reply::json(current_pull()),
  ]);
  let request = feedback_request(&installation, "reviews", None);
  let response = exchange_reader(installation.root.path(), &request).await;
  let response = serde_json::to_value(response).unwrap();
  let page = &response["message"]["outcome"]["payload"];
  assert_eq!(response["message"]["outcome"]["status"], "reviews", "{response}");
  assert_eq!(page["head"], "a".repeat(40));
  assert_eq!(page["subject"]["resource_id"], "1234");
  assert_eq!(page["subject"]["item_id"], "23");
  assert_eq!(
    page["items"],
    json!([{
      "id":"41", "reviewer_id":"7", "permission":"write", "state":"changes_requested",
      "submitted_at_micros":1792139400000000_u64, "body":"Validate input before persisting it.\nCover the missing-value case.", "findings":[]
    }])
  );
  assert!(page["next_cursor"].is_null());
  let requests = forge.requests.lock().await;
  assert_eq!(requests.len(), 6);
  assert!(requests[2].starts_with("GET /api/v3/repos/owner/tickets/pulls/23/reviews?per_page=2&page=1 HTTP/"));
  assert!(requests[3].starts_with("GET /api/v3/repos/owner/tickets/collaborators/human-reviewer/permission HTTP/"));
}

#[tokio::test]
async fn review_feedback_rejects_malformed_unbound_and_stale_observations() {
  for case in [
    "wrong_pr",
    "old_commit",
    "head_moved",
    "missing_timestamp",
    "missing_actor_type",
    "permission_unavailable",
    "wrong_reviewer",
    "revoked",
  ] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut review = submitted_review(&forge, 41, json!({"id":7,"login":"human-reviewer","type":"User"}));
    let mut current = current_pull();
    match case {
      "wrong_pr" => review["pull_request_url"] = json!(format!("{}repos/owner/tickets/pulls/24", forge.endpoint)),
      "old_commit" => review["commit_id"] = json!("b".repeat(40)),
      "head_moved" => current["head"]["sha"] = json!("b".repeat(40)),
      "missing_timestamp" => review["submitted_at"] = Value::Null,
      "missing_actor_type" => review["user"]["type"] = Value::Null,
      _ => {}
    }
    let mut replies = forge.replies.lock().await;
    replies.extend([Reply::json(current_pull()), Reply::json(json!([review]))]);
    if matches!(case, "head_moved" | "wrong_reviewer" | "revoked") {
      let id = if case == "wrong_reviewer" { 9 } else { 7 };
      let permission = if case == "revoked" { "none" } else { "write" };
      replies.push_back(Reply::json(
        json!({"permission":permission,"user":{"id":id,"type":"User"}}),
      ));
    }
    if case == "permission_unavailable" {
      let mut response = Reply::json(json!({"message":"PRIVATE-UNAVAILABLE-PROVIDER-DETAIL"}));
      response.status = 403;
      replies.push_back(response);
    }
    if case == "head_moved" {
      replies.push_back(Reply::json(json!([])));
    }
    replies.push_back(Reply::json(current));
    drop(replies);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "reviews", None),
        CancellationToken::new(),
      )
      .await;
    match case {
      "old_commit" | "revoked" => {
        let response = serde_json::to_value(response).unwrap();
        assert_eq!(
          response["message"]["outcome"]["status"], "reviews",
          "{case}: {response}"
        );
        assert_eq!(response["message"]["outcome"]["payload"]["items"], json!([]), "{case}");
      }
      "missing_timestamp" | "missing_actor_type" => failure(response, FailureClass::ProtocolFault),
      "permission_unavailable" => failure(response, FailureClass::Permanent),
      _ => failure(response, FailureClass::Conflict),
    }
  }
}

#[tokio::test]
async fn review_feedback_preserves_continuation_across_filtered_pages() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let mut comment = submitted_review(&forge, 41, json!({"id":7,"login":"human-reviewer","type":"User"}));
  comment["state"] = json!("COMMENTED");
  let mut pending = comment.clone();
  pending["id"] = json!(42);
  pending["state"] = json!("PENDING");
  pending["submitted_at"] = Value::Null;
  let mut page = Reply::json(json!([comment, pending]));
  page.headers.push((
    "link".into(),
    format!(
      "<{}repositories/1234/pulls/23/reviews?per_page=2&page=2>; rel=\"next\"",
      forge.endpoint
    ),
  ));
  let mut approved = submitted_review(&forge, 43, json!({"id":7,"login":"human-reviewer","type":"User"}));
  approved["state"] = json!("APPROVED");
  approved["pull_request_url"] = json!(format!("{}repositories/1234/pulls/23", forge.endpoint));
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    page,
    Reply::json(current_pull()),
    Reply::json(current_pull()),
    Reply::json(json!([approved])),
    Reply::json(json!({"permission":"read","user":{"id":7,"type":"User"}})),
    Reply::json(current_pull()),
  ]);
  let response = installation
    .provider()
    .execute(
      &feedback_request(&installation, "reviews", None),
      CancellationToken::new(),
    )
    .await;
  let wire = serde_json::to_value(response).unwrap();
  assert_eq!(wire["message"]["outcome"]["status"], "reviews", "{wire}");
  let first = &wire["message"]["outcome"]["payload"];
  assert_eq!(first["items"], json!([]));
  let cursor = first["next_cursor"].as_str().unwrap();

  let mut wrong = serde_json::to_value(feedback_request(&installation, "reviews", Some(cursor))).unwrap();
  wrong["message"]["command"]["payload"]["item_id"] = json!("24");
  let wrong = decode_request(&serde_json::to_vec(&wrong).unwrap()).unwrap();
  for request in [wrong, feedback_request(&installation, "checks", Some(cursor))] {
    failure(
      installation
        .provider()
        .execute(&request, CancellationToken::new())
        .await,
      FailureClass::InvalidRequest,
    );
  }
  assert_eq!(forge.requests.lock().await.len(), 4);
  let response = installation
    .provider()
    .execute(
      &feedback_request(&installation, "reviews", Some(cursor)),
      CancellationToken::new(),
    )
    .await;
  let wire = serde_json::to_value(response).unwrap();
  assert_eq!(wire["message"]["outcome"]["status"], "reviews", "{wire}");
  let second = &wire["message"]["outcome"]["payload"];
  assert_eq!(second["items"][0]["id"], "43");
  assert_eq!(second["items"][0]["state"], "approved");
  assert!(second["items"][0]["body"].is_null());
  assert!(second["next_cursor"].is_null());
  assert!(forge.requests.lock().await[6].contains("/repos/owner/tickets/pulls/23/reviews?per_page=2&page=2 HTTP/"));
}

#[tokio::test]
async fn review_feedback_accepts_github_repository_casing_in_records_and_links() {
  for case in ["records", "links", "different_api_prefix"] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let decision = |id, pull_url: String| {
      let mut review = submitted_review(&forge, id, json!({"id":7,"login":"human-reviewer","type":"User"}));
      review["state"] = json!("APPROVED");
      review["pull_request_url"] = json!(pull_url);
      review
    };
    let same = format!("{}repos/owner/tickets/pulls/23", forge.endpoint);
    let mixed = format!("{}repos/OWNER/Tickets/pulls/23", forge.endpoint);
    let mut replies = forge.replies.lock().await;
    replies.push_back(Reply::json(current_pull()));
    if case == "links" {
      let mut first = Reply::json(json!([decision(41, same.clone()), decision(42, same.clone())]));
      first.headers.push((
        "link".into(),
        format!("<{mixed}/reviews?per_page=2&page=2>; rel=\"next last\""),
      ));
      replies.push_back(first);
    } else {
      let url = if case == "different_api_prefix" {
        mixed.replace("/api/v3/", "/API/v3/")
      } else {
        mixed
      };
      replies.push_back(Reply::json(json!([decision(41, url)])));
    }
    replies.extend([
      Reply::json(json!({"permission":"write","user":{"id":7,"type":"User"}})),
      Reply::json(current_pull()),
    ]);
    drop(replies);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "reviews", None),
        CancellationToken::new(),
      )
      .await;
    if case == "different_api_prefix" {
      failure(response, FailureClass::Conflict);
      continue;
    }
    let wire = serde_json::to_value(response).unwrap();
    assert_eq!(wire["message"]["outcome"]["status"], "reviews", "{case}: {wire}");
    if case == "links" {
      assert!(wire["message"]["outcome"]["payload"]["next_cursor"].is_string());
    }
  }
}

#[tokio::test]
async fn inline_findings_use_the_review_budget_when_the_outer_page_has_one_item() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let review = submitted_review(&forge, 41, json!({"id":7,"login":"human-reviewer","type":"User"}));
  let mut wire = serde_json::to_value(feedback_request(&installation, "reviews", None)).unwrap();
  wire["message"]["command"]["payload"]["max_items"] = json!(1);
  let request = decode_request(&serde_json::to_vec(&wire).unwrap()).unwrap();
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    Reply::json(json!([review])),
    Reply::json(json!({"permission":"write","user":{"id":7,"type":"User"}})),
    Reply::json(json!([review_comment(&forge, 50, 7), review_comment(&forge, 51, 7)])),
    Reply::json(current_pull()),
  ]);
  let response = installation
    .provider()
    .execute(&request, CancellationToken::new())
    .await;
  let wire = serde_json::to_value(response).unwrap();
  assert_eq!(wire["message"]["outcome"]["status"], "reviews", "{wire}");
  assert_eq!(
    wire["message"]["outcome"]["payload"]["items"][0]["findings"]
      .as_array()
      .unwrap()
      .len(),
    2
  );
  let requests = forge.requests.lock().await;
  assert!(requests[2].contains("/reviews?per_page=1&page=1"));
  assert!(requests[4].contains(&format!("/comments?per_page={}&page=1", review::MAX_REVIEW_FINDINGS)));
  assert_eq!(requests.len(), 6);
}

#[tokio::test]
async fn review_feedback_rejects_a_missing_continuation_when_the_last_page_is_ahead() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let mut comment = submitted_review(&forge, 41, json!({"id":7,"login":"human-reviewer","type":"User"}));
  comment["state"] = json!("COMMENTED");
  let mut page = Reply::json(json!([comment]));
  page.headers.push((
    "link".into(),
    format!(
      "<{}repos/owner/tickets/pulls/23/reviews?per_page=2&page=3>; rel=\"last\"",
      forge.endpoint
    ),
  ));
  forge
    .replies
    .lock()
    .await
    .extend([Reply::json(current_pull()), page, Reply::json(current_pull())]);
  let response = installation
    .provider()
    .execute(
      &feedback_request(&installation, "reviews", None),
      CancellationToken::new(),
    )
    .await;
  failure(response, FailureClass::ProtocolFault);
  assert_eq!(forge.requests.lock().await.len(), 3);
}

#[tokio::test]
async fn review_feedback_keeps_the_known_last_page_across_continuations() {
  for case in ["missing_next", "changed_last", "completed"] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let commented = |id| {
      let mut record = submitted_review(&forge, id, json!({"id":7,"login":"human-reviewer","type":"User"}));
      record["state"] = json!("COMMENTED");
      record
    };
    let link = |page, relation| {
      format!(
        "<{}repos/owner/tickets/pulls/23/reviews?per_page=2&page={page}>; rel=\"{relation}\"",
        forge.endpoint
      )
    };
    let mut first = Reply::json(json!([commented(41), commented(42)]));
    first
      .headers
      .push(("link".into(), format!("{}, {}", link(2, "next"), link(3, "last"))));
    let mut second = Reply::json(json!([commented(43), commented(44)]));
    if case == "changed_last" {
      second.headers.push(("link".into(), link(2, "last")));
    }
    if case == "completed" {
      second.headers.push(("link".into(), link(3, "next")));
    }
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      first,
      Reply::json(current_pull()),
      Reply::json(current_pull()),
      second,
      Reply::json(current_pull()),
      Reply::json(current_pull()),
      Reply::json(json!([commented(45)])),
      Reply::json(current_pull()),
    ]);
    let provider = installation.provider();
    let first = provider
      .execute(
        &feedback_request(&installation, "reviews", None),
        CancellationToken::new(),
      )
      .await;
    let wire = serde_json::to_value(first).unwrap();
    let cursor = wire["message"]["outcome"]["payload"]["next_cursor"].as_str().unwrap();
    let second = provider
      .execute(
        &feedback_request(&installation, "reviews", Some(cursor)),
        CancellationToken::new(),
      )
      .await;
    if case != "completed" {
      failure(second, FailureClass::ProtocolFault);
      continue;
    }
    let wire = serde_json::to_value(second).unwrap();
    let cursor = wire["message"]["outcome"]["payload"]["next_cursor"].as_str().unwrap();
    let third = provider
      .execute(
        &feedback_request(&installation, "reviews", Some(cursor)),
        CancellationToken::new(),
      )
      .await;
    let wire = serde_json::to_value(third).unwrap();
    assert_eq!(wire["message"]["outcome"]["status"], "reviews");
    assert!(wire["message"]["outcome"]["payload"]["next_cursor"].is_null());
  }
}

fn suite_link(forge: &Forge, last: Option<u64>) -> (String, String) {
  let url = format!(
    "{}repositories/1234/commits/{}/check-suites?per_page=1",
    forge.endpoint,
    "a".repeat(40)
  );
  let mut link = format!("<{url}&page=2>; rel=\"next\"");
  if let Some(last) = last {
    link.push_str(&format!(", <{url}&page={last}>; rel=\"last\""));
  }
  ("link".into(), link)
}

fn check_suites(forge: &Forge, total: u64) -> Reply {
  let suites = if total > 0 {
    json!([{"id":17,"head_sha":"a".repeat(40)}])
  } else {
    json!([])
  };
  let mut reply = Reply::json(json!({"total_count":total,"check_suites":suites}));
  if total > 1 {
    reply.headers.push(suite_link(forge, Some(total)));
  }
  reply
}

#[tokio::test]
async fn head_scoped_checks_require_a_consistent_suite_result() {
  for case in ["missing_suite", "different_suite", "empty"] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut run = check(1, "completed", Some("failure"));
    run["check_suite"] = json!({"id":99});
    let runs = if case == "empty" { Vec::new() } else { vec![run] };
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      Reply::json(json!({"total_count":runs.len(),"check_runs":runs})),
      check_suites(&forge, u64::from(case == "different_suite")),
      Reply::json(current_pull()),
    ]);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "checks", None),
        CancellationToken::new(),
      )
      .await;
    if case == "empty" {
      assert!(checks(response).items.is_empty());
    } else {
      failure(response, FailureClass::ProtocolFault);
    }
  }
}

#[tokio::test]
async fn head_scoped_checks_count_distinct_suite_ids_across_both_responses() {
  for (first_suite, accepted) in [(17, true), (18, false)] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut first = check(1, "completed", Some("failure"));
    let mut second = check(2, "completed", Some("success"));
    first["check_suite"] = json!({"id":first_suite});
    second["check_suite"] = json!({"id":19});
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      Reply::json(json!({"total_count":2,"check_runs":[first,second]})),
      check_suites(&forge, 2),
      Reply::json(current_pull()),
    ]);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "checks", None),
        CancellationToken::new(),
      )
      .await;
    if accepted {
      assert_eq!(checks(response).items.len(), 2);
      assert_eq!(forge.requests.lock().await.len(), 5);
    } else {
      failure(response, FailureClass::ProtocolFault);
    }
  }
}

#[tokio::test]
async fn head_scoped_checks_require_suite_pagination_to_match_the_count() {
  for (total, has_next, last, accepted) in [
    (2, true, Some(2), true),
    (2, true, None, true),
    (1, true, Some(2), false),
    (2, false, None, false),
    (2, true, Some(3), false),
  ] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut run = check(1, "completed", Some("failure"));
    run["check_suite"] = json!({"id":17});
    let mut suites = check_suites(&forge, total);
    suites.headers.clear();
    if has_next {
      suites.headers.push(suite_link(&forge, last));
    }
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      Reply::json(json!({"total_count":1,"check_runs":[run]})),
      suites,
      Reply::json(current_pull()),
    ]);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "checks", None),
        CancellationToken::new(),
      )
      .await;
    if accepted {
      assert_eq!(checks(response).items.len(), 1);
      assert_eq!(forge.requests.lock().await.len(), 5);
    } else {
      failure(response, FailureClass::ProtocolFault);
    }
  }
}

#[tokio::test]
async fn head_scoped_checks_refuse_git_hubs_capped_attempts_even_with_a_terminal_page() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    Reply::json(json!({"total_count":1,"check_runs":[check(1,"completed",Some("failure"))]})),
    check_suites(&forge, 1001),
    Reply::json(current_pull()),
  ]);
  let response = installation
    .provider()
    .execute(
      &feedback_request(&installation, "checks", None),
      CancellationToken::new(),
    )
    .await;
  failure(response, FailureClass::Unsupported);
  assert!(forge.requests.lock().await[3].starts_with(&format!(
    "GET /api/v3/repos/owner/tickets/commits/{}/check-suites?per_page=1&page=1 HTTP/",
    "a".repeat(40)
  )));
}

#[tokio::test]
async fn checks_keep_skipped_and_other_results_when_attempt_times_are_reversed() {
  for head_scoped in [false, true] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut skipped = check(1, "completed", Some("skipped"));
    skipped["app"]["id"] = json!(181);
    skipped["check_suite"] = json!({"id":17});
    skipped["started_at"] = json!("2026-12-10T10:16:57Z");
    skipped["completed_at"] = json!("2026-12-10T10:16:50Z");
    let mut failed = check(2, "completed", Some("failure"));
    failed["check_suite"] = json!({"id":17});
    failed["started_at"] = json!("2026-12-10T10:16:53Z");
    failed["completed_at"] = json!("2026-12-10T10:17:02Z");
    let runs = Reply::json(json!({"total_count":2,"check_runs":[skipped,failed]}));
    let request = if head_scoped {
      forge.replies.lock().await.extend([
        Reply::json(current_pull()),
        runs,
        check_suites(&forge, 1),
        Reply::json(current_pull()),
      ]);
      feedback_request(&installation, "checks", None)
    } else {
      forge.replies.lock().await.push_back(runs);
      check_request(&installation)
    };
    let response = installation
      .provider()
      .execute(&request, CancellationToken::new())
      .await;
    let page = checks(response);
    assert_eq!(page.items.len(), 2);
    assert!(page.next_cursor.is_none());
    assert_eq!(page.items[0].conclusion, Some(review::Conclusion::Skipped));
    assert_eq!(page.items[1].conclusion, Some(review::Conclusion::Failure));
    if head_scoped {
      assert_eq!(page.coverage.unwrap().total_count, 2);
      assert_eq!(page.items[0].producer_id.as_deref(), Some("181"));
      assert_eq!(
        page.items[0].attempt,
        Some(review::CheckAttempt {
          suite_id: Some("17".into()),
          started_at_micros: None,
          completed_at_micros: None,
        })
      );
      let failed = page.items[1].attempt.as_ref().unwrap();
      assert_eq!(failed.started_at_micros, Some(1_796_897_813_000_000));
      assert_eq!(failed.completed_at_micros, Some(1_796_897_822_000_000));
    } else {
      assert!(page.coverage.is_none());
      assert!(
        page
          .items
          .iter()
          .all(|item| item.attempt.is_none() && item.producer_id.is_none())
      );
      assert_eq!(forge.requests.lock().await.len(), 2);
    }
  }
}

#[tokio::test]
async fn head_scoped_checks_preserve_native_app_ids_and_read_all_attempts() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let mut earlier = check(90, "completed", Some("failure"));
  earlier["app"]["id"] = json!(181);
  earlier["check_suite"] = json!({"id":17});
  earlier["started_at"] = json!("2026-10-16T08:30:00Z");
  earlier["completed_at"] = json!("2026-10-16T08:31:00Z");
  let mut retry = check(3, "completed", Some("success"));
  retry["app"]["id"] = json!(181);
  retry["check_suite"] = json!({"id":17});
  retry["started_at"] = json!("2026-10-16T08:32:00Z");
  retry["completed_at"] = json!("2026-10-16T08:33:00Z");
  let mut other_producer = check(2, "completed", Some("success"));
  other_producer["app"]["id"] = json!(399);
  let mut page = Reply::json(json!({"total_count":4,"check_runs":[earlier,other_producer]}));
  page.headers.push((
    "link".into(),
    format!(
      "<{}repositories/1234/commits/{}/check-runs?filter=all&per_page=2&page=2>; rel=\"next\"",
      forge.endpoint,
      "a".repeat(40)
    ),
  ));
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    page,
    check_suites(&forge, 1000),
    Reply::json(current_pull()),
    Reply::json(current_pull()),
    Reply::json(json!({"total_count":4,"check_runs":[retry, check(4,"queued",None)]})),
    check_suites(&forge, 1000),
    Reply::json(current_pull()),
  ]);
  let request = feedback_request(&installation, "checks", None);
  let response = installation
    .provider()
    .execute(&request, CancellationToken::new())
    .await;
  response.validate_for(&request).unwrap();
  let wire = serde_json::to_value(response).unwrap();
  let first = &wire["message"]["outcome"]["payload"];
  assert_eq!(wire["message"]["outcome"]["status"], "checks", "{wire}");
  assert_eq!(first["items"][0]["producer_id"], "181");
  assert_eq!(first["items"][1]["producer_id"], "399");
  assert_eq!(first["items"][0]["producer"], first["items"][1]["producer"]);
  assert_eq!(first["coverage"], json!({"page":1,"total_count":4}));
  assert_eq!(
    first["items"][0]["attempt"],
    json!({
      "suite_id":"17", "started_at_micros":1792139400000000_u64, "completed_at_micros":1792139460000000_u64
    })
  );
  assert!(!wire.to_string().contains("PRIVATE-CHECK-LOG"));
  let cursor = first["next_cursor"].as_str().unwrap();
  let response = installation
    .provider()
    .execute(
      &feedback_request(&installation, "checks", Some(cursor)),
      CancellationToken::new(),
    )
    .await;
  let wire = serde_json::to_value(response).unwrap();
  assert_eq!(wire["message"]["outcome"]["status"], "checks", "{wire}");
  let second = &wire["message"]["outcome"]["payload"];
  assert_eq!(second["coverage"], json!({"page":2,"total_count":4}));
  assert_eq!(second["items"][0]["id"], "3");
  assert_eq!(second["items"][0]["producer_id"], "181");
  assert_eq!(
    second["items"][0]["attempt"],
    json!({
      "suite_id":"17", "started_at_micros":1792139520000000_u64, "completed_at_micros":1792139580000000_u64
    })
  );
  assert!(second["items"][1]["producer_id"].is_null());
  assert!(second["items"][1]["attempt"]["completed_at_micros"].is_null());
  assert!(second["next_cursor"].is_null());
  let requests = forge.requests.lock().await;
  assert_eq!(requests.len(), 10);
  assert!(requests[2].starts_with(&format!(
    "GET /api/v3/repos/owner/tickets/commits/{}/check-runs?filter=all&per_page=2&page=1 HTTP/",
    "a".repeat(40)
  )));
  assert!(requests[7].contains("?filter=all&per_page=2&page=2 HTTP/"));
}

#[tokio::test]
async fn head_scoped_checks_reject_stale_pulls_and_unproven_pagination() {
  for case in ["closed", "moved", "fork", "count_absent", "truncated"] {
    let forge = Forge::start().await;
    let installation = installed(&forge);
    let mut before = current_pull();
    let mut after = current_pull();
    let mut page = json!({"total_count":1,"check_runs":[check(1,"completed",Some("failure"))]});
    match case {
      "closed" => before["state"] = json!("closed"),
      "moved" => after["head"]["sha"] = json!("b".repeat(40)),
      "fork" => before["head"]["repo"]["id"] = json!(4321),
      "count_absent" => {
        page.as_object_mut().unwrap().remove("total_count").unwrap();
      }
      "truncated" => page["total_count"] = json!(2),
      _ => unreachable!(),
    }
    forge.replies.lock().await.extend([
      Reply::json(before),
      Reply::json(page),
      check_suites(&forge, 1),
      Reply::json(after),
    ]);
    let response = installation
      .provider()
      .execute(
        &feedback_request(&installation, "checks", None),
        CancellationToken::new(),
      )
      .await;
    failure(
      response,
      if matches!(case, "count_absent" | "truncated") {
        FailureClass::ProtocolFault
      } else {
        FailureClass::Conflict
      },
    );
  }
}

fn actions_run(suite: u64, workflow: u64, event: &str, reviews: Value) -> Value {
  json!({"id":suite + 100, "check_suite_id":suite, "workflow_id":workflow,
    "run_number":suite, "event":event, "head_sha":"a".repeat(40),
    "repository":{"id":1234}, "head_repository":{"id":1234}, "pull_requests":reviews})
}

fn actions_job(forge: &Forge, run: u64, check: u64, attempt: u32) -> Value {
  json!({"id":check + 1000, "run_id":run, "run_attempt":attempt, "name":"unit tests", "head_sha":"a".repeat(40),
    "check_run_url":format!("{}repos/owner/tickets/check-runs/{check}", forge.endpoint)})
}

fn actions_records(key: &str, records: Vec<Value>) -> Reply {
  Reply::json(json!({"total_count":records.len(), (key):records}))
}

fn workflow_jobs_request(installation: &Installation, suite: u64, cursor: Option<&str>) -> Request {
  let mut wire = serde_json::to_value(feedback_request(installation, "checks", cursor)).unwrap();
  let command = &mut wire["message"]["command"];
  let read = command["payload"].take();
  *command = json!({"operation":"workflow_jobs","payload":{"suite_id":suite.to_string(),"read":read}});
  decode_request(&serde_json::to_vec(&wire).unwrap()).unwrap()
}

fn jobs(response: Response) -> review::WorkflowJobsPage {
  match response {
    Response::Review(review::Response {
      outcome: review::Outcome::WorkflowJobs(page),
      ..
    }) => page,
    other => panic!("workflow jobs page: {other:?}"),
  }
}

#[tokio::test]
async fn workflow_jobs_preserve_the_jobs_name_and_exact_check_identity() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let mut lint = actions_job(&forge, 117, 18, 2);
  lint["name"] = json!("lint");
  let mut wrong_repository = actions_job(&forge, 117, 25, 2);
  wrong_repository["check_run_url"] = json!(format!("{}repos/owner/other/check-runs/25", forge.endpoint));
  for (reviews, expected) in [
    (json!([{"id":9001}]), review::WorkflowReview::Current),
    (json!([{"id":9002}]), review::WorkflowReview::Other),
    (json!([{"id":9002},{}]), review::WorkflowReview::Unknown),
  ] {
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      actions_records("workflow_runs", vec![actions_run(17, 72, "pull_request", reviews)]),
      actions_records("jobs", vec![lint.clone(), wrong_repository.clone()]),
      Reply::json(current_pull()),
    ]);
    let request = workflow_jobs_request(&installation, 17, None);
    let page = jobs(
      installation
        .provider()
        .execute(&request, CancellationToken::new())
        .await,
    );
    assert_eq!(page.suite_id, "17");
    let run = page.run.unwrap();
    assert_eq!(run.id.get(), 117);
    assert_eq!(run.workflow_id, "72");
    assert_eq!(run.event, "pull_request");
    assert_eq!(run.review, expected);
    let job = &page.items[0];
    assert_eq!(job.id.get(), 1018);
    let check = job.check.as_ref().unwrap();
    assert_eq!(check.id, "18");
    assert_eq!(check.name, "lint");
    assert_eq!(check.attempt.unwrap().get(), 2);
    assert!(
      page.items[1].check.is_none(),
      "a foreign repository link supplies no provenance"
    );
    let mut legacy = serde_json::to_value(&request).unwrap();
    legacy["message"]["protocol_version"] = json!(1);
    assert!(decode_request(&serde_json::to_vec(&legacy).unwrap()).is_err());
  }
}

#[tokio::test]
async fn workflow_jobs_preserve_check_identity_without_attempt_number() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let mut job = actions_job(&forge, 117, 18, 2);
  job.as_object_mut().unwrap().remove("run_attempt");
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    actions_records(
      "workflow_runs",
      vec![actions_run(17, 72, "pull_request", json!([{"id":9001}]))],
    ),
    actions_records("jobs", vec![job]),
    Reply::json(current_pull()),
  ]);
  let request = workflow_jobs_request(&installation, 17, None);
  let page = jobs(
    installation
      .provider()
      .execute(&request, CancellationToken::new())
      .await,
  );
  let check = page.items[0]
    .check
    .as_ref()
    .expect("job has a verified check link and name");
  assert_eq!(check.id, "18");
  assert_eq!(check.name, "unit tests");
  assert!(check.attempt.is_none());
}

#[tokio::test]
async fn workflow_jobs_leave_unverified_suites_without_evidence() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let run = actions_run(17, 72, "pull_request", json!([{"id":9001}]));
  let mut wrong_head = run.clone();
  wrong_head["head_sha"] = json!("b".repeat(40));
  let mut wrong_repo = run.clone();
  wrong_repo["repository"]["id"] = json!(9999);
  for runs in [vec![wrong_head], vec![wrong_repo], vec![run.clone(), run], vec![]] {
    forge.replies.lock().await.extend([
      Reply::json(current_pull()),
      actions_records("workflow_runs", runs),
      Reply::json(current_pull()),
    ]);
    let response = installation
      .provider()
      .execute(
        &workflow_jobs_request(&installation, 17, None),
        CancellationToken::new(),
      )
      .await;
    let page = jobs(response);
    assert!(page.run.is_none());
    assert!(page.items.is_empty());
    assert!(page.next_cursor.is_none());
  }
}

#[tokio::test]
async fn workflow_job_continuation_reads_its_next_page_and_is_bound_to_the_suite() {
  let forge = Forge::start().await;
  let installation = installed(&forge);
  let head = "a".repeat(40);
  let run = actions_run(17, 72, "pull_request", json!([{"id":9001}]));
  let mut first = Reply::json(json!({"total_count":3, "jobs":[
    actions_job(&forge, 117, 2, 1), actions_job(&forge, 117, 3, 1)
  ]}));
  first.headers.push((
    "link".into(),
    format!(
      "<{}repos/owner/tickets/actions/runs/117/jobs?filter=all&per_page=2&page=2>; rel=\"next\"",
      forge.endpoint
    ),
  ));
  forge.replies.lock().await.extend([
    Reply::json(current_pull()),
    actions_records("workflow_runs", vec![run.clone()]),
    first,
    Reply::json(current_pull()),
    Reply::json(current_pull()),
    actions_records("workflow_runs", vec![run]),
    Reply::json(json!({"total_count":3,"jobs":[actions_job(&forge, 117, 1, 2)]})),
    Reply::json(current_pull()),
  ]);
  let page = jobs(
    installation
      .provider()
      .execute(
        &workflow_jobs_request(&installation, 17, None),
        CancellationToken::new(),
      )
      .await,
  );
  let cursor = page.next_cursor.as_deref();
  assert!(cursor.is_some());
  failure(
    installation
      .provider()
      .execute(
        &workflow_jobs_request(&installation, 18, cursor),
        CancellationToken::new(),
      )
      .await,
    FailureClass::InvalidRequest,
  );
  let second = jobs(
    installation
      .provider()
      .execute(
        &workflow_jobs_request(&installation, 17, cursor),
        CancellationToken::new(),
      )
      .await,
  );
  assert_eq!(second.coverage.page.get(), 2);
  assert_eq!(second.run, page.run);
  let check = second.items[0].check.as_ref().unwrap();
  assert_eq!(check.attempt.unwrap().get(), 2);
  assert!(second.next_cursor.is_none());
  let requests = forge.requests.lock().await;
  assert!(requests[2].starts_with(&format!(
    "GET /api/v3/repos/owner/tickets/actions/runs?head_sha={head}&check_suite_id=17&per_page=1&page=1 HTTP/"
  )));
  let job_reads: Vec<_> = requests
    .iter()
    .filter(|request| request.contains("/runs/117/jobs?"))
    .collect();
  assert_eq!(job_reads.len(), 2);
  assert!(job_reads[0].contains("&page=1 HTTP/"));
  assert!(job_reads[1].contains("&page=2 HTTP/"));
}
