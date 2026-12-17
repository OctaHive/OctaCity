//! Durable, code-owned target proof for an external review update.
use octacity_server_factory::{FactoryDigest, FactoryRunId, FactorySafeText};
use octacity_server_store::{FactoryReviewPublicationCheckpoint, StoreError};
use sqlx::PgPool;

use super::conflict;
use crate::{database::unavailable, discovery::timestamp};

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
