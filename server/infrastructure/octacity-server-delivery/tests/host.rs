#![cfg(unix)]
use octacity_delivery_protocol::{Command, Failure, FailureClass, Outcome, PublicationPhase, decode_request};
use octacity_server_delivery::{DeliveryAdapterRegistry, HostFailureClass};
use sha2::{Digest as _, Sha256};
use std::{fs, os::unix::fs::PermissionsExt as _, time::Duration};
use tokio_util::sync::CancellationToken;

fn installed(script: &str) -> (tempfile::TempDir, String) {
  let root = tempfile::tempdir().unwrap();
  let dir = root.path().join("provider-plugin");
  fs::create_dir(&dir).unwrap();
  let executable = dir.join("plugin");
  fs::write(&executable, script).unwrap();
  fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
  let digest = hex::encode(Sha256::digest(script.as_bytes()));
  // The common registry accepts TOML installation metadata, not caller code.
  let toml = format!(
    "manifest_version = 1\nadapter_id = \"provider-plugin\"\nexecutable = \"plugin\"\nexecutable_sha256 = {digest:?}\n[protocol]\nmin = 1\nmax = 1\n[capabilities]\nobserve = true\npublish = true\ncancel = true\nidempotency = \"observe_before_retry\"\ncredential_class = \"delivery_write\"\nconfiguration_digest = {:?}\n",
    "e".repeat(64)
  );
  fs::write(dir.join("adapter.toml"), toml).unwrap();
  (root, digest)
}

#[tokio::test]
async fn verifies_the_profile_before_starting_the_process_and_correlates_observation() {
  let (root, digest) = installed(
    "#!/bin/sh\nIFS= read -r frame || exit 91\nprintf '%s\\n' '{\"protocol_version\":1,\"request_id\":\"request-1\",\"outcome\":{\"status\":\"absent\"}}'\n",
  );
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let adapter = registry.resolve("provider-plugin", &digest).unwrap();
  let mut request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  let Command::Publish(intent) = request.command else {
    unreachable!()
  };
  request.command = Command::Observe(intent);
  assert_eq!(
    adapter
      .execute(
        request.clone(),
        Duration::from_secs(1),
        Duration::from_millis(50),
        CancellationToken::new()
      )
      .await
      .unwrap(),
    Outcome::Absent
  );
  let Command::Observe(intent) = &mut request.command else {
    unreachable!()
  };
  intent.configuration_digest = "f".repeat(64);
  assert_eq!(
    adapter
      .execute(
        request,
        Duration::from_secs(1),
        Duration::from_millis(50),
        CancellationToken::new()
      )
      .await
      .unwrap_err()
      .class(),
    HostFailureClass::InvalidRequest
  );
}

#[tokio::test]
async fn the_publication_host_retains_only_a_timeout_diagnostic_during_shutdown() {
  let timed_out = r#"{"status":"failure","payload":{"class":{"timeout":"fetch_base"},"retry_after_millis":null}}"#;
  for (prefix, outcome, expect_phase) in [
    ("", timed_out, true),
    ("", r#"{"status":"absent"}"#, false),
    (r#"{"interrupted":"#, timed_out, false),
  ] {
    let (root, digest) = installed(&format!(
      r#"#!/bin/sh
IFS= read -r frame || exit 91
printf '%s' '{prefix}'
IFS= read -r cancel || exit 92
case "$cancel" in *'"operation":"cancel"'*) ;; *) exit 93 ;; esac
printf '%s\n' '{{"protocol_version":1,"request_id":"request-1","outcome":{outcome}}}'
"#,
    ));
    let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
    let adapter = registry.resolve("provider-plugin", &digest).unwrap();
    let mut request = decode_request(include_bytes!(
      "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
    ))
    .unwrap();
    let Command::Publish(intent) = request.command else {
      unreachable!()
    };
    request.command = Command::Observe(intent);
    let response = adapter
      .execute(
        request,
        Duration::from_millis(300),
        Duration::from_millis(500),
        CancellationToken::new(),
      )
      .await;
    if expect_phase {
      assert_eq!(
        response.unwrap(),
        Outcome::Failure(Failure {
          class: FailureClass::Timeout(PublicationPhase::FetchBase),
          retry_after_millis: None,
        })
      );
    } else {
      assert!(matches!(
        response,
        Err(octacity_server_delivery::HostError::TimedOut { .. })
      ));
    }
  }
}

#[tokio::test]
async fn publication_retains_a_correlated_write_acknowledgment_after_host_cleanup_fails() {
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  let expected = Outcome::WriteAccepted {
    delivery_id: request.command.delivery_id().to_owned(),
    review_identity: Some("23".into()),
  };
  let response = serde_json::to_string(&octacity_delivery_protocol::Response {
    protocol_version: request.protocol_version,
    request_id: request.request_id.clone(),
    outcome: expected.clone(),
  })
  .unwrap();
  for after_response in [
    "exit 92",
    "/bin/sleep 10",
    "printf '%s\\n' 'unexpected trailing output'",
    "/bin/dd if=/dev/zero bs=1024 count=128 1>&2 2>/dev/null",
  ] {
    for before_response in [
      "",
      "IFS= read -r cancel || exit 93\ncase \"$cancel\" in *'\"operation\":\"cancel\"'*) ;; *) exit 94 ;; esac",
    ] {
      let (root, digest) = installed(&format!(
        "#!/bin/sh\nIFS= read -r frame || exit 91\n{before_response}\nprintf '%s\\n' '{response}'\n{after_response}\n"
      ));
      let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
      assert_eq!(
        registry
          .resolve("provider-plugin", &digest)
          .unwrap()
          .execute(
            request.clone(),
            Duration::from_secs(1),
            Duration::from_millis(100),
            CancellationToken::new(),
          )
          .await
          .unwrap(),
        expected,
        "fully received acknowledgment must survive {after_response}, even after {before_response:?}"
      );
    }
  }
}

#[tokio::test]
async fn publication_retains_a_pre_write_timeout_from_the_negotiated_shutdown_response() {
  let (root, digest) = installed(
    r#"#!/bin/sh
[ "$OCTACITY_DELIVERY_RECOVERY_DETAILS" = 1 ] || exit 90
IFS= read -r request || exit 91
IFS= read -r cancel || exit 92
case "$cancel" in *'"operation":"cancel"'*) ;; *) exit 93 ;; esac
printf '%s\n' '{"protocol_version":1,"request_id":"request-1","outcome":{"status":"failure","payload":{"class":{"before_write_timeout":"read_pull_request"}}}}'
"#,
  );
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  assert_eq!(
    registry
      .resolve("provider-plugin", &digest)
      .unwrap()
      .execute(
        request,
        Duration::from_secs(1),
        Duration::from_millis(500),
        CancellationToken::new()
      )
      .await
      .unwrap(),
    Outcome::Failure(Failure {
      class: FailureClass::BeforeWriteTimeout(PublicationPhase::ReadPullRequest),
      retry_after_millis: None
    })
  );
}

#[tokio::test]
async fn publication_retains_a_write_acknowledgment_after_stopping_a_slow_response_body() {
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  let expected = Outcome::WriteAccepted {
    delivery_id: request.command.delivery_id().to_owned(),
    review_identity: None,
  };
  let frame = serde_json::json!({"protocol_version": request.protocol_version, "request_id": request.request_id, "outcome": expected});
  let script = format!(
    r#"#!/bin/sh
[ "$OCTACITY_DELIVERY_WRITE_ACK" = 1 ] || exit 90
IFS= read -r request || exit 91
IFS= read -r cancel || exit 92
case "$cancel" in *'"operation":"cancel"'*) ;; *) exit 93 ;; esac
printf '%s\n' '{frame}'
"#,
  );
  let (root, digest) = installed(&script);
  let manifest = root.path().join("provider-plugin/adapter.toml");
  let contents = fs::read_to_string(&manifest).unwrap();
  fs::write(manifest, format!("{contents}write_acknowledgment = true\n")).unwrap();
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let result = registry
    .resolve("provider-plugin", &digest)
    .unwrap()
    .execute(
      request,
      Duration::from_secs(1),
      Duration::from_millis(500),
      CancellationToken::new(),
    )
    .await
    .expect("a correlated acknowledgment must survive the optional body read timing out");
  assert_eq!(result, expected);
}

#[test]
fn publication_keeps_the_configured_timeout_when_the_claim_has_room() {
  assert_eq!(
    octacity_server_delivery::delivery_time_budget(
      Duration::from_secs(3),
      Duration::from_secs(3),
      Duration::from_secs(12),
      Duration::from_secs(12),
    ),
    (Duration::from_secs(3), Duration::from_secs(3)),
  );
}

#[tokio::test]
async fn publication_stops_the_process_before_the_evidence_expires() {
  let (root, digest) = installed(
    r#"#!/bin/sh
IFS= read -r frame || exit 91
IFS= read -r cancel || exit 92
/bin/sleep 0.35
: > wrote-after-cancel
"#,
  );
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let adapter = registry.resolve("provider-plugin", &digest).unwrap();
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  let result = adapter
    .execute_before(
      request,
      Duration::from_secs(2),
      Duration::from_secs(1),
      Duration::from_millis(450),
      Duration::from_secs(4),
      CancellationToken::new(),
    )
    .await;
  assert!(matches!(
    result,
    Err(octacity_server_delivery::HostError::TimedOut { .. })
  ));
  assert!(!root.path().join("provider-plugin/wrote-after-cancel").exists());
}

#[tokio::test]
async fn a_legacy_adapter_finishes_teardown_before_the_lease_expires() {
  let (root, digest) = installed("#!/bin/sh\nIFS= read -r frame || exit 91\nexec /bin/sleep 10\n");
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let adapter = registry.resolve("provider-plugin", &digest).unwrap();
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/publish-v1.json"
  ))
  .unwrap();
  let lease = Duration::from_millis(1500);
  let began = std::time::Instant::now();
  let result = adapter
    .execute_before(
      request,
      Duration::from_secs(2),
      Duration::from_secs(1),
      lease,
      lease,
      CancellationToken::new(),
    )
    .await;
  assert!(matches!(
    result,
    Err(octacity_server_delivery::HostError::TimedOut { .. })
  ));
  assert!(began.elapsed() < lease, "the owner needs time to persist the stop");
}

#[tokio::test]
async fn the_update_requires_an_adapter_that_advertises_its_wire_version() {
  let (root, digest) = installed(
    "#!/bin/sh\nIFS= read -r frame || exit 91\n[ \"$OCTACITY_DELIVERY_HOST_CONTAINS_PROCESSES\" = 1 ] || exit 92\nprintf '%s\\n' '{\"protocol_version\":2,\"request_id\":\"request-1\",\"outcome\":{\"status\":\"failure\",\"payload\":{\"class\":\"conflict\",\"retry_after_millis\":null}}}'\n",
  );
  let request = decode_request(include_bytes!(
    "../../../protocols/octacity-delivery-protocol/fixtures/update-review-branch-v2.json"
  ))
  .unwrap();
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let adapter = registry.resolve("provider-plugin", &digest).unwrap();
  let execute = |adapter: octacity_server_delivery::InstalledDeliveryAdapter| {
    let request = request.clone();
    async move {
      adapter
        .execute(
          request,
          Duration::from_secs(1),
          Duration::from_millis(50),
          CancellationToken::new(),
        )
        .await
    }
  };
  assert!(matches!(
    execute((*adapter).clone()).await,
    Err(octacity_server_delivery::HostError::Unsupported { .. })
  ));

  let manifest = root.path().join("provider-plugin/adapter.toml");
  let installed = fs::read_to_string(&manifest).unwrap();
  fs::write(manifest, installed.replace("max = 1", "max = 2")).unwrap();
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let adapter = registry.resolve("provider-plugin", &digest).unwrap();
  assert!(matches!(execute((*adapter).clone()).await.unwrap(),
    Outcome::Failure(failure) if failure.class == octacity_delivery_protocol::FailureClass::Conflict));
}

#[test]
fn the_delivery_registry_requires_v1_for_ordinary_flow_publication() {
  let (root, digest) = installed("#!/bin/sh\nexit 91\n");
  let manifest = root.path().join("provider-plugin/adapter.toml");
  let original = fs::read_to_string(&manifest).unwrap();
  for protocol in ["min = 2\nmax = 2", "min = 3\nmax = 3"] {
    fs::write(&manifest, original.replace("min = 1\nmax = 1", protocol)).unwrap();
    assert!(DeliveryAdapterRegistry::discover(root.path()).is_err());
  }
  fs::write(manifest, original.replace("max = 1", "max = 3")).unwrap();
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  assert!(registry.resolve("provider-plugin", &digest).is_ok());
}
