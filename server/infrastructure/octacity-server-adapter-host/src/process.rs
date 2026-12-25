use std::{future::Future, process::Stdio, time::Duration};

use octacity_observability::{ErrorClass, Outcome};
use processkit::ProcessGroup;
use sha2::{Digest as _, Sha256};
use thiserror::Error;
use tokio::{
  io::{AsyncBufRead, AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWriteExt as _, BufReader},
  process::{Child, Command},
  time::{Instant, sleep_until, timeout, timeout_at},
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
    }
  }
}

/// Maps host mechanics onto the shared secret-free telemetry vocabulary.
#[must_use]
pub const fn classify_host_telemetry(error: &HostError) -> (Outcome, Option<ErrorClass>) {
  match error {
    HostError::InvalidRequest { .. } | HostError::Unsupported { .. } => (Outcome::Rejected, Some(ErrorClass::Invalid)),
    HostError::ExecutableChanged { .. } => (Outcome::Failure, Some(ErrorClass::Internal)),
    HostError::TimedOut { .. } => (Outcome::Failure, Some(ErrorClass::Timeout)),
    HostError::Cancelled { .. } => (Outcome::Cancelled, Some(ErrorClass::Cancelled)),
    HostError::ProtocolFault { .. } => (Outcome::Failure, Some(ErrorClass::Protocol)),
    HostError::Spawn { .. } | HostError::Io { .. } | HostError::Crashed { .. } => {
      (Outcome::Failure, Some(ErrorClass::Unavailable))
    }
  }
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
}

/// A single deadline for preparation and adapter execution, with separate cleanup grace.
#[derive(Clone, Copy)]
pub struct OperationBudget {
  deadline: Instant,
  cancellation_grace: Duration,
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
      .ok_or_else(|| HostError::InvalidRequest {
        message: "operation timeout is too large".to_owned(),
      })?;
    Ok(Self {
      deadline,
      cancellation_grace,
    })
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
    self
      .cancellation_grace
      .saturating_sub(Instant::now().saturating_duration_since(self.deadline))
  }

  /// Runs one cancellation-safe operation within the shared deadline.
  pub async fn run<T>(
    &self,
    adapter: &str,
    cancellation: &CancellationToken,
    operation: impl Future<Output = Result<T, HostError>>,
  ) -> Result<T, HostError> {
    self.check(adapter, cancellation)?;
    let result = tokio::select! {
      biased;
      () = cancellation.cancelled() => Err(HostError::Cancelled { adapter: adapter.to_owned() }),
      () = sleep_until(self.deadline) => Err(HostError::TimedOut { adapter: adapter.to_owned() }),
      result = operation => result,
    };
    self.check(adapter, cancellation)?;
    result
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
  let adapter = request.executable.adapter_id().to_owned();
  if request.max_message_bytes == 0 {
    return Err(HostError::InvalidRequest {
      message: "message limit must be greater than zero".to_owned(),
    });
  }
  let cancellation_grace = budget.cancellation_grace;
  budget
    .run(&adapter, &cancellation, verify_current_executable(request.executable))
    .await?;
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
  let process_group = ProcessGroup::new().map_err(|source| HostError::Spawn {
    adapter: adapter.clone(),
    source: std::io::Error::other(source),
  })?;
  budget.check(&adapter, &cancellation)?;
  let child = process_group.spawn(command).map_err(|source| HostError::Spawn {
    adapter: adapter.clone(),
    source: std::io::Error::other(source),
  })?;
  let mut child = ChildGuard::new(child, process_group);

  if let Err(error) = budget
    .run(&adapter, &cancellation, verify_current_executable(request.executable))
    .await
  {
    child.force_kill_and_wait().await;
    return Err(error);
  }

  let Some(mut stdin) = child.child.stdin.take() else {
    child.force_kill_and_wait().await;
    return Err(protocol(&adapter, "stdin was not piped"));
  };
  let Some(stdout) = child.child.stdout.take() else {
    child.force_kill_and_wait().await;
    return Err(protocol(&adapter, "stdout was not piped"));
  };
  let Some(stderr) = child.child.stderr.take() else {
    child.force_kill_and_wait().await;
    return Err(protocol(&adapter, "stderr was not piped"));
  };
  let mut stdout = BufReader::new(stdout);
  let mut stderr_task = Some(tokio::spawn(read_bounded(stderr, MAX_STDERR_BYTES)));

  let write_result = budget
    .run(
      &adapter,
      &cancellation,
      write_frame(&adapter, &mut stdin, &request.request_frame, request.max_message_bytes),
    )
    .await;
  if let Err(error) = write_result {
    abort_process(&mut child, &mut stderr_task, cancellation_grace).await;
    return Err(error);
  }

  let response = budget
    .run(&adapter, &cancellation, async {
      if let Some(frame) = read_frame(&adapter, &mut stdout, request.max_message_bytes).await? {
        return Ok(frame);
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
    })
    .await;
  let frame = match response {
    Ok(frame) => frame,
    Err(error @ (HostError::Cancelled { .. } | HostError::TimedOut { .. })) => {
      stop_operation(
        &adapter,
        &request,
        &mut child,
        stdin,
        stdout,
        &mut stderr_task,
        cancellation_grace,
      )
      .await;
      return Err(error);
    }
    Err(error) => {
      abort_process(&mut child, &mut stderr_task, cancellation_grace).await;
      return Err(error);
    }
  };
  drop(stdin);

  let decoded = match decode(&frame) {
    Ok(decoded) => decoded,
    Err(message) => {
      abort_process(&mut child, &mut stderr_task, cancellation_grace).await;
      return Err(protocol(&adapter, message));
    }
  };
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
    abort_process(&mut child, &mut stderr_task, cancellation_grace).await;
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
) -> Result<(), HostError> {
  if frame.len() > limit {
    return Err(protocol(adapter, "outgoing request exceeds the message limit"));
  }
  writer.write_all(frame).await.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })?;
  writer.write_all(b"\n").await.map_err(|source| HostError::Io {
    adapter: adapter.to_owned(),
    source,
  })
}

async fn read_frame<R: AsyncBufRead + Unpin>(
  adapter: &str,
  reader: &mut R,
  limit: usize,
) -> Result<Option<Vec<u8>>, HostError> {
  let mut frame = Vec::new();
  loop {
    let available = reader.fill_buf().await.map_err(|source| HostError::Io {
      adapter: adapter.to_owned(),
      source,
    })?;
    if available.is_empty() {
      return if frame.is_empty() {
        Ok(None)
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
      return Ok(Some(frame));
    }
  }
}

async fn stop_operation(
  adapter: &str,
  request: &ProcessRequest<'_>,
  child: &mut ChildGuard,
  mut stdin: tokio::process::ChildStdin,
  stdout: BufReader<tokio::process::ChildStdout>,
  stderr_task: &mut Option<tokio::task::JoinHandle<Result<BoundedOutput, std::io::Error>>>,
  grace: Duration,
) {
  warn!(adapter, request_id = request.request_id, "stopping adapter operation");
  let deadline = Instant::now() + grace;
  if let Some(cancel) = &request.cancellation_frame {
    let _ = timeout_at(
      deadline,
      write_frame(adapter, &mut stdin, cancel, request.max_message_bytes),
    )
    .await;
  }
  drop(stdin);
  let stdout_task = tokio::spawn(read_bounded(stdout, request.max_message_bytes));
  let graceful = timeout_at(deadline, async {
    let _ = child.wait().await;
    let _ = stdout_task.await;
    if let Some(task) = stderr_task.take() {
      let _ = task.await;
    }
  })
  .await;
  if graceful.is_err() {
    child.force_kill_and_wait().await;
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
  grace: Duration,
) {
  child.force_kill_and_wait().await;
  if let Some(mut task) = stderr_task.take()
    && timeout(grace, &mut task).await.is_err()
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

  async fn force_kill_and_wait(&mut self) {
    self.force_kill();
    if self.active {
      let _ = self.wait().await;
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
  async fn rejects_oversized_incoming_frames_before_allocating_past_the_limit() {
    let (mut writer, reader) = tokio::io::duplex(128);
    writer.write_all(&[b'x'; 65]).await.unwrap();
    writer.write_all(b"\n").await.unwrap();
    drop(writer);

    let error = read_frame("fixture", &mut BufReader::new(reader), 64)
      .await
      .unwrap_err();
    assert!(matches!(error, HostError::ProtocolFault { .. }));
  }

  #[tokio::test]
  async fn rejects_unterminated_incoming_frames() {
    let (mut writer, reader) = tokio::io::duplex(128);
    writer.write_all(b"not terminated").await.unwrap();
    drop(writer);

    let error = read_frame("fixture", &mut BufReader::new(reader), 64)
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
  #[tokio::test]
  async fn verified_process_receives_only_installed_arguments_and_environment() {
    let temporary = tempfile::tempdir().unwrap();
    let root = temporary.path().join("models");
    std::fs::create_dir(&root).unwrap();
    std::fs::set_permissions(root.as_path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let program = root.as_path().join("adapter");
    std::fs::write(&program, b"#!/bin/sh\n[ \"$1\" = \"--describe-models\" ] || exit 64\n[ \"$PLUGIN_RUNTIME\" = \"installed\" ] || exit 65\n[ -z \"$HOME\" ] || exit 66\nread request\nprintf '{\"available\":true}\\n'\n").unwrap();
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
