use crate::*;
use serde::{Deserialize, Serialize};

/// Exact independently negotiated operation request.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
  /// Selected Delivery protocol version.
  pub protocol_version: u16,
  /// Bounded response correlation identity.
  pub request_id: String,
  /// Trusted operation; merge is deliberately absent.
  pub command: Command,
}
/// Trusted Delivery operations, never available through the read-only VCS protocol.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
  tag = "operation",
  content = "payload",
  rename_all = "snake_case",
  deny_unknown_fields
)]
pub enum Command {
  /// Observe exact external state without creating a write.
  Observe(DeliveryIntent),
  /// Confirms a known PR without comparing or changing its public metadata.
  ConfirmPublication {
    /// Original authorized publication scope.
    intent: DeliveryIntent,
    /// Stable PR identity retained from the provider's write acknowledgment.
    review_identity: String,
  },
  /// Observe before publishing the accepted candidate for review, without merge.
  Publish(DeliveryIntent),
  /// Append one verified commit to the original review branch under an exact head fence.
  UpdateReviewBranch(ReviewBranchUpdateIntent),
  /// Recovers the exact branch and summary facts without writing.
  ObserveReviewBranchUpdate(ReviewBranchReconciliation),
  /// Observes an append without consulting the comment listing.
  ObserveReviewBranch(ReviewBranchUpdateIntent),
  /// Looks up a managed comment for an already accepted append, independently of the current head.
  ObserveReviewBranchSummary(ReviewBranchReconciliation),
  /// Publishes an absent managed summary on a confirmed original PR update.
  ReconcileReviewBranchSummary(ReviewBranchReconciliation),
  /// Stop only the original operation; never create a missing publication.
  Cancel {
    /// Stable logical delivery identity.
    target_delivery_id: String,
  },
}
/// Capability-specific credential class, enforced again against installed credentials.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialClass {
  /// Trusted branch/review publication; source reads and reporting cannot claim it.
  DeliveryWrite,
}
/// Protected handle rather than a forge token. Debug never reveals its contents.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CredentialHandle {
  /// Required installed grant class.
  pub class: CredentialClass,
  /// Opaque broker/installation-owned handle.
  pub handle: String,
}
impl std::fmt::Debug for CredentialHandle {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("CredentialHandle")
      .field("class", &self.class)
      .field("handle", &"<redacted>")
      .finish()
  }
}
/// Exact repository selected by the trusted caller, not by a model session.
#[derive(Clone, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct RepositoryAccess {
  /// Stable provider-neutral repository identity.
  pub repository_id: String,
  /// Operator-selected repository locator interpreted only inside the provider plugin.
  pub repository_locator: String,
  /// Protected capability-scoped credential handle.
  pub credential: CredentialHandle,
}
impl std::fmt::Debug for RepositoryAccess {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("RepositoryAccess")
      .field("repository_id", &self.repository_id)
      .field("repository_locator", &"<redacted>")
      .field("credential", &self.credential)
      .finish()
  }
}
/// Protected content-addressed input. The adapter verifies bytes before Git activity.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ArtifactInput {
  /// Opaque retained-input handle, never a caller-selected filesystem path or URL.
  pub handle: String,
  /// Expected canonical content digest.
  pub sha256: String,
  /// Exact byte size, bounded by the corresponding input class.
  pub size_bytes: u64,
}
/// Immutable operator-selected branch policy. No force, rebase or merge field exists.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TargetPolicy {
  /// Target base reference. Initial publication also pins its current revision.
  pub base_reference: String,
  /// One candidate reference tied to the delivery, or the original review's head branch.
  pub candidate_reference: String,
}
/// Bounded public review metadata; no prompt, transcript or credential fields exist.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewMetadata {
  /// Human-visible title, at most 256 bytes.
  pub title: String,
  /// Safe caller projection, at most 4096 bytes; normal Markdown newlines are allowed.
  pub summary: String,
  /// Whether the review is initially a draft.
  pub draft: bool,
}
impl ReviewMetadata {
  /// Maximum UTF-8 bytes accepted for the public review body.
  pub const MAX_SUMMARY_BYTES: usize = 4096;

  /// Validates the public title and summary before the provider can perform effects.
  pub fn validate(&self) -> Result<(), ProtocolError> {
    if self.title.trim().is_empty()
      || self.title.len() > 256
      || self.title.chars().any(char::is_control)
      || self.summary.len() > Self::MAX_SUMMARY_BYTES
      || self.summary.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
    {
      return Err(ProtocolError::Invalid);
    }
    Ok(())
  }
}
/// Complete exact accepted intent retained across response loss and process restart.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryIntent {
  /// Stable logical delivery identity, distinct from process request correlation.
  pub delivery_id: String,
  /// Protected repository/credential selection.
  pub repository: RepositoryAccess,
  /// Exact original immutable base; no implicit rebase.
  pub base_revision: String,
  /// Exact accepted candidate commit; no branch alias.
  pub candidate_revision: String,
  /// Exact accepted canonical ChangeSet manifest identity.
  pub changeset_digest: String,
  /// Immutable accepted Decision/control-proof identity.
  pub decision_digest: String,
  /// Immutable operator provider profile, excluding rotated credential contents.
  pub configuration_digest: String,
  /// Exact permitted network hosts; the provider checks its actual API/Git origins
  /// against this frozen ceiling before resolving credentials or doing network I/O.
  pub network_hosts: Vec<String>,
  /// Pinned target policy.
  pub target: TargetPolicy,
  /// Trusted captured candidate bundle.
  pub bundle: ArtifactInput,
  /// Trusted canonical capture manifest.
  pub manifest: ArtifactInput,
  /// Bounded review projection selected by the operator.
  pub review: ReviewMetadata,
}
/// Exact conditional update authorized by the trusted Delivery owner after independent verification.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBranchUpdateIntent {
  /// Stable identity of this update.
  pub delivery_id: String,
  /// Stable identity of the original publication.
  pub publication_id: String,
  /// Protected repository and write credential selection.
  pub repository: RepositoryAccess,
  /// Forge-native repository identity frozen for the original review.
  pub native_repository_id: String,
  /// Original forge review identity.
  pub review_identity: String,
  /// Cumulative base of the captured bundle, independent of the current target branch tip.
  pub base_revision: String,
  /// Exact original branch head and sole parent of the accepted new commit.
  pub expected_head: String,
  /// Exact reviewed and verified candidate commit.
  pub candidate_revision: String,
  /// Fresh independent review decision for this candidate.
  pub decision_digest: String,
  /// Fresh required verification record for this candidate.
  pub verification_digest: String,
  /// Immutable installed provider configuration identity.
  pub configuration_digest: String,
  /// Frozen API and Git network authority.
  pub network_hosts: Vec<String>,
  /// Original base and head branches of the review.
  pub target: TargetPolicy,
  /// Trusted captured bundle.
  pub bundle: ArtifactInput,
  /// Trusted canonical capture manifest.
  pub manifest: ArtifactInput,
}
/// Retained identity and bounded public summary used for observation and reconciliation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBranchReconciliation {
  /// Exact original authorized append intent.
  pub update: ReviewBranchUpdateIntent,
  /// Public verification results for the new commit.
  pub summary: String,
}

impl Command {
  /// Stable identity used for the operation and its cooperative cancellation.
  pub fn delivery_id(&self) -> &str {
    match self {
      Self::Observe(intent) | Self::Publish(intent) | Self::ConfirmPublication { intent, .. } => &intent.delivery_id,
      Self::UpdateReviewBranch(intent) | Self::ObserveReviewBranch(intent) => &intent.delivery_id,
      Self::ObserveReviewBranchUpdate(intent)
      | Self::ObserveReviewBranchSummary(intent)
      | Self::ReconcileReviewBranchSummary(intent) => &intent.update.delivery_id,
      Self::Cancel { target_delivery_id } => target_delivery_id,
    }
  }
}
impl Request {
  /// Validates strict scope, version and bounds before starting a provider process.
  pub fn validate(&self) -> Result<(), ProtocolError> {
    let version_supported = match self.command {
      Command::Observe(_) | Command::Publish(_) => self.protocol_version == DELIVERY_PROTOCOL_VERSION,
      Command::ConfirmPublication { .. } => self.protocol_version == PUBLICATION_CONFIRMATION_PROTOCOL_VERSION,
      Command::ObserveReviewBranchUpdate(_) => self.protocol_version == REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION,
      Command::ObserveReviewBranch(_) | Command::ObserveReviewBranchSummary(_) => {
        self.protocol_version == REVIEW_SUMMARY_PROTOCOL_VERSION
      }
      Command::UpdateReviewBranch(_) | Command::ReconcileReviewBranchSummary(_) => matches!(
        self.protocol_version,
        REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION | REVIEW_SUMMARY_PROTOCOL_VERSION
      ),
      Command::Cancel { .. } => matches!(
        self.protocol_version,
        DELIVERY_PROTOCOL_VERSION
          | REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION
          | REVIEW_SUMMARY_PROTOCOL_VERSION
          | PUBLICATION_CONFIRMATION_PROTOCOL_VERSION
      ),
    };
    if !version_supported {
      return Err(ProtocolError::IncompatibleVersion);
    }
    field(&self.request_id)?;
    match &self.command {
      Command::Observe(intent) | Command::Publish(intent) => intent.validate(),
      Command::ConfirmPublication {
        intent,
        review_identity,
      } => {
        field(review_identity)?;
        intent.validate()
      }
      Command::UpdateReviewBranch(intent) | Command::ObserveReviewBranch(intent) => intent.validate(),
      Command::ObserveReviewBranchUpdate(intent)
      | Command::ObserveReviewBranchSummary(intent)
      | Command::ReconcileReviewBranchSummary(intent) => {
        intent.update.validate()?;
        if intent.summary.trim().is_empty()
          || intent.summary.len() > ReviewMetadata::MAX_SUMMARY_BYTES
          || intent.summary.chars().any(|c| c.is_control() && c != '\n' && c != '\t')
        {
          return Err(ProtocolError::Invalid);
        }
        Ok(())
      }
      Command::Cancel { target_delivery_id } => digest(target_delivery_id),
    }
  }
}
impl ReviewBranchUpdateIntent {
  /// Validates identities and artifact bounds before exposing write authority.
  pub fn validate(&self) -> Result<(), ProtocolError> {
    for value in [
      &self.delivery_id,
      &self.publication_id,
      &self.configuration_digest,
      &self.decision_digest,
      &self.verification_digest,
    ] {
      digest(value)?;
    }
    for value in [
      &self.native_repository_id,
      &self.review_identity,
      &self.base_revision,
      &self.expected_head,
      &self.candidate_revision,
    ] {
      field(value)?;
    }
    self.repository.validate()?;
    self.target.validate()?;
    validate_inputs(&self.bundle, &self.manifest)?;
    common::require_network_hosts(&self.network_hosts).map_err(|_| ProtocolError::Invalid)?;
    if self.expected_head == self.candidate_revision || self.base_revision == self.candidate_revision {
      return Err(ProtocolError::Invalid);
    }
    Ok(())
  }
}
impl DeliveryIntent {
  /// Validates immutable identities and bounded metadata without provider effects.
  pub fn validate(&self) -> Result<(), ProtocolError> {
    for value in [
      &self.delivery_id,
      &self.configuration_digest,
      &self.changeset_digest,
      &self.decision_digest,
    ] {
      digest(value)?;
    }
    for value in [&self.base_revision, &self.candidate_revision] {
      field(value)?;
    }
    self.repository.validate()?;
    self.target.validate()?;
    validate_inputs(&self.bundle, &self.manifest)?;
    common::require_network_hosts(&self.network_hosts).map_err(|_| ProtocolError::Invalid)?;
    if self.base_revision == self.candidate_revision || self.manifest.sha256 != self.changeset_digest {
      return Err(ProtocolError::Invalid);
    }
    self.review.validate()
  }
}
impl RepositoryAccess {
  fn validate(&self) -> Result<(), ProtocolError> {
    field(&self.repository_id)?;
    field(&self.repository_locator)?;
    field(&self.credential.handle)
  }
}
impl TargetPolicy {
  fn validate(&self) -> Result<(), ProtocolError> {
    field(&self.base_reference)?;
    field(&self.candidate_reference)?;
    if self.base_reference == self.candidate_reference {
      return Err(ProtocolError::Invalid);
    }
    Ok(())
  }
}
fn validate_inputs(bundle: &ArtifactInput, manifest: &ArtifactInput) -> Result<(), ProtocolError> {
  for (input, maximum) in [
    (bundle, MAX_DELIVERY_BUNDLE_BYTES),
    (manifest, MAX_DELIVERY_MANIFEST_BYTES),
  ] {
    field(&input.handle)?;
    digest(&input.sha256)?;
    if input.size_bytes == 0 || input.size_bytes > maximum {
      return Err(ProtocolError::Invalid);
    }
  }
  if bundle.handle == manifest.handle {
    return Err(ProtocolError::Invalid);
  }
  Ok(())
}
