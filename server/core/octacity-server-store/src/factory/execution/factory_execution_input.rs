//! Trusted execution inputs have node provenance, never fabricated Agent output provenance.
use crate::{ArtifactContentDigest, ArtifactMediaType, StoreError, StoreInputError, StoreOperation};
use async_trait::async_trait;
use octacity_protocol::{ProtectedInputManifestV3, ProtectedInputV3};
use octacity_server_domain::{ArtifactId, ArtifactUploadId, ProjectId, Timestamp};
use octacity_server_factory::{FactoryClaimOwnership, FactoryDigest, FlowBuildIntent};

/// Internal media type for the exact prepared dependency files of one Build operation.
pub const FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE: &str = "application/vnd.octacity.environment-inputs.v1+json";

/// Backend-neutral published byte identity used only for protected execution input transfer.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishedExecutionInput {
  /// Opaque logical identity.
  pub artifact_id: ArtifactId,
  /// Opaque immutable byte publication identity.
  pub upload_id: ArtifactUploadId,
  /// Verified exact length.
  pub size_bytes: u64,
  /// Verified exact SHA-256.
  pub digest: ArtifactContentDigest,
  /// Exact logical media type frozen in the signed protected-input contract.
  pub media_type: ArtifactMediaType,
  /// Deadline beyond which private bytes must not be granted.
  pub expires_at: Option<Timestamp>,
}

impl PublishedExecutionInput {
  /// Projects the logical contract of an ordinary immutable publication.
  /// A generic upload transport does not replace the signed input media type.
  pub fn from_artifact(upload: &crate::ArtifactUploadRecord) -> Result<Self, StoreError> {
    let identity = upload.artifact.identity();
    Ok(Self {
      artifact_id: identity.artifact_id,
      upload_id: upload.upload_id,
      size_bytes: identity.size_bytes,
      digest: identity.digest,
      media_type: identity.media_type.clone(),
      expires_at: identity.retention.delete_after(),
    })
  }
}

/// Verified staged bytes selected by the trusted compiler.
#[derive(Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FactoryExecutionInputPublication {
  /// Manifest declaration, including its reserved destination.
  pub input: ProtectedInputV3,
  /// Byte-store publication identity.
  pub upload_id: ArtifactUploadId,
}

/// Atomic immutable publication under an existing fenced node operation.
#[derive(Clone, Eq, PartialEq)]
pub struct PublishFactoryExecutionInputs {
  /// Exact persisted intent; the caller cannot substitute its authority.
  pub intent: FlowBuildIntent,
  /// Current owner authorizing fresh publication.
  pub ownership: FactoryClaimOwnership,
  /// Complete bounded input manifest, in canonical identity order.
  pub inputs: Vec<FactoryExecutionInputPublication>,
  /// Optional lookup hint for a fully verified dependency set. This hint does
  /// not change input identity, ownership, or a retained Build's read grants.
  pub dependency_cache_key: Option<FactoryDigest>,
  /// Owner of the fetch that produced this set, if this Build acquired it.
  /// Cache hits carry no owner and cannot release an active download.
  pub dependency_fetch_owner: Option<uuid::Uuid>,
  /// Trusted observation time. Identical replay retains the original time.
  pub published_at: Timestamp,
}
impl PublishFactoryExecutionInputs {
  /// Checks protocol bounds and typed logical byte identities before persistence.
  pub fn validate(&self) -> Result<(), StoreError> {
    let invalid = || {
      StoreError::invalid(
        StoreOperation::PublishFactoryExecutionInputs,
        StoreInputError::InvalidFactoryBuild,
      )
    };
    ProtectedInputManifestV3 {
      inputs: self.inputs.iter().map(|entry| entry.input.clone()).collect(),
    }
    .validate()
    .map_err(|_| invalid())?;
    if self.dependency_fetch_owner.is_some() && self.dependency_cache_key.is_none() {
      return Err(invalid());
    }
    if self.dependency_cache_key.is_some()
      && self
        .inputs
        .iter()
        .filter(|entry| entry.input.media_type == FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE)
        .count()
        != 1
    {
      return Err(invalid());
    }
    for entry in &self.inputs {
      entry.input.artifact_id.parse::<ArtifactId>().map_err(|_| invalid())?;
      ArtifactContentDigest::from_lower_hex(&entry.input.sha256).map_err(|_| invalid())?;
      ArtifactMediaType::new(entry.input.media_type.clone()).map_err(|_| invalid())?;
    }
    Ok(())
  }
}

/// Exact preparation lookup within one Project's authorized scope.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactoryDependencyCacheScope {
  /// Owning Project. A matching digest in another Project grants no access.
  pub project_id: ProjectId,
  /// Pinned environment and exact declared lockfile digests.
  pub key: FactoryDigest,
}

/// Maximum number of dependency publications inspected in one index page.
pub const FACTORY_DEPENDENCY_CACHE_PAGE_SIZE: usize = 4;

/// One verified publication reference and its position in the cache's commit order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactoryDependencyCacheCandidate {
  /// Operation that owns the private dependency objects.
  pub operation: FactoryDigest,
  /// Position assigned when this copy is published. Positive and increasing within the cache scope.
  pub revision: i64,
}

/// Indexed traversal of a Project-scoped cache.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryDependencyCachePage {
  /// Existing publications, newest first. Resume below the previous page's last revision.
  History(Option<i64>),
  /// Publications newer than a revision already observed by this preparation, oldest first.
  After(i64),
}

/// Publishes private managed inputs before Build acceptance, without an Agent Lease.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryExecutionInputDisposition {
  /// Durable cleanup identities exist; no read capability may be granted yet.
  Pending,
  /// Identical verified bytes have already been published.
  Published,
}

/// Private package metadata owned by the existing fenced input publication operation.
/// Static adapters may omit this capability; role dispatch then fails closed.
#[async_trait]
pub trait FactoryRoleInvocationStore: Send + Sync {
  /// Exact private package snapshot, including an interrupted publication. No catalog lookup.
  async fn factory_role_invocation(
    &self,
    _operation: octacity_server_factory::FactoryDigest,
  ) -> Result<Option<RetainedFactoryRoleInvocation>, StoreError> {
    Ok(None)
  }
  /// Freezes the package under the same node fence before compiler object writes.
  /// Identical replay preserves the original content and never selects newer definitions.
  async fn retain_factory_role_invocation(
    &self,
    _intent: &FlowBuildIntent,
    _ownership: &FactoryClaimOwnership,
    _invocation: RetainedFactoryRoleInvocation,
    _observed_at: Timestamp,
  ) -> Result<(), StoreError> {
    Err(StoreError::Unavailable)
  }
}

/// Durable pre-write reservation and independently verified publication.
#[async_trait]
pub trait FactoryExecutionInputStore: Send + Sync {
  /// Lists one page of complete publications owned by visible Runs in this
  /// Project. The preparer verifies every requested byte.
  async fn factory_dependency_cache_candidates(
    &self,
    _scope: FactoryDependencyCacheScope,
    _page: FactoryDependencyCachePage,
  ) -> Result<Vec<FactoryDependencyCacheCandidate>, StoreError> {
    Ok(Vec::new())
  }

  /// Invalidates only the matching cache hint. No retained inputs are released.
  async fn forget_factory_dependency_cache_candidate(
    &self,
    _scope: FactoryDependencyCacheScope,
    _operation: FactoryDigest,
  ) -> Result<(), StoreError> {
    Ok(())
  }

  /// Acquires the Project-scoped cold-download lease before the caller's
  /// monotonic deadline. Returns a conservative local cutoff no later than
  /// the lease's database expiration. Stores without shared caching use the
  /// preparation deadline.
  async fn try_acquire_factory_dependency_fetch(
    &self,
    _scope: FactoryDependencyCacheScope,
    _owner: uuid::Uuid,
    deadline: std::time::Instant,
  ) -> Result<Option<std::time::Instant>, StoreError> {
    Ok((std::time::Instant::now() < deadline).then_some(deadline))
  }

  /// Releases an interrupted fetch only if the caller still owns its lease.
  async fn release_factory_dependency_fetch(
    &self,
    _scope: FactoryDependencyCacheScope,
    _owner: uuid::Uuid,
  ) -> Result<(), StoreError> {
    Ok(())
  }

  /// Recovers a previously published dependency input document for one fenced operation.
  async fn published_factory_environment_input(
    &self,
    _operation: octacity_server_factory::FactoryDigest,
  ) -> Result<Option<PublishedExecutionInput>, StoreError> {
    Ok(None)
  }

  /// Recovers one exact private dependency from a fully published node operation.
  async fn published_factory_dependency(
    &self,
    _operation: octacity_server_factory::FactoryDigest,
    _artifact: ArtifactId,
  ) -> Result<Option<PublishedExecutionInput>, StoreError> {
    Ok(None)
  }

  /// Reserves cleanup metadata before storage I/O; unpublished inputs stay invisible.
  async fn reserve_factory_execution_inputs(
    &self,
    request: PublishFactoryExecutionInputs,
  ) -> Result<FactoryExecutionInputDisposition, StoreError>;
  /// Rechecks the current owner and one already reserved object before a physical write.
  /// Older adapters can revalidate through the complete reservation operation.
  async fn authorize_factory_execution_input_write(
    &self,
    request: &PublishFactoryExecutionInputs,
    _artifact: ArtifactId,
  ) -> Result<FactoryExecutionInputDisposition, StoreError> {
    self.reserve_factory_execution_inputs(request.clone()).await
  }
  /// Atomically binds the complete verified manifest to the persisted operation.
  /// Fresh publication is fenced; an exact replay remains read-only after expiry.
  async fn publish_factory_execution_inputs(&self, request: PublishFactoryExecutionInputs) -> Result<(), StoreError>;
}

/// Exact acknowledgement after idempotent physical deletion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CompleteFactoryExecutionInputDeletion {
  /// Immutable publication or reservation selected for cleanup.
  pub expected: PublishedExecutionInput,
  /// Trusted time, at or after the private input deadline.
  pub deleted_at: Timestamp,
}

/// Byte-store operation authorized by a private input's cleanup claim.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryExecutionInputDeletion {
  /// Compiler input whose storage identity must also block delayed writes.
  RetireCompilerInput,
  /// Project input whose publisher has a separate fence.
  DeleteProjectInput,
}

/// Result of acknowledging physical deletion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryExecutionInputDeletionCompletion {
  /// The deletion was durably acknowledged, possibly by an earlier pass.
  Acknowledged,
  /// A concurrent transaction holds the cleanup owner. The input remains due.
  Contended,
  /// No input metadata remains, so this call wrote no acknowledgement.
  NoLongerTracked,
}

/// Position of a bounded cleanup sweep over immutable input owners.
#[derive(Clone, Debug)]
pub struct FactoryInputCleanupCursor {
  /// Newer due times enter the next sweep so continuing work cannot delay wrapping.
  pub scan_through: Timestamp,
  /// Indexed cleanup time used for this position.
  pub due_at_millis: i64,
  /// Exact owner identity used to break ties.
  pub operation_id: Vec<u8>,
}

/// A bounded page of due private inputs and its continuation.
pub struct FactoryInputCleanupPage {
  /// Inputs to submit to the retirement worker.
  pub inputs: Vec<PublishedExecutionInput>,
  /// Next starting point, or none when this pass reached the end of the queue.
  pub next: Option<FactoryInputCleanupCursor>,
}

/// Private input queues with independent retention budgets.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryExecutionInputRetentionScope {
  /// Input manifests recorded by the Build compiler.
  Compiler,
  /// Project text intake inputs.
  ProjectText,
  /// Unpublished Project skill staging inputs.
  ProjectSkill,
}

/// Bounded cleanup for expired private inputs, including interrupted publications.
#[async_trait]
pub trait FactoryExecutionInputRetentionStore: Send + Sync {
  /// Lists at most `limit` immutable cleanup identities across all queues.
  async fn expired_factory_execution_inputs(
    &self,
    observed_at: Timestamp,
    limit: u16,
  ) -> Result<Vec<PublishedExecutionInput>, StoreError> {
    use FactoryExecutionInputRetentionScope::{Compiler, ProjectSkill, ProjectText};
    let mut inputs = self.expired_execution_inputs(observed_at, limit, Compiler).await?;
    for scope in [ProjectText, ProjectSkill] {
      let remaining = limit.saturating_sub(u16::try_from(inputs.len()).unwrap_or(u16::MAX));
      if remaining == 0 {
        break;
      }
      inputs.extend(self.expired_execution_inputs(observed_at, remaining, scope).await?);
    }
    Ok(inputs)
  }
  /// Lists at most `limit` cleanup identities from one scope. Deletion is idempotent,
  /// so concurrent replicas may safely process the same expired identity.
  async fn expired_execution_inputs(
    &self,
    observed_at: Timestamp,
    limit: u16,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<Vec<PublishedExecutionInput>, StoreError> {
    self
      .expired_execution_inputs_page(observed_at, limit, scope, None)
      .await
      .map(|page| page.inputs)
  }
  /// Collects a bounded page for one queue before taking locks. A continuation
  /// resumes the current sweep in that same queue.
  async fn expired_execution_inputs_page(
    &self,
    observed_at: Timestamp,
    limit: u16,
    scope: FactoryExecutionInputRetentionScope,
    after: Option<&FactoryInputCleanupCursor>,
  ) -> Result<FactoryInputCleanupPage, StoreError>;
  /// Confirms the exact file identity and fences publication before deleting bytes.
  /// Repeating a durable cleanup claim after an interruption is safe.
  /// A contended, mismatched or no longer eligible candidate produces no deletion authorization.
  async fn begin_factory_execution_input_deletion(
    &self,
    expected: &PublishedExecutionInput,
    observed_at: Timestamp,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<Option<FactoryExecutionInputDeletion>, StoreError>;
  /// Reschedules one failed deletion without acknowledging it or dropping its fence.
  async fn defer_execution_input_deletion(
    &self,
    expected: &PublishedExecutionInput,
    observed_at: Timestamp,
    retry_at: Timestamp,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<(), StoreError>;
  /// Removes input visibility only after the exact expired physical object was deleted.
  /// A contended acknowledgement can be retried after idempotent physical deletion.
  /// An acknowledgement that arrives after metadata retention is a no-op.
  async fn complete_factory_execution_input_deletion(
    &self,
    request: CompleteFactoryExecutionInputDeletion,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<FactoryExecutionInputDeletionCompletion, StoreError>;
}

/// Private immutable compilation input. Dedicated recovery only; never generic diagnostics.
#[derive(Clone, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RetainedFactoryRoleInvocation {
  /// Canonical exact rules, instructions, profile, task and skill inventories.
  pub package: octacity_server_factory::FactoryRoleExecutionPackage,
  /// Exact read-only imported skill destinations, without download grants.
  pub skills: Option<ProtectedInputManifestV3>,
  /// Qualified existing logical credentials, never secret values.
  pub secret_variables: std::collections::BTreeMap<String, octacity_server_secrets::LogicalSecretReference>,
}
impl RetainedFactoryRoleInvocation {
  /// Revalidates the exact ordinary operation before retaining or recovering content.
  pub fn verify_intent(&self, intent: &FlowBuildIntent) -> Result<(), StoreError> {
    let invalid = || {
      StoreError::invalid(
        StoreOperation::PublishFactoryExecutionInputs,
        StoreInputError::InvalidFactoryBuild,
      )
    };
    self.package.verify_intent(intent).map_err(|_| invalid())
  }
}
