use std::{future::Future, pin::Pin, process::Stdio, time::Duration};

use octacity_observability::{ErrorClass, Outcome};
use processkit::ProcessGroup;
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tokio::{
  io::{AsyncBufRead, AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
  process::{Child, Command},
  time::{Instant, sleep_until, timeout_at},
};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};

use crate::registry::{MAX_EXECUTABLE_BYTES, VerifiedExecutable, validate_regular_file};

const MAX_STDERR_BYTES: usize = 64 * 1024;

/// Stable classification for host-side failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostFailureClass {
  /// Caller input is invalid.
  InvalidRequest,
  /// The verified adapter did not advertise the operation.
  Unsupported,
  /// Installation or digest state requires operator intervention.
  Permanent,
  /// A crash, timeout, spawn, or I/O failure may succeed on bounded retry.
  Transient,
  /// The caller cancelled the operation.
  Cancelled,
  /// The adapter violated framing, correlation, or outcome semantics.
  ProtocolFault,
}

/// Failure to execute one verified adapter operation safely.
#[derive(Debug, Error)]
pub enum HostError {
  /// Request validation failed before the adapter was started.
  #[error("invalid adapter request: {message}")]
  InvalidRequest {
    /// Secret-free validation diagnostic.
    message: String,
  },
  /// The selected adapter does not advertise the requested operation.
  #[error("adapter '{adapter}' does not support '{operation}'")]
  Unsupported {
    /// Logical adapter identity.
    adapter: String,
    /// Stable operation name.
    operation: &'static str,
  },
  /// The executable no longer matches its verified registry entry.
  #[error("adapter '{adapter}' changed after registry verification")]
  ExecutableChanged {
    /// Logical adapter identity.
    adapter: String,
  },
  /// The verified adapter could not be started.
  #[error("failed to start adapter '{adapter}': {source}")]
  Spawn {
    /// Logical adapter identity.
    adapter: String,
    /// Underlying process error.
    source: std::io::Error,
  },
  /// The host can prove it failed before sending a complete request frame.
  #[error(transparent)]
  BeforeDispatch(Box<HostError>),
  /// The caller could not authorize the frame handoff.
  #[error("adapter dispatch authorization failed")]
  DispatchAuthorization(#[source] Box<dyn std::error::Error + Send + Sync>),
  /// A bounded process pipe failed.
  #[error("adapter '{adapter}' process I/O failed: {source}")]
  Io {
    /// Logical adapter identity.
    adapter: String,
    /// Underlying pipe error.
    source: std::io::Error,
  },
  /// The adapter violated framing, correlation, or outcome semantics.
  #[error("adapter '{adapter}' violated its protocol: {message}")]
  ProtocolFault {
    /// Logical adapter identity.
    adapter: String,
    /// Secret-free protocol diagnostic.
    message: String,
  },
  /// The adapter exited unsuccessfully without a valid terminal response.
  #[error("adapter '{adapter}' crashed")]
  Crashed {
    /// Logical adapter identity.
    adapter: String,
  },
  /// The complete operation exceeded its absolute timeout.
  #[error("adapter '{adapter}' timed out")]
  TimedOut {
    /// Logical adapter identity.
    adapter: String,
  },
  /// The caller cancelled the operation.
  #[error("adapter '{adapter}' was cancelled")]
  Cancelled {
    /// Logical adapter identity.
    adapter: String,
  },
}

impl HostError {
  fn before_dispatch(self) -> Self {
    match self {
      Self::Spawn { .. } | Self::Io { .. } | Self::TimedOut { .. } | Self::Cancelled { .. } => {
        Self::BeforeDispatch(Box::new(self))
      }
      other => other,
    }
  }

  fn without_dispatch_context(self) -> Self {
    match self {
      Self::BeforeDispatch(error) => *error,
      other => other,
    }
  }

  /// Maps host mechanics onto the retry vocabulary shared by adapter protocols.
  #[must_use]
  pub const fn class(&self) -> HostFailureClass {
    match self {
      Self::InvalidRequest { .. } => HostFailureClass::InvalidRequest,
      Self::Unsupported { .. } => HostFailureClass::Unsupported,
      Self::ExecutableChanged { .. } => HostFailureClass::Permanent,
      Self::Spawn { .. } | Self::Io { .. } | Self::Crashed { .. } | Self::TimedOut { .. } => {
        HostFailureClass::Transient
      }
      Self::Cancelled { .. } => HostFailureClass::Cancelled,
      Self::ProtocolFault { .. } => HostFailureClass::ProtocolFault,
      Self::DispatchAuthorization(_) => HostFailureClass::Transient,
      Self::BeforeDispatch(error) => error.class(),
    }
  }
}

/// Maps host mechanics onto the shared secret-free telemetry vocabulary.
#[must_use]
pub const fn classify_host_telemetry(error: &HostError) -> (Outcome, Option<ErrorClass>) {
  match error {
    HostError::BeforeDispatch(error) => classify_host_telemetry(error),
    HostError::InvalidRequest { .. } | HostError::Unsupported { .. } => (Outcome::Rejected, Some(ErrorClass::Invalid)),
    HostError::ExecutableChanged { .. } => (Outcome::Failure, Some(ErrorClass::Internal)),
    HostError::TimedOut { .. } => (Outcome::Failure, Some(ErrorClass::Timeout)),
    HostError::Cancelled { .. } => (Outcome::Cancelled, Some(ErrorClass::Cancelled)),
    HostError::ProtocolFault { .. } => (Outcome::Failure, Some(ErrorClass::Protocol)),
    HostError::Spawn { .. }
    | HostError::Io { .. }
    | HostError::Crashed { .. }
    | HostError::DispatchAuthorization(_) => (Outcome::Failure, Some(ErrorClass::Unavailable)),
  }
}

/// Bounded local handoff of the first frame to an adapter process.
pub type ProcessFrameDispatch<'a> = Pin<Box<dyn Future<Output = Result<(), HostError>> + Send + 'a>>;

/// Caller-owned authority that can serialize a frame handoff with revocation.
pub trait ProcessDispatchGate: Send + Sync {
  /// Runs the local pipe write under the caller's authority. Responses and cleanup run outside it.
  fn dispatch<'a>(&'a self, write: ProcessFrameDispatch<'a>) -> ProcessFrameDispatch<'a>;
}

/// Fully encoded protocol frames and immutable executable identity for one operation.
pub struct ProcessRequest<'a> {
  executable: &'a VerifiedExecutable,
  request_id: &'a str,
  request_frame: Vec<u8>,
  cancellation_frame: Option<Vec<u8>>,
  max_message_bytes: usize,
  arguments: &'a [String],
  environment: Option<&'a std::collections::BTreeMap<String, String>>,
  dispatch_gate: Option<&'a dyn ProcessDispatchGate>,
}

impl<'a> ProcessRequest<'a> {
  /// Creates one process request from protocol-owned encoded frames.
  #[must_use]
  pub fn new(
    executable: &'a VerifiedExecutable,
    request_id: &'a str,
    request_frame: Vec<u8>,
    cancellation_frame: Option<Vec<u8>>,
    max_message_bytes: usize,
  ) -> Self {
    Self {
      executable,
      request_id,
      request_frame,
      cancellation_frame,
      max_message_bytes,
      arguments: &[],
      environment: None,
      dispatch_gate: None,
    }
  }
  /// Adds deployment-owned launch settings. Never populate these from an
  /// operation payload: callers retain executable/argument/environment authority.
  #[must_use]
  pub fn with_launch(
    mut self,
    arguments: &'a [String],
    environment: &'a std::collections::BTreeMap<String, String>,
  ) -> Self {
    self.arguments = arguments;
    self.environment = Some(environment);
    self
  }

  /// Adds authority for the first frame only.
  #[must_use]
  pub fn with_dispatch_gate(mut self, gate: Option<&'a dyn ProcessDispatchGate>) -> Self {
    self.dispatch_gate = gate;
    self
  }
}

/// A single deadline for preparation and adapter execution, with separate cleanup grace.
#[derive(Clone, Copy)]
pub struct OperationBudget {
  deadline: Instant,
  cancellation_grace: Duration,
  execution_cutoff: Option<Instant>,
}

impl OperationBudget {
  /// Starts the operation clock before any work that must count towards the deadline.
  pub fn new(operation_timeout: Duration, cancellation_grace: Duration) -> Result<Self, HostError> {
    if operation_timeout.is_zero() || cancellation_grace.is_zero() {
      return Err(HostError::InvalidRequest {
        message: "operation timeout and cancellation grace must be greater than zero".to_owned(),
      });
    }
    let deadline = Instant::now()
      .checked_add(operation_timeout)
      .filter(|deadline| deadline.checked_add(cancellation_grace).is_some())
      .ok_or_else(|| HostError::InvalidRequest {
        message: "operation timeout is too large".to_owned(),
      })?;
    Ok(Self {
      deadline,
      cancellation_grace,
      execution_cutoff: None,
    })
  }

  /// Stops the process group by an external authority deadline. Grace after
  /// that deadline is available only to reap the stopped process and drain its pipes.
  #[must_use]
  pub fn with_execution_cutoff(mut self, cutoff: Instant) -> Self {
    let cutoff = self.execution_cutoff.map_or(cutoff, |previous| previous.min(cutoff));
    self.deadline = self.deadline.min(cutoff);
    self.execution_cutoff = Some(cutoff);
    self
  }

  /// Checks cancellation and expiry before starting a unit of work.
  pub fn check(&self, adapter: &str, cancellation: &CancellationToken) -> Result<(), HostError> {
    if cancellation.is_cancelled() {
      return Err(HostError::Cancelled {
        adapter: adapter.to_owned(),
      });
    }
    if Instant::now() >= self.deadline {
      return Err(HostError::TimedOut {
        adapter: adapter.to_owned(),
      });
    }
    Ok(())
  }

  /// Caps a cleanup wait by the grace period and by the original deadline plus grace.
  #[must_use]
  pub fn cleanup_wait(&self) -> Duration {
    self.cleanup_deadline().saturating_duration_since(Instant::now())
  }

  fn cleanup_deadline(&self) -> Instant {
    self.deadline.min(Instant::now()) + self.cancellation_grace
  }

  async fn clean_cooperatively<T>(self, deadline: Instant, operation: impl Future<Output = T>) -> Option<T> {
    if let Some(cutoff) = self.execution_cutoff.filter(|cutoff| *cutoff <= deadline) {
      // Check the authority timer before polling a pipe write at the boundary.
      tokio::select! {
        biased;
        () = sleep_until(cutoff) => None,
        result = operation => Some(result),
      }
    } else {
      timeout_at(deadline, operation).await.ok()
    }
  }

  /// Runs one cancellation-safe operation within the shared deadline.
  pub async fn run<T>(
    &self,
    adapter: &str,
    cancellation: &CancellationToken,
    operation: impl Future<Output = Result<T, HostError>>,
  ) -> Result<T, HostError> {
    self.run_retaining(adapter, cancellation, operation, |_| false).await
  }

  /// A completed correlated acknowledgment remains evidence even if authority has just expired.
  async fn run_retaining<T>(
    &self,
    adapter: &str,
    cancellation: &CancellationToken,
    operation: impl Future<Output = Result<T, HostError>>,
    retain: impl FnOnce(&T) -> bool,
  ) -> Result<T, HostError> {
    self.check(adapter, cancellation)?;
    let result = tokio::select! {
      biased;
      () = cancellation.cancelled() => Err(HostError::Cancelled { adapter: adapter.to_owned() }),
      () = sleep_until(self.deadline) => Err(HostError::TimedOut { adapter: adapter.to_owned() }),
      result = operation => result,
    };
    match self.check(adapter, cancellation) {
      Ok(()) => result,
      Err(_) if result.as_ref().is_ok_and(retain) => result,
      Err(error) => Err(error),
    }
  }
}

/// Executes one environment-cleared process and validates its first response before bounded cleanup.
pub async fn execute_process<T, Decode>(
  request: ProcessRequest<'_>,
  operation_timeout: Duration,
  cancellation_grace: Duration,
  cancellation: CancellationToken,
  decode: Decode,
) -> Result<T, HostError>
where
  Decode: FnOnce(&[u8]) -> Result<T, String>,
{
  let budget = OperationBudget::new(operation_timeout, cancellation_grace)?;
  execute_process_with_budget(request, budget, cancellation, decode).await
}

/// Executes an adapter within a deadline already started by its host.
pub async fn execute_process_with_budget<T, Decode>(
  request: ProcessRequest<'_>,
  budget: OperationBudget,
  cancellation: CancellationToken,
  decode: Decode,
) -> Result<T, HostError>
where
  Decode: FnOnce(&[u8]) -> Result<T, String>,
{
  execute_process_with_response_recovery(request, budget, cancellation, decode, |_| None, |_| false)
    .await
    .map_err(HostError::without_dispatch_context)
}

/// Executes an adapter with optional recovery of interruption diagnostics and acknowledgments.
/// The interruption decoder may accept only a correlated diagnostic or acknowledgment.
/// A diagnostic requires a timeout and clean teardown. The retention predicate may
/// keep a validated acknowledgment despite cancellation or failed cleanup. This outcome
/// cannot authorize completion or another effect.
pub async fn execute_process_with_response_recovery<T, Decode, Diagnostic, Retain>(
  request: ProcessRequest<'_>,
  budget: OperationBudget,
  cancellation: CancellationToken,
  decode: Decode,
  diagnostic: Diagnostic,
  retain_acknowledgment: Retain,
) -> Result<T, HostError>
where
  Decode: FnOnce(&[u8]) -> Result<T, String>,
  Diagnostic: FnOnce(&[u8]) -> Option<T>,
  Retain: Fn(&T) -> bool,
{
  let adapter = request.executable.adapter_id().to_owned();
  if request.max_message_bytes == 0 {
    return Err(HostError::InvalidRequest {
      message: "message limit must be greater than zero".to_owned(),
    });
  }
  budget
    .run(&adapter, &cancellation, verify_current_executable(request.executable))
    .await
    .map_err(HostError::before_dispatch)?;
  let mut command = Command::new(request.executable.path());
  command
    .env_clear()
    .current_dir(
      request
        .executable
        .path()
        .parent()
        .ok_or_else(|| HostError::ExecutableChanged {
          adapter: adapter.clone(),
        })?,
    )
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
  command.args(request.arguments);
  if let Some(environment) = request.environment {
    command.envs(environment);
  }
  let spawn_error = |source| {
    HostError::Spawn {
      adapter: adapter.clone(),
      source: std::io::Error::other(source),
    }
    .before_dispatch()
  };
  let process_group = ProcessGroup::new().map_err(spawn_error)?;
  budget
    .check(&adapter, &cancellation)
    .map_err(HostError::before_dispatch)?;
  let child = process_group.spawn(command).map_err(spawn_error)?;
  let mut child = ChildGuard::new(child, process_group);

  if let Err(error) = budget
    .run(&adapter, &cancellation, verify_current_executable(request.executable))
    .await
  {
    child.force_kill_and_wait(budget.cleanup_deadline()).await;
    return Err(error.before_dispatch());
  }

  let Some(mut stdin) = child.child.stdin.take() else {
    child.force_kill_and_wait(budget.cleanup_deadline()).await;
    return Err(protocol(&adapter, "stdin was not piped"));
  };
  let Some(stdout) = child.child.stdout.take() else {
    child.force_kill_and_wait(budget.cleanup_deadline()).await;
    return Err(protocol(&adapter, "stdout was not piped"));
  };
  let Some(stderr) = child.child.stderr.take() else {
    child.force_kill_and_wait(budget.cleanup_deadline()).await;
    return Err(protocol(&adapter, "stderr was not piped"));
  };
  let mut stdout = BufReader::new(stdout);
  let mut stderr_task = Some(tokio::spawn(read_bounded(stderr, MAX_STDERR_BYTES)));

  let mut delimiter_queued = false;
  let write = write_frame(
    &adapter,
    &mut stdin,
    &request.request_frame,
    request.max_message_bytes,
    || {
      delimiter_queued = true;
    },
  );
  let write_result = match request.dispatch_gate {
    Some(gate) => {
      budget
        .run(&adapter, &cancellation, gate.dispatch(Box::pin(write)))
        .await
    }
    None => budget.run(&adapter, &cancellation, write).await,
  };
  if let Err(error) = write_result {
    abort_process(&mut child, &mut stderr_task, budget.cleanup_deadline()).await;
    return Err(if delimiter_queued {
      error
    } else {
      error.before_dispatch()
    });
  }

  // Keep the frame outside the deadline-select future. Bytes already consumed
  // still belong to this response if the operation is interrupted.
  let mut frame = Vec::new();
  let mut complete = false;
  let response = budget
    .run_retaining(
      &adapter,
      &cancellation,
      async {
        complete = read_frame(&adapter, &mut stdout, &mut frame, request.max_message_bytes).await?;
        if complete {
          return decode(&frame).map_err(|message| protocol(&adapter, message));
        }
        // EOF alone does not distinguish an adapter crash from a clean exit with no frame.
        Err(match child.wait().await {
          Ok(status) if !status.success() => HostError::Crashed {
            adapter: adapter.clone(),
          },
          Ok(_) => protocol(&adapter, "stdout closed before a response"),
          Err(source) => HostError::Io {
            adapter: adapter.clone(),
            source,
          },
        })
      },
      &retain_acknowledgment,
    )
    .await;
  let decoded = match response {
    Ok(decoded) => decoded,
    Err(error @ (HostError::Cancelled { .. } | HostError::TimedOut { .. })) => {
      let can_report_timeout = !complete && frame.is_empty() && matches!(error, HostError::TimedOut { .. });
      let cleanup_deadline = budget.cleanup_deadline();
      warn!(adapter, request_id = request.request_id, "stopping adapter operation");
      if Instant::now() >= cleanup_deadline || budget.execution_cutoff.is_some_and(|cutoff| Instant::now() >= cutoff) {
        abort_process(&mut child, &mut stderr_task, cleanup_deadline).await;
        return Err(error);
      }
      let response = budget
        .clean_cooperatively(cleanup_deadline, async {
          if let Some(cancel) = &request.cancellation_frame {
            let _ = write_frame(&adapter, &mut stdin, cancel, request.max_message_bytes, || {}).await;
          }
          drop(stdin);
          read_frame(&adapter, &mut stdout, &mut frame, request.max_message_bytes).await
        })
        .await;
      if !matches!(response, Some(Ok(true))) {
        abort_process(&mut child, &mut stderr_task, cleanup_deadline).await;
        return Err(error);
      }
      let decoded = diagnostic(&frame);
      let clean = budget
        .clean_cooperatively(
          cleanup_deadline,
          finish_process(
            &adapter,
            &mut child,
            stdout,
            request.max_message_bytes,
            &mut stderr_task,
          ),
        )
        .await
        .is_some_and(|result| result.is_ok());
      if !clean {
        abort_process(&mut child, &mut stderr_task, cleanup_deadline).await;
      }
      if let Some(value) = decoded
        && (retain_acknowledgment(&value) || (can_report_timeout && clean))
      {
        return Ok(value);
      }
      return Err(error);
    }
    Err(error) => {
      abort_process(&mut child, &mut stderr_task, budget.cleanup_deadline()).await;
      return Err(error);
    }
  };
  drop(stdin);

  if let Err(error) = budget
    .run(
      &adapter,
      &cancellation,
      finish_process(
        &adapter,
        &mut child,
        stdout,
        request.max_message_bytes,
        &mut stderr_task,
      ),
    )
    .await
  {
    // The response ends the protocol input. Cancellation now stops the group directly.
    abort_process(&mut child, &mut stderr_task, budget.cleanup_deadline()).await;
    if retain_acknowledgment(&decoded) {
      tracing::warn!(adapter = %adapter, request_id = request.request_id, class = ?error.class(), "retained adapter acknowledgment after cleanup failure");
      return Ok(decoded);
    }
    return Err(error);
  }
  debug!(adapter = %adapter, request_id = request.request_id, "adapter operation completed");
  Ok(decoded)
}

/// Derives a bounded non-secret request identity for a cancellation frame.
#[must_use]
pub fn cancel_request_id(request_id: &str) -> String {
  let digest = Sha256::digest(request_id.as_bytes());
  format!("host-cancel-{}", hex::encode(digest))
}

async fn verify_current_executable(executable: &VerifiedExecutable) -> Result<(), HostError> {
  let changed = || HostError::ExecutableChanged {
    adapter: executable.adapter_id().to_owned(),
  };
  validate_regular_file(executable.path(), true).map_err(|_| changed())?;
  let canonical = tokio::fs::canonicalize(executable.path())
    .await
    .map_err(|_| changed())?;
  if canonical != executable.path() {
    return Err(changed());
  }
  let mut file = tokio::fs::File::open(executable.path()).await.map_err(|_| changed())?;
  let metadata = file.metadata().await.map_err(|_| changed())?;
  if metadata.len() > MAX_EXECUTABLE_BYTES {
    return Err(changed());
  }
  let mut digest = Sha256::new();
  let mut buffer = vec![0_u8; 64 * 1024];
  loop {
    let read = file.read(&mut buffer).await.map_err(|_| changed())?;
    if read == 0 {
      break;
    }
    digest.update(&buffer[..read]);
  }
  if hex::encode(digest.finalize()) != executable.sha256() {
    return Err(changed());
  }
  Ok(())
}

async fn write_frame<W: tokio::io::AsyncWrite + Unpin>(
  adapter: &str,
  writer: &mut W,
  frame: &[u8],
  limit: usize,
  delimiter_queued: impl FnOnce(),
) -> Result<(), HostError> {
  if frame.len() > limit {
    return Err(protocol(adapter, "outgoing request exceeds the message limit"));
  }
  if frame.contains(&b'\n') {
    return Err(protocol(adapter, "outgoing request contains a frame delimiter"));
  }
  writer.write_all(frame).await.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })?;
  writer.write_all(b"\n").await.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })?;
  // Windows can queue the delimiter before its blocking pipe write finishes.
  // An interruption during flush cannot prove the adapter received no command.
  delimiter_queued();
  writer.flush().await.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })
}

async fn read_frame<R: AsyncBufRead + Unpin>(
  adapter: &str,
  reader: &mut R,
  frame: &mut Vec<u8>,
  limit: usize,
) -> Result<bool, HostError> {
  loop {
    let available = reader.fill_buf().await.map_err(|source| HostError::Io {
      adapter: adapter.to_owned(),
      source,
    })?;
    if available.is_empty() {
      return if frame.is_empty() {
        Ok(false)
      } else {
        Err(protocol(adapter, "response frame is not newline terminated"))
      };
    }
    let newline = available.iter().position(|byte| *byte == b'\n');
    let consumed = newline.map_or(available.len(), |index| index + 1);
    let content = newline.map_or(available, |index| &available[..index]);
    if frame.len().saturating_add(content.len()) > limit {
      return Err(protocol(adapter, "response exceeds the message limit"));
    }
    frame.extend_from_slice(content);
    reader.consume(consumed);
    if newline.is_some() {
      return Ok(true);
    }
  }
}

async fn finish_process(
  adapter: &str,
  child: &mut ChildGuard,
  stdout: BufReader<tokio::process::ChildStdout>,
  max_message_bytes: usize,
  stderr_task: &mut Option<tokio::task::JoinHandle<Result<BoundedOutput, std::io::Error>>>,
) -> Result<(), HostError> {
  let stderr = async {
    let task = stderr_task
      .as_mut()
      .ok_or_else(|| protocol(adapter, "stderr was already collected"))?;
    let result = task.await;
    stderr_task.take();
    result
      .map_err(|_| protocol(adapter, "stderr reader task failed"))?
      .map_err(|source| HostError::Io {
        adapter: adapter.to_owned(),
        source,
      })
  };
  let (status, stdout, stderr) = tokio::join!(child.wait(), read_bounded(stdout, max_message_bytes), stderr);
  let status = status.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })?;
  let stdout = stdout.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })?;
  let stderr = stderr?;
  if stdout.truncated || !stdout.bytes.is_empty() {
    return Err(protocol(adapter, "adapter emitted extra or oversized stdout"));
  }
  if stderr.truncated {
    return Err(protocol(adapter, "adapter stderr exceeded its bounded limit"));
  }
  if !status.success() {
    return Err(HostError::Crashed {
      adapter: adapter.to_owned(),
    });
  }
  Ok(())
}

async fn abort_process(
  child: &mut ChildGuard,
  stderr_task: &mut Option<tokio::task::JoinHandle<Result<BoundedOutput, std::io::Error>>>,
  deadline: Instant,
) {
  child.force_kill_and_wait(deadline).await;
  if let Some(mut task) = stderr_task.take()
    && timeout_at(deadline, &mut task).await.is_err()
  {
    task.abort();
  }
}

fn protocol(adapter: &str, message: impl Into<String>) -> HostError {
  HostError::ProtocolFault {
    adapter: adapter.to_owned(),
    message: message.into(),
  }
}

struct ChildGuard {
  child: Child,
  process_group: ProcessGroup,
  active: bool,
}

impl ChildGuard {
  fn new(child: Child, process_group: ProcessGroup) -> Self {
    Self {
      child,
      process_group,
      active: true,
    }
  }

  async fn wait(&mut self) -> std::io::Result<std::process::ExitStatus> {
    let status = self.child.wait().await?;
    self.active = false;
    Ok(status)
  }

  fn force_kill(&mut self) {
    let _ = self.process_group.kill_all();
    if self.active {
      let _ = self.child.start_kill();
    }
  }

  async fn force_kill_and_wait(&mut self, deadline: Instant) {
    self.force_kill();
    if self.active && Instant::now() < deadline {
      let _ = timeout_at(deadline, self.wait()).await;
    }
  }
}

impl Drop for ChildGuard {
  fn drop(&mut self) {
    self.force_kill();
  }
}

struct BoundedOutput {
  bytes: Vec<u8>,
  truncated: bool,
}

async fn read_bounded<R: AsyncRead + Unpin>(mut reader: R, limit: usize) -> Result<BoundedOutput, std::io::Error> {
  let mut bytes = Vec::with_capacity(limit.min(8192));
  let mut buffer = [0_u8; 8192];
  let mut truncated = false;
  loop {
    let read = reader.read(&mut buffer).await?;
    if read == 0 {
      break;
    }
    let remaining = limit.saturating_sub(bytes.len());
    bytes.extend_from_slice(&buffer[..read.min(remaining)]);
    truncated |= read > remaining;
  }
  Ok(BoundedOutput { bytes, truncated })
}

#[cfg(test)]
mod tests {
  use tokio::io::BufReader;

  use super::*;

  #[tokio::test]
  async fn a_buffered_writer_transfers_the_delimiter_before_the_frame_is_complete() {
    let mut pipe = tokio::io::BufWriter::new(Vec::new());
    write_frame("fixture", &mut pipe, b"{}", 64, || {}).await.unwrap();
    assert_eq!(pipe.get_ref(), b"{}\n");
  }

  #[test]
  fn pre_spawn_guard_rejects_cancelled_and_expired_operations() {
    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let active = OperationBudget::new(Duration::from_secs(1), Duration::from_secs(1)).unwrap();
    assert!(matches!(
      active.check("fixture", &cancellation),
      Err(HostError::Cancelled { .. })
    ));
    let expired = OperationBudget {
      deadline: Instant::now(),
      ..active
    };
    assert!(matches!(
      expired.check("fixture", &CancellationToken::new()),
      Err(HostError::TimedOut { .. })
    ));
  }

  #[tokio::test]
  async fn a_completed_acknowledgment_survives_cancellation_at_the_read_boundary() {
    for (reply, accepted) in [
      (b"write-accepted\n".as_slice(), true),
      (b"current-state\n".as_slice(), false),
      (b"write-accepted".as_slice(), false),
    ] {
      let budget = OperationBudget::new(Duration::from_secs(3), Duration::from_secs(1)).unwrap();
      let cancellation = CancellationToken::new();
      let result = budget
        .run_retaining(
          "fixture",
          &cancellation,
          async {
            let mut frame = Vec::new();
            let complete = read_frame("fixture", &mut BufReader::new(reply), &mut frame, 64).await;
            cancellation.cancel();
            if complete? {
              Ok(frame)
            } else {
              Err(protocol("fixture", "missing response"))
            }
          },
          |frame| frame == b"write-accepted",
        )
        .await;
      if accepted {
        assert_eq!(result.unwrap(), b"write-accepted");
      } else {
        assert!(matches!(result, Err(HostError::Cancelled { .. })));
      }
    }
  }

  #[tokio::test]
  async fn rejects_oversized_incoming_frames_before_allocating_past_the_limit() {
    let (mut writer, reader) = tokio::io::duplex(128);
    writer.write_all(&[b'x'; 65]).await.unwrap();
    writer.write_all(b"\n").await.unwrap();
    drop(writer);

    let error = read_frame("fixture", &mut BufReader::new(reader), &mut Vec::new(), 64)
      .await
      .unwrap_err();
    assert!(matches!(error, HostError::ProtocolFault { .. }));
  }

  #[tokio::test]
  async fn rejects_unterminated_incoming_frames() {
    let (mut writer, reader) = tokio::io::duplex(128);
    writer.write_all(b"not terminated").await.unwrap();
    drop(writer);

    let error = read_frame("fixture", &mut BufReader::new(reader), &mut Vec::new(), 64)
      .await
      .unwrap_err();
    assert!(matches!(error, HostError::ProtocolFault { .. }));
  }
}

#[cfg(all(test, unix))]
mod installed_launch_tests {
  use super::*;
  use sha2::Digest;
  use std::os::unix::fs::PermissionsExt;
  fn installed_adapter(script: &[u8]) -> (tempfile::TempDir, VerifiedExecutable) {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("models");
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(root.as_path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let program = root.as_path().join("adapter");
    std::fs::write(&program, script).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o700)).unwrap();
    let sha = hex::encode(sha2::Sha256::digest(std::fs::read(&program).unwrap()));
    std::fs::write(root.as_path().join("adapter.toml"), format!("manifest_version=1\nadapter_id='models'\nexecutable='adapter'\nexecutable_sha256='{sha}'\nprotocol=1\ncapabilities=[]\n")).unwrap();
    std::fs::set_permissions(
      root.as_path().join("adapter.toml"),
      std::fs::Permissions::from_mode(0o600),
    )
    .unwrap();
    let (_, executable) =
      crate::load_verified_adapter(root.as_path(), |_: &str, _: &str, _: u16, _: Vec<String>| Ok(())).unwrap();
    (temporary, executable)
  }

  #[tokio::test]
  async fn a_broken_pipe_before_the_request_frame_is_complete_proves_no_dispatch() {
    // The adapter closes stdin without reading. A frame larger than a process
    // pipe cannot finish while the child is still entering its executable.
    let (_installation, executable) = installed_adapter(b"#!/bin/sh\nexec 0<&-\nexit 91\n");
    let mut frame = b"{\"input\":\"".to_vec();
    frame.resize(2 * 1024 * 1024, b'x');
    frame.extend_from_slice(b"\"}");
    let request = ProcessRequest::new(&executable, "broken-pipe", frame, None, 3 * 1024 * 1024);
    let result = execute_process_with_response_recovery(
      request,
      OperationBudget::new(Duration::from_secs(3), Duration::from_millis(100)).unwrap(),
      CancellationToken::new(),
      |_| Ok(()),
      |_| None,
      |_| false,
    )
    .await;
    assert!(
      matches!(result, Err(HostError::BeforeDispatch(error)) if matches!(error.as_ref(),
        HostError::Io { source, .. } if source.kind() == std::io::ErrorKind::BrokenPipe
      ))
    );
  }

  #[tokio::test]
  async fn a_crash_after_receiving_the_request_frame_remains_ambiguous() {
    let (_installation, executable) = installed_adapter(b"#!/bin/sh\nIFS= read -r frame || exit 92\nexit 91\n");
    let request = ProcessRequest::new(&executable, "after-frame", b"{}".to_vec(), None, 1024);
    let result = execute_process_with_response_recovery(
      request,
      OperationBudget::new(Duration::from_secs(3), Duration::from_millis(100)).unwrap(),
      CancellationToken::new(),
      |_| Ok(()),
      |_| None,
      |_| false,
    )
    .await;
    assert!(matches!(result, Err(HostError::Crashed { .. })));
  }

  #[tokio::test]
  async fn verified_process_receives_only_installed_arguments_and_environment() {
    let (_installation, executable) = installed_adapter(
      b"#!/bin/sh\n[ \"$1\" = \"--describe-models\" ] || exit 64\n[ \"$PLUGIN_RUNTIME\" = \"installed\" ] || exit 65\n[ -z \"$HOME\" ] || exit 66\nread request\nprintf '{\"available\":true}\\n'\n",
    );
    let arguments = vec!["--describe-models".to_owned()];
    let environment = std::collections::BTreeMap::from([("PLUGIN_RUNTIME".into(), "installed".into())]);
    let request =
      ProcessRequest::new(&executable, "discovery", b"{}".to_vec(), None, 1024).with_launch(&arguments, &environment);
    let value = execute_process(
      request,
      Duration::from_secs(2),
      Duration::from_millis(100),
      CancellationToken::new(),
      |frame| Ok(frame.to_vec()),
    )
    .await
    .unwrap();
    assert_eq!(value, b"{\"available\":true}");
  }
}
