//! Trusted retained-input reads from Build, Source and Project publication authorities.
use crate::{ApplicationError, VerifiedFactoryArtifact};
use octacity_artifact_store::{
  ArtifactByteReader, ArtifactIntegrityError, ArtifactObject, ArtifactStoreError, MAX_ARTIFACT_READ_BYTES,
};
use octacity_server_domain::{ProjectId, Timestamp};
use octacity_server_factory::{FactoryArtifactReference, FactoryDigest};
use octacity_server_store::{
  ArtifactRecord, ArtifactRecordStore, ArtifactUploadRecord, BuildOrigin, BuildQueryStore, SourceArtifactQueryStore,
};
use std::sync::Arc;

/// Exclusive end of a read that only needs the artifact to be live at observation time.
pub(crate) fn retained_read_end(observed_at: Timestamp) -> Result<Timestamp, ApplicationError> {
  Timestamp::from_unix_millis(observed_at.unix_millis() + 1).map_err(|_| ApplicationError::invalid())
}

/// Explicit immutable selection; control dependencies do not grant Artifact access.
#[derive(Clone)]
pub struct ReadFactoryArtifact {
  /// Project that must own the producing ordinary Build.
  pub project_id: ProjectId,
  /// Exact logical identity, content digest and byte size.
  pub artifact: FactoryArtifactReference,
  /// Remaining caller-owned input byte ceiling, within the hard reader bound.
  pub maximum_bytes: u64,
  /// Trusted time used to reject expired or future publications.
  pub observed_at: Timestamp,
  /// Exclusive end of the requested read window that retention must cover.
  pub required_until: Timestamp,
}

pub(crate) enum ArtifactReadError {
  Selection(ApplicationError),
  NotRetained,
  Integrity,
  Storage(ArtifactStoreError),
}
impl ArtifactReadError {
  /// Only definitive failures become a preparation receipt. Backend outages remain retryable.
  pub(crate) fn environment_failure(&self) -> Option<octacity_server_factory::FlowPreparationFailure> {
    use octacity_server_factory::FlowPreparationFailure::*;
    Some(match self {
      Self::NotRetained | Self::Storage(ArtifactStoreError::NotFound) => DependencyDownloadUnavailable,
      Self::Integrity | Self::Storage(ArtifactStoreError::Integrity { .. }) => DependencyIntegrityMismatch,
      Self::Storage(ArtifactStoreError::TimedOut { .. }) => DependencyPreparationTimeout,
      Self::Storage(ArtifactStoreError::Invalid { .. }) => DependencyResourceLimit,
      Self::Selection(error) => match error.classification() {
        crate::ApplicationFailure::NotFound => DependencyDownloadUnavailable,
        crate::ApplicationFailure::Invalid => DependencyManifestInvalid,
        _ => return None,
      },
      Self::Storage(ArtifactStoreError::Backend { .. }) => return None,
    })
  }
}
/// Published metadata and verified bytes; construction remains inside the reader.
pub struct FactoryRetainedArtifact {
  record: ArtifactRecord,
  verified: VerifiedFactoryArtifact,
}
impl FactoryRetainedArtifact {
  /// Immutable publication metadata used for provenance and retention checks.
  pub const fn record(&self) -> &ArtifactRecord {
    &self.record
  }
  /// Exact bounded bytes. Callers must never include them in diagnostics.
  pub fn bytes(&self) -> &[u8] {
    &self.verified.bytes
  }
}
/// Private context input with verified bytes and exact publication provenance.
pub struct FactoryRetainedInput {
  bytes: Vec<u8>,
  provenance_digest: FactoryDigest,
  retained_until: Timestamp,
}
impl FactoryRetainedInput {
  /// Exact private bytes, never diagnostics or routing authority.
  pub fn bytes(&self) -> &[u8] {
    &self.bytes
  }
  /// Original publication identity, distinct for source preparation and Build output.
  pub const fn provenance_digest(&self) -> FactoryDigest {
    self.provenance_digest
  }
  /// Exclusive end of verified retention coverage for these exact private bytes.
  pub const fn retained_until(&self) -> Timestamp {
    self.retained_until
  }
}
/// Reads selected inputs without presigned URLs, provider payloads or repository workspaces.
pub struct FactoryArtifactReader<A, S, B> {
  artifacts: Arc<A>,
  builds: Arc<S>,
  bytes: Arc<B>,
  source_inputs: Option<Arc<dyn SourceArtifactQueryStore>>,
  project_inputs: Option<Arc<dyn octacity_server_store::ProjectInputQueryStore>>,
}
impl<A: ArtifactRecordStore, S: BuildQueryStore, B: ArtifactByteReader> FactoryArtifactReader<A, S, B> {
  /// Uses authoritative logical publication, ordinary Build ownership and bounded byte ports.
  pub fn new(artifacts: Arc<A>, builds: Arc<S>, bytes: Arc<B>) -> Self {
    Self {
      artifacts,
      builds,
      bytes,
      source_inputs: None,
      project_inputs: None,
    }
  }
  /// Installs private source input reads without granting produced-output provenance.
  pub fn with_source_inputs(mut self, store: Arc<dyn SourceArtifactQueryStore>) -> Self {
    self.source_inputs = Some(store);
    self
  }
  /// Installs Project-owned private text without granting produced-output provenance.
  pub fn with_project_inputs(mut self, store: Arc<dyn octacity_server_store::ProjectInputQueryStore>) -> Self {
    self.project_inputs = Some(store);
    self
  }
  /// Reads explicit context data from its authoritative publication owner.
  pub async fn read_input(&self, request: ReadFactoryArtifact) -> Result<FactoryRetainedInput, ApplicationError> {
    self.read_input_with_policy(request, ArtifactReadPolicy::Trusted).await
  }

  /// Recovers context provenance for evidence pinned by the original Build publication.
  pub(super) async fn read_retained_build_input(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<FactoryRetainedInput, ApplicationError> {
    self
      .read_build_input(request, ArtifactReadPolicy::RetainedEvidence)
      .await
  }

  async fn read_input_with_policy(
    &self,
    request: ReadFactoryArtifact,
    policy: ArtifactReadPolicy,
  ) -> Result<FactoryRetainedInput, ApplicationError> {
    if let Some(store) = &self.source_inputs
      && let Some(source) = store
        .source_artifact(request.project_id, request.artifact.artifact_id())
        .await?
    {
      let provenance = serde_json::to_vec(&source).map_err(|_| ApplicationError::invalid())?;
      let digest = FactoryDigest::sha256("octacity.factory.source-input-provenance.v1", &[&provenance]);
      return read_private_input(
        self.bytes.as_ref(),
        &request,
        source.project_id,
        &source.object,
        source.published_at,
        source.expires_at,
        digest,
      )
      .await;
    }
    if let Some(store) = &self.project_inputs
      && let Some(input) = store
        .project_input_artifact(request.project_id, request.artifact.artifact_id())
        .await?
    {
      return read_project_input_object(self.bytes.as_ref(), &request, input).await;
    }
    self.read_build_input(request, policy).await
  }

  async fn read_build_input(
    &self,
    request: ReadFactoryArtifact,
    policy: ArtifactReadPolicy,
  ) -> Result<FactoryRetainedInput, ApplicationError> {
    let retained = self.read_with_policy(request, policy).await?;
    let retained_until = retained.record().identity().retention.delete_after().unwrap_or(
      Timestamp::from_unix_millis(octacity_server_domain::MAX_TIMESTAMP_MILLIS)
        .map_err(|_| ApplicationError::invalid())?,
    );
    let provenance = serde_json::to_vec(retained.record().identity()).map_err(|_| ApplicationError::invalid())?;
    Ok(FactoryRetainedInput {
      bytes: retained.bytes().to_vec(),
      provenance_digest: FactoryDigest::sha256("octacity.factory.artifact-context-provenance.v1", &[&provenance]),
      retained_until,
    })
  }
  /// Verifies selection and retention before any protected bytes are read.
  pub async fn read(&self, request: ReadFactoryArtifact) -> Result<FactoryRetainedArtifact, ApplicationError> {
    self.read_with_policy(request, ArtifactReadPolicy::Trusted).await
  }

  /// Reads a pinned publication input, keeping a proven content mismatch distinct from a backend outage.
  pub async fn read_publication_input(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<FactoryRetainedArtifact, ApplicationError> {
    self.read_with_policy(request, ArtifactReadPolicy::Publication).await
  }

  /// Reads pinned historical evidence. Definitive storage failures are invalid
  /// evidence, while transient reads remain retryable.
  pub(crate) async fn read_retained_evidence(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<FactoryRetainedArtifact, ApplicationError> {
    self
      .read_with_policy(request, ArtifactReadPolicy::RetainedEvidence)
      .await
  }

  /// Reads selected evidence under the same retention and ownership checks while
  /// preserving storage classifications for the preparation receipt.
  pub(crate) async fn read_preparation_evidence(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<FactoryRetainedArtifact, ArtifactReadError> {
    self.read_checked(request, ArtifactReadPolicy::RetainedEvidence).await
  }

  /// Reads an immutable capture manifest for trusted preparation.
  pub(crate) async fn read_capture_manifest(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<octacity_protocol::CapturedChangeSetManifestV1, ApplicationError> {
    let retained = self.read_retained_evidence(request).await?;
    let identity = retained.record().identity();
    if identity.logical_name.as_str() != octacity_protocol::CHANGE_SET_MANIFEST_OUTPUT
      || identity.media_type.as_str() != octacity_protocol::CHANGE_SET_MANIFEST_MEDIA_TYPE
      || identity.artifact_type != octacity_server_artifacts::ArtifactType::Artifact
    {
      return Err(ApplicationError::invalid());
    }
    octacity_protocol::CapturedChangeSetManifestV1::decode_canonical(retained.bytes())
      .map_err(|_| ApplicationError::invalid())
  }

  pub(crate) async fn read_published_execution_input(
    &self,
    input: &octacity_server_store::PublishedExecutionInput,
  ) -> Result<Vec<u8>, ArtifactReadError> {
    let object = ArtifactObject::new(
      input.artifact_id,
      input.upload_id,
      input.size_bytes,
      input.digest.to_string(),
      input.media_type.as_str(),
    )
    .map_err(|_| ArtifactReadError::Integrity)?;
    self
      .bytes
      .read_published(&object, MAX_ARTIFACT_READ_BYTES)
      .await
      .map_err(ArtifactReadError::Storage)
  }

  /// Reads an explicitly selected input that can be rendered as model Context.
  pub(super) async fn read_model_input(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<FactoryRetainedInput, ApplicationError> {
    self.read_input_with_policy(request, ArtifactReadPolicy::Model).await
  }

  async fn read_with_policy(
    &self,
    request: ReadFactoryArtifact,
    policy: ArtifactReadPolicy,
  ) -> Result<FactoryRetainedArtifact, ApplicationError> {
    self
      .read_checked(request, policy)
      .await
      .map_err(|error| match (policy, error) {
        (_, ArtifactReadError::Selection(error)) => error,
        (_, ArtifactReadError::NotRetained) => ApplicationError::invalid(),
        (
          ArtifactReadPolicy::Publication,
          ArtifactReadError::Integrity
          | ArtifactReadError::Storage(ArtifactStoreError::Integrity {
            reason:
              ArtifactIntegrityError::SizeMismatch
              | ArtifactIntegrityError::DigestMismatch
              | ArtifactIntegrityError::PublishedMetadataMismatch
              | ArtifactIntegrityError::BodyMismatch,
          }),
        ) => ApplicationError::PublicationRejected(
          octacity_server_factory::FactoryPublicationRejection::CandidateProofMismatch,
        ),
        (
          ArtifactReadPolicy::RetainedEvidence,
          ArtifactReadError::Integrity
          | ArtifactReadError::Storage(
            ArtifactStoreError::NotFound | ArtifactStoreError::Integrity { .. } | ArtifactStoreError::Invalid { .. },
          ),
        ) => ApplicationError::invalid(),
        _ => ApplicationError::unavailable(),
      })
  }

  async fn read_checked(
    &self,
    request: ReadFactoryArtifact,
    policy: ArtifactReadPolicy,
  ) -> Result<FactoryRetainedArtifact, ArtifactReadError> {
    let upload = self.retained_upload(&request, policy).await?;
    let record = upload.artifact;
    let identity = record.identity();
    let object = ArtifactObject::new(
      identity.artifact_id,
      upload.upload_id,
      identity.size_bytes,
      identity.digest.to_string(),
      upload.transport_media_type.as_str(),
    )
    .map_err(|_| ArtifactReadError::Selection(ApplicationError::invalid()))?;
    let bytes = self
      .bytes
      .read_published(&object, request.maximum_bytes)
      .await
      .map_err(ArtifactReadError::Storage)?;
    let verified = VerifiedFactoryArtifact::new(identity.clone(), bytes).map_err(|_| ArtifactReadError::Integrity)?;
    Ok(FactoryRetainedArtifact { record, verified })
  }

  /// Verifies identical ownership and retention gates without fetching bytes.
  /// Candidate bundles are transferred to the Agent using their signed immutable
  /// identity; their binary contents do not belong in model-context rendering.
  pub async fn read_record(&self, request: ReadFactoryArtifact) -> Result<ArtifactRecord, ApplicationError> {
    self
      .read_preparation_record(request)
      .await
      .map_err(|error| match error {
        ArtifactReadError::Selection(error) => error,
        _ => ApplicationError::invalid(),
      })
  }

  /// Reads the immutable identity without fetching the content, retaining the cause of failure.
  pub(super) async fn read_preparation_record(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<ArtifactRecord, ArtifactReadError> {
    Ok(
      self
        .retained_upload(&request, ArtifactReadPolicy::Trusted)
        .await?
        .artifact,
    )
  }

  // Metadata may retain expired records, while content requires a live upload.
  // Their immutable reference and Project ownership checks share one authority.
  async fn verify_record_reference(
    &self,
    request: &ReadFactoryArtifact,
    record: &ArtifactRecord,
  ) -> Result<octacity_server_store::BuildRecord, ApplicationError> {
    let identity = record.identity();
    if identity.artifact_id != request.artifact.artifact_id()
      || identity.size_bytes != request.artifact.encoded_size()
      || identity.digest.as_bytes() != request.artifact.content_digest().as_bytes()
    {
      return Err(ApplicationError::invalid());
    }
    let build = self.builds.build(identity.build_id).await?;
    if build.build.project_id != request.project_id {
      return Err(ApplicationError::invalid());
    }
    Ok(build)
  }

  async fn retained_upload(
    &self,
    request: &ReadFactoryArtifact,
    policy: ArtifactReadPolicy,
  ) -> Result<ArtifactUploadRecord, ArtifactReadError> {
    let invalid = || ArtifactReadError::Selection(ApplicationError::invalid());
    if request.artifact.encoded_size() > request.maximum_bytes
      || request.maximum_bytes > MAX_ARTIFACT_READ_BYTES
      || request.required_until <= request.observed_at
    {
      return Err(invalid());
    }
    let upload = self
      .artifacts
      .published_artifact(request.artifact.artifact_id())
      .await
      .map_err(|error| ArtifactReadError::Selection(error.into()))?;
    let record = &upload.artifact;
    let identity = record.identity();
    // Regular output files are uploaded unchanged as binary, independently
    // of their logical JSON/trace media type. No other transport conversion is supported.
    if record
      .published_at()
      .is_none_or(|published| published > request.observed_at)
      || (upload.transport_media_type != identity.media_type
        && upload.transport_media_type.as_str() != "application/octet-stream")
    {
      return Err(invalid());
    }
    let build = self
      .verify_record_reference(request, record)
      .await
      .map_err(ArtifactReadError::Selection)?;
    if !record.state().is_visible()
      || identity
        .retention
        .delete_after()
        .is_some_and(|deadline| deadline < request.required_until)
    {
      return Err(ArtifactReadError::NotRetained);
    }
    if policy == ArtifactReadPolicy::Model {
      self
        .verify_disclosable_build_output(record, &build)
        .await
        .map_err(ArtifactReadError::Selection)?;
    }
    Ok(upload)
  }

  // The same restriction applies to model Context and user-facing Issue resources.
  async fn verify_disclosable_build_output(
    &self,
    record: &ArtifactRecord,
    build: &octacity_server_store::BuildRecord,
  ) -> Result<(), ApplicationError> {
    let identity = record.identity();
    if identity.artifact_type == octacity_server_artifacts::ArtifactType::Artifact
      && matches!(build.origin, BuildOrigin::Factory(_))
    {
      // A successful author Job publishes its inventory before terminal success.
      // An unfinished or failed Job cannot establish that its raw files are public.
      // The inventory and raw files share the Build's Artifact retention policy.
      let job = self.builds.job(identity.job_id).await?;
      if job.attempt_id != identity.attempt_id || job.state != octacity_server_job::JobState::Succeeded {
        return Err(ApplicationError::invalid());
      }
      if crate::factory::validation::factory_protected_test_publication::has_protected_test_inventory(
        self.artifacts.as_ref(),
        identity.job_id,
      )
      .await?
      {
        return Err(ApplicationError::invalid());
      }
    }
    Ok(())
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ArtifactReadPolicy {
  Trusted,
  Publication,
  Model,
  RetainedEvidence,
}

/// Reads exactly the selected common input context with Project and retention checks.
/// Returned bytes are private execution data, never diagnostics or routing authority.
#[async_trait::async_trait]
pub trait FactoryNodeContextSource: Send + Sync {
  /// Resolves immutable selection at trusted time through the requested retained
  /// read window. Execution preparation uses its original deadline; read-only
  /// terminal settlement can require a later observation without granting dispatch.
  async fn read_context(
    &self,
    input: &octacity_server_factory::FlowNodeInput,
    observed_at: Timestamp,
    deadline: Timestamp,
  ) -> Result<std::collections::BTreeMap<octacity_server_domain::ArtifactId, Vec<u8>>, ApplicationError>;
}
#[async_trait::async_trait]
impl<A: ArtifactRecordStore, S: BuildQueryStore, B: ArtifactByteReader> FactoryNodeContextSource
  for FactoryArtifactReader<A, S, B>
{
  async fn read_context(
    &self,
    input: &octacity_server_factory::FlowNodeInput,
    observed_at: Timestamp,
    deadline: Timestamp,
  ) -> Result<std::collections::BTreeMap<octacity_server_domain::ArtifactId, Vec<u8>>, ApplicationError> {
    let mut result = std::collections::BTreeMap::new();
    let mut remaining = octacity_server_factory::MAX_CONTEXT_MANIFEST_BYTES;
    if let Some(context) = input.context() {
      for entry in context.entries() {
        let octacity_server_factory::FactoryContextReference::Artifact(artifact) = entry.source() else {
          return Err(ApplicationError::invalid());
        };
        if result.contains_key(&artifact.artifact_id()) {
          continue;
        }
        let retained = self
          .read_input_with_policy(
            ReadFactoryArtifact {
              project_id: input.subject().project_id(),
              artifact: artifact.clone(),
              maximum_bytes: remaining.min(MAX_ARTIFACT_READ_BYTES),
              observed_at,
              required_until: deadline,
            },
            ArtifactReadPolicy::Model,
          )
          .await
          .map_err(|error| ApplicationError::context_input(entry.logical_identity().clone(), &error))?;
        remaining = remaining
          .checked_sub(artifact.encoded_size())
          .ok_or_else(ApplicationError::invalid)?;
        result.insert(artifact.artifact_id(), retained.bytes().to_vec());
      }
    }
    Ok(result)
  }
}

#[path = "../../issues/issue_artifact_reader.rs"]
mod issue_projection;

/// Reads exact private Project text without requiring or accepting a producing Build.
/// Uses the same ownership, byte and retention checks as ordinary Factory input reads.
pub struct FactoryProjectInputReader {
  store: Arc<dyn octacity_server_store::ProjectInputQueryStore>,
  bytes: Arc<dyn ArtifactByteReader>,
}
impl FactoryProjectInputReader {
  /// Installs the existing Project publication metadata and immutable byte ports.
  pub fn new(
    store: Arc<dyn octacity_server_store::ProjectInputQueryStore>,
    bytes: Arc<dyn ArtifactByteReader>,
  ) -> Self {
    Self { store, bytes }
  }
  /// Requires an existing same-Project text input with its exact immutable identity.
  pub async fn read(&self, request: ReadFactoryArtifact) -> Result<FactoryRetainedInput, ApplicationError> {
    let input = self
      .store
      .project_input_artifact(request.project_id, request.artifact.artifact_id())
      .await?
      .ok_or_else(ApplicationError::capability_unavailable)?;
    read_project_input_object(self.bytes.as_ref(), &request, input).await
  }
  pub(crate) async fn read_verification(
    &self,
    request: ReadFactoryArtifact,
  ) -> Result<FactoryRetainedInput, ApplicationError> {
    let input = self
      .store
      .project_input_artifact(request.project_id, request.artifact.artifact_id())
      .await?
      .filter(|input| input.mapping.as_str() == octacity_server_store::PROJECT_PROTECTED_VERIFICATION_MAPPING)
      .ok_or_else(ApplicationError::capability_unavailable)?;
    read_project_object(self.bytes.as_ref(), &request, input).await
  }
}
pub(crate) async fn read_project_input_object(
  bytes: &(impl ArtifactByteReader + ?Sized),
  request: &ReadFactoryArtifact,
  input: octacity_server_store::PublishedProjectInput,
) -> Result<FactoryRetainedInput, ApplicationError> {
  if input.mapping.as_str() == octacity_server_store::PROJECT_PROTECTED_VERIFICATION_MAPPING {
    return Err(ApplicationError::invalid());
  }
  read_project_object(bytes, request, input).await
}

async fn read_project_object(
  bytes: &(impl ArtifactByteReader + ?Sized),
  request: &ReadFactoryArtifact,
  input: octacity_server_store::PublishedProjectInput,
) -> Result<FactoryRetainedInput, ApplicationError> {
  if input.object.media_type.as_str() != "text/plain" {
    return Err(ApplicationError::invalid());
  }
  let provenance = serde_json::to_vec(&input).map_err(|_| ApplicationError::invalid())?;
  let digest = FactoryDigest::sha256("octacity.factory.project-input-provenance.v1", &[&provenance]);
  read_private_input(
    bytes,
    request,
    input.project_id,
    &input.object,
    input.published_at,
    input.expires_at,
    digest,
  )
  .await
}

// Every non-Build input uses the same byte, Project and retention checks.
async fn read_private_input(
  bytes_store: &(impl ArtifactByteReader + ?Sized),
  request: &ReadFactoryArtifact,
  project: ProjectId,
  object: &octacity_server_store::FactoryInputObject,
  published_at: Timestamp,
  expires_at: Timestamp,
  provenance_digest: FactoryDigest,
) -> Result<FactoryRetainedInput, ApplicationError> {
  if project != request.project_id
    || object.artifact != request.artifact
    || request.artifact.encoded_size() > request.maximum_bytes
    || request.maximum_bytes > MAX_ARTIFACT_READ_BYTES
    || published_at > request.observed_at
    || request.observed_at >= expires_at
    || request.required_until <= request.observed_at
    || request.required_until > expires_at
  {
    return Err(ApplicationError::invalid());
  }
  let description = ArtifactObject::new(
    object.artifact.artifact_id(),
    object.upload_id,
    object.artifact.encoded_size(),
    object.artifact.content_digest().to_string(),
    object.media_type.as_str(),
  )
  .map_err(|_| ApplicationError::invalid())?;
  let bytes = bytes_store
    .read_published(&description, request.maximum_bytes)
    .await
    .map_err(|_| ApplicationError::unavailable())?;
  if bytes.len() as u64 != object.artifact.encoded_size()
    || FactoryDigest::content_sha256(&bytes) != object.artifact.content_digest()
  {
    return Err(ApplicationError::unavailable());
  }
  Ok(FactoryRetainedInput {
    bytes,
    provenance_digest,
    retained_until: expires_at,
  })
}
