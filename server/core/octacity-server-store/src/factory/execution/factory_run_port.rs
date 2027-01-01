use async_trait::async_trait;
use octacity_server_domain::Timestamp;
use octacity_server_factory::{
  FactoryClaimFence, FactoryDigest, FactoryRunId, FactoryRunVersion, FactorySafeText, NodeAttempt, NodeAttemptId,
};
use std::{future::Future, pin::Pin};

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

/// Authority for a PR write on the current publication attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FactoryPublicationWriteClaim {
  /// Run that owns the publication attempt.
  pub run_id: FactoryRunId,
  /// Exact attempt that must recover any possibly applied write.
  pub attempt_id: NodeAttemptId,
  /// Fence of the live observer.
  pub fence: FactoryClaimFence,
  /// Dispatch identity. A late release cannot clear a later reservation under the same fence.
  pub reservation_id: FactoryDigest,
  /// Trusted time at which the caller requests the operation.
  pub observed_at: Timestamp,
}

/// Result of trying to obtain the one write reservation for a publication attempt.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryPublicationReservation {
  /// This caller durably reserved the write and may proceed under its fence.
  Reserved,
  /// A retained reservation permits only observation of the original publication.
  AlreadyReserved,
  /// This caller could not acquire a connection or confirmed rollback of its reservation.
  NotDispatched,
}

/// Local handoff of a prepared branch update, bounded by the current attempt and lease.
pub type FactoryReviewUpdateDispatch<'a> = Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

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

  /// Acquires a preemptible, read-only claim for a durable PR acknowledgment.
  /// A regular pass may replace this claim before its expiry.
  async fn try_claim_publication_confirmation(
    &self,
    _request: ClaimFactoryRun,
    _timeout: std::time::Duration,
  ) -> Result<ClaimFactoryRunOutcome, StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Atomically claims a deterministic bounded set of eligible Runs.
  /// A live owner may renew after committed progress; another owner waits for
  /// expiry. Renewal appends a new fence, so stale transitions still conflict.
  /// An exact replay can return a current claim but skips a superseded or yielded fence.
  async fn claim_factory_runs(&self, request: ClaimFactoryRuns) -> Result<Vec<ClaimedFactoryRun>, StoreError>;

  /// Attempts to yield an exact live claim without waiting for a competing owner or advancing the journal.
  /// When the store is busy the current lease may expire normally.
  async fn yield_factory_run_claim(
    &self,
    _run_id: FactoryRunId,
    _expected_version: FactoryRunVersion,
    _claim_id: FactoryDigest,
    _observed_at: Timestamp,
  ) -> Result<(), StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Atomically appends immutable history, audit and outbox rows and then
  /// advances the current projection under the expected version and fence.
  /// New action recovery information yields the current claim in the same commit.
  async fn commit_factory_run_transition(
    &self,
    request: CommitFactoryRunTransition,
  ) -> Result<CommitFactoryRunTransitionOutcome, StoreError>;

  /// Checks before the publication deadline whether an earlier caller may have sent the PR write.
  async fn factory_publication_write_reserved(
    &self,
    _run_id: FactoryRunId,
    _attempt_id: NodeAttemptId,
    _expires_at: Timestamp,
  ) -> Result<bool, StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Grants one fenced dispatch. Replays return the existing reservation outcome.
  /// Pool acquisition and lock waits are bounded by the caller's publication deadline.
  async fn reserve_factory_publication_write(
    &self,
    _claim: FactoryPublicationWriteClaim,
    _expires_at: Timestamp,
  ) -> Result<FactoryPublicationReservation, StoreError> {
    Err(StoreError::Unavailable)
  }

  /// Dispatches a prepared branch update under the Run lock before the attempt and lease deadlines.
  /// The handoff only sends the command. Waiting for the provider happens outside the lock.
  /// Losing the database session during an uncertain send keeps the admission until the lease expires.
  async fn dispatch_factory_review_update<'dispatch>(
    &self,
    _claim: FactoryPublicationWriteClaim,
    _expires_at: Timestamp,
    _dispatch: FactoryReviewUpdateDispatch<'dispatch>,
  ) -> Result<(), StoreError> {
    Err(StoreError::Unavailable)
  }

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
