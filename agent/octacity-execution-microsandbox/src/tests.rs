//! Sandbox planning and configuration boundary tests.

use super::plan::{directory_size, exact_mib, guest_path};
use super::*;
use octacity_execution::{
  FACTORY_OUTPUT_ROOT, FACTORY_SCRATCH_ROOT, FACTORY_SOURCE_ROOT, FactoryExecutionLayout, LocalCacheCapacity,
};

mod retained_images;

fn runner(root: &Path) -> RunnerProgram {
  RunnerProgram {
    release_root: root.to_owned(),
    executable: root.join("octa-runner"),
    plugin_projection: Some(octacity_execution::ExecutionPluginProjection {
      directory: root.join("plugins"),
      lock: root.join("Octa.lock"),
    }),
    external_executable_names: std::collections::BTreeMap::new(),
    external_executables: std::collections::BTreeMap::new(),
  }
}

fn test_capability() -> OciCapability {
  GUEST_CAPABILITY.unwrap_or(OciCapability {
    platform: ExecutionPlatform {
      os: ExecutionOs::Linux,
      architecture: ExecutionArchitecture::Amd64,
    },
    isolation: OciIsolation::Hypervisor,
  })
}

fn engine_config(
  runtime_root: &Path,
  agent_id: &str,
  state_root: &Path,
  work_root: &Path,
  runner_platform: &str,
  cleanup_timeout: Duration,
) -> MicrosandboxEngineConfig {
  let executable = runtime_root.join("msb");
  let libkrunfw = runtime_root.join("libkrunfw");
  fs::write(&executable, []).unwrap();
  fs::write(&libkrunfw, []).unwrap();
  MicrosandboxEngineConfig {
    agent_id: agent_id.to_owned(),
    state_root: state_root.to_owned(),
    work_root: work_root.to_owned(),
    runner_platform: runner_platform.to_owned(),
    executable,
    libkrunfw,
    cleanup_timeout,
    metrics_sample_interval: Duration::from_secs(1),
  }
}

#[test]
fn keeps_microsandbox_state_under_the_agent_state_root() {
  let temporary = tempfile::tempdir().unwrap();
  let Some(platform) = GUEST_PLATFORM else {
    assert!(matches!(
      MicrosandboxEngine::new(engine_config(
        temporary.path(),
        "agent-1",
        temporary.path(),
        temporary.path(),
        "linux-x86_64",
        Duration::from_secs(5)
      )),
      Err(ExecutionError::Unavailable(_))
    ));
    return;
  };
  let backend = MicrosandboxEngine::new(engine_config(
    temporary.path(),
    "agent-1",
    temporary.path(),
    temporary.path(),
    platform,
    Duration::from_secs(5),
  ))
  .unwrap();
  let local = backend.backend.as_local().unwrap();
  let expected_home = temporary.path().canonicalize().unwrap().join("microsandbox");
  assert_eq!(local.config().home.as_deref(), Some(expected_home.as_path()));
  assert_eq!(
    local.cache_dir(),
    expected_home.join("cache"),
    "image cache must use the same home as CLI import"
  );
  assert!(
    MicrosandboxEngine::new(engine_config(
      temporary.path(),
      "",
      temporary.path(),
      temporary.path(),
      platform,
      Duration::from_secs(5)
    ))
    .is_err()
  );
  assert!(
    MicrosandboxEngine::new(engine_config(
      temporary.path(),
      "agent-1",
      Path::new("relative"),
      temporary.path(),
      platform,
      Duration::from_secs(5)
    ))
    .is_err()
  );
  assert!(
    MicrosandboxEngine::new(engine_config(
      temporary.path(),
      "agent-1",
      temporary.path(),
      Path::new("relative"),
      platform,
      Duration::from_secs(5)
    ))
    .is_err()
  );
  assert!(
    MicrosandboxEngine::new(engine_config(
      temporary.path(),
      "agent-1",
      temporary.path(),
      temporary.path(),
      "windows-x86_64",
      Duration::from_secs(5)
    ))
    .is_err()
  );
  let mut invalid_metrics = engine_config(
    temporary.path(),
    "agent-1",
    temporary.path(),
    temporary.path(),
    platform,
    Duration::from_secs(5),
  );
  invalid_metrics.metrics_sample_interval = Duration::ZERO;
  assert!(MicrosandboxEngine::new(invalid_metrics).is_err());
}

#[test]
fn binds_the_configured_runtime_to_the_local_backend() {
  const CHILD: &str = "OCTACITY_TEST_MICROSANDBOX_RUNTIME_BINDING";
  if std::env::var_os(CHILD).is_none() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
      .arg("--exact")
      .arg("tests::binds_the_configured_runtime_to_the_local_backend")
      .arg("--nocapture")
      .env(CHILD, "1")
      .env_remove("MSB_CONFIG_PATH")
      .env_remove("MSB_HOME")
      .env_remove("MSB_PATH")
      .env_remove("MSB_LIBKRUNFW_PATH")
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}\n{}",
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr)
    );
    return;
  }
  let Some(platform) = GUEST_PLATFORM else {
    return;
  };
  let temporary = tempfile::tempdir().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    temporary.path(),
    "agent-1",
    temporary.path(),
    temporary.path(),
    platform,
    Duration::from_secs(5),
  ))
  .unwrap();
  let local = engine.backend.as_local().unwrap();

  assert_eq!(
    local.config().resolve_msb_path().unwrap(),
    temporary.path().join("msb").canonicalize().unwrap()
  );
  assert_eq!(
    local.config().resolve_libkrunfw_path().unwrap(),
    temporary.path().join("libkrunfw").canonicalize().unwrap()
  );
}

#[tokio::test]
async fn rejects_a_workspace_outside_the_configured_work_root() {
  let temporary = tempfile::tempdir().unwrap();
  let work_root = temporary.path().join("work");
  let other_root = temporary.path().join("other");
  fs::create_dir(&work_root).unwrap();
  fs::create_dir(&other_root).unwrap();
  fs::create_dir(other_root.join(".octacity")).unwrap();
  let Some(platform) = GUEST_PLATFORM else {
    return;
  };
  let backend = MicrosandboxEngine::new(engine_config(
    temporary.path(),
    "agent-1",
    temporary.path(),
    &work_root,
    platform,
    Duration::from_secs(5),
  ))
  .unwrap();
  let result = backend
    .start(
      &runner(temporary.path()),
      request(&other_root),
      CancellationToken::new(),
    )
    .await;

  assert!(matches!(result, Err(ExecutionError::Invalid(message)) if message.contains("backend work_root")));

  let cancellation = CancellationToken::new();
  cancellation.cancel();
  let result = backend
    .start(&runner(temporary.path()), request(&work_root), cancellation)
    .await;
  assert!(matches!(result, Err(ExecutionError::Cancelled)));
}

#[tokio::test]
async fn startup_rollback_is_idempotent_when_no_sandbox_was_persisted() {
  let Some(platform) = GUEST_PLATFORM else {
    return;
  };
  let temporary = tempfile::tempdir().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    temporary.path(),
    "agent-1",
    temporary.path(),
    temporary.path(),
    platform,
    Duration::from_secs(1),
  ))
  .unwrap();
  let error = cleanup_named_sandbox_after_start_failure(
    engine.backend,
    "octacity-absent",
    Duration::from_secs(1),
    ExecutionError::TimedOut {
      operation: "fixture startup",
    },
  )
  .await;
  assert!(matches!(
    error,
    ExecutionError::TimedOut {
      operation: "fixture startup"
    }
  ));
}

fn request(workspace: &Path) -> StartExecution {
  StartExecution {
    execution_id: "job-1-attempt-1".to_owned(),
    workspace_root: workspace.to_owned(),
    workspace: workspace.to_owned(),
    data_dir: workspace.join(".octacity"),
    workload_identity: None,
    cache: None,
    factory: None,
    cpu_millis: 2000,
    memory_bytes: 512 * MEBIBYTE,
    writable_disk_bytes: 1024 * MEBIBYTE,
    max_duration: Duration::from_secs(600),
    root: ExecutionTarget::Oci {
      reference:
        "registry.example.com/octacity/build@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
          .to_owned(),
      platform: test_capability().platform,
      isolation: OciIsolation::Hypervisor,
    },
    network: NetworkAccess::Disabled,
  }
}

#[tokio::test]
async fn maps_verified_host_paths_into_the_guest() {
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let release = root.join("release");
  let work_root = root.join("work");
  let job_root = work_root.join("job-1");
  let workspace = job_root.join("workspace");
  fs::create_dir(&release).unwrap();
  fs::create_dir(&work_root).unwrap();
  fs::create_dir(&job_root).unwrap();
  fs::create_dir(&workspace).unwrap();
  fs::create_dir(workspace.join(".octacity")).unwrap();
  let identity_directory = job_root.join("identity");
  fs::create_dir(&identity_directory).unwrap();
  let identity = identity_directory.join("token");
  fs::write(&identity, "signed-jwt").unwrap();
  let cache = root.join("cache");
  let cache_session = job_root.join("cache-session");
  fs::create_dir(&cache_session).unwrap();
  let cache_token = cache_session.join("token");
  let cache_ca = root.join("cache-ca.pem");
  fs::create_dir(&cache).unwrap();
  fs::write(&cache_token, "cache-secret").unwrap();
  fs::write(&cache_ca, "fixture-ca").unwrap();
  let mut request = request(&workspace);
  request.workspace_root = work_root;
  request.workload_identity = Some(identity.clone());
  request.cache = Some(ExecutionCacheMounts {
    capacity_root: cache.clone(),
    local_directory: cache.clone(),
    local_capacity: LocalCacheCapacity::new(2 * 1024 * 1024, 1_900_000, 1_800_000).unwrap(),
    aggregate_max_bytes: 4 * 1024 * 1024,
    token_file: Some(cache_token.clone()),
    ca_certificate_file: Some(cache_ca.clone()),
  });
  let plan = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert_eq!(plan.guest_executable, "/opt/octacity/octa/octa-runner");
  assert_eq!(
    plan.guest_plugin_projection.as_ref().unwrap().directory,
    Path::new("/opt/octacity/octa/plugins")
  );
  assert_eq!(plan.disk_accounting_roots, vec![job_root.clone()]);
  assert_eq!(plan.guest_job_root, "/work");
  assert!(plan.workspace_anchor.is_none());
  assert_eq!(plan.guest_workspace, "/work/workspace");
  assert_eq!(plan.guest_data_dir, Path::new("/work/workspace/.octacity"));
  assert_eq!(plan.root_tmpfs_mib, 256);
  assert_eq!(plan.writable_mounts.len(), 1);
  assert_eq!(plan.writable_mounts[0].host, job_root);
  assert_eq!(plan.writable_mounts[0].guest, "/work");
  assert_eq!(plan.writable_mounts[0].quota_mib, 1023);
  assert_eq!(
    plan.masked_job_directories,
    vec!["/work/cache-session".to_owned(), "/work/identity".to_owned()]
  );
  assert_eq!(plan.workload_identity, Some(identity));
  let cache_plan = plan.cache.unwrap();
  assert_eq!(cache_plan.mounts.capacity_root, cache);
  assert_eq!(cache_plan.mounts.token_file, Some(cache_token));
  assert_eq!(cache_plan.mounts.ca_certificate_file, Some(cache_ca));
  assert_eq!(cache_plan.quota_mib, 2);

  let exposed_identity = job_root.join("exposed-token");
  fs::write(&exposed_identity, "secret").unwrap();
  request.workload_identity = Some(exposed_identity);
  assert!(matches!(
    SandboxPlan::build("agent-1", &runner(&release), &request).await,
    Err(ExecutionError::Invalid(message)) if message.contains("dedicated directory")
  ));
}

#[cfg_attr(
  windows,
  allow(
    clippy::permissions_set_readonly_false,
    reason = "the guarded call restores a Windows file attribute and is not compiled on Unix"
  )
)]
#[tokio::test]
async fn projects_only_the_bounded_factory_roots() {
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let release = root.join("release");
  let work_root = root.join("work");
  let job_root = work_root.join("job-1");
  let source = job_root.join("source");
  let scratch = job_root.join("scratch");
  let output = job_root.join("output");
  let protected = job_root.join("protected");
  let data_dir = scratch.join(".octacity");
  for directory in [
    &release, &work_root, &job_root, &source, &scratch, &output, &protected, &data_dir,
  ] {
    fs::create_dir(directory).unwrap();
  }
  let mut permissions = fs::metadata(&protected).unwrap().permissions();
  permissions.set_readonly(true);
  fs::set_permissions(&protected, permissions).unwrap();
  let mut request = request(&source);
  request.workspace_root = work_root;
  request.data_dir = data_dir;
  request.factory = Some(FactoryExecutionLayout {
    workspace_anchor: false,
    disk_accounting: octacity_execution::ExecutionDiskAccounting::WholeJob,
    tool_channel: None,
    protected_inputs: protected.clone(),
    source: source.clone(),
    source_view: None,
    source_visible: true,
    source_read_only: false,
    source_writable_paths: Vec::new(),
    scratch: scratch.clone(),
    output: output.clone(),
    process_limit: 3,
  });

  let plan = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  let workspace_anchor = job_root.join(".microsandbox-workspace");
  assert!(workspace_anchor.is_dir());
  let mut anchor_entries = fs::read_dir(&workspace_anchor)
    .unwrap()
    .map(|entry| entry.unwrap().file_name())
    .collect::<Vec<_>>();
  anchor_entries.sort();
  assert_eq!(anchor_entries, ["output", "scratch", "source"]);
  assert!(!workspace_anchor.join("protected").exists());
  assert_eq!(plan.guest_workspace, FACTORY_SOURCE_ROOT);
  assert_eq!(plan.workspace_anchor, Some(workspace_anchor));
  assert_eq!(plan.guest_data_dir, Path::new(FACTORY_SCRATCH_ROOT).join(".octacity"));
  assert_eq!(plan.protected_inputs, Some(protected.clone()));
  assert_eq!(plan.process_limit, Some(3));
  assert_eq!(
    plan
      .writable_mounts
      .iter()
      .map(|mount| mount.guest.as_str())
      .collect::<Vec<_>>(),
    [FACTORY_SOURCE_ROOT, FACTORY_SCRATCH_ROOT, FACTORY_OUTPUT_ROOT]
  );
  assert_eq!(
    plan.writable_mounts.iter().map(|mount| mount.quota_mib).sum::<u32>(),
    1024
  );
  assert!(plan.read_only_mounts.is_empty());
  assert!(plan.masked_job_directories.is_empty());

  request.factory.as_mut().unwrap().source_read_only = true;
  let read_only_plan = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert!(
    read_only_plan
      .writable_mounts
      .iter()
      .all(|mount| mount.guest != FACTORY_SOURCE_ROOT)
  );
  assert_eq!(read_only_plan.read_only_mounts.len(), 1);
  assert_eq!(read_only_plan.read_only_mounts[0].host, source);
  assert_eq!(read_only_plan.read_only_mounts[0].guest, FACTORY_SOURCE_ROOT);

  let view = job_root.join("source-view");
  fs::create_dir(&view).unwrap();
  fs::write(view.join("selected.txt"), b"visible").unwrap();
  request.factory.as_mut().unwrap().source_view = Some(view.clone());
  let selected = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert_eq!(
    selected.read_only_mounts[0].host, view,
    "the guest must never receive the complete private checkout for a selected view"
  );
  assert!(selected.writable_mounts.iter().all(|mount| mount.host != source));
  request.factory.as_mut().unwrap().source_view = None;
  fs::remove_dir_all(view).unwrap();

  request.factory.as_mut().unwrap().source_visible = false;
  let black_box = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert_eq!(black_box.guest_workspace, FACTORY_SCRATCH_ROOT);
  assert!(black_box.read_only_mounts.is_empty());
  assert!(
    black_box
      .writable_mounts
      .iter()
      .all(|mount| mount.host != source && mount.guest != FACTORY_SOURCE_ROOT)
  );
  request.factory.as_mut().unwrap().source_visible = true;

  let contracts = source.join("contracts");
  fs::create_dir(&contracts).unwrap();
  request.factory.as_mut().unwrap().source_writable_paths = vec![contracts.clone()];
  let scoped = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert_eq!(scoped.read_only_mounts[0].host, source);
  assert_eq!(
    scoped
      .writable_mounts
      .iter()
      .map(|mount| mount.guest.as_str())
      .collect::<Vec<_>>(),
    [FACTORY_SCRATCH_ROOT, FACTORY_OUTPUT_ROOT, "/workspace/source/contracts"]
  );
  assert_eq!(scoped.writable_mounts[2].host, contracts);
  assert_eq!(
    scoped.writable_mounts.iter().map(|mount| mount.quota_mib).sum::<u32>(),
    1024
  );

  // Qualify the actual five-directory Delivery scope, not just a read-only
  // source with scratch/output. Input materialization still consumes the same
  // total Job allowance before writable growth is distributed.
  fs::write(source.join("preloaded.bin"), vec![0; (MEBIBYTE + 1) as usize]).unwrap();
  request.writable_disk_bytes = 4096 * MEBIBYTE;
  request.factory.as_mut().unwrap().source_writable_paths.clear();
  let read_only = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  let scratch_quota = read_only
    .writable_mounts
    .iter()
    .find(|mount| mount.guest == FACTORY_SCRATCH_ROOT)
    .unwrap()
    .quota_mib;
  let paths = ["tools", "ui", "docs", "openspec/changes", "openspec/specs"].map(|name| source.join(name));
  for path in &paths {
    fs::create_dir_all(path).unwrap();
  }
  request.factory.as_mut().unwrap().source_writable_paths = paths.to_vec();
  let writable = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert_eq!(writable.writable_mounts.len(), 7);
  let actual_scratch = writable
    .writable_mounts
    .iter()
    .find(|mount| mount.guest == FACTORY_SCRATCH_ROOT)
    .unwrap()
    .quota_mib;
  assert_eq!(
    actual_scratch, scratch_quota,
    "approved source paths must not consume scratch capacity"
  );
  assert!(
    actual_scratch >= 1536,
    "the bounded target API generation needs at least its qualified workspace"
  );
  assert!(writable.writable_mounts.iter().all(|mount| mount.quota_mib > 0));
  assert_eq!(
    writable
      .writable_mounts
      .iter()
      .map(|mount| mount.quota_mib)
      .sum::<u32>(),
    4094
  );
  assert_eq!(writable.read_only_mounts[0].host, source);
  assert_eq!(writable.protected_inputs, Some(protected.clone()));
  for path in &paths {
    assert!(writable.writable_mounts.iter().any(|mount| &mount.host == path));
  }
  request.writable_disk_bytes = 9 * MEBIBYTE;
  let minimal = SandboxPlan::build("agent-1", &runner(&release), &request)
    .await
    .unwrap();
  assert!(minimal.writable_mounts.iter().all(|mount| mount.quota_mib == 1));
  request.writable_disk_bytes = 8 * MEBIBYTE;
  assert!(
    matches!(SandboxPlan::build("agent-1", &runner(&release), &request).await,
    Err(ExecutionError::Unavailable(message)) if message.contains("one writable MiB"))
  );
  request.writable_disk_bytes = 4096 * MEBIBYTE;

  fs::write(job_root.join(".microsandbox-workspace/unexpected"), []).unwrap();
  assert!(matches!(
    SandboxPlan::build("agent-1", &runner(&release), &request).await,
    Err(ExecutionError::Invalid(message)) if message.contains("unexpected entry")
  ));

  let mut permissions = fs::metadata(&protected).unwrap().permissions();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    permissions.set_mode(permissions.mode() | 0o200);
  }
  #[cfg(windows)]
  permissions.set_readonly(false);
  fs::set_permissions(protected, permissions).unwrap();
}

#[tokio::test]
async fn rejects_unrepresentable_limits_and_host_roots() {
  let temporary = tempfile::tempdir().unwrap();
  let release = temporary.path().join("release");
  let workspace = temporary.path().join("workspace");
  fs::create_dir(&release).unwrap();
  fs::create_dir(&workspace).unwrap();
  fs::create_dir(workspace.join(".octacity")).unwrap();
  let mut value = request(&workspace);
  value.cpu_millis = 1500;
  assert!(SandboxPlan::build("agent-1", &runner(&release), &value).await.is_err());
  value = request(&workspace);
  value.root = ExecutionTarget::Native {
    platform: test_capability().platform,
  };
  assert!(SandboxPlan::build("agent-1", &runner(&release), &value).await.is_err());

  let value = request(&workspace);
  assert!(matches!(
    SandboxPlan::build("agent-1", &runner(&release), &value).await,
    Err(ExecutionError::Invalid(message)) if message.contains("job-private root")
  ));
}

#[test]
fn constructs_exact_network_policies() {
  assert!(network_policy(&NetworkAccess::Disabled).unwrap().is_none());
  assert!(network_policy(&NetworkAccess::Unrestricted).unwrap().is_some());
  assert!(
    network_policy(&NetworkAccess::Restricted {
      allowed_hosts: vec!["vault.example.com".to_owned()]
    })
    .is_ok()
  );
}

#[tokio::test]
async fn enforces_deadlines_cancellation_and_capability_selection() {
  let temporary = tempfile::tempdir().unwrap();
  let oci_request = request(temporary.path());
  assert_eq!(requested_capability(&oci_request).unwrap(), test_capability());

  let mut native_request = oci_request;
  native_request.root = ExecutionTarget::Native {
    platform: test_capability().platform,
  };
  assert!(matches!(
    requested_capability(&native_request),
    Err(ExecutionError::Unavailable(message)) if message.contains("OCI root image")
  ));

  let cancellation = CancellationToken::new();
  assert_eq!(
    before_deadline(
      Instant::now() + Duration::from_secs(1),
      &cancellation,
      "fixture",
      async { 7 }
    )
    .await
    .unwrap(),
    7
  );

  cancellation.cancel();
  assert!(matches!(
    before_deadline(
      Instant::now() + Duration::from_secs(1),
      &cancellation,
      "fixture",
      async { std::future::pending::<()>().await }
    )
    .await,
    Err(ExecutionError::Cancelled)
  ));

  assert!(matches!(
    before_deadline(Instant::now(), &CancellationToken::new(), "fixture timeout", async {
      std::future::pending::<()>().await
    })
    .await,
    Err(ExecutionError::TimedOut {
      operation: "fixture timeout"
    })
  ));
}

#[test]
fn converts_sdk_durations_without_losing_limits() {
  assert_eq!(duration_seconds_ceil(Duration::ZERO), 0);
  assert_eq!(duration_seconds_ceil(Duration::from_nanos(1)), 1);
  assert_eq!(duration_seconds_ceil(Duration::from_secs(2)), 2);
  assert_eq!(millis(Duration::from_millis(123)), 123);
  assert_eq!(millis(Duration::MAX), u64::MAX);

  assert!(matches!(invalid("invalid"), ExecutionError::Invalid(message) if message == "invalid"));
  assert!(matches!(
    unavailable("unavailable"),
    ExecutionError::Unavailable(message) if message == "unavailable"
  ));
  assert!(matches!(backend("backend"), ExecutionError::Backend(message) if message == "backend"));
}

#[tokio::test]
async fn rejects_exhausted_job_root_quotas_and_invalid_mappings() {
  let temporary = tempfile::tempdir().unwrap();
  let release = temporary.path().join("release");
  let work_root = temporary.path().join("work");
  let job_root = work_root.join("job-1");
  let workspace = job_root.join("workspace");
  fs::create_dir(&release).unwrap();
  fs::create_dir(&work_root).unwrap();
  fs::create_dir(&job_root).unwrap();
  fs::create_dir(&workspace).unwrap();
  fs::create_dir(workspace.join(".octacity")).unwrap();
  fs::write(workspace.join("existing.bin"), vec![0; (MEBIBYTE + 1) as usize]).unwrap();

  let mut value = request(&workspace);
  value.workspace_root = work_root;
  value.writable_disk_bytes = MEBIBYTE;
  assert!(matches!(
    SandboxPlan::build("agent-1", &runner(&release), &value).await,
    Err(ExecutionError::Unavailable(message)) if message.contains("already exceeds")
  ));
  assert!(canonical_runtime_file("runtime", Path::new("relative")).is_err());
  assert_eq!(guest_path("/guest", &workspace, &workspace).unwrap(), "/guest");
  assert!(guest_path("/guest", &workspace, temporary.path()).is_err());
  assert!(exact_mib("memory", MEBIBYTE + 1).is_err());
  assert!(directory_size(&temporary.path().join("missing")).is_err());
}

#[cfg(unix)]
#[test]
fn accounts_for_nested_files_without_following_symlinks() {
  use std::{os::unix::fs::symlink, os::unix::net::UnixListener};

  let temporary = tempfile::tempdir().unwrap();
  let nested = temporary.path().join("nested");
  fs::create_dir(&nested).unwrap();
  fs::write(nested.join("one"), b"1234").unwrap();
  symlink(temporary.path().join("missing-target"), nested.join("ignored-link")).unwrap();

  assert_eq!(directory_size(temporary.path()).unwrap(), 4);

  let socket_root = tempfile::tempdir().unwrap();
  let _listener = UnixListener::bind(socket_root.path().join("socket")).unwrap();
  assert!(matches!(
    directory_size(socket_root.path()),
    Err(ExecutionError::Backend(message)) if message.contains("unsupported special file")
  ));
}

#[test]
fn restricted_literal_addresses_are_exact_ip_rules_and_names_remain_exact_domains() {
  let policy = network_policy(&NetworkAccess::Restricted {
    allowed_hosts: vec![
      "192.0.2.17".to_owned(),
      "2001:db8::23".to_owned(),
      "stage.example.test".to_owned(),
    ],
  })
  .unwrap()
  .unwrap();
  let wire = serde_json::to_value(policy).unwrap();
  assert_eq!(wire["default_egress"], "deny");
  assert_eq!(wire["default_ingress"], "deny");
  assert_eq!(
    wire["rules"],
    serde_json::json!([
      {"direction":"egress", "destination":{"group":"host"}, "protocols":["tcp","udp"],
        "ports":[{"start":53,"end":53}], "action":"allow"},
      {"direction":"egress", "destination":{"cidr":"192.0.2.17/32"}, "protocols":["tcp"],
        "ports":[], "action":"allow"},
      {"direction":"egress", "destination":{"cidr":"2001:db8::23/128"}, "protocols":["tcp"],
        "ports":[], "action":"allow"},
      {"direction":"egress", "destination":{"domain":"stage.example.test"}, "protocols":["tcp"],
        "ports":[], "action":"allow"},
    ])
  );
}

#[test]
fn restricted_microsandbox_host_alias_selects_only_the_explicit_host_destination() {
  let policy = network_policy(&NetworkAccess::Restricted {
    allowed_hosts: vec![
      "host.microsandbox.internal".to_owned(),
      "host.microsandbox.internal.example.test".to_owned(),
    ],
  })
  .unwrap()
  .unwrap();
  let wire = serde_json::to_value(policy).unwrap();
  assert_eq!(wire["default_egress"], "deny");
  assert_eq!(wire["default_ingress"], "deny");
  assert_eq!(
    wire["rules"][1],
    serde_json::json!({
      "direction":"egress", "destination":{"group":"host"}, "protocols":["tcp"], "ports":[], "action":"allow"
    })
  );
  assert_eq!(
    wire["rules"][2],
    serde_json::json!({
      "direction":"egress", "destination":{"domain":"host.microsandbox.internal.example.test"},
      "protocols":["tcp"], "ports":[], "action":"allow"
    })
  );
  assert_eq!(wire["rules"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn a_missing_pinned_image_refuses_locally_before_any_vm_or_registry_access() {
  const CHILD: &str = "OCTACITY_TEST_OFFLINE_IMAGE_CHILD";
  if std::env::var_os(CHILD).is_none() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
      .args([
        "--exact",
        "tests::a_missing_pinned_image_refuses_locally_before_any_vm_or_registry_access",
        "--nocapture",
      ])
      .env(CHILD, "1")
      .env_remove("MSB_HOME")
      .env_remove("MSB_CONFIG_PATH")
      .env_remove("MSB_PATH")
      .env_remove("MSB_LIBKRUNFW_PATH")
      .output()
      .unwrap();
    assert!(
      output.status.success(),
      "{}\n{}",
      String::from_utf8_lossy(&output.stdout),
      String::from_utf8_lossy(&output.stderr)
    );
    return;
  }

  let Some(platform) = GUEST_PLATFORM else {
    return;
  };
  let root = tempfile::tempdir().unwrap();
  let canonical = root.path().canonicalize().unwrap();
  let work = canonical.join("work");
  let release = canonical.join("release");
  let workspace = work.join("job-1/workspace");
  fs::create_dir_all(workspace.join(".octacity")).unwrap();
  fs::create_dir_all(release.join("plugins")).unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    root.path(),
    "agent-1",
    root.path(),
    &work,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only();
  let mut selected = request(&workspace);
  selected.workspace_root = work.clone();
  selected.max_duration = Duration::from_secs(10);
  selected.root = ExecutionTarget::Oci {
    reference: format!("127.0.0.1:1/private-image@sha256:{}", "a".repeat(64)),
    platform: test_capability().platform,
    isolation: OciIsolation::Hypervisor,
  };
  let error = match engine
    .start(&runner(&release), selected.clone(), CancellationToken::new())
    .await
  {
    Err(error) => error,
    Ok(_) => panic!("uncached image cannot start"),
  };
  assert_eq!(
    error.preparation_failure(),
    Some(octacity_execution::ExecutionPreparationFailure::ImageNotCached),
    "expected a local cache miss from the SDK, got {error}"
  );
  assert!(
    format!("{error}").contains("image not cached"),
    "cache miss must not become a registry request: {error}"
  );

  let engine = engine.with_retained_image_archives(vec![canonical.join("delivery-guest")]);
  let error = match engine
    .start(&runner(&release), selected, CancellationToken::new())
    .await
  {
    Err(error) => error,
    Ok(_) => panic!("a missing retained image cannot start"),
  };
  assert_eq!(
    error.preparation_failure(),
    Some(octacity_execution::ExecutionPreparationFailure::ImageNotCached)
  );
  assert!(error.to_string().contains("has no matching retained archive"));
}
