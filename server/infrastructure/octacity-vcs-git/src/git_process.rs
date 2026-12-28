//! Bounded Git execution within the host's containment, or a private group when standalone.

use std::{future::Future, time::Duration};

use processkit::{Command, ProcessGroup};
use tokio::{
  io::{self, AsyncRead, AsyncReadExt as _},
  process,
};
use tokio_util::sync::CancellationToken;

/// Time allowed to drain output after exit or confirm a forced exit.
const PROCESS_CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);
/// Maximum private stderr retained for classifying a Git failure.
const MAX_DIAGNOSTIC_BYTES: usize = 64 * 1024;

pub(super) enum GitProcessError {
  Failed,
  OutputLimit,
  Cancelled,
}

pub(super) struct GitOutput {
  pub code: Option<i32>,
  pub stdout: Vec<u8>,
  pub stderr: Vec<u8>,
}

pub(super) async fn capture(
  command: Command,
  max_stdout_bytes: usize,
  cancellation: &CancellationToken,
) -> Result<GitOutput, GitProcessError> {
  use GitProcessError::*;
  if cancellation.is_cancelled() {
    return Err(Cancelled);
  }
  // On Unix a different group can survive a force-kill of the adapter's group.
  // Leave hosted Git and its helpers in the group that the verified host owns.
  let hosted = cfg!(unix)
    && std::env::var_os(octacity_vcs_protocol::HOST_CONTAINS_PROCESSES_ENV).is_some_and(|value| value == "1");
  let private_group = (!hosted).then(ProcessGroup::new).transpose().map_err(|_| Failed)?;
  let mut command = command.to_tokio_command().map_err(|_| Failed)?;
  command.kill_on_drop(true);
  let mut child = match &private_group {
    Some(group) => group.spawn(command).map_err(|_| Failed)?,
    None => command.spawn().map_err(|_| Failed)?,
  };
  let stdout_pipe = child.stdout.take().ok_or(Failed)?;
  let stderr_pipe = child.stderr.take().ok_or(Failed)?;
  let mut stdout = Vec::new();
  let mut stderr = Vec::new();
  let mut stderr_complete = false;
  let diagnostics = async {
    stderr_complete = read_diagnostics(stderr_pipe, &mut stderr).await?;
    Ok(())
  };
  let output = async {
    tokio::try_join!(read_output(stdout_pipe, &mut stdout, max_stdout_bytes), diagnostics)?;
    Ok(())
  };
  let code = tokio::select! {
    biased;
    () = cancellation.cancelled() => Err(Cancelled),
    result = wait_and_drain(&mut child, output) => result,
  };
  if code.is_err()
    && let Some(group) = private_group
  {
    drop(group);
    let _ = child.start_kill();
    if !matches!(
      tokio::time::timeout(PROCESS_CLEANUP_TIMEOUT, child.wait()).await,
      Ok(Ok(_))
    ) {
      return Err(Failed);
    }
  }
  let code = code?;
  if !stderr_complete {
    // A drain timeout or the byte limit can leave only the start of a diagnostic.
    let complete = stderr.iter().rposition(|&byte| byte == b'\n').map_or(0, |end| end + 1);
    stderr.truncate(complete);
  }
  Ok(GitOutput { code, stdout, stderr })
}

async fn wait_and_drain(
  child: &mut process::Child,
  output: impl Future<Output = Result<(), GitProcessError>>,
) -> Result<Option<i32>, GitProcessError> {
  tokio::pin!(output);
  let status = tokio::select! {
    status = child.wait() => {
      let status = status.map_err(|_| GitProcessError::Failed)?;
      // Helpers can keep a pipe open after Git exits. Retain the output already
      // collected and let the host reap the remaining group after the response.
      if let Ok(drained) = tokio::time::timeout(PROCESS_CLEANUP_TIMEOUT, output).await {
        drained?;
      }
      status
    }
    drained = &mut output => {
      drained?;
      child.wait().await.map_err(|_| GitProcessError::Failed)?
    }
  };
  Ok(status.code())
}

/// Returns whether stderr reached EOF within the retention limit.
async fn read_diagnostics(mut reader: impl AsyncRead + Unpin, output: &mut Vec<u8>) -> Result<bool, GitProcessError> {
  // Keep the buffer out of the nested capture futures on the adapter's main stack.
  let mut chunk = vec![0; 8192].into_boxed_slice();
  loop {
    let read = reader.read(&mut chunk).await.map_err(|_| GitProcessError::Failed)?;
    if read == 0 {
      return Ok(true);
    }
    if output.is_empty() {
      output.reserve_exact(MAX_DIAGNOSTIC_BYTES);
    }
    let kept = read.min(MAX_DIAGNOSTIC_BYTES - output.len());
    output.extend_from_slice(&chunk[..kept]);
    if kept < read {
      return io::copy(&mut reader, &mut io::sink())
        .await
        .map(|_| false)
        .map_err(|_| GitProcessError::Failed);
    }
  }
}

async fn read_output(
  reader: impl AsyncRead + Unpin,
  output: &mut Vec<u8>,
  limit: usize,
) -> Result<(), GitProcessError> {
  reader
    .take((limit as u64).saturating_add(1))
    .read_to_end(output)
    .await
    .map_err(|_| GitProcessError::Failed)?;
  if output.len() > limit {
    return Err(GitProcessError::OutputLimit);
  }
  Ok(())
}
