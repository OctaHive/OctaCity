use async_trait::async_trait;
use octacity_server_domain::Timestamp;
use octacity_server_factory::{FactoryDigest, FactoryRunId, FactorySafeText, NodeAttempt};

use crate::{
  ClaimFactoryOutbox, ClaimFactoryRun, ClaimFactoryRunOutcome, ClaimFactoryRuns, ClaimedFactoryOutbox,
  ClaimedFactoryRun, CommitFactoryRunTransition, CommitFactoryRunTransitionOutcome, FactoryOutboxRecord,
  FactoryRunDiagnosticPage, FactoryRunSnapshot, ListFactoryRunDiagnostics, SettleFactoryOutbox, StoreError,
};

/// Verified review identity frozen before Delivery contacts the provider.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryReviewPublicationCheckpoint {
  /// Native review identity originally authorized for this update.
  pub review: FactorySafeText,
  /// Earliest allowed provider call after a rate limit.
  pub retry_at: Option<Timestamp>,
}

/// Backend-neutral atomic operations for durable Factory Run reconciliation.
///
/// The port exposes complete use cases rather than table CRUD: a bounded
/// snapshot read, append-only ownership claims, one fenced aggregate
/// transition, and fenced recovery of durable external side effects.
#[async_trait]
pub trait FactoryRunStore: Send + Sync {
  /// Loads bounded execution state and current ownership for one Run.
  /// Complete ownership and audit history use paged diagnostics.
  async fn factory_run_snapshot(&self, run_id: FactoryRunId) -> Result<FactoryRunSnapshot, StoreError>;

  /// Lists one typed bounded diagnostic collection in stable identity order.
  async fn list_factory_run_diagnostics(
    &self,
    request: ListFactoryRunDiagnostics,
  ) -> Result<FactoryRunDiagnosticPage, StoreError>;

  /// Appends one exclusive claim or returns its exact prior result.
  async fn claim_factory_run(&self, request: ClaimFactoryRun) -> Result<ClaimFactoryRunOutcome, StoreError>;

  /// Atomically claims a deterministic bounded set of eligible Runs.
  /// A live owner may renew after committed progress; another owner waits for
  /// expiry. Renewal appends a new fence, so stale transitions still conflict.
  async fn claim_factory_runs(&self, request: ClaimFactoryRuns) -> Result<Vec<ClaimedFactoryRun>, StoreError>;

  /// Atomically appends immutable history, audit and outbox rows and then
  /// advances the current projection under the expected version and fence.
  async fn commit_factory_run_transition(
    &self,
    request: CommitFactoryRunTransition,
  ) -> Result<CommitFactoryRunTransitionOutcome, StoreError>;

  /// Reads the sealed destination and provider cooldown for one exact review update.
  async fn factory_review_publication_checkpoint(
    &self,
    _run: FactoryRunId,
    _key: FactoryDigest,
  ) -> Result<Option<FactoryReviewPublicationCheckpoint>, StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Seals a verified destination or extends its cooldown without changing its identity.
  async fn save_factory_review_publication_checkpoint(
    &self,
    _run: FactoryRunId,
    _key: FactoryDigest,
    _checkpoint: &FactoryReviewPublicationCheckpoint,
  ) -> Result<(), StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Claims a bounded due batch, taking over expired unknown outcomes by the same stable operation identity.
  async fn claim_factory_outbox(&self, request: ClaimFactoryOutbox) -> Result<Vec<ClaimedFactoryOutbox>, StoreError>;

  /// Reads only the completed attempt that produced a Run outbox record's input.
  async fn factory_outbox_attempt(&self, _record: &FactoryOutboxRecord) -> Result<Option<NodeAttempt>, StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Irrevocably reserves one non-idempotent write under the live outbox claim.
  /// False means another call may already have sent it. A retry of the same
  /// claim receives false too, including after an unknown reservation result.
  async fn reserve_factory_outbox_write(
    &self,
    _claimed: &FactoryOutboxRecord,
    _at: Timestamp,
  ) -> Result<bool, StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Appends one fenced delivered, retry, or terminal-failure observation.
  async fn settle_factory_outbox(&self, request: SettleFactoryOutbox) -> Result<FactoryOutboxRecord, StoreError>;
}
