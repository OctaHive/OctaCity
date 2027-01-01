//! Retained immutable inputs handed to an explicitly installed private connector.
use crate::runtime::private_file::{self, PrivateFileError};
use crate::runtime::{FactoryDeliveryInputs, FactoryDeliveryMaterializer, FactoryRuntimeInstallationError};
use octacity_artifact_store::{ArtifactByteReader, MAX_ARTIFACT_READ_BYTES};
use octacity_server_application::{
  ApplicationError, FactoryArtifactReader, FactoryCandidatePublicationRequest, FactoryExecutionClock,
  ReadFactoryArtifact,
};
use octacity_server_factory::{
  FactoryArtifactReference, FactoryDigest, FactoryPublicationPreparationFailure, FactoryPublicationRejection,
  FlowResultRejection, ImmutableReference,
};
use octacity_server_store::{ArtifactRecordStore, BuildQueryStore};
use sha2::{Digest as _, Sha256};
use std::{
  collections::{BTreeMap, btree_map::Entry},
  io::Write as _,
  path::{Path, PathBuf},
  sync::{Arc, Mutex},
};
use tokio::sync::{Notify, OwnedSemaphorePermit, Semaphore};
use tokio_util::{sync::CancellationToken, task::AbortOnDropHandle};

/// Stages only Project-owned, digest-verified publications under opaque handle
/// hashes. Directories are trusted installation metadata, never Flow inputs.
/// Unix owner-private directories are qualified; other platforms fail closed
/// until their private-directory access boundary is qualified.
pub struct RetainedFactoryDeliveryMaterializer<A, Q, B> {
  reader: Arc<FactoryArtifactReader<A, Q, B>>,
  directories: BTreeMap<ImmutableReference, PathBuf>,
  clock: Arc<dyn FactoryExecutionClock>,
  write_slots: Arc<Semaphore>,
  active_writes: Arc<Mutex<BTreeMap<FactoryDigest, Arc<Notify>>>>,
  #[cfg(test)]
  pub(super) before_input_sync: Option<Arc<dyn Fn() + Send + Sync>>,
}
impl<A: ArtifactRecordStore, Q: BuildQueryStore, B: ArtifactByteReader> RetainedFactoryDeliveryMaterializer<A, Q, B> {
  /// Binds exact installed target policies to existing private connector input
  /// directories. Construction reads no Artifact or external dependency.
  pub fn new(
    reader: Arc<FactoryArtifactReader<A, Q, B>>,
    mut directories: BTreeMap<ImmutableReference, PathBuf>,
    clock: Arc<dyn FactoryExecutionClock>,
    write_slots: Arc<Semaphore>,
  ) -> Result<Self, FactoryRuntimeInstallationError> {
    if directories.is_empty() || directories.len() > octacity_server_application::MAX_FACTORY_EXECUTOR_BINDINGS {
      return Err(FactoryRuntimeInstallationError::Invalid);
    }
    for directory in directories.values_mut() {
      *directory = private_directory(directory).map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    }
    Ok(Self {
      reader,
      directories,
      clock,
      write_slots,
      active_writes: Arc::default(),
      #[cfg(test)]
      before_input_sync: None,
    })
  }

  async fn admit_write(&self, operation: FactoryDigest) -> Result<Arc<DeliveryWriteSlot>, ApplicationError> {
    loop {
      let slot = self
        .write_slots
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| ApplicationError::unavailable())?;
      let finished = {
        let mut active = self.active_writes.lock().map_err(|_| ApplicationError::unavailable())?;
        match active.entry(operation) {
          Entry::Occupied(entry) => entry.get().clone().notified_owned(),
          Entry::Vacant(entry) => {
            entry.insert(Arc::new(Notify::new()));
            return Ok(Arc::new(DeliveryWriteSlot {
              operation,
              active: self.active_writes.clone(),
              _slot: slot,
            }));
          }
        }
      };
      // The retry waits within its staging deadline without occupying a second disk slot.
      drop(slot);
      finished.await;
    }
  }
}

struct DeliveryWriteSlot {
  operation: FactoryDigest,
  active: Arc<Mutex<BTreeMap<FactoryDigest, Arc<Notify>>>>,
  _slot: OwnedSemaphorePermit,
}
impl Drop for DeliveryWriteSlot {
  fn drop(&mut self) {
    let finished = self
      .active
      .lock()
      .unwrap_or_else(std::sync::PoisonError::into_inner)
      .remove(&self.operation);
    if let Some(finished) = finished {
      finished.notify_waiters();
    }
  }
}

#[async_trait::async_trait]
impl<A: ArtifactRecordStore, Q: BuildQueryStore, B: ArtifactByteReader> FactoryDeliveryMaterializer
  for RetainedFactoryDeliveryMaterializer<A, Q, B>
{
  async fn stage(
    &self,
    request: &FactoryCandidatePublicationRequest,
    inputs: &FactoryDeliveryInputs,
  ) -> Result<(), ApplicationError> {
    let directory = self
      .directories
      .get(&request.target)
      .ok_or_else(directory_unavailable)?;
    let until = request.deadline.min(request.authority_expires_at);
    let total = request
      .bundle
      .encoded_size()
      .checked_add(request.manifest.encoded_size())
      .ok_or_else(|| preparation_failed(FactoryPublicationPreparationFailure::ArtifactSizeLimit))?;
    if total > request.budget.max_output_bytes().min(MAX_ARTIFACT_READ_BYTES) {
      return Err(preparation_failed(
        FactoryPublicationPreparationFailure::ArtifactSizeLimit,
      ));
    }
    let selected = [
      (&request.bundle, &inputs.bundle, "bundle"),
      (&request.manifest, &inputs.manifest, "manifest"),
    ];
    for (artifact, input, role) in selected {
      if *input != crate::runtime::delivery::delivery_artifact_input(request.operation_id, role, artifact) {
        return Err(candidate_proof_mismatch());
      }
    }
    let write = self.admit_write(request.operation_id).await?;
    let now = self.clock.now()?;
    validate_window(request, now)?;
    let read = |artifact: &FactoryArtifactReference| {
      self.reader.read_publication_input(ReadFactoryArtifact {
        project_id: request.candidate.exact().project_id(),
        artifact: artifact.clone(),
        maximum_bytes: total,
        observed_at: now,
        required_until: until,
      })
    };
    // Verify both retained objects before publishing either private handle.
    let bundle = read(&request.bundle).await?;
    let manifest = read(&request.manifest).await?;
    // The native capture envelope is provider-neutral. Bind both independently
    // verified objects to the composite domain candidate before either handle
    // becomes visible to the connector. A later coding cycle may have a parent
    // different from the original Work base; cumulative ancestry retains that base.
    let captured = octacity_protocol::CapturedChangeSetManifestV1::decode_canonical(manifest.bytes())
      .map_err(|_| candidate_proof_mismatch())?;
    if captured
      .candidate_digest(&request.manifest.content_digest().to_string())
      .map_err(|_| candidate_proof_mismatch())?
      != request.candidate.changeset_digest().to_string()
      || captured.candidate_revision != request.candidate.candidate_revision().as_str()
      || captured.bundle.sha256 != request.bundle.content_digest().to_string()
      || captured.bundle.size_bytes != request.bundle.encoded_size()
      || captured
        .cumulative_changes
        .as_ref()
        .is_none_or(|changes| changes.base_revision != request.candidate.exact().base_revision().as_str())
    {
      return Err(candidate_proof_mismatch());
    }
    validate_window(request, self.clock.now()?)?;
    let cancellation = CancellationToken::new();
    let _cancel_on_drop = cancellation.clone().drop_guard();
    // Dropping stage aborts a queued task. Running file I/O cannot be interrupted,
    // so check cancellation again before making each verified handle visible.
    for (input, artifact) in [(inputs.bundle.clone(), bundle), (inputs.manifest.clone(), manifest)] {
      let directory = directory.clone();
      let cancellation = cancellation.clone();
      let write = write.clone();
      #[cfg(test)]
      let before_input_sync = self.before_input_sync.clone();
      let existing = AbortOnDropHandle::new(tokio::task::spawn_blocking(move || {
        // The blocking task owns admission until the file operation really ends.
        let _write = write;
        if cancellation.is_cancelled() {
          return Err(ApplicationError::unavailable());
        }
        let directory = private_directory(&directory).map_err(|_| directory_unavailable())?;
        let path = directory.join(format!("{}.bin", hex::encode(Sha256::digest(&input.handle))));
        match std::fs::symlink_metadata(&path) {
          Ok(_) => return Ok(Some((path, input.size_bytes, artifact))),
          Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
          Err(_) => return Err(directory_unavailable()),
        }
        let mut temporary = tempfile::NamedTempFile::new_in(&directory).map_err(|_| directory_unavailable())?;
        temporary
          .write_all(artifact.bytes())
          .map_err(|_| directory_unavailable())?;
        #[cfg(test)]
        if let Some(before_input_sync) = before_input_sync {
          before_input_sync();
        }
        temporary.as_file().sync_all().map_err(|_| directory_unavailable())?;
        if cancellation.is_cancelled() {
          return Err(ApplicationError::unavailable());
        }
        match temporary.persist_noclobber(&path) {
          Ok(_) => Ok(None),
          Err(error) if error.error.kind() == std::io::ErrorKind::AlreadyExists => {
            Ok(Some((path, input.size_bytes, artifact)))
          }
          Err(_) => Err(directory_unavailable()),
        }
      }))
      .await
      .map_err(|_| ApplicationError::unavailable())??;
      if let Some((path, size, artifact)) = existing {
        let retained = private_file::read(&path, size).await.map_err(|error| match error {
          PrivateFileError::TooLarge => candidate_proof_mismatch(),
          _ => directory_unavailable(),
        })?;
        if retained.as_slice() != artifact.bytes() {
          return Err(candidate_proof_mismatch());
        }
      }
    }
    Ok(())
  }
}

fn preparation_failed(failure: FactoryPublicationPreparationFailure) -> ApplicationError {
  ApplicationError::PublicationBeforeWrite(Box::new(
    FlowResultRejection::PublicationPreparationFailed { failure }.into(),
  ))
}

fn directory_unavailable() -> ApplicationError {
  preparation_failed(FactoryPublicationPreparationFailure::DirectoryUnavailable)
}

fn candidate_proof_mismatch() -> ApplicationError {
  ApplicationError::PublicationRejected(FactoryPublicationRejection::CandidateProofMismatch)
}

fn validate_window(
  request: &FactoryCandidatePublicationRequest,
  now: octacity_server_domain::Timestamp,
) -> Result<(), ApplicationError> {
  if now < request.started_at
    || now >= request.deadline.min(request.authority_expires_at)
    || u64::try_from(now.unix_millis() - request.started_at.unix_millis()).map_err(|_| ApplicationError::invalid())?
      >= request.budget.max_elapsed_millis()
  {
    return Err(ApplicationError::invalid());
  }
  Ok(())
}

fn private_directory(path: &Path) -> Result<PathBuf, ApplicationError> {
  if !path.is_absolute() {
    return Err(ApplicationError::invalid());
  }
  let metadata = std::fs::symlink_metadata(path).map_err(|_| ApplicationError::invalid())?;
  if !metadata.file_type().is_dir() {
    return Err(ApplicationError::invalid());
  }
  #[cfg(unix)]
  {
    use std::os::unix::fs::MetadataExt as _;
    if metadata.mode() & 0o077 != 0 || metadata.uid() != rustix::process::geteuid().as_raw() {
      return Err(ApplicationError::invalid());
    }
    path.canonicalize().map_err(|_| ApplicationError::invalid())
  }
  #[cfg(not(unix))]
  {
    Err(ApplicationError::invalid())
  }
}
