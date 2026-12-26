use std::{
  sync::atomic::{AtomicU64, Ordering},
  time::{Duration, Instant},
};

use aws_sdk_s3::{error::ProvideErrorMetadata as _, primitives::ByteStream, types::MetadataDirective};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octacity_artifact_store::{ArtifactStoreError, ArtifactStoreOperation};
use sha2::{Digest as _, Sha256};
use thiserror::Error;

use super::artifact::RETIRED_COMPILER_INPUT;
use super::{S3ArtifactStore, SHA256_METADATA, SIZE_METADATA};

pub(super) const COMPILER_PROBE_BYTES: &[u8] = b"probe";

#[derive(Debug, Default)]
pub(super) struct CapabilityState {
  qualified: tokio::sync::Mutex<Option<Qualification>>,
  generation: AtomicU64,
}

#[derive(Clone, Copy, Debug)]
struct Qualification {
  at: Instant,
  generation: u64,
}

impl Qualification {
  fn is_current(self, generation: u64, interval: Duration) -> bool {
    self.generation == generation && self.at.elapsed() < interval
  }
}

impl CapabilityState {
  pub(super) fn invalidate(&self) {
    // A probe that started before this failure can only publish its old
    // generation. Callers need not wait for its network requests to finish.
    self.generation.fetch_add(1, Ordering::AcqRel);
  }

  fn generation(&self) -> u64 {
    self.generation.load(Ordering::Acquire)
  }

  #[cfg(test)]
  pub(super) async fn qualify_at(&self, at: Instant) {
    *self.qualified.lock().await = Some(Qualification {
      at,
      generation: self.generation(),
    });
  }

  #[cfg(test)]
  pub(super) async fn is_qualified(&self, interval: Duration) -> bool {
    self
      .qualified
      .lock()
      .await
      .is_some_and(|proof| proof.is_current(self.generation(), interval))
  }
}

/// Safe classification returned by the object-store readiness check.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum S3ArtifactStoreHealthError {
  /// The object store did not answer before the configured operation deadline.
  #[error("S3 health check timed out")]
  TimedOut,
  /// The configured identity could not complete the required object lifecycle.
  #[error("S3 capability health check failed")]
  Unavailable,
}

impl S3ArtifactStore {
  /// Verifies object availability and periodically revalidates the ordinary
  /// artifact operations. Compiler inputs qualify conditional writes separately.
  ///
  /// A full qualification creates a process-unique zero-byte marker and proves
  /// PUT, GET, COPY, GET, and DELETE. Checks before the configured
  /// requalification deadline issue `HeadObject` for that marker, which avoids
  /// requiring bucket-list permission. Failed artifact operations and failed
  /// probes invalidate the qualification.
  pub async fn health_check(&self) -> Result<(), S3ArtifactStoreHealthError> {
    match tokio::time::timeout(self.operation_timeout, self.check_health()).await {
      Ok(result) => result,
      Err(_) => {
        self.artifact_capabilities.invalidate();
        Err(S3ArtifactStoreHealthError::TimedOut)
      }
    }
  }

  async fn check_health(&self) -> Result<(), S3ArtifactStoreHealthError> {
    let capabilities = &self.artifact_capabilities;
    let mut qualified = capabilities.qualified.lock().await;
    let generation = capabilities.generation();
    let requires_full_probe =
      !qualified.is_some_and(|proof| proof.is_current(generation, self.capability_recheck_interval));
    let result = if requires_full_probe {
      self.probe_capabilities().await
    } else {
      self.probe_availability().await
    };
    match result {
      Ok(()) => {
        if requires_full_probe {
          *qualified = Some(Qualification {
            at: Instant::now(),
            generation,
          });
        }
        Ok(())
      }
      Err(error) => {
        *qualified = None;
        Err(error)
      }
    }
  }

  /// Qualifies the conditional writes required to publish and retire private compiler inputs.
  /// Uses its own cached result and leaves ordinary artifact health independent.
  pub async fn compiler_input_health(&self) -> Result<(), S3ArtifactStoreHealthError> {
    match tokio::time::timeout(self.operation_timeout, self.check_compiler_fence()).await {
      Ok(result) => result,
      Err(_) => {
        self.compiler_capabilities.invalidate();
        Err(S3ArtifactStoreHealthError::TimedOut)
      }
    }
  }

  pub(super) async fn require_compiler_fence(
    &self,
    operation: ArtifactStoreOperation,
  ) -> Result<(), ArtifactStoreError> {
    self
      .check_compiler_fence()
      .await
      .map_err(|_| ArtifactStoreError::Backend { operation })
  }

  async fn check_compiler_fence(&self) -> Result<(), S3ArtifactStoreHealthError> {
    let capabilities = &self.compiler_capabilities;
    let mut qualified = capabilities.qualified.lock().await;
    let generation = capabilities.generation();
    if !qualified.is_some_and(|proof| proof.is_current(generation, self.capability_recheck_interval)) {
      *qualified = None;
      let key = self.published_key(&self.compiler_probe);
      let result = self.probe_compiler_fence(&key).await;
      let cleanup = self.delete_probe(&key).await;
      result.and(cleanup)?;
      *qualified = Some(Qualification {
        at: Instant::now(),
        generation,
      });
    }
    Ok(())
  }

  async fn probe_compiler_fence(&self, key: &str) -> Result<(), S3ArtifactStoreHealthError> {
    use S3ArtifactStoreHealthError::Unavailable;
    let publish = || self.verified_create(key, &self.compiler_probe, COMPILER_PROBE_BYTES.to_vec());
    let payload = publish().send().await.map_err(|_| Unavailable)?;
    let payload_etag = payload.e_tag().ok_or(Unavailable)?;
    let marker = self
      .compiler_retirement_marker(key)
      .send()
      .await
      .map_err(|_| Unavailable)?;
    let etag = marker.e_tag().filter(|etag| *etag != payload_etag).ok_or(Unavailable)?;
    let write = publish().send().await;
    if !write.is_err_and(|error| error.as_service_error().and_then(|error| error.code()) == Some("PreconditionFailed"))
    {
      return Err(Unavailable);
    }
    let stored = self
      .client
      .head_object()
      .bucket(&self.bucket)
      .key(key)
      .send()
      .await
      .map_err(|_| Unavailable)?;
    if stored.e_tag() != Some(etag)
      || stored.content_length() != Some(0)
      || stored
        .metadata()
        .and_then(|metadata| metadata.get(RETIRED_COMPILER_INPUT))
        .map(String::as_str)
        != Some("true")
    {
      return Err(Unavailable);
    }
    self
      .delete_pending(&self.compiler_probe, ArtifactStoreOperation::Delete)
      .await
      .map_err(|_| Unavailable)
  }

  async fn probe_availability(&self) -> Result<(), S3ArtifactStoreHealthError> {
    self
      .client
      .head_object()
      .bucket(&self.bucket)
      .key(self.health_probe_source_key())
      .send()
      .await
      .map_err(|_| S3ArtifactStoreHealthError::Unavailable)?;
    Ok(())
  }

  async fn probe_capabilities(&self) -> Result<(), S3ArtifactStoreHealthError> {
    let source = self.health_probe_source_key();
    let copy = format!("{}/copy", self.health_probe_prefix);
    let empty_digest = Sha256::digest([]);
    let checksum = STANDARD.encode(empty_digest);
    let digest = hex::encode(empty_digest);
    self
      .client
      .put_object()
      .bucket(&self.bucket)
      .key(&source)
      .content_length(0)
      .content_type("application/octet-stream")
      .checksum_sha256(&checksum)
      .metadata(SHA256_METADATA, &digest)
      .metadata(SIZE_METADATA, "0")
      .body(ByteStream::from_static(b""))
      .send()
      .await
      .map_err(|_| S3ArtifactStoreHealthError::Unavailable)?;

    let result = async {
      self.read_probe(&source).await?;
      self
        .client
        .copy_object()
        .bucket(&self.bucket)
        .key(&copy)
        .copy_source(format!("{}/{source}", self.bucket))
        .content_type("application/octet-stream")
        .metadata(SHA256_METADATA, &digest)
        .metadata(SIZE_METADATA, "0")
        .metadata_directive(MetadataDirective::Replace)
        .send()
        .await
        .map_err(|_| S3ArtifactStoreHealthError::Unavailable)?;
      self.read_probe(&copy).await?;
      self.delete_probe(&copy).await
    }
    .await;

    if result.is_err() {
      // Cleanup is best effort on failure; the original capability failure is
      // what readiness must report. Lifecycle policy removes any leftovers.
      let _ = self.delete_probe(&copy).await;
      let _ = self.delete_probe(&source).await;
    }
    result
  }

  fn health_probe_source_key(&self) -> String {
    format!("{}/source", self.health_probe_prefix)
  }

  async fn read_probe(&self, key: &str) -> Result<(), S3ArtifactStoreHealthError> {
    let object = self
      .client
      .get_object()
      .bucket(&self.bucket)
      .key(key)
      .send()
      .await
      .map_err(|_| S3ArtifactStoreHealthError::Unavailable)?;
    let bytes = object
      .body
      .collect()
      .await
      .map_err(|_| S3ArtifactStoreHealthError::Unavailable)?;
    if bytes.into_bytes().is_empty() {
      Ok(())
    } else {
      Err(S3ArtifactStoreHealthError::Unavailable)
    }
  }

  async fn delete_probe(&self, key: &str) -> Result<(), S3ArtifactStoreHealthError> {
    self
      .client
      .delete_object()
      .bucket(&self.bucket)
      .key(key)
      .send()
      .await
      .map_err(|_| S3ArtifactStoreHealthError::Unavailable)?;
    Ok(())
  }
}
