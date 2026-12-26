//! Project text input claims and acknowledgements for the Project cleanup queue.
use crate::{
  database::{NowaitRow, nowait_row, unavailable},
  input_retention::{CleanupSweep, private_input_recheck_at},
  projects::project_text_input::{conflict, input},
};
use octacity_server_domain::{ArtifactId, Timestamp};
use octacity_server_store::*;
use sqlx::{PgPool, Postgres, types::Json};

pub(crate) const LOCK_PROJECT_TEXT_BUILDS: &str =
  "SELECT b.id FROM builds b JOIN factory_run_builds l ON l.build_id=b.id
   WHERE l.run_id=$1 ORDER BY b.id FOR UPDATE OF b SKIP LOCKED";

pub(crate) const PROJECT_TEXT_BUILDS_SAFE_TO_CLEAN: &str = "SELECT NOT EXISTS (
   SELECT 1 FROM factory_run_builds l
   LEFT JOIN LATERAL (
     SELECT version,released_at,expired_at,expires_at FROM build_result_retention_holds
     WHERE build_id=l.build_id ORDER BY version DESC LIMIT 1
   ) h ON true
   WHERE l.run_id=$1 AND (
     l.build_id <> ALL($3::uuid[]) OR (h.version IS NOT NULL AND h.released_at IS NULL
       AND h.expired_at IS NULL AND (h.expires_at IS NULL OR h.expires_at>to_timestamp($2::double precision/1000.0)))
   )
 )";

// Cleanup needs neither private bodies nor the original admission Flow.
#[derive(sqlx::FromRow)]
struct CleanupCandidate {
  run_id: Option<uuid::Uuid>,
  #[sqlx(flatten)]
  inventory: CleanupInventory,
}

#[derive(sqlx::FromRow)]
struct CleanupInventory {
  expires_at_millis: i64,
  objects: Json<Vec<FactoryInputObject>>,
}

impl CleanupInventory {
  fn input_for(&self, artifact: uuid::Uuid) -> Result<PublishedExecutionInput, StoreError> {
    let object = self
      .objects
      .iter()
      .find(|object| object.artifact.artifact_id().as_uuid() == artifact)
      .ok_or_else(conflict)?;
    let expires = Timestamp::from_unix_millis(self.expires_at_millis).map_err(|_| conflict())?;
    Ok(input(object, expires))
  }
}

pub(crate) async fn expired_page(
  pool: &PgPool,
  now: Timestamp,
  limit: u16,
  after: Option<&FactoryInputCleanupCursor>,
) -> Result<FactoryInputCleanupPage, StoreError> {
  let sweep = CleanupSweep::new(now, limit, after);
  let mut tx = pool.begin().await.map_err(unavailable)?;
  // Apply the scan limit before checking Build holds or acquiring any row locks.
  let page: Vec<(i64, Vec<u8>)> = sqlx::query_as(
    "SELECT cleanup_at_millis,id FROM project_text_preparations
     WHERE cleanup_at_millis <= $1 AND (cleanup_at_millis,id) > ($3,$4)
     ORDER BY cleanup_at_millis,id LIMIT $2",
  )
  .bind(sweep.cutoff.unix_millis())
  .bind(i64::from(sweep.scan_limit))
  .bind(sweep.after.0)
  .bind(sweep.after.1)
  .fetch_all(&mut *tx)
  .await
  .map_err(unavailable)?;

  let reached_end = page.len() < usize::from(sweep.scan_limit);
  let mut inputs = Vec::new();
  let mut next = None;
  let mut remaining = i64::from(limit);
  let mut candidates = page.into_iter();
  while remaining > 0 {
    let Some((due, id)) = candidates.next() else { break };
    let claimed = try_claim_preparation(&mut tx, &id, due, now, remaining).await?;
    remaining -= i64::try_from(claimed.len()).map_err(|_| conflict())?;
    inputs.extend(claimed);
    next = Some(sweep.cursor(due, id));
  }
  tx.commit().await.map_err(unavailable)?;
  if reached_end && candidates.len() == 0 {
    next = None;
  }
  Ok(FactoryInputCleanupPage { inputs, next })
}

async fn try_claim_preparation(
  tx: &mut sqlx::PgConnection,
  id: &[u8],
  due: i64,
  now: Timestamp,
  limit: i64,
) -> Result<Vec<PublishedExecutionInput>, StoreError> {
  let candidate: Option<CleanupCandidate> = sqlx::query_as(
    "SELECT run_id,(document->>'expires_at')::bigint AS expires_at_millis,document->'objects' AS objects
     FROM project_text_preparations WHERE id=$1 AND cleanup_at_millis=$2 FOR UPDATE SKIP LOCKED",
  )
  .bind(id)
  .bind(due)
  .fetch_optional(&mut *tx)
  .await
  .map_err(unavailable)?;
  let Some(candidate) = candidate else {
    return Ok(Vec::new());
  };
  if let Some(run) = candidate.run_id
    && !claim_builds(tx, run, now).await?
  {
    return Ok(Vec::new());
  }
  claim_inputs(tx, id, candidate, now, limit).await
}

async fn claim_builds(tx: &mut sqlx::PgConnection, run: uuid::Uuid, now: Timestamp) -> Result<bool, StoreError> {
  // Hold placement serializes on the Build. Skipping even one Build means
  // there is no cleanup fence yet for this preparation.
  let locked: Vec<uuid::Uuid> = sqlx::query_scalar(LOCK_PROJECT_TEXT_BUILDS)
    .bind(run)
    .fetch_all(&mut *tx)
    .await
    .map_err(unavailable)?;
  // Read holds after taking the locks. A hold committed during the first
  // statement must be visible, and every currently linked Build must be locked.
  sqlx::query_scalar(PROJECT_TEXT_BUILDS_SAFE_TO_CLEAN)
    .bind(run)
    .bind(now.unix_millis())
    .bind(locked)
    .fetch_one(tx)
    .await
    .map_err(unavailable)
}

async fn claim_inputs(
  tx: &mut sqlx::PgConnection,
  id: &[u8],
  record: CleanupCandidate,
  now: Timestamp,
  limit: i64,
) -> Result<Vec<PublishedExecutionInput>, StoreError> {
  let chosen: Vec<uuid::Uuid> = sqlx::query_scalar(
    "WITH due AS (
       SELECT artifact_id FROM project_text_input_objects
       WHERE preparation_id=$1 AND (recheck_at_millis IS NULL OR recheck_at_millis <= $2)
       ORDER BY recheck_at_millis NULLS FIRST,artifact_id LIMIT $3
     )
     UPDATE project_text_input_objects o
     SET deletion_started_at_millis=COALESCE(o.deletion_started_at_millis,$2)
     FROM due WHERE o.artifact_id=due.artifact_id RETURNING o.artifact_id",
  )
  .bind(id)
  .bind(now.unix_millis())
  .bind(limit)
  .fetch_all(tx)
  .await
  .map_err(unavailable)?;
  chosen
    .into_iter()
    .map(|artifact| record.inventory.input_for(artifact))
    .collect()
}

#[derive(sqlx::FromRow)]
struct ClaimedTextInput {
  preparation_id: Vec<u8>,
  deletion_started_at_millis: Option<i64>,
  recheck_at_millis: Option<i64>,
  #[sqlx(flatten)]
  inventory: CleanupInventory,
}

impl ClaimedTextInput {
  fn matches(&self, expected: &PublishedExecutionInput, observed_at: Timestamp) -> Result<bool, StoreError> {
    Ok(
      self.deletion_started_at_millis.is_some()
        && self.inventory.expires_at_millis <= observed_at.unix_millis()
        && self.inventory.input_for(expected.artifact_id.as_uuid())? == *expected,
    )
  }
}

async fn lock_cleanup_input<'e>(
  executor: impl sqlx::Executor<'e, Database = Postgres>,
  artifact: ArtifactId,
) -> Result<NowaitRow<ClaimedTextInput>, StoreError> {
  nowait_row(
    sqlx::query_as(
      "SELECT o.preparation_id,o.deletion_started_at_millis,o.recheck_at_millis,
              (p.document->>'expires_at')::bigint AS expires_at_millis,p.document->'objects' AS objects
       FROM project_text_input_objects o JOIN project_text_preparations p ON p.id=o.preparation_id
       WHERE o.artifact_id=$1 FOR UPDATE OF p,o NOWAIT",
    )
    .bind(artifact.as_uuid())
    .fetch_optional(executor)
    .await,
  )
}

pub(crate) async fn authorize_deletion(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
) -> Result<bool, StoreError> {
  let NowaitRow::Locked(claimed) = lock_cleanup_input(pool, expected.artifact_id).await? else {
    return Ok(false);
  };
  let now = observed_at.unix_millis();
  Ok(
    claimed.deletion_started_at_millis.is_some_and(|started| started <= now)
      && claimed.recheck_at_millis.is_none_or(|recheck| recheck <= now)
      && claimed.matches(expected, observed_at)?,
  )
}

pub(crate) async fn complete(
  pool: &PgPool,
  request: &CompleteFactoryExecutionInputDeletion,
) -> Result<Option<FactoryExecutionInputDeletionCompletion>, StoreError> {
  let recheck = private_input_recheck_at(request.deleted_at).ok_or_else(conflict)?;
  record(
    pool,
    &request.expected,
    request.deleted_at,
    recheck,
    Some(request.deleted_at),
  )
  .await
}

pub(crate) async fn defer(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
  retry_at: Timestamp,
) -> Result<bool, StoreError> {
  record(pool, expected, observed_at, retry_at, None)
    .await
    .map(|outcome| outcome.is_some())
}

async fn record(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
  recheck: Timestamp,
  deleted_at: Option<Timestamp>,
) -> Result<Option<FactoryExecutionInputDeletionCompletion>, StoreError> {
  let mut tx = pool.begin().await.map_err(unavailable)?;
  let claimed = match lock_cleanup_input(&mut *tx, expected.artifact_id).await? {
    NowaitRow::Locked(row) => row,
    NowaitRow::Missing => return Ok(None),
    NowaitRow::Contended => return Ok(Some(FactoryExecutionInputDeletionCompletion::Contended)),
  };
  if !claimed.matches(expected, observed_at)? {
    return Err(conflict());
  }
  sqlx::query("UPDATE project_text_input_objects SET deleted_at_millis=COALESCE(deleted_at_millis,$2),recheck_at_millis=GREATEST(COALESCE(recheck_at_millis,$3),$3) WHERE artifact_id=$1")
    .bind(expected.artifact_id.as_uuid()).bind(deleted_at.map(Timestamp::unix_millis)).bind(recheck.unix_millis()).execute(&mut *tx).await.map_err(unavailable)?;
  // The next due object keeps partially acknowledged pairs immediately retryable.
  sqlx::query("UPDATE project_text_preparations SET cleanup_at_millis=(SELECT MIN(COALESCE(recheck_at_millis,$2)) FROM project_text_input_objects WHERE preparation_id=$1) WHERE id=$1")
    .bind(&claimed.preparation_id).bind(claimed.inventory.expires_at_millis)
    .execute(&mut *tx).await.map_err(unavailable)?;
  if deleted_at.is_some() {
    // The shared operation is the only retained copy of standalone submitted bodies.
    // Keep its immutable receipt/tombstone, never the expired private document bytes.
    sqlx::query("DELETE FROM project_text_documents WHERE preparation_id=$1 AND NOT EXISTS(SELECT 1 FROM project_text_input_objects o WHERE o.preparation_id=$1 AND o.deleted_at_millis IS NULL)")
    .bind(&claimed.preparation_id).execute(&mut *tx).await.map_err(unavailable)?;
  }
  tx.commit().await.map_err(unavailable)?;
  Ok(Some(FactoryExecutionInputDeletionCompletion::Acknowledged))
}

pub(crate) async fn started_for_build(
  connection: &mut sqlx::PgConnection,
  build: octacity_server_domain::BuildId,
) -> Result<bool, StoreError> {
  sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM factory_run_builds l JOIN project_text_preparations p ON p.run_id=l.run_id JOIN project_text_input_objects o ON o.preparation_id=p.id WHERE l.build_id=$1 AND o.deletion_started_at_millis IS NOT NULL)")
    .bind(build.as_uuid()).fetch_one(connection).await.map_err(unavailable)
}
