//! Public plugin operations over HTTP fixtures and installed HTTPS API trust.
#[path = "https_tests.rs"]
mod https;
mod review_branch_update;
use super::*;
use octacity_delivery_protocol::{DELIVERY_HOST_CONTAINS_PROCESSES_ENV, DeliveryIntent, ReviewState, decode_request};
use sha2::{Digest as _, Sha256};
use std::{fs, os::unix::fs::PermissionsExt as _};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

fn fixture() -> (tempfile::TempDir, GithubPlugin, DeliveryIntent) {
  let root = tempfile::tempdir().unwrap();
  fs::set_permissions(root.path(), fs::Permissions::from_mode(0o700)).unwrap();
  for dir in ["credentials", "inputs"] {
    fs::create_dir(root.path().join(dir)).unwrap();
    fs::set_permissions(root.path().join(dir), fs::Permissions::from_mode(0o700)).unwrap();
  }
  let git = std::path::Path::new("/usr/bin/git");
  let config = format!(
    r#"config_version = 1
api_base = "https://forge.invalid/"
api_version = "2026-03-10"
git_path = {:?}
git_sha256 = {:?}
credential_directory = "credentials"
input_directory = "inputs"
[repositories."repository:accepted-project"]
repository_id = "repository-1"
owner = "owner"
name = "repository"
remote = "https://forge.invalid/owner/repository.git"
"#,
    git.to_str().unwrap(),
    hex::encode(Sha256::digest(fs::read(git).unwrap()))
  );
  write_private(&root.path().join("github-plugin.toml"), config.as_bytes());
  let path = root.path().join("credentials").join(format!(
    "{}.json",
    hex::encode(Sha256::digest("protected-delivery-grant"))
  ));
  write_private(
    &path,
    br#"{"class":"delivery_write","token":"private-fixture-token","repositories":["repository:accepted-project"]}"#,
  );
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  let Command::Publish(mut intent) = request.command else {
    unreachable!()
  };
  let plugin = GithubPlugin::load(root.path()).unwrap();
  intent.configuration_digest = plugin.configuration_digest().to_owned();
  intent.network_hosts = vec!["forge.invalid".into(), "127.0.0.1".into()];
  (root, plugin, intent)
}

#[tokio::test]
async fn changed_provider_configuration_cannot_redirect_an_accepted_delivery() {
  let (root, plugin, intent) = fixture();
  let original_digest = plugin.configuration_digest().to_owned();
  let path = root.path().join("github-plugin.toml");
  let config = fs::read_to_string(&path)
    .unwrap()
    .replace("name = \"repository\"", "name = \"other-repository\"");
  write_private(&path, config.as_bytes());
  let replacement = GithubPlugin::load(root.path()).unwrap();
  assert_ne!(replacement.configuration_digest(), original_digest);
  let request = Request {
    protocol_version: 1,
    request_id: "pinned-provider".into(),
    command: Command::Publish(intent),
  };
  assert!(matches!(
    replacement.execute(&request, CancellationToken::new()).await,
    Outcome::Failure(Failure {
      class: FailureClass::Conflict,
      ..
    })
  ));
}
fn write_private(path: &std::path::Path, bytes: &[u8]) {
  fs::write(path, bytes).unwrap();
  fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}
async fn read_server(replies: Vec<(&'static str, serde_json::Value)>) -> (url::Url, tokio::task::JoinHandle<()>) {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let endpoint = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
  let task = tokio::spawn(async move {
    for (path, value) in replies {
      let (mut socket, _) = listener.accept().await.unwrap();
      let mut request = Vec::new();
      while !request.ends_with(b"\r\n\r\n") {
        let mut byte = [0; 1];
        socket.read_exact(&mut byte).await.unwrap();
        request.push(byte[0]);
        assert!(request.len() < 16 * 1024);
      }
      let request = String::from_utf8(request).unwrap();
      assert!(
        request.starts_with(&format!("GET {path}")),
        "observation cannot write or select another repository"
      );
      assert!(
        request
          .to_ascii_lowercase()
          .contains("authorization: bearer private-fixture-token")
      );
      let body = serde_json::to_vec(&value).unwrap();
      socket
        .write_all(
          format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
          )
          .as_bytes(),
        )
        .await
        .unwrap();
      socket.write_all(&body).await.unwrap();
    }
  });
  (endpoint, task)
}

#[tokio::test]
async fn observes_the_existing_exact_candidate_and_stable_review_without_writes() {
  let (_root, mut plugin, intent) = fixture();
  let marker = format!(
    "<!-- octacity-delivery:v1 {} {} {} -->",
    "a".repeat(64),
    "c".repeat(64),
    "b".repeat(64)
  );
  let (endpoint, served) = read_server(vec![
    (
      "/repos/owner/repository/git/ref/heads/main",
      serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":"1".repeat(40)}}),
    ),
    (
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      serde_json::json!({"ref":"refs/heads/review/accepted-candidate","object":{"type":"commit","sha":"2".repeat(40)}}),
    ),
    (
      "/repos/owner/repository/pulls?",
      serde_json::json!([{"number":23,"state":"open","merged_at":null,
      "head":{"sha":"2".repeat(40),"ref":"review/accepted-candidate","repo":{"full_name":"OWNER/Repository"}},
      "base":{"sha":"1".repeat(40),"ref":"main","repo":{"full_name":"OWNER/Repository"}},"title":intent.review.title,"body":format!("{}\n\n{}",intent.review.summary,marker)}]),
    ),
  ])
  .await;
  // Network-boundary fixture injection; installed configuration still rejects cleartext URLs.
  plugin.config.api_base = endpoint;
  let request = Request {
    protocol_version: 1,
    request_id: "observe-existing".into(),
    command: Command::Observe(intent),
  };
  let result = plugin.execute(&request, CancellationToken::new()).await;
  let Outcome::Observed(receipt) = result else {
    panic!("exact existing publication must be observed: {result:?}")
  };
  assert_eq!(receipt.remote_head, "2".repeat(40));
  assert_eq!(receipt.review.as_ref().unwrap().identity, "23");
  assert_eq!(receipt.review.as_ref().unwrap().state, ReviewState::Open);
  assert_eq!(receipt.delivery_id, "a".repeat(64));
  served.await.unwrap();
}

#[tokio::test]
async fn observation_requires_repair_when_owned_review_metadata_has_changed() {
  let (_root, mut plugin, intent) = fixture();
  let (endpoint, served) = read_server(vec![
    (
      "/repos/owner/repository/git/ref/heads/main",
      serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":"1".repeat(40)}}),
    ),
    (
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":"2".repeat(40)}}),
    ),
    (
      "/repos/owner/repository/pulls?",
      serde_json::json!([{"number":23,"state":"open","merged_at":null,"title":"changed externally",
      "head":{"sha":"2".repeat(40),"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
      "base":{"sha":"1".repeat(40),"ref":"main","repo":{"full_name":"owner/repository"}},"body":api::marker(&intent)}]),
    ),
  ])
  .await;
  plugin.config.api_base = endpoint;
  let result = plugin
    .execute(
      &Request {
        protocol_version: 1,
        request_id: "observe-metadata".into(),
        command: Command::Observe(intent),
      },
      CancellationToken::new(),
    )
    .await;
  let response = serde_json::to_value(result).unwrap();
  assert_eq!(
    response["status"], "repair_required",
    "an owned PR with different metadata is not a completed publication"
  );
  assert_eq!(response["payload"]["review"]["identity"], "23");
  served.await.unwrap();
}

#[tokio::test]
async fn confirms_only_the_acknowledged_pr_after_its_description_is_replaced() {
  let (_root, mut plugin, intent) = fixture();
  let frame = serde_json::json!({
    "protocol_version": 4, "request_id": "confirm-original",
    "command": {"operation": "confirm_publication", "payload": {"intent": intent, "review_identity": "23"}}
  });
  let request = decode_request(&serde_json::to_vec(&frame).unwrap()).expect("numbered confirmation must be supported");
  for (number, target, head, repo, accepted) in [
    (23, "main", "2", "owner/repository", true),
    (24, "main", "2", "owner/repository", false),
    (23, "release", "2", "owner/repository", false),
    (23, "main", "3", "owner/repository", false),
    (23, "main", "2", "other/repository", false),
  ] {
    let (endpoint, served) = read_server(vec![
      ("/repos/owner/repository/git/ref/heads/main", serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":"1".repeat(40)}})),
      ("/repos/owner/repository/git/ref/heads/review/accepted-candidate", serde_json::json!({"ref":"refs/heads/review/accepted-candidate","object":{"type":"commit","sha":"2".repeat(40)}})),
      ("/repos/owner/repository/pulls/23", serde_json::json!({"number":number,"state":"open","merged_at":null,"title":"human title","body":"human description without the marker",
        "head":{"sha":head.repeat(40),"ref":"review/accepted-candidate","repo":{"full_name":repo}},
        "base":{"sha":"1".repeat(40),"ref":target,"repo":{"full_name":"owner/repository"}}})),
    ]).await;
    plugin.config.api_base = endpoint;
    let result = plugin.execute(&request, CancellationToken::new()).await;
    if accepted {
      let Outcome::Observed(receipt) = result else {
        panic!("the exact PR must be confirmed by reading: {result:?}")
      };
      assert_eq!(receipt.review.unwrap().identity, "23");
    } else {
      assert!(
        matches!(
          result,
          Outcome::Failure(Failure {
            class: FailureClass::Conflict,
            ..
          })
        ),
        "the PR must match its acknowledged scope: {result:?}"
      );
    }
    served.await.unwrap();
  }
}

#[tokio::test]
async fn confirms_the_terminal_state_of_a_numbered_pr_after_its_branch_is_deleted_or_recreated() {
  use octacity_delivery_protocol::{PUBLICATION_CONFIRMATION_PROTOCOL_VERSION, Response};

  let (_root, mut plugin, intent) = fixture();
  let request = Request {
    protocol_version: PUBLICATION_CONFIRMATION_PROTOCOL_VERSION,
    request_id: "confirm-after-branch-deletion".into(),
    command: Command::ConfirmPublication {
      intent: intent.clone(),
      review_identity: "23".into(),
    },
  };
  let merged_at = Some("2026-10-12T12:00:00Z");
  for (state, merged_at, base, current_head) in [
    ("closed", None, "1".repeat(40), None),
    ("closed", merged_at, "3".repeat(40), None),
    ("open", None, "1".repeat(40), None),
    ("closed", merged_at, "3".repeat(40), Some("4".repeat(40))),
    ("open", None, "1".repeat(40), Some("4".repeat(40))),
  ] {
    let mut replies = vec![
      (
        "GET",
        "/repos/owner/repository/git/ref/heads/main",
        200,
        serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":base}}),
      ),
      (
        "GET",
        "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
        if current_head.is_some() { 200 } else { 404 },
        current_head.as_ref().map_or(
          serde_json::Value::Null,
          |head| serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":head}}),
        ),
      ),
    ];
    let temporarily_missing = merged_at.is_some() && current_head.is_some();
    if temporarily_missing {
      let refs = replies.clone();
      replies.push(("GET", "/repos/owner/repository/pulls/23", 404, serde_json::Value::Null));
      replies.extend(refs);
    }
    replies.push((
      "GET",
      "/repos/owner/repository/pulls/23",
      200,
      serde_json::json!({"number":23,"state":state,"merged_at":merged_at,"body":"edited by a reviewer",
        "head":{"sha":"2".repeat(40),"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
        "base":{"sha":base,"ref":"main","repo":{"full_name":"owner/repository"}}}),
    ));
    let (endpoint, served) = forge_server(replies).await;
    plugin.config.api_base = endpoint;
    if temporarily_missing {
      assert_eq!(
        plugin.execute(&request, CancellationToken::new()).await,
        Outcome::Absent,
        "the live ref cannot determine the state of a temporarily unavailable numbered PR"
      );
    }
    let outcome = plugin.execute(&request, CancellationToken::new()).await;
    match (state, merged_at, current_head) {
      ("closed", None, _) | ("open", None, Some(_)) => assert_eq!(outcome, failure(FailureClass::Conflict)),
      ("closed", Some(_), _) => {
        let Outcome::Observed(receipt) = &outcome else {
          panic!("the merged PR must be observable: {outcome:?}")
        };
        assert_eq!(receipt.remote_head, intent.candidate_revision);
        assert_eq!(receipt.review.as_ref().unwrap().state, ReviewState::MergedExternally);
        let response = Response {
          protocol_version: request.protocol_version,
          request_id: request.request_id.clone(),
          outcome,
        };
        response.validate_for(&request).unwrap();
      }
      _ => assert_eq!(outcome, Outcome::Absent),
    }
    served.await.unwrap();
  }
}

#[tokio::test]
async fn externally_merged_review_remains_observable_after_the_base_advances() {
  let (_root, mut plugin, intent) = fixture();
  let (endpoint, served) = read_server(vec![
    ("/repos/owner/repository/git/ref/heads/main", serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":"3".repeat(40)}})),
    ("/repos/owner/repository/git/ref/heads/review/accepted-candidate", serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":"2".repeat(40)}})),
    ("/repos/owner/repository/pulls?", serde_json::json!([{"number":23,"state":"closed","merged_at":"2026-10-12T12:00:00Z","title":intent.review.title,
      "head":{"sha":"2".repeat(40),"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
      "base":{"sha":"3".repeat(40),"ref":"main","repo":{"full_name":"owner/repository"}},"body":format!("{}\n\n{}",intent.review.summary,api::marker(&intent))}])),
  ]).await;
  plugin.config.api_base = endpoint;
  let request = Request {
    protocol_version: 1,
    request_id: "observe-merged".into(),
    command: Command::Observe(intent.clone()),
  };
  let result = plugin.execute(&request, CancellationToken::new()).await;
  let Outcome::Observed(receipt) = result else {
    served.abort();
    panic!("an external merge is a fact, not a changed-base publication conflict: {result:?}")
  };
  assert_eq!(receipt.review.as_ref().unwrap().state, ReviewState::MergedExternally);
  assert_eq!(receipt.review.as_ref().unwrap().base, "3".repeat(40));
  assert_eq!(receipt.base_revision, intent.base_revision);
  octacity_delivery_protocol::Response {
    protocol_version: 1,
    request_id: request.request_id.clone(),
    outcome: Outcome::Observed(receipt),
  }
  .validate_for(&request)
  .unwrap();
  served.await.unwrap();
}

fn git(directory: &std::path::Path, args: &[&str]) -> String {
  let output = std::process::Command::new("/usr/bin/git")
    .current_dir(directory)
    .args(["-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid"])
    .args(args)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "fixture git failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn captured_candidate(root: &std::path::Path, plugin: &mut GithubPlugin, intent: &mut DeliveryIntent) {
  let remote = root.join("remote.git");
  fs::create_dir(&remote).unwrap();
  git(&remote, &["init", "--bare", "--initial-branch=main"]);
  let source = root.join("source");
  fs::create_dir(&source).unwrap();
  git(&source, &["init", "--initial-branch=main"]);
  git(
    &source,
    &["commit", "--allow-empty", "-m", "history before the admitted base"],
  );
  fs::write(source.join("README.md"), "base\n").unwrap();
  git(&source, &["add", "."]);
  git(&source, &["commit", "-m", "base"]);
  intent.base_revision = git(&source, &["rev-parse", "HEAD"]);
  git(&source, &["push", remote.to_str().unwrap(), "HEAD:refs/heads/main"]);
  fs::write(source.join("README.md"), "accepted candidate\n").unwrap();
  git(&source, &["add", "."]);
  git(&source, &["commit", "-m", "accepted candidate"]);
  intent.candidate_revision = git(&source, &["rev-parse", "HEAD"]);
  let base = intent.base_revision.clone();
  capture_artifacts(&source, plugin, intent, &base);
  // A local forge boundary exercises real Git without permitting file remotes in installed configuration.
  plugin
    .config
    .repositories
    .get_mut(&intent.repository.repository_locator)
    .unwrap()
    .remote = url::Url::from_file_path(&remote).unwrap().to_string();
}

fn capture_artifacts(source: &Path, plugin: &GithubPlugin, intent: &mut DeliveryIntent, parent: &str) {
  let scratch = tempfile::tempdir_in(source.parent().unwrap()).unwrap();
  let bundle_path = scratch.path().join("candidate.bundle");
  git(
    source,
    &[
      "bundle",
      "create",
      bundle_path.to_str().unwrap(),
      "HEAD",
      &format!("^{}", intent.base_revision),
    ],
  );
  let bundle = fs::read(bundle_path).unwrap();
  intent.bundle.sha256 = hex::encode(Sha256::digest(&bundle));
  intent.bundle.size_bytes = bundle.len() as u64;
  let content = fs::read(source.join("README.md")).unwrap();
  let changed = serde_json::json!([{"status":"M","path":"README.md","old_mode":"100644","new_mode":"100644",
    "content_sha256":hex::encode(Sha256::digest(content))}]);
  let manifest: octacity_protocol::CapturedChangeSetManifestV1 = serde_json::from_value(serde_json::json!({
    "format_version":1,"base_revision":parent,"candidate_revision":intent.candidate_revision,
    "node_attempt_id":"accepted-attempt","capture_tool":{"identity":"capture","version":"1","sha256":"f".repeat(64)},
    "changed_paths":changed,
    "cumulative_changes":{"base_revision":intent.base_revision,"changed_paths":changed},
    "bundle":{"name":"change-set.bundle","size_bytes":bundle.len(),"sha256":intent.bundle.sha256}
  }))
  .unwrap();
  let mut bytes = serde_json::to_vec(&manifest).unwrap();
  bytes.push(b'\n');
  intent.manifest.sha256 = hex::encode(Sha256::digest(&bytes));
  intent.changeset_digest = intent.manifest.sha256.clone();
  intent.manifest.size_bytes = bytes.len() as u64;
  for (handle, bytes) in [(&intent.bundle.handle, bundle), (&intent.manifest.handle, bytes)] {
    write_private(
      &plugin
        .config
        .input_directory
        .join(format!("{}.bin", hex::encode(Sha256::digest(handle)))),
      &bytes,
    );
  }
}

#[tokio::test]
async fn publication_accepts_retained_bundles_with_multiple_prerequisites() {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  let source = root.path().join("source");
  git(&source, &["switch", "-c", "side", "HEAD~2"]);
  git(&source, &["commit", "--allow-empty", "-m", "shared side history"]);
  git(&source, &["switch", "main"]);
  git(&source, &["merge", "--no-ff", "side", "-m", "merge side history"]);
  let parent = git(&source, &["rev-parse", "HEAD"]);
  fs::write(source.join("README.md"), "accepted after the merge\n").unwrap();
  git(&source, &["commit", "-am", "accepted candidate after merge"]);
  intent.candidate_revision = git(&source, &["rev-parse", "HEAD"]);
  capture_artifacts(&source, &plugin, &mut intent, &parent);

  let (endpoint, served) = read_server(vec![
    (
      "/repos/owner/repository/git/ref/heads/main",
      serde_json::json!({"ref":intent.target.base_reference,"object":{"type":"commit","sha":intent.base_revision}}),
    ),
    (
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":intent.candidate_revision}}),
    ),
    (
      "/repos/owner/repository/pulls?",
      serde_json::json!([{"number":23,"state":"open","merged_at":null,"title":intent.review.title,
        "head":{"sha":intent.candidate_revision,"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
        "base":{"sha":intent.base_revision,"ref":"main","repo":{"full_name":"owner/repository"}},
        "body":format!("{}\n\n{}",intent.review.summary,api::marker(&intent))}]),
    ),
  ])
  .await;
  plugin.config.api_base = endpoint;
  let expected = intent.candidate_revision.clone();
  let outcome = plugin
    .execute(
      &Request {
        protocol_version: 1,
        request_id: "multiple-bundle-prerequisites".into(),
        command: Command::Publish(intent),
      },
      CancellationToken::new(),
    )
    .await;
  let Outcome::Observed(receipt) = outcome else {
    panic!("valid retained bundle must qualify for publication: {outcome:?}");
  };
  assert_eq!(receipt.remote_head, expected);
  served.await.unwrap();
}

#[tokio::test]
async fn publication_uses_only_its_installed_private_directory_for_git_scratch() {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  let observation = root.path().join("scratch-location");
  let git = root.path().join("git-scratch-probe");
  let quoted = observation.to_str().unwrap().replace('\'', "'\\''");
  let script = format!("#!/bin/sh\npwd > '{quoted}'\nexit 1\n");
  fs::write(&git, script.as_bytes()).unwrap();
  fs::set_permissions(&git, fs::Permissions::from_mode(0o700)).unwrap();
  plugin.config.git_path = git;
  plugin.config.git_sha256 = hex::encode(Sha256::digest(script.as_bytes()));
  let request = Request {
    protocol_version: 1,
    request_id: "private-publication-scratch".into(),
    command: Command::Publish(intent),
  };
  let result = plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(result, Outcome::Failure(ref failure) if failure.class == FailureClass::Conflict));
  let observed = std::path::PathBuf::from(fs::read_to_string(observation).unwrap().trim());
  assert!(
    observed.starts_with(plugin.config.input_directory.canonicalize().unwrap()),
    "publication must work without a writable system temporary directory: {observed:?}"
  );
  assert!(
    !observed.exists(),
    "a rejected publication must remove its private scratch"
  );
  assert_eq!(fs::read_dir(&plugin.config.input_directory).unwrap().count(), 2);
}

async fn forge_server(
  replies: Vec<(&'static str, &'static str, u16, serde_json::Value)>,
) -> (url::Url, tokio::task::JoinHandle<()>) {
  forge_server_before_reply(replies, || {}).await
}

async fn forge_server_before_reply(
  replies: Vec<(&'static str, &'static str, u16, serde_json::Value)>,
  mut before_reply: impl FnMut() + Send + 'static,
) -> (url::Url, tokio::task::JoinHandle<()>) {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let endpoint = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
  let task = tokio::spawn(async move {
    let mut stalled_body = None;
    for (method, path, status, value) in replies {
      let (mut socket, _) = listener.accept().await.unwrap();
      let mut bytes = Vec::new();
      while !bytes.ends_with(b"\r\n\r\n") {
        let mut b = [0];
        socket.read_exact(&mut b).await.unwrap();
        bytes.push(b[0]);
        assert!(bytes.len() < 16 * 1024);
      }
      let headers = String::from_utf8(bytes).unwrap();
      assert!(
        headers.starts_with(&format!("{method} {path}")),
        "unexpected forge operation: {headers}"
      );
      assert!(
        headers
          .to_ascii_lowercase()
          .contains("authorization: bearer private-fixture-token")
      );
      let size: usize = headers
        .lines()
        .find_map(|line| {
          line
            .to_ascii_lowercase()
            .strip_prefix("content-length: ")
            .and_then(|size| size.parse().ok())
        })
        .unwrap_or(0);
      let mut body = vec![0; size];
      socket.read_exact(&mut body).await.unwrap();
      if method == "POST" {
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        if path.contains("/comments") {
          assert_eq!(json, value["expected_request"]);
        } else {
          assert_eq!(json["head"], "review/accepted-candidate");
          assert_eq!(json["base"], "main");
          assert_eq!(json["title"], "Accepted candidate");
          assert!(json.get("merge").is_none());
        }
      }
      let retry_after = value["retry_after"]
        .as_str()
        .map(str::to_owned)
        .or_else(|| value["retry_after_seconds"].as_u64().map(|seconds| seconds.to_string()));
      let extra_headers = retry_after.map_or_else(String::new, |value| format!("Retry-After: {value}\r\n"));
      let quota_headers = value["rate_limit_reset"].as_str().map_or_else(String::new, |reset| {
        format!("X-RateLimit-Remaining: 0\r\nX-RateLimit-Reset: {reset}\r\n")
      });
      let body = if value.is_null() {
        Vec::new()
      } else {
        serde_json::to_vec(&value).unwrap()
      };
      before_reply();
      socket.write_all(format!("HTTP/1.1 {status} Fixture\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra_headers}{quota_headers}Connection: close\r\n\r\n", body.len()).as_bytes()).await.unwrap();
      if value["stall_body"] == true {
        stalled_body = Some(socket);
      } else {
        socket.write_all(&body).await.unwrap();
      }
    }
    drop(stalled_body);
  });
  (endpoint, task)
}

#[tokio::test]
async fn an_empty_create_response_still_checkpoints_the_exact_observed_review() {
  captured_publication(PublicationReply::EmptyAcknowledgment, None).await;
}
#[tokio::test]
async fn an_empty_pull_list_after_create_allows_read_only_recovery() {
  captured_publication(PublicationReply::DelayedReview, None).await;
}
#[tokio::test]
async fn hosted_create_returns_an_acknowledgment_before_reading_the_pr() {
  captured_publication(PublicationReply::SeparateAcknowledgment, None).await;
}

#[tokio::test]
async fn hosted_create_retains_the_returned_number_and_confirms_a_replaced_description() {
  captured_publication(PublicationReply::NumberedAcknowledgment, None).await;
}

#[tokio::test]
async fn hosted_create_confirms_the_pr_within_the_original_budget_when_the_optional_number_stalls() {
  tokio::time::timeout(
    Duration::from_secs(5),
    captured_publication(PublicationReply::StalledAcknowledgment, None),
  )
  .await
  .expect("the successful POST must leave time for read-only confirmation");
}

#[tokio::test]
async fn initial_publication_reads_preserve_the_provider_retry_hint() {
  for status in [429, 503] {
    assert_eq!(
      initial_publication_read_failure(status, "2").await.retry_after_millis,
      Some(2000)
    );
  }
}

#[tokio::test]
async fn publication_keeps_http_date_and_long_retry_delays_on_service_unavailable() {
  assert_eq!(
    initial_publication_read_failure(503, "7200").await.retry_after_millis,
    Some(7_200_000)
  );
  let date = (chrono::Utc::now() + chrono::TimeDelta::minutes(2))
    .format("%a, %d %b %Y %H:%M:%S GMT")
    .to_string();
  let delay = initial_publication_read_failure(503, &date)
    .await
    .retry_after_millis
    .unwrap();
  assert!((110_000..=120_000).contains(&delay), "HTTP-date yielded {delay} ms");
  assert_eq!(
    initial_publication_read_failure(503, "unknown")
      .await
      .retry_after_millis,
    None
  );
}

async fn initial_publication_read_failure(status: u16, retry_after: &str) -> Failure {
  let failure = publication_read_failure(status, serde_json::json!({"retry_after":retry_after}), true).await;
  assert_eq!(
    failure.class,
    FailureClass::Transient,
    "HTTP {status} with Retry-After: {retry_after}"
  );
  failure
}

#[tokio::test]
async fn invalid_quota_reset_does_not_discard_a_valid_retry_after() {
  for status in [429, 503] {
    let failure = publication_read_failure(
      status,
      serde_json::json!({
        "retry_after":"2", "rate_limit_reset":"invalid"
      }),
      true,
    )
    .await;
    assert_eq!(
      failure,
      Failure {
        class: FailureClass::Transient,
        retry_after_millis: Some(2000)
      }
    );
  }
}

#[tokio::test]
async fn legacy_host_does_not_receive_a_retry_delay_outside_its_wire_range() {
  let failure = publication_read_failure(503, serde_json::json!({"retry_after":"7200"}), false).await;
  assert_eq!(
    failure,
    Failure {
      class: FailureClass::Permanent,
      retry_after_millis: None
    }
  );
}

async fn publication_read_failure(status: u16, headers: serde_json::Value, recovery_details: bool) -> Failure {
  let (_root, mut plugin, intent) = fixture();
  let (endpoint, served) = forge_server(vec![(
    "GET",
    "/repos/owner/repository/git/ref/heads/main",
    status,
    headers,
  )])
  .await;
  plugin.config.api_base = endpoint;
  let request = Request {
    protocol_version: 1,
    request_id: "throttled-publication-read".into(),
    command: Command::Observe(intent),
  };
  let outcome = plugin
    .execute_delivery(
      &request,
      CancellationToken::new(),
      DeliveryExecution {
        recovery_details,
        ..Default::default()
      },
    )
    .await;
  served.await.unwrap();
  octacity_delivery_protocol::Response {
    protocol_version: request.protocol_version,
    request_id: request.request_id.clone(),
    outcome: outcome.clone(),
  }
  .validate_for(&request)
  .unwrap();
  let Outcome::Failure(failure) = outcome else {
    panic!("expected a transient response, got {outcome:?}");
  };
  failure
}
#[tokio::test]
async fn a_lost_git_push_reply_is_transient_and_replay_repairs_the_same_branch() {
  captured_publication(
    PublicationReply::LostPush {
      write_ack: false,
      recovery_details: false,
    },
    None,
  )
  .await;
}

#[tokio::test]
async fn a_lost_git_push_reply_qualifies_retry_before_pr_creation_in_hosted_delivery() {
  captured_publication(
    PublicationReply::LostPush {
      write_ack: true,
      recovery_details: true,
    },
    None,
  )
  .await;
}

#[tokio::test]
async fn a_lost_git_push_reply_can_retry_before_pr_creation_without_separate_acknowledgment() {
  captured_publication(
    PublicationReply::LostPush {
      write_ack: false,
      recovery_details: true,
    },
    None,
  )
  .await;
}

#[tokio::test]
async fn hosted_publication_keeps_git_output_when_a_helper_holds_the_pipe_open() {
  use std::time::Duration;

  const FIXTURE: &str = "OCTACITY_GITHUB_HELD_GIT_PIPE_FIXTURE";
  if std::env::var_os(FIXTURE).is_some() {
    let wrapper = br#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = rev-parse ]; then
    /usr/bin/git "$@" || exit $?
    /bin/sleep 30 &
    exit 0
  fi
done
exec /usr/bin/git "$@"
"#;
    captured_publication(PublicationReply::EmptyAcknowledgment, Some(wrapper)).await;
    return;
  }

  let group = processkit::ProcessGroup::new().unwrap();
  let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
  command
    .args([
      "--exact",
      "tests::hosted_publication_keeps_git_output_when_a_helper_holds_the_pipe_open",
    ])
    .env(FIXTURE, "1")
    .env(DELIVERY_HOST_CONTAINS_PROCESSES_ENV, "1");
  let mut adapter = group.spawn(command).unwrap();
  let status = tokio::time::timeout(Duration::from_secs(15), adapter.wait()).await;
  drop(group);
  if status.is_err() {
    tokio::time::timeout(Duration::from_secs(2), adapter.wait())
      .await
      .expect("the test process group must stop after timeout")
      .unwrap();
  }
  assert!(
    status
      .expect("publication must finish while the helper still holds the pipe")
      .unwrap()
      .success()
  );
}

#[tokio::test]
async fn hosted_publication_stops_git_when_the_adapter_is_force_killed() {
  use std::{path::Path, time::Duration};

  const FIXTURE: &str = "OCTACITY_GITHUB_GIT_GROUP_FIXTURE";
  if let Some(directory) = std::env::var_os(FIXTURE) {
    let directory = Path::new(&directory);
    let plugin = GithubPlugin::load(directory).unwrap();
    let request = decode_request(&fs::read(directory.join("request.json")).unwrap()).unwrap();
    plugin.execute(&request, CancellationToken::new()).await;
    return;
  }

  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  let git_path = root.path().join("guarded-git");
  let quote = |path: &Path| path.to_str().unwrap().replace('\'', "'\\''");
  let script = format!(
    r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = fetch ]; then
    : > '{}'
    /bin/sleep 1
    : > '{}'
    exit 0
  fi
done
exec /usr/bin/git "$@"
"#,
    quote(&root.path().join("git-started")),
    quote(&root.path().join("git-finished")),
  );
  fs::write(&git_path, &script).unwrap();
  fs::set_permissions(&git_path, fs::Permissions::from_mode(0o700)).unwrap();
  let config_path = root.path().join("github-plugin.toml");
  let config = fs::read_to_string(&config_path).unwrap();
  let config = config.replace("/usr/bin/git", git_path.to_str().unwrap()).replace(
    &plugin.config.git_sha256,
    &hex::encode(Sha256::digest(script.as_bytes())),
  );
  write_private(&config_path, config.as_bytes());
  intent.configuration_digest = GithubPlugin::load(root.path())
    .unwrap()
    .configuration_digest()
    .to_owned();
  let request = Request {
    protocol_version: 1,
    request_id: "hosted-git".into(),
    command: Command::Publish(intent),
  };
  write_private(
    &root.path().join("request.json"),
    &serde_json::to_vec(&request).unwrap(),
  );

  let group = processkit::ProcessGroup::new().unwrap();
  let mut command = tokio::process::Command::new(std::env::current_exe().unwrap());
  command
    .args([
      "--exact",
      "tests::hosted_publication_stops_git_when_the_adapter_is_force_killed",
    ])
    .env(FIXTURE, root.path())
    .env("OCTACITY_DELIVERY_HOST_CONTAINS_PROCESSES", "1");
  let mut adapter = group.spawn(command).unwrap();
  tokio::time::timeout(Duration::from_secs(8), async {
    while !root.path().join("git-started").exists() {
      assert!(
        adapter.try_wait().unwrap().is_none(),
        "adapter exited before starting Git"
      );
      tokio::time::sleep(Duration::from_millis(5)).await;
    }
  })
  .await
  .unwrap();
  group.kill_all().unwrap();
  assert!(!adapter.wait().await.unwrap().success());
  tokio::time::sleep(Duration::from_millis(1200)).await;
  assert!(
    !root.path().join("git-finished").exists(),
    "Git completed after its hosting adapter was killed"
  );
}

#[tokio::test]
async fn publication_reports_that_fetching_the_base_exhausted_its_budget() {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  let guarded = root.path().join("stalled-fetch");
  let fetching = root.path().join("fetching");
  let quoted = fetching.to_str().unwrap().replace('\'', "'\\''");
  let script = format!(
    r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = fetch ]; then : > '{quoted}'; exec /bin/sleep 15; fi
done
exec /usr/bin/git "$@"
"#
  );
  fs::write(&guarded, &script).unwrap();
  fs::set_permissions(&guarded, fs::Permissions::from_mode(0o700)).unwrap();
  plugin.config.git_path = guarded;
  plugin.config.git_sha256 = hex::encode(Sha256::digest(script.as_bytes()));
  let request = Request {
    protocol_version: 1,
    request_id: "stalled-base-fetch".into(),
    command: Command::Publish(intent),
  };
  let cancellation = CancellationToken::new();
  let result = tokio::time::timeout(std::time::Duration::from_secs(5), async {
    let interrupt = async {
      while !fetching.exists() {
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
      }
      cancellation.cancel();
    };
    let (result, ()) = tokio::join!(
      plugin.execute_delivery(
        &request,
        cancellation.clone(),
        DeliveryExecution {
          report_interruption: true,
          ..Default::default()
        }
      ),
      interrupt,
    );
    result
  })
  .await
  .expect("the adapter should report the failed request before the host terminates it");
  let wire = serde_json::to_value(result).unwrap();
  assert_eq!(wire["payload"]["class"], serde_json::json!({"timeout": "fetch_base"}));
  assert_eq!(
    fs::read_dir(&plugin.config.input_directory).unwrap().count(),
    2,
    "timeout must remove the scratch used by Git"
  );
}

#[tokio::test]
async fn publication_observation_reports_the_ref_read_that_timed_out() {
  let (_root, mut plugin, intent) = fixture();
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  plugin.config.api_base = format!("http://{}/", listener.local_addr().unwrap()).parse().unwrap();
  let base = intent.base_revision.clone();
  let cancellation = CancellationToken::new();
  let interrupt = cancellation.clone();
  let forge = tokio::spawn(async move {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut request = vec![];
    while !request.ends_with(b"\r\n\r\n") {
      request.push(socket.read_u8().await.unwrap());
    }
    assert!(request.starts_with(b"GET /repos/owner/repository/git/ref/heads/main "));
    let body = serde_json::json!({"ref": "refs/heads/main", "object": {"type": "commit", "sha": base}}).to_string();
    socket
      .write_all(
        format!(
          "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
          body.len()
        )
        .as_bytes(),
      )
      .await
      .unwrap();
    drop(socket);
    let (mut socket, _) = listener.accept().await.unwrap();
    request.clear();
    while !request.ends_with(b"\r\n\r\n") {
      request.push(socket.read_u8().await.unwrap());
    }
    assert!(request.starts_with(b"GET /repos/owner/repository/git/ref/heads/review/accepted-candidate "));
    interrupt.cancel();
    // Keep the response pending until the client closes it on interruption.
    let mut byte = [0];
    assert_eq!(socket.read(&mut byte).await.unwrap(), 0);
  });
  let request = Request {
    protocol_version: 1,
    request_id: "stalled-candidate-ref".into(),
    command: Command::Observe(intent),
  };
  let outcome = tokio::time::timeout(
    std::time::Duration::from_secs(5),
    plugin.execute_delivery(
      &request,
      cancellation,
      DeliveryExecution {
        report_interruption: true,
        ..Default::default()
      },
    ),
  )
  .await
  .unwrap();
  assert_eq!(
    outcome,
    failure(FailureClass::Timeout(PublicationPhase::ReadCandidateRef))
  );
  tokio::time::timeout(std::time::Duration::from_secs(2), forge)
    .await
    .unwrap()
    .unwrap();
}

enum PublicationReply {
  EmptyAcknowledgment,
  DelayedReview,
  SeparateAcknowledgment,
  NumberedAcknowledgment,
  StalledAcknowledgment,
  LostPush { write_ack: bool, recovery_details: bool },
}

async fn captured_publication(reply: PublicationReply, git_wrapper: Option<&[u8]>) {
  let lose_push_response = matches!(reply, PublicationReply::LostPush { .. });
  let stall_body = matches!(reply, PublicationReply::StalledAcknowledgment);
  let separate_write_ack = matches!(
    reply,
    PublicationReply::SeparateAcknowledgment
      | PublicationReply::NumberedAcknowledgment
      | PublicationReply::StalledAcknowledgment
      | PublicationReply::LostPush { write_ack: true, .. }
  );
  // The host negotiates recovery details even when the manifest uses complete receipts.
  let recovery_details = matches!(
    reply,
    PublicationReply::DelayedReview
      | PublicationReply::LostPush {
        recovery_details: true,
        ..
      }
  );
  let post_returns_number = lose_push_response || matches!(reply, PublicationReply::NumberedAcknowledgment);
  let confirm_by_number = separate_write_ack && post_returns_number;
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  // Trusted executable boundary: refuse to see candidate bytes in a publicly
  // traversable quarantine. Installed Git is still pinned by its exact digest.
  let guarded = root.path().join("guarded-git");
  let script = br#"#!/bin/sh
case "$(/usr/bin/uname -s)" in
  Darwin) mode=$(/usr/bin/stat -f '%Lp' .);;
  *) mode=$(/usr/bin/stat -c '%a' .);;
esac
[ "$mode" = 700 ] || exit 74
for arg in "$@"; do
  if [ "$arg" = push ]; then
    [ "$(/usr/bin/git --git-dir=repository.git rev-parse --is-shallow-repository)" = true ] || exit 75
    if /usr/bin/git --git-dir=repository.git cat-file -e refs/octacity/base^ 2>/dev/null; then exit 75; fi
  fi
done
exec /usr/bin/git "$@"
"#;
  let script = git_wrapper.unwrap_or(if lose_push_response {
    b"#!/bin/sh\nfor arg in \"$@\"; do if [ \"$arg\" = push ]; then /usr/bin/git \"$@\" || exit 128; exit 128; fi; done\nexec /usr/bin/git \"$@\"\n".as_slice()
  } else {
    script.as_slice()
  });
  fs::write(&guarded, script).unwrap();
  fs::set_permissions(&guarded, fs::Permissions::from_mode(0o700)).unwrap();
  plugin.config.git_path = guarded;
  plugin.config.git_sha256 = hex::encode(Sha256::digest(script));
  let base = serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":intent.base_revision}});
  let candidate = serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":intent.candidate_revision}});
  let review = serde_json::json!({"number":23,"state":"open","merged_at":null,
    "html_url":"https://untrusted.invalid/other/repository/pull/90",
    "head":{"sha":intent.candidate_revision,"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
    "base":{"sha":intent.base_revision,"ref":"main","repo":{"full_name":"owner/repository"}},
    "title":intent.review.title,"body":format!("{}\n\n{}",intent.review.summary,api::marker(&intent))});
  let mut replies = vec![
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base.clone()),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      404,
      serde_json::json!({}),
    ),
  ];
  if lose_push_response {
    replies.extend([
      ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base.clone()),
      (
        "GET",
        "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
        200,
        candidate.clone(),
      ),
      ("GET", "/repos/owner/repository/pulls?", 200, serde_json::json!([])),
    ]);
  }
  replies.extend([
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base.clone()),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate.clone(),
    ),
    ("GET", "/repos/owner/repository/pulls?", 200, serde_json::json!([])),
    (
      "POST",
      "/repos/owner/repository/pulls",
      201,
      if stall_body {
        serde_json::json!({"stall_body": true})
      } else if post_returns_number {
        review.clone()
      } else {
        serde_json::Value::Null
      },
    ),
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate,
    ),
    (
      "GET",
      if confirm_by_number {
        "/repos/owner/repository/pulls/23"
      } else {
        "/repos/owner/repository/pulls?"
      },
      200,
      if confirm_by_number {
        let mut edited = review;
        edited["body"] = serde_json::json!("Replaced by the reviewer");
        edited
      } else {
        serde_json::json!([review])
      },
    ),
  ]);
  if matches!(reply, PublicationReply::DelayedReview) {
    let after_create = replies.len() - 3;
    replies.extend_from_within(after_create..);
    replies[after_create + 2].3 = serde_json::json!([]);
  }
  let (endpoint, served) = forge_server(replies).await;
  plugin.config.api_base = endpoint;
  let request = Request {
    protocol_version: 1,
    request_id: "publish-accepted".into(),
    command: Command::Publish(intent.clone()),
  };
  if lose_push_response {
    let ambiguous = plugin
      .execute_delivery(
        &request,
        CancellationToken::new(),
        DeliveryExecution {
          separate_write_ack,
          recovery_details,
          ..Default::default()
        },
      )
      .await;
    let Outcome::Failure(failure) = ambiguous else {
      panic!("a lost Git acknowledgment must stay recoverable: {ambiguous:?}");
    };
    assert_eq!(
      serde_json::to_value(failure.class).unwrap(),
      if separate_write_ack || recovery_details {
        "before_write_transient"
      } else {
        "transient"
      }
    );
    assert_eq!(
      git(
        &root.path().join("remote.git"),
        &["rev-parse", "refs/heads/review/accepted-candidate"]
      ),
      intent.candidate_revision
    );
  }
  let result = plugin
    .execute_delivery(
      &request,
      CancellationToken::new(),
      DeliveryExecution {
        separate_write_ack,
        recovery_details,
        report_interruption: stall_body,
      },
    )
    .await;
  let result = if separate_write_ack || matches!(reply, PublicationReply::DelayedReview) {
    if separate_write_ack {
      assert_eq!(
        result,
        Outcome::WriteAccepted {
          delivery_id: intent.delivery_id.clone(),
          review_identity: post_returns_number.then(|| "23".to_owned())
        }
      );
    } else {
      assert_eq!(result, failure(FailureClass::Transient));
    }
    let observe = if confirm_by_number {
      Request {
        protocol_version: octacity_delivery_protocol::PUBLICATION_CONFIRMATION_PROTOCOL_VERSION,
        command: Command::ConfirmPublication {
          intent: intent.clone(),
          review_identity: "23".into(),
        },
        ..request
      }
    } else {
      Request {
        command: Command::Observe(intent.clone()),
        ..request
      }
    };
    plugin.execute(&observe, CancellationToken::new()).await
  } else {
    result
  };
  let Outcome::Observed(receipt) = result else {
    panic!("accepted candidate must be published: {result:?}")
  };
  assert_eq!(receipt.remote_head, intent.candidate_revision);
  assert!(!serde_json::to_string(&receipt).unwrap().contains("untrusted.invalid"));
  assert_eq!(receipt.review.as_ref().unwrap().head, intent.candidate_revision);
  assert_eq!(receipt.review.unwrap().identity, "23");
  assert_eq!(
    git(
      &root.path().join("remote.git"),
      &["rev-parse", "refs/heads/review/accepted-candidate"]
    ),
    intent.candidate_revision
  );
  served.await.unwrap();
}

#[tokio::test]
async fn an_empty_repair_response_still_confirms_the_same_review_identity() {
  repair_publication(false).await;
}

#[tokio::test]
async fn hosted_repair_acknowledges_the_original_pr_before_reading_it() {
  repair_publication(true).await;
}

async fn repair_publication(separate_write_ack: bool) {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  git(
    &root.path().join("source"),
    &[
      "push",
      root.path().join("remote.git").to_str().unwrap(),
      "HEAD:refs/heads/review/accepted-candidate",
    ],
  );
  let base = serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":intent.base_revision}});
  let candidate = serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":intent.candidate_revision}});
  let old = serde_json::json!({"number":23,"state":"open","merged_at":null,"title":"edited outside the factory",
    "head":{"sha":intent.candidate_revision,"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
    "base":{"sha":intent.base_revision,"ref":"main","repo":{"full_name":"owner/repository"}},"body":api::marker(&intent)});
  let mut repaired = old.clone();
  repaired["title"] = serde_json::json!(intent.review.title);
  repaired["body"] = serde_json::json!(format!("{}\n\n{}", intent.review.summary, api::marker(&intent)));
  let (endpoint, served) = forge_server(vec![
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base.clone()),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate.clone(),
    ),
    ("GET", "/repos/owner/repository/pulls?", 200, serde_json::json!([old])),
    (
      "PATCH",
      "/repos/owner/repository/pulls/23",
      200,
      serde_json::Value::Null,
    ),
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate,
    ),
    (
      "GET",
      "/repos/owner/repository/pulls?",
      200,
      serde_json::json!([repaired]),
    ),
  ])
  .await;
  plugin.config.api_base = endpoint;
  let request = Request {
    protocol_version: 1,
    request_id: "repair-metadata".into(),
    command: Command::Publish(intent.clone()),
  };
  let result = plugin
    .execute_delivery(
      &request,
      CancellationToken::new(),
      DeliveryExecution {
        separate_write_ack,
        ..Default::default()
      },
    )
    .await;
  let result = if separate_write_ack {
    assert_eq!(
      result,
      Outcome::WriteAccepted {
        delivery_id: intent.delivery_id.clone(),
        review_identity: Some("23".into()),
      }
    );
    let read = Request {
      command: Command::Observe(intent),
      ..request
    };
    plugin.execute(&read, CancellationToken::new()).await
  } else {
    result
  };
  assert!(matches!(result,Outcome::Observed(receipt) if receipt.review.as_ref().unwrap().identity=="23"));
  tokio::time::timeout(std::time::Duration::from_secs(2), served)
    .await
    .expect("publication must repair the same review before accepting it")
    .unwrap();
}

#[tokio::test]
async fn replay_observes_the_original_review_after_an_unknown_write_response() {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  git(
    &root.path().join("source"),
    &[
      "push",
      root.path().join("remote.git").to_str().unwrap(),
      "HEAD:refs/heads/review/accepted-candidate",
    ],
  );
  let base = serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":intent.base_revision}});
  let candidate = serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":intent.candidate_revision}});
  let review = serde_json::json!({"number":23,"state":"open","merged_at":null,"title":intent.review.title,
    "head":{"sha":intent.candidate_revision,"ref":"review/accepted-candidate","repo":{"full_name":"owner/repository"}},
    "base":{"sha":intent.base_revision,"ref":"main","repo":{"full_name":"owner/repository"}},"body":format!("{}\n\n{}",intent.review.summary,api::marker(&intent))});
  let (endpoint, served) = forge_server(vec![
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base.clone()),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate.clone(),
    ),
    ("GET", "/repos/owner/repository/pulls?", 200, serde_json::json!([])),
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base.clone()),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate.clone(),
    ),
    ("GET", "/repos/owner/repository/pulls?", 200, serde_json::json!([])),
    // A gateway lost the response after accepting the write. Its next reads
    // expose the original PR; retrying POST here would fail this fixture.
    (
      "POST",
      "/repos/owner/repository/pulls",
      503,
      serde_json::json!({"message":"private upstream diagnostic"}),
    ),
    ("GET", "/repos/owner/repository/git/ref/heads/main", 200, base),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      candidate,
    ),
    (
      "GET",
      "/repos/owner/repository/pulls?",
      200,
      serde_json::json!([review]),
    ),
  ])
  .await;
  plugin.config.api_base = endpoint;
  let request = Request {
    protocol_version: 1,
    request_id: "unknown-response".into(),
    command: Command::Publish(intent),
  };
  let result = plugin.execute(&request, CancellationToken::new()).await;
  assert!(matches!(
    result,
    Outcome::Failure(Failure {
      class: FailureClass::Transient,
      ..
    })
  ));
  assert!(!format!("{result:?}").contains("private upstream"));
  let Command::Publish(intent) = request.command else {
    unreachable!();
  };
  let observation = Request {
    command: Command::Observe(intent),
    ..request
  };
  let replay = plugin.execute(&observation, CancellationToken::new()).await;
  assert!(matches!(replay,Outcome::Observed(receipt) if receipt.review.as_ref().unwrap().identity=="23"));
  tokio::time::timeout(std::time::Duration::from_secs(2), served)
    .await
    .unwrap()
    .unwrap();
}

#[tokio::test]
async fn altered_capture_bytes_and_a_conflicting_remote_head_cannot_be_published() {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  let input = plugin
    .config
    .input_directory
    .join(format!("{}.bin", hex::encode(Sha256::digest(&intent.bundle.handle))));
  let original = fs::read(&input).unwrap();
  write_private(&input, b"substituted bundle");
  let request = Request {
    protocol_version: 1,
    request_id: "altered-capture".into(),
    command: Command::Publish(intent.clone()),
  };
  assert!(matches!(
    plugin.execute(&request, CancellationToken::new()).await,
    Outcome::Failure(Failure {
      class: FailureClass::Conflict,
      ..
    })
  ));
  write_private(&input, &original);
  let (endpoint, served) = forge_server(vec![
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/main",
      200,
      serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":intent.base_revision}}),
    ),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      200,
      serde_json::json!({"ref":intent.target.candidate_reference,"object":{"type":"commit","sha":"3".repeat(40)}}),
    ),
  ])
  .await;
  plugin.config.api_base = endpoint;
  assert!(matches!(
    plugin.execute(&request, CancellationToken::new()).await,
    Outcome::Failure(Failure {
      class: FailureClass::Conflict,
      ..
    })
  ));
  served.await.unwrap();
  let (endpoint, served) = forge_server(vec![
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/main",
      200,
      serde_json::json!({"ref":"refs/heads/main","object":{"type":"commit","sha":"3".repeat(40)}}),
    ),
    (
      "GET",
      "/repos/owner/repository/git/ref/heads/review/accepted-candidate",
      404,
      serde_json::json!({}),
    ),
  ])
  .await;
  plugin.config.api_base = endpoint;
  assert!(matches!(
    plugin.execute(&request, CancellationToken::new()).await,
    Outcome::Failure(Failure {
      class: FailureClass::Conflict,
      ..
    })
  ));
  assert!(
    !std::process::Command::new("/usr/bin/git")
      .current_dir(root.path().join("remote.git"))
      .args(["show-ref", "--verify", "refs/heads/review/accepted-candidate"])
      .output()
      .unwrap()
      .status
      .success()
  );
  served.await.unwrap();
}

#[tokio::test]
async fn git_transport_cannot_follow_a_redirect_outside_the_selected_remote() {
  let (root, mut plugin, mut intent) = fixture();
  captured_candidate(root.path(), &mut plugin, &mut intent);
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let remote = format!("http://{}/repository.git", listener.local_addr().unwrap());
  plugin
    .config
    .repositories
    .get_mut(&intent.repository.repository_locator)
    .unwrap()
    .remote = remote.clone();
  let served = tokio::spawn(async move {
    let (mut socket, _) = listener.accept().await.unwrap();
    let mut bytes = vec![];
    while !bytes.ends_with(b"\r\n\r\n") {
      let mut b = [0];
      socket.read_exact(&mut b).await.unwrap();
      bytes.push(b[0]);
      assert!(bytes.len() < 16 * 1024);
    }
    socket
      .write_all(
        format!(
          "HTTP/1.1 302 Found\r\nLocation: {remote}/unexpected-route\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        )
        .as_bytes(),
      )
      .await
      .unwrap();
    drop(socket);
    match tokio::time::timeout(std::time::Duration::from_millis(500), listener.accept()).await {
      Err(_) => false,
      Ok(Ok((mut socket, _))) => {
        let _ = socket
          .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
          .await;
        true
      }
      Ok(Err(error)) => panic!("fixture listener failed: {error}"),
    }
  });
  let result = plugin
    .execute(
      &Request {
        protocol_version: 1,
        request_id: "remote-redirect".into(),
        command: Command::Publish(intent),
      },
      CancellationToken::new(),
    )
    .await;
  assert!(matches!(result, Outcome::Failure(_)));
  assert!(
    !served.await.unwrap(),
    "a redirect cannot receive the selected remote's credential or repository query"
  );
}

#[tokio::test]
async fn actual_provider_origins_must_fit_the_frozen_network_ceiling_before_activity() {
  for missing_api in [true, false] {
    let (_root, mut plugin, mut intent) = fixture();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    plugin.config.api_base = url::Url::parse(&format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    intent.network_hosts = vec![if missing_api { "forge.invalid" } else { "127.0.0.1" }.into()];
    let result = plugin
      .execute(
        &Request {
          protocol_version: 1,
          request_id: "denied-origin".into(),
          command: Command::Observe(intent),
        },
        CancellationToken::new(),
      )
      .await;
    assert!(
      matches!(
        result,
        Outcome::Failure(Failure {
          class: FailureClass::InvalidRequest,
          ..
        })
      ),
      "every actual API/Git host must be authorized before credential or network activity: {result:?}"
    );
    assert!(
      tokio::time::timeout(std::time::Duration::from_millis(100), listener.accept())
        .await
        .is_err()
    );
  }
}
