#![cfg(unix)]
use octacity_delivery_protocol::{Command, Outcome, decode_request};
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
async fn the_update_requires_an_adapter_that_advertises_its_wire_version() {
  let (root, digest) = installed(
    "#!/bin/sh\nIFS= read -r frame || exit 91\nprintf '%s\\n' '{\"protocol_version\":2,\"request_id\":\"request-1\",\"outcome\":{\"status\":\"failure\",\"payload\":{\"class\":\"conflict\",\"retry_after_millis\":null}}}'\n",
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
