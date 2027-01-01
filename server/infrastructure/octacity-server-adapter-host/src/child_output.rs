use std::{future::Future, io, process::ExitStatus, time::Duration};

use tokio::process::Child;

/// Time allowed to drain output after exit or confirm a forced exit.
pub const PROCESS_CLEANUP_TIMEOUT: Duration = Duration::from_secs(5);

/// Waits for the child while its pipes are read. After exit, bounds the drain
/// so helpers that inherited those pipes cannot hold the operation open.
/// Callers own the process group and retain any output collected by their reader.
pub async fn wait_and_drain_child_output<E: From<io::Error>>(
  child: &mut Child,
  output: impl Future<Output = Result<(), E>>,
) -> Result<ExitStatus, E> {
  tokio::pin!(output);
  tokio::select! {
    status = child.wait() => {
      let status = status?;
      if let Ok(drained) = tokio::time::timeout(PROCESS_CLEANUP_TIMEOUT, output).await {
        drained?;
      }
      Ok(status)
    }
    drained = &mut output => {
      drained?;
      Ok(child.wait().await?)
    }
  }
}
