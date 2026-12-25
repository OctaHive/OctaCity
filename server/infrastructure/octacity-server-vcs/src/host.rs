//! VCS protocol policy over the shared bounded adapter process host.

use std::{collections::BTreeMap, path::Path, time::Duration};

use octacity_observability::{
  AdapterKind, CorrelationValue, Operation, Outcome as TelemetryOutcome, TraceSpan, record_adapter_operation,
};
pub use octacity_server_adapter_host::{HostError as VcsHostError, HostFailureClass};
use octacity_server_adapter_host::{
  OperationBudget, ProcessRequest, cancel_request_id, classify_host_telemetry, execute_process_with_budget,
};
use octacity_vcs_protocol::{
  CANDIDATE_BUNDLE_ENV, CancelOperation, Command as VcsCommand, MAX_VCS_MESSAGE_BYTES, Outcome, Request,
  SCRATCH_DIRECTORY_ENV, VCS_PROTOCOL_VERSION, decode_response,
};
use tokio::sync::oneshot;
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};
use tracing::Instrument as _;

use crate::registry::InstalledVcsAdapter;

const CANDIDATE_FILENAME: &str = "candidate.bundle";

impl InstalledVcsAdapter {
  /// Executes one bounded request in a fresh, environment-cleared process.
  ///
  /// The shared host verifies the executable both before and immediately after
  /// spawn and writes no protected handle or repository data until both checks pass.
  pub async fn execute(
    &self,
    request: Request,
    operation_timeout: Duration,
    cancellation_grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Outcome, VcsHostError> {
    self
      .execute_request(request, None, operation_timeout, cancellation_grace, cancellation)
      .await
  }

  /// Privately stages the verified artifact for one candidate read on a capable adapter.
  pub async fn execute_with_candidate_bundle(
    &self,
    request: Request,
    bundle: &[u8],
    operation_timeout: Duration,
    cancellation_grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Outcome, VcsHostError> {
    self
      .execute_request(
        request,
        Some(bundle),
        operation_timeout,
        cancellation_grace,
        cancellation,
      )
      .await
  }

  async fn execute_request(
    &self,
    request: Request,
    bundle: Option<&[u8]>,
    operation_timeout: Duration,
    cancellation_grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Outcome, VcsHostError> {
    let operation = telemetry_operation(&request.command);
    let request_id = CorrelationValue::try_new(request.request_id.clone()).ok();
    let span = tracing::info_span!(
      TraceSpan::ServerAdapterOperation.as_str(),
      request.id = request_id.as_ref().map_or("<invalid>", CorrelationValue::as_str),
      adapter.kind = AdapterKind::Vcs.as_str(),
      operation = operation.as_str(),
    );
    let result = self
      .execute_inner(request, bundle, operation_timeout, cancellation_grace, cancellation)
      .instrument(span.clone())
      .await;
    let _entered = span.enter();
    let (outcome, error_class) = match &result {
      Ok(_) => (TelemetryOutcome::Success, None),
      Err(error) => classify_host_telemetry(error),
    };
    record_adapter_operation(AdapterKind::Vcs, operation, outcome, error_class);
    result
  }

  async fn execute_inner(
    &self,
    request: Request,
    bundle: Option<&[u8]>,
    operation_timeout: Duration,
    cancellation_grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Outcome, VcsHostError> {
    let budget = OperationBudget::new(operation_timeout, cancellation_grace)?;
    let adapter = self.manifest.adapter_id.clone();
    request.validate().map_err(|error| VcsHostError::InvalidRequest {
      message: error.to_string(),
    })?;
    if request.protocol_version != VCS_PROTOCOL_VERSION {
      return Err(VcsHostError::InvalidRequest {
        message: "request version differs from the negotiated protocol".to_owned(),
      });
    }
    require_capability(self, &request.command)?;
    let expected = match &request.command {
      VcsCommand::ReadFiles(value) => value.candidate.as_ref().map(|candidate| candidate.size_bytes),
      _ => None,
    };
    if expected != bundle.map(|bytes| bytes.len() as u64) {
      return Err(VcsHostError::InvalidRequest {
        message: "candidate artifact differs from the request".to_owned(),
      });
    }
    let cancellation = cancellation.child_token();
    let _cancel_on_drop = cancellation.clone().drop_guard();
    budget.check(&adapter, &cancellation)?;
    let mut launch = BTreeMap::new();
    #[cfg(unix)]
    launch.insert(
      octacity_vcs_protocol::HOST_CONTAINS_PROCESSES_ENV.to_owned(),
      "1".to_owned(),
    );
    let workspace = if matches!(request.command, VcsCommand::ListReferences(_) | VcsCommand::Cancel(_)) {
      None
    } else {
      prepare_workspace(&adapter, bundle, budget, &cancellation).await?
    };
    let scratch_path = workspace
      .as_ref()
      .and_then(|workspace| workspace.path().to_str())
      .unwrap_or_default();
    launch.insert(SCRATCH_DIRECTORY_ENV.to_owned(), scratch_path.to_owned());
    if let Some(workspace) = workspace.as_ref().filter(|_| bundle.is_some()) {
      launch.insert(
        CANDIDATE_BUNDLE_ENV.to_owned(),
        launch_path(&workspace.path().join(CANDIDATE_FILENAME))?,
      );
    }
    let request_frame = encode(&adapter, &request)?;
    let cancellation_frame = cancellation_request(&request)
      .map(|cancel| encode(&adapter, &cancel))
      .transpose()?;
    let executable = self.executable().clone();
    // Keep ownership of the process and its scratch directory until the host has sent Cancel
    // and finished bounded cleanup, even when a caller's earlier deadline expires.
    tokio::spawn(
      async move {
        let process = ProcessRequest::new(
          &executable,
          &request.request_id,
          request_frame,
          cancellation_frame,
          MAX_VCS_MESSAGE_BYTES,
        )
        .with_launch(&[], &launch);
        let result = execute_process_with_budget(process, budget, cancellation, |frame| {
          decode_response(frame, &request)
            .map(|response| response.outcome)
            .map_err(|error| error.to_string())
        })
        .await;
        if let Some(workspace) = workspace {
          let span = tracing::Span::current();
          let cleanup = tokio::task::spawn_blocking(move || {
            span.in_scope(|| {
              if workspace.close().is_err() {
                tracing::warn!("VCS operation workspace cleanup failed");
              }
            })
          });
          // On expiry the worker retains the workspace and completes cleanup in the background.
          if matches!(tokio::time::timeout(budget.cleanup_wait(), cleanup).await, Ok(Err(_))) {
            tracing::warn!("VCS operation workspace cleanup task stopped unexpectedly");
          }
        }
        result
      }
      .in_current_span(),
    )
    .await
    .map_err(|_| VcsHostError::ProtocolFault {
      adapter,
      message: "VCS operation task stopped unexpectedly".to_owned(),
    })?
  }
}

async fn prepare_workspace(
  adapter: &str,
  bundle: Option<&[u8]>,
  budget: OperationBudget,
  cancellation: &CancellationToken,
) -> Result<Option<tempfile::TempDir>, VcsHostError> {
  budget
    .run(adapter, cancellation, async {
      let owned_adapter = adapter.to_owned();
      let worker_cancellation = cancellation.clone();
      // Only a running worker receives a copy of the bundle. Dropping the
      // operation aborts queued work and closes the channel if a worker just started.
      let (notify, ready) = oneshot::channel();
      let worker = AbortOnDropHandle::new(tokio::task::spawn_blocking(move || {
        budget.check(&owned_adapter, &worker_cancellation)?;
        let (send, receive) = oneshot::channel::<Option<Vec<u8>>>();
        if notify.send(send).is_err() {
          return Ok(None);
        }
        let Ok(bundle) = receive.blocking_recv() else {
          return Ok(None);
        };
        budget.check(&owned_adapter, &worker_cancellation)?;
        let workspace = match operation_workspace(&owned_adapter) {
          Ok(workspace) => workspace,
          // Only a staged attachment makes scratch mandatory at the host boundary.
          Err(_) if bundle.is_none() => return Ok(None),
          Err(error) => return Err(error),
        };
        if let Some(bytes) = bundle {
          budget.check(&owned_adapter, &worker_cancellation)?;
          std::fs::write(workspace.path().join(CANDIDATE_FILENAME), bytes).map_err(|source| VcsHostError::Io {
            adapter: owned_adapter,
            source,
          })?;
        }
        Ok(Some(workspace))
      }));
      if let Ok(send) = ready.await {
        budget.check(adapter, cancellation)?;
        let _ = send.send(bundle.map(<[u8]>::to_vec));
      }
      worker.await.map_err(|_| VcsHostError::ProtocolFault {
        adapter: adapter.to_owned(),
        message: "VCS workspace task stopped unexpectedly".to_owned(),
      })?
    })
    .await
}

fn launch_path(path: &Path) -> Result<String, VcsHostError> {
  path
    .to_str()
    .map(str::to_owned)
    .ok_or_else(|| VcsHostError::InvalidRequest {
      message: "VCS workspace path cannot be passed to the adapter".to_owned(),
    })
}

fn operation_workspace(adapter: &str) -> Result<tempfile::TempDir, VcsHostError> {
  let mut builder = tempfile::Builder::new();
  builder.prefix("octacity-vcs-operation-");
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    builder.permissions(std::fs::Permissions::from_mode(0o700));
  }
  builder.tempdir().map_err(|source| VcsHostError::Io {
    adapter: adapter.to_owned(),
    source,
  })
}

fn telemetry_operation(command: &VcsCommand) -> Operation {
  match command {
    VcsCommand::ListReferences(_)
    | VcsCommand::ReadCommit(_)
    | VcsCommand::ListTree(_)
    | VcsCommand::ReadFiles(_)
    | VcsCommand::ReadFile(_)
    | VcsCommand::ResolveRevision(_) => Operation::Resolve,
    VcsCommand::Cancel(_) => Operation::Cancel,
  }
}

fn require_capability(adapter: &InstalledVcsAdapter, command: &VcsCommand) -> Result<(), VcsHostError> {
  let capabilities = &adapter.manifest.capabilities;
  let supported = match command {
    VcsCommand::ListReferences(_) => capabilities.list_references,
    VcsCommand::ReadCommit(_) => capabilities.read_commit,
    VcsCommand::ListTree(_) => capabilities.list_tree,
    VcsCommand::ReadFile(_) => capabilities.read_file,
    VcsCommand::ReadFiles(value) => {
      capabilities.read_files && (value.candidate.is_none() || capabilities.read_candidate_files)
    }
    VcsCommand::ResolveRevision(_) => capabilities.resolve_revision,
    VcsCommand::Cancel(_) => true,
  };
  if supported {
    Ok(())
  } else {
    Err(VcsHostError::Unsupported {
      adapter: adapter.manifest.adapter_id.clone(),
      operation: operation_name(command),
    })
  }
}

fn cancellation_request(request: &Request) -> Option<Request> {
  operation_id(&request.command).map(|operation_id| Request {
    protocol_version: VCS_PROTOCOL_VERSION,
    request_id: cancel_request_id(&request.request_id),
    command: VcsCommand::Cancel(CancelOperation {
      target_operation_id: operation_id.to_owned(),
    }),
  })
}

fn encode(adapter: &str, request: &Request) -> Result<Vec<u8>, VcsHostError> {
  serde_json::to_vec(request).map_err(|_| VcsHostError::ProtocolFault {
    adapter: adapter.to_owned(),
    message: "request could not be encoded".to_owned(),
  })
}

fn operation_name(command: &VcsCommand) -> &'static str {
  match command {
    VcsCommand::ListReferences(_) => "list_references",
    VcsCommand::ReadCommit(_) => "read_commit",
    VcsCommand::ListTree(_) => "list_tree",
    VcsCommand::ReadFile(_) => "read_file",
    VcsCommand::ReadFiles(_) => "read_files",
    VcsCommand::ResolveRevision(_) => "resolve_revision",
    VcsCommand::Cancel(_) => "cancel",
  }
}

fn operation_id(command: &VcsCommand) -> Option<&str> {
  match command {
    VcsCommand::ListReferences(value) => Some(&value.repository.operation_id),
    VcsCommand::ReadCommit(value) => Some(&value.repository.operation_id),
    VcsCommand::ListTree(value) => Some(&value.repository.operation_id),
    VcsCommand::ReadFile(value) => Some(&value.repository.operation_id),
    VcsCommand::ReadFiles(value) => Some(&value.repository.operation_id),
    VcsCommand::ResolveRevision(value) => Some(&value.repository.operation_id),
    VcsCommand::Cancel(_) => None,
  }
}

#[cfg(test)]
#[path = "host_tests.rs"]
mod tests;
