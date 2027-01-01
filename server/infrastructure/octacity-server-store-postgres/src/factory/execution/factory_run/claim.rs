use octacity_server_domain::{EntityKind, Timestamp};
use octacity_server_factory::{FactoryDigest, FactoryRunId, FactoryRunVersion, FactoryWipUsage};
use octacity_server_store::{
  ClaimFactoryRun, ClaimFactoryRunOutcome, ClaimFactoryRuns, ClaimedFactoryRun, FactoryAuditFact,
  FactoryRunClaimRecord, MutationDisposition, StoreError, StoreInputError, StoreOperation,
};
use sqlx::{Connection as _, PgPool, Postgres, Transaction};

use super::{
  ClaimInsertion, conflict, insert_audit, insert_claim, lock_run, locked_observation_time, read_audit, read_claim,
  read_claim_with_mode, try_insert_claim,
};
use crate::database::{
  CancellationSafeCheckout, NowaitRow, begin_factory_run, nowait_row, settle_cancellable_transaction, unavailable,
};

pub(crate) async fn claim(pool: &PgPool, request: ClaimFactoryRun) -> Result<ClaimFactoryRunOutcome, StoreError> {
  if request.audit.operation.as_str() == ClaimFactoryRun::PUBLICATION_CONFIRMATION_OPERATION {
    return Err(conflict());
  }
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let locked = lock_run(&mut transaction, request.run_id).await?;
  let outcome = claim_locked(&mut transaction, &locked, request).await?;
  transaction.commit().await.map_err(unavailable)?;
  Ok(outcome)
}

pub(crate) async fn try_claim(pool: &PgPool, request: ClaimFactoryRun) -> Result<ClaimFactoryRunOutcome, StoreError> {
  if request.audit.operation.as_str() != ClaimFactoryRun::PUBLICATION_CONFIRMATION_OPERATION
    || request.audit.request_identity_digest != request.record.id
  {
    return Err(conflict());
  }
  let mut checkout = CancellationSafeCheckout::acquire(pool).await?;
  let result = async {
    let mut transaction = begin_factory_run(checkout.connection(), false).await?;
    let outcome = claim_confirmation_locked(&mut transaction, request).await;
    settle_cancellable_transaction(transaction, outcome).await
  }
  .await;
  checkout.finish(result)?
}

async fn claim_confirmation_locked(
  transaction: &mut Transaction<'_, Postgres>,
  request: ClaimFactoryRun,
) -> Result<ClaimFactoryRunOutcome, StoreError> {
  let locked = lock_run_nowait(transaction, request.run_id).await?;
  if locked.claim_id.is_some_and(|id| id != request.record.id)
    || locked.lifecycle.cancellation_requested
    || !locked.has_publication_ack()
  {
    return Err(conflict());
  }
  let lease = request.record.claim;
  let outcome = claim_locked(transaction, &locked, request).await?;
  let at = locked_observation_time(transaction, lease.claimed_at()).await?;
  lease.verify_fence(lease.fence(), at).map_err(|_| conflict())?;
  Ok(outcome)
}

async fn lock_run_nowait(
  transaction: &mut Transaction<'_, Postgres>,
  run_id: FactoryRunId,
) -> Result<super::LockedRun, StoreError> {
  // Lock stable identities before loading the version and checkpoint in a fresh statement.
  let row = sqlx::query_scalar::<_, uuid::Uuid>(
    "SELECT run.id FROM factory_runs run JOIN factory_run_current current ON current.run_id = run.id \
     WHERE run.id = $1 AND run.visible FOR UPDATE OF run, current NOWAIT",
  )
  .bind(run_id.as_uuid())
  .fetch_optional(&mut **transaction)
  .await;
  match nowait_row(row)? {
    NowaitRow::Locked(_) => super::read_run(transaction, run_id).await,
    NowaitRow::Contended => Err(conflict()),
    NowaitRow::Missing => Err(StoreError::NotFound {
      entity: EntityKind::FactoryRun,
    }),
  }
}

async fn claim_locked(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &super::LockedRun,
  request: ClaimFactoryRun,
) -> Result<ClaimFactoryRunOutcome, StoreError> {
  if let Some(existing) = read_claim(transaction, request.record.id).await? {
    let audit = read_audit(transaction, request.audit.id).await?;
    if existing != request.record || audit.as_ref() != Some(&request.audit) || locked.claim_id != Some(existing.id) {
      return Err(conflict());
    }
    return Ok(ClaimFactoryRunOutcome {
      disposition: MutationDisposition::Replayed,
      record: existing,
    });
  }
  if super::publication_checkpoint::review_handoff_active(transaction, request.run_id).await? {
    return Err(conflict());
  }
  validate_claim(transaction, locked, &request, false).await?;
  insert_claim(transaction, request.run_id, &request.record).await?;
  insert_audit(transaction, &request.audit).await?;
  update_current_claim(transaction, request.run_id, Some(request.record.id)).await?;
  Ok(ClaimFactoryRunOutcome {
    disposition: MutationDisposition::Applied,
    record: request.record,
  })
}

pub(crate) async fn claim_batch(
  pool: &PgPool,
  request: ClaimFactoryRuns,
) -> Result<Vec<ClaimedFactoryRun>, StoreError> {
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let run_ids: Vec<uuid::Uuid> = sqlx::query_scalar(
    "SELECT run.id FROM factory_runs AS run \
     JOIN factory_run_current AS current ON current.run_id = run.id \
     LEFT JOIN factory_run_claims AS claim ON claim.id = current.claim_id \
     WHERE run.visible AND run.state NOT IN ('cancelled', 'completed') \
       AND NOT EXISTS (SELECT 1 FROM factory_review_update_handoffs AS handoff \
         WHERE handoff.run_id=run.id AND handoff.expires_at>clock_timestamp()) \
       AND (current.claim_id IS NULL \
         OR claim.expires_at <= to_timestamp($1::double precision / 1000.0) \
         OR (claim.owner = $2 \
           AND claim.claimed_at = to_timestamp($1::double precision / 1000.0) \
           AND claim.expires_at = to_timestamp($3::double precision / 1000.0)) \
         OR (claim.owner = $2 AND claim.claimed_at <= to_timestamp($1::double precision / 1000.0) \
           AND EXISTS (SELECT 1 FROM factory_lifecycle_checkpoints AS checkpoint \
             WHERE checkpoint.id = current.lifecycle_checkpoint_id \
               AND checkpoint.recorded_at >= claim.claimed_at \
               AND checkpoint.recorded_at <= to_timestamp($1::double precision / 1000.0))) \
         OR (run.state = 'waiting' AND EXISTS (SELECT 1 FROM factory_audit_links AS audit \
           WHERE audit.run_id = run.id AND audit.operation = $5 AND audit.request_identity_digest = claim.id))) \
       AND NOT EXISTS (SELECT 1 FROM factory_lifecycle_checkpoints AS waiting \
         CROSS JOIN LATERAL jsonb_each(waiting.lifecycle -> 'recovering_actions') AS recovery \
         WHERE run.state = 'waiting' AND waiting.id = current.lifecycle_checkpoint_id \
           AND NOT waiting.cancellation_requested AND (recovery.value ->> 'retry_at')::bigint > $1) \
     ORDER BY run.updated_at, run.id \
     FOR UPDATE OF run SKIP LOCKED LIMIT $4",
  )
  .bind(request.observed_at.unix_millis())
  .bind(request.owner.as_str())
  .bind(request.claim_expires_at.unix_millis())
  .bind(i64::from(request.limit.get()))
  .bind(ClaimFactoryRun::PUBLICATION_CONFIRMATION_OPERATION)
  .fetch_all(&mut *transaction)
  .await
  .map_err(unavailable)?;

  // The selection snapshot may predate an admission committed just before the Run lock.
  let gated = super::publication_checkpoint::active_review_handoffs(&mut transaction, &run_ids).await?;
  let mut claimed = Vec::with_capacity(run_ids.len());
  for raw_run_id in run_ids {
    if gated.contains(&raw_run_id) {
      continue;
    }
    let run_id = FactoryRunId::from_uuid(raw_run_id).map_err(|_| StoreError::Unavailable)?;
    let locked = lock_run(&mut transaction, run_id).await?;
    let expected_version = locked.run.version();
    if let Some(current_id) = locked.claim_id {
      let (current, confirmation) = read_claim_with_mode(&mut transaction, current_id, locked.has_publication_ack())
        .await?
        .ok_or(StoreError::Unavailable)?;
      if request.matches_claim(&current) && !confirmation {
        claimed.push(ClaimedFactoryRun {
          run_id,
          disposition: MutationDisposition::Replayed,
          expected_version,
          record: current,
          publication_confirmation_deadline: publication_confirmation_deadline(&mut transaction, &locked).await?,
          wip_usage: wip_usage(&mut transaction, &locked).await?,
        });
        continue;
      }
    }
    let direct = request.for_run(run_id, expected_version)?;
    validate_claim(&mut transaction, &locked, &direct, true).await?;
    let ClaimFactoryRun { record, audit, .. } = direct;
    if !try_insert_claim(&mut transaction, run_id, &record, ClaimInsertion::Batch).await? {
      // The poll was already recorded for this Run, possibly at an earlier version.
      continue;
    }
    insert_audit(&mut transaction, &audit).await?;
    update_current_claim(&mut transaction, run_id, Some(record.id)).await?;
    claimed.push(ClaimedFactoryRun {
      run_id,
      disposition: MutationDisposition::Applied,
      expected_version,
      record,
      publication_confirmation_deadline: publication_confirmation_deadline(&mut transaction, &locked).await?,
      wip_usage: wip_usage(&mut transaction, &locked).await?,
    });
  }
  transaction.commit().await.map_err(unavailable)?;
  Ok(claimed)
}

async fn publication_confirmation_deadline(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &super::LockedRun,
) -> Result<Option<Timestamp>, StoreError> {
  let attempts: Vec<_> = locked
    .lifecycle
    .acknowledged_publications()
    .map(|id| id.as_uuid())
    .collect();
  if attempts.is_empty() {
    return Ok(None);
  }
  // This is a scheduling hint. Invalid attempt data is handled when loading
  // the individual Run and must not prevent neighboring claims from committing.
  let deadlines: Vec<String> = sqlx::query_scalar(
    "SELECT node_attempt ->> 'deadline' FROM factory_node_attempts \
     WHERE run_id = $1 AND id = ANY($2) AND jsonb_typeof(node_attempt -> 'deadline') = 'number'",
  )
  .bind(locked.run.id().as_uuid())
  .bind(&attempts)
  .fetch_all(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(
    deadlines
      .into_iter()
      .filter_map(|deadline| deadline.parse::<i64>().ok())
      .filter_map(|millis| Timestamp::from_unix_millis(millis).ok())
      .min(),
  )
}

pub(crate) async fn yield_claim(
  pool: &PgPool,
  run_id: FactoryRunId,
  expected_version: FactoryRunVersion,
  claim_id: FactoryDigest,
  observed_at: Timestamp,
) -> Result<(), StoreError> {
  let mut checkout = CancellationSafeCheckout::try_acquire(pool)?;
  let result = async {
    // NOWAIT covers row locks only. Use PostgreSQL's smallest nonzero lock
    // timeout for relation locks, including locks acquired by the updates.
    let mut transaction = checkout
      .connection()
      .begin_with("BEGIN; SET LOCAL lock_timeout = '1ms'")
      .await
      .map_err(unavailable)?;
    let outcome = yield_locked(&mut transaction, run_id, expected_version, claim_id, observed_at).await;
    settle_cancellable_transaction(transaction, outcome).await
  }
  .await;
  checkout.finish(result)?
}

async fn yield_locked(
  transaction: &mut Transaction<'_, Postgres>,
  run_id: FactoryRunId,
  expected_version: FactoryRunVersion,
  claim_id: FactoryDigest,
  observed_at: Timestamp,
) -> Result<(), StoreError> {
  let locked = lock_run_nowait(transaction, run_id).await?;
  if locked.run.version() != expected_version || locked.claim_id != Some(claim_id) {
    return Err(conflict());
  }
  if super::publication_checkpoint::review_handoff_active(transaction, run_id).await? {
    return Err(conflict());
  }
  let record = read_claim(transaction, claim_id)
    .await?
    .ok_or(StoreError::Unavailable)?;
  let claim = record.claim;
  let at = if locked.has_publication_ack() {
    locked_observation_time(transaction, observed_at).await?
  } else {
    observed_at
  };
  claim.verify_fence(claim.fence(), at).map_err(|_| conflict())?;
  update_current_claim(transaction, run_id, None).await?;
  // Keep the existing indexed queue order fair without changing the user-visible Run version.
  sqlx::query("UPDATE factory_runs SET updated_at = GREATEST(updated_at, to_timestamp($2::double precision / 1000.0)) WHERE id = $1")
    .bind(run_id.as_uuid())
    .bind(observed_at.unix_millis())
    .execute(&mut **transaction)
    .await
    .map_err(unavailable)?;
  Ok(())
}

async fn validate_claim(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &super::LockedRun,
  request: &ClaimFactoryRun,
  replace_confirmation: bool,
) -> Result<(), StoreError> {
  if request.expected_version != locked.run.version() {
    return Err(conflict());
  }
  if let Some(current_id) = locked.claim_id {
    let (current, confirmation) = read_claim_with_mode(
      transaction,
      current_id,
      replace_confirmation && locked.has_publication_ack(),
    )
    .await?
    .ok_or(StoreError::Unavailable)?;
    if current.claim.expires_at() > request.record.claim.claimed_at()
      && !(current.owner == request.record.owner
        && current.claim.claimed_at() <= request.record.claim.claimed_at()
        && locked.lifecycle.recorded_at >= current.claim.claimed_at()
        && locked.lifecycle.recorded_at <= request.record.claim.claimed_at())
      && !confirmation
    {
      return Err(conflict());
    }
  }
  let canonical = FactoryRunClaimRecord::new(request.run_id, request.record.owner.clone(), request.record.claim);
  let canonical_audit = FactoryAuditFact::new(
    request.audit.run_id,
    request.audit.actor_kind,
    request.audit.actor_identity_digest,
    request.audit.operation.clone(),
    request.audit.request_identity_digest,
    request.audit.outcome.clone(),
    request.audit.recorded_at,
  );
  if request.record != canonical
    || request.record.claim.claimed_at() < locked.admitted_at
    || request.audit.run_id != request.run_id
    || request.audit.recorded_at != request.record.claim.claimed_at()
    || request.audit != canonical_audit
  {
    return Err(StoreError::InvalidInput {
      operation: StoreOperation::ClaimFactoryRun,
      source: StoreInputError::InvalidFactoryRunClaim,
    });
  }
  Ok(())
}

async fn update_current_claim(
  transaction: &mut Transaction<'_, Postgres>,
  run_id: FactoryRunId,
  claim_id: Option<FactoryDigest>,
) -> Result<(), StoreError> {
  let claim_bytes = claim_id.map(|id| id.as_bytes());
  let updated = sqlx::query("UPDATE factory_run_current SET claim_id = $1 WHERE run_id = $2")
    .bind(claim_bytes.as_ref().map(|bytes| bytes.as_slice()))
    .bind(run_id.as_uuid())
    .execute(&mut **transaction)
    .await
    .map_err(unavailable)?;
  if updated.rows_affected() != 1 {
    return Err(StoreError::NotFound {
      entity: EntityKind::FactoryRun,
    });
  }
  Ok(())
}

pub(super) async fn wip_usage(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &super::LockedRun,
) -> Result<FactoryWipUsage, StoreError> {
  let (active_runs, active_nodes): (i64, i64) = sqlx::query_as(
    "SELECT COUNT(*), COALESCE(SUM((SELECT COUNT(*) FROM factory_node_attempts AS node \
       WHERE node.run_id = run.id AND node.node_kind <> 'subflow_call' \
         AND NOT EXISTS (SELECT 1 FROM factory_node_attempt_completions AS completion WHERE completion.node_attempt_id = node.id) \
         AND NOT EXISTS (SELECT 1 FROM factory_node_stops stop WHERE stop.node_attempt_id = node.id))), 0)::BIGINT \
     FROM factory_runs AS run \
     WHERE run.factory_configuration_id = $1 AND run.factory_configuration_version = $2 \
       AND run.visible AND run.state NOT IN ('cancelled', 'completed')",
  )
  .bind(locked.run.configuration().id().as_uuid())
  .bind(i64::try_from(locked.run.configuration().version().get()).map_err(|_| StoreError::Unavailable)?)
  .fetch_one(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(FactoryWipUsage::new(
    u32::try_from(active_runs).map_err(|_| StoreError::Unavailable)?,
    u32::try_from(active_nodes).map_err(|_| StoreError::Unavailable)?,
  ))
}
