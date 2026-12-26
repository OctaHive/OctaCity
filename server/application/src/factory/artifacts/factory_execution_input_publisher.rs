//! Durable bounded publication of trusted compiler documents.
use crate::{ApplicationError, FactoryExecutionClock};
use octacity_artifact_store::{ArtifactBytePublisher, ArtifactObject, ArtifactStoreError, MAX_ARTIFACT_READ_BYTES};
use octacity_protocol::{ProtectedInputManifestV3, ProtectedInputV3};
use octacity_server_domain::{ArtifactId, ArtifactUploadId};
use octacity_server_factory::{FactoryClaimOwnership, FactoryDigest, FlowBuildIntent};
use octacity_server_store::{
  ArtifactMediaType, FactoryExecutionInputDisposition, FactoryExecutionInputPublication, FactoryExecutionInputStore,
  PublishFactoryExecutionInputs,
};
use std::sync::Arc;
use uuid::Uuid;

/// Private trusted compiler output; bytes and destinations must not reach diagnostics.
#[derive(Clone)]
pub struct FactoryExecutionDocument {
  destination: String,
  media_type: ArtifactMediaType,
  bytes: Vec<u8>,
}
impl FactoryExecutionDocument {
  /// Bounds one document's bytes and media type. Complete destination and
  /// aggregate manifest validation occurs before reservation or storage I/O.
  pub fn new(
    destination: impl Into<String>,
    media_type: impl Into<String>,
    bytes: Vec<u8>,
  ) -> Result<Self, ApplicationError> {
    if bytes.len() as u64 > MAX_ARTIFACT_READ_BYTES {
      return Err(ApplicationError::invalid());
    }
    Ok(Self {
      destination: destination.into(),
      media_type: ArtifactMediaType::new(media_type).map_err(|_| ApplicationError::invalid())?,
      bytes,
    })
  }

  pub(crate) fn publication(
    &self,
    operation: FactoryDigest,
  ) -> Result<FactoryExecutionInputPublication, ApplicationError> {
    execution_input_publication(
      operation,
      self.destination.clone(),
      self.media_type.as_str(),
      self.bytes.len() as u64,
      FactoryDigest::content_sha256(&self.bytes),
    )
  }

  pub(crate) fn size_bytes(&self) -> u64 {
    self.bytes.len() as u64
  }

  pub(crate) fn destination(&self) -> &str {
    &self.destination
  }
}

/// Stable identity used both to publish and to recover a protected input.
pub(crate) fn execution_input_publication(
  operation: FactoryDigest,
  destination: String,
  media_type: &str,
  size_bytes: u64,
  digest: FactoryDigest,
) -> Result<FactoryExecutionInputPublication, ApplicationError> {
  let namespace = Uuid::new_v5(&Uuid::NAMESPACE_OID, &operation.as_bytes());
  let identity = FactoryDigest::sha256(
    "octacity.factory.execution-document.v1",
    &[destination.as_bytes(), media_type.as_bytes(), &digest.as_bytes()],
  );
  let artifact =
    ArtifactId::from_uuid(Uuid::new_v5(&namespace, &identity.as_bytes())).map_err(|_| ApplicationError::invalid())?;
  let upload_id = ArtifactUploadId::from_uuid(Uuid::new_v5(&artifact.as_uuid(), b"trusted-publication:v1"))
    .map_err(|_| ApplicationError::invalid())?;
  Ok(FactoryExecutionInputPublication {
    input: ProtectedInputV3 {
      artifact_id: artifact.to_string(),
      size_bytes,
      sha256: digest.to_string(),
      media_type: media_type.to_owned(),
      destination,
    },
    upload_id,
  })
}

/// Reserves cleanup identities before physical writes, then publishes under the same owner fence.
pub struct FactoryExecutionInputPublisher<S, B> {
  store: Arc<S>,
  bytes: Arc<B>,
  clock: Arc<dyn FactoryExecutionClock>,
}

pub(crate) struct StagedFactoryExecutionInputs {
  manifest: ProtectedInputManifestV3,
  request: Option<PublishFactoryExecutionInputs>,
}

pub(crate) enum ExecutionInputStageError {
  Application(ApplicationError),
  Bytes(ArtifactStoreError),
}

impl From<ApplicationError> for ExecutionInputStageError {
  fn from(error: ApplicationError) -> Self {
    Self::Application(error)
  }
}

impl ExecutionInputStageError {
  fn into_application(self) -> ApplicationError {
    match self {
      Self::Application(error) => error,
      Self::Bytes(_) => ApplicationError::unavailable(),
    }
  }
}

impl<S: FactoryExecutionInputStore, B: ArtifactBytePublisher> FactoryExecutionInputPublisher<S, B> {
  /// Installs authoritative publication, verified bytes and trusted time.
  pub fn new(store: Arc<S>, bytes: Arc<B>, clock: Arc<dyn FactoryExecutionClock>) -> Self {
    Self { store, bytes, clock }
  }
  /// Recovers the original package before consulting a mutable source.
  pub(crate) async fn role_invocation(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<Option<crate::FactoryRoleInvocation>, ApplicationError>
  where
    S: octacity_server_store::FactoryRoleInvocationStore,
  {
    self
      .store
      .factory_role_invocation(intent.operation_id().map_err(|_| ApplicationError::invalid())?)
      .await?
      .map(|retained| {
        retained.verify_intent(intent)?;
        crate::FactoryRoleInvocation::restore(retained)
      })
      .transpose()
  }
  /// Shares the current ordinary publication fence; this is metadata, not another byte store.
  pub(crate) async fn retain_role_invocation(
    &self,
    intent: &FlowBuildIntent,
    ownership: &FactoryClaimOwnership,
    invocation: &crate::FactoryRoleInvocation,
  ) -> Result<(), ApplicationError>
  where
    S: octacity_server_store::FactoryRoleInvocationStore,
  {
    invocation.verify_intent(intent)?;
    self
      .store
      .retain_factory_role_invocation(intent, ownership, invocation.retained().clone(), self.clock.now()?)
      .await?;
    Ok(())
  }
  /// Publishes only explicit generated documents; repository files are never inferred.
  /// Identities are stable for this exact operation and document content. An
  /// interrupted write remains durably discoverable for expiration cleanup.
  pub async fn publish(
    &self,
    intent: &FlowBuildIntent,
    ownership: &FactoryClaimOwnership,
    documents: Vec<FactoryExecutionDocument>,
  ) -> Result<ProtectedInputManifestV3, ApplicationError> {
    let staged = self
      .stage(intent, ownership, documents, None, None)
      .await
      .map_err(ExecutionInputStageError::into_application)?;
    self.commit(staged).await
  }

  pub(crate) async fn stage(
    &self,
    intent: &FlowBuildIntent,
    ownership: &FactoryClaimOwnership,
    documents: Vec<FactoryExecutionDocument>,
    dependency_cache_key: Option<FactoryDigest>,
    dependency_fetch_owner: Option<Uuid>,
  ) -> Result<StagedFactoryExecutionInputs, ExecutionInputStageError> {
    let operation = intent.operation_id().map_err(|_| ApplicationError::invalid())?;
    let mut pending = documents
      .into_iter()
      .map(|document| Ok((document.publication(operation)?, document.bytes)))
      .collect::<Result<Vec<_>, ApplicationError>>()?;
    pending.sort_by(|a, b| a.0.input.artifact_id.cmp(&b.0.input.artifact_id));
    let manifest = ProtectedInputManifestV3 {
      inputs: pending.iter().map(|(entry, _)| entry.input.clone()).collect(),
    };
    manifest.validate().map_err(|_| ApplicationError::invalid())?;
    let mut request = PublishFactoryExecutionInputs {
      intent: intent.clone(),
      ownership: ownership.clone(),
      inputs: pending.iter().map(|(entry, _)| entry.clone()).collect(),
      dependency_cache_key,
      dependency_fetch_owner,
      published_at: self.clock.now()?,
    };
    if self
      .store
      .reserve_factory_execution_inputs(request.clone())
      .await
      .map_err(ApplicationError::from)?
      == FactoryExecutionInputDisposition::Published
    {
      return Ok(StagedFactoryExecutionInputs {
        manifest,
        request: None,
      });
    }
    for (entry, bytes) in pending {
      let object = ArtifactObject::new(
        entry
          .input
          .artifact_id
          .parse()
          .map_err(|_| ApplicationError::invalid())?,
        entry.upload_id,
        entry.input.size_bytes,
        entry.input.sha256,
        entry.input.media_type,
      )
      .map_err(|_| ApplicationError::invalid())?;
      request.published_at = self.clock.now()?;
      if self
        .store
        .authorize_factory_execution_input_write(&request, object.artifact_id())
        .await
        .map_err(ApplicationError::from)?
        == FactoryExecutionInputDisposition::Published
      {
        return Ok(StagedFactoryExecutionInputs {
          manifest,
          request: None,
        });
      }
      self
        .bytes
        .publish_compiler_input(&object, bytes)
        .await
        .map_err(ExecutionInputStageError::Bytes)?;
    }
    Ok(StagedFactoryExecutionInputs {
      manifest,
      request: Some(request),
    })
  }

  /// Finalize the staged set. Losing this response can leave the set published.
  pub(crate) async fn commit(
    &self,
    staged: StagedFactoryExecutionInputs,
  ) -> Result<ProtectedInputManifestV3, ApplicationError> {
    if let Some(mut request) = staged.request {
      request.published_at = self.clock.now()?;
      self.store.publish_factory_execution_inputs(request).await?;
    }
    Ok(staged.manifest)
  }
}
