//! Agent configuration parsing and invariant tests.

use std::{fs::File, io::Write as _};

use super::*;
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use octacity_private_fs::test_support::PrivateDirectoryFixture;

mod protected_reader;
mod virtualization;

struct Fixture {
  _temp: PrivateDirectoryFixture,
  config: AgentConfig,
}

impl Fixture {
  fn new() -> Self {
    let temp = PrivateDirectoryFixture::new().unwrap();
    let credential_root = temp.path().join("credentials");
    octacity_private_fs::create_private_directory(&credential_root).unwrap();
    let credential = credential_root.join("credential");
    File::create(&credential).unwrap().write_all(b"token").unwrap();
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      fs::set_permissions(&credential, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let directory = |name: &str| {
      let path = temp.path().join(name);
      fs::create_dir(&path).unwrap();
      path
    };
    let signing_key = ed25519_dalek::SigningKey::from_bytes(&[9; 32]);
    let config = AgentConfig {
      agent_id: "agent-1".to_owned(),
      server_url: "https://octacity.example".to_owned(),
      credential_file: credential,
      tls_ca_certificate_file: None,
      server_signing_keys: BTreeMap::from([(
        "primary".to_owned(),
        BASE64.encode(signing_key.verifying_key().as_bytes()),
      )]),
      labels: BTreeMap::from([("region".to_owned(), "test".to_owned())]),
      work_root: directory("work"),
      state_root: directory("state"),
      octa_release_root: directory("octa"),
      source_plugins_dir: directory("sources"),
      tool_executables: BTreeMap::new(),
      change_set_capture: None,
      protected_reader: None,
      workload_identity_profiles: BTreeMap::new(),
      cache: CacheConfig {
        root: directory("cache"),
        capacity: octa_cache_protocol::LocalCacheCapacity::new(1024 * 1024, 900 * 1024, 800 * 1024).unwrap(),
        max_scopes: 16,
        allow_read: true,
        allow_write: true,
        allowed_remote_origins: vec!["https://cache.example".to_owned()],
        ca_certificate_file: None,
        native_environment_identities: BTreeMap::from([(
          "linux-amd64".to_owned(),
          "rust-1.98-toolchain-v1".to_owned(),
        )]),
        request_timeout_seconds: 30,
        max_parallel_transfers: 4,
      },
      maintenance: MaintenanceConfig {
        work_reserve_bytes: 1024,
        state_reserve_bytes: 1024,
        cache_reserve_bytes: 1024,
        disk_check_interval_seconds: 1,
      },
      enabled_runtime_modes: vec![RuntimeMode::Native],
      allow_native_execution: true,
      native_linux_cgroup_root: Some(directory("cgroup")),
      native_linux_bubblewrap_executable: Some({
        let path = temp.path().join("bwrap");
        File::create(&path).unwrap();
        path
      }),
      native_linux_readonly_paths: Vec::new(),
      native_linux_pids_limit: 4096,
      native_environment: BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]),
      allow_host_execution: false,
      host_environment_identity: None,
      host_environment: BTreeMap::new(),
      host_accounting_max_entries: 1_000_000,
      oci_engines: Vec::new(),
      isolation_providers: Vec::new(),
      virtualization_providers: Vec::new(),
      allow_unrestricted_network: false,
      allowed_network_hosts: vec!["vault.example.com".to_owned()],
      factory_permissions: None,
      factory_credential_profiles: BTreeMap::new(),
      allowed_upload_origins: vec!["https://objects.example".to_owned()],
      max_archive_entries: 10_000,
      upload_timeout_seconds: 30,
      max_output_limits: OutputLimits {
        artifact_count: 10,
        artifact_bytes: 1024,
        report_count: 10,
        report_bytes: 1024,
        single_output_bytes: 1024,
      },
      max_workspace_bytes: 1024,
      diagnostics: Default::default(),
      require_cached_images: false,
      max_spool_bytes: 1024,
      max_spool_records: 32,
      event_batch_max_bytes: 512,
      event_batch_max_records: 16,
      event_channel_capacity: 8,
      poll_timeout_seconds: 30,
      coordinator_request_timeout_seconds: 10,
      coordinator_max_body_bytes: 4 * 1024 * 1024,
      retry_initial_delay_milliseconds: 100,
      retry_max_delay_seconds: 10,
      retry_max_attempts: 4,
      heartbeat_interval_seconds: 5,
      lease_safety_margin_seconds: 15,
      graceful_cancel_timeout_seconds: 5,
      cleanup_timeout_seconds: 10,
      runner_hello_timeout_seconds: 5,
      resource_sample_interval_seconds: 5,
      resource_sample_timeout_seconds: 1,
      max_accounting_failures: 3,
    };
    Self { _temp: temp, config }
  }
}

#[test]
fn validates_a_provisioned_agent() {
  let fixture = Fixture::new();
  let validated = fixture.config.validate().unwrap();
  assert_eq!(validated.signing_keys.len(), 1);
}

#[test]
fn validates_operator_installed_tool_executable_identity() {
  let mut fixture = Fixture::new();
  let executable = fixture
    ._temp
    .path()
    .join(if cfg!(windows) { "codex.exe" } else { "codex" });
  File::create(&executable).unwrap().write_all(b"codex fixture").unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
  }
  fixture.config.tool_executables.insert(
    "codex-cli".to_owned(),
    ToolExecutableConfig {
      standalone: false,
      guest_filename: Some("runtime-helper".to_owned()),
      path: executable.clone(),
      version: "0.161.0".to_owned(),
      platform: "linux-x86_64".to_owned(),
      sha256: "a".repeat(64),
    },
  );

  let validated = fixture.config.validate().unwrap();
  assert_eq!(validated.config.tool_executables["codex-cli"].path, executable);
  assert_eq!(
    validated.config.tool_executables["codex-cli"].guest_filename.as_deref(),
    Some("runtime-helper")
  );
}

#[test]
fn validates_provider_selected_change_set_capture_identity() {
  let mut fixture = Fixture::new();
  let executable = fixture._temp.path().join(if cfg!(windows) { "git.exe" } else { "git" });
  File::create(&executable).unwrap().write_all(b"git fixture").unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
  }
  fixture.config.change_set_capture = Some(ChangeSetCaptureConfig {
    provider: ChangeSetCaptureProvider::Git,
    executable: ToolExecutableConfig {
      guest_filename: None,
      standalone: false,
      path: executable.clone(),
      version: "2.51.0".to_owned(),
      platform: "linux-x86_64".to_owned(),
      sha256: "b".repeat(64),
    },
  });

  let validated = fixture.config.validate().unwrap();
  let capture = validated.config.change_set_capture.unwrap();
  assert_eq!(capture.provider, ChangeSetCaptureProvider::Git);
  assert_eq!(capture.executable.path, executable);
}

#[test]
fn rejects_absent_or_job_writable_tool_executables() {
  let mut absent = Fixture::new();
  absent.config.tool_executables.insert(
    "codex-cli".to_owned(),
    ToolExecutableConfig {
      guest_filename: None,
      standalone: false,
      path: absent._temp.path().join("missing-codex"),
      version: "0.161.0".to_owned(),
      platform: "linux-x86_64".to_owned(),
      sha256: "a".repeat(64),
    },
  );
  assert!(
    absent
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("tool executable")
  );

  let mut writable = Fixture::new();
  let executable = writable.config.work_root.join("codex");
  File::create(&executable).unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
  }
  writable.config.tool_executables.insert(
    "codex-cli".to_owned(),
    ToolExecutableConfig {
      guest_filename: None,
      standalone: false,
      path: executable,
      version: "0.161.0".to_owned(),
      platform: "linux-x86_64".to_owned(),
      sha256: "a".repeat(64),
    },
  );
  assert!(
    writable
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("outside agent-owned writable roots")
  );
}

#[cfg(unix)]
#[test]
fn rejects_tool_executable_writable_by_an_untrusted_local_user() {
  use std::os::unix::fs::PermissionsExt as _;

  let mut fixture = Fixture::new();
  let executable = fixture._temp.path().join("codex");
  File::create(&executable).unwrap();
  fs::set_permissions(&executable, fs::Permissions::from_mode(0o777)).unwrap();
  fixture.config.tool_executables.insert(
    "codex-cli".to_owned(),
    ToolExecutableConfig {
      guest_filename: None,
      standalone: false,
      path: executable,
      version: "0.161.0".to_owned(),
      platform: "linux-x86_64".to_owned(),
      sha256: "a".repeat(64),
    },
  );

  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("writable by group")
  );
}

#[test]
fn permits_an_inventory_only_agent_without_execution_backends() {
  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes.clear();
  fixture.config.allow_native_execution = false;
  fixture.config.native_linux_cgroup_root = None;
  fixture.config.native_linux_bubblewrap_executable = None;
  fixture.config.native_linux_readonly_paths.clear();
  fixture.config.native_linux_pids_limit = 0;
  fixture.config.native_environment.clear();

  let validated = fixture.config.validate().unwrap();
  assert!(validated.runtimes.is_empty());
}

#[test]
fn validates_disk_pressure_reserves_without_overflow() {
  let mut fixture = Fixture::new();
  fixture.config.maintenance.disk_check_interval_seconds = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("disk_check_interval")
  );

  let mut fixture = Fixture::new();
  fixture.config.maintenance.work_reserve_bytes = u64::MAX;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("work reserve")
  );

  let mut fixture = Fixture::new();
  fixture.config.maintenance.state_reserve_bytes = u64::MAX;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("state reserve")
  );

  let mut fixture = Fixture::new();
  fixture.config.max_output_limits.artifact_bytes = u64::MAX;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("output limits")
  );

  let mut fixture = Fixture::new();
  fixture.config.maintenance.cache_reserve_bytes = u64::MAX;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("cache reserve")
  );
}

#[test]
fn validates_local_network_and_output_policy() {
  let mut fixture = Fixture::new();
  assert!(fixture.config.clone().validate().is_ok());

  fixture
    .config
    .allowed_network_hosts
    .push("vault.example.com".to_owned());
  assert!(fixture.config.clone().validate().is_err());
  fixture.config.allowed_network_hosts.pop();
  fixture.config.allowed_network_hosts.push(" bad.example.com".to_owned());
  assert!(fixture.config.clone().validate().is_err());
  fixture.config.allowed_network_hosts.pop();

  fixture.config.max_output_limits.single_output_bytes = 2048;
  assert!(fixture.config.validate().is_err());
}

#[test]
fn validates_restricted_workload_identity_profiles() {
  let mut fixture = Fixture::new();
  let identity_root = fixture._temp.path().join("identities");
  octacity_private_fs::create_private_directory(&identity_root).unwrap();
  let identity = identity_root.join("identity");
  File::create(&identity).unwrap().write_all(b"signed-jwt").unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&identity, fs::Permissions::from_mode(0o600)).unwrap();
  }
  fixture
    .config
    .workload_identity_profiles
    .insert("ci".to_owned(), identity.clone());
  let validated = fixture.config.validate().unwrap();
  assert_eq!(
    validated.config.workload_identity_profiles["ci"],
    identity.canonicalize().unwrap()
  );

  let mut fixture = Fixture::new();
  fixture
    .config
    .workload_identity_profiles
    .insert("ci\ninvalid".to_owned(), identity);
  assert!(fixture.config.validate().unwrap_err().to_string().contains("control"));

  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;

    let mut fixture = Fixture::new();
    let identity_directory = fixture._temp.path().join("replaceable-identity");
    fs::create_dir(&identity_directory).unwrap();
    fs::set_permissions(&identity_directory, fs::Permissions::from_mode(0o777)).unwrap();
    let identity = identity_directory.join("token");
    File::create(&identity).unwrap().write_all(b"signed-jwt").unwrap();
    fs::set_permissions(&identity, fs::Permissions::from_mode(0o600)).unwrap();
    fixture
      .config
      .workload_identity_profiles
      .insert("ci".to_owned(), identity);
    assert!(
      fixture
        .config
        .validate()
        .unwrap_err()
        .to_string()
        .contains("must not be writable")
    );
  }
}

#[test]
fn rejects_native_execution_without_explicit_consent() {
  let mut fixture = Fixture::new();
  fixture.config.allow_native_execution = false;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("allow_native_execution")
  );
}

#[test]
fn host_execution_requires_explicit_consent_identity_and_clean_environment() {
  let mut fixture = Fixture::new();
  fixture.config.allow_host_execution = true;
  fixture.config.allow_unrestricted_network = true;
  assert!(
    fixture
      .config
      .clone()
      .validate()
      .unwrap_err()
      .to_string()
      .contains("PATH")
  );

  fixture
    .config
    .host_environment
    .insert("PATH".to_owned(), "/usr/bin:/bin".to_owned());
  assert!(
    fixture
      .config
      .clone()
      .validate()
      .unwrap_err()
      .to_string()
      .contains("host_environment_identity")
  );

  fixture.config.host_environment_identity = Some("host-toolchain-v1".to_owned());
  let validated = fixture.config.validate().unwrap();
  assert!(
    validated
      .runtimes
      .iter()
      .any(|runtime| matches!(runtime, ValidatedRuntimeConfig::Host {
    environment_identity,
    environment,
  } if environment_identity.as_str() == "host-toolchain-v1" && environment.contains_key("PATH")))
  );
}

#[test]
fn host_execution_requires_an_honest_network_and_accounting_policy() {
  let mut fixture = Fixture::new();
  fixture.config.allow_host_execution = true;
  fixture.config.host_environment_identity = Some("host-toolchain-v1".to_owned());
  fixture.config.host_environment = BTreeMap::from([("PATH".to_owned(), "/usr/bin:/bin".to_owned())]);

  assert!(
    fixture
      .config
      .clone()
      .validate()
      .unwrap_err()
      .to_string()
      .contains("allow_unrestricted_network")
  );

  fixture.config.allow_unrestricted_network = true;
  fixture.config.host_accounting_max_entries = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("host_accounting_max_entries")
  );
}

#[test]
fn disabled_host_execution_rejects_dormant_host_settings() {
  let mut fixture = Fixture::new();
  fixture.config.host_environment_identity = Some("unused-host".to_owned());
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("only valid when allow_host_execution")
  );
}

#[test]
fn validates_backend_configuration_as_one_explicit_mode() {
  let mut fixture = Fixture::new();
  fixture.config.native_linux_cgroup_root = None;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("native_linux_cgroup_root")
  );

  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Native, RuntimeMode::Native];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("duplicates")
  );

  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Oci];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("only valid")
  );
}

#[test]
fn requires_explicit_non_duplicate_oci_engines() {
  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Oci];
  fixture.config.native_linux_cgroup_root = None;
  fixture.config.native_linux_bubblewrap_executable = None;
  fixture.config.native_linux_readonly_paths.clear();
  fixture.config.native_linux_pids_limit = 0;
  fixture.config.native_environment.clear();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("oci_engine")
  );

  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Oci];
  fixture.config.native_linux_cgroup_root = None;
  fixture.config.native_linux_bubblewrap_executable = None;
  fixture.config.native_linux_readonly_paths.clear();
  fixture.config.native_linux_pids_limit = 0;
  fixture.config.native_environment.clear();
  let executable = fixture._temp.path().join("msb");
  let libkrunfw = fixture._temp.path().join("libkrunfw");
  File::create(&executable).unwrap();
  File::create(&libkrunfw).unwrap();
  fixture.config.oci_engines = vec![OciEngineConfig::Microsandbox {
    executable,
    libkrunfw,
    metrics_sample_interval_seconds: 1,
  }];
  let mut invalid_interval = fixture.config.clone();
  let OciEngineConfig::Microsandbox {
    metrics_sample_interval_seconds,
    ..
  } = &mut invalid_interval.oci_engines[0]
  else {
    unreachable!();
  };
  *metrics_sample_interval_seconds = 0;
  assert!(
    invalid_interval
      .validate()
      .unwrap_err()
      .to_string()
      .contains("metrics_sample_interval_seconds")
  );
  assert!(fixture.config.validate().is_ok());

  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Oci];
  fixture.config.native_linux_cgroup_root = None;
  fixture.config.native_linux_bubblewrap_executable = None;
  fixture.config.native_linux_readonly_paths.clear();
  fixture.config.native_linux_pids_limit = 0;
  fixture.config.native_environment.clear();
  fixture.config.oci_engines = vec![OciEngineConfig::Containerd {
    endpoint: fixture._temp.path().join("containerd.sock"),
    namespace: "octacity".to_owned(),
    snapshotter: "overlayfs".to_owned(),
    runtime: "io.containerd.runc.v2".to_owned(),
    registry_config_dir: None,
    pids_limit: 4096,
    open_files_limit: 65536,
  }];
  assert!(fixture.config.validate().is_ok());

  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Oci];
  fixture.config.native_linux_cgroup_root = None;
  fixture.config.native_linux_bubblewrap_executable = None;
  fixture.config.native_linux_readonly_paths.clear();
  fixture.config.native_linux_pids_limit = 0;
  fixture.config.native_environment.clear();
  let executable = fixture._temp.path().join("msb");
  let libkrunfw = fixture._temp.path().join("libkrunfw");
  File::create(&executable).unwrap();
  File::create(&libkrunfw).unwrap();
  fixture.config.oci_engines = vec![
    OciEngineConfig::Microsandbox {
      executable: executable.clone(),
      libkrunfw: libkrunfw.clone(),
      metrics_sample_interval_seconds: 1,
    },
    OciEngineConfig::Microsandbox {
      executable,
      libkrunfw,
      metrics_sample_interval_seconds: 1,
    },
  ];
  assert!(fixture.config.validate().unwrap_err().to_string().contains("duplicate"));
}

#[test]
fn validates_provider_neutral_containerd_isolation_independently_of_legacy_oci() {
  let mut fixture = Fixture::new();
  fixture.config.isolation_providers = vec![IsolationProviderConfig::Containerd {
    environment_identity: ExecutionEnvironmentId::new("containerd-linux-arm64-v1").unwrap(),
    endpoint: fixture._temp.path().join("containerd.sock"),
    namespace: "octacity-isolation".to_owned(),
    snapshotter: "overlayfs".to_owned(),
    runtime: "io.containerd.runc.v2".to_owned(),
    registry_config_dir: None,
    pids_limit: 4096,
    open_files_limit: 65536,
  }];

  let validated = fixture.config.clone().validate().unwrap();
  assert!(
    validated
      .runtimes
      .iter()
      .any(|runtime| matches!(runtime, ValidatedRuntimeConfig::Isolation { .. }))
  );

  fixture.config.enabled_runtime_modes.push(RuntimeMode::Oci);
  fixture.config.oci_engines = vec![OciEngineConfig::Containerd {
    endpoint: fixture._temp.path().join("legacy-containerd.sock"),
    namespace: "octacity-legacy".to_owned(),
    snapshotter: "overlayfs".to_owned(),
    runtime: "io.containerd.runc.v2".to_owned(),
    registry_config_dir: None,
    pids_limit: 4096,
    open_files_limit: 65536,
  }];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("cannot own legacy OCI and v2 isolation")
  );
}

#[test]
fn validates_apple_vf_as_a_distinct_provider_neutral_isolation_route() {
  let mut fixture = Fixture::new();
  let executable = fixture._temp.path().join("container");
  File::create(&executable).unwrap();
  fixture.config.isolation_providers = vec![IsolationProviderConfig::AppleVf {
    environment_identity: ExecutionEnvironmentId::new("apple-vf-macos-arm64-v1").unwrap(),
    executable: executable.clone(),
    open_files_limit: 65536,
  }];

  let validated = fixture.config.clone().validate().unwrap();
  assert!(matches!(
    &validated.runtimes.last().unwrap(),
    ValidatedRuntimeConfig::Isolation { providers }
      if matches!(providers.as_slice(), [IsolationProviderConfig::AppleVf { executable: configured, .. }] if configured == &executable.canonicalize().unwrap())
  ));

  fixture
    .config
    .isolation_providers
    .push(IsolationProviderConfig::AppleVf {
      environment_identity: ExecutionEnvironmentId::new("apple-vf-duplicate-v1").unwrap(),
      executable,
      open_files_limit: 65536,
    });
  assert!(fixture.config.validate().unwrap_err().to_string().contains("duplicate"));
}

#[test]
fn requires_a_complete_explicit_native_environment() {
  let mut fixture = Fixture::new();
  fixture.config.native_environment.clear();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must define a non-empty PATH")
  );

  let mut fixture = Fixture::new();
  fixture
    .config
    .native_environment
    .insert("INVALID=NAME".to_owned(), "value".to_owned());
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("invalid name")
  );

  let mut fixture = Fixture::new();
  fixture.config.enabled_runtime_modes = vec![RuntimeMode::Oci];
  fixture.config.native_linux_cgroup_root = None;
  fixture.config.native_linux_bubblewrap_executable = None;
  fixture.config.native_linux_readonly_paths.clear();
  fixture.config.native_linux_pids_limit = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("native_environment is only valid")
  );
}

#[test]
fn rejects_overlapping_roots() {
  let mut fixture = Fixture::new();
  fixture.config.state_root = fixture.config.work_root.join("state");
  fs::create_dir(&fixture.config.state_root).unwrap();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must not overlap")
  );
}

#[cfg(unix)]
#[test]
fn rejects_a_work_root_writable_by_other_users() {
  use std::os::unix::fs::PermissionsExt as _;

  let fixture = Fixture::new();
  fs::set_permissions(&fixture.config.work_root, fs::Permissions::from_mode(0o777)).unwrap();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must not be writable by group or other users")
  );
}

#[test]
fn rejects_non_origin_upload_urls() {
  let mut fixture = Fixture::new();
  fixture.config.allowed_upload_origins = vec!["https://objects.example/bucket".to_owned()];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("only scheme")
  );
}

#[test]
fn validates_upload_origins_limits_and_lease_timing() {
  let mut fixture = Fixture::new();
  fixture.config.allowed_upload_origins.clear();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("at least one")
  );

  let mut fixture = Fixture::new();
  fixture.config.allowed_upload_origins = vec![
    "https://OBJECTS.example:443".to_owned(),
    "https://objects.example".to_owned(),
  ];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("duplicates")
  );

  let mut fixture = Fixture::new();
  fixture.config.max_workspace_bytes = 0;
  assert!(fixture.config.validate().unwrap_err().to_string().contains("limits"));

  let mut fixture = Fixture::new();
  fixture.config.poll_timeout_seconds = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("poll_timeout_seconds")
  );

  let mut fixture = Fixture::new();
  fixture.config.coordinator_max_body_bytes = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("coordinator body")
  );

  let mut fixture = Fixture::new();
  fixture.config.coordinator_max_body_bytes =
    fixture.config.event_batch_max_bytes + octacity_protocol::MAX_APPEND_REQUEST_OVERHEAD_BYTES - 1;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("protocol metadata")
  );

  let mut fixture = Fixture::new();
  fixture.config.retry_initial_delay_milliseconds = fixture.config.retry_max_delay_seconds * 1000 + 1;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("retry_initial_delay_milliseconds")
  );

  let mut fixture = Fixture::new();
  fixture.config.heartbeat_interval_seconds = fixture.config.lease_safety_margin_seconds;
  assert!(fixture.config.validate().unwrap_err().to_string().contains("shorter"));
}

#[test]
fn rejects_invalid_identity_and_server_material() {
  let mut fixture = Fixture::new();
  fixture.config.labels.insert(String::new(), "value".to_owned());
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("label name")
  );

  let mut fixture = Fixture::new();
  fixture.config.server_signing_keys.clear();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("at least one")
  );

  let mut fixture = Fixture::new();
  fixture
    .config
    .server_signing_keys
    .insert("primary".to_owned(), "not-base64".to_owned());
  assert!(fixture.config.validate().unwrap_err().to_string().contains("base64"));

  let mut fixture = Fixture::new();
  fixture.config.server_url = "http://octacity.example".to_owned();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must use https")
  );

  for server_url in ["http://localhost:8080", "http://127.0.0.1:8080", "http://[::1]:8080"] {
    let mut fixture = Fixture::new();
    fixture.config.server_url = server_url.to_owned();
    fixture.config.validate().unwrap();
  }

  let mut fixture = Fixture::new();
  fixture.config.server_url = "https://octacity.example/api".to_owned();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("only scheme")
  );
}

#[test]
fn validates_cache_capacity_origins_and_native_runtime_identity() {
  let mut fixture = Fixture::new();
  fixture.config.cache.capacity.low_watermark_bytes = fixture.config.cache.capacity.high_watermark_bytes + 1;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("cache capacity")
  );

  let mut fixture = Fixture::new();
  fixture.config.cache.max_scopes = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("max_scopes")
  );

  let mut fixture = Fixture::new();
  fixture.config.cache.allowed_remote_origins = vec!["https://cache.example/path".to_owned()];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("only scheme")
  );

  let mut fixture = Fixture::new();
  fixture.config.cache.allowed_remote_origins = vec!["http://localhost".to_owned()];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must use https")
  );

  let mut fixture = Fixture::new();
  fixture
    .config
    .cache
    .native_environment_identities
    .insert("linux-amd64".to_owned(), String::new());
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must contain")
  );

  let mut fixture = Fixture::new();
  fixture.config.cache.root = fixture.config.state_root.clone();
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("must not overlap")
  );
}

#[test]
fn protects_the_remote_cache_ca_as_trust_material() {
  let mut fixture = Fixture::new();
  let certificate = fixture.config.state_root.join("cache-ca.pem");
  File::create(&certificate).unwrap().write_all(b"public-ca").unwrap();
  fixture.config.cache.ca_certificate_file = Some(certificate.clone());

  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&certificate, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
      fixture
        .config
        .clone()
        .validate()
        .unwrap_err()
        .to_string()
        .contains("cache.ca_certificate_file")
    );
    fs::set_permissions(&certificate, fs::Permissions::from_mode(0o600)).unwrap();
  }

  assert!(fixture.config.validate().is_ok());
}

#[test]
fn protects_the_transport_ca_as_trust_material() {
  let mut fixture = Fixture::new();
  let certificate = fixture.config.state_root.join("transport-ca.pem");
  File::create(&certificate).unwrap().write_all(b"public-ca").unwrap();
  fixture.config.tls_ca_certificate_file = Some(certificate.clone());

  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&certificate, fs::Permissions::from_mode(0o644)).unwrap();
    assert!(
      fixture
        .config
        .clone()
        .validate()
        .unwrap_err()
        .to_string()
        .contains("tls_ca_certificate_file")
    );
    fs::set_permissions(&certificate, fs::Permissions::from_mode(0o600)).unwrap();
  }

  let validated = fixture.config.validate().unwrap();
  assert_eq!(
    validated.config.tls_ca_certificate_file.as_deref(),
    Some(certificate.canonicalize().unwrap().as_path())
  );
}

#[test]
fn rejects_unknown_configuration_fields() {
  assert!(toml::from_str::<AgentConfig>("agent_id = 'a'\nunknown = true").is_err());
}

#[test]
fn example_configuration_stays_parseable() {
  let examples = [
    include_str!("../../../docs/reference/examples/agent.example.toml"),
    include_str!("../../../docs/reference/examples/agent.linux-arm64.example.toml"),
    include_str!("../../../docs/reference/examples/agent.macos.example.toml"),
    include_str!("../../../docs/reference/examples/agent.windows.example.toml"),
  ];
  let configs = examples
    .into_iter()
    .map(|example| toml::from_str::<AgentConfig>(example).unwrap())
    .collect::<Vec<_>>();
  assert_eq!(configs[0].agent_id, "linux-builder-01");
  assert_eq!(configs[1].agent_id, "linux-arm64-builder-01");
  assert_eq!(configs[2].agent_id, "macos-builder-01");
  assert_eq!(configs[3].agent_id, "windows-builder-01");
  for config in configs {
    assert!(decode_signing_key("primary", &config.server_signing_keys["primary"]).is_ok());
  }
}

#[test]
fn native_credential_profile_accepts_a_bounded_operator_access_check() {
  let mut fixture = Fixture::new();
  let path = fixture._temp.path().join("auth.json");
  let program = fixture._temp.path().join("check");
  let source: FactoryCredentialProfileConfig = toml::from_str(&format!(
    "path = {}\ndestination = 'codex/auth.json'\npersist_updates = true\n\
     [access_check]\nprogram = {}\narguments = ['--check']\ntimeout_seconds = 40\n",
    toml::Value::String(path.to_string_lossy().into_owned()),
    toml::Value::String(program.to_string_lossy().into_owned()),
  ))
  .expect("an installed credential owner can check access before task execution");
  fixture
    .config
    .factory_credential_profiles
    .insert("model-login".into(), source);
  fixture.config.validate().unwrap();
}

#[test]
fn native_login_profile_is_a_private_file_reference_without_reading_optional_values() {
  let mut fixture = Fixture::new();
  let path = fixture._temp.path().join("native-login.json");
  let source: FactoryCredentialProfileConfig = toml::from_str(&format!(
    "path = {}\ndestination = 'codex/auth.json'\nsensitive_fields = ['/tokens']\npersist_updates = true\n",
    toml::Value::String(path.to_string_lossy().into_owned())
  ))
  .unwrap();
  fixture
    .config
    .factory_credential_profiles
    .insert("model-login".into(), source);
  let validated = fixture.config.validate().unwrap();
  match &validated.config.factory_credential_profiles["model-login"] {
    FactoryCredentialProfileConfig::JsonFile {
      path: installed,
      destination,
      sensitive_fields,
      persist_updates,
      access_check,
    } => {
      assert_eq!(installed, &path);
      assert_eq!(destination, "codex/auth.json");
      assert_eq!(sensitive_fields.as_deref(), Some(["/tokens".to_owned()].as_slice()));
      assert!(*persist_updates);
      assert!(access_check.is_none());
    }
    _ => panic!("the native login must not be interpreted as named API-key variables"),
  }
  assert!(!path.exists(), "disabled Factory does not load optional credentials");
}

#[test]
fn native_login_destination_cannot_escape_private_execution_credentials() {
  for destination in [
    "",
    "../auth.json",
    "/auth.json",
    "codex/../../auth.json",
    "codex\\auth.json",
    "C:auth.json",
  ] {
    let mut fixture = Fixture::new();
    fixture.config.factory_credential_profiles.insert(
      "model-login".into(),
      FactoryCredentialProfileConfig::JsonFile {
        path: fixture._temp.path().join("native-login.json"),
        destination: destination.into(),
        sensitive_fields: None,
        persist_updates: false,
        access_check: None,
      },
    );
    assert!(
      fixture.config.validate().is_err(),
      "destination must remain a relative private credential path: {destination}"
    );
  }
}

#[test]
fn private_factory_profile_files_are_operator_references_without_reading_secret_values() {
  let mut fixture = Fixture::new();
  let variables_file = fixture._temp.path().join("private-model-values.json");
  // The configuration boundary validates references. Disabled Factory must
  // not require this optional dependency or read its secret contents.
  fixture.config.factory_credential_profiles = BTreeMap::from([(
    "Operator.Model-1".to_owned(),
    FactoryCredentialProfileConfig::Variables(variables_file.clone()),
  )]);
  let validated = fixture.config.validate().unwrap();
  assert_eq!(
    validated.config.factory_credential_profiles["Operator.Model-1"],
    FactoryCredentialProfileConfig::Variables(variables_file.clone())
  );
  assert!(!variables_file.exists());
}

#[test]
fn private_factory_profile_references_cannot_name_paths_or_job_storage() {
  for identity in ["", "../profile", "profile/name", "model provider", "profile\n"] {
    let mut fixture = Fixture::new();
    fixture.config.factory_credential_profiles.insert(
      identity.to_owned(),
      FactoryCredentialProfileConfig::Variables(fixture._temp.path().join("private-model-values.json")),
    );
    assert!(fixture.config.validate().is_err(), "invalid logical profile identity");
  }
  for root in 0..5 {
    let mut fixture = Fixture::new();
    let path = match root {
      0 => &fixture.config.work_root,
      1 => &fixture.config.state_root,
      2 => &fixture.config.cache.root,
      3 => &fixture.config.octa_release_root,
      _ => &fixture.config.source_plugins_dir,
    }
    .join("private-values.json");
    fixture.config.factory_credential_profiles.insert(
      "operator-model".to_owned(),
      FactoryCredentialProfileConfig::Variables(path),
    );
    assert!(
      fixture.config.validate().is_err(),
      "private profile cannot occupy job or installation storage"
    );
  }
}

#[test]
fn diagnostic_archive_policy_is_bounded_and_reserved_before_work() {
  let mut fixture = Fixture::new();
  assert_eq!(fixture.config.diagnostics.max_attempt_bytes, 16 * 1024 * 1024);
  assert_eq!(fixture.config.diagnostics.max_total_bytes, 128 * 1024 * 1024);
  assert_eq!(fixture.config.diagnostics.max_archives, 32);
  let baseline = fixture.config.disk_reservations().unwrap();
  fixture.config.diagnostics.max_total_bytes += 1024;
  assert_eq!(
    fixture.config.disk_reservations().unwrap().state_bytes,
    baseline.state_bytes + 1024
  );
  fixture.config.diagnostics.max_attempt_bytes = 0;
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("diagnostic")
  );
}
