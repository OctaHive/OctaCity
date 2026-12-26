use std::{future::Future, time::Duration};

use async_trait::async_trait;
use aws_sdk_s3::{
  error::SdkError,
  operation::{head_object::HeadObjectError, put_object::builders::PutObjectFluentBuilder},
  presigning::PresigningConfig,
  types::ChecksumMode,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octacity_artifact_store::{
  ArtifactIntegrityError, ArtifactObject, ArtifactStore, ArtifactStoreError, ArtifactStoreOperation,
  DownloadAuthorization, InvalidArtifactStoreRequest, UploadAuthorization,
};
use sha2::{Digest as _, Sha256};

use super::health::CapabilityState;
use super::{MAX_PRESIGNED_LIFETIME, MAX_SINGLE_OBJECT_BYTES, S3ArtifactStore, SHA256_METADATA, SIZE_METADATA};

pub(super) const RETIRED_COMPILER_INPUT: &str = "octacity-retired-compiler-input";

impl S3ArtifactStore {
  pub(super) fn compiler_retirement_marker(&self, key: &str) -> PutObjectFluentBuilder {
    self
      .client
      .put_object()
      .bucket(&self.bucket)
      .key(key)
      .content_length(0)
      .metadata(RETIRED_COMPILER_INPUT, "true")
  }

  pub(super) async fn verified_etag(
    &self,
    key: &str,
    object: &ArtifactObject,
    operation: ArtifactStoreOperation,
  ) -> Result<String, ArtifactStoreError> {
    let expected_checksum = STANDARD.encode(object.sha256_bytes());
    let head = self
      .client
      .head_object()
      .bucket(&self.bucket)
      .key(key)
      .checksum_mode(ChecksumMode::Enabled)
      .send()
      .await
      .map_err(|source| map_head_error(source, operation))?;
    if head
      .metadata()
      .is_some_and(|metadata| metadata.contains_key(RETIRED_COMPILER_INPUT))
    {
      return Err(ArtifactStoreError::NotFound);
    }
    let head_etag = head
      .e_tag()
      .ok_or(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::MissingGeneration,
      })?
      .to_owned();
    if head.content_length() != Some(object.size_bytes() as i64) {
      return Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::SizeMismatch,
      });
    }
    match head.checksum_sha256() {
      Some(checksum) if checksum == expected_checksum => Ok(head_etag),
      Some(_) => Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::DigestMismatch,
      }),
      None => {
        self.verify_body(key, &head_etag, object, operation).await?;
        Ok(head_etag)
      }
    }
  }

  /// Verifies one immutable object generation without buffering it in memory.
  ///
  /// Some compatible stores enforce the checksum supplied on PUT but omit it
  /// from HEAD. The conditional GET binds this fallback to the inspected
  /// generation, and the byte count rejects oversized responses early.
  async fn verify_body(
    &self,
    key: &str,
    etag: &str,
    object: &ArtifactObject,
    operation: ArtifactStoreOperation,
  ) -> Result<(), ArtifactStoreError> {
    let response = self
      .client
      .get_object()
      .bucket(&self.bucket)
      .key(key)
      .if_match(etag)
      .send()
      .await
      .map_err(|source| backend(operation, source))?;
    let mut body = response.body;
    let mut verifier = BodyVerifier::new(object);
    while let Some(chunk) = body.next().await {
      let chunk = chunk.map_err(|source| backend(operation, source))?;
      verifier.update(&chunk)?;
    }
    verifier.finish()
  }

  pub(super) async fn within_operation<T>(
    &self,
    operation: ArtifactStoreOperation,
    future: impl Future<Output = Result<T, ArtifactStoreError>>,
  ) -> Result<T, ArtifactStoreError> {
    self
      .within_capability_operation(&self.artifact_capabilities, operation, future)
      .await
  }

  async fn within_capability_operation<T>(
    &self,
    capabilities: &CapabilityState,
    operation: ArtifactStoreOperation,
    future: impl Future<Output = Result<T, ArtifactStoreError>>,
  ) -> Result<T, ArtifactStoreError> {
    let result = match tokio::time::timeout(self.operation_timeout, future).await {
      Ok(result) => result,
      Err(_) => Err(ArtifactStoreError::TimedOut { operation }),
    };
    if matches!(
      result,
      Err(ArtifactStoreError::Backend { .. } | ArtifactStoreError::TimedOut { .. })
    ) {
      capabilities.invalidate();
    }
    result
  }

  async fn published_is_valid(
    &self,
    object: &ArtifactObject,
    operation: ArtifactStoreOperation,
  ) -> Result<bool, ArtifactStoreError> {
    let response = match self
      .client
      .head_object()
      .bucket(&self.bucket)
      .key(self.published_key(object))
      .send()
      .await
    {
      Ok(response) => response,
      Err(error) => match map_head_error(error, operation) {
        ArtifactStoreError::NotFound => return Ok(false),
        error => return Err(error),
      },
    };
    let metadata = response.metadata();
    let expected_size = object.size_bytes().to_string();
    if response.content_length() != Some(object.size_bytes() as i64)
      || metadata
        .and_then(|values| values.get(SHA256_METADATA))
        .map(String::as_str)
        != Some(object.sha256())
      || metadata
        .and_then(|values| values.get(SIZE_METADATA))
        .map(String::as_str)
        != Some(expected_size.as_str())
    {
      Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::PublishedMetadataMismatch,
      })
    } else {
      Ok(true)
    }
  }

  pub(super) async fn delete_pending(
    &self,
    object: &ArtifactObject,
    operation: ArtifactStoreOperation,
  ) -> Result<(), ArtifactStoreError> {
    self
      .client
      .delete_object()
      .bucket(&self.bucket)
      .key(self.pending_key(object))
      .send()
      .await
      .map_err(|source| backend(operation, source))?;
    Ok(())
  }

  pub(super) fn verified_create(&self, key: &str, object: &ArtifactObject, bytes: Vec<u8>) -> PutObjectFluentBuilder {
    self
      .client
      .put_object()
      .bucket(&self.bucket)
      .key(key)
      .if_none_match("*")
      .content_length(object.size_bytes() as i64)
      .content_type(object.content_type())
      .checksum_sha256(STANDARD.encode(object.sha256_bytes()))
      .metadata(SHA256_METADATA, object.sha256())
      .metadata(SIZE_METADATA, object.size_bytes().to_string())
      .body(aws_sdk_s3::primitives::ByteStream::from(bytes))
  }

  async fn put_verified_if_absent(
    &self,
    key: &str,
    object: &ArtifactObject,
    bytes: Vec<u8>,
    operation: ArtifactStoreOperation,
  ) -> Result<(), ArtifactStoreError> {
    let result = self.verified_create(key, object, bytes).send().await;
    match result {
      Ok(_) => Ok(()),
      Err(error) if super::immutable::is_conditional_conflict(&error) => Ok(()),
      Err(error) => Err(backend(operation, error)),
    }
  }
}

/// Incremental verifier shared by the network fallback and deterministic unit
/// tests. It rejects excess bytes immediately and accepts a stream only after
/// both its final length and digest match the server-authorized object.
pub(super) struct BodyVerifier {
  expected_size: u64,
  expected_sha256: [u8; 32],
  bytes: u64,
  digest: Sha256,
}

impl BodyVerifier {
  pub(super) fn new(object: &ArtifactObject) -> Self {
    Self {
      expected_size: object.size_bytes(),
      expected_sha256: object.sha256_bytes(),
      bytes: 0,
      digest: Sha256::new(),
    }
  }

  pub(super) fn update(&mut self, chunk: &[u8]) -> Result<(), ArtifactStoreError> {
    self.bytes = self
      .bytes
      .checked_add(chunk.len() as u64)
      .ok_or(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::SizeOverflow,
      })?;
    if self.bytes > self.expected_size {
      return Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::SizeMismatch,
      });
    }
    self.digest.update(chunk);
    Ok(())
  }

  pub(super) fn finish(self) -> Result<(), ArtifactStoreError> {
    if self.bytes != self.expected_size || self.digest.finalize().as_slice() != self.expected_sha256 {
      return Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::BodyMismatch,
      });
    }
    Ok(())
  }
}

#[async_trait]
impl ArtifactStore for S3ArtifactStore {
  async fn authorize_upload(
    &self,
    object: &ArtifactObject,
    expires_in: Duration,
  ) -> Result<UploadAuthorization, ArtifactStoreError> {
    self
      .within_operation(ArtifactStoreOperation::AuthorizeUpload, async {
        validate_s3_object(object)?;
        let presigning = presigning(expires_in, ArtifactStoreOperation::AuthorizeUpload)?;
        let checksum = STANDARD.encode(object.sha256_bytes());
        let request = self
          .client
          .put_object()
          .bucket(&self.bucket)
          .key(self.pending_key(object))
          .content_length(object.size_bytes() as i64)
          .content_type(object.content_type())
          .checksum_sha256(checksum)
          .metadata(SHA256_METADATA, object.sha256())
          .metadata(SIZE_METADATA, object.size_bytes().to_string())
          .presigned(presigning)
          .await
          .map_err(|source| backend(ArtifactStoreOperation::AuthorizeUpload, source))?;
        let required_headers = request
          .headers()
          .filter(|(name, _)| !name.eq_ignore_ascii_case("host") && !name.eq_ignore_ascii_case("content-length"))
          .map(|(name, value)| (name.to_owned(), value.to_owned()))
          .collect();
        Ok(UploadAuthorization {
          url: request.uri().to_owned(),
          required_headers,
          expires_in,
        })
      })
      .await
  }

  async fn complete_upload(&self, object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    self
      .within_operation(ArtifactStoreOperation::CompleteUpload, async {
        validate_s3_object(object)?;
        // A retry may observe publication from an earlier request whose
        // response was lost. Re-verify its bytes before accepting the replay.
        match self
          .verified_etag(
            &self.published_key(object),
            object,
            ArtifactStoreOperation::CompleteUpload,
          )
          .await
        {
          Ok(_) => {
            self
              .delete_pending(object, ArtifactStoreOperation::CompleteUpload)
              .await?;
            return Ok(());
          }
          Err(ArtifactStoreError::NotFound) => {}
          Err(error) => return Err(error),
        }
        let pending = self.pending_key(object);
        let etag = self
          .verified_etag(&pending, object, ArtifactStoreOperation::CompleteUpload)
          .await?;
        self
          .client
          .copy_object()
          .bucket(&self.bucket)
          .key(self.published_key(object))
          .copy_source(format!("{}/{pending}", self.bucket))
          .copy_source_if_match(etag)
          .content_type(object.content_type())
          .metadata(SHA256_METADATA, object.sha256())
          .metadata(SIZE_METADATA, object.size_bytes().to_string())
          .metadata_directive(aws_sdk_s3::types::MetadataDirective::Replace)
          .send()
          .await
          .map_err(|source| backend(ArtifactStoreOperation::CompleteUpload, source))?;
        if !self
          .published_is_valid(object, ArtifactStoreOperation::CompleteUpload)
          .await?
        {
          return Err(ArtifactStoreError::Integrity {
            reason: ArtifactIntegrityError::PublicationMismatch,
          });
        }
        self
          .delete_pending(object, ArtifactStoreOperation::CompleteUpload)
          .await
      })
      .await
  }

  async fn verify_published(&self, object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    self
      .within_operation(ArtifactStoreOperation::VerifyPublished, async {
        validate_s3_object(object)?;
        self
          .verified_etag(
            &self.published_key(object),
            object,
            ArtifactStoreOperation::VerifyPublished,
          )
          .await?;
        Ok(())
      })
      .await
  }

  async fn authorize_download(
    &self,
    object: &ArtifactObject,
    expires_in: Duration,
  ) -> Result<DownloadAuthorization, ArtifactStoreError> {
    self
      .within_operation(ArtifactStoreOperation::AuthorizeDownload, async {
        validate_s3_object(object)?;
        self
          .verified_etag(
            &self.published_key(object),
            object,
            ArtifactStoreOperation::AuthorizeDownload,
          )
          .await?;
        let request = self
          .client
          .get_object()
          .bucket(&self.bucket)
          .key(self.published_key(object))
          .response_content_type(object.content_type())
          .presigned(presigning(expires_in, ArtifactStoreOperation::AuthorizeDownload)?)
          .await
          .map_err(|source| backend(ArtifactStoreOperation::AuthorizeDownload, source))?;
        Ok(DownloadAuthorization {
          url: request.uri().to_owned(),
          expires_in,
        })
      })
      .await
  }

  async fn delete(&self, object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    self
      .within_operation(ArtifactStoreOperation::Delete, async {
        validate_s3_object(object)?;
        self.delete_pending(object, ArtifactStoreOperation::Delete).await?;
        self
          .client
          .delete_object()
          .bucket(&self.bucket)
          .key(self.published_key(object))
          .send()
          .await
          .map_err(|source| backend(ArtifactStoreOperation::Delete, source))?;
        Ok(())
      })
      .await
  }

  async fn retire_compiler_input(&self, object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    let operation = ArtifactStoreOperation::Delete;
    self
      .within_capability_operation(&self.compiler_capabilities, operation, async {
        validate_s3_object(object)?;
        self.require_compiler_fence(operation).await?;
        // Keep the address occupied so even a PUT accepted before this call
        // cannot restore its payload after retirement.
        self
          .compiler_retirement_marker(&self.published_key(object))
          .send()
          .await
          .map_err(|source| backend(operation, source))?;
        // Older compiler inputs used the normal staging path.
        self.delete_pending(object, operation).await
      })
      .await
  }
}

#[async_trait]
impl octacity_artifact_store::ArtifactByteReader for S3ArtifactStore {
  async fn read_published(&self, object: &ArtifactObject, maximum_bytes: u64) -> Result<Vec<u8>, ArtifactStoreError> {
    if maximum_bytes > octacity_artifact_store::MAX_ARTIFACT_READ_BYTES || object.size_bytes() > maximum_bytes {
      return Err(ArtifactStoreError::Invalid {
        reason: InvalidArtifactStoreRequest::UnsupportedObjectSize,
      });
    }
    let operation = ArtifactStoreOperation::ReadPublished;
    self
      .within_operation(operation, async {
        let key = self.published_key(object);
        let generation = self.verified_etag(&key, object, operation).await?;
        let response = self
          .client
          .get_object()
          .bucket(&self.bucket)
          .key(key)
          .if_match(generation)
          .send()
          .await
          .map_err(|error| backend(operation, error))?;
        let mut body = response.body;
        let mut verifier = BodyVerifier::new(object);
        let mut bytes = Vec::new();
        while let Some(chunk) = body.next().await {
          let chunk = chunk.map_err(|error| backend(operation, error))?;
          verifier.update(&chunk)?;
          bytes.extend_from_slice(&chunk);
        }
        verifier.finish()?;
        Ok(bytes)
      })
      .await
  }
}

fn validate_s3_object(object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
  if object.size_bytes() > MAX_SINGLE_OBJECT_BYTES {
    return Err(ArtifactStoreError::Invalid {
      reason: InvalidArtifactStoreRequest::UnsupportedObjectSize,
    });
  }
  Ok(())
}

fn presigning(expires_in: Duration, operation: ArtifactStoreOperation) -> Result<PresigningConfig, ArtifactStoreError> {
  if expires_in.is_zero() || expires_in > MAX_PRESIGNED_LIFETIME {
    return Err(ArtifactStoreError::Invalid {
      reason: InvalidArtifactStoreRequest::InvalidAuthorizationLifetime,
    });
  }
  PresigningConfig::expires_in(expires_in).map_err(|source| backend(operation, source))
}

fn map_head_error(error: SdkError<HeadObjectError>, operation: ArtifactStoreOperation) -> ArtifactStoreError {
  if error.as_service_error().is_some_and(HeadObjectError::is_not_found) {
    ArtifactStoreError::NotFound
  } else {
    backend(operation, error)
  }
}

pub(super) fn backend(operation: ArtifactStoreOperation, _source: impl std::error::Error) -> ArtifactStoreError {
  ArtifactStoreError::Backend { operation }
}

#[async_trait]
impl octacity_artifact_store::ArtifactBytePublisher for S3ArtifactStore {
  async fn publish_verified(&self, object: &ArtifactObject, bytes: Vec<u8>) -> Result<(), ArtifactStoreError> {
    let operation = ArtifactStoreOperation::PublishVerified;
    verify_publisher_input(object, &bytes)?;
    self
      .within_operation(operation, async {
        match self.verified_etag(&self.published_key(object), object, operation).await {
          Ok(_) => return Ok(()),
          Err(ArtifactStoreError::NotFound) => {}
          Err(error) => return Err(error),
        }
        self
          .put_verified_if_absent(&self.pending_key(object), object, bytes, operation)
          .await?;
        // Both a fresh PUT and an ambiguous/competing PUT are verified against
        // one frozen generation by the existing idempotent publication boundary.
        self.complete_upload(object).await
      })
      .await
  }

  async fn publish_compiler_input(&self, object: &ArtifactObject, bytes: Vec<u8>) -> Result<(), ArtifactStoreError> {
    let operation = ArtifactStoreOperation::PublishVerified;
    verify_publisher_input(object, &bytes)?;
    self
      .within_capability_operation(&self.compiler_capabilities, operation, async {
        self.require_compiler_fence(operation).await?;
        let key = self.published_key(object);
        // One destination-side conditional PUT excludes retirement even when
        // the application timed out and S3 is still processing the request.
        self.put_verified_if_absent(&key, object, bytes, operation).await?;
        self.verified_etag(&key, object, operation).await.map(|_| ())
      })
      .await
  }
}

fn verify_publisher_input(object: &ArtifactObject, bytes: &[u8]) -> Result<(), ArtifactStoreError> {
  if object.size_bytes() > octacity_artifact_store::MAX_ARTIFACT_READ_BYTES {
    return Err(ArtifactStoreError::Invalid {
      reason: InvalidArtifactStoreRequest::UnsupportedObjectSize,
    });
  }
  let mut verifier = BodyVerifier::new(object);
  verifier.update(bytes)?;
  verifier.finish()
}
