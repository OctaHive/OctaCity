use octacity_server_domain::Timestamp;
use octacity_server_factory::{FactoryDigest, FactoryKey, FactoryRunId};
use octacity_server_store::{
  AuditActorKind, FactoryAuditFact, FactoryOutboxState, MAX_RESTORE_RECONCILIATION_BATCH_SIZE, RestoreFactoryRecovery,
  StoreError,
};
use sqlx::PgPool;

use super::{OutboxRow, decode_outbox, insert_audit, insert_outbox};
use crate::database::unavailable;

pub(crate) async fn recover_restored_ownership(
  pool: &PgPool,
  observed_at: Timestamp,
  limit: u16,
) -> Result<RestoreFactoryRecovery, StoreError> {
  if limit == 0 || limit > MAX_RESTORE_RECONCILIATION_BATCH_SIZE {
    return Err(StoreError::Unavailable);
  }
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let expired_claims: Vec<(uuid::Uuid, Vec<u8>)> = sqlx::query_as(
    "WITH candidates AS (\
       SELECT current.run_id, current.claim_id FROM factory_run_current AS current \
       JOIN factory_runs AS run ON run.id = current.run_id \
       WHERE run.visible AND current.claim_id IS NOT NULL \
       ORDER BY current.run_id FOR UPDATE OF current SKIP LOCKED LIMIT $1\
     ), cleared_claims AS (UPDATE factory_run_current AS current SET claim_id = NULL \
       FROM candidates WHERE current.run_id = candidates.run_id \
       RETURNING current.run_id, candidates.claim_id \
     ), cleared_handoffs AS (DELETE FROM factory_review_update_handoffs AS handoff \
       USING cleared_claims WHERE handoff.run_id = cleared_claims.run_id \
     ) SELECT run_id, claim_id FROM cleared_claims",
  )
  .bind(i64::from(limit))
  .fetch_all(&mut *transaction)
  .await
  .map_err(unavailable)?;
  for (run, claim) in &expired_claims {
    insert_audit(
      &mut transaction,
      &restoration_audit(
        *run,
        "factory.restore.claim_invalidated",
        FactoryDigest::from_bytes(claim.clone().try_into().map_err(|_| StoreError::Unavailable)?),
        observed_at,
      )?,
    )
    .await?;
  }

  let claimed = sqlx::query_as::<_, OutboxRow>(
    "WITH claimed AS (\
       SELECT record_id FROM factory_outbox_current \
       WHERE due_at IS NOT NULL AND state_rank = factory_outbox_state_rank('claimed') \
       ORDER BY operation_id LIMIT $1\
     ) SELECT id, operation_id, run_id, issue, kind, input_digest, state, failure, attempt, \
       FLOOR(EXTRACT(EPOCH FROM available_at) * 1000)::BIGINT AS available_at_millis, \
       FLOOR(EXTRACT(EPOCH FROM recorded_at) * 1000)::BIGINT AS recorded_at_millis, \
       owner, fence, FLOOR(EXTRACT(EPOCH FROM claimed_at) * 1000)::BIGINT AS claimed_at_millis, \
       FLOOR(EXTRACT(EPOCH FROM claim_expires_at) * 1000)::BIGINT AS claim_expires_at_millis \
     FROM claimed JOIN factory_outbox_records ON id = record_id ORDER BY operation_id",
  )
  .bind(i64::from(limit))
  .fetch_all(&mut *transaction)
  .await
  .map_err(unavailable)?;
  let mut requeued_outbox = 0;
  let mut exhausted_outbox = 0;
  for row in claimed {
    let current = decode_outbox(row)?;
    let next = octacity_server_store::FactoryOutboxRecord::retry_or_exhaust(&current, observed_at, observed_at);
    let audit = if next.state == FactoryOutboxState::Pending {
      requeued_outbox += 1;
      "factory.restore.outbox_requeued"
    } else {
      exhausted_outbox += 1;
      "factory.restore.outbox_exhausted"
    };
    insert_outbox(&mut transaction, &next).await?;
    if let Some(run) = next.subject.run_id() {
      insert_audit(
        &mut transaction,
        &restoration_audit(run.as_uuid(), audit, next.id, observed_at)?,
      )
      .await?;
    }
  }

  let expired_retention_claims: Vec<(uuid::Uuid, String, Option<i64>)> = sqlx::query_as(
    "WITH candidates AS (\
       SELECT run_id, claim_owner, claim_expires_at FROM factory_retention_work WHERE claim_owner IS NOT NULL \
       ORDER BY run_id FOR UPDATE SKIP LOCKED LIMIT $1\
     ) UPDATE factory_retention_work AS work SET claim_owner = NULL, claim_expires_at = NULL \
       FROM candidates WHERE work.run_id = candidates.run_id \
       RETURNING work.run_id, candidates.claim_owner, FLOOR(EXTRACT(EPOCH FROM candidates.claim_expires_at) * 1000)::BIGINT",
  )
  .bind(i64::from(limit))
  .fetch_all(&mut *transaction)
  .await
  .map_err(unavailable)?;
  for (run, owner, expires) in &expired_retention_claims {
    let expires = serde_json::to_vec(expires).map_err(|_| StoreError::Unavailable)?;
    let identity = FactoryDigest::sha256(
      "octacity.factory.restore-retention-claim.v1",
      &[run.as_bytes(), owner.as_bytes(), &expires],
    );
    insert_audit(
      &mut transaction,
      &restoration_audit(
        *run,
        "factory.restore.retention_claim_invalidated",
        identity,
        observed_at,
      )?,
    )
    .await?;
  }

  let has_claims: bool = sqlx::query_scalar(
    "SELECT EXISTS(\
       SELECT 1 FROM factory_run_current AS current \
       JOIN factory_runs AS run ON run.id = current.run_id \
       WHERE run.visible AND current.claim_id IS NOT NULL\
     )",
  )
  .fetch_one(&mut *transaction)
  .await
  .map_err(unavailable)?;
  let has_claimed_outbox: bool = sqlx::query_scalar(
    "SELECT EXISTS(SELECT 1 FROM factory_outbox_current \
       WHERE due_at IS NOT NULL AND state_rank = factory_outbox_state_rank('claimed'))",
  )
  .fetch_one(&mut *transaction)
  .await
  .map_err(unavailable)?;
  let has_retention_claims: bool =
    sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM factory_retention_work WHERE claim_owner IS NOT NULL)")
      .fetch_one(&mut *transaction)
      .await
      .map_err(unavailable)?;
  transaction.commit().await.map_err(unavailable)?;
  Ok(RestoreFactoryRecovery {
    expired_claims: u16::try_from(expired_claims.len()).map_err(|_| StoreError::Unavailable)?,
    expired_retention_claims: u16::try_from(expired_retention_claims.len()).map_err(|_| StoreError::Unavailable)?,
    requeued_outbox,
    exhausted_outbox,
    has_more: has_claims || has_claimed_outbox || has_retention_claims,
  })
}

fn restoration_audit(
  run: uuid::Uuid,
  operation: &str,
  identity: FactoryDigest,
  observed_at: Timestamp,
) -> Result<FactoryAuditFact, StoreError> {
  Ok(FactoryAuditFact::new(
    FactoryRunId::from_uuid(run).map_err(|_| StoreError::Unavailable)?,
    AuditActorKind::Orchestrator,
    None,
    FactoryKey::new(operation).map_err(|_| StoreError::Unavailable)?,
    identity,
    FactoryKey::new("accepted").map_err(|_| StoreError::Unavailable)?,
    observed_at,
  ))
}
