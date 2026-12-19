//! Runs `octa-runner` inside an attached Microsandbox microVM.
//!
//! The adapter maps the backend-neutral execution contract to one ephemeral,
//! digest-pinned sandbox. Ordinary jobs receive one writable job-root mount;
//! Factory jobs receive only their source, scratch, and output roots, with the
//! remaining aggregate Job quota partitioned across them. The OCI root overlay is RAM-backed and therefore
//! charged to the VM memory limit. The verified Octa release is mounted
//! read-only. Runner stdin/stdout/stderr remain byte streams, so the
//! higher-level supervisor uses exactly the same protocol in Native and
//! isolated execution. A task-scoped SDK backend keeps Microsandbox databases,
//! images, logs, and VM state under the agent's configured state root instead
//! of ambient user directories.

#![warn(missing_docs)]

use std::{
  fs,
  path::{Path, PathBuf},
  time::Duration,
};

use async_trait::async_trait;
use microsandbox::{
  Backend, ExecControl, ExecEvent, LocalBackend, NetworkPolicy, Sandbox,
  sandbox::{MountBuilder, RlimitResource, SecurityProfile},
  with_backend,
};
use octacity_execution::{
  CACHE_CA_CERTIFICATE_PATH, CACHE_DIRECTORY_PATH, CACHE_TOKEN_PATH, ExecutionArchitecture, ExecutionCacheMounts,
  ExecutionError, ExecutionExit, ExecutionIo, ExecutionOs, ExecutionPaths, ExecutionPlatform, ExecutionReader,
  ExecutionTarget, ExecutionWriter, FACTORY_PROTECTED_INPUT_ROOT, NetworkAccess, OciIsolation, ResourceUsage,
  RunnerProgram, RunningExecution, StartExecution, WORKLOAD_IDENTITY_PATH,
};
use octacity_execution_oci::{OciCapability, OciEngine};
use sha2::{Digest as _, Sha256};
use tokio::{
  io::{AsyncReadExt as _, AsyncWriteExt as _},
  sync::oneshot,
  task::JoinHandle,
  time::{Instant, timeout, timeout_at},
};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info, warn};

/// Stable scheduler and diagnostics identifier for this execution engine.
pub const MICROSANDBOX_ENGINE_NAME: &str = "microsandbox";

mod execution;
mod plan;
mod retained_images;
pub use retained_images::prepare_installed_guest;

use execution::{MicrosandboxExecution, pump_events, pump_stdin};
use plan::{SandboxPlan, canonical_runtime_file, directory_size_roots_async};

const STREAM_BUFFER_BYTES: usize = 64 * 1024;
const MEBIBYTE: u64 = 1024 * 1024;
const OWNER_LABEL: &str = "octacity.agent";
const GUEST_PLATFORM: Option<&str> = if cfg!(all(
  any(target_os = "linux", target_os = "windows"),
  target_arch = "x86_64"
)) {
  Some("linux-x86_64")
} else if cfg!(any(
  all(target_os = "linux", target_arch = "aarch64"),
  all(target_os = "macos", target_arch = "aarch64"),
  all(target_os = "windows", target_arch = "aarch64")
)) {
  Some("linux-aarch64")
} else {
  None
};
const GUEST_CAPABILITY: Option<OciCapability> = if cfg!(all(
  any(target_os = "linux", target_os = "windows"),
  target_arch = "x86_64"
)) {
  Some(OciCapability {
    platform: ExecutionPlatform {
      os: ExecutionOs::Linux,
      architecture: ExecutionArchitecture::Amd64,
    },
    isolation: OciIsolation::Hypervisor,
  })
} else if cfg!(any(
  all(target_os = "linux", target_arch = "aarch64"),
  all(target_os = "macos", target_arch = "aarch64"),
  all(target_os = "windows", target_arch = "aarch64")
)) {
  Some(OciCapability {
    platform: ExecutionPlatform {
      os: ExecutionOs::Linux,
      architecture: ExecutionArchitecture::Arm64,
    },
    isolation: OciIsolation::Hypervisor,
  })
} else {
  None
};

/// OCI hypervisor engine using the official embedded Microsandbox Rust SDK.
pub struct MicrosandboxEngine {
  agent_id: String,
  work_root: PathBuf,
  executable: PathBuf,
  libkrunfw: PathBuf,
  backend: std::sync::Arc<dyn Backend>,
  cleanup_timeout: Duration,
  metrics_sample_interval: Duration,
  require_cached_images: bool,
  retained_image_archives: Vec<PathBuf>,
  retained_image_space_reserve: u64,
}

/// Operator-installed Microsandbox runtime and agent-owned state roots.
#[derive(Clone, Debug)]
pub struct MicrosandboxEngineConfig {
  /// Stable agent owner identifier placed on sandbox labels.
  pub agent_id: String,
  /// Agent-owned root for Microsandbox persistent state.
  pub state_root: PathBuf,
  /// Agent-owned job workspace root.
  pub work_root: PathBuf,
  /// Linux guest platform required by the installed runner.
  pub runner_platform: String,
  /// Exact `msb` executable.
  pub executable: PathBuf,
  /// Exact libkrun firmware library.
  pub libkrunfw: PathBuf,
  /// Bound for sandbox cleanup operations.
  pub cleanup_timeout: Duration,
  /// Interval at which the SDK collects microVM accounting samples.
  pub metrics_sample_interval: Duration,
}

impl MicrosandboxEngine {
  /// Requires operator-prepared image bytes; never contacts a registry during Job startup.
  #[must_use]
  pub fn with_cached_images_only(mut self) -> Self {
    self.require_cached_images = true;
    self
  }

  /// Enables on-demand recovery from operator-owned retained archive directories.
  #[must_use]
  pub fn with_retained_image_archives(mut self, directories: Vec<PathBuf>) -> Self {
    self.retained_image_archives = directories;
    self
  }

  /// Keeps the operator's free-space margins available during a cold image import.
  #[must_use]
  pub fn with_retained_image_space_reserve(mut self, bytes: u64) -> Self {
    self.retained_image_space_reserve = bytes;
    self
  }

  /// Filesystem destination of retained image staging for this local backend.
  pub fn image_cache_directory(&self) -> Result<PathBuf, ExecutionError> {
    self
      .backend
      .as_local()
      .map(LocalBackend::cache_dir)
      .ok_or_else(|| backend("retained images require a local Microsandbox backend"))
  }

  /// Qualifies the actual SDK-selected guest payload for filtered source views
  /// and file overlays. A version string or ambient feature flag is insufficient.
  /// Rechecking also prevents a changed installation from starting another VM.
  #[must_use]
  pub fn supports_selected_source_visibility(&self) -> bool {
    if !cfg!(unix) {
      return false;
    }
    let Some(local) = self.backend.as_local() else {
      return false;
    };
    let Some(path) = &local.config().paths.agentd else {
      return false;
    };
    // Match the SDK's maximum guest payload size; contents are never Job data.
    let Ok(bytes) = octacity_private_fs::read_bounded_regular_file(path, 128 * 1024 * 1024) else {
      return false;
    };
    let digest = hex::encode(Sha256::digest(bytes));
    let architecture = match GUEST_PLATFORM {
      Some("linux-aarch64") => "agentd-aarch64",
      Some("linux-x86_64") => "agentd-x86_64",
      _ => return false,
    };
    include_str!("../../../config/runtime/microsandbox-agentd-v1/SHA256SUMS")
      .lines()
      .any(|line| {
        let mut fields = line.split_whitespace();
        fields.next() == Some(digest.as_str()) && fields.next() == Some(architecture) && fields.next().is_none()
      })
  }

  /// Validates operator-owned runtime paths and initializes an isolated SDK backend.
  pub fn new(config: MicrosandboxEngineConfig) -> Result<Self, ExecutionError> {
    let MicrosandboxEngineConfig {
      agent_id,
      state_root,
      work_root,
      runner_platform,
      executable,
      libkrunfw,
      cleanup_timeout,
      metrics_sample_interval,
    } = config;
    let guest_platform = GUEST_PLATFORM.ok_or_else(|| {
      unavailable(format!(
        "Microsandbox execution is unsupported on {}-{}; supported hosts are Linux x86_64/aarch64, macOS aarch64, and Windows x86_64/aarch64 with WHP",
        std::env::consts::OS,
        std::env::consts::ARCH
      ))
    })?;
    if runner_platform != guest_platform {
      return Err(invalid(format!(
        "Microsandbox on this host requires runner platform '{guest_platform}', got '{runner_platform}'"
      )));
    }
    if agent_id.trim().is_empty() || agent_id.chars().any(char::is_control) {
      return Err(invalid("agent_id must not be empty or contain control characters"));
    }
    if cleanup_timeout.is_zero() || metrics_sample_interval.is_zero() {
      return Err(invalid(
        "cleanup timeout and metrics sample interval must be greater than zero",
      ));
    }
    if !state_root.is_absolute() || !state_root.is_dir() {
      return Err(invalid("state_root must be an existing absolute directory"));
    }
    let state_root = state_root
      .canonicalize()
      .map_err(|error| backend(format!("canonicalize Microsandbox state root: {error}")))?;
    if !work_root.is_absolute() || !work_root.is_dir() {
      return Err(invalid("work_root must be an existing absolute directory"));
    }
    let work_root = work_root
      .canonicalize()
      .map_err(|error| backend(format!("canonicalize Microsandbox work root: {error}")))?;
    let executable = canonical_runtime_file("Microsandbox executable", &executable)?;
    let libkrunfw = canonical_runtime_file("Microsandbox libkrunfw", &libkrunfw)?;
    microsandbox::config::set_sdk_msb_path(&executable);
    microsandbox::set_libkrunfw_path(&libkrunfw);
    let backend = LocalBackend::builder()
      .home(state_root.join("microsandbox"))
      .build_lazy()
      .map_err(msb_error)?;
    Ok(Self {
      agent_id,
      work_root,
      executable,
      libkrunfw,
      backend: std::sync::Arc::new(backend),
      cleanup_timeout,
      metrics_sample_interval,
      require_cached_images: false,
      retained_image_archives: Vec::new(),
      retained_image_space_reserve: 0,
    })
  }
}

#[async_trait]
impl OciEngine for MicrosandboxEngine {
  fn factory_tool_projection_root(&self) -> Option<PathBuf> {
    Some(PathBuf::from("/opt/octacity/tools"))
  }

  fn capabilities(&self) -> Vec<OciCapability> {
    GUEST_CAPABILITY.into_iter().collect()
  }

  fn supports_private_tool_channel(&self) -> bool {
    true
  }

  fn supports_factory_workspace_anchor(&self) -> bool {
    true
  }

  fn supports_owned_writable_mount_accounting(&self) -> bool {
    true
  }

  async fn start(
    &self,
    runner: &RunnerProgram,
    request: StartExecution,
    cancellation: CancellationToken,
  ) -> Result<Box<dyn RunningExecution>, ExecutionError> {
    if cancellation.is_cancelled() {
      return Err(ExecutionError::Cancelled);
    }
    runner.validate()?;
    request.validate()?;
    if request
      .factory
      .as_ref()
      .is_some_and(|layout| layout.source_view.is_some())
      && !self.supports_selected_source_visibility()
    {
      return Err(unavailable(
        "Microsandbox selected-source visibility requires the qualified guest agent",
      ));
    }
    let deadline = Instant::now()
      .checked_add(request.max_duration)
      .ok_or_else(|| invalid("Microsandbox execution timeout is too large"))?;
    let capability = requested_capability(&request)?;
    if Some(capability) != GUEST_CAPABILITY {
      return Err(unavailable(format!(
        "Microsandbox does not provide requested OCI capability {capability:?}"
      )));
    }
    let request_root = request.workspace_root.canonicalize().map_err(ExecutionError::Io)?;
    if request_root != self.work_root {
      return Err(invalid(
        "execution workspace_root does not match the Microsandbox backend work_root",
      ));
    }
    let factory_owner = factory_guest_owner(&request)?;
    let factory_user = factory_owner.map(|(uid, gid)| format!("{uid}:{gid}"));
    self.configure_runtime()?;
    let plan = before_deadline(
      deadline,
      &cancellation,
      "building the Microsandbox plan",
      SandboxPlan::build(&self.agent_id, runner, &request),
    )
    .await??;
    let network = network_policy(&request.network)?;
    self
      .prepare_retained_image(&plan.image, deadline, &cancellation)
      .await?;
    info!(execution_id = %request.execution_id, sandbox = %plan.name, image = %plan.image, "starting Microsandbox");
    let creation_result = {
      // Keep the SDK creation state out of the deadline and cancellation wrappers.
      let creation = Box::pin(with_backend(self.backend.clone(), async {
        let mut builder = Sandbox::builder(&plan.name)
          .image(plan.image.clone())
          .pull_policy(if self.require_cached_images {
            microsandbox::sandbox::PullPolicy::Never
          } else {
            microsandbox::sandbox::PullPolicy::IfMissing
          })
          .root_disk_with(|disk| disk.tmpfs().size(plan.root_tmpfs_mib))
          .cpus(plan.cpus)
          .memory(plan.memory_mib)
          .max_duration(duration_seconds_ceil(request.max_duration))
          .metrics_sample_interval(self.metrics_sample_interval)
          .label(OWNER_LABEL, &self.agent_id)
          .volume(&plan.guest_release, |mount| {
            bind_host_path(mount, &runner.release_root, factory_owner)
              .readonly()
              .nosuid()
              .nodev()
          });
        if factory_owner.is_some() {
          // Non-root execution alone does not prevent later setuid/file-capability
          // elevation. This also pins no_new_privs for the runner and descendants.
          builder = builder.security(SecurityProfile::Restricted);
        }
        if let Some(channel) = request
          .factory
          .as_ref()
          .and_then(|factory| factory.tool_channel.as_ref())
        {
          builder = builder.vsock(channel.host_socket(), channel.guest_port());
        }
        if let Some(workspace_anchor) = &plan.workspace_anchor {
          // Microsandbox applies parent mounts before nested mounts. The
          // read-only anchor supplies only their empty destination directories,
          // keeping the rest of the job root outside the guest.
          builder = builder.volume(&plan.guest_job_root, |mount| {
            bind_host_path(mount, workspace_anchor, factory_owner)
              .readonly()
              .noexec()
              .nosuid()
              .nodev()
          });
        }
        for writable in &plan.writable_mounts {
          builder = builder.volume(&writable.guest, |mount| {
            bind_host_path(mount, &writable.host, factory_owner)
              .quota(writable.quota_mib)
              .nosuid()
              .nodev()
          });
        }
        for readonly in &plan.read_only_mounts {
          builder = builder.volume(&readonly.guest, |mount| {
            bind_host_path(mount, &readonly.host, factory_owner)
              .readonly()
              .nosuid()
              .nodev()
          });
        }
        if let Some(identity) = &plan.workload_identity {
          builder = builder.volume(WORKLOAD_IDENTITY_PATH, |mount| {
            bind_host_path(mount, identity, factory_owner)
              .readonly()
              .nosuid()
              .nodev()
          });
        }
        if let Some(protected_inputs) = &plan.protected_inputs {
          builder = builder.volume(FACTORY_PROTECTED_INPUT_ROOT, |mount| {
            bind_host_path(mount, protected_inputs, factory_owner)
              .readonly()
              .noexec()
              .nosuid()
              .nodev()
          });
        }
        for (_, executable, guest_path) in &plan.external_executables {
          builder = builder.volume(guest_path, |mount| {
            bind_host_path(mount, executable, factory_owner)
              .readonly()
              .nosuid()
              .nodev()
          });
        }
        for directory in &plan.masked_job_directories {
          builder = builder.volume(directory, |mount| {
            mount.tmpfs().size(1_u32).readonly().noexec().nosuid().nodev()
          });
        }
        if let Some(cache) = &plan.cache {
          builder = builder.volume(CACHE_DIRECTORY_PATH, |mount| {
            bind_host_path(mount, &cache.mounts.local_directory, factory_owner)
              .quota(cache.quota_mib)
              .nosuid()
              .nodev()
          });
          if let Some(token) = &cache.mounts.token_file {
            builder = builder.volume(CACHE_TOKEN_PATH, |mount| {
              bind_host_path(mount, token, factory_owner).readonly().nosuid().nodev()
            });
          }
          if let Some(certificate) = &cache.mounts.ca_certificate_file {
            builder = builder.volume(CACHE_CA_CERTIFICATE_PATH, |mount| {
              bind_host_path(mount, certificate, factory_owner)
                .readonly()
                .nosuid()
                .nodev()
            });
          }
        }
        builder = match network {
          Some(policy) => builder.network(|configuration| {
            configuration.policy(policy).tls(|tls| {
              // Strict hostname grants require the HTTP authority inside TLS;
              // opaque TLS is deliberately denied by the SDK. Its per-sandbox
              // CA is projected into the guest; upstream verification stays on.
              tls.enabled(matches!(request.network, NetworkAccess::Restricted { .. }))
            })
          }),
          None => builder.disable_network(),
        };
        builder.create().await
      }));
      before_deadline(deadline, &cancellation, "starting Microsandbox", creation)
        .await?
        .map_err(msb_error)
    };
    // End the SDK creation future before looking up its exact persisted name;
    // otherwise creation and rollback could mutate the same sandbox at once.
    let sandbox = match creation_result {
      Ok(sandbox) => sandbox,
      Err(operation) => {
        return Err(
          cleanup_named_sandbox_after_start_failure(self.backend.clone(), &plan.name, self.cleanup_timeout, operation)
            .await,
        );
      }
    };
    if cancellation.is_cancelled() {
      return Err(cleanup_after_start_failure(&sandbox, self.cleanup_timeout, ExecutionError::Cancelled).await);
    }
    let exec = sandbox.exec_stream_with(&plan.guest_executable, |mut options| {
      options = options.stdin_pipe().cwd(&plan.guest_workspace);
      if let Some(user) = &factory_user {
        options = options.user(user.as_str());
      }
      if let Some(process_limit) = plan.process_limit {
        options = options.rlimit(RlimitResource::Nproc, u64::from(process_limit));
      }
      for (selector, _, executable) in &plan.external_executables {
        options = options.env(selector, executable);
      }
      options
    });
    let mut handle = match before_deadline(deadline, &cancellation, "starting the Microsandbox runner", exec).await {
      Ok(Ok(handle)) => handle,
      Ok(Err(error)) => {
        return Err(cleanup_after_start_failure(&sandbox, self.cleanup_timeout, msb_error(error)).await);
      }
      Err(error) => {
        return Err(cleanup_after_start_failure(&sandbox, self.cleanup_timeout, error).await);
      }
    };
    if cancellation.is_cancelled() {
      drop(handle);
      return Err(cleanup_after_start_failure(&sandbox, self.cleanup_timeout, ExecutionError::Cancelled).await);
    }
    let control = handle.control();
    let stdin = match handle.take_stdin() {
      Some(stdin) => stdin,
      None => {
        return Err(cleanup_after_start_failure(&sandbox, self.cleanup_timeout, ExecutionError::IoTaken).await);
      }
    };
    let (supervisor_stdin, bridge_stdin) = tokio::io::duplex(STREAM_BUFFER_BYTES);
    let (bridge_stdout, supervisor_stdout) = tokio::io::duplex(STREAM_BUFFER_BYTES);
    let (bridge_stderr, supervisor_stderr) = tokio::io::duplex(STREAM_BUFFER_BYTES);
    let stdin_task = tokio::spawn(pump_stdin(bridge_stdin, stdin));
    let (exit_sender, exit_receiver) = oneshot::channel();
    let event_task = tokio::spawn(pump_events(handle, bridge_stdout, bridge_stderr, exit_sender));

    Ok(Box::new(MicrosandboxExecution {
      sandbox,
      control,
      io: Some(ExecutionIo {
        stdin: Box::pin(supervisor_stdin) as ExecutionWriter,
        stdout: Box::pin(supervisor_stdout) as ExecutionReader,
        stderr: Box::pin(supervisor_stderr) as ExecutionReader,
      }),
      paths: ExecutionPaths {
        workspace: PathBuf::from(&plan.guest_workspace),
        data_dir: plan.guest_data_dir,
        plugin_projection: plan.guest_plugin_projection,
        cache: plan.cache.as_ref().map(|cache| cache.mounts.projected_paths()),
      },
      exit_receiver: Some(exit_receiver),
      exit_code: None,
      stdin_task,
      event_task,
      cleanup_timeout: self.cleanup_timeout,
      started: Instant::now(),
      deadline,
      metrics_sample_interval: self.metrics_sample_interval,
      disk_accounting_roots: plan.disk_accounting_roots,
      memory_peak_bytes: 0,
      disk_peak_bytes: 0,
    }))
  }

  async fn cleanup_orphans(&self) -> Result<(), ExecutionError> {
    self.configure_runtime()?;
    let handles = with_backend(self.backend.clone(), async {
      let mut cursor = None;
      let mut handles = Vec::new();
      loop {
        let page = Sandbox::list_with(|list| {
          let list = list.limit(100).label(OWNER_LABEL, &self.agent_id);
          match &cursor {
            Some(cursor) => list.cursor(cursor),
            None => list,
          }
        })
        .await?;
        handles.extend(page.sandboxes);
        cursor = page.next_cursor;
        if cursor.is_none() {
          break;
        }
      }
      Ok::<_, microsandbox::MicrosandboxError>(handles)
    })
    .await
    .map_err(msb_error)?;

    let mut first_error = None;
    for handle in handles {
      if let Err(error) = handle.stop_with_timeout(self.cleanup_timeout).await {
        warn!(sandbox = %handle.name(), error = %error, "graceful orphan cleanup failed; forcing stop");
        if let Err(error) = handle.kill_with_timeout(self.cleanup_timeout).await
          && first_error.is_none()
        {
          first_error = Some(msb_error(error));
        }
      }
      if let Err(error) = handle.remove().await
        && first_error.is_none()
      {
        first_error = Some(msb_error(error));
      }
    }
    first_error.map_or(Ok(()), Err)
  }
}

fn bind_host_path(mount: MountBuilder, host: &Path, owner: Option<(u32, u32)>) -> MountBuilder {
  // The SDK's mount wire format accepts ordinary drive paths on Windows.
  // Keep the canonical path for host-side checks and simplify only the SDK argument.
  let mount = mount.bind(dunce::simplified(host));
  // Present Factory bind files to the same non-root guest owner used for exec.
  match owner {
    Some((uid, gid)) => mount.owner(uid, gid),
    None => mount,
  }
}

fn factory_guest_owner(request: &StartExecution) -> Result<Option<(u32, u32)>, ExecutionError> {
  if request.factory.is_none() {
    return Ok(None);
  }
  #[cfg(unix)]
  {
    use std::os::unix::fs::MetadataExt as _;
    // Match the trusted private runtime ownership. The guest gets no model- or
    // Flow-selected user, and setuid drops root's process-limit exemptions.
    let owner = std::fs::metadata(&request.workspace_root).map_err(ExecutionError::Io)?;
    if owner.uid() == 0 {
      return Err(unavailable(
        "Factory process limits require a non-root runtime owner; root ownership mapping is not qualified",
      ));
    }
    Ok(Some((owner.uid(), owner.gid())))
  }
  #[cfg(not(unix))]
  {
    Err(unavailable(
      "Factory process ownership is not qualified on this platform",
    ))
  }
}

impl MicrosandboxEngine {
  fn configure_runtime(&self) -> Result<(), ExecutionError> {
    microsandbox::config::set_sdk_msb_path(&self.executable);
    microsandbox::set_libkrunfw_path(&self.libkrunfw);
    let local = self
      .backend
      .as_local()
      .ok_or_else(|| backend("Microsandbox engine requires a local backend"))?;
    let resolved_executable = local.config().resolve_msb_path().map_err(msb_error)?;
    let resolved_libkrunfw = local.config().resolve_libkrunfw_path().map_err(msb_error)?;
    if resolved_executable != self.executable || resolved_libkrunfw != self.libkrunfw {
      return Err(unavailable(
        "Microsandbox runtime was already configured with different process-global paths",
      ));
    }
    Ok(())
  }
}

fn requested_capability(request: &StartExecution) -> Result<OciCapability, ExecutionError> {
  let ExecutionTarget::Oci {
    platform, isolation, ..
  } = &request.root
  else {
    return Err(unavailable("Microsandbox execution requires an OCI root image"));
  };
  Ok(OciCapability {
    platform: *platform,
    isolation: *isolation,
  })
}

async fn before_deadline<T, F>(
  deadline: Instant,
  cancellation: &CancellationToken,
  operation: &'static str,
  future: F,
) -> Result<T, ExecutionError>
where
  F: std::future::Future<Output = T>,
{
  tokio::select! {
    biased;
    () = cancellation.cancelled() => Err(ExecutionError::Cancelled),
    result = timeout_at(deadline, future) => result.map_err(|_| ExecutionError::TimedOut { operation }),
  }
}

fn network_policy(access: &NetworkAccess) -> Result<Option<NetworkPolicy>, ExecutionError> {
  match access {
    NetworkAccess::Unrestricted => Ok(Some(NetworkPolicy::allow_all())),
    NetworkAccess::Disabled => Ok(None),
    NetworkAccess::Restricted { allowed_hosts } => NetworkPolicy::builder()
      .default_deny()
      .egress(|rules| rules.tcp().udp().port(53).allow_host())
      .egress(|rules| {
        rules.tcp();
        for host in allowed_hosts {
          // The SDK synthesizes this reserved alias from each sandbox's
          // gateway, outside its ordinary DNS cache. Keep that translation
          // inside this provider adapter and require an explicit host grant.
          if host == "host.microsandbox.internal" {
            rules.allow_host();
          } else if host.parse::<std::net::IpAddr>().is_ok() {
            rules.allow().ip(host);
          } else {
            rules.allow().domain(host);
          }
        }
        rules
      })
      .build()
      .map(Some)
      .map_err(|error| unavailable(format!("invalid Microsandbox network policy: {error}"))),
  }
}

async fn cleanup_after_start_failure(
  sandbox: &Sandbox,
  timeout: Duration,
  operation: ExecutionError,
) -> ExecutionError {
  match cleanup_sandbox_result(sandbox, timeout).await {
    Ok(()) => operation,
    Err(cleanup) => backend(format!("{operation}; Microsandbox cleanup also failed: {cleanup}")),
  }
}

async fn cleanup_named_sandbox_after_start_failure(
  backend_handle: std::sync::Arc<dyn Backend>,
  name: &str,
  timeout: Duration,
  operation: ExecutionError,
) -> ExecutionError {
  let cleanup = with_backend(backend_handle, async {
    let handle = match Sandbox::get(name).await {
      Ok(handle) => handle,
      Err(microsandbox::MicrosandboxError::SandboxNotFound(_)) => return Ok(()),
      Err(error) => return Err(msb_error(error)),
    };
    if let Err(error) = handle.stop_with_timeout(timeout).await {
      warn!(sandbox = name, error = %error, "graceful Microsandbox startup rollback failed; forcing stop");
      handle.kill_with_timeout(timeout).await.map_err(msb_error)?;
    }
    handle.remove().await.map_err(msb_error)
  })
  .await;
  match cleanup {
    Ok(()) => operation,
    Err(cleanup) => backend(format!("{operation}; Microsandbox cleanup also failed: {cleanup}")),
  }
}

async fn cleanup_sandbox_result(sandbox: &Sandbox, timeout: Duration) -> Result<(), ExecutionError> {
  let mut stop_error = None;
  if let Err(error) = sandbox.stop_with_timeout(timeout).await {
    warn!(sandbox = %sandbox.name(), error = %error, "graceful Microsandbox stop failed; forcing stop");
    if let Err(error) = sandbox.kill_with_timeout(timeout).await {
      stop_error = Some(msb_error(error));
    }
  }
  let remove_error = match sandbox.remove_persisted().await {
    Ok(()) => {
      debug!(sandbox = %sandbox.name(), "removed Microsandbox state");
      None
    }
    Err(error) => Some(msb_error(error)),
  };
  match (stop_error, remove_error) {
    (None, None) => Ok(()),
    (Some(error), None) | (None, Some(error)) => Err(error),
    (Some(stop), Some(remove)) => Err(backend(format!(
      "{stop}; persisted-state removal also failed: {remove}"
    ))),
  }
}

fn millis(duration: Duration) -> u64 {
  u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

fn duration_seconds_ceil(duration: Duration) -> u64 {
  duration.as_secs() + u64::from(duration.subsec_nanos() != 0)
}

fn invalid(message: impl Into<String>) -> ExecutionError {
  ExecutionError::Invalid(message.into())
}

fn unavailable(message: impl Into<String>) -> ExecutionError {
  ExecutionError::Unavailable(message.into())
}

fn backend(message: impl Into<String>) -> ExecutionError {
  ExecutionError::Backend(message.into())
}

fn msb_error(error: microsandbox::MicrosandboxError) -> ExecutionError {
  use microsandbox_image::ImageError;
  use octacity_execution::ExecutionPreparationFailure as Cause;
  let reason = match &error {
    microsandbox::MicrosandboxError::Image(image) => Some(match image {
      ImageError::NotCached { .. } => Cause::ImageNotCached,
      ImageError::Registry(_) => Cause::ImageRegistry,
      ImageError::DigestMismatch { .. } => Cause::ImageIntegrity,
      ImageError::Cache { .. } | ImageError::Io(_) | ImageError::Materialize { .. } => Cause::ImageCache,
      _ => Cause::ImagePreparation,
    }),
    _ => None,
  };
  let source = backend(error.to_string());
  match reason {
    Some(reason) => ExecutionError::Preparation {
      reason,
      source: Box::new(source),
    },
    None => source,
  }
}

#[cfg(test)]
mod tests;
