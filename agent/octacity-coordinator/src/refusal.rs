//! One durable, serial pre-execution refusal. No new work precedes its acknowledgement.
use crate::{CoordinatorError, LeaseMonitorOutcome, Registration, SharedCoordinator, invalid};
use octacity_private_fs::{
  create_private_directory, read_bounded_regular_file, validate_private_access, validate_trusted_directory_chain,
  validate_trusted_owner,
};
use octacity_protocol::{
  CompleteLeaseRequest, JobCompletionStatus, LeaseAssignment, MAX_COORDINATOR_IDENTIFIER_BYTES,
  MAX_PRESIGNED_UPLOAD_URL_BYTES, MAX_PROTECTED_INPUTS, MAX_SIGNED_JOB_SPEC_BYTES, MAX_UPLOAD_HEADER_NAME_BYTES,
  MAX_UPLOAD_HEADER_VALUE_BYTES, MAX_UPLOAD_HEADERS,
};
use serde::{Deserialize, Serialize};
use std::{
  fs,
  path::{Path, PathBuf},
  time::Duration,
};
use tokio_util::sync::CancellationToken;

// Upper bound from the captured protocol fields, including worst-case JSON escaping.
const MAX_RECORD_BYTES: u64 = (2 * MAX_SIGNED_JOB_SPEC_BYTES
  + 64 * MAX_COORDINATOR_IDENTIFIER_BYTES
  + 6
    * MAX_PROTECTED_INPUTS
    * (MAX_PRESIGNED_UPLOAD_URL_BYTES
      + MAX_UPLOAD_HEADERS * (MAX_UPLOAD_HEADER_NAME_BYTES + MAX_UPLOAD_HEADER_VALUE_BYTES)))
  as u64;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PendingRefusal {
  pub(crate) registration: Registration,
  pub(crate) assignment: LeaseAssignment,
  pub(crate) completion: CompleteLeaseRequest,
}

pub(crate) struct RefusalDelivery {
  root: PathBuf,
  path: PathBuf,
}
impl RefusalDelivery {
  pub(crate) fn new(state_root: &Path) -> Result<Self, CoordinatorError> {
    let root = state_root.join("assignment-refusals");
    let result = Self {
      root: root.to_owned(),
      path: root.join("pending-assignment-refusal.json"),
    };
    validate_trusted_owner(state_root).map_err(|e| result.io(e))?;
    validate_trusted_directory_chain(state_root).map_err(|e| result.io(e))?;
    match create_private_directory(&root) {
      Ok(()) => {
        #[cfg(unix)]
        fs::File::open(state_root)
          .and_then(|directory| directory.sync_all())
          .map_err(|e| result.io(e))?;
      }
      Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
      Err(error) => return Err(result.io(error)),
    }
    if !fs::symlink_metadata(&root).map_err(|e| result.io(e))?.is_dir() {
      return Err(invalid("assignment refusal root must be a directory"));
    }
    for check in [
      validate_private_access,
      validate_trusted_owner,
      validate_trusted_directory_chain,
    ] {
      check(&root).map_err(|e| result.io(e))?;
    }
    Ok(result)
  }

  pub(crate) fn save(&self, pending: PendingRefusal) -> Result<(), CoordinatorError> {
    let mut staged = tempfile::NamedTempFile::new_in(&self.root).map_err(|e| self.io(e))?;
    validate_private_access(staged.path()).map_err(|e| self.io(e))?;
    serde_json::to_writer(staged.as_file_mut(), &pending)
      .map_err(|_| invalid("assignment refusal cannot be serialized"))?;
    staged.as_file().sync_all().map_err(|e| self.io(e))?;
    staged.persist_noclobber(&self.path).map_err(|e| self.io(e.error))?;
    self.sync_directory()
  }

  fn load(&self, agent_id: &str) -> Result<Option<PendingRefusal>, CoordinatorError> {
    let bytes = match read_bounded_regular_file(&self.path, MAX_RECORD_BYTES) {
      Ok(bytes) => bytes,
      Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
      Err(error) => return Err(self.io(error)),
    };
    validate_private_access(&self.path).map_err(|e| self.io(e))?;
    validate_trusted_owner(&self.path).map_err(|e| self.io(e))?;
    let pending: PendingRefusal =
      serde_json::from_slice(&bytes).map_err(|_| invalid("assignment refusal state is invalid"))?;
    pending.registration.validate()?;
    pending.assignment.validate_structure()?;
    pending.completion.validate()?;
    if pending.registration.agent_id != agent_id
      || pending.completion.registration_id != pending.registration.registration_id
      || pending.completion.lease != (&pending.assignment).into()
      || pending.completion.status != JobCompletionStatus::NotStarted
    {
      return Err(invalid("assignment refusal does not match its retained owner"));
    }
    Ok(Some(pending))
  }

  /// Some(delay) retains the refusal and prevents acquisition; None means it
  /// was absent, acknowledged, or authoritatively fenced by the server.
  pub(crate) async fn deliver(
    &self,
    client: &SharedCoordinator,
    agent_id: &str,
    cancellation: CancellationToken,
  ) -> Result<Option<Duration>, CoordinatorError> {
    let Some(pending) = self.load(agent_id)? else {
      return Ok(None);
    };
    if cancellation.is_cancelled() {
      return Err(CoordinatorError::Cancelled);
    }
    match client
      .complete_lease(
        &pending.registration,
        &pending.assignment,
        &pending.completion,
        cancellation,
      )
      .await
    {
      Ok(()) => {}
      Err(error) if error.lease_loss() == Some(LeaseMonitorOutcome::Fenced) => {}
      Err(error) if error.is_retryable() || error.lease_loss() == Some(LeaseMonitorOutcome::Expired) => {
        tracing::warn!("assignment refusal remains pending; delivery will retry before acquiring work");
        return Ok(Some(pending.registration.max_retry_delay));
      }
      Err(error) => return Err(error),
    }
    fs::remove_file(&self.path).map_err(|e| self.io(e))?;
    self.sync_directory()?;
    Ok(None)
  }

  fn io(&self, source: std::io::Error) -> CoordinatorError {
    CoordinatorError::RefusalState {
      path: self.path.clone(),
      source,
    }
  }
  fn sync_directory(&self) -> Result<(), CoordinatorError> {
    #[cfg(unix)]
    fs::File::open(&self.root)
      .and_then(|directory| directory.sync_all())
      .map_err(|e| self.io(e))?;
    Ok(())
  }
}

/// Restores a saved refusal before registration can replace its credential and
/// epoch. Transient outages wait using the retained retry policy; shutdown
/// leaves the exact request on disk. Fencing retires it without claiming zero usage.
pub async fn recover_assignment_refusal(
  client: SharedCoordinator,
  state_root: &Path,
  agent_id: &str,
  cancellation: CancellationToken,
) -> Result<(), CoordinatorError> {
  let delivery = RefusalDelivery::new(state_root)?;
  while let Some(delay) = delivery.deliver(&client, agent_id, cancellation.clone()).await? {
    tokio::select! {
      () = cancellation.cancelled() => return Err(CoordinatorError::Cancelled),
      () = tokio::time::sleep(delay) => {}
    }
  }
  Ok(())
}
