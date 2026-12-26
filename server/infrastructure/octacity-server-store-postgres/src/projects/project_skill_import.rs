//! Atomic Project import metadata; bytes and cleanup use the existing Artifact ports.
use crate::{
  PostgresStore,
  database::{NowaitRow, classify, nowait_row, unavailable},
  input_retention::{CleanupSweep, private_input_recheck_at},
  mutation::{MutationFacts, MutationIdentity, MutationKind},
};
use octacity_server_domain::{ArtifactId, ArtifactUploadId, EntityKind, ProjectId, Timestamp};
use octacity_server_factory::{FactoryDigest, ImmutableReference};
use octacity_server_store::*;
use serde_json::json;
use sqlx::{PgPool, Postgres, types::Json};
use std::collections::BTreeSet;

#[async_trait::async_trait]
impl ProjectSkillImportStore for PostgresStore {
  async fn list_project_skill_imports(
    &self,
    project: ProjectId,
    after: Option<ImmutableReference>,
    limit: u16,
  ) -> Result<ProjectSkillImportPage, StoreError> {
    check_factory_role_catalog_limit(limit, StoreOperation::PublishProjectSkillImport)?;
    crate::discovery::require_project(self.pool(), project).await?;
    let (total, Json(rows)): (i64, Json<Vec<ProjectSkillImportRecord>>) = sqlx::query_as("WITH owned AS (SELECT * FROM project_skill_imports WHERE project_id=$1 AND published_at_millis IS NOT NULL), page AS (SELECT * FROM owned WHERE ($2::text IS NULL OR (skill_identity,skill_version)>($2,$3)) ORDER BY skill_identity,skill_version LIMIT $4) SELECT (SELECT COUNT(*) FROM owned),COALESCE(jsonb_agg(document ORDER BY skill_identity,skill_version),'[]'::jsonb) FROM page")
      .bind(project.as_uuid()).bind(after.as_ref().map(|r| r.identity().as_str())).bind(after.as_ref().map(|r| r.version().as_str())).bind(crate::discovery::requested_row_limit(limit)).fetch_one(self.pool()).await.map_err(unavailable)?;
    let (items, next_cursor) = crate::discovery::decode_page(
      rows,
      limit,
      |record| Ok(record.intent.bundle.reference().clone()),
      Clone::clone,
    )?;
    Ok(FactoryRoleCatalogPage {
      total: u64::try_from(total).map_err(|_| StoreError::Unavailable)?,
      items,
      next_cursor,
    })
  }
  async fn reserve_project_skill_import(
    &self,
    request: ManagementMutation<PublishProjectSkillImport>,
  ) -> Result<ProjectSkillImportRecord, StoreError> {
    apply(self.pool(), request, false).await
  }
  async fn publish_project_skill_import(
    &self,
    request: ManagementMutation<PublishProjectSkillImport>,
  ) -> Result<ProjectSkillImportRecord, StoreError> {
    apply(self.pool(), request, true).await
  }
  async fn project_skill_import(
    &self,
    project: ProjectId,
    reference: &ImmutableReference,
  ) -> Result<Option<ProjectSkillImportRecord>, StoreError> {
    let row: Option<Json<ProjectSkillImportRecord>> = sqlx::query_scalar("SELECT document FROM project_skill_imports WHERE project_id=$1 AND skill_identity=$2 AND skill_version=$3 AND published_at_millis IS NOT NULL")
      .bind(project.as_uuid()).bind(reference.identity().as_str()).bind(reference.version().as_str()).fetch_optional(self.pool()).await.map_err(unavailable)?;
    Ok(
      row
        .map(|Json(record)| record)
        .filter(|record| record.intent.bundle.reference() == reference),
    )
  }
}
async fn apply(
  pool: &PgPool,
  request: ManagementMutation<PublishProjectSkillImport>,
  publish: bool,
) -> Result<ProjectSkillImportRecord, StoreError> {
  let (request, audit) = request.into_parts();
  let proposed = ProjectSkillImportRecord::reserve(request.intent.clone(), request.now)?;
  let id = FactoryDigest::sha256(
    "octacity.project-skill-import-reservation.v1",
    &[
      request.intent.project_id.as_uuid().as_bytes(),
      audit.security_scope().as_str().as_bytes(),
      request.intent.idempotency_key.as_str().as_bytes(),
    ],
  );
  let mut tx = pool.begin().await.map_err(unavailable)?;
  // Same existing Project lock as definition publication; no separate owner lease is
  // needed for identical immutable writes, while expiry fences publication and cleanup.
  sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM projects WHERE id=$1 FOR UPDATE")
    .bind(request.intent.project_id.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .ok_or(StoreError::NotFound {
      entity: EntityKind::Project,
    })?;
  let previous: Option<(Json<ProjectSkillImportRecord>, Option<i64>)> =
    sqlx::query_as("SELECT document,cleanup_started_at_millis FROM project_skill_imports WHERE id=$1 FOR UPDATE")
      .bind(id.as_bytes().as_slice())
      .fetch_optional(&mut *tx)
      .await
      .map_err(unavailable)?;
  let mut record = if let Some((Json(previous), cleanup_started)) = previous {
    if cleanup_started.is_some() {
      return Err(conflict());
    }
    previous.require_live(&request.intent, request.now)?;
    if !publish || previous.published_at.is_some() {
      return Ok(previous);
    }
    previous
  } else {
    if publish {
      return Err(conflict());
    }
    let reference = proposed.intent.bundle.reference();
    sqlx::query("INSERT INTO project_skill_imports (id,project_id,security_scope,replay_key,skill_identity,skill_version,document,staging_until_millis) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)")
      .bind(id.as_bytes().as_slice()).bind(proposed.intent.project_id.as_uuid()).bind(audit.security_scope().as_str()).bind(proposed.intent.idempotency_key.as_str()).bind(reference.identity().as_str()).bind(reference.version().as_str()).bind(Json(&proposed)).bind(proposed.staging_until.unix_millis()).execute(&mut *tx).await.map_err(|e| classify(e, EntityKind::Artifact))?;
    for input in proposed.inputs()? {
      sqlx::query(
        "INSERT INTO project_skill_input_objects (artifact_id,import_id,recheck_at_millis,upload_id,size_bytes,content_digest)
         VALUES ($1,$2,$3,$4,$5,$6)",
      )
      .bind(input.artifact_id.as_uuid())
      .bind(id.as_bytes().as_slice())
      .bind(proposed.staging_until.unix_millis())
      .bind(input.upload_id.as_uuid())
      .bind(i64::try_from(input.size_bytes).map_err(|_| conflict())?)
      .bind(input.digest.as_bytes().as_slice())
      .execute(&mut *tx)
      .await
      .map_err(|e| classify(e, EntityKind::Artifact))?;
    }
    proposed
  };
  if publish {
    record.published_at = Some(request.now);
    sqlx::query("UPDATE project_skill_imports SET document=$2,published_at_millis=$3 WHERE id=$1")
      .bind(id.as_bytes().as_slice())
      .bind(Json(&record))
      .bind(request.now.unix_millis())
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
    sqlx::query("UPDATE project_skill_input_objects SET recheck_at_millis=NULL WHERE import_id=$1")
      .bind(id.as_bytes().as_slice())
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
  }
  let kind = if publish {
    MutationKind::PublishProjectSkillImport
  } else {
    MutationKind::ReserveProjectSkillImport
  };
  let identity = MutationIdentity::new_management(
    &audit,
    kind,
    id.to_string(),
    request.now,
    EntityKind::Artifact,
    &record.intent,
  )?;
  let metadata = json!({"project_id": record.intent.project_id, "import_id": id, "bundle": record.intent.bundle.reference(), "file_count": record.intent.bundle.files().len()});
  crate::mutation::commit_fresh(
    tx,
    &identity,
    MutationFacts::management(
      &audit,
      record.intent.project_id.to_string(),
      metadata.clone(),
      metadata.clone(),
    ),
    crate::mutation::encode_outcome(&metadata)?,
  )
  .await?;
  Ok(record)
}
fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::Artifact,
  }
}

pub(crate) async fn execution_input(
  pool: &PgPool,
  artifact: ArtifactId,
) -> Result<Option<PublishedExecutionInput>, StoreError> {
  let file: Option<SkillInputFile> = sqlx::query_as(
    "SELECT o.artifact_id,o.upload_id,o.size_bytes,o.content_digest,NULL::bigint AS expires_at_millis
     FROM project_skill_input_objects o JOIN project_skill_imports p ON p.id=o.import_id
     WHERE o.artifact_id=$1 AND p.published_at_millis IS NOT NULL",
  )
  .bind(artifact.as_uuid())
  .fetch_optional(pool)
  .await
  .map_err(unavailable)?;
  file.map(SkillInputFile::input).transpose()
}
pub(crate) const SKILL_CLEANUP_PAGE: &str = "SELECT recheck_at_millis,artifact_id FROM project_skill_input_objects
   WHERE recheck_at_millis <= $1 AND (recheck_at_millis,artifact_id) > ($3,$4)
   ORDER BY recheck_at_millis,artifact_id LIMIT $2";

pub(crate) const EXPIRED_PROJECT_SKILLS: &str = "WITH candidates AS MATERIALIZED (
     SELECT input.import_id,page.artifact_id,page.ordinality,input.upload_id,input.size_bytes,input.content_digest
     FROM unnest($2::uuid[]) WITH ORDINALITY AS page(artifact_id,ordinality)
     CROSS JOIN LATERAL (
       SELECT o.import_id,o.upload_id,o.size_bytes,o.content_digest FROM project_skill_input_objects o
       WHERE o.artifact_id=page.artifact_id AND o.recheck_at_millis <= $1 LIMIT 1
     ) input
   ), locked AS MATERIALIZED (
     SELECT claimed.id,claimed.staging_until_millis FROM (SELECT DISTINCT import_id FROM candidates) owner
     CROSS JOIN LATERAL (
       SELECT p.id,p.staging_until_millis FROM project_skill_imports p WHERE p.id=owner.import_id AND p.published_at_millis IS NULL
       LIMIT 1 FOR UPDATE OF p SKIP LOCKED
     ) claimed
   )
   SELECT c.import_id,c.artifact_id,c.ordinality,c.upload_id,c.size_bytes,c.content_digest,
          locked.staging_until_millis AS expires_at_millis
   FROM candidates c JOIN locked ON locked.id=c.import_id
   ORDER BY c.ordinality LIMIT $3";

#[derive(sqlx::FromRow)]
struct SkillCleanupCandidate {
  import_id: Vec<u8>,
  ordinality: i64,
  #[sqlx(flatten)]
  file: SkillInputFile,
}

#[derive(sqlx::FromRow)]
struct SkillInputFile {
  artifact_id: uuid::Uuid,
  upload_id: uuid::Uuid,
  size_bytes: i64,
  content_digest: Vec<u8>,
  expires_at_millis: Option<i64>,
}

impl SkillInputFile {
  fn input(self) -> Result<PublishedExecutionInput, StoreError> {
    Ok(PublishedExecutionInput {
      artifact_id: ArtifactId::from_uuid(self.artifact_id).map_err(|_| conflict())?,
      upload_id: ArtifactUploadId::from_uuid(self.upload_id).map_err(|_| conflict())?,
      size_bytes: u64::try_from(self.size_bytes).map_err(|_| conflict())?,
      digest: ArtifactContentDigest::from_bytes(self.content_digest.try_into().map_err(|_| conflict())?),
      media_type: ArtifactMediaType::new(PROJECT_SKILL_INPUT_MEDIA_TYPE).map_err(|_| conflict())?,
      expires_at: self
        .expires_at_millis
        .map(Timestamp::from_unix_millis)
        .transpose()
        .map_err(|_| conflict())?,
    })
  }
}

#[derive(sqlx::FromRow)]
struct ClaimedSkillFile {
  #[sqlx(flatten)]
  file: SkillInputFile,
  cleanup_started_at_millis: Option<i64>,
  recheck_at_millis: Option<i64>,
}

impl ClaimedSkillFile {
  fn matches(self, expected: &PublishedExecutionInput, observed_at: Timestamp) -> Result<bool, StoreError> {
    Ok(
      self.cleanup_started_at_millis.is_some()
        && self
          .file
          .expires_at_millis
          .is_some_and(|expires| expires <= observed_at.unix_millis())
        && self.file.input()? == *expected,
    )
  }
}

async fn lock_cleanup_file<'e>(
  executor: impl sqlx::Executor<'e, Database = Postgres>,
  artifact: ArtifactId,
) -> Result<NowaitRow<ClaimedSkillFile>, StoreError> {
  nowait_row(
    sqlx::query_as(
      "SELECT o.artifact_id,o.upload_id,o.size_bytes,o.content_digest,o.recheck_at_millis,
              p.staging_until_millis AS expires_at_millis,p.cleanup_started_at_millis
       FROM project_skill_input_objects o JOIN project_skill_imports p ON p.id=o.import_id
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
  let NowaitRow::Locked(claimed) = lock_cleanup_file(pool, expected.artifact_id).await? else {
    return Ok(false);
  };
  let now = observed_at.unix_millis();
  Ok(
    claimed.cleanup_started_at_millis.is_some_and(|started| started <= now)
      && claimed.recheck_at_millis.is_some_and(|recheck| recheck <= now)
      && claimed.matches(expected, observed_at)?,
  )
}

/// Pending publications remain discoverable after process loss, including partial writes.
pub(crate) async fn expired_page(
  pool: &PgPool,
  now: Timestamp,
  limit: u16,
  after: Option<&FactoryInputCleanupCursor>,
) -> Result<FactoryInputCleanupPage, StoreError> {
  let sweep = CleanupSweep::new(now, limit, after);
  let after_id = after
    .map(|cursor| uuid::Uuid::from_slice(&cursor.operation_id))
    .transpose()
    .map_err(|_| conflict())?
    .unwrap_or_default();
  let mut tx = pool.begin().await.map_err(unavailable)?;
  let page: Vec<(i64, uuid::Uuid)> = sqlx::query_as(SKILL_CLEANUP_PAGE)
    .bind(sweep.cutoff.unix_millis())
    .bind(i64::from(sweep.scan_limit))
    .bind(sweep.after.0)
    .bind(after_id)
    .fetch_all(&mut *tx)
    .await
    .map_err(unavailable)?;
  if page.is_empty() {
    return Ok(FactoryInputCleanupPage {
      inputs: Vec::new(),
      next: None,
    });
  }
  let ids: Vec<_> = page.iter().map(|(_, id)| *id).collect();
  let rows: Vec<SkillCleanupCandidate> = sqlx::query_as(EXPIRED_PROJECT_SKILLS)
    .bind(sweep.cutoff.unix_millis())
    .bind(ids)
    .bind(i64::from(limit))
    .fetch_all(&mut *tx)
    .await
    .map_err(unavailable)?;
  let last_selected = rows
    .last()
    .filter(|_| rows.len() == usize::from(limit))
    .map(|row| row.ordinality);
  let next = sweep
    .resume_after(page, last_selected)?
    .map(|(due, id)| sweep.cursor(due, id.as_bytes().to_vec()));
  if !rows.is_empty() {
    let import_ids: BTreeSet<_> = rows.iter().map(|row| row.import_id.as_slice()).collect();
    // The parent rows are already locked. Write each publication fence once.
    sqlx::query(
      "UPDATE project_skill_imports SET cleanup_started_at_millis=$2
       WHERE id=ANY($1) AND cleanup_started_at_millis IS NULL",
    )
    .bind(import_ids.into_iter().collect::<Vec<_>>())
    .bind(now.unix_millis())
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
  }
  let inputs = rows.into_iter().map(|row| row.file.input()).collect::<Result<_, _>>()?;
  tx.commit().await.map_err(unavailable)?;
  Ok(FactoryInputCleanupPage { inputs, next })
}
pub(crate) async fn complete(
  pool: &PgPool,
  request: &CompleteFactoryExecutionInputDeletion,
) -> Result<Option<FactoryExecutionInputDeletionCompletion>, StoreError> {
  let recheck = private_input_recheck_at(request.deleted_at).ok_or_else(conflict)?;
  schedule_recheck(pool, &request.expected, request.deleted_at, recheck).await
}

pub(crate) async fn defer(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
  retry_at: Timestamp,
) -> Result<bool, StoreError> {
  schedule_recheck(pool, expected, observed_at, retry_at)
    .await
    .map(|outcome| outcome.is_some())
}

async fn schedule_recheck(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
  retry_at: Timestamp,
) -> Result<Option<FactoryExecutionInputDeletionCompletion>, StoreError> {
  let mut tx = pool.begin().await.map_err(unavailable)?;
  let claimed = match lock_cleanup_file(&mut *tx, expected.artifact_id).await? {
    NowaitRow::Locked(row) => row,
    NowaitRow::Missing => return Ok(None),
    NowaitRow::Contended => return Ok(Some(FactoryExecutionInputDeletionCompletion::Contended)),
  };
  if !claimed.matches(expected, observed_at)? {
    return Err(conflict());
  }
  sqlx::query("UPDATE project_skill_input_objects SET recheck_at_millis=GREATEST(COALESCE(recheck_at_millis,$2),$2) WHERE artifact_id=$1").bind(expected.artifact_id.as_uuid()).bind(retry_at.unix_millis()).execute(&mut *tx).await.map_err(unavailable)?;
  tx.commit().await.map_err(unavailable)?;
  Ok(Some(FactoryExecutionInputDeletionCompletion::Acknowledged))
}
