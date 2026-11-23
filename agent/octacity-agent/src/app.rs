//! Operator commands built on the validated component graph.
//!
//! This module owns the daemon-level lifecycle: startup recovery, registration,
//! idle lease polling, one-at-a-time job execution, and process shutdown. It
//! deliberately does not construct backends or parse configuration; those are
//! composition-root responsibilities. A failed job attempt is handled here
//! without automatically turning it into a failed agent process.

use std::{
  path::{Path, PathBuf},
  sync::Arc,
  time::{Duration, Instant},
};

use octacity_config::AgentConfig;
use octacity_coordinator::{LeaseMonitorOutcome, LeasePollOutcome, LeasePoller};
use octacity_lifecycle::{
  JobLifecycle, JobLifecycleConfig, JobLifecycleError, JobLifecycleOutcome, RecoveredAttempt, SpoolLimits,
  cleanup_incomplete_attempts,
};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

use crate::composition::Components;
use crate::maintenance::disk_capacity_available;

pub(crate) async fn validate(config: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
  info!(config = %config.display(), "validating agent configuration");
  let components = Components::load(&config).await?;
  println!(
    "agent '{}' configuration is valid (Octa {}, {} signing key(s), {} configured runtime(s), {} legacy route(s), {} execution route(s), {} source plugin(s), {} tool executable(s))",
    components.validated.config.agent_id,
    components.runner.capabilities.octa_version,
    components.validated.signing_keys.len(),
    components.validated.runtimes.len(),
    components.inventory.runtimes.len(),
    components.inventory.executions.len(),
    components.source_plugin_count,
    components.tool_executables.len(),
  );
  Ok(())
}

pub(crate) async fn run(config: PathBuf) -> Result<(), Box<dyn std::error::Error>> {
  let mut components = Components::load(&config).await?;
  let shutdown = CancellationToken::new();
  let signal = shutdown.clone();
  tokio::spawn(async move {
    match shutdown_signal().await {
      Ok(()) => {
        info!("shutdown signal received; stopping lease acquisition");
        signal.cancel();
      }
      Err(error) => warn!(%error, "failed to install or receive a shutdown signal"),
    }
  });
  run_loaded(&mut components, shutdown).await
}

/// Runs the worker from an already constructed component graph. Keeping signal
/// installation outside makes the daemon policy independently testable while
/// concrete adapter selection remains confined to the composition root.
pub(crate) async fn run_loaded(
  components: &mut Components,
  shutdown: CancellationToken,
) -> Result<(), Box<dyn std::error::Error>> {
  components.executor.cleanup_orphans().await?;
  let recovered = cleanup_incomplete_attempts(&components.validated.config.state_root)?;
  log_recovered_attempts(&recovered);

  let coordinator = components.coordinator.clone();
  match octacity_coordinator::recover_assignment_refusal(
    coordinator.clone(),
    &components.validated.config.state_root,
    &components.inventory.agent_id,
    shutdown.clone(),
  )
  .await
  {
    Ok(()) => {}
    Err(octacity_coordinator::CoordinatorError::Cancelled) if shutdown.is_cancelled() => return Ok(()),
    Err(error) => return Err(error.into()),
  }
  let registration = coordinator.register(&components.inventory, shutdown.clone()).await?;
  info!(registration_id = %registration.registration_id, "registered agent");
  let poller = LeasePoller::new(
    coordinator.clone(),
    registration.clone(),
    Arc::new(components.validated.signing_keys.clone()),
    Duration::from_secs(components.validated.config.poll_timeout_seconds),
    Duration::from_secs(components.validated.config.lease_safety_margin_seconds),
    &components.validated.config.state_root,
  )?;
  let lifecycle = JobLifecycle::new(
    coordinator,
    components.cache_coordinator.clone(),
    registration,
    components.executor.clone(),
    components.outputs.clone(),
    components.host.capacity().clone(),
    lifecycle_config(&components.validated.config),
  )?;
  let lifecycle = match &components.factory_tools {
    Some(provider) => lifecycle.with_factory_tools(provider.clone()),
    None => lifecycle,
  };

  loop {
    let admission_started = Instant::now();
    let accept_jobs = disk_capacity_available(
      &components.validated.config,
      &mut components.host,
      components.cache.as_ref(),
      components.workspace_capacity_reservation,
      shutdown.clone(),
    )
    .await?;
    if shutdown.is_cancelled() {
      return Ok(());
    }
    let poll_snapshot = components.host.snapshot(None, components.backend_health.clone())?;
    let lease = match poller.next(accept_jobs, &poll_snapshot, shutdown.clone()).await {
      Ok(LeasePollOutcome::Lease(lease)) => *lease,
      Ok(LeasePollOutcome::Drain) => {
        info!("coordinator drained idle agent");
        return Ok(());
      }
      Ok(LeasePollOutcome::NoWork { retry_after }) => {
        let delay = repoll_delay(
          accept_jobs,
          retry_after,
          Duration::from_secs(components.validated.config.maintenance.disk_check_interval_seconds),
          admission_started.elapsed(),
        );
        tokio::select! {
          () = shutdown.cancelled() => return Ok(()),
          () = tokio::time::sleep(delay) => continue,
        }
      }
      Err(octacity_coordinator::CoordinatorError::Cancelled) if shutdown.is_cancelled() => return Ok(()),
      Err(error) => return Err(error.into()),
    };
    let snapshot = components.host.snapshot(None, components.backend_health.clone())?;
    match handle_lifecycle_result(
      lifecycle.run(lease, snapshot, shutdown.clone()).await,
      &components.validated.config.state_root,
    )? {
      WorkerDirective::Continue => {}
      WorkerDirective::Stop => return Ok(()),
    }
  }
}

/// Honors the coordinator's retry floor without adding a full disk-check
/// interval after time already spent in the long poll.
fn repoll_delay(
  accept_jobs: bool,
  coordinator_retry: Duration,
  disk_check_interval: Duration,
  admission_elapsed: Duration,
) -> Duration {
  if accept_jobs {
    coordinator_retry
  } else {
    coordinator_retry.max(disk_check_interval.saturating_sub(admission_elapsed))
  }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum WorkerDirective {
  Continue,
  Stop,
}

/// Applies daemon policy to one completed lifecycle without mixing it into the
/// attempt state machine. Fencing and expiry are scoped to an attempt; shutdown
/// and a sticky drain directive are scoped to the worker process.
fn handle_lifecycle_result(
  result: Result<JobLifecycleOutcome, JobLifecycleError>,
  state_root: &Path,
) -> Result<WorkerDirective, JobLifecycleError> {
  match result {
    Ok(outcome) if outcome.drain => {
      info!("completed active job and entered drain mode");
      Ok(WorkerDirective::Stop)
    }
    Ok(_) => Ok(WorkerDirective::Continue),
    Err(error @ JobLifecycleError::LeaseLost(LeaseMonitorOutcome::Shutdown)) => {
      warn!(%error, "active job stopped during agent shutdown");
      Ok(WorkerDirective::Stop)
    }
    Err(error @ JobLifecycleError::LeaseLost(LeaseMonitorOutcome::Fenced | LeaseMonitorOutcome::Expired)) => {
      // The lifecycle has already cancelled and cleaned execution resources.
      // Remove its retained diagnostic state before accepting another lease.
      warn!(%error, "active lease was lost; continuing to poll for work");
      let recovered = cleanup_incomplete_attempts(state_root)?;
      log_recovered_attempts(&recovered);
      Ok(WorkerDirective::Continue)
    }
    Err(error) => Err(error),
  }
}

/// Emits one bounded structured record per removed attempt. Attempt identifiers
/// are local hashes, so diagnostics never copy untrusted job text or event data.
fn log_recovered_attempts(attempts: &[RecoveredAttempt]) {
  for attempt in attempts {
    warn!(
      attempt_id = %attempt.attempt_id,
      last_state = ?attempt.last_state,
      unacknowledged_events = attempt.unacknowledged_events,
      completion_persisted = attempt.completion_persisted,
      "removed state for an interrupted attempt after resource cleanup"
    );
  }
}

/// Waits for the service-stop signals native to the current host platform.
async fn shutdown_signal() -> std::io::Result<()> {
  #[cfg(unix)]
  {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
      result = tokio::signal::ctrl_c() => result,
      signal = terminate.recv() => signal.map(|_| ()).ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::BrokenPipe, "SIGTERM stream closed")
      }),
    }
  }
  #[cfg(not(unix))]
  {
    tokio::signal::ctrl_c().await
  }
}

fn lifecycle_config(config: &AgentConfig) -> JobLifecycleConfig {
  JobLifecycleConfig {
    state_root: config.state_root.clone(),
    event_channel_capacity: config.event_channel_capacity,
    event_retry_delay: Duration::from_millis(config.retry_initial_delay_milliseconds),
    diagnostics: octacity_lifecycle::DiagnosticArchiveLimits {
      max_attempt_bytes: config.diagnostics.max_attempt_bytes,
      max_total_bytes: config.diagnostics.max_total_bytes,
      max_archives: config.diagnostics.max_archives,
    },
    spool: SpoolLimits {
      max_bytes: config.max_spool_bytes,
      max_records: config.max_spool_records,
      batch_bytes: config.event_batch_max_bytes,
      batch_records: config.event_batch_max_records,
    },
    lease_monitor: octacity_coordinator::LeaseMonitorPolicy {
      heartbeat_interval: Duration::from_secs(config.heartbeat_interval_seconds),
      lease_safety_margin: Duration::from_secs(config.lease_safety_margin_seconds),
    },
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", target_arch = "aarch64")
  ))]
  mod installed_agent {
    use super::*;
    use async_trait::async_trait;
    use octacity_coordinator::{CoordinatorClient, CoordinatorError, Registration};
    use octacity_protocol::{
      AcquireLeaseResponse, AgentInventory, AppendEventsResponse, AttemptEventEnvelope, CompleteLeaseRequest,
      HeartbeatDirective, HostCapacity, HostSnapshot, LeaseAssignment,
    };
    use std::sync::Mutex;

    #[derive(Default)]
    pub(super) struct DrainCoordinator {
      pub(super) admission: Mutex<Vec<bool>>,
      pub(super) assignment: Mutex<Option<LeaseAssignment>>,
      pub(super) completed: Mutex<Vec<CompleteLeaseRequest>>,
    }

    #[async_trait]
    impl CoordinatorClient for DrainCoordinator {
      async fn register(
        &self,
        inventory: &AgentInventory,
        _cancellation: CancellationToken,
      ) -> Result<Registration, CoordinatorError> {
        Ok(Registration {
          agent_id: inventory.agent_id.clone(),
          registration_id: "registration-coverage".to_owned(),
          max_retry_delay: Duration::from_secs(1),
          execution_contract_version: octacity_protocol::EXECUTION_CONTRACT_V1,
        })
      }

      async fn acquire_lease(
        &self,
        _registration: &Registration,
        _wait: Duration,
        _lease_safety_margin: Duration,
        accept_jobs: bool,
        _snapshot: &octacity_protocol::HostSnapshot,
        _cancellation: CancellationToken,
      ) -> Result<AcquireLeaseResponse, CoordinatorError> {
        self.admission.lock().unwrap().push(accept_jobs);
        if let Some(lease) = self.assignment.lock().unwrap().take() {
          return Ok(AcquireLeaseResponse::Lease {
            protocol_version: octacity_protocol::COORDINATOR_PROTOCOL_VERSION,
            request_id: "request-coverage".to_owned(),
            lease: Box::new(lease),
          });
        }
        Ok(AcquireLeaseResponse::Drain {
          protocol_version: octacity_protocol::COORDINATOR_PROTOCOL_VERSION,
          request_id: "request-coverage".to_owned(),
        })
      }

      async fn heartbeat(
        &self,
        _registration: &Registration,
        lease: &LeaseAssignment,
        _snapshot: &HostSnapshot,
        _capacity: &HostCapacity,
        _lease_safety_margin: Duration,
        _cancellation: CancellationToken,
      ) -> Result<HeartbeatDirective, CoordinatorError> {
        Ok(HeartbeatDirective::Continue {
          expires_at: lease.expires_at,
        })
      }

      async fn append_events(
        &self,
        _registration: &Registration,
        _lease: &LeaseAssignment,
        events: &[AttemptEventEnvelope],
        _cancellation: CancellationToken,
      ) -> Result<AppendEventsResponse, CoordinatorError> {
        Ok(AppendEventsResponse {
          protocol_version: octacity_protocol::COORDINATOR_PROTOCOL_VERSION,
          request_id: "request-coverage".to_owned(),
          acknowledged_sequence: events.last().unwrap().stream_sequence,
        })
      }

      async fn complete_lease(
        &self,
        _registration: &Registration,
        _lease: &LeaseAssignment,
        completion: &CompleteLeaseRequest,
        _cancellation: CancellationToken,
      ) -> Result<(), CoordinatorError> {
        self.completed.lock().unwrap().push(completion.clone());
        Ok(())
      }
    }
  }

  #[test]
  fn lifecycle_policy_keeps_the_daemon_alive_after_attempt_lease_loss() {
    let state = tempfile::tempdir().unwrap();
    assert_eq!(
      handle_lifecycle_result(
        Err(JobLifecycleError::LeaseLost(LeaseMonitorOutcome::Fenced)),
        state.path(),
      )
      .unwrap(),
      WorkerDirective::Continue
    );
    assert_eq!(
      handle_lifecycle_result(
        Err(JobLifecycleError::LeaseLost(LeaseMonitorOutcome::Expired)),
        state.path(),
      )
      .unwrap(),
      WorkerDirective::Continue
    );
    assert_eq!(
      handle_lifecycle_result(
        Err(JobLifecycleError::LeaseLost(LeaseMonitorOutcome::Shutdown)),
        state.path(),
      )
      .unwrap(),
      WorkerDirective::Stop
    );
  }

  #[test]
  fn lifecycle_policy_honors_drain_and_propagates_real_failures() {
    let state = tempfile::tempdir().unwrap();
    assert_eq!(
      handle_lifecycle_result(
        Ok(JobLifecycleOutcome {
          status: octacity_protocol::JobCompletionStatus::Succeeded,
          drain: true,
          last_event_sequence: 3,
        }),
        state.path(),
      )
      .unwrap(),
      WorkerDirective::Stop
    );
    assert_eq!(
      handle_lifecycle_result(
        Ok(JobLifecycleOutcome {
          status: octacity_protocol::JobCompletionStatus::InfrastructureFailed,
          drain: false,
          last_event_sequence: 4,
        }),
        state.path(),
      )
      .unwrap(),
      WorkerDirective::Continue
    );
    assert!(handle_lifecycle_result(Err(JobLifecycleError::Invalid("broken".to_owned())), state.path(),).is_err());
  }

  #[test]
  fn maps_all_lifecycle_limits_from_agent_configuration() {
    let state = tempfile::tempdir().unwrap();
    let config = AgentConfig {
      agent_id: "agent-lifecycle-test".to_owned(),
      server_url: "https://coordinator.example".to_owned(),
      credential_file: state.path().join("credential"),
      tls_ca_certificate_file: None,
      server_signing_keys: std::collections::BTreeMap::new(),
      labels: std::collections::BTreeMap::new(),
      work_root: state.path().join("work"),
      state_root: state.path().join("state"),
      octa_release_root: state.path().join("octa"),
      source_plugins_dir: state.path().join("sources"),
      tool_executables: Default::default(),
      change_set_capture: None,
      protected_reader: None,
      workload_identity_profiles: Default::default(),
      cache: octacity_config::CacheConfig {
        root: state.path().join("cache"),
        capacity: octacity_config::LocalCacheCapacity::new(100, 90, 80).unwrap(),
        max_scopes: 2,
        allow_read: true,
        allow_write: true,
        allowed_remote_origins: Vec::new(),
        ca_certificate_file: None,
        native_environment_identities: Default::default(),
        request_timeout_seconds: 1,
        max_parallel_transfers: 1,
      },
      maintenance: octacity_config::MaintenanceConfig {
        work_reserve_bytes: 1,
        state_reserve_bytes: 1,
        cache_reserve_bytes: 1,
        disk_check_interval_seconds: 1,
      },
      enabled_runtime_modes: Vec::new(),
      allow_native_execution: false,
      native_linux_cgroup_root: None,
      native_linux_bubblewrap_executable: None,
      native_linux_readonly_paths: Vec::new(),
      native_linux_pids_limit: 0,
      native_environment: std::collections::BTreeMap::new(),
      allow_host_execution: false,
      host_environment_identity: None,
      host_environment: std::collections::BTreeMap::new(),
      host_accounting_max_entries: 1_000_000,
      oci_engines: Vec::new(),
      isolation_providers: Vec::new(),
      virtualization_providers: Vec::new(),
      allow_unrestricted_network: false,
      allowed_network_hosts: Vec::new(),
      factory_permissions: None,
      factory_credential_profiles: std::collections::BTreeMap::new(),
      allowed_upload_origins: Vec::new(),
      max_archive_entries: 1,
      upload_timeout_seconds: 1,
      max_output_limits: octacity_protocol::OutputLimits {
        artifact_count: 1,
        artifact_bytes: 1,
        report_count: 1,
        report_bytes: 1,
        single_output_bytes: 1,
      },
      max_workspace_bytes: 1,
      diagnostics: Default::default(),
      require_cached_images: false,
      max_spool_bytes: 1_048_576,
      max_spool_records: 32,
      event_batch_max_bytes: 16_384,
      event_batch_max_records: 8,
      event_channel_capacity: 8,
      poll_timeout_seconds: 1,
      coordinator_request_timeout_seconds: 1,
      coordinator_max_body_bytes: 1,
      retry_initial_delay_milliseconds: 1,
      retry_max_delay_seconds: 1,
      retry_max_attempts: 1,
      heartbeat_interval_seconds: 1,
      lease_safety_margin_seconds: 2,
      graceful_cancel_timeout_seconds: 1,
      cleanup_timeout_seconds: 1,
      runner_hello_timeout_seconds: 1,
      resource_sample_interval_seconds: 1,
      resource_sample_timeout_seconds: 1,
      max_accounting_failures: 1,
    };
    let lifecycle = lifecycle_config(&config);

    assert_eq!(lifecycle.state_root, config.state_root);
    assert_eq!(lifecycle.event_channel_capacity, 8);
    assert_eq!(lifecycle.event_retry_delay, Duration::from_millis(1));
    assert_eq!(lifecycle.spool.max_bytes, 1_048_576);
    assert_eq!(lifecycle.spool.max_records, 32);
    assert_eq!(lifecycle.spool.batch_bytes, 16_384);
    assert_eq!(lifecycle.spool.batch_records, 8);
    assert_eq!(lifecycle.lease_monitor.heartbeat_interval, Duration::from_secs(1));
    assert_eq!(lifecycle.lease_monitor.lease_safety_margin, Duration::from_secs(2));
  }

  #[test]
  fn accepts_structured_recovery_diagnostics() {
    log_recovered_attempts(&[RecoveredAttempt {
      attempt_id: format!("attempt-{}", "a".repeat(64)),
      last_state: octacity_protocol::JobLifecycleState::Cleaning,
      unacknowledged_events: 2,
      completion_persisted: true,
    }]);
  }

  #[test]
  fn disk_repoll_delay_accounts_for_time_spent_in_the_long_poll() {
    assert_eq!(
      repoll_delay(
        false,
        Duration::from_secs(1),
        Duration::from_secs(30),
        Duration::from_secs(20),
      ),
      Duration::from_secs(10)
    );
    assert_eq!(
      repoll_delay(
        false,
        Duration::from_secs(4),
        Duration::from_secs(30),
        Duration::from_secs(40),
      ),
      Duration::from_secs(4)
    );
    assert_eq!(
      repoll_delay(true, Duration::from_secs(2), Duration::from_secs(30), Duration::ZERO,),
      Duration::from_secs(2)
    );
  }

  #[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", target_arch = "aarch64")
  ))]
  #[tokio::test]
  async fn validates_a_complete_installed_agent() {
    let _guard = crate::composition::tests::component_graph_guard().await;
    let fixture = crate::composition::tests::installed_agent_fixture("https://coordinator.example");
    validate(fixture.config).await.unwrap();
  }

  #[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", target_arch = "aarch64")
  ))]
  #[tokio::test]
  async fn cleanup_and_idle_drain_remain_live_under_disk_pressure() {
    let _guard = crate::composition::tests::component_graph_guard().await;
    let fixture = crate::composition::tests::inventory_only_agent_fixture("https://coordinator.example");
    let mut components = Components::load(&fixture.config).await.unwrap();
    components.validated.config.maintenance.work_reserve_bytes = u64::MAX
      .checked_sub(components.validated.config.max_workspace_bytes)
      .unwrap();
    let coordinator = Arc::new(installed_agent::DrainCoordinator::default());
    components.coordinator = coordinator.clone();

    tokio::time::timeout(
      Duration::from_secs(5),
      run_loaded(&mut components, CancellationToken::new()),
    )
    .await
    .expect("disk pressure must not hide the coordinator drain")
    .unwrap();
    assert!(!components.validated.config.state_root.join("jobs").exists());
    assert_eq!(*coordinator.admission.lock().unwrap(), vec![false]);
  }
  include!("app_tool_owner_tests.rs");
}
