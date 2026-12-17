use super::*;
use octacity_delivery_protocol::{Response, ReviewBranchUpdateIntent};
use serde_json::{Value, json};
use std::path::PathBuf;

const BRANCH: &str = "refs/heads/review/accepted-candidate";
const OTHER: &str = "refs/heads/another-review";
const PULL: &str = "/repos/owner/repository/pulls/23 ";

struct ReviewFixture {
  root: tempfile::TempDir,
  plugin: GithubPlugin,
  request: Request,
  remote: PathBuf,
  expected_head: String,
  original_base: String,
}

impl ReviewFixture {
  fn new(extra_commit: bool) -> Self {
    let (root, mut plugin, mut delivery) = fixture();
    captured_candidate(root.path(), &mut plugin, &mut delivery);
    let source = root.path().join("source");
    let remote = root.path().join("remote.git");
    let expected_head = delivery.candidate_revision.clone();
    git(
      &source,
      &[
        "push",
        remote.to_str().unwrap(),
        &format!("HEAD:{BRANCH}"),
        &format!("HEAD:{OTHER}"),
      ],
    );
    let message = if extra_commit {
      "unverified intermediate"
    } else {
      "approved correction"
    };
    fs::write(source.join("README.md"), message).unwrap();
    git(&source, &["commit", "-am", message]);
    let parent = git(&source, &["rev-parse", "HEAD^"]);
    if extra_commit {
      fs::write(source.join("README.md"), "approved correction").unwrap();
      git(&source, &["commit", "-am", "approved correction"]);
    }
    delivery.candidate_revision = git(&source, &["rev-parse", "HEAD"]);
    // The negative fixture also claims the admitted parent. Importing the
    // bundle and checking the real commit must detect the second commit.
    capture_artifacts(&source, &plugin, &mut delivery, &parent);
    let Command::UpdateReviewBranch(mut update) = decode_request(include_bytes!(
      "../../../../protocols/octacity-delivery-protocol/fixtures/update-review-branch-v2.json"
    ))
    .unwrap()
    .command
    else {
      unreachable!()
    };
    update.expected_head = expected_head.clone();
    update.base_revision.clone_from(&delivery.base_revision);
    update.candidate_revision = delivery.candidate_revision;
    update.configuration_digest = delivery.configuration_digest;
    update.network_hosts = delivery.network_hosts;
    update.bundle = delivery.bundle;
    update.manifest = delivery.manifest;
    Self {
      root,
      plugin,
      request: Request {
        protocol_version: 2,
        request_id: "verified-correction".into(),
        command: Command::UpdateReviewBranch(update),
      },
      remote,
      expected_head,
      original_base: delivery.base_revision,
    }
  }

  fn intent(&self) -> &ReviewBranchUpdateIntent {
    let Command::UpdateReviewBranch(intent) = &self.request.command else {
      unreachable!()
    };
    intent
  }

  fn pull(&self) -> Value {
    json!({
      "number":23,"state":"open","merged":false,
      "head":{"sha":self.expected_head,"ref":"review/accepted-candidate","repo":{"id":417,"full_name":"owner/repository"}},
      "base":{"sha":self.original_base,"ref":"main","repo":{"id":417,"full_name":"owner/repository"}}
    })
  }

  fn use_forge(&mut self, endpoint: url::Url) {
    // The test Git executable routes only the pinned fixture URL to a bare
    // repository. Its real receive-pack enforces both leases and branch hooks.
    let remote_url = endpoint.join("owner/repository.git").unwrap();
    let local_url = url::Url::from_file_path(&self.remote).unwrap();
    let executable = self.root.path().join("git-forge");
    let script = format!("#!/bin/sh\nexec /usr/bin/git -c 'url.{local_url}.insteadOf={remote_url}' \"$@\"\n");
    fs::write(&executable, &script).unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    self.plugin.config.git_path = executable;
    self.plugin.config.git_sha256 = hex::encode(Sha256::digest(script));
    self.plugin.config.api_base = endpoint;
    self
      .plugin
      .config
      .repositories
      .get_mut("repository:accepted-project")
      .unwrap()
      .remote = remote_url.to_string();
  }

  async fn run(&self) -> Outcome {
    self.plugin.execute(&self.request, CancellationToken::new()).await
  }

  fn head(&self) -> String {
    git(&self.remote, &["rev-parse", BRANCH])
  }

  fn assert_other_refs_unchanged(&self) {
    assert_eq!(git(&self.remote, &["rev-parse", "refs/heads/main"]), self.original_base);
    assert_eq!(git(&self.remote, &["rev-parse", OTHER]), self.expected_head);
    assert_eq!(
      git(&self.remote, &["for-each-ref", "--format=%(refname)"]),
      format!("refs/heads/another-review\nrefs/heads/main\n{BRANCH}")
    );
  }
}

fn rejected(outcome: Outcome, expected: FailureClass) {
  assert!(
    matches!(outcome, Outcome::Failure(ref failure) if failure.class == expected),
    "{outcome:?}"
  );
}

#[tokio::test]
async fn advances_only_the_original_branch_by_the_exact_verified_commit() {
  let mut fixture = ReviewFixture::new(false);
  let (endpoint, served) = forge_server(vec![("GET", PULL, 200, fixture.pull())]).await;
  fixture.use_forge(endpoint);
  let outcome = fixture.run().await;
  let Outcome::ReviewBranchUpdated(receipt) = &outcome else {
    panic!("{outcome:?}");
  };
  assert_eq!(receipt.review_identity, "23");
  assert_eq!(receipt.previous_head, fixture.expected_head);
  assert_eq!(fixture.head(), fixture.intent().candidate_revision);
  assert_eq!(
    git(&fixture.remote, &["rev-list", "--parents", "-1", BRANCH]),
    format!("{} {}", fixture.head(), fixture.expected_head)
  );
  fixture.assert_other_refs_unchanged();
  Response {
    protocol_version: 2,
    request_id: fixture.request.request_id.clone(),
    outcome,
  }
  .validate_for(&fixture.request)
  .unwrap();
  served.await.unwrap();
}

#[tokio::test]
async fn rejects_another_pr_repository_head_target_or_terminal_review() {
  for (field, value) in [
    ("/number", json!(24)),
    ("/head/sha", json!("1".repeat(40))),
    ("/head/ref", json!("another-review")),
    ("/head/repo/id", json!(418)),
    ("/head/repo/full_name", json!("other/repository")),
    ("/base/repo/id", json!(418)),
    ("/base/ref", json!("release")),
    ("/state", json!("closed")),
    ("/merged", json!(true)),
  ] {
    let mut fixture = ReviewFixture::new(false);
    let mut pull = fixture.pull();
    *pull.pointer_mut(field).unwrap() = value;
    let (endpoint, served) = forge_server(vec![("GET", PULL, 200, pull)]).await;
    fixture.use_forge(endpoint);
    rejected(fixture.run().await, FailureClass::Conflict);
    served.await.unwrap();
    assert_eq!(fixture.head(), fixture.expected_head, "{field}");
    fixture.assert_other_refs_unchanged();
  }
}

#[tokio::test]
async fn distinguishes_an_already_applied_commit_from_a_stale_lease() {
  for same_as_candidate in [false, true] {
    let mut fixture = ReviewFixture::new(false);
    // Install the candidate object without moving any tracked branch, as a
    // concurrent writer could have already imported it on the forge.
    let source = fixture.root.path().join("source");
    git(
      &fixture.remote,
      &["fetch", "--no-write-fetch-head", source.to_str().unwrap(), "HEAD"],
    );
    let remote = fixture.remote.clone();
    let moved = if same_as_candidate {
      fixture.intent().candidate_revision.clone()
    } else {
      fixture.original_base.clone()
    };
    let concurrent_head = moved.clone();
    let (endpoint, served) = forge_server_before_reply(vec![("GET", PULL, 200, fixture.pull())], move || {
      git(&remote, &["update-ref", BRANCH, &moved]);
    })
    .await;
    fixture.use_forge(endpoint);
    let expected = if same_as_candidate {
      FailureClass::Transient
    } else {
      FailureClass::Conflict
    };
    rejected(fixture.run().await, expected);
    served.await.unwrap();
    assert_eq!(fixture.head(), concurrent_head);
    fixture.assert_other_refs_unchanged();
  }
}

#[tokio::test]
async fn already_applied_candidate_in_the_pr_preflight_is_retryable() {
  let mut fixture = ReviewFixture::new(false);
  let candidate = fixture.intent().candidate_revision.clone();
  let source = fixture.root.path().join("source");
  git(
    &source,
    &["push", fixture.remote.to_str().unwrap(), &format!("HEAD:{BRANCH}")],
  );
  let mut pull = fixture.pull();
  pull["head"]["sha"] = json!(candidate);
  let (endpoint, served) = forge_server(vec![("GET", PULL, 200, pull)]).await;
  fixture.use_forge(endpoint);
  rejected(fixture.run().await, FailureClass::Transient);
  assert_eq!(fixture.head(), candidate);
  fixture.assert_other_refs_unchanged();
  served.await.unwrap();
}

#[tokio::test]
async fn refuses_to_write_when_the_grant_is_revoked_during_preflight() {
  let mut fixture = ReviewFixture::new(false);
  let grant = fixture
    .plugin
    .config
    .credential_directory
    .join(crate::config::credential_file_name(
      &fixture.intent().repository.credential.handle,
    ));
  let (endpoint, served) = forge_server_before_reply(vec![("GET", PULL, 200, fixture.pull())], move || {
    fs::remove_file(&grant).unwrap();
  })
  .await;
  fixture.use_forge(endpoint);
  rejected(fixture.run().await, FailureClass::Permanent);
  served.await.unwrap();
  assert_eq!(fixture.head(), fixture.expected_head);
  fixture.assert_other_refs_unchanged();
}

#[tokio::test]
async fn a_denied_git_write_leaves_the_original_review_branch_intact() {
  let mut fixture = ReviewFixture::new(false);
  let hook = fixture.remote.join("hooks/pre-receive");
  fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
  fs::set_permissions(hook, fs::Permissions::from_mode(0o700)).unwrap();
  let (endpoint, served) = forge_server(vec![("GET", PULL, 200, fixture.pull())]).await;
  fixture.use_forge(endpoint);
  rejected(fixture.run().await, FailureClass::Transient);
  served.await.unwrap();
  assert_eq!(fixture.head(), fixture.expected_head);
  fixture.assert_other_refs_unchanged();
}

#[tokio::test]
async fn rejects_a_verified_bundle_with_more_than_one_new_commit() {
  let mut fixture = ReviewFixture::new(true);
  let (endpoint, served) = forge_server(vec![]).await;
  fixture.use_forge(endpoint);
  rejected(fixture.run().await, FailureClass::Conflict);
  served.await.unwrap();
  assert_eq!(fixture.head(), fixture.expected_head);
  fixture.assert_other_refs_unchanged();
}

#[tokio::test]
async fn observes_a_lost_branch_response_without_another_push() {
  let mut fixture = ReviewFixture::new(false);
  let candidate = fixture.intent().candidate_revision.clone();
  let source = fixture.root.path().join("source");
  git(
    &source,
    &["push", fixture.remote.to_str().unwrap(), &format!("HEAD:{BRANCH}")],
  );
  let mut pull = fixture.pull();
  pull["head"]["sha"] = json!(candidate);
  pull["body"] = json!("Human edited description");
  let (endpoint, served) = forge_server(vec![
    ("GET", PULL, 200, pull.clone()),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate ",
      200,
      json!({"ref":BRANCH,"object":{"type":"commit","sha":fixture.expected_head}}),
    ),
    ("GET", PULL, 200, pull),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate ",
      200,
      json!({"ref":BRANCH,"object":{"type":"commit","sha":candidate}}),
    ),
    ("GET", "/repos/owner/repository/issues/23/comments?", 200, json!([])),
  ])
  .await;
  fixture.use_forge(endpoint);
  let mut wire = serde_json::to_value(&fixture.request).unwrap();
  wire["command"] = json!({"operation":"observe_review_branch_update","payload":{
    "update":wire["command"]["payload"], "summary":"Protected checks passed"
  }});
  let request = decode_request(&serde_json::to_vec(&wire).unwrap()).expect("read-only update recovery");
  rejected(
    fixture.plugin.execute(&request, CancellationToken::new()).await,
    FailureClass::Transient,
  );
  let outcome = fixture.plugin.execute(&request, CancellationToken::new()).await;
  let observation = serde_json::to_value(outcome).unwrap();
  assert_eq!(observation["status"], "review_branch_observed");
  assert_eq!(observation["payload"]["receipt"]["remote_head"], candidate);
  assert_eq!(observation["payload"]["summary_confirmed"], false);
  assert_eq!(observation["payload"]["summary_status"], "missing");
  assert_eq!(fixture.head(), candidate);
  fixture.assert_other_refs_unchanged();
  served.await.unwrap();
}

#[tokio::test]
async fn throttled_branch_observation_preserves_the_provider_retry_delay() {
  let mut fixture = ReviewFixture::new(false);
  let (endpoint, served) = forge_server(vec![("GET", PULL, 403, json!({"retry_after_seconds": 19}))]).await;
  fixture.use_forge(endpoint);
  let request = reconciliation_request(&fixture, 2, "observe_review_branch_update", "Verified checks");
  let outcome = fixture.plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(outcome, Outcome::Failure(failure)
    if failure.class == FailureClass::Transient && failure.retry_after_millis == Some(19_000)));
  served.await.unwrap();
}

fn reconciliation_request(fixture: &ReviewFixture, version: u16, operation: &str, summary: &str) -> Request {
  let mut wire = serde_json::to_value(&fixture.request).unwrap();
  wire["protocol_version"] = json!(version);
  wire["command"] = json!({"operation":operation,"payload":{
    "update":wire["command"]["payload"], "summary":summary
  }});
  decode_request(&serde_json::to_vec(&wire).unwrap()).unwrap()
}

#[tokio::test]
async fn summary_observation_confirms_the_comment_after_the_pr_advances() {
  let mut fixture = ReviewFixture::new(false);
  let candidate = fixture.intent().candidate_revision.clone();
  let summary = "Protected checks passed";
  let mut pull = fixture.pull();
  pull["head"]["sha"] = json!("d".repeat(40));
  let comment = format!(
    "Verified commit `{candidate}`\n\n{summary}\n\n<!-- octacity-delivery-rework:v2 {} -->",
    fixture.intent().delivery_id
  );
  let (endpoint, served) = forge_server(vec![
    ("GET", PULL, 200, pull.clone()),
    (
      "GET",
      "/repos/owner/repository/issues/23/comments?",
      429,
      json!({"retry_after_seconds": 13}),
    ),
    ("GET", PULL, 200, pull.clone()),
    ("GET", "/repos/owner/repository/issues/23/comments?", 200, json!([])),
    ("GET", PULL, 200, pull),
    (
      "GET",
      "/repos/owner/repository/issues/23/comments?",
      200,
      json!([{"id":18,"body":comment}]),
    ),
  ])
  .await;
  fixture.use_forge(endpoint);
  let request = reconciliation_request(&fixture, 3, "observe_review_branch_summary", summary);
  let first = fixture.plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(first, Outcome::Failure(failure)
    if failure.class == FailureClass::Transient && failure.retry_after_millis == Some(13_000)));
  let still_not_visible = fixture.plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(still_not_visible, Outcome::ReviewBranchObserved(observed)
    if observed.summary_status == Some(octacity_delivery_protocol::ReviewSummaryStatus::Unavailable)));
  let outcome = fixture.plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(outcome, Outcome::ReviewBranchObserved(observed)
    if observed.summary_confirmed && observed.receipt.remote_head == candidate));
  served.await.unwrap();
}

#[tokio::test]
async fn refuses_to_post_when_the_git_ref_moves_during_comment_lookup() {
  let mut fixture = ReviewFixture::new(false);
  let candidate = fixture.intent().candidate_revision.clone();
  let mut pull = fixture.pull();
  pull["head"]["sha"] = json!(candidate);
  let reference = |sha: &str| json!({"ref":BRANCH,"object":{"type":"commit","sha":sha}});
  let git_ref = "/repos/owner/repository/git/ref/heads/review/accepted-candidate ";
  let (endpoint, served) = forge_server(vec![
    ("GET", PULL, 200, pull.clone()),
    ("GET", git_ref, 200, reference(&candidate)),
    ("GET", "/repos/owner/repository/issues/23/comments?", 200, json!([])),
    ("GET", PULL, 200, pull),
    ("GET", git_ref, 200, reference(&"d".repeat(40))),
  ])
  .await;
  fixture.use_forge(endpoint);
  let request = reconciliation_request(&fixture, 3, "reconcile_review_branch_summary", "Verified checks");
  let outcome = fixture.plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(outcome, Outcome::ReviewBranchObserved(observed)
    if observed.summary_status == Some(octacity_delivery_protocol::ReviewSummaryStatus::Conflict)));
  served.await.unwrap();
}

#[tokio::test]
async fn lost_summary_response_recovers_the_comment_without_editing_the_description() {
  let mut fixture = ReviewFixture::new(false);
  let candidate = fixture.intent().candidate_revision.clone();
  let source = fixture.root.path().join("source");
  git(
    &source,
    &["push", fixture.remote.to_str().unwrap(), &format!("HEAD:{BRANCH}")],
  );
  let mut pull = fixture.pull();
  pull["head"]["sha"] = json!(candidate);
  pull["body"] = json!("Human edited description");
  let summary = "Protected checks passed";
  let mut wire = serde_json::to_value(&fixture.request).unwrap();
  wire["command"] = json!({"operation":"reconcile_review_branch_summary","payload":{
    "update":wire["command"]["payload"], "summary":summary
  }});
  let request = decode_request(&serde_json::to_vec(&wire).unwrap()).expect("summary recovery");
  let comment = format!(
    "Verified commit `{candidate}`\n\n{summary}\n\n<!-- octacity-delivery-rework:v2 {} -->",
    fixture.intent().delivery_id
  );
  let git_ref = "/repos/owner/repository/git/ref/heads/review/accepted-candidate ";
  let comments = "/repos/owner/repository/issues/23/comments";
  let listing = "/repos/owner/repository/issues/23/comments?";
  let reference = json!({"ref":BRANCH,"object":{"type":"commit","sha":candidate}});
  let existing = json!([{"id":7,"body":"Existing human comment"},{"id":8,"body":comment}]);
  let (endpoint, served) = forge_server(vec![
    ("GET", PULL, 200, pull.clone()),
    ("GET", git_ref, 200, reference.clone()),
    ("GET", listing, 200, json!([{"id":7,"body":"Existing human comment"}])),
    ("GET", PULL, 200, pull.clone()),
    ("GET", git_ref, 200, reference.clone()),
    ("POST", comments, 503, json!({"expected_request":{"body":comment}})),
    ("GET", listing, 200, existing.clone()),
    ("GET", PULL, 200, pull),
    ("GET", git_ref, 200, reference),
    ("GET", listing, 200, existing),
  ])
  .await;
  fixture.use_forge(endpoint);
  for _ in 0..2 {
    let outcome = fixture.plugin.execute(&request, CancellationToken::new()).await;
    let observation = serde_json::to_value(outcome).unwrap();
    assert_eq!(observation["status"], "review_branch_observed");
    assert_eq!(observation["payload"]["receipt"]["remote_head"], candidate);
    assert_eq!(observation["payload"]["summary_confirmed"], true);
  }
  assert_eq!(fixture.head(), candidate);
  fixture.assert_other_refs_unchanged();
  served.await.unwrap();
}

#[tokio::test]
async fn retains_an_observed_append_when_the_original_pr_has_closed() {
  let mut fixture = ReviewFixture::new(false);
  let candidate = fixture.intent().candidate_revision.clone();
  let mut pull = fixture.pull();
  pull["head"]["sha"] = json!(candidate);
  pull["state"] = json!("closed");
  let (endpoint, served) = forge_server(vec![
    ("GET", PULL, 200, pull),
    ("GET", "/repos/owner/repository/issues/23/comments?", 200, json!([])),
  ])
  .await;
  fixture.use_forge(endpoint);
  let mut wire = serde_json::to_value(&fixture.request).unwrap();
  wire["command"] = json!({"operation":"reconcile_review_branch_summary","payload":{
    "update":wire["command"]["payload"], "summary":"Protected checks passed"
  }});
  let request = decode_request(&serde_json::to_vec(&wire).unwrap()).unwrap();
  let outcome = fixture.plugin.execute(&request, CancellationToken::new()).await;
  let Outcome::ReviewBranchObserved(observed) = outcome else {
    panic!("{outcome:?}");
  };
  assert_eq!(observed.state, ReviewState::Closed);
  assert_eq!(observed.receipt.remote_head, candidate);
  assert!(!observed.summary_confirmed);
  assert_eq!(fixture.head(), fixture.expected_head);
  served.await.unwrap();
}
