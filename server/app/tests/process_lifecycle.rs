use base64::{Engine as _, engine::general_purpose::STANDARD};
use octacity_server::{ServerConfig, ServerRuntime};
use reqwest::StatusCode;

#[test]
fn configuration_is_strict_and_validated_before_startup() {
  let valid = ServerConfig::parse_toml(valid_configuration()).unwrap();
  assert_eq!(valid.management_bind().port(), 0);

  assert!(ServerConfig::parse_toml("management_bind = \"127.0.0.1:0\"").is_err());

  let unknown = r#"
management_bind = "127.0.0.1:0"
shutdown_grace_milliseconds = 1000
supported_pipeline_capabilities = ["native"]
surprise = true

[postgres]
url_file = "postgres-url"

[object_storage]
endpoint = "http://127.0.0.1:9000"
region = "us-east-1"
bucket = "octacity-artifacts"
access_key_file = "object-access-key"
secret_key_file = "object-secret-key"

[signing]
key_id = "test-key"
key_file = "signing-key"

[agent_credentials]
enrollment_key_file = "agent-enrollment-key"
"#;
  assert!(ServerConfig::parse_toml(unknown).is_err());

  let unsupported_dynamic_provisioner = valid_configuration().replace(
    "supported_pipeline_capabilities = [\"native\"]",
    "supported_pipeline_capabilities = [\"native\"]\nagent_provisioning_adapter_registry = \"provisioning-adapters\"",
  );
  assert!(matches!(
    ServerConfig::parse_toml(&unsupported_dynamic_provisioner),
    Err(octacity_server::ServerConfigError::Parse { .. })
  ));

  let zero_grace = r#"
management_bind = "127.0.0.1:0"
shutdown_grace_milliseconds = 0

[postgres]
url_file = "postgres-url"

[object_storage]
endpoint = "http://127.0.0.1:9000"
region = "us-east-1"
bucket = "octacity-artifacts"
access_key_file = "object-access-key"
secret_key_file = "object-secret-key"

[signing]
key_id = "test-key"
key_file = "signing-key"

[agent_credentials]
enrollment_key_file = "agent-enrollment-key"
"#;
  assert!(ServerConfig::parse_toml(zero_grace).is_err());

  let insecure_remote_storage = valid_configuration().replace("http://127.0.0.1:9000", "http://objects.example");
  assert!(ServerConfig::parse_toml(&insecure_remote_storage).is_err());

  let unsafe_bucket = valid_configuration().replace("octacity-artifacts", "INVALID_BUCKET");
  assert!(ServerConfig::parse_toml(&unsafe_bucket).is_err());

  let invalid_signing_key_id = valid_configuration().replace("key_id = \"test-key\"", "key_id = \"\"");
  assert!(ServerConfig::parse_toml(&invalid_signing_key_id).is_err());

  let insecure_cache_endpoint = valid_configuration().replace("https://cache.example", "http://cache.example");
  assert!(ServerConfig::parse_toml(&insecure_cache_endpoint).is_err());

  let disabled_cache_session = valid_configuration().replace(
    "session_lifetime_milliseconds = 300000",
    "session_lifetime_milliseconds = 0",
  );
  assert!(ServerConfig::parse_toml(&disabled_cache_session).is_err());

  let disabled_capability_recheck = valid_configuration().replace(
    "secret_key_file = \"object-secret-key\"",
    "secret_key_file = \"object-secret-key\"\ncapability_recheck_interval_milliseconds = 0",
  );
  assert!(ServerConfig::parse_toml(&disabled_capability_recheck).is_err());

  for setting in [
    "upload_capability_lifetime_milliseconds = 0",
    "download_capability_lifetime_milliseconds = 3600001",
  ] {
    let invalid_lifetime = valid_configuration().replace(
      "secret_key_file = \"object-secret-key\"",
      &format!("secret_key_file = \"object-secret-key\"\n{setting}"),
    );
    assert!(ServerConfig::parse_toml(&invalid_lifetime).is_err());
  }

  let disabled_listener_reconnect = valid_configuration().replace(
    "supported_pipeline_capabilities = [\"native\"]",
    "supported_pipeline_capabilities = [\"native\"]\nready_job_listener_reconnect_milliseconds = 0",
  );
  assert!(ServerConfig::parse_toml(&disabled_listener_reconnect).is_err());

  for setting in [
    "agent_telemetry_export_timeout_milliseconds = 0",
    "agent_telemetry_max_in_flight_exports = 65",
  ] {
    let unbounded_telemetry = valid_configuration().replace(
      "supported_pipeline_capabilities = [\"native\"]",
      &format!("supported_pipeline_capabilities = [\"native\"]\n{setting}"),
    );
    assert!(ServerConfig::parse_toml(&unbounded_telemetry).is_err());
  }

  for setting in [
    "window_milliseconds = 0",
    "tracked_identities = 0",
    "management_requests = 10\nexpensive_management_requests = 11",
    "agent_requests = 100001",
    "agent_heartbeats = 0",
    "webhook_requests = 0",
  ] {
    let unbounded_admission = valid_configuration().replace(
      "supported_pipeline_capabilities = [\"native\"]",
      &format!("supported_pipeline_capabilities = [\"native\"]\n\n[admission]\n{setting}"),
    );
    assert!(ServerConfig::parse_toml(&unbounded_admission).is_err());
  }

  let oversized = "x".repeat(1024 * 1024 + 1);
  assert!(matches!(
    ServerConfig::parse_toml(&oversized),
    Err(octacity_server::ServerConfigError::TooLarge { .. })
  ));
}

#[tokio::test]
async fn external_unauthenticated_management_requires_acknowledgement_before_bind() {
  let reservation = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let port = reservation.local_addr().unwrap().port();
  drop(reservation);
  let external = valid_configuration().replace("127.0.0.1:0", &format!("0.0.0.0:{port}"));

  let error = ServerConfig::parse_toml(&external).unwrap_err();
  assert!(error.to_string().contains("acknowledge_unauthenticated_management"));
  let listener = tokio::net::TcpListener::bind((std::net::Ipv4Addr::UNSPECIFIED, port))
    .await
    .expect("configuration rejection must happen before any listener bind");
  drop(listener);

  let acknowledged = external.replace(
    &format!("management_bind = \"0.0.0.0:{port}\""),
    &format!("management_bind = \"0.0.0.0:{port}\"\nacknowledge_unauthenticated_management = true"),
  );
  let config = ServerConfig::parse_toml(&acknowledged).unwrap();
  assert!(config.management_externally_reachable());
  assert!(config.unauthenticated_management_acknowledged());
}

#[test]
fn management_and_agent_ingress_are_independently_configured() {
  let configured = valid_configuration().replace(
    "management_bind = \"127.0.0.1:0\"",
    "management_bind = \"127.0.0.1:0\"\nagent_bind = \"127.0.0.1:0\"",
  );
  let config = ServerConfig::parse_toml(&configured).unwrap();
  assert_eq!(config.agent_bind().unwrap().ip(), std::net::Ipv4Addr::LOCALHOST);

  let overlapping = valid_configuration().replace(
    "management_bind = \"127.0.0.1:0\"",
    "management_bind = \"127.0.0.1:8080\"\nagent_bind = \"0.0.0.0:8080\"\nacknowledge_unauthenticated_management = true",
  );
  let error = ServerConfig::parse_toml(&overlapping).unwrap_err();
  assert!(error.to_string().contains("independently bindable"));
}

#[test]
fn webhook_ingress_requires_its_authenticated_configuration() {
  let configured = valid_configuration().replace(
    "management_bind = \"127.0.0.1:0\"",
    "management_bind = \"127.0.0.1:0\"\nwebhook_bind = \"127.0.0.1:0\"",
  );
  let error = ServerConfig::parse_toml(&configured).unwrap_err();
  assert!(error.to_string().contains("must be configured together"));

  let configured = valid_configuration().replace(
    "management_bind = \"127.0.0.1:0\"",
    "management_bind = \"127.0.0.1:0\"\nwebhook_bind = \"127.0.0.1:0\"\nwebhook_public_base_url = \"https://hooks.example.test\"\nwebhook_adapter_registry = \"webhook-adapters\"",
  );
  let config = ServerConfig::parse_toml(&configured).unwrap();
  assert_eq!(config.webhook_bind().unwrap().ip(), std::net::Ipv4Addr::LOCALHOST);
  assert_eq!(
    config.webhook_callback_origin().as_ref().map(|origin| origin.as_str()),
    Some("https://hooks.example.test")
  );

  for invalid_origin in [
    "http://hooks.example.test",
    "https://user@hooks.example.test",
    "https://hooks.example.test/path",
    "https://hooks.example.test/",
    "https://hooks.example.test:invalid",
  ] {
    let invalid = configured.replace("https://hooks.example.test", invalid_origin);
    assert!(ServerConfig::parse_toml(&invalid).is_err());
  }

  let loopback_development = configured.replace("https://hooks.example.test", "http://127.0.0.1:8082");
  ServerConfig::parse_toml(&loopback_development).expect("loopback HTTP must remain available for development");
}

#[test]
fn adapter_configuration_is_complete_unique_and_claim_safe() {
  let registry_only = valid_configuration().replace(
    "supported_pipeline_capabilities = [\"native\"]",
    "supported_pipeline_capabilities = [\"native\"]\nvcs_adapter_registry = \"vcs-adapters\"",
  );
  assert!(ServerConfig::parse_toml(&registry_only).is_err());

  let integration = r#"
vcs_adapter_registry = "vcs-adapters"

[[vcs_integrations]]
integration_id = "00000000-0000-0000-0000-000000000201"
adapter_id = "git"
adapter_sha256 = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
credential_handle = "secret:repository"
"#;
  let configured = valid_configuration().replace(
    "supported_pipeline_capabilities = [\"native\"]",
    &format!("supported_pipeline_capabilities = [\"native\"]\n{integration}"),
  );
  let parsed = ServerConfig::parse_toml(&configured).unwrap();
  let debug = format!("{parsed:?}");
  assert!(!debug.contains("secret:repository"));
  assert!(debug.contains("<redacted>"));

  let duplicate = configured.replace(
    "credential_handle = \"secret:repository\"",
    "credential_handle = \"secret:repository\"\n\n[[vcs_integrations]]\nintegration_id = \"00000000-0000-0000-0000-000000000201\"\nadapter_id = \"git\"\nadapter_sha256 = \"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"\ncredential_handle = \"secret:other\"",
  );
  assert!(ServerConfig::parse_toml(&duplicate).is_err());

  let unsafe_claim = valid_configuration().replace(
    "supported_pipeline_capabilities = [\"native\"]",
    "supported_pipeline_capabilities = [\"native\"]\nwebhook_operation_timeout_milliseconds = 5000\nwebhook_cancellation_grace_milliseconds = 1000\nwebhook_delivery_batch_size = 1\nwebhook_worker_claim_lifetime_milliseconds = 7000",
  );
  let error = ServerConfig::parse_toml(&unsafe_claim).unwrap_err();
  assert!(error.to_string().contains("sequential adapter budget"));
}

#[test]
fn legacy_delivery_named_webhook_worker_settings_remain_accepted() {
  let legacy = valid_configuration().replace(
    "supported_pipeline_capabilities = [\"native\"]",
    "supported_pipeline_capabilities = [\"native\"]\nwebhook_delivery_poll_interval_milliseconds = 1000\nwebhook_delivery_claim_lifetime_milliseconds = 30000\nwebhook_delivery_max_attempts = 5\nwebhook_delivery_initial_retry_milliseconds = 1000\nwebhook_delivery_maximum_retry_milliseconds = 60000",
  );

  ServerConfig::parse_toml(&legacy).expect("legacy webhook worker names must remain compatible");
}

fn valid_configuration() -> &'static str {
  r#"
management_bind = "127.0.0.1:0"
shutdown_grace_milliseconds = 1000
supported_pipeline_capabilities = ["native"]

[postgres]
url_file = "postgres-url"

[object_storage]
endpoint = "http://127.0.0.1:9000"
region = "us-east-1"
bucket = "octacity-artifacts"
access_key_file = "object-access-key"
secret_key_file = "object-secret-key"

[signing]
key_id = "test-key"
key_file = "signing-key"

[agent_credentials]
enrollment_key_file = "agent-enrollment-key"

[cache]
endpoint = "https://cache.example"
credential_key_file = "cache-credential-key"
session_lifetime_milliseconds = 300000

[job_spec]
policy_file = "job-spec-policy.json"
"#
}

#[test]
fn configuration_file_limit_is_enforced_on_bytes_read_from_one_handle() {
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("oversized.toml");
  std::fs::write(&path, vec![b'x'; 1024 * 1024 + 1]).unwrap();

  assert!(matches!(
    ServerConfig::load(&path),
    Err(octacity_server::ServerConfigError::TooLarge { .. })
  ));
}

#[tokio::test]
async fn configured_dependency_failure_keeps_only_readiness_unavailable() {
  let unavailable = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let directory = tempfile::tempdir().unwrap();
  let config = production_test_config(directory.path(), unavailable.local_addr().unwrap().port());
  let runtime = ServerRuntime::start(config).await.unwrap();
  let client = reqwest::Client::new();
  let origin = format!("http://{}", runtime.management_addr());

  assert_eq!(
    client
      .get(format!("{origin}/health/ready"))
      .send()
      .await
      .unwrap()
      .status(),
    StatusCode::SERVICE_UNAVAILABLE
  );
  assert_eq!(
    client
      .get(format!("{origin}/health/live"))
      .send()
      .await
      .unwrap()
      .status(),
    StatusCode::OK
  );
  let openapi: serde_json::Value = client
    .get(format!("{origin}/api/v1/openapi.json"))
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
  assert!(openapi["paths"]["/api/v1/builds/{build_id}"].is_object());
  assert_eq!(
    client
      .post(format!("{origin}/api/v1/projects"))
      .header("idempotency-key", "runtime-composition-check")
      .json(&serde_json::json!({"parent_id": null, "name": "Runtime check"}))
      .send()
      .await
      .unwrap()
      .status(),
    StatusCode::SERVICE_UNAVAILABLE,
    "the production listener must dispatch through the PostgreSQL application instead of returning 404"
  );
  let registration: octacity_protocol::RegisterAgentRequest = serde_json::from_str(include_str!(
    "../../../shared/protocol-fixtures/coordinator/register-request-v1.json"
  ))
  .unwrap();
  let agent_origin = format!("http://{}", runtime.agent_addr().unwrap());
  let response = client
    .post(format!("{agent_origin}/api/v1/agents/register"))
    .header(
      reqwest::header::AUTHORIZATION,
      "Bearer enrollment.00000000-0000-0000-0000-000000000001.BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
    )
    .header("idempotency-key", &registration.request_id)
    .json(&registration)
    .send()
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
  let error: octacity_protocol::CoordinatorErrorResponse = response.json().await.unwrap();
  assert_eq!(error.code, "unavailable");

  runtime.shutdown().await.unwrap();
}

fn production_test_config(directory: &std::path::Path, unavailable_port: u16) -> ServerConfig {
  ServerConfig::parse_toml(&production_test_config_source(directory, unavailable_port)).unwrap()
}

fn production_test_config_source(directory: &std::path::Path, unavailable_port: u16) -> String {
  let postgres_url = directory.join("postgres-url");
  let access_key = directory.join("object-access-key");
  let secret_key = directory.join("object-secret-key");
  let signing_key = directory.join("signing-key");
  let enrollment_key = directory.join("agent-enrollment-key");
  let cache_key = directory.join("cache-credential-key");
  let job_spec_policy = directory.join("job-spec-policy.json");
  std::fs::write(
    &postgres_url,
    format!("postgres://octacity:secret@127.0.0.1:{unavailable_port}/octacity"),
  )
  .unwrap();
  std::fs::write(&access_key, "access").unwrap();
  std::fs::write(&secret_key, "secret").unwrap();
  std::fs::write(&signing_key, STANDARD.encode([7_u8; 32])).unwrap();
  std::fs::write(&enrollment_key, STANDARD.encode([8_u8; 32])).unwrap();
  std::fs::write(&cache_key, STANDARD.encode([9_u8; 32])).unwrap();
  std::fs::write(
    &job_spec_policy,
    r#"{"source":{"provider":"git","plugin_version":"1.0.0","plugin_sha256":"0000000000000000000000000000000000000000000000000000000000000000","repository_parameter":"url"},"octa":{"version":"1.0.0","runner_sha256":"0000000000000000000000000000000000000000000000000000000000000000","runner_protocol":1,"event_schema":1,"plugin_protocol":1,"plugin_digests":{}},"validity":3600}"#,
  )
  .unwrap();
  #[cfg(unix)]
  for path in [
    &postgres_url,
    &access_key,
    &secret_key,
    &signing_key,
    &enrollment_key,
    &cache_key,
  ] {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
  }

  let path = |path: &std::path::Path| path.display().to_string().replace('\\', "\\\\");
  format!(
    r#"
management_bind = "127.0.0.1:0"
agent_bind = "127.0.0.1:0"
shutdown_grace_milliseconds = 1000
supported_pipeline_capabilities = ["native"]
readiness_check_interval_milliseconds = 10
readiness_check_timeout_milliseconds = 100

[postgres]
url_file = "{}"

[object_storage]
endpoint = "http://127.0.0.1:{unavailable_port}"
region = "us-east-1"
bucket = "octacity-artifacts"
access_key_file = "{}"
secret_key_file = "{}"

[signing]
key_id = "test-key"
key_file = "{}"

[agent_credentials]
enrollment_key_file = "{}"

[cache]
endpoint = "https://cache.example"
credential_key_file = "{}"
session_lifetime_milliseconds = 300000

[job_spec]
policy_file = "{}"
"#,
    path(&postgres_url),
    path(&access_key),
    path(&secret_key),
    path(&signing_key),
    path(&enrollment_key),
    path(&cache_key),
    path(&job_spec_policy),
  )
}

#[test]
fn issue_mcp_connections_require_explicit_project_read_scope_and_private_credential_references() {
  let directory = tempfile::tempdir().unwrap();
  let credential_file =
    toml::Value::String(directory.path().join("issue-mcp-triage").display().to_string()).to_string();
  let reader = format!(
    r#"
[[issue_mcp_readers]]
id = "project-triage"
project_id = "0199a6f4-d56c-7440-9aa2-6a320f862795"
credential_file = {credential_file}
expires_at_unix_ms = 2000000000000
issue_ids = ["0199a6f4-d56c-7440-9aa2-6a320f862799"]
"#
  );
  ServerConfig::parse_toml(&format!("{}{reader}", valid_configuration()))
    .expect("an absolute credential reference and explicit Project/read scope must be valid");
  for invalid in [
    reader.replace("project-triage", "invalid reader"),
    reader.replace(&credential_file, "\"relative-token\""),
    reader.replace("expires_at_unix_ms = 2000000000000", "expires_at_unix_ms = 0"),
    reader.replace("project_id = \"0199a6f4-d56c-7440-9aa2-6a320f862795\"", ""),
    format!("{reader}{reader}"),
    format!("{reader}write = true\n"),
    format!("{reader}token = \"must-never-be-inline\"\n"),
  ] {
    assert!(ServerConfig::parse_toml(&format!("{}{invalid}", valid_configuration())).is_err());
  }
}

#[tokio::test]
async fn configured_issue_mcp_verifies_its_own_private_tokens_expiry_rotation_and_revocation() {
  let unavailable = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let directory = tempfile::tempdir().unwrap();
  let source = production_test_config_source(directory.path(), unavailable.local_addr().unwrap().port());
  let active_path = directory.path().join("issue-mcp-active");
  let expired_path = directory.path().join("issue-mcp-expired");
  let active = format!("ocmcp.project-triage.{}", "a".repeat(64));
  let rotated = format!("ocmcp.project-triage.{}", "b".repeat(64));
  let expired = format!("ocmcp.expired-reader.{}", "c".repeat(64));
  for (path, token) in [(&active_path, &active), (&expired_path, &expired)] {
    std::fs::write(path, format!("{token}\n")).unwrap();
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
  }
  let mut source = source;
  for (id, path, expiry) in [
    ("project-triage", &active_path, 2_000_000_000_000_i64),
    ("expired-reader", &expired_path, 1),
  ] {
    source.push_str(&format!(
      r#"
[[issue_mcp_readers]]
id = "{id}"
project_id = "0199a6f4-d56c-7440-9aa2-6a320f862795"
credential_file = '{}'
expires_at_unix_ms = {expiry}
issue_ids = []
"#,
      path.display()
    ));
  }
  let config = ServerConfig::parse_toml(&source).unwrap();
  let runtime = ServerRuntime::start(config).await.unwrap();
  let client = reqwest::Client::new();
  let url = format!("http://{}/mcp/issues", runtime.management_addr());
  let initialize = serde_json::json!({"jsonrpc":"2.0","id":1,"method":"initialize",
    "params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"runtime-test","version":"1"}}});
  for token in [
    "fixture-source-token",
    "fixture-ai-token",
    expired.as_str(),
    rotated.as_str(),
  ] {
    let response = client
      .post(&url)
      .bearer_auth(token)
      .json(&initialize)
      .send()
      .await
      .unwrap();
    assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    assert!(response.bytes().await.unwrap().is_empty());
  }
  let response: serde_json::Value = client
    .post(&url)
    .bearer_auth(&active)
    .json(&initialize)
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(response["result"]["capabilities"], serde_json::json!({"tools":{}}));
  assert!(!response.to_string().contains(&active));
  // An explicitly empty resource scope denies a detail read before the unavailable DB is consulted.
  let detail: serde_json::Value = client
    .post(&url)
    .bearer_auth(&active)
    .json(&serde_json::json!({
    "jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"read_issue",
      "arguments":{"issue_id":"0199a6f4-d56c-7440-9aa2-6a320f862799"}}}))
    .send()
    .await
    .unwrap()
    .error_for_status()
    .unwrap()
    .json()
    .await
    .unwrap();
  assert_eq!(detail["result"]["structuredContent"]["status"], "not_available");
  std::fs::write(&active_path, &rotated).unwrap();
  assert_eq!(
    client
      .post(&url)
      .bearer_auth(&active)
      .json(&initialize)
      .send()
      .await
      .unwrap()
      .status(),
    StatusCode::UNAUTHORIZED
  );
  assert_eq!(
    client
      .post(&url)
      .bearer_auth(&rotated)
      .json(&initialize)
      .send()
      .await
      .unwrap()
      .status(),
    StatusCode::OK
  );
  std::fs::remove_file(&active_path).unwrap();
  assert_eq!(
    client
      .post(&url)
      .bearer_auth(&rotated)
      .json(&initialize)
      .send()
      .await
      .unwrap()
      .status(),
    StatusCode::UNAUTHORIZED
  );
  runtime.shutdown().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn offline_issue_mcp_validation_reads_only_rebased_private_files() {
  use std::os::unix::fs::PermissionsExt as _;
  let directory = tempfile::tempdir().unwrap();
  let source = production_test_config_source(directory.path(), 1);
  let token_path = directory.path().join("issue-mcp-token");
  std::fs::write(&token_path, format!("ocmcp.offline-reader.{}", "d".repeat(64))).unwrap();
  std::fs::set_permissions(&token_path, std::fs::Permissions::from_mode(0o600)).unwrap();
  let mut config = ServerConfig::parse_toml(&format!(
    r#"{source}
[[issue_mcp_readers]]
id = "offline-reader"
project_id = "0199a6f4-d56c-7440-9aa2-6a320f862795"
credential_file = '{}'
expires_at_unix_ms = 2000000000000
"#,
    token_path.display()
  ))
  .unwrap();
  let root = directory.path().join("offline-root");
  for file in std::fs::read_dir(directory.path()).unwrap() {
    let file = file.unwrap().path();
    if file.is_file() {
      let rebased = root.join(file.strip_prefix("/").unwrap());
      std::fs::create_dir_all(rebased.parent().unwrap()).unwrap();
      std::fs::copy(&file, &rebased).unwrap();
      std::fs::set_permissions(&rebased, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
  }
  config.rebase_runtime_files(&root).unwrap();
  std::fs::remove_file(&token_path).unwrap();
  octacity_server::validate_runtime_files(&config)
    .await
    .expect("offline validation must not read the former live token path");
}

#[test]
fn offline_factory_cli_emits_only_safe_installation_diagnostics_for_the_launcher() {
  use std::{
    io::Write as _,
    process::{Command, Stdio},
  };
  let directory = tempfile::tempdir().unwrap();
  let path = directory.path().join("private-path-canary.json");
  std::fs::write(
    &path,
    r#"{"version":1,"projects":[],"codex":[],"private-value-canary":"secret"}"#,
  )
  .unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
  }
  let config = directory.path().join("server.toml");
  std::fs::write(&config, format!("factory_profiles_file={}\n{}\n[factory]\npoll_interval_milliseconds=10\nclaim_lifetime_milliseconds=1000\nbatch_size=4\nconcurrency=2\n",
    serde_json::to_string(&path).unwrap(), production_test_config_source(directory.path(), 1))).unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_octacity-server"))
    .arg("validate")
    .arg(&config)
    .output()
    .unwrap();
  assert!(!output.status.success());
  assert!(!String::from_utf8_lossy(&output.stdout).contains("canary"));
  assert!(!String::from_utf8_lossy(&output.stderr).contains("canary"));
  let diagnostic = String::from_utf8_lossy(&output.stdout)
    .lines()
    .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
    .find(|value| value.get("factory_installation_failure").is_some())
    .expect("offline validator must return a machine-readable safe reason");
  assert_eq!(diagnostic["factory_installation_failure"]["code"], "catalog_schema");
  let mut decoder = Command::new(if cfg!(windows) { "python" } else { "python3" })
    .arg("-c").arg("import sys;sys.path.insert(0,sys.argv[1]);from local_stand_installation_update import _factory_installation_failure;print(_factory_installation_failure(sys.stdin.read()))")
    .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools"))
    .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
  decoder.stdin.take().unwrap().write_all(&output.stdout).unwrap();
  let decoded = decoder.wait_with_output().unwrap();
  assert!(decoded.status.success());
  assert!(String::from_utf8_lossy(&decoded.stdout).contains("catalog schema is invalid at line 1, column"));
}

#[cfg(unix)]
#[test]
fn offline_server_accepts_a_reactivated_verifier_without_its_archive() {
  assert_verifier_catalog_update("null_marker");
}

#[cfg(unix)]
#[test]
fn offline_server_accepts_reactivation_with_the_matching_task_digest() {
  assert_verifier_catalog_update("explicit_marker");
}

#[cfg(unix)]
#[test]
fn offline_server_accepts_redeclaration_with_the_matching_task_digest() {
  assert_verifier_catalog_update("current");
}

#[cfg(unix)]
#[test]
fn offline_server_accepts_redeclaration_with_another_verifier_on_the_same_toolchain() {
  assert_verifier_catalog_update("two_verifiers");
}

#[cfg(unix)]
#[test]
fn offline_server_keeps_the_old_task_when_a_verifier_shares_its_toolchain() {
  assert_verifier_catalog_update("extend_verifier");
}

#[cfg(unix)]
#[test]
fn offline_server_accepts_projection_without_the_retired_verifier_plugin() {
  assert_verifier_catalog_update("project_marker");
  assert_verifier_catalog_update("project_contract");
}

#[cfg(unix)]
#[test]
fn offline_server_restores_a_verifier_from_equivalent_qualified_archives() {
  assert_verifier_catalog_update("archives");
}

#[cfg(unix)]
#[test]
fn offline_server_restores_only_the_task_named_by_the_archived_catalog() {
  assert_verifier_catalog_update("archive_other");
}

#[cfg(unix)]
fn assert_verifier_catalog_update(scenario: &str) {
  use octacity_server_application::{FactoryCommandBuildProfile, FactoryCommandProgram};
  use octacity_server_factory::{FactoryPermissionSet, FlowDataSchema, FlowValueSchema, LocalPermissionCeiling};
  use serde_json::json;
  use std::{
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    process::{Command, Stdio},
  };

  let directory = tempfile::tempdir().unwrap();
  let profiles = directory.path().join("factory-profiles.json");
  let config = directory.path().join("server.toml");
  let source = production_test_config_source(directory.path(), 1);
  std::fs::write(&config, format!("factory_profiles_file={}\n{source}\n[factory]\npoll_interval_milliseconds=10\nclaim_lifetime_milliseconds=1000\nbatch_size=4\nconcurrency=2\n",
    json!(profiles))).unwrap();
  let validate = || {
    Command::new(env!("CARGO_BIN_EXE_octacity-server"))
      .arg("validate")
      .arg(&config)
      .output()
      .unwrap()
  };
  let require_valid = |stage: &str| {
    let result = validate();
    assert!(
      result.status.success(),
      "{stage}: {}\n{}",
      String::from_utf8_lossy(&result.stdout),
      String::from_utf8_lossy(&result.stderr)
    );
  };

  let project = "11111111-1111-4111-8111-111111111111";
  let build = json!({"project_id":project,"id":"22222222-2222-4222-8222-222222222222",
    "version":1,"definition_digest":"b".repeat(64)});
  let reference = |name| json!({"identity":name,"version":"v1","digest":"a".repeat(64)});
  let (tool, plugin, policy) = (
    reference("verifier"),
    reference("shell"),
    reference("verification-policy"),
  );
  let permissions = FactoryPermissionSet::default();
  let project_verifiers = matches!(scenario, "project_marker" | "project_contract");
  let input = FlowDataSchema::new(
    "command-input".parse().unwrap(),
    "v1".parse().unwrap(),
    FlowValueSchema::Object {
      fields: Default::default(),
    },
  )
  .unwrap();
  let mut document = json!({"version":1,"codex":[],"projects":[{"project_id":project,
    "references":[{"kind":"node_capability","alias":"verifier","reference":tool},
                  {"kind":"node_capability","alias":"shell","reference":plugin},
                  {"kind":"node_capability","alias":"policy","reference":policy}],
    "build_configurations":[{"alias":"verifier","reference":build}]}],
    "commands":[{"identity":policy,"executor":tool,"plugin":plugin,"build_configuration":build,
      "pipeline_node":"verify","program":{"octafile":r#"{"version":1,"tasks":{"check":{"shell":"true"}}}"#,"tasks":["check"]},
      "input_destination":"/octacity/protected/input.json","parameters":{},"project_permissions":permissions,
      "local_permissions":{"grants":permissions,"enforceable":[]},
      "outputs":[{"kind":"receipt","output_kind":"report","schema":reference("receipt"),"tool":tool,"plugin":plugin}]}],
    "retained_execution_implementations":[{"build_configuration":build,"tool":tool,"plugin":plugin,"model_or_tool":policy,"task_digest":null}]
  });
  if scenario != "null_marker" {
    let command = document["commands"][0].clone();
    let mut profile = FactoryCommandBuildProfile {
      identity: serde_json::from_value(policy).unwrap(),
      plugin: serde_json::from_value(plugin).unwrap(),
      executor: serde_json::from_value(tool).unwrap(),
      build_configuration: serde_json::from_value(build.clone()).unwrap(),
      pipeline_node: "verify".parse().unwrap(),
      program: serde_json::from_value::<FactoryCommandProgram>(command["program"].clone()).unwrap(),
      input_destination: command["input_destination"].as_str().unwrap().to_owned(),
      parameters: Default::default(),
      project_permissions: permissions.clone(),
      local_permissions: LocalPermissionCeiling::try_new(permissions, Vec::new()).unwrap(),
      candidate_capture_tool: None,
      outputs: serde_json::from_value(command["outputs"].clone()).unwrap(),
      observation_contract: None,
    };
    document["retained_execution_implementations"][0]["task_digest"] = json!(profile.task_digest());
    if matches!(scenario, "two_verifiers" | "archive_other" | "extend_verifier") || project_verifiers {
      let mut other = command;
      other["program"]["octafile"] = json!(r#"{"version":1,"tasks":{"check":{"shell":"false"}}}"#);
      if project_verifiers {
        let extra = reference("extra-plugin");
        other["project_permissions"]["plugins"] = json!([extra]);
        profile.project_permissions = serde_json::from_value(other["project_permissions"].clone()).unwrap();
        document["projects"][0]["references"]
          .as_array_mut()
          .unwrap()
          .push(json!({"kind":"node_capability","alias":"extra-plugin","reference":extra}));
      }
      profile.program = serde_json::from_value(other["program"].clone()).unwrap();
      document["commands"].as_array_mut().unwrap().push(other);
      let mut marker = document["retained_execution_implementations"][0].clone();
      marker["task_digest"] = json!(profile.task_digest());
      document["retained_execution_implementations"]
        .as_array_mut()
        .unwrap()
        .push(marker);
    }
  }
  if matches!(scenario, "current" | "two_verifiers") || project_verifiers {
    let mut entry = document["retained_execution_implementations"][0].clone();
    entry["identity"] = json!("delivery-check");
    entry["major"] = json!(1);
    entry["input"] = json!(input);
    document["execution_contracts"] = json!([entry]);
    document["retained_execution_implementations"]
      .as_array_mut()
      .unwrap()
      .remove(0);
  }
  if scenario == "project_contract" {
    let mut entry = document["retained_execution_implementations"]
      .as_array_mut()
      .unwrap()
      .remove(0);
    entry["identity"] = json!("retired-check");
    entry["major"] = json!(1);
    entry["input"] = json!(input);
    document["retained_execution_contracts"] = json!([entry]);
  }
  let mut historical = None;
  let mut addition = None;
  if scenario == "extend_verifier" {
    let pins = document["retained_execution_implementations"].as_array_mut().unwrap();
    let new_pin = pins.pop().unwrap();
    let old_pin = pins.pop().unwrap();
    addition = Some(json!({
      "command":document["commands"].as_array_mut().unwrap().pop().unwrap(),
      "old_task":old_pin["task_digest"],"new_task":new_pin["task_digest"]
    }));
    let mut entry = old_pin.as_object().unwrap().clone();
    entry.remove("task_digest");
    entry.extend(
      json!({"identity":"delivery-check","major":1,"input":input})
        .as_object()
        .unwrap()
        .clone(),
    );
    document["execution_contracts"] = json!([entry]);
  }
  if scenario == "archive_other" {
    let mut archive = document.clone();
    archive["commands"] = json!([document["commands"][0]]);
    archive["execution_contracts"] = json!([{
      "identity":"old-verifier","major":1,"input":input,"build_configuration":build,
      "tool":document["commands"][0]["executor"],"plugin":document["commands"][0]["plugin"],
      "model_or_tool":document["commands"][0]["identity"],
    }]);
    archive["retained_execution_implementations"] = json!([]);
    std::fs::write(&profiles, serde_json::to_vec(&archive).unwrap()).unwrap();
    std::fs::set_permissions(&profiles, std::fs::Permissions::from_mode(0o600)).unwrap();
    require_valid("old catalog with a different task on the same toolchain");
    historical = Some(archive);
    document["commands"] = json!([document["commands"][1]]);
    document["retained_execution_implementations"] = json!([document["retained_execution_implementations"][1]]);
  }
  std::fs::write(&profiles, serde_json::to_vec(&document).unwrap()).unwrap();
  std::fs::set_permissions(&profiles, std::fs::Permissions::from_mode(0o600)).unwrap();
  require_valid("retained installation before archive recovery");

  let mut python = Command::new("python3")
    .arg("-c")
    .arg(
      r#"
import json, subprocess, sys
from pathlib import Path
from unittest.mock import patch
sys.path.insert(0, sys.argv[1])
from factory_delivery_setup import archive_runtime_catalog, current_runtime_catalog, recover_retained_command_contracts
from factory_execution_contracts import declare, logical_declaration, retain_available

request = json.load(sys.stdin)
catalog = request['catalog']
declaration = logical_declaration('delivery-check', 1, request['input'])
root, scenario = Path(sys.argv[2]), sys.argv[4]
assert not (root / 'evidence').exists()
run = subprocess.run
def offline_server(command, *args, **kwargs):
    assert command[0:2] == ['docker', 'run']
    return run([sys.argv[3], command[-1]], *args, **kwargs)
with patch.object(subprocess, 'run', side_effect=offline_server):
    if scenario == 'archives':
        entry = dict(catalog['retained_execution_implementations'][0], identity='delivery-check', major=1,
                     input=request['input'])
        unqualified = dict(entry)
        unqualified.pop('task_digest')
        for row in (entry, unqualified, dict(unqualified, task_digest=None), dict(entry, task_digest='0' * 64)):
            archive_runtime_catalog(root, dict(catalog, execution_contracts=[row],
                                               retained_execution_implementations=[]))
        assert recover_retained_command_contracts(catalog, catalog['projects'][0], root), 'one verifier should be restored'
    elif scenario == 'archive_other':
        old = request['historical']
        archive_runtime_catalog(root, old)
        assert not recover_retained_command_contracts(catalog, catalog['projects'][0], root), 'another task cannot restore this verifier'
        assert catalog['retained_execution_implementations'] and not catalog.get('retained_execution_contracts')
        matching = dict(old, commands=catalog['commands'],
                        execution_contracts=[dict(old['execution_contracts'][0], identity='matching-verifier')])
        archive_runtime_catalog(root, matching)
        assert recover_retained_command_contracts(catalog, catalog['projects'][0], root)
    elif scenario == 'extend_verifier':
        compiler = request['addition']['command']
        declare(catalog, declaration, compiler, retain_contract=True)
        catalog['commands'].append(compiler)
    elif scenario.startswith('project_'):
        catalog = current_runtime_catalog(catalog, [catalog['commands'][0]['plugin']])
    else:
        if scenario != 'two_verifiers':
            assert not recover_retained_command_contracts(catalog, catalog['projects'][0], root)
        declare(catalog, declaration, catalog['commands'][0], retain_contract=True)
    if not scenario.startswith('project_'):
        retain_available(catalog)
json.dump(catalog, sys.stdout)
"#,
    )
    .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools"))
    .arg(directory.path())
    .arg(env!("CARGO_BIN_EXE_octacity-server"))
    .arg(scenario)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  python
    .stdin
    .take()
    .unwrap()
    .write_all(
      &serde_json::to_vec(&json!({
        "catalog":document,"input":input,"historical":historical,"addition":addition
      }))
      .unwrap(),
    )
    .unwrap();
  let staged = python.wait_with_output().unwrap();
  assert!(staged.status.success(), "{}", String::from_utf8_lossy(&staged.stderr));
  std::fs::write(&profiles, &staged.stdout).unwrap();
  require_valid(scenario);
  let staged: serde_json::Value = serde_json::from_slice(&staged.stdout).unwrap();
  let (selected, other) = if matches!(scenario, "archives" | "archive_other") {
    ("retained_execution_contracts", "execution_contracts")
  } else {
    ("execution_contracts", "retained_execution_contracts")
  };
  assert_eq!(staged[selected].as_array().unwrap().len(), 1);
  assert_eq!(staged[selected][0]["build_configuration"], build);
  if scenario == "two_verifiers" {
    assert_eq!(
      staged["execution_contracts"][0]["task_digest"],
      document["execution_contracts"][0]["task_digest"]
    );
    assert_eq!(
      staged["retained_execution_implementations"],
      document["retained_execution_implementations"]
    );
  } else {
    assert_eq!(staged["retained_execution_implementations"], json!([]));
  }
  if let Some(addition) = addition {
    assert_eq!(staged["execution_contracts"][0]["task_digest"], addition["new_task"]);
    assert_eq!(staged["retained_execution_contracts"].as_array().unwrap().len(), 1);
    assert_eq!(
      staged["retained_execution_contracts"][0]["task_digest"],
      addition["old_task"]
    );
  } else {
    assert!(staged[other].as_array().is_none_or(Vec::is_empty));
  }
  if matches!(scenario, "archives" | "archive_other") {
    assert_eq!(
      staged[selected][0]["task_digest"],
      document["retained_execution_implementations"][0]["task_digest"]
    );
  }
  if scenario == "archive_other" {
    assert_eq!(staged[selected][0]["identity"], "matching-verifier");
  }
  if project_verifiers {
    assert_eq!(staged["execution_contracts"], document["execution_contracts"]);
    assert_eq!(staged["commands"], json!([document["commands"][0]]));
  }
}
