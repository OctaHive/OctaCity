//! Durable, code-owned target proof for an external review update.
use octacity_server_domain::Timestamp;
use octacity_server_factory::{FactoryClaim, FactoryDigest, FactoryRunId, FactorySafeText, NodeAttempt, NodeAttemptId};
use octacity_server_store::{
  FactoryPublicationReservation, FactoryPublicationWriteClaim, FactoryReviewPublicationCheckpoint,
  FactoryReviewUpdateDispatch, StoreError,
};
use sqlx::{PgPool, Postgres, Transaction, types::Json};
use std::{
  collections::BTreeSet,
  time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::time::{Instant, timeout_at};

use super::{LockedRun, conflict, lock_run, locked_observation_time, read_claim_with_mode};
use crate::{
  database::{CancellationSafeCheckout, begin_factory_run, settle_cancellable_transaction, unavailable},
  discovery::timestamp,
};

fn local_deadline(expires_at: Timestamp) -> Option<Instant> {
  let millis = u64::try_from(expires_at.unix_millis()).ok()?;
  let end = UNIX_EPOCH.checked_add(Duration::from_millis(millis))?;
  let remaining = end.duration_since(SystemTime::now()).ok()?;
  Instant::now().checked_add(remaining)
}

pub(crate) async fn reserved(
  pool: &PgPool,
  run: FactoryRunId,
  attempt: NodeAttemptId,
  expires_at: Timestamp,
) -> Result<bool, StoreError> {
  let deadline = local_deadline(expires_at).ok_or(StoreError::Unavailable)?;
  timeout_at(deadline, async {
    let mut checkout = CancellationSafeCheckout::acquire(pool).await?;
    let result = async {
      let mut transaction = begin_factory_run(checkout.connection(), true).await?;
      let exists = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM factory_publication_write_reservations reservation \
          JOIN factory_node_attempts node ON node.id = reservation.attempt_id WHERE node.id = $1 AND node.run_id = $2)",
      )
      .bind(attempt.as_uuid())
      .bind(run.as_uuid())
      .fetch_one(&mut *transaction)
      .await
      .map_err(unavailable);
      settle_cancellable_transaction(transaction, exists).await
    }
    .await;
    checkout.finish(result)?
  })
  .await
  .map_err(|_| StoreError::Unavailable)?
}

pub(crate) async fn reserve(
  pool: &PgPool,
  request: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
) -> Result<FactoryPublicationReservation, StoreError> {
  let Some(deadline) = local_deadline(expires_at) else {
    return Ok(FactoryPublicationReservation::NotDispatched);
  };
  let Ok(Ok(mut checkout)) = timeout_at(deadline, CancellationSafeCheckout::acquire(pool)).await else {
    return Ok(FactoryPublicationReservation::NotDispatched);
  };
  // After SQL starts, losing the result can leave a committed reservation.
  timeout_at(deadline, async {
    let result = async {
      let mut transaction = begin_factory_run(checkout.connection(), false).await?;
      let reserved = reserve_locked(&mut transaction, request, expires_at).await;
      settle_cancellable_transaction(transaction, reserved).await
    }
    .await;
    match checkout.finish(result)? {
      Ok(true) => Ok(FactoryPublicationReservation::Reserved),
      Ok(false) => Ok(FactoryPublicationReservation::AlreadyReserved),
      Err(StoreError::Unavailable) => Ok(FactoryPublicationReservation::NotDispatched),
      Err(error) => Err(error),
    }
  })
  .await
  .map_err(|_| StoreError::Unavailable)?
}

pub(crate) async fn dispatch_update(
  pool: &PgPool,
  request: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
  dispatch: FactoryReviewUpdateDispatch<'_>,
) -> Result<(), StoreError> {
  let deadline = local_deadline(expires_at).ok_or_else(conflict)?;
  timeout_at(deadline, async {
    let mut checkout = CancellationSafeCheckout::acquire(pool).await?;
    let result = async {
      let mut transaction = begin_factory_run(checkout.connection(), false).await?;
      let reserved = reserve_handoff(&mut transaction, request, expires_at).await;
      let expires_at = settle_cancellable_transaction(transaction, reserved).await??;
      let mut transaction = begin_factory_run(checkout.connection(), false).await?;
      let sent = send_handoff(&mut transaction, request, expires_at, dispatch).await;
      settle_cancellable_transaction(transaction, sent).await
    }
    .await;
    checkout.finish(result)?
  })
  .await
  .map_err(|_| StoreError::Unavailable)?
}

pub(super) async fn review_handoff_active(
  transaction: &mut Transaction<'_, Postgres>,
  run: FactoryRunId,
) -> Result<bool, StoreError> {
  Ok(!active_review_handoffs(transaction, &[run.as_uuid()]).await?.is_empty())
}

/// Reads committed handoffs for the requested Run IDs using the database clock.
pub(super) async fn active_review_handoffs(
  transaction: &mut Transaction<'_, Postgres>,
  runs: &[uuid::Uuid],
) -> Result<BTreeSet<uuid::Uuid>, StoreError> {
  if runs.is_empty() {
    return Ok(BTreeSet::new());
  }
  let active = sqlx::query_scalar(
    "SELECT run_id FROM factory_review_update_handoffs WHERE run_id=ANY($1) AND expires_at>clock_timestamp()",
  )
  .bind(runs)
  .fetch_all(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(active.into_iter().collect())
}

async fn reserve_handoff(
  transaction: &mut Transaction<'_, Postgres>,
  request: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
) -> Result<Timestamp, StoreError> {
  let (expires_at, _) = review_update_window(transaction, request, expires_at).await?;
  let reserved = sqlx::query(
    "INSERT INTO factory_review_update_handoffs AS handoff (run_id,handoff_id,expires_at) \
     VALUES($1,$2,to_timestamp($3::double precision / 1000.0)) \
     ON CONFLICT (run_id) DO UPDATE SET handoff_id=EXCLUDED.handoff_id, expires_at=EXCLUDED.expires_at \
     WHERE handoff.expires_at<=clock_timestamp()",
  )
  .bind(request.run_id.as_uuid())
  .bind(request.reservation_id.as_bytes().as_slice())
  .bind(expires_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if reserved.rows_affected() != 1 {
    return Err(conflict());
  }
  Ok(expires_at)
}

async fn send_handoff(
  transaction: &mut Transaction<'_, Postgres>,
  request: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
  mut dispatch: FactoryReviewUpdateDispatch<'_>,
) -> Result<(), StoreError> {
  let (_, deadline) = review_update_window(transaction, request, expires_at).await?;
  // The committed admission covers a backend that disconnects while this pipe
  // write is in flight. On an uncertain send, keep it until its original cutoff.
  timeout_at(
    deadline,
    std::future::poll_fn(|context| {
      // Tokio polls the inner future first even when its timer is ready.
      if Instant::now() >= deadline {
        return std::task::Poll::Ready(Err(StoreError::Unavailable));
      }
      dispatch.as_mut().poll(context).map(Ok)
    }),
  )
  .await
  .map_err(|_| StoreError::Unavailable)??;
  let removed = sqlx::query("DELETE FROM factory_review_update_handoffs WHERE run_id=$1 AND handoff_id=$2")
    .bind(request.run_id.as_uuid())
    .bind(request.reservation_id.as_bytes().as_slice())
    .execute(&mut **transaction)
    .await
    .map_err(unavailable)?;
  if removed.rows_affected() != 1 {
    return Err(conflict());
  }
  Ok(())
}

async fn review_update_window(
  transaction: &mut Transaction<'_, Postgres>,
  request: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
) -> Result<(Timestamp, Instant), StoreError> {
  let locked = lock_run(transaction, request.run_id).await?;
  let (claim, attempt_deadline, confirmation) = publication_authority(transaction, &locked, request).await?;
  if confirmation {
    return Err(conflict());
  }
  let checked_at = Instant::now();
  let now = verify_live_claim(transaction, request, claim).await?;
  let expires_at = expires_at.min(claim.expires_at());
  let dispatch_until = expires_at.min(attempt_deadline);
  let remaining = u64::try_from(dispatch_until.unix_millis() - now.unix_millis()).map_err(|_| conflict())?;
  let deadline = checked_at
    .checked_add(Duration::from_millis(remaining))
    .filter(|deadline| Instant::now() < *deadline)
    .ok_or_else(conflict)?;
  Ok((expires_at, deadline))
}

async fn reserve_locked(
  transaction: &mut Transaction<'_, Postgres>,
  request: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
) -> Result<bool, StoreError> {
  let locked = lock_run(transaction, request.run_id).await?;
  let (claim, deadline, confirmation) = publication_authority(transaction, &locked, request).await?;
  if confirmation {
    return Err(conflict());
  }
  let reservation = sqlx::query(
    "INSERT INTO factory_publication_write_reservations (attempt_id, fence, reservation_id) VALUES ($1, $2, $3) \
     ON CONFLICT (attempt_id) DO NOTHING",
  )
  .bind(request.attempt_id.as_uuid())
  .bind(request.fence.digest().as_bytes().as_slice())
  .bind(request.reservation_id.as_bytes().as_slice())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if verify_live_claim(transaction, request, claim).await? >= deadline.min(expires_at) {
    return Err(conflict());
  }
  Ok(reservation.rows_affected() == 1)
}

pub(super) async fn remove_reservation(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &LockedRun,
  request: FactoryPublicationWriteClaim,
) -> Result<(), StoreError> {
  let (claim, _, _) = publication_authority(transaction, locked, request).await?;
  let removed = sqlx::query(
    "DELETE FROM factory_publication_write_reservations WHERE attempt_id = $1 AND fence = $2 AND reservation_id = $3",
  )
  .bind(request.attempt_id.as_uuid())
  .bind(request.fence.digest().as_bytes().as_slice())
  .bind(request.reservation_id.as_bytes().as_slice())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if removed.rows_affected() != 1 {
    return Err(conflict());
  }
  // A positive no-write observation can settle after the attempt stops accepting dispatch.
  verify_live_claim(transaction, request, claim).await?;
  Ok(())
}

async fn publication_authority(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &LockedRun,
  request: FactoryPublicationWriteClaim,
) -> Result<(FactoryClaim, Timestamp, bool), StoreError> {
  if locked.run.state().is_terminal()
    || locked.lifecycle.cancellation_requested
    || locked.lifecycle.flow_failure.is_some()
    || locked.lifecycle.input_rejection.is_some()
  {
    return Err(conflict());
  }
  let (record, confirmation) = read_claim_with_mode(
    transaction,
    locked.claim_id.ok_or_else(conflict)?,
    locked.has_publication_ack(),
  )
  .await?
  .ok_or_else(conflict)?;
  let claim = record.claim;
  claim
    .verify_fence(request.fence, request.observed_at)
    .map_err(|_| conflict())?;
  let Json(attempt): Json<NodeAttempt> = sqlx::query_scalar(
    "SELECT node.node_attempt FROM factory_node_attempts node WHERE node.id = $1 AND node.run_id = $2 \
     AND node.node_kind = 'trusted_action' AND node.workflow_cycle_id = ( \
       SELECT id FROM factory_workflow_cycles WHERE flow_run_id = node.flow_run_id ORDER BY cycle_number DESC LIMIT 1) \
     AND NOT EXISTS (SELECT 1 FROM factory_node_attempt_completions WHERE node_attempt_id = node.id) \
     AND NOT EXISTS (SELECT 1 FROM factory_node_stops WHERE node_attempt_id = node.id)",
  )
  .bind(request.attempt_id.as_uuid())
  .bind(request.run_id.as_uuid())
  .fetch_optional(&mut **transaction)
  .await
  .map_err(unavailable)?
  .ok_or_else(conflict)?;
  Ok((claim, attempt.deadline(), confirmation))
}

async fn verify_live_claim(
  transaction: &mut Transaction<'_, Postgres>,
  request: FactoryPublicationWriteClaim,
  claim: FactoryClaim,
) -> Result<Timestamp, StoreError> {
  // The request can wait for a Run or reservation lock before reaching this point.
  let now = locked_observation_time(transaction, request.observed_at).await?;
  claim.verify_fence(request.fence, now).map_err(|_| conflict())?;
  Ok(now)
}

pub(crate) async fn read(
  pool: &PgPool,
  run: FactoryRunId,
  key: FactoryDigest,
) -> Result<Option<FactoryReviewPublicationCheckpoint>, StoreError> {
  let row: Option<(String, Option<i64>)> = sqlx::query_as(
    "SELECT review_identity, retry_at_millis \
     FROM factory_review_publication_checkpoints WHERE run_id=$1 AND operation_id=$2",
  )
  .bind(run.as_uuid())
  .bind(key.as_bytes().to_vec())
  .fetch_optional(pool)
  .await
  .map_err(unavailable)?;
  row
    .map(|(review, retry_at)| {
      Ok(FactoryReviewPublicationCheckpoint {
        review: FactorySafeText::new(review).map_err(|_| StoreError::Unavailable)?,
        retry_at: retry_at.map(timestamp).transpose()?,
      })
    })
    .transpose()
}

pub(crate) async fn save(
  pool: &PgPool,
  run: FactoryRunId,
  key: FactoryDigest,
  checkpoint: &FactoryReviewPublicationCheckpoint,
) -> Result<(), StoreError> {
  let updated = sqlx::query(
    "INSERT INTO factory_review_publication_checkpoints AS checkpoint \
       (run_id, operation_id, review_identity, retry_at_millis) \
     SELECT id, $2, $3, $4 FROM factory_runs WHERE id = $1 AND visible FOR UPDATE \
     ON CONFLICT (run_id, operation_id) DO UPDATE \
       SET retry_at_millis = GREATEST(checkpoint.retry_at_millis, EXCLUDED.retry_at_millis) \
     WHERE checkpoint.review_identity = EXCLUDED.review_identity",
  )
  .bind(run.as_uuid())
  .bind(key.as_bytes().to_vec())
  .bind(checkpoint.review.as_str())
  .bind(checkpoint.retry_at.map(|at| at.unix_millis()))
  .execute(pool)
  .await
  .map_err(unavailable)?;
  if updated.rows_affected() != 1 {
    return Err(conflict());
  }
  Ok(())
}
