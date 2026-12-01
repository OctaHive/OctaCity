//! One-task job state machine plus an independent durable-delivery worker.
//!
//! `JobLifecycle` is the only owner of phase transitions for a leased attempt.
//! It coordinates an already verified `JobSpec`, the transport-independent job
//! executor, the lease monitor, and the local event pipeline. Execution
//! backends do not know about leases or HTTP, and the delivery worker cannot
//! mutate job state. This module deliberately uses private concrete helpers
//! instead of extension traits because there is one lifecycle implementation.

use std::{collections::BTreeMap, fs, future::Future, path::PathBuf, sync::Arc, time::Duration};

use octacity_coordinator::{
  CacheSessionCoordinator, CoordinatorClient, CoordinatorError, LeaseMonitor, LeaseMonitorOutcome, LeaseMonitorPolicy,
  Registration, VerifiedLease,
};
use octacity_execution::ResourceUsage;
use octacity_job::{ExecuteJobRequest, JobCompletion, JobError, JobExecutor, JobFailure};
use octacity_output::{FreezeOutputs, OutputError, OutputPublisher, PublishOutputs, TrustedFileOutput};
use octacity_protocol::{
  ActiveJob, AgentLifecycleEvent, AttemptEventKind, BeginCacheSessionRequest, CHANGE_SET_BUNDLE_MEDIA_TYPE,
  CHANGE_SET_BUNDLE_OUTPUT, CHANGE_SET_CAPTURE_PRODUCER_ID, CHANGE_SET_MANIFEST_MEDIA_TYPE, CHANGE_SET_MANIFEST_OUTPUT,
  CHANGE_SET_PATCH_MEDIA_TYPE, CHANGE_SET_PATCH_OUTPUT, COORDINATOR_PROTOCOL_VERSION, CompleteLeaseRequest,
  ExecutionEvidenceV2, HostCapacity, HostSnapshot, JobCompletionStatus, JobLifecycleState, LeaseAssignment, LeaseFence,
  OutputKind, OutputUploadMetadata, ResourceUsageSnapshot, RevokeCacheSessionRequest, RunnerEventPayload,
};
use octacity_runner::{RunStatus, RunnerStreamItem};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tokio::sync::{Notify, mpsc, watch};
use tokio_util::sync::CancellationToken;
use tracing::warn;

#[path = "attempt_events.rs"]
mod attempt_events;
#[path = "recovery.rs"]
mod recovery;
#[path = "terminal.rs"]
mod terminal;

pub use recovery::{RecoveredAttempt, cleanup_incomplete_attempts};

use crate::{
  delivery::DeliveryTask,
  spool::{SpoolError, SpoolLimits},
};
use attempt_events::AttemptEventState;
use terminal::TerminalAttempt;

struct ActiveExecution {
  snapshots: watch::Sender<HostSnapshot>,
  cancellation: CancellationToken,
  events: mpsc::Receiver<RunnerStreamItem>,
  job: tokio::task::JoinHandle<Result<JobCompletion, JobFailure>>,
  monitor: tokio::task::JoinHandle<Result<LeaseMonitorOutcome, CoordinatorError>>,
  delivery: tokio::task::JoinHandle<Result<(), JobLifecycleError>>,
  delivery_finished: bool,
  lease_outcome: Option<LeaseMonitorOutcome>,
  error: Option<JobLifecycleError>,
}

impl ActiveExecution {
  async fn drive(
    &mut self,
    attempt_events: &mut AttemptEventState,
  ) -> Result<Option<Result<JobCompletion, JobFailure>>, JobLifecycleError> {
    let job_result = loop {
      tokio::select! {
        item = self.events.recv() => {
          if let Some(item) = item
            && self.error.is_none()
            && let Err(error) = attempt_events
              .record_runner_item(item, &self.snapshots, &self.cancellation)
              .await
          {
            self.cancellation.cancel();
            self.error = Some(error);
          }
        }
        result = &mut self.job => match result {
          Ok(result) => break Some(result),
          Err(error) => {
            self.error = Some(JobLifecycleError::Join(error));
            break None;
          }
        },
        outcome = &mut self.monitor, if self.lease_outcome.is_none() => {
          self.lease_outcome = Some(outcome.map_err(JobLifecycleError::Join)??);
        }
        result = &mut self.delivery, if !self.delivery_finished => {
          self.delivery_finished = true;
          self.error = Some(delivery_failure(result));
          self.cancellation.cancel();
        }
      }
    };
    // A runner result and a delivery failure can become ready in the same
    // scheduler turn. Observe the delivery handle once more before entering
    // terminalization so a permanent server rejection keeps its real cause.
    if !self.delivery_finished && self.delivery.is_finished() {
      self.delivery_finished = true;
      let error = delivery_failure((&mut self.delivery).await);
      self.error.get_or_insert(error);
    }
    Ok(job_result)
  }

  async fn drain_events(&mut self, attempt_events: &mut AttemptEventState) {
    while self.error.is_none()
      && let Ok(item) = self.events.try_recv()
    {
      if let Err(error) = attempt_events
        .record_runner_item(item, &self.snapshots, &self.cancellation)
        .await
      {
        self.error = Some(error);
      }
    }
  }
}

struct FinalizedJob {
  status: JobCompletionStatus,
  usage: Option<ResourceUsageSnapshot>,
  execution: Option<ExecutionEvidenceV2>,
  results: Vec<serde_json::Value>,
}

struct FinishingAttempt<'a> {
  started: std::time::Instant,
  lifecycle: &'a JobLifecycle,
  lease: &'a LeaseAssignment,
  attempt_root: &'a std::path::Path,
  events: &'a mut AttemptEventState,
  delivery_stop: &'a CancellationToken,
  active: &'a mut ActiveExecution,
}

impl FinishingAttempt<'_> {
  async fn finish(
    &mut self,
    job_result: Option<Result<JobCompletion, JobFailure>>,
    panic_cleanup: Result<(), String>,
  ) -> FinalizedJob {
    let (status, usage, execution, results, cleanup) = match job_result {
      Some(Ok(completion)) => self.finish_success(completion).await,
      Some(Err(failure)) => self.finish_failure(failure).await,
      None => (
        JobCompletionStatus::InfrastructureFailed,
        None,
        None,
        Vec::new(),
        panic_cleanup,
      ),
    };
    if let Err(error) = cleanup {
      self.active.error = Some(JobLifecycleError::Cleanup(error));
    }
    FinalizedJob {
      status,
      usage,
      execution,
      results,
    }
  }

  async fn finish_success(
    &mut self,
    completion: JobCompletion,
  ) -> (
    JobCompletionStatus,
    Option<ResourceUsageSnapshot>,
    Option<ExecutionEvidenceV2>,
    Vec<serde_json::Value>,
    Result<(), String>,
  ) {
    self.events.spool.lock().await.retain_codex_stderr(&completion);
    if !self.events.running {
      let result = self
        .events
        .transition(JobLifecycleState::Running, self.delivery_stop)
        .await;
      if let Err(error) = result {
        self.active.error.get_or_insert(error);
      }
    }
    if self.active.error.is_none()
      && let Err(error) = self
        .events
        .transition(JobLifecycleState::Freezing, self.delivery_stop)
        .await
    {
      self.active.error = Some(error);
    }
    let mut status = runner_status(completion.runner().status);
    let usage = Some(resource_snapshot(&completion.runner().final_usage));
    let execution = completion.execution().cloned();
    let mut results = completion.runner().results.clone();
    let mut frozen = None;
    if self.active.error.is_none() {
      let staging_root = self.attempt_root.join("outputs");
      let cancellation = CancellationToken::new();
      match completion.change_set().map(trusted_change_set_outputs).transpose() {
        Ok(trusted_files) => {
          let trusted_files = trusted_files.unwrap_or_default();
          let freeze = async {
            let sensitive = completion.output_sensitive_values().map_err(|_| {
              OutputError::Invalid("private execution credentials cannot be inspected for publication".into())
            })?;
            let frozen = self
              .lifecycle
              .outputs
              .freeze(
                FreezeOutputs {
                  workspace: completion.publication_workspace(),
                  workspace_prefix: completion.publication_prefix(),
                  results: &results,
                  trusted_files: &trusted_files,
                  limits: completion.output_limits(),
                  staging_root: &staging_root,
                },
                cancellation.clone(),
              )
              .await?;
            frozen
              .reject_sensitive_values(&sensitive.values().collect::<Vec<_>>(), cancellation.clone())
              .await
          };
          frozen = accept_output_result(
            run_output_while_owned(
              freeze,
              cancellation.clone(),
              &mut self.active.monitor,
              &mut self.active.lease_outcome,
            )
            .await,
            &mut status,
            &mut results,
            &mut self.active.error,
          );
        }
        Err(error) => {
          accept_output_result::<()>(
            Err(JobLifecycleError::Output(error)),
            &mut status,
            &mut results,
            &mut self.active.error,
          );
        }
      }
    }
    if self.active.error.is_none()
      && frozen.is_some()
      && let Err(error) = self
        .events
        .transition(JobLifecycleState::Uploading, self.delivery_stop)
        .await
    {
      self.active.error = Some(error);
    }
    if self.active.error.is_none()
      && let Some(frozen) = frozen
    {
      let cancellation = CancellationToken::new();
      let publish = self.lifecycle.outputs.publish(
        PublishOutputs {
          registration: &self.lifecycle.registration,
          lease: self.lease,
          frozen,
        },
        cancellation.clone(),
      );
      accept_output_result(
        run_output_while_owned(
          publish,
          cancellation,
          &mut self.active.monitor,
          &mut self.active.lease_outcome,
        )
        .await,
        &mut status,
        &mut results,
        &mut self.active.error,
      );
    }
    // The journal is synced before deleting job state. If persistence fails,
    // retain the workspace so startup recovery can inspect the last durable
    // phase instead of making an unrecorded destructive change.
    let cleaning_recorded = record_cleaning(self.events, self.delivery_stop, &mut self.active.error).await;
    let cleanup = if cleaning_recorded {
      completion.cleanup().await.map_err(|error| error.to_string())
    } else {
      Ok(())
    };
    (status, usage, execution, results, cleanup)
  }

  async fn finish_failure(
    &mut self,
    mut failure: JobFailure,
  ) -> (
    JobCompletionStatus,
    Option<ResourceUsageSnapshot>,
    Option<ExecutionEvidenceV2>,
    Vec<serde_json::Value>,
    Result<(), String>,
  ) {
    let status = job_error_status(failure.error());
    warn!(
      job_id = %self.lease.job_id,
      attempt = self.lease.attempt,
      error = %failure,
      ?status,
      "job execution failed"
    );
    if let Some(completion) = failure.take_post_run_completion() {
      // The model consumed resources before trusted capture rejected the
      // candidate. Retain its ordinary, bounded records for settlement, but
      // keep the authoritative Job failure and never publish capture products.
      let (_, usage, execution, results, cleanup) = self.finish_success(completion).await;
      return (status, usage, execution, results, cleanup);
    }
    if let Some(reason) = failure.error().preparation_failure() {
      let elapsed_millis = u64::try_from(self.started.elapsed().as_millis()).unwrap_or(u64::MAX);
      if let Err(error) = self
        .events
        .execution_not_started(elapsed_millis, reason, self.delivery_stop)
        .await
      {
        self.active.error.get_or_insert(error);
      }
    }
    let cleaning_recorded = record_cleaning(self.events, self.delivery_stop, &mut self.active.error).await;
    let cleanup = if cleaning_recorded {
      failure.cleanup().await.map_err(|error| error.to_string())
    } else {
      Ok(())
    };
    (status, None, None, Vec::new(), cleanup)
  }
}

/// Converts trusted post-run capture products into the ordinary bounded upload inputs.
///
/// These files still pass through `OutputPublisher::freeze` and the signed output
/// limits; capture authority does not bypass publication accounting.
pub fn trusted_change_set_outputs(
  captured: &octacity_changeset::CapturedChangeSet,
) -> Result<Vec<TrustedFileOutput>, OutputError> {
  if captured.manifest.bundle.name != CHANGE_SET_BUNDLE_OUTPUT
    || captured.manifest_file.name != CHANGE_SET_MANIFEST_OUTPUT
    || captured
      .manifest
      .patch
      .as_ref()
      .is_some_and(|patch| patch.name != CHANGE_SET_PATCH_OUTPUT)
  {
    return Err(OutputError::Invalid(
      "trusted ChangeSet capture returned unexpected output names".to_owned(),
    ));
  }
  let mut files = vec![trusted_change_set_file(
    captured.root.join(&captured.manifest.bundle.name),
    &captured.manifest.bundle.name,
    CHANGE_SET_BUNDLE_MEDIA_TYPE,
    captured.manifest.bundle.size_bytes,
    &captured.manifest.bundle.sha256,
  )?];
  files.push(trusted_change_set_file(
    captured.root.join(&captured.manifest_file.name),
    &captured.manifest_file.name,
    CHANGE_SET_MANIFEST_MEDIA_TYPE,
    captured.manifest_file.size_bytes,
    &captured.manifest_file.sha256,
  )?);
  if let Some(patch) = &captured.manifest.patch {
    files.push(trusted_change_set_file(
      captured.root.join(&patch.name),
      &patch.name,
      CHANGE_SET_PATCH_MEDIA_TYPE,
      patch.size_bytes,
      &patch.sha256,
    )?);
  }
  if let Some(observation) = &captured.observation {
    observation.output.validate().map_err(OutputError::Invalid)?;
    if observation.file.name != "capture-observation.json" {
      return Err(OutputError::Invalid(
        "trusted ChangeSet capture returned an unexpected observation file".to_owned(),
      ));
    }
    files.push(TrustedFileOutput::new(
      captured.root.join(&observation.file.name),
      OutputUploadMetadata {
        run_id: CHANGE_SET_CAPTURE_PRODUCER_ID,
        task_id: CHANGE_SET_CAPTURE_PRODUCER_ID,
        kind: OutputKind::Report,
        name: observation.output.name.clone(),
        content_type: None,
        report_format: Some(observation.output.schema.identity.clone()),
        transport_content_type: "application/octet-stream".to_owned(),
        size_bytes: observation.file.size_bytes,
        sha256: observation.file.sha256.clone(),
      },
    )?);
  }
  Ok(files)
}

fn trusted_change_set_file(
  path: PathBuf,
  name: &str,
  content_type: &str,
  size_bytes: u64,
  sha256: &str,
) -> Result<TrustedFileOutput, OutputError> {
  TrustedFileOutput::new(
    path,
    OutputUploadMetadata {
      run_id: CHANGE_SET_CAPTURE_PRODUCER_ID,
      task_id: CHANGE_SET_CAPTURE_PRODUCER_ID,
      kind: OutputKind::Artifact,
      name: name.to_owned(),
      content_type: Some(content_type.to_owned()),
      report_format: None,
      transport_content_type: "application/octet-stream".to_owned(),
      size_bytes,
      sha256: sha256.to_owned(),
    },
  )
}

/// Durable-delivery and heartbeat policy for one leased attempt.
#[derive(Clone, Debug)]
pub struct JobLifecycleConfig {
  /// Existing private root for attempt journals and event spools.
  pub state_root: PathBuf,
  /// Bounded runner-to-lifecycle event channel capacity.
  pub event_channel_capacity: usize,
  /// Delay before replaying events or terminal completion after a coordinator failure.
  pub event_retry_delay: Duration,
  /// Persistent event spool and append-batch limits.
  pub spool: SpoolLimits,
  /// Local retained diagnostic archive policy.
  pub diagnostics: crate::DiagnosticArchiveLimits,
  /// Independent heartbeat interval and lease safety margin.
  pub lease_monitor: LeaseMonitorPolicy,
}

impl JobLifecycleConfig {
  /// Validates durable-delivery and heartbeat policy before acquiring work.
  pub fn validate(&self) -> Result<(), JobLifecycleError> {
    if !self.state_root.is_absolute() || !self.state_root.is_dir() {
      return Err(JobLifecycleError::Invalid(
        "state_root must be an existing absolute directory".to_owned(),
      ));
    }
    if self.event_channel_capacity == 0 || self.event_retry_delay.is_zero() {
      return Err(JobLifecycleError::Invalid(
        "event channel capacity and retry delay must be greater than zero".to_owned(),
      ));
    }
    self.spool.validate()?;
    self.diagnostics.validate()?;
    self.lease_monitor.validate()?;
    Ok(())
  }
}

/// Successfully acknowledged terminal result for one attempt.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JobLifecycleOutcome {
  /// Terminal status acknowledged by the coordinator.
  pub status: JobCompletionStatus,
  /// Sticky drain directive observed while this attempt was active.
  pub drain: bool,
  /// Last globally ordered event included in terminal completion.
  pub last_event_sequence: u64,
}

#[derive(Debug, Error)]
/// Configuration, execution, lease, durability, or cleanup failure.
pub enum JobLifecycleError {
  /// Local lifecycle policy is unusable.
  #[error("invalid job lifecycle configuration: {0}")]
  Invalid(String),
  /// Coordinator transport or protocol operation failed.
  #[error(transparent)]
  Coordinator(#[from] CoordinatorError),
  /// Durable event spool operation failed.
  #[error(transparent)]
  Spool(#[from] SpoolError),
  /// Attempt journal or completion-state filesystem operation failed.
  #[error("job state I/O failed: {0}")]
  StateIo(#[source] std::io::Error),
  /// Persistent attempt state could not be encoded.
  #[error("job state JSON failed: {0}")]
  StateJson(#[source] serde_json::Error),
  /// Internal lifecycle code attempted an illegal phase transition.
  #[error("invalid job lifecycle transition from {from:?} to {to:?}")]
  InvalidTransition {
    /// Last state durably recorded in the attempt journal.
    from: Option<JobLifecycleState>,
    /// State rejected by the journal transition table.
    to: JobLifecycleState,
  },
  /// An owned asynchronous task failed unexpectedly.
  #[error("job task failed: {0}")]
  Join(#[source] tokio::task::JoinError),
  /// Lease ownership ended before fenced terminal acknowledgement.
  #[error("lease ownership ended before durable completion: {0:?}")]
  LeaseLost(LeaseMonitorOutcome),
  /// Backend or workspace cleanup could not be confirmed.
  #[error("job cleanup was not confirmed: {0}")]
  Cleanup(String),
  /// Declared outputs could not be validated or published.
  #[error(transparent)]
  Output(#[from] OutputError),
}

/// Installed adapter composition that binds an execution owner to one current lease.
/// Binding is an in-memory operation: authority, binary checks and I/O remain
/// behind the Job executor's signed admission and original cancellation window.
pub trait FactoryToolExecutionProvider: Send + Sync {
  /// Captures the current fence without authorizing or starting an operation.
  fn bind(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
  ) -> Arc<dyn octacity_job::FactoryToolExecutionOwner>;
}

/// Dependencies that run one verified lease without exposing transport to the executor.
pub struct JobLifecycle {
  coordinator: Arc<dyn CoordinatorClient>,
  cache_coordinator: Arc<dyn CacheSessionCoordinator>,
  registration: Registration,
  executor: Arc<JobExecutor>,
  factory_tools: Option<Arc<dyn FactoryToolExecutionProvider>>,
  outputs: Arc<dyn OutputPublisher>,
  capacity: HostCapacity,
  config: JobLifecycleConfig,
}

impl JobLifecycle {
  /// Constructs a lifecycle owner from already validated concrete components.
  pub fn new(
    coordinator: Arc<dyn CoordinatorClient>,
    cache_coordinator: Arc<dyn CacheSessionCoordinator>,
    registration: Registration,
    executor: Arc<JobExecutor>,
    outputs: Arc<dyn OutputPublisher>,
    capacity: HostCapacity,
    config: JobLifecycleConfig,
  ) -> Result<Self, JobLifecycleError> {
    registration.validate()?;
    capacity.validate().map_err(CoordinatorError::from)?;
    config.validate()?;
    Ok(Self {
      coordinator,
      cache_coordinator,
      registration,
      executor,
      factory_tools: None,
      outputs,
      capacity,
      config,
    })
  }

  /// Installs an explicit trusted provider; ordinary Jobs never invoke its owner.
  #[must_use]
  pub fn with_factory_tools(mut self, provider: Arc<dyn FactoryToolExecutionProvider>) -> Self {
    self.factory_tools = Some(provider);
    self
  }

  /// Executes, cleans, durably reports, and completes one verified lease.
  pub async fn run(
    &self,
    verified: VerifiedLease,
    mut snapshot: HostSnapshot,
    shutdown: CancellationToken,
  ) -> Result<JobLifecycleOutcome, JobLifecycleError> {
    let started = std::time::Instant::now();
    let lease = verified.lease;
    let fence = LeaseFence::from(&lease);
    let attempt_root = create_attempt_root(&self.config.state_root, &fence)?;
    let (mut attempt_events, delivery_progress) = AttemptEventState::create(
      &attempt_root,
      &lease,
      self.config.spool.clone(),
      &self.config.state_root,
      &self.config.diagnostics,
    )?;
    let delivery_stop = CancellationToken::new();
    snapshot.active_job = Some(ActiveJob {
      job_id: lease.job_id.clone(),
      attempt: lease.attempt,
      lease_id: lease.lease_id.clone(),
      resource_usage: None,
    });
    snapshot.validate(&self.capacity).map_err(CoordinatorError::from)?;
    let (snapshot_sender, snapshots) = watch::channel(snapshot);
    let monitor = LeaseMonitor::start(
      self.coordinator.clone(),
      self.registration.clone(),
      lease.clone(),
      self.capacity.clone(),
      snapshots,
      self.config.lease_monitor.clone(),
      shutdown,
    )?;
    let cancellation = monitor.job_cancellation();
    let draining = monitor.draining();
    let monitor_task = tokio::spawn(monitor.wait());
    let cache_grant = match verified.spec.cache() {
      Some(cache) => {
        let result = self
          .cache_coordinator
          .begin_cache_session(
            &self.registration,
            &lease,
            &BeginCacheSessionRequest {
              protocol_version: COORDINATOR_PROTOCOL_VERSION,
              request_id: cache_operation_id(&fence, "begin"),
              registration_id: self.registration.registration_id.clone(),
              lease: fence.clone(),
              cache: cache.clone(),
            },
            cancellation.clone(),
          )
          .await;
        match result {
          Ok(grant) => Some(grant),
          Err(error) => {
            cancellation.cancel();
            monitor_task.abort();
            if let Err(cleanup) = remove_unstarted_attempt(&attempt_root) {
              warn!(%error, %cleanup, path = %attempt_root.display(), "cache grant failed and unstarted attempt cleanup also failed");
            }
            return Err(error.into());
          }
        }
      }
      None => None,
    };
    let cache_session_id = cache_grant.as_ref().map(|grant| grant.session_id.clone());
    let delivery = DeliveryTask {
      coordinator: self.coordinator.clone(),
      registration: self.registration.clone(),
      lease: lease.clone(),
      spool: attempt_events.spool.clone(),
      work_available: attempt_events.work_available.clone(),
      progress: delivery_progress,
      retry_delay: self.config.event_retry_delay,
      stop: delivery_stop.clone(),
    }
    .spawn();
    attempt_events.work_available.notify_one();
    let (event_sender, events) = mpsc::channel(self.config.event_channel_capacity);
    let executor = self.executor.clone();
    let spec = verified.spec;
    let protected_inputs = lease.protected_inputs.clone();
    let job_cancellation = cancellation.clone();
    let owner = self
      .factory_tools
      .as_ref()
      .map(|provider| provider.bind(&self.registration, &lease));
    let job = tokio::spawn(async move {
      let request = ExecuteJobRequest {
        spec,
        source_credentials: BTreeMap::new(),
        cache_grant,
        protected_inputs,
      };
      match owner {
        Some(owner) => {
          executor
            .execute_with_factory_tools(request, owner, job_cancellation, &event_sender)
            .await
        }
        None => executor.execute(request, job_cancellation, &event_sender).await,
      }
    });
    let mut active = ActiveExecution {
      snapshots: snapshot_sender,
      cancellation,
      events,
      job,
      monitor: monitor_task,
      delivery,
      delivery_finished: false,
      lease_outcome: None,
      error: None,
    };
    let job_result = active.drive(&mut attempt_events).await?;
    // A panicked job task cannot revoke its private bearer. Stop backend
    // resources and delete the owned workspace before revoking server access.
    // Recording Cleaning first preserves the recovery contract even on this
    // exceptional path.
    let panic_cleanup = if job_result.is_none() {
      let cleaning_recorded = record_cleaning(&mut attempt_events, &delivery_stop, &mut active.error).await;
      if cleaning_recorded {
        self.executor.cleanup_orphans().await.map_err(|error| error.to_string())
      } else {
        Ok(())
      }
    } else {
      Ok(())
    };
    if let Some(session_id) = cache_session_id {
      let revocation = RevokeCacheSessionRequest {
        protocol_version: COORDINATOR_PROTOCOL_VERSION,
        request_id: cache_operation_id(&fence, "revoke"),
        registration_id: self.registration.registration_id.clone(),
        lease: fence.clone(),
        session_id,
      };
      if let Err(error) = self
        .cache_coordinator
        .revoke_cache_session(&self.registration, &lease, &revocation, CancellationToken::new())
        .await
      {
        active.error.get_or_insert(JobLifecycleError::Coordinator(error));
      }
    }
    active.drain_events(&mut attempt_events).await;

    let finalized = FinishingAttempt {
      started,
      lifecycle: self,
      lease: &lease,
      attempt_root: &attempt_root,
      events: &mut attempt_events,
      delivery_stop: &delivery_stop,
      active: &mut active,
    }
    .finish(job_result, panic_cleanup)
    .await;

    if let Some(error) = active.error {
      let _ = stop_delivery(
        &delivery_stop,
        &attempt_events.work_available,
        &mut active.delivery,
        &mut active.delivery_finished,
      )
      .await;
      active.monitor.abort();
      return Err(error);
    }

    TerminalAttempt {
      lifecycle: self,
      lease,
      fence,
      attempt_root,
      events: attempt_events,
      delivery_stop,
      delivery: active.delivery,
      delivery_finished: active.delivery_finished,
      monitor: active.monitor,
      lease_outcome: active.lease_outcome,
      draining,
    }
    .complete(
      finalized.status,
      finalized.usage,
      finalized.execution,
      finalized.results,
    )
    .await
  }
}

/// Runs one output phase while preserving the lease monitor's authoritative
/// terminal reason. Execution cancellation and output cancellation are
/// intentionally distinct: a coordinator `Cancel` still permits the agent to
/// freeze and upload outputs already produced by the cancelled command, while
/// fencing, expiry, or shutdown revoke the current phase immediately.
async fn run_output_while_owned<T>(
  operation: impl Future<Output = Result<T, OutputError>>,
  cancellation: CancellationToken,
  monitor: &mut tokio::task::JoinHandle<Result<LeaseMonitorOutcome, CoordinatorError>>,
  lease_outcome: &mut Option<LeaseMonitorOutcome>,
) -> Result<T, JobLifecycleError> {
  if let Some(outcome) = *lease_outcome {
    return if fatal_lease(&outcome) {
      Err(JobLifecycleError::LeaseLost(outcome))
    } else {
      operation.await.map_err(output_failure)
    };
  }

  tokio::pin!(operation);
  tokio::select! {
    biased;
    outcome = &mut *monitor => {
      let outcome = outcome.map_err(JobLifecycleError::Join)??;
      *lease_outcome = Some(outcome);
      if fatal_lease(&outcome) {
        cancellation.cancel();
        // The output phase owns private staging cleanup. Let it observe
        // cancellation before returning the lease-specific error instead of
        // dropping the future with partially written immutable state.
        let _ = operation.await;
        Err(JobLifecycleError::LeaseLost(outcome))
      } else {
        operation.await.map_err(output_failure)
      }
    }
    result = &mut operation => result.map_err(output_failure),
  }
}

/// Converts a job-local output failure into a terminal infrastructure status.
/// Lease, durability, and cleanup failures remain lifecycle errors because the
/// agent cannot safely claim terminal completion for those cases.
fn accept_output_result<T>(
  result: Result<T, JobLifecycleError>,
  status: &mut JobCompletionStatus,
  results: &mut Vec<serde_json::Value>,
  lifecycle_error: &mut Option<JobLifecycleError>,
) -> Option<T> {
  match result {
    Ok(value) => Some(value),
    Err(JobLifecycleError::Output(error)) => {
      warn!(%error, "job output validation or publication failed");
      *status = JobCompletionStatus::InfrastructureFailed;
      results.clear();
      None
    }
    Err(error) => {
      *lifecycle_error = Some(error);
      None
    }
  }
}

fn output_failure(error: OutputError) -> JobLifecycleError {
  if let OutputError::Coordinator(coordinator) = &error
    && let Some(outcome) = coordinator.lease_loss()
  {
    return JobLifecycleError::LeaseLost(outcome);
  }
  match error {
    OutputError::Cleanup { .. } | OutputError::OperationAndCleanup { .. } => {
      JobLifecycleError::Cleanup(error.to_string())
    }
    error => JobLifecycleError::Output(error),
  }
}

/// Stops the event worker once and preserves a worker error when no earlier
/// lifecycle failure already owns the return path.
async fn stop_delivery(
  stop: &CancellationToken,
  work_available: &Notify,
  delivery: &mut tokio::task::JoinHandle<Result<(), JobLifecycleError>>,
  finished: &mut bool,
) -> Result<(), JobLifecycleError> {
  stop.cancel();
  work_available.notify_waiters();
  if *finished {
    return Ok(());
  }
  *finished = true;
  delivery.await.map_err(JobLifecycleError::Join)?
}

/// Converts delivery completion observed before an intentional stop into the
/// single failure value owned by the lifecycle state machine.
fn delivery_failure(result: Result<Result<(), JobLifecycleError>, tokio::task::JoinError>) -> JobLifecycleError {
  match result {
    Ok(Ok(())) => JobLifecycleError::Invalid("event delivery stopped before lifecycle shutdown".to_owned()),
    Ok(Err(error)) => error,
    Err(error) => JobLifecycleError::Join(error),
  }
}

fn stream_kind(item: RunnerStreamItem) -> AttemptEventKind {
  match item {
    RunnerStreamItem::Event(event) => AttemptEventKind::Runner {
      event: RunnerEventPayload {
        schema_version: event.schema_version,
        sequence: event.sequence,
        timestamp: event.timestamp,
        category: event.category,
        data: event.data,
      },
    },
    RunnerStreamItem::ResourceUsage(usage) => AttemptEventKind::Agent {
      event: AgentLifecycleEvent::ResourceUsage {
        usage: resource_snapshot(&usage),
      },
    },
    RunnerStreamItem::AccountingUnavailable { consecutive_failures } => AttemptEventKind::Agent {
      event: AgentLifecycleEvent::AccountingUnavailable { consecutive_failures },
    },
  }
}

fn resource_snapshot(usage: &ResourceUsage) -> ResourceUsageSnapshot {
  ResourceUsageSnapshot {
    observed_at_unix_ms: unix_now_millis(),
    elapsed_ms: usage.elapsed_ms,
    cpu_time_ms: usage.cpu_time_ms,
    memory_current_bytes: usage.memory_current_bytes,
    memory_peak_bytes: usage.memory_peak_bytes,
    disk_current_bytes: usage.disk_current_bytes,
    disk_peak_bytes: usage.disk_peak_bytes,
    io_read_bytes: usage.io_read_bytes,
    io_written_bytes: usage.io_written_bytes,
    network_received_bytes: usage.network_received_bytes,
    network_transmitted_bytes: usage.network_transmitted_bytes,
  }
}

async fn record_cleaning(
  events: &mut AttemptEventState,
  cancellation: &CancellationToken,
  lifecycle_error: &mut Option<JobLifecycleError>,
) -> bool {
  match events.transition(JobLifecycleState::Cleaning, cancellation).await {
    Ok(()) => true,
    Err(error) => {
      lifecycle_error.get_or_insert(error);
      false
    }
  }
}

fn runner_status(status: RunStatus) -> JobCompletionStatus {
  match status {
    RunStatus::Succeeded => JobCompletionStatus::Succeeded,
    RunStatus::Failed => JobCompletionStatus::Failed,
    RunStatus::Cancelled => JobCompletionStatus::Cancelled,
  }
}

fn job_error_status(error: &JobError) -> JobCompletionStatus {
  match error {
    JobError::Cancelled => JobCompletionStatus::Cancelled,
    JobError::TimedOut => JobCompletionStatus::TimedOut,
    _ if error.preparation_failure() == Some(octacity_protocol::ExecutionPreparationFailure::EnvironmentTimeout) => {
      JobCompletionStatus::TimedOut
    }
    _ => JobCompletionStatus::InfrastructureFailed,
  }
}

fn fatal_lease(outcome: &LeaseMonitorOutcome) -> bool {
  matches!(
    outcome,
    LeaseMonitorOutcome::Fenced | LeaseMonitorOutcome::Expired | LeaseMonitorOutcome::Shutdown
  )
}

fn create_attempt_root(state_root: &std::path::Path, fence: &LeaseFence) -> Result<PathBuf, JobLifecycleError> {
  let jobs = state_root.join("jobs");
  create_private_directory(&jobs, false)?;
  let root = jobs.join(attempt_directory(fence));
  create_private_directory(&root, true)?;
  Ok(root)
}

/// Removes an attempt that never reached runner or delivery ownership.
fn remove_unstarted_attempt(path: &std::path::Path) -> Result<(), JobLifecycleError> {
  match fs::remove_dir_all(path) {
    Ok(()) => Ok(()),
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
    Err(error) => Err(JobLifecycleError::StateIo(error)),
  }
}

pub(crate) fn create_private_directory(path: &std::path::Path, exclusive: bool) -> Result<(), JobLifecycleError> {
  if !exclusive && path.is_dir() {
    return octacity_private_fs::validate_private_access(path).map_err(JobLifecycleError::StateIo);
  }
  octacity_private_fs::create_private_directory(path).map_err(JobLifecycleError::StateIo)
}

pub(crate) fn attempt_directory(fence: &LeaseFence) -> String {
  let mut digest = Sha256::new();
  digest.update(fence.lease_id.as_bytes());
  digest.update([0]);
  digest.update(fence.fencing_token.as_bytes());
  format!("attempt-{}", hex::encode(digest.finalize()))
}

fn cache_operation_id(fence: &LeaseFence, operation: &str) -> String {
  let mut digest = Sha256::new();
  digest.update(b"octacity-cache-session-v1");
  digest.update([0]);
  digest.update(fence.lease_id.as_bytes());
  digest.update([0]);
  digest.update(fence.fencing_token.as_bytes());
  digest.update([0]);
  digest.update(operation.as_bytes());
  format!("cache-{operation}-{}", hex::encode(digest.finalize()))
}

pub(crate) fn is_attempt_directory(name: &str) -> bool {
  name.len() == 72
    && name.starts_with("attempt-")
    && name[8..]
      .bytes()
      .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn completion_id(fence: &LeaseFence) -> String {
  format!("completion-{}", &attempt_directory(fence)[8..])
}

fn persist_completion(path: &std::path::Path, completion: &CompleteLeaseRequest) -> Result<(), JobLifecycleError> {
  completion.validate().map_err(CoordinatorError::from)?;
  let file = fs::OpenOptions::new()
    .create_new(true)
    .write(true)
    .open(path.join("completion.json"))
    .map_err(JobLifecycleError::StateIo)?;
  serde_json::to_writer(&file, completion).map_err(JobLifecycleError::StateJson)?;
  file.sync_data().map_err(JobLifecycleError::StateIo)
}

fn unix_now_millis() -> u64 {
  u64::try_from(
    std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .unwrap_or_default()
      .as_millis(),
  )
  .unwrap_or(u64::MAX)
}

#[cfg(test)]
#[path = "lifecycle_tests.rs"]
pub(crate) mod tests;
