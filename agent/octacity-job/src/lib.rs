//! Owns the complete, backend-neutral lifecycle of one verified job.
//!
//! This crate implements the Agent-side **Executor** role. It accepts an
//! already verified intent, creates one private workspace,
//! materializes the exact source revision, selects the requested execution
//! backend without fallback, drives `octa-runner`, and transfers every created
//! workspace to its caller for explicitly ordered cleanup. Concrete VCS,
//! process, microVM, and transport mechanics remain behind their respective
//! interfaces. The server-side Orchestrator never performs this work.
//!
//! See the [canonical glossary] and [server ownership guide].
//!
//! [canonical glossary]: https://github.com/OctaHive/OctaCity/blob/main/CONTEXT.md
//! [server ownership guide]: https://github.com/OctaHive/OctaCity/blob/main/docs/architecture/server.md

#![warn(missing_docs)]

mod execution_route;
mod factory_preflight;
mod protected_inputs;
mod source_view;
mod tool_action_gate;

pub use execution_route::ExecutionBackendRoute;
use execution_route::{ExecutableJobSpec, ExecutableRuntime, SelectedBackend};
use factory_preflight::FactoryAdmission;
pub use factory_preflight::FactoryPreflightError;
pub use protected_inputs::{
  ProtectedInputError, ProtectedInputStager, ProtectedInputStagerConfig, StagedProtectedInputs,
};
pub use tool_action_gate::{
  AuthorizedFactoryToolAction, FactoryToolActionEnforcementError, enforce_factory_tool_action,
};

use std::{
  collections::{BTreeMap, BTreeSet},
  fs,
  path::{Path, PathBuf},
  sync::Arc,
  time::Duration,
};

use octacity_cache_session::{CacheSessionContext, CacheSessionError, CacheSessionManager, PreparedCacheSession};
use octacity_changeset::{
  CaptureError, CaptureRequest, CapturedChangeSet, ChangeSetCapturer, ChangeSetMaterializer, CommitSubject,
  MaterializationError, MaterializationRequest,
};
use octacity_execution::{ExecutionBackend, ExecutionError, FactoryExecutionLayout, NetworkAccess, StartExecution};
use octacity_identity::{WorkloadIdentityError, WorkloadIdentityLease, WorkloadIdentityProvider};
use octacity_protocol::{
  BeginCacheSessionResponse, ChangeSetCommitStyleV3, ExecutionCacheIdentityV2, ExecutionEvidenceV2, ExecutionMode,
  ExecutionProviderId, ExecutionSpec, FACTORY_OUTPUT_ROOT, FACTORY_SOURCE_ROOT, FACTORY_WORKSPACE_ROOT,
  FactoryMountModeV3, FactoryPermissionSetV3, NetworkPolicy, OutputLimits, ProtectedInputTransferV3, RuntimeMode,
  VerifiedJobSpec,
};
use octacity_runner::{
  RunStatus, RunnerCompletion, RunnerInstallation, RunnerInstallationError, RunnerJobRequest, RunnerRedactions,
  RunnerSensitiveValues, RunnerStreamItem, RunnerSupervisionError, RunnerSupervisionPolicy, VerifiedExternalExecutable,
  supervise_with_private_variables,
};
use octacity_source::{MaterializedSource, SourceError, SourceMaterializationRequest, SourceMaterializer};
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tokio::{sync::mpsc, time::Instant};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

mod commit_subject;
mod factory_tool_execution;
pub use factory_tool_execution::{FactoryToolExecutionOwner, FactoryToolExecutionScope};

mod factory_credentials;
pub use factory_credentials::FactoryCredentialProfile;

/// Verified execution intent and agent-resolved source credentials for one job.
#[derive(Debug)]
pub struct ExecuteJobRequest {
  /// JobSpec verified against the active lease before this layer is called.
  pub spec: VerifiedJobSpec,
  /// Agent-resolved credential files keyed by source-plugin handle.
  pub source_credentials: BTreeMap<String, PathBuf>,
  /// Fenced cache authority obtained out of band from the signed JobSpec.
  pub cache_grant: Option<BeginCacheSessionResponse>,
  /// Lease-scoped transfer capabilities matching a signed v3 manifest.
  /// Ordinary v1/v2 Jobs must provide an empty collection.
  pub protected_inputs: Vec<ProtectedInputTransferV3>,
}

/// Successful terminal data from source acquisition and `octa-runner`.
#[derive(Debug)]
pub struct JobCompletion {
  source: Option<MaterializedSource>,
  runner: RunnerCompletion,
  output_limits: octacity_protocol::OutputLimits,
  workspace: PathBuf,
  publication_workspace: Option<PathBuf>,
  job_root: Option<PathBuf>,
  execution: Option<ExecutionEvidenceV2>,
  change_set: Option<CapturedChangeSet>,
  private_credential: Option<octacity_runner::RunnerPrivateCredentialGuard>,
  sensitive_values: octacity_runner::RunnerSensitiveValues,
}

/// Failed execution plus any workspace that must be cleaned by the caller.
///
/// Keeping the retained path with the failure lets the outer durable lifecycle
/// record `Cleaning` before it invokes the destructive operation. A failure
/// raised before workspace creation carries no cleanup responsibility.
#[derive(Debug)]
pub struct JobFailure {
  error: JobError,
  job_root: Option<PathBuf>,
  post_run_completion: Option<Box<JobCompletion>>,
}

impl JobFailure {
  fn without_workspace(error: JobError) -> Self {
    Self {
      error,
      job_root: None,
      post_run_completion: None,
    }
  }

  fn with_workspace(error: JobError, job_root: PathBuf) -> Self {
    Self {
      error,
      job_root: Some(job_root),
      post_run_completion: None,
    }
  }

  /// Returns the operation failure independently of cleanup state.
  pub fn error(&self) -> &JobError {
    &self.error
  }

  /// Transfers a completed runner after trusted capture rejected its candidate.
  /// The Job remains failed; only ordinary runner records can be settled. The
  /// returned completion owns cleanup and never contains a captured ChangeSet.
  pub fn take_post_run_completion(&mut self) -> Option<JobCompletion> {
    self.post_run_completion.take().map(|completion| *completion)
  }

  /// Removes retained filesystem state after the caller durably records its
  /// cleaning phase. Absence is valid for preflight failures.
  pub async fn cleanup(mut self) -> Result<(), JobError> {
    if let Some(completion) = self.take_post_run_completion() {
      return completion.cleanup().await;
    }
    let Some(job_root) = self.job_root.as_ref() else {
      return Ok(());
    };
    match tokio::fs::remove_dir_all(job_root).await {
      Ok(()) => {
        self.job_root = None;
        Ok(())
      }
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
        self.job_root = None;
        Ok(())
      }
      Err(error) => Err(JobError::Cleanup(error)),
    }
  }
}

impl Drop for JobFailure {
  fn drop(&mut self) {
    if let Some(job_root) = &self.job_root {
      warn!(path = %job_root.display(), "job failure dropped before workspace cleanup");
    }
  }
}

impl std::fmt::Display for JobFailure {
  fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    self.error.fmt(formatter)
  }
}

impl std::error::Error for JobFailure {
  fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
    self.error.source()
  }
}

impl From<JobError> for JobFailure {
  fn from(error: JobError) -> Self {
    Self::without_workspace(error)
  }
}

impl JobCompletion {
  /// Inspect the final native credential copy after backend destruction.
  /// Both original and refreshed values must be excluded from frozen outputs;
  /// an uninspectable credential file prevents publication.
  pub fn output_sensitive_values(&self) -> Result<octacity_runner::RunnerSensitiveValues, JobError> {
    output_sensitive_values(&self.sensitive_values, self.private_credential.as_ref())
  }

  /// Returns verified source provenance, absent for explicit source-free execution.
  pub fn source(&self) -> Option<&MaterializedSource> {
    self.source.as_ref()
  }

  /// Returns the terminal runner result and final resource usage.
  pub fn runner(&self) -> &RunnerCompletion {
    &self.runner
  }

  /// Signed bounds to apply while collecting and uploading job outputs.
  pub fn output_limits(&self) -> &octacity_protocol::OutputLimits {
    &self.output_limits
  }

  /// Host workspace retained after runner shutdown for output processing.
  pub fn workspace(&self) -> &Path {
    &self.workspace
  }

  /// Retained directory authorized for runner-declared output publication.
  /// Anchored or source-free managed execution selects only Output; repository Jobs retain Source.
  pub fn publication_workspace(&self) -> &Path {
    self.publication_workspace.as_deref().unwrap_or(&self.workspace)
  }

  /// Exact guest-relative namespace for the managed Output directory.
  pub fn publication_prefix(&self) -> Option<&Path> {
    self.publication_workspace.as_ref().map(|_| managed_output_prefix())
  }

  /// Concrete provider evidence for a provider-neutral v2 execution.
  #[must_use]
  pub const fn execution(&self) -> Option<&ExecutionEvidenceV2> {
    self.execution.as_ref()
  }

  /// Trusted ChangeSet captured after a successful writable Factory runner.
  #[must_use]
  pub const fn change_set(&self) -> Option<&CapturedChangeSet> {
    self.change_set.as_ref()
  }

  /// Permanently removes all filesystem state retained for this job.
  pub async fn cleanup(mut self) -> Result<(), JobError> {
    let Some(job_root) = self.job_root.as_ref() else {
      return Ok(());
    };
    tokio::fs::remove_dir_all(job_root).await.map_err(JobError::Cleanup)?;
    self.job_root = None;
    Ok(())
  }
}

impl Drop for JobCompletion {
  fn drop(&mut self) {
    if let Some(job_root) = &self.job_root {
      warn!(path = %job_root.display(), "job completion dropped before workspace cleanup");
    }
  }
}

/// Filesystem and timing policy owned by the job lifecycle.
#[derive(Clone, Debug)]
pub struct JobExecutorConfig {
  /// Existing agent-owned root under which private job directories are created.
  pub work_root: PathBuf,
  /// Agent-side upper bound for a signed job's writable workspace request.
  pub max_workspace_bytes: u64,
  /// Allows a signed job to select unrestricted network access.
  pub allow_unrestricted_network: bool,
  /// Complete local allowlist from which restricted jobs may select hosts.
  pub allowed_network_hosts: Vec<String>,
  /// Agent-owned maxima applied to signed artifact and report quotas.
  pub max_output_limits: OutputLimits,
  /// Time allowed for source plugins and the runner to stop gracefully.
  pub cancellation_grace: Duration,
  /// Runner protocol and resource-accounting timing policy.
  pub runner_supervision: RunnerSupervisionPolicy,
  /// Operator-selected executables already matched to the installed Octa release.
  pub external_executables: BTreeMap<String, VerifiedExternalExecutable>,
  /// Independent operator-owned ceiling for signed Factory permissions.
  ///
  /// Absence disables Factory execution without affecting ordinary CI jobs.
  pub factory_permissions: Option<FactoryPermissionSetV3>,
}

/// Construction or lifecycle failure for one job.
#[derive(Debug, Error)]
pub enum JobError {
  #[error("invalid job executor configuration: {0}")]
  /// Executor construction or request data violates a local invariant.
  Invalid(String),
  #[error("installed Octa does not satisfy the job: {0}")]
  /// The installed runner or plugin set differs from the signed requirement.
  RunnerInstallation(#[source] Box<RunnerInstallationError>),
  #[error("runtime mode '{0:?}' is not enabled")]
  /// No configured execution backend implements the requested runtime mode.
  RuntimeUnavailable(RuntimeMode),
  /// No qualified provider implements a negotiated provider-neutral mode yet.
  #[error("execution mode '{0:?}' is not enabled")]
  ExecutionModeUnavailable(ExecutionMode),
  #[error("workload identity failed: {0}")]
  /// Local workload identity selection, provisioning, or revocation failed.
  WorkloadIdentity(#[source] Box<WorkloadIdentityError>),
  /// The selected execution mode cannot safely project workload identity.
  #[error("execution mode '{0:?}' does not support workload identity projection")]
  WorkloadIdentityUnsupported(ExecutionMode),
  /// Cache grant validation, private bearer provisioning, or revocation failed.
  #[error("cache session failed: {0}")]
  CacheSession(#[source] Box<CacheSessionError>),
  /// Execution and cache credential revocation both failed.
  #[error("job failed ({operation}) and cache session revocation also failed: {revocation}")]
  OperationAndCacheRevocation {
    /// Original job lifecycle failure.
    operation: Box<JobError>,
    /// Additional private cache cleanup failure.
    revocation: Box<CacheSessionError>,
  },
  #[error("job failed ({operation}) and workload identity revocation also failed: {revocation}")]
  /// Both execution and mandatory identity revocation failed.
  OperationAndIdentityRevocation {
    /// Original job lifecycle failure.
    operation: Box<JobError>,
    /// Additional identity revocation failure.
    revocation: Box<WorkloadIdentityError>,
  },
  #[error("job requests {requested} workspace bytes, exceeding the agent limit {maximum}")]
  /// The signed writable-disk request exceeds local agent policy.
  WorkspaceLimit {
    /// Bytes requested by the signed job.
    requested: u64,
    /// Maximum bytes allowed by the agent.
    maximum: u64,
  },
  #[error("job network policy exceeds the agent's local policy: {0}")]
  /// The signed network request is broader than local operator policy.
  NetworkPolicy(String),
  #[error("job output limits exceed the agent's local maxima")]
  /// At least one signed artifact or report quota exceeds local policy.
  OutputLimit,
  /// Signed Factory authority exceeded local policy or verified inventory.
  #[error("Factory execution preflight failed: {0}")]
  FactoryPreflight(#[source] FactoryPreflightError),
  /// Protected Factory inputs could not be staged or revalidated safely.
  #[error("protected Factory inputs failed: {0}")]
  ProtectedInputs(#[source] ProtectedInputError),
  /// Trusted post-run candidate capture failed.
  #[error("trusted ChangeSet capture failed: {0}")]
  ChangeSetCapture(#[source] CaptureError),
  /// Trusted pre-run candidate reconstruction failed.
  #[error("trusted ChangeSet materialization failed: {0}")]
  ChangeSetMaterialization(#[source] MaterializationError),
  /// Execution failed and protected-input cleanup also failed.
  #[error("job failed ({operation}) and protected-input cleanup also failed: {cleanup}")]
  OperationAndProtectedInputCleanup {
    /// Original lifecycle failure.
    operation: Box<JobError>,
    /// Additional immutable-input cleanup failure.
    cleanup: ProtectedInputError,
  },
  #[error("job was cancelled before runner execution")]
  /// Cancellation stopped the job lifecycle.
  Cancelled,
  #[error("job execution deadline expired")]
  /// The job's absolute execution deadline expired.
  TimedOut,
  #[error("source acquisition failed: {0}")]
  /// Trusted source-plugin resolution or materialization failed.
  Source(#[source] Box<SourceError>),
  #[error("runner supervision failed: {0}")]
  /// Runner execution, protocol handling, or backend cleanup failed.
  Runner(#[source] Box<RunnerSupervisionError>),
  #[error("failed to {action} '{path}': {source}")]
  /// A workspace filesystem operation failed.
  Filesystem {
    /// Human-readable operation being attempted.
    action: &'static str,
    /// Filesystem path involved in the operation.
    path: PathBuf,
    /// Underlying filesystem error.
    source: std::io::Error,
  },
  #[error("workspace cleanup failed: {0}")]
  /// Explicit successful-job cleanup failed.
  Cleanup(#[source] std::io::Error),
  #[error("orphan cleanup failed: {0}")]
  /// One or more backend resources or abandoned workspaces could not be removed.
  OrphanCleanup(String),
}

impl JobError {
  /// Positive local knowledge that no task command was sent; not inferred from missing reports.
  pub fn preparation_failure(&self) -> Option<octacity_protocol::ExecutionPreparationFailure> {
    match self {
      Self::FactoryPreflight(FactoryPreflightError::CredentialAccess) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialAccess)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialRefresh) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialRefresh)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialRateLimits) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialRateLimits)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialModels) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialModels)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialTimeout) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialTimeout)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialClient) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialClient)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialSession) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialSession)
      }
      Self::FactoryPreflight(FactoryPreflightError::CredentialSignIn) => {
        Some(octacity_protocol::ExecutionPreparationFailure::CredentialSignIn)
      }
      Self::Runner(error) if error.task_was_not_started() => Some(
        error
          .preparation_failure()
          .unwrap_or(octacity_protocol::ExecutionPreparationFailure::Environment),
      ),
      Self::OperationAndProtectedInputCleanup { operation, .. } => operation.preparation_failure(),
      _ => None,
    }
  }
}

/// Immutable dependencies and policy limits used for every job on an agent.
pub struct JobExecutor {
  runner: RunnerInstallation,
  source: Arc<dyn SourceMaterializer>,
  identity: Arc<dyn WorkloadIdentityProvider>,
  cache: Option<Arc<CacheSessionManager>>,
  backends: BTreeMap<RuntimeMode, Arc<dyn ExecutionBackend>>,
  execution_backends: BTreeMap<ExecutionProviderId, ExecutionBackendRoute>,
  work_root: PathBuf,
  max_workspace_bytes: u64,
  allow_unrestricted_network: bool,
  allowed_network_hosts: BTreeSet<String>,
  max_output_limits: OutputLimits,
  cancellation_grace: Duration,
  runner_supervision: RunnerSupervisionPolicy,
  external_executables: BTreeMap<String, VerifiedExternalExecutable>,
  factory_permissions: Option<FactoryPermissionSetV3>,
  factory_credential_profiles: BTreeMap<String, FactoryCredentialProfile>,
  protected_input_stager: Option<ProtectedInputStager>,
  change_set_capturer: Option<Arc<dyn ChangeSetCapturer>>,
  change_set_materializer: Option<Arc<dyn ChangeSetMaterializer>>,
}

impl JobExecutor {
  /// Validates immutable agent dependencies and constructs a job orchestrator.
  /// An empty backend map is valid for an inventory-only agent; every job is
  /// then rejected as unavailable before source materialization.
  pub fn new(
    runner: RunnerInstallation,
    source: Arc<dyn SourceMaterializer>,
    identity: Arc<dyn WorkloadIdentityProvider>,
    backends: BTreeMap<RuntimeMode, Arc<dyn ExecutionBackend>>,
    config: JobExecutorConfig,
  ) -> Result<Self, JobError> {
    if config.max_workspace_bytes == 0 || config.cancellation_grace.is_zero() {
      return Err(JobError::Invalid(
        "workspace limit and cancellation grace must be greater than zero".to_owned(),
      ));
    }
    config
      .runner_supervision
      .validate()
      .map_err(|error| JobError::Invalid(error.to_string()))?;
    config.max_output_limits.validate().map_err(JobError::Invalid)?;
    if let Some(permissions) = &config.factory_permissions {
      permissions
        .validate()
        .map_err(|_| JobError::FactoryPreflight(FactoryPreflightError::InvalidLocalGrants))?;
    }
    let configured_network_host_count = config.allowed_network_hosts.len();
    let allowed_network_hosts = config.allowed_network_hosts.into_iter().collect::<BTreeSet<_>>();
    if allowed_network_hosts.len() != configured_network_host_count {
      return Err(JobError::Invalid(
        "allowed network hosts must not contain duplicates".to_owned(),
      ));
    }
    if allowed_network_hosts
      .iter()
      .any(|host| host.trim() != host || host.is_empty() || host.chars().any(char::is_control))
    {
      return Err(JobError::Invalid(
        "allowed network hosts must be non-empty trimmed values without control characters".to_owned(),
      ));
    }
    let work_root = config
      .work_root
      .canonicalize()
      .map_err(|source| filesystem("canonicalize work root", &config.work_root, source))?;
    if !work_root.is_dir() {
      return Err(JobError::Invalid("work_root must be a directory".to_owned()));
    }
    Ok(Self {
      runner,
      source,
      identity,
      cache: None,
      backends,
      execution_backends: BTreeMap::new(),
      work_root,
      max_workspace_bytes: config.max_workspace_bytes,
      allow_unrestricted_network: config.allow_unrestricted_network,
      allowed_network_hosts,
      max_output_limits: config.max_output_limits,
      cancellation_grace: config.cancellation_grace,
      runner_supervision: config.runner_supervision,
      external_executables: config.external_executables,
      factory_permissions: config.factory_permissions,
      factory_credential_profiles: BTreeMap::new(),
      protected_input_stager: None,
      change_set_capturer: None,
      change_set_materializer: None,
    })
  }

  /// Enables job-scoped cache grants for an installation that advertises them.
  pub fn with_cache(mut self, cache: Arc<CacheSessionManager>) -> Self {
    self.cache = Some(cache);
    self
  }

  /// Enables lease-scoped protected-input transfers for admitted Factory jobs.
  pub fn with_protected_input_stager(mut self, stager: ProtectedInputStager) -> Self {
    self.protected_input_stager = Some(stager);
    self
  }

  /// Enables trusted post-run ChangeSet capture for signed writable stages.
  pub fn with_change_set_capturer(mut self, capturer: Arc<dyn ChangeSetCapturer>) -> Self {
    self.change_set_capturer = Some(capturer);
    self
  }

  /// Enables trusted pre-run reconstruction of accepted ChangeSets.
  pub fn with_change_set_materializer(mut self, materializer: Arc<dyn ChangeSetMaterializer>) -> Self {
    self.change_set_materializer = Some(materializer);
    self
  }

  /// Enables explicitly configured provider-neutral execution routes.
  pub fn with_execution_backends(
    mut self,
    routes: impl IntoIterator<Item = ExecutionBackendRoute>,
  ) -> Result<Self, JobError> {
    for route in routes {
      let provider = route.capability.provider.clone();
      if self.execution_backends.insert(provider.clone(), route).is_some() {
        return Err(JobError::Invalid(format!(
          "execution provider '{provider}' is configured more than once"
        )));
      }
    }
    Ok(self)
  }

  /// Runs one verified job and retains its workspace for output processing.
  /// The caller must finish by invoking [`JobCompletion::cleanup`].
  pub async fn execute(
    &self,
    request: ExecuteJobRequest,
    cancellation: CancellationToken,
    events: &mpsc::Sender<RunnerStreamItem>,
  ) -> Result<JobCompletion, JobFailure> {
    self.execute_inner(request, None, cancellation, events).await
  }

  /// Runs a controlled Job with explicit trusted per-lease execution ownership.
  /// The caller must compose the owner from current registration and lease;
  /// neither a Flow nor a runner can provide or replace it.
  pub async fn execute_with_factory_tools(
    &self,
    request: ExecuteJobRequest,
    owner: Arc<dyn FactoryToolExecutionOwner>,
    cancellation: CancellationToken,
    events: &mpsc::Sender<RunnerStreamItem>,
  ) -> Result<JobCompletion, JobFailure> {
    self.execute_inner(request, Some(owner), cancellation, events).await
  }

  async fn execute_inner(
    &self,
    request: ExecuteJobRequest,
    tool_owner: Option<Arc<dyn FactoryToolExecutionOwner>>,
    cancellation: CancellationToken,
    events: &mpsc::Sender<RunnerStreamItem>,
  ) -> Result<JobCompletion, JobFailure> {
    let spec = ExecutableJobSpec::try_from(request.spec).map_err(JobFailure::from)?;
    if spec.source.is_none() && !request.source_credentials.is_empty() {
      return Err(JobError::Invalid("source-free execution cannot consume source credentials".to_owned()).into());
    }
    let managed_deadline = spec
      .execution_deadline
      .map(|deadline| {
        let now = std::time::SystemTime::now()
          .duration_since(std::time::UNIX_EPOCH)
          .map_err(|_| JobError::Invalid("system clock is before the Unix epoch".to_owned()))?;
        let remaining = Duration::from_millis(deadline)
          .checked_sub(now)
          .filter(|duration| !duration.is_zero())
          .ok_or(JobError::TimedOut)?;
        Instant::now()
          .checked_add(remaining)
          .ok_or_else(|| JobError::Invalid("execution deadline is out of range".to_owned()))
      })
      .transpose()?;
    if spec.cache.is_some() != request.cache_grant.is_some() {
      return Err(
        JobError::Invalid("signed cache policy and fenced cache grant must be present together".to_owned()).into(),
      );
    }

    // Verify every immutable dependency before creating a workspace or
    // starting a source plugin.
    self
      .runner
      .verify(&spec.octa)
      .map_err(|error| JobError::RunnerInstallation(Box::new(error)))?;
    if let Some(source) = &spec.source {
      self
        .source
        .verify(source)
        .map_err(|error| JobError::Source(Box::new(error)))?;
    }
    let mut selected = self.select_backend(&spec.runtime)?;
    if spec.runtime.workload_identity_profile().is_some()
      && selected
        .evidence
        .as_ref()
        .is_some_and(|evidence| evidence.target.mode == ExecutionMode::Host)
    {
      return Err(JobError::WorkloadIdentityUnsupported(ExecutionMode::Host).into());
    }
    if spec.runtime.writable_disk_bytes() > self.max_workspace_bytes {
      return Err(
        JobError::WorkspaceLimit {
          requested: spec.runtime.writable_disk_bytes(),
          maximum: self.max_workspace_bytes,
        }
        .into(),
      );
    }
    if !spec.outputs.is_within(&self.max_output_limits) {
      return Err(JobError::OutputLimit.into());
    }
    let network = self.authorize_network(spec.runtime.network())?;
    if let Some(profile) = spec.runtime.workload_identity_profile()
      && !self.identity.supports(profile)
    {
      return Err(JobError::WorkloadIdentity(Box::new(WorkloadIdentityError::UnknownProfile(profile.clone()))).into());
    }
    if cancellation.is_cancelled() {
      return Err(JobError::Cancelled.into());
    }

    let managed = spec.execution.managed().cloned();
    self.validate_change_set_support(managed.as_ref())?;
    let external_executables = if let Some(intent) = managed.as_ref() {
      let ExecutableRuntime::Current(runtime) = &spec.runtime else {
        return Err(JobError::FactoryPreflight(FactoryPreflightError::BackendCapability).into());
      };
      let granted_executables = FactoryAdmission {
        intent,
        runtime,
        outputs: &spec.outputs,
        transfers: &request.protected_inputs,
        local: self.factory_permissions.as_ref(),
        backend_capabilities: &selected.factory_enforcement,
        runner: &self.runner,
        external_executables: &self.external_executables,
      }
      .authorize()
      .map_err(JobError::FactoryPreflight)?;
      if let Some(control) = &intent.execution.tool_control {
        let owner = tool_owner.as_ref().ok_or(JobError::FactoryPreflight(
          FactoryPreflightError::ToolAuthorizationUnavailable,
        ))?;
        selected.backend = owner
          .prepare(FactoryToolExecutionScope {
            job_id: spec.job_id.clone(),
            attempt: spec.attempt,
            backend: selected.backend.clone(),
            target: spec.runtime.execution_target()?,
            control: control.clone(),
            permissions: intent.permissions.clone(),
            deadline: managed_deadline.expect("controlled Job retains its signed deadline"),
            cancellation: cancellation.clone(),
          })
          .map_err(JobError::FactoryPreflight)?;
      }
      // A signed logical allowlist cannot resolve a credential from repository
      // contents. Refuse credentialed work until its private local installation
      // is composed; staging and Source I/O must not run first.
      self.resolve_factory_credentials(intent)?;
      if self.protected_input_stager.is_none() {
        return Err(JobError::ProtectedInputs(ProtectedInputError::Policy).into());
      }
      granted_executables
    } else {
      if !request.protected_inputs.is_empty() {
        return Err(JobError::FactoryPreflight(FactoryPreflightError::ProtectedInputTransfer).into());
      }
      self.external_executables.clone()
    };

    let execution_id = execution_id(&spec.job_id, spec.attempt);
    let job_root = self.work_root.join(&execution_id);
    create_private_directory(&job_root)?;
    let mut staged = match (&managed, &self.protected_input_stager) {
      (Some(_), Some(stager)) => Some(
        tokio::time::timeout_at(
          managed_deadline.expect("managed execution retains its signed deadline"),
          stager.stage(&request.protected_inputs, &job_root, &cancellation),
        )
        .await
        .map_err(|_| JobFailure::with_workspace(JobError::TimedOut, job_root.clone()))?
        .map_err(JobError::ProtectedInputs)
        .map_err(|error| JobFailure::with_workspace(error, job_root.clone()))?,
      ),
      (None, _) => None,
      (Some(_), None) => unreachable!("managed execution checked protected-input policy before workspace creation"),
    };
    let mut capture_failure = None;
    let result = async {
      let private_variables = match (&managed, &staged) {
        (Some(intent), Some(staged)) => self.authorize_factory_credentials(intent, staged)?,
        _ => None,
      };
      let workspace = job_root.join(if managed.is_some() { "source" } else { "workspace" });
      create_private_directory(&workspace)?;
      let (scratch, output) = if managed.is_some() {
        let scratch = job_root.join("scratch");
        let output = job_root.join("output");
        create_private_directory(&scratch)?;
        create_private_directory(&output)?;
        (Some(scratch), Some(output))
      } else {
        (None, None)
      };
      let runtime_deadline = Instant::now() + Duration::from_secs(spec.runtime.timeout_seconds());
      let deadline = managed_deadline.map_or(runtime_deadline, |deadline| deadline.min(runtime_deadline));
      info!(job_id = %spec.job_id, attempt = spec.attempt, runtime = ?spec.runtime.label(), "starting job");

      let source = if let Some(requirement) = &spec.source {
        Some(
          self
            .source
            .materialize(
              requirement,
              SourceMaterializationRequest {
                request_id: execution_id.clone(),
                destination: workspace.clone(),
                revision: requirement.revision.clone(),
                reference: requirement.reference.clone(),
                parameters: requirement.parameters.clone(),
                credential_files: request.source_credentials,
                max_workspace_bytes: spec.runtime.writable_disk_bytes(),
              },
              remaining(deadline)?,
              self.cancellation_grace,
              cancellation.clone(),
            )
            .await
            .map_err(|error| JobError::Source(Box::new(error)))?,
        )
      } else {
        None
      };

      if let Some(source) = &source {
        let materialization_cancellation = cancellation.child_token();
        deadline_operation(
          deadline,
          self.cancellation_grace,
          &materialization_cancellation,
          self.materialize_change_set(
            managed.as_ref(),
            staged.as_ref(),
            &source.revision,
            &workspace,
            scratch.as_deref(),
            &materialization_cancellation,
          ),
        )
        .await?;
      }

      if let Some(materialization) = managed
        .as_ref()
        .and_then(|intent| intent.factory.as_ref())
        .and_then(|factory| factory.change_set_materialization.as_ref())
      {
        staged
          .as_mut()
          .ok_or(JobError::ProtectedInputs(ProtectedInputError::Manifest))?
          .prepare_runner_projection(materialization)
          .map_err(JobError::ProtectedInputs)?;
      }

      if cancellation.is_cancelled() {
        return Err(JobError::Cancelled);
      }
      let data_dir = scratch.as_ref().unwrap_or(&workspace).join(".octacity");
      create_private_directory(&data_dir)?;
      let scoped_writes = managed
        .as_ref()
        .filter(|intent| {
          intent
            .permissions
            .mounts
            .iter()
            .any(|mount| mount.root == FACTORY_SOURCE_ROOT && mount.mode == FactoryMountModeV3::ReadWrite)
        })
        .and_then(|intent| intent.factory.as_ref())
        .and_then(|factory| factory.source_scope.as_ref())
        .map(|scope| {
          let mut paths: Vec<String> = Vec::new();
          for entry in &scope.selections {
            if !paths.iter().any(|parent| {
              entry.path == *parent
                || entry
                  .path
                  .strip_prefix(parent)
                  .is_some_and(|tail| tail.starts_with('/'))
            }) {
              paths.push(entry.path.clone());
            }
          }
          paths
        });
      let source_writable_paths = match managed
        .as_ref()
        .and_then(|intent| intent.factory.as_ref())
        .and_then(|factory| factory.source_write_paths.as_ref())
        .or(scoped_writes.as_ref())
      {
        Some(paths) => prepare_source_write_paths(&workspace, paths, scoped_writes.is_some())?,
        None => Vec::new(),
      };
      let source_view = managed
        .as_ref()
        .and_then(|intent| intent.factory.as_ref())
        .and_then(|factory| factory.source_scope.as_ref())
        .map(|scope| {
          source_view::prepare(
            &workspace,
            &job_root.join("source-view"),
            scope,
            spec.runtime.writable_disk_bytes().min(spec.runtime.memory_bytes()),
            deadline,
            &cancellation,
          )
        })
        .transpose()?;
      let private_file = match (&managed, &scratch) {
        (Some(intent), Some(scratch)) => {
          self
            .prepare_factory_credential_file(intent, scratch, deadline, &cancellation)
            .await?
        }
        _ => None,
      };
      let identity = match spec.runtime.workload_identity_profile() {
        Some(profile) => Some(
          self
            .provision_identity(profile, &job_root, deadline, &cancellation)
            .await?,
        ),
        None => None,
      };
      let cache = match (&spec.cache, request.cache_grant) {
        (Some(policy), Some(grant)) => {
          let preparation = self
            .cache
            .as_ref()
            .ok_or_else(|| JobError::Invalid("cache support is not configured".to_owned()))?
            .prepare(
              policy,
              grant,
              spec.runtime.cache_identity(selected.cache_identity.as_ref())?,
              spec.runtime.network(),
              &job_root,
              CacheSessionContext {
                now: unix_now()?,
                remaining_job: remaining(deadline)?,
                cancellation: cancellation.clone(),
              },
            )
            .await
            .map_err(|error| JobError::CacheSession(Box::new(error)));
          match preparation {
            Ok(cache) => Some(cache),
            Err(error) => return finish_identity(Err(error), identity).await,
          }
        }
        (None, None) => None,
        _ => {
          return finish_identity(
            Err(JobError::Invalid(
              "signed cache policy and fenced cache grant must be present together".to_owned(),
            )),
            identity,
          )
          .await;
        }
      };
      let root = spec.runtime.execution_target()?;
      let (runner_spec, factory) = match (&managed, &staged, &scratch, &output) {
        (Some(intent), Some(staged), Some(scratch), Some(output)) => {
          let protected_inputs = staged
            .revalidate_for_runner()
            .map_err(JobError::ProtectedInputs)?
            .to_owned();
          let process_limit = intent
            .permissions
            .max_descendants
            .saturating_add(1)
            .min(intent.permissions.resources.process_count);
          (
            managed_runner_spec(intent)?,
            Some(FactoryExecutionLayout {
              workspace_anchor: intent.execution.workspace_root.is_some(),
              disk_accounting: octacity_execution::ExecutionDiskAccounting::WholeJob,
              tool_channel: None,
              protected_inputs,
              source: workspace.clone(),
              source_view,
              source_visible: intent
                .permissions
                .mounts
                .iter()
                .any(|mount| mount.root == FACTORY_SOURCE_ROOT),
              source_read_only: intent
                .factory
                .as_ref()
                .is_some_and(|factory| factory.source_scope.is_some())
                || !source_writable_paths.is_empty()
                || !intent
                  .permissions
                  .mounts
                  .iter()
                  .any(|mount| mount.root == FACTORY_SOURCE_ROOT && mount.mode == FactoryMountModeV3::ReadWrite),
              source_writable_paths,
              scratch: scratch.clone(),
              output: output.clone(),
              process_limit,
            }),
          )
        }
        (None, None, None, None) => (
          spec
            .execution
            .ordinary()
            .expect("ordinary execution has an ordinary runner specification")
            .clone(),
          None,
        ),
        _ => return Err(JobError::Invalid("managed execution layout is incomplete".to_owned())),
      };
      let variable_values = private_variables.as_ref().map(|variables| variables.sensitive_values());
      let sensitive_values = octacity_runner::RunnerSensitiveValues::new(
        identity
          .iter()
          .map(|lease| lease.sensitive_value())
          .chain(cache.iter().filter_map(|session| session.sensitive_value()))
          .chain(variable_values.iter().flat_map(|values| values.values())),
      );
      let operation = async {
        supervise_with_private_variables(
          &self.runner,
          selected.backend.as_ref(),
          RunnerJobRequest {
            request_id: execution_id.clone(),
            octa: spec.octa.clone(),
            execution: StartExecution {
              execution_id,
              workspace_root: self.work_root.clone(),
              workspace: workspace.clone(),
              data_dir,
              workload_identity: identity.as_ref().map(|lease| lease.path().to_owned()),
              cache: cache.as_ref().map(|session| session.execution().clone()),
              factory,
              cpu_millis: spec.runtime.cpu_millis(),
              memory_bytes: spec.runtime.memory_bytes(),
              writable_disk_bytes: spec.runtime.writable_disk_bytes(),
              max_duration: remaining(deadline)?,
              root,
              network,
            },
            spec: runner_spec,
            cache: cache.as_ref().map(|session| session.runner().clone()),
            redactions: RunnerRedactions::new(
              identity
                .iter()
                .map(|lease| lease.sensitive_value())
                .chain(cache.iter().filter_map(|session| session.sensitive_value())),
            )
            .with_private_files(private_file.iter().cloned())
            .map_err(map_runner_error)?,
            cancellation_grace: self.cancellation_grace,
            external_executables,
          },
          cancellation.clone(),
          events,
          &self.runner_supervision,
          private_variables,
        )
        .await
        .map_err(map_runner_error)
      }
      .await;
      let operation = match &private_file {
        Some(file) => file.persist_updates().map_err(map_runner_error).and(operation),
        None => operation,
      };
      let operation = finish_identity(operation, identity).await;
      let runner = finish_cache_session(operation, cache).await?;

      let publication_workspace = if managed.as_ref().is_some_and(|intent| {
        source.is_none() || intent.execution.workspace_root.as_deref() == Some(FACTORY_WORKSPACE_ROOT)
      }) {
        output
      } else {
        None
      };
      let change_set = if let Some(source) = &source {
        let capture_cancellation = cancellation.child_token();
        let capture = async {
          if runner.status != RunStatus::Succeeded {
            return Ok(None);
          }
          let style = managed
            .as_ref()
            .and_then(|intent| intent.factory.as_ref())
            .and_then(|factory| factory.change_set_capture.as_ref())
            .and_then(|capture| capture.commit_style);
          let subject = if style == Some(ChangeSetCommitStyleV3::ConventionalV2)
            && let Some(output) = publication_workspace.as_deref()
          {
            let maximum = spec.outputs.single_output_bytes.min(spec.outputs.report_bytes);
            output_sensitive_values(&sensitive_values, private_file.as_ref())
              .ok()
              .and_then(|sensitive| commit_subject::read(output, &runner.results, maximum, &sensitive))
          } else {
            None
          };
          self
            .capture_change_set(
              managed.as_ref(),
              &source.revision,
              subject,
              &workspace,
              &job_root,
              &capture_cancellation,
            )
            .await
        };
        let captured = deadline_operation(deadline, self.cancellation_grace, &capture_cancellation, capture).await;
        match captured {
          Ok(captured) => captured,
          Err(error @ JobError::ChangeSetCapture(_)) => {
            capture_failure = Some(error);
            None
          }
          Err(error) => return Err(error),
        }
      } else {
        None
      };

      info!(job_id = %spec.job_id, attempt = spec.attempt, status = ?runner.status, "finished job");
      Ok((
        source,
        runner,
        workspace,
        change_set,
        publication_workspace,
        private_file,
        sensitive_values,
      ))
    }
    .await;
    let result = finish_protected_inputs(result, staged);
    match result {
      Ok((source, runner, workspace, change_set, publication_workspace, private_credential, sensitive_values)) => {
        let completion = JobCompletion {
          source,
          runner,
          output_limits: spec.outputs,
          workspace,
          publication_workspace,
          job_root: Some(job_root),
          execution: selected.evidence,
          change_set,
          private_credential,
          sensitive_values,
        };
        if let Some(error) = capture_failure {
          Err(JobFailure {
            error,
            job_root: None,
            post_run_completion: Some(Box::new(completion)),
          })
        } else {
          Ok(completion)
        }
      }
      Err(operation) => Err(JobFailure::with_workspace(operation, job_root)),
    }
  }

  /// Removes backend-owned resources and abandoned job directories left by a
  /// previous agent process. Call this once before accepting leases.
  pub async fn cleanup_orphans(&self) -> Result<(), JobError> {
    let mut failures = Vec::new();
    for (kind, backend) in &self.backends {
      if let Err(error) = backend.cleanup_orphans().await {
        warn!(backend = ?kind, error = %error, "failed to clean up backend orphans");
        failures.push(format!("{kind:?} backend: {error}"));
      }
    }
    for (provider, route) in &self.execution_backends {
      if let Err(error) = route.backend.cleanup_orphans().await {
        warn!(provider = %provider, error = %error, "failed to clean up execution-provider orphans");
        failures.push(format!("{provider} provider: {error}"));
      }
    }

    let entries =
      fs::read_dir(&self.work_root).map_err(|error| filesystem("read work root", &self.work_root, error))?;
    for entry in entries {
      let entry = entry.map_err(|error| filesystem("read work-root entry", &self.work_root, error))?;
      let name = entry.file_name();
      let Some(name) = name.to_str() else {
        warn!(path = %entry.path().display(), "leaving an unrecognized work-root entry untouched");
        continue;
      };
      if !is_execution_directory(name)
        || !entry
          .file_type()
          .map_err(|error| filesystem("inspect work-root entry", &entry.path(), error))?
          .is_dir()
      {
        warn!(path = %entry.path().display(), "leaving an unrecognized work-root entry untouched");
        continue;
      }
      if let Err(error) = fs::remove_dir_all(entry.path()) {
        failures.push(format!("workspace '{}': {error}", entry.path().display()));
      }
    }

    if failures.is_empty() {
      Ok(())
    } else {
      Err(JobError::OrphanCleanup(failures.join("; ")))
    }
  }

  /// Narrows a signed request through the operator-owned network policy.
  fn authorize_network(&self, requested: &NetworkPolicy) -> Result<NetworkAccess, JobError> {
    match requested {
      NetworkPolicy::Disabled => Ok(NetworkAccess::Disabled),
      NetworkPolicy::Unrestricted if self.allow_unrestricted_network => Ok(NetworkAccess::Unrestricted),
      NetworkPolicy::Unrestricted => Err(JobError::NetworkPolicy("unrestricted access is disabled".to_owned())),
      NetworkPolicy::Restricted { allowed_hosts } => {
        if let Some(host) = allowed_hosts
          .iter()
          .find(|host| !self.allowed_network_hosts.contains(host.as_str()))
        {
          return Err(JobError::NetworkPolicy(format!(
            "host '{host}' is absent from the local allowlist"
          )));
        }
        Ok(NetworkAccess::Restricted {
          allowed_hosts: allowed_hosts.clone(),
        })
      }
    }
  }

  fn select_backend(&self, runtime: &ExecutableRuntime) -> Result<SelectedBackend, JobError> {
    match runtime {
      ExecutableRuntime::Legacy(runtime) => {
        let backend = self
          .backends
          .get(&runtime.mode())
          .cloned()
          .ok_or(JobError::RuntimeUnavailable(runtime.mode()))?;
        Ok(SelectedBackend {
          backend,
          evidence: None,
          cache_identity: None,
          factory_enforcement: BTreeSet::new(),
        })
      }
      ExecutableRuntime::Current(runtime) => {
        let route = self
          .execution_backends
          .values()
          .find(|route| route.capability.satisfies(&runtime.target))
          .ok_or(JobError::ExecutionModeUnavailable(runtime.target.mode))?;
        let evidence = ExecutionEvidenceV2 {
          provider: route.capability.provider.clone(),
          target: runtime.target.clone(),
        };
        Ok(SelectedBackend {
          backend: route.backend.clone(),
          cache_identity: Some(ExecutionCacheIdentityV2 {
            execution: evidence.clone(),
            environment: route.environment.clone(),
          }),
          evidence: Some(evidence),
          factory_enforcement: route.factory_enforcement.clone(),
        })
      }
    }
  }

  fn validate_change_set_support(
    &self,
    managed: Option<&factory_preflight::ManagedFactoryExecution>,
  ) -> Result<(), JobFailure> {
    let factory = managed.and_then(|intent| intent.factory.as_ref());
    if factory.is_some_and(|factory| factory.change_set_capture.is_some()) && self.change_set_capturer.is_none() {
      return Err(JobError::FactoryPreflight(FactoryPreflightError::ChangeSetCaptureUnavailable).into());
    }
    if factory.is_some_and(|factory| factory.change_set_materialization.is_some())
      && self.change_set_materializer.is_none()
    {
      return Err(JobError::FactoryPreflight(FactoryPreflightError::ChangeSetMaterializationUnavailable).into());
    }
    Ok(())
  }

  // Provisioning can race cancellation and return a live lease. Always revoke
  // that lease before reporting a timeout; dropping it is not revocation.
  async fn provision_identity(
    &self,
    profile: &str,
    job_root: &Path,
    deadline: Instant,
    cancellation: &CancellationToken,
  ) -> Result<WorkloadIdentityLease, JobError> {
    remaining(deadline)?;
    let cancellation = cancellation.child_token();
    let operation = self.identity.provision(profile, job_root, &cancellation);
    tokio::pin!(operation);
    tokio::select! {
      biased;
      _ = tokio::time::sleep_until(deadline) => {
        cancellation.cancel();
        let identity = tokio::time::timeout(self.cancellation_grace, operation).await
          .ok().and_then(Result::ok);
        finish_identity(Err(JobError::TimedOut), identity).await
      }
      result = &mut operation => {
        let identity = result.map_err(|error| JobError::WorkloadIdentity(Box::new(error)))?;
        match remaining(deadline) {
          Ok(_) => Ok(identity),
          Err(error) => finish_identity(Err(error), Some(identity)).await,
        }
      }
    }
  }

  async fn materialize_change_set(
    &self,
    managed: Option<&factory_preflight::ManagedFactoryExecution>,
    staged: Option<&StagedProtectedInputs>,
    source_revision: &str,
    workspace: &Path,
    scratch: Option<&Path>,
    cancellation: &CancellationToken,
  ) -> Result<(), JobError> {
    let Some(materialization) = managed
      .and_then(|intent| intent.factory.as_ref())
      .and_then(|factory| factory.change_set_materialization.as_ref())
    else {
      return Ok(());
    };
    let staged =
      staged.ok_or_else(|| JobError::Invalid("ChangeSet materialization requires protected inputs".to_owned()))?;
    let request = MaterializationRequest {
      workspace: workspace.to_owned(),
      keep_base_head: materialization.keep_base_head,
      bundle: staged
        .path_for_input(&materialization.bundle_input)
        .map_err(JobError::ProtectedInputs)?,
      manifest: staged
        .path_for_input(&materialization.manifest_input)
        .map_err(JobError::ProtectedInputs)?,
      expected_base_revision: source_revision.to_owned(),
      expected_candidate_revision: materialization.candidate_revision.clone(),
      scratch: scratch
        .ok_or_else(|| JobError::Invalid("ChangeSet materialization requires scratch".to_owned()))?
        .to_owned(),
    };
    self
      .change_set_materializer
      .as_ref()
      .ok_or_else(|| JobError::Invalid("ChangeSet materialization is not configured".to_owned()))?
      .materialize(request, cancellation.clone())
      .await
      .map_err(JobError::ChangeSetMaterialization)?;
    Ok(())
  }

  async fn capture_change_set(
    &self,
    managed: Option<&factory_preflight::ManagedFactoryExecution>,
    source_revision: &str,
    commit_subject: Option<CommitSubject>,
    workspace: &Path,
    job_root: &Path,
    cancellation: &CancellationToken,
  ) -> Result<Option<CapturedChangeSet>, JobError> {
    let Some(managed) = managed else {
      return Ok(None);
    };
    let Some((factory, capture)) = managed
      .factory
      .as_ref()
      .and_then(|factory| factory.change_set_capture.as_ref().map(|capture| (factory, capture)))
    else {
      return Ok(None);
    };
    let destination = job_root.join("change-set");
    create_private_directory(&destination)?;
    let request = CaptureRequest {
      workspace: workspace.to_owned(),
      destination,
      base_revision: factory
        .change_set_materialization
        .as_ref()
        .filter(|value| !value.keep_base_head)
        .map_or_else(|| source_revision.to_owned(), |value| value.candidate_revision.clone()),
      bundle_base_revision: source_revision.to_owned(),
      node_attempt_id: factory.node_attempt_id.clone(),
      instruction: capture.clone(),
      commit_subject,

      observation: capture
        .observation
        .as_ref()
        .map(|_| octacity_changeset::CaptureObservationContext {
          input_digest: factory.input_digest.clone(),
          fresh_until_unix_ms: managed.execution_deadline_unix_ms,
        }),
    };
    self
      .change_set_capturer
      .as_ref()
      .ok_or_else(|| JobError::Invalid("signed ChangeSet capture requires a configured trusted capturer".to_owned()))?
      .capture(request, cancellation.clone())
      .await
      .map(Some)
      .map_err(JobError::ChangeSetCapture)
  }
}

fn managed_output_prefix() -> &'static Path {
  Path::new(FACTORY_OUTPUT_ROOT)
    .strip_prefix(FACTORY_WORKSPACE_ROOT)
    .expect("fixed protocol Output is below its workspace anchor")
}

fn output_sensitive_values(
  sensitive_values: &RunnerSensitiveValues,
  private_credential: Option<&octacity_runner::RunnerPrivateCredentialGuard>,
) -> Result<RunnerSensitiveValues, JobError> {
  let current = private_credential
    .map(|guard| guard.snapshot())
    .transpose()
    .map_err(map_runner_error)?;
  Ok(RunnerSensitiveValues::new(
    sensitive_values
      .values()
      .chain(current.iter().flat_map(|values| values.values())),
  ))
}

fn managed_runner_spec(intent: &factory_preflight::ManagedFactoryExecution) -> Result<ExecutionSpec, JobError> {
  let octafile = intent
    .protected_inputs
    .inputs
    .iter()
    .find(|input| input.artifact_id == intent.execution.octafile_input)
    .ok_or_else(|| JobError::FactoryPreflight(FactoryPreflightError::ProtectedInputMount))?;
  Ok(ExecutionSpec {
    octafile: Some(octafile.destination.clone()),
    commands: intent.execution.tasks.clone(),
    variables: BTreeMap::new(),
    arguments: Vec::new(),
    concurrency: None,
    parallel: false,
    failfast: true,
    // The signed managed execution selects at most one stage-scoped logical
    // profile; the permission allowlist alone never selects a secret.
    secrets_profile: None,
  })
}

/// Makes removal of immutable protected state authoritative without hiding an
/// earlier lifecycle failure.
fn finish_protected_inputs<T>(
  operation: Result<T, JobError>,
  staged: Option<StagedProtectedInputs>,
) -> Result<T, JobError> {
  let cleanup = staged.map_or(Ok(()), StagedProtectedInputs::cleanup);
  match (operation, cleanup) {
    (Ok(value), Ok(())) => Ok(value),
    (Err(operation), Ok(())) => Err(operation),
    (Ok(_), Err(cleanup)) => Err(JobError::ProtectedInputs(cleanup)),
    (Err(operation), Err(cleanup)) => Err(JobError::OperationAndProtectedInputCleanup {
      operation: Box::new(operation),
      cleanup,
    }),
  }
}

/// Makes cache-token removal authoritative without hiding execution failure.
async fn finish_cache_session<T>(
  operation: Result<T, JobError>,
  cache: Option<PreparedCacheSession>,
) -> Result<T, JobError> {
  let revocation = match cache {
    Some(cache) => cache.revoke().await,
    None => Ok(()),
  };
  match (operation, revocation) {
    (Ok(value), Ok(())) => Ok(value),
    (Err(operation), Ok(())) => Err(operation),
    (Ok(_), Err(revocation)) => Err(JobError::CacheSession(Box::new(revocation))),
    (Err(operation), Err(revocation)) => Err(JobError::OperationAndCacheRevocation {
      operation: Box::new(operation),
      revocation: Box::new(revocation),
    }),
  }
}

fn unix_now() -> Result<u64, JobError> {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .map(|duration| duration.as_secs())
    .map_err(|_| JobError::Invalid("system clock is before the Unix epoch".to_owned()))
}

/// Makes identity revocation authoritative without hiding an execution error.
async fn finish_identity<T>(
  operation: Result<T, JobError>,
  identity: Option<WorkloadIdentityLease>,
) -> Result<T, JobError> {
  let revocation = match identity {
    Some(identity) => identity.revoke().await,
    None => Ok(()),
  };
  match (operation, revocation) {
    (Ok(value), Ok(())) => Ok(value),
    (Err(operation), Ok(())) => Err(operation),
    (Ok(_), Err(revocation)) => Err(JobError::WorkloadIdentity(Box::new(revocation))),
    (Err(operation), Err(revocation)) => Err(JobError::OperationAndIdentityRevocation {
      operation: Box::new(operation),
      revocation: Box::new(revocation),
    }),
  }
}

/// Cancels at the execution ceiling, then lets the installed adapter clean up
/// within the configured grace period. A late success cannot escape the ceiling.
async fn deadline_operation<T>(
  deadline: Instant,
  grace: Duration,
  cancellation: &CancellationToken,
  operation: impl std::future::Future<Output = Result<T, JobError>>,
) -> Result<T, JobError> {
  remaining(deadline)?;
  tokio::pin!(operation);
  tokio::select! {
    biased;
    _ = tokio::time::sleep_until(deadline) => {
      cancellation.cancel();
      let _ = tokio::time::timeout(grace, operation).await;
      Err(JobError::TimedOut)
    }
    result = &mut operation => {
      remaining(deadline)?;
      result
    }
  }
}

fn remaining(deadline: Instant) -> Result<Duration, JobError> {
  deadline
    .checked_duration_since(Instant::now())
    .ok_or(JobError::TimedOut)
}

fn execution_id(job_id: &str, attempt: u32) -> String {
  let mut digest = Sha256::new();
  digest.update(job_id.as_bytes());
  digest.update([0]);
  digest.update(attempt.to_be_bytes());
  format!("job-{}", hex::encode(digest.finalize()))
}

fn is_execution_directory(name: &str) -> bool {
  name.len() == 68
    && name.starts_with("job-")
    && name[4..]
      .bytes()
      .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn create_private_directory(path: &Path) -> Result<(), JobError> {
  octacity_private_fs::create_private_directory(path).map_err(|source| filesystem("create directory", path, source))
}

fn filesystem(action: &'static str, path: &Path, source: std::io::Error) -> JobError {
  JobError::Filesystem {
    action,
    path: path.to_owned(),
    source,
  }
}

fn map_runner_error(error: RunnerSupervisionError) -> JobError {
  match error {
    RunnerSupervisionError::Execution(ExecutionError::Cancelled) => JobError::Cancelled,
    RunnerSupervisionError::Execution(ExecutionError::TimedOut { .. }) => JobError::TimedOut,
    RunnerSupervisionError::StartupTimeout => JobError::TimedOut,
    error => JobError::Runner(Box::new(error)),
  }
}

#[cfg(test)]
mod tests;

// Explicit signed roots narrow the runner's source projection before execution.
// Historical capture roots remain directories. A selected view may name a final
// regular file; links/reparse points never become writable mount destinations.
fn prepare_source_write_paths(source: &Path, prefixes: &[String], allow_files: bool) -> Result<Vec<PathBuf>, JobError> {
  prefixes
    .iter()
    .map(|prefix| {
      let mut path = source.to_owned();
      let count = Path::new(prefix).components().count();
      for (index, component) in Path::new(prefix).components().enumerate() {
        if !matches!(component, std::path::Component::Normal(_)) {
          return Err(JobError::Invalid("invalid source write prefix".to_owned()));
        }
        path.push(component);
        match fs::symlink_metadata(&path) {
          Ok(metadata)
            if (metadata.is_dir() || allow_files && index + 1 == count && metadata.is_file())
              && !metadata.file_type().is_symlink() =>
          {
            #[cfg(windows)]
            if octacity_private_fs::is_reparse_point(&path)
              .map_err(|source| filesystem("inspect source write path", &path, source))?
            {
              return Err(JobError::Invalid(
                "source write prefix contains a reparse point".to_owned(),
              ));
            }
          }
          Ok(_) => {
            return Err(JobError::Invalid(
              "source write prefix requires directories and an explicitly selected final file".to_owned(),
            ));
          }
          Err(error) if error.kind() == std::io::ErrorKind::NotFound => create_private_directory(&path)?,
          Err(error) => {
            return Err(filesystem("inspect source write path", &path, error));
          }
        }
      }
      Ok(path)
    })
    .collect()
}
