use crate::*;
use serde::{Deserialize, Serialize};

/// Correlated secret-free provider observation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
  /// Exact negotiated version.
  pub protocol_version: u16,
  /// Exact original process request correlation.
  pub request_id: String,
  /// Qualified observation or classified failure, never a Flow transition.
  pub outcome: Outcome,
}
/// Delivery facts; successful publication does not imply merge or promotion.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "status", content = "payload", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
  /// No branch or review exists for this exact delivery. Observe performs no mutation.
  Absent,
  /// Exact independently observed branch/review facts.
  Observed(Box<DeliveryReceipt>),
  /// Owned review exists but requires metadata repair before publication is complete.
  RepairRequired(Box<DeliveryReceipt>),
  /// The forge accepted PR creation or repair. A separate read supplies the receipt.
  WriteAccepted {
    /// Exact original publication identity.
    delivery_id: String,
    /// Existing PR amended by a repair. Creation can return without a PR number.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    review_identity: Option<String>,
  },
  /// This operation received acknowledgment for advancing the original review branch.
  ReviewBranchUpdated(Box<ReviewBranchUpdateReceipt>),
  /// The original PR contains the exact verified commit, with separate summary evidence.
  ReviewBranchObserved(Box<ReviewBranchObservation>),
  /// Original operation stopped; no absent publication was created.
  Acknowledged {
    /// Original delivery identity.
    delivery_id: String,
  },
  /// Closed classified failure with no raw provider diagnostic or private URL.
  Failure(Failure),
}
/// Bounded provider-independent failure vocabulary for retry/control policy.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FailureClass {
  /// Invalid scope or content, rejected before mutation.
  InvalidRequest,
  /// Installation cannot satisfy this capability.
  Unsupported,
  /// Accepted candidate, ancestry or remote identity conflicts.
  Conflict,
  /// Credential or installation policy requires operator intervention.
  Permanent,
  /// Remote unavailability or unknown response; observe before retry.
  Transient,
  /// Publication stopped before any PR POST or PATCH. Read before dispatching again.
  BeforeWriteTransient,
  /// Original operation was cancelled.
  Cancelled,
  /// Framing or normalized provider response violated its contract.
  ProtocolFault,
  /// Active publication phase returned to a host observing a timeout.
  Timeout(PublicationPhase),
  /// A timeout during publication before the adapter sent any PR POST or PATCH.
  BeforeWriteTimeout(PublicationPhase),
}

impl FailureClass {
  /// Whether this outcome is a cooperative shutdown diagnostic.
  #[must_use]
  pub const fn is_timeout(self) -> bool {
    matches!(self, Self::Timeout(_) | Self::BeforeWriteTimeout(_))
  }
}

/// A host opts into receiving the active phase during cooperative shutdown.
pub const DELIVERY_TIMEOUT_DIAGNOSTIC_ENV: &str = "OCTACITY_DELIVERY_TIMEOUT_DIAGNOSTIC";

/// A host opts into receiving a write acknowledgment before read-back.
pub const DELIVERY_WRITE_ACK_ENV: &str = "OCTACITY_DELIVERY_WRITE_ACK";

/// A host opts into precise pre-write timeouts and retry delays beyond the legacy bound.
pub const DELIVERY_RECOVERY_DETAILS_ENV: &str = "OCTACITY_DELIVERY_RECOVERY_DETAILS";

/// Largest delay accepted by a host using the legacy Delivery response contract.
pub const MAX_LEGACY_DELIVERY_RETRY_MILLIS: u64 = 3_600_000;

/// A verified process host owns containment for Delivery and its subprocesses.
pub const DELIVERY_HOST_CONTAINS_PROCESSES_ENV: &str = "OCTACITY_DELIVERY_HOST_CONTAINS_PROCESSES";

/// Closed publication operations. Never contains a URL, ref, Git output or provider response.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicationPhase {
  /// Preparing or verifying the local candidate.
  PrepareCandidate,
  /// Fetching the pinned base commit into the private scratch repository.
  FetchBase,
  /// Reading the base ref from the forge API.
  ReadBaseRef,
  /// Reading the candidate ref from the forge API.
  ReadCandidateRef,
  /// Reading pull request metadata from the forge API.
  ReadPullRequest,
  /// Pushing the verified candidate branch using the retained lease.
  PushBranch,
  /// Creating the pull request.
  CreatePullRequest,
  /// Updating the existing pull request's managed metadata.
  UpdatePullRequest,
}
impl PublicationPhase {
  /// Whether this phase can have sent a pull request POST or PATCH.
  #[must_use]
  pub const fn writes_pull_request(self) -> bool {
    matches!(self, Self::CreatePullRequest | Self::UpdatePullRequest)
  }
}

/// Failure projection intentionally has no free-form diagnostic field.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
  /// Provider-independent classification.
  pub class: FailureClass,
  /// Optional retry hint in milliseconds, bounded by the consuming operation's deadline.
  pub retry_after_millis: Option<u64>,
}
/// External review state observed from the provider, not inferred from a model.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
  /// Candidate has been delivered for human review.
  Open,
  /// Review was closed externally without merging this candidate.
  Closed,
  /// External merge was observed; this protocol cannot request a merge.
  MergedExternally,
}
/// Bounded external review identity; private provider URLs never cross this seam.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewReference {
  /// Opaque provider identity, not a URL.
  pub identity: String,
  /// Externally observed state.
  pub state: ReviewState,
  /// Exact remote review head.
  pub head: String,
  /// Exact observed review base; external merge may advance it beyond the accepted base.
  pub base: String,
}
/// Exact publication checkpoint suitable for an append-only node result.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeliveryReceipt {
  /// Stable original logical delivery identity.
  pub delivery_id: String,
  /// Exact original repository scope.
  pub repository_id: String,
  /// Exact accepted original base.
  pub base_revision: String,
  /// Exact accepted candidate.
  pub candidate_revision: String,
  /// Exact captured ChangeSet manifest identity.
  pub changeset_digest: String,
  /// Exact accepted Decision/control proof.
  pub decision_digest: String,
  /// Immutable operator provider profile, excluding rotated credential contents.
  pub configuration_digest: String,
  /// Original pinned target policy.
  pub target: TargetPolicy,
  /// Actual published candidate branch, distinct from review state.
  pub branch_reference: String,
  /// Exact remote head. A numbered confirmation of a merged PR can use its retained head after branch deletion.
  pub remote_head: String,
  /// Existing review, or None for an observed partially completed delivery.
  pub review: Option<ReviewReference>,
}
/// Correlated acknowledgment of one conditional append, independent of review metadata.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBranchUpdateReceipt {
  /// Stable identity of this update.
  pub delivery_id: String,
  /// Stable identity of the original publication.
  pub publication_id: String,
  /// Exact repository scope.
  pub repository_id: String,
  /// Forge-native repository identity.
  pub native_repository_id: String,
  /// Original forge review identity.
  pub review_identity: String,
  /// Original base and head refs.
  pub target: TargetPolicy,
  /// Head replaced by the one new commit.
  pub previous_head: String,
  /// Exact newly published head.
  pub remote_head: String,
  /// Independent review decision that authorized the update.
  pub decision_digest: String,
  /// Required verification that authorized the update.
  pub verification_digest: String,
  /// Exact canonical manifest for the new commit.
  pub manifest_digest: String,
  /// Exact installed provider configuration for the update.
  pub configuration_digest: String,
}
/// Exact branch receipt and independently observed review state and summary.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewBranchObservation {
  /// Same receipt identity as an acknowledged conditional append.
  pub receipt: ReviewBranchUpdateReceipt,
  /// Current state of the original review.
  pub state: ReviewState,
  /// Whether the managed verification summary was confirmed on this PR.
  pub summary_confirmed: bool,
  /// New adapters distinguish absence that can authorize a write from an incomplete read.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub summary_status: Option<ReviewSummaryStatus>,
}
/// Qualified managed-comment observation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSummaryStatus {
  /// The exact managed comment was observed.
  Confirmed,
  /// The bounded complete listing contained no managed comment.
  Missing,
  /// The provider could not confirm the comment or establish that a new write is safe.
  Unavailable,
  /// A different comment uses the scoped marker.
  Conflict,
  /// The provider or current grant refused access.
  Forbidden,
}
impl ReviewBranchUpdateReceipt {
  /// Projects the exact intent after the forge acknowledges the conditional update.
  pub fn acknowledged(intent: &ReviewBranchUpdateIntent) -> Self {
    Self {
      delivery_id: intent.delivery_id.clone(),
      publication_id: intent.publication_id.clone(),
      repository_id: intent.repository.repository_id.clone(),
      native_repository_id: intent.native_repository_id.clone(),
      review_identity: intent.review_identity.clone(),
      target: intent.target.clone(),
      previous_head: intent.expected_head.clone(),
      remote_head: intent.candidate_revision.clone(),
      decision_digest: intent.decision_digest.clone(),
      verification_digest: intent.verification_digest.clone(),
      manifest_digest: intent.manifest.sha256.clone(),
      configuration_digest: intent.configuration_digest.clone(),
    }
  }
}
impl From<FailureClass> for Failure {
  fn from(class: FailureClass) -> Self {
    Self {
      class,
      retry_after_millis: None,
    }
  }
}

impl Response {
  /// Checks exact scope and typed outcomes before the owner accepts external facts.
  pub fn validate_for(&self, request: &Request) -> Result<(), ProtocolError> {
    request.validate()?;
    common::require_correlation(
      self.protocol_version,
      &self.request_id,
      request.protocol_version,
      &request.request_id,
    )
    .map_err(|_| ProtocolError::Invalid)?;
    match (&request.command, &self.outcome) {
      (command, Outcome::Failure(failure))
        if matches!(
          failure.class,
          FailureClass::BeforeWriteTransient | FailureClass::BeforeWriteTimeout(_)
        ) =>
      {
        if matches!(command, Command::Publish(_))
          && !matches!(failure.class, FailureClass::BeforeWriteTimeout(phase) if phase.writes_pull_request())
        {
          Ok(())
        } else {
          Err(ProtocolError::Invalid)
        }
      }
      (_, Outcome::Failure(_)) => Ok(()),
      (Command::Observe(_) | Command::ConfirmPublication { .. }, Outcome::Absent) => Ok(()),
      (Command::ObserveReviewBranchUpdate(_) | Command::ObserveReviewBranch(_), Outcome::Absent) => Ok(()),
      (Command::Observe(intent), Outcome::Observed(receipt)) => receipt.validate_for(intent),
      (
        Command::ConfirmPublication {
          intent,
          review_identity,
        },
        Outcome::Observed(receipt),
      ) => {
        receipt.validate_for(intent)?;
        if receipt
          .review
          .as_ref()
          .is_none_or(|review| &review.identity != review_identity)
        {
          return Err(ProtocolError::Invalid);
        }
        Ok(())
      }
      (Command::Observe(intent), Outcome::RepairRequired(receipt)) => {
        receipt.validate_for(intent)?;
        if receipt
          .review
          .as_ref()
          .is_none_or(|review| review.state != ReviewState::Open)
        {
          return Err(ProtocolError::Invalid);
        }
        Ok(())
      }
      (Command::Publish(intent), Outcome::Observed(receipt)) => {
        receipt.validate_for(intent)?;
        if receipt
          .review
          .as_ref()
          .is_none_or(|review| review.state == ReviewState::Closed)
        {
          return Err(ProtocolError::Invalid);
        }
        Ok(())
      }
      (
        Command::Publish(intent),
        Outcome::WriteAccepted {
          delivery_id,
          review_identity,
        },
      ) if delivery_id == &intent.delivery_id => {
        if let Some(identity) = review_identity {
          validate_review_identity(identity)?;
        }
        Ok(())
      }
      (Command::UpdateReviewBranch(intent), Outcome::ReviewBranchUpdated(receipt))
        if **receipt == ReviewBranchUpdateReceipt::acknowledged(intent) =>
      {
        Ok(())
      }
      (Command::ObserveReviewBranch(intent), Outcome::ReviewBranchObserved(observation))
        if observation.receipt == ReviewBranchUpdateReceipt::acknowledged(intent)
          && !observation.summary_confirmed
          && observation.summary_status.is_none() =>
      {
        Ok(())
      }
      (
        Command::ObserveReviewBranchUpdate(intent)
        | Command::ObserveReviewBranchSummary(intent)
        | Command::ReconcileReviewBranchSummary(intent),
        Outcome::ReviewBranchObserved(observation),
      ) if observation.receipt == ReviewBranchUpdateReceipt::acknowledged(&intent.update)
        && (self.protocol_version == REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION || observation.summary_status.is_some())
        && observation
          .summary_status
          .is_none_or(|status| (status == ReviewSummaryStatus::Confirmed) == observation.summary_confirmed) =>
      {
        Ok(())
      }
      (Command::Cancel { target_delivery_id }, Outcome::Acknowledged { delivery_id })
        if delivery_id == target_delivery_id =>
      {
        Ok(())
      }
      _ => Err(ProtocolError::Invalid),
    }
  }
}
impl DeliveryReceipt {
  /// Validates actual head and stable identities without silently substituting a candidate.
  pub fn validate_for(&self, intent: &DeliveryIntent) -> Result<(), ProtocolError> {
    intent.validate()?;
    if self.delivery_id != intent.delivery_id
      || self.repository_id != intent.repository.repository_id
      || self.base_revision != intent.base_revision
      || self.candidate_revision != intent.candidate_revision
      || self.changeset_digest != intent.changeset_digest
      || self.configuration_digest != intent.configuration_digest
      || self.decision_digest != intent.decision_digest
      || self.target != intent.target
      || self.branch_reference != intent.target.candidate_reference
      || self.remote_head != intent.candidate_revision
    {
      return Err(ProtocolError::Invalid);
    }
    if let Some(review) = &self.review {
      validate_review_identity(&review.identity)?;
      field(&review.base)?;
      if review.head != intent.candidate_revision
        || (review.state != ReviewState::MergedExternally && review.base != intent.base_revision)
      {
        return Err(ProtocolError::Invalid);
      }
    }
    Ok(())
  }
}

fn validate_review_identity(identity: &str) -> Result<(), ProtocolError> {
  field(identity)?;
  if !identity
    .bytes()
    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.:".contains(&byte))
  {
    return Err(ProtocolError::Invalid);
  }
  Ok(())
}
