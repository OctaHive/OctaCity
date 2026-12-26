//! Fenced private compiler publications; ordinary output tables remain Agent-owned.
use crate::{
  PostgresStore,
  database::{CancellationSafeCheckout, NowaitRow, begin_cancellable, nowait_row, unavailable},
  input_retention::{CleanupSweep, validate_cleanup_limit},
};
use async_trait::async_trait;
use octacity_server_domain::{ArtifactId, ArtifactUploadId, EntityKind, Timestamp};
use octacity_server_factory::{FactoryDigest, FactoryKey};
use octacity_server_store::{
  ArtifactContentDigest, ArtifactMediaType, AuditActorKind, CompleteFactoryExecutionInputDeletion,
  FACTORY_DEPENDENCY_CACHE_PAGE_SIZE, FactoryAuditFact, FactoryDependencyCacheCandidate, FactoryDependencyCachePage,
  FactoryDependencyCacheScope, FactoryExecutionInputDeletion, FactoryExecutionInputDeletionCompletion,
  FactoryExecutionInputDisposition, FactoryExecutionInputRetentionScope, FactoryExecutionInputRetentionStore,
  FactoryExecutionInputStore, FactoryInputCleanupCursor, FactoryInputCleanupPage, PublishFactoryExecutionInputs,
  PublishedExecutionInput, StoreError,
};
use sqlx::{PgConnection, PgPool, Postgres, Transaction};
use std::time::Instant;

// A visible Run owns its published environment inputs even after the Job's
// download window closes. Cache eviction never changes this ownership.
macro_rules! retained_by_run {
  () => {
    "run.visible AND (
       EXISTS (SELECT 1 FROM factory_role_execution_packages package WHERE package.operation_id=manifest.operation_id)
       OR EXISTS (SELECT 1 FROM factory_execution_inputs receipt
         WHERE receipt.operation_id=manifest.operation_id AND receipt.media_type=$1))"
  };
}

const COMPILER_CLEANUP_PAGE: &str = "SELECT cleanup_due_at_millis,operation_id FROM factory_execution_input_manifests
   WHERE cleanup_due_at_millis <= $1 AND (cleanup_due_at_millis,operation_id) > ($3,$4)
   ORDER BY cleanup_due_at_millis,operation_id LIMIT $2";

// Recheck only the page's keys. The lateral LIMIT keeps each manifest lookup
// on its primary key even when many retained manifests are outside the queue.
const EXPIRED_INPUTS: &str =
  "SELECT input.artifact_id,input.upload_id,input.size_bytes,input.content_digest,input.media_type,
          manifest.expires_at_millis,manifest.run_id,input.deleted_at_millis,manifest.cleanup_due_at_millis,
          input.cleanup_retry_at_millis,manifest.cleanup_started,page.ordinality
   FROM unnest($2::bytea[]) WITH ORDINALITY AS page(operation_id,ordinality)
   CROSS JOIN LATERAL (
     SELECT operation_id,run_id,expires_at_millis,cleanup_due_at_millis,cleanup_started
     FROM factory_execution_input_manifests WHERE operation_id=page.operation_id AND cleanup_due_at_millis <= $1
     LIMIT 1
   ) manifest CROSS JOIN LATERAL (
     SELECT id FROM factory_runs WHERE id=manifest.run_id FOR UPDATE SKIP LOCKED
   ) unlocked CROSS JOIN LATERAL (
     SELECT artifact_id,upload_id,size_bytes,content_digest,media_type,deleted_at_millis,cleanup_retry_at_millis
     FROM factory_execution_inputs
     WHERE operation_id=manifest.operation_id AND deleted_at_millis IS NULL
     AND (cleanup_retry_at_millis IS NULL OR cleanup_retry_at_millis <= $1)
     ORDER BY cleanup_retry_at_millis NULLS FIRST,artifact_id LIMIT $3
   ) input
   ORDER BY page.ordinality,input.cleanup_retry_at_millis NULLS FIRST,input.artifact_id LIMIT $3";

macro_rules! dependency_cache_candidates {
  ($range:literal) => {
    concat!(
      "SELECT manifest.operation_id,manifest.dependency_cache_revision
       FROM factory_execution_input_manifests manifest JOIN factory_runs run ON run.id=manifest.run_id
       WHERE manifest.dependency_cache_key=$1 AND run.project_id=$2 AND run.visible
         AND EXISTS (SELECT 1 FROM factory_execution_inputs receipt
           WHERE receipt.operation_id=manifest.operation_id AND receipt.media_type=$3 AND receipt.deleted_at_millis IS NULL)
         AND ",
      $range,
      " LIMIT $5"
    )
  };
}

const DEPENDENCY_CACHE_HISTORY: &str = dependency_cache_candidates!(
  "manifest.dependency_cache_revision <= $4 ORDER BY manifest.dependency_cache_revision DESC"
);
const DEPENDENCY_CACHE_UPDATES: &str =
  dependency_cache_candidates!("manifest.dependency_cache_revision > $4 ORDER BY manifest.dependency_cache_revision");

#[path = "factory_dependency_fetch.rs"]
pub(crate) mod dependency_fetch;
#[cfg(test)]
#[path = "factory_execution_input_plan_tests.rs"]
mod plan_tests;

fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::Artifact,
  }
}
async fn retained<'e, E: sqlx::Executor<'e, Database = Postgres>>(
  executor: E,
  operation: FactoryDigest,
) -> Result<Option<(Vec<u8>, bool, bool)>, StoreError> {
  sqlx::query_as("SELECT manifest_digest, published_at_millis IS NOT NULL, cleanup_started FROM factory_execution_input_manifests WHERE operation_id=$1")
    .bind(operation.as_bytes().as_slice())
    .fetch_optional(executor)
    .await
    .map_err(unavailable)
}
fn identical(retained: Vec<u8>, expected: FactoryDigest) -> Result<(), StoreError> {
  if retained == expected.as_bytes() {
    Ok(())
  } else {
    Err(conflict())
  }
}
async fn release_dependency_fetch<'e>(
  executor: impl sqlx::Executor<'e, Database = Postgres>,
  scope: FactoryDependencyCacheScope,
  owner: uuid::Uuid,
) -> Result<(), StoreError> {
  sqlx::query("DELETE FROM factory_dependency_fetch_leases WHERE project_id=$1 AND cache_key=$2 AND owner=$3")
    .bind(scope.project_id.as_uuid())
    .bind(scope.key.as_bytes().as_slice())
    .bind(owner)
    .execute(executor)
    .await
    .map_err(unavailable)?;
  Ok(())
}

async fn next_dependency_cache_revision(
  tx: &mut Transaction<'_, Postgres>,
  scope: FactoryDependencyCacheScope,
) -> Result<i64, StoreError> {
  // Hold the scope lock through commit. Otherwise a publisher with a lower
  // sequence value could become visible after a waiter has advanced past it.
  sqlx::query_scalar(
    "WITH locked AS MATERIALIZED (
       SELECT pg_advisory_xact_lock(hashtextextended(
         'octacity.factory.dependency-publication:' || $1::uuid::text || ':' || encode($2,'hex'), 0))
     )
     SELECT nextval('factory_dependency_cache_revision_seq') FROM locked",
  )
  .bind(scope.project_id.as_uuid())
  .bind(scope.key.as_bytes().as_slice())
  .fetch_one(&mut **tx)
  .await
  .map_err(unavailable)
}
#[async_trait]
impl octacity_server_store::FactoryRoleInvocationStore for PostgresStore {
  async fn factory_role_invocation(
    &self,
    operation: FactoryDigest,
  ) -> Result<Option<octacity_server_store::RetainedFactoryRoleInvocation>, StoreError> {
    crate::factory::authoring::factory_role_package::recover(self, operation).await
  }
  async fn retain_factory_role_invocation(
    &self,
    intent: &octacity_server_factory::FlowBuildIntent,
    ownership: &octacity_server_factory::FactoryClaimOwnership,
    invocation: octacity_server_store::RetainedFactoryRoleInvocation,
    observed_at: Timestamp,
  ) -> Result<(), StoreError> {
    crate::factory::authoring::factory_role_package::retain(self, intent, ownership, invocation, observed_at).await
  }
}
#[async_trait]
impl FactoryExecutionInputStore for PostgresStore {
  async fn factory_dependency_cache_candidates(
    &self,
    scope: FactoryDependencyCacheScope,
    page: FactoryDependencyCachePage,
  ) -> Result<Vec<FactoryDependencyCacheCandidate>, StoreError> {
    let (query, boundary) = match page {
      FactoryDependencyCachePage::History(before) => (
        DEPENDENCY_CACHE_HISTORY,
        before.map_or(i64::MAX, |revision| revision.saturating_sub(1)),
      ),
      FactoryDependencyCachePage::After(revision) => (DEPENDENCY_CACHE_UPDATES, revision),
    };
    let rows: Vec<(Vec<u8>, i64)> = sqlx::query_as(query)
      .bind(scope.key.as_bytes().as_slice())
      .bind(scope.project_id.as_uuid())
      .bind(octacity_server_store::FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE)
      .bind(boundary)
      .bind(FACTORY_DEPENDENCY_CACHE_PAGE_SIZE as i64)
      .fetch_all(self.pool())
      .await
      .map_err(unavailable)?;
    rows
      .into_iter()
      .map(|(operation, revision)| {
        Ok(FactoryDependencyCacheCandidate {
          operation: FactoryDigest::from_bytes(operation.try_into().map_err(|_| conflict())?),
          revision,
        })
      })
      .collect()
  }

  async fn try_acquire_factory_dependency_fetch(
    &self,
    scope: FactoryDependencyCacheScope,
    owner: uuid::Uuid,
    deadline: Instant,
  ) -> Result<Option<Instant>, StoreError> {
    dependency_fetch::acquire(self.pool(), scope, owner, deadline).await
  }

  async fn release_factory_dependency_fetch(
    &self,
    scope: FactoryDependencyCacheScope,
    owner: uuid::Uuid,
  ) -> Result<(), StoreError> {
    let mut checkout = CancellationSafeCheckout::acquire(self.pool()).await?;
    let result = async {
      let mut tx = begin_cancellable(checkout.connection()).await?;
      release_dependency_fetch(&mut *tx, scope, owner).await?;
      tx.commit().await.map_err(unavailable)
    }
    .await;
    checkout.finish(result)
  }

  async fn forget_factory_dependency_cache_candidate(
    &self,
    scope: FactoryDependencyCacheScope,
    operation: FactoryDigest,
  ) -> Result<(), StoreError> {
    let mut checkout = CancellationSafeCheckout::acquire(self.pool()).await?;
    let result = async {
      let mut tx = begin_cancellable(checkout.connection()).await?;
      sqlx::query(
        "UPDATE factory_execution_input_manifests manifest SET dependency_cache_key=NULL
       FROM factory_runs run WHERE run.id=manifest.run_id AND run.project_id=$1
         AND manifest.dependency_cache_key=$2 AND manifest.operation_id=$3",
      )
      .bind(scope.project_id.as_uuid())
      .bind(scope.key.as_bytes().as_slice())
      .bind(operation.as_bytes().as_slice())
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
      tx.commit().await.map_err(unavailable)
    }
    .await;
    checkout.finish(result)
  }

  async fn published_factory_environment_input(
    &self,
    operation: FactoryDigest,
  ) -> Result<Option<PublishedExecutionInput>, StoreError> {
    let rows: Vec<uuid::Uuid> = sqlx::query_scalar(
      "SELECT input.artifact_id FROM factory_execution_inputs input \
       JOIN factory_execution_input_manifests manifest USING (operation_id) \
       WHERE input.operation_id=$1 AND input.media_type=$2 \
       AND manifest.published_at_millis IS NOT NULL AND input.deleted_at_millis IS NULL LIMIT 2",
    )
    .bind(operation.as_bytes().as_slice())
    .bind(octacity_server_store::FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE)
    .fetch_all(self.pool())
    .await
    .map_err(unavailable)?;
    match rows.as_slice() {
      [] => Ok(None),
      [artifact] => {
        read(
          self.pool(),
          ArtifactId::from_uuid(*artifact).map_err(|_| StoreError::Unavailable)?,
        )
        .await
      }
      _ => Err(conflict()),
    }
  }
  async fn reserve_factory_execution_inputs(
    &self,
    request: PublishFactoryExecutionInputs,
  ) -> Result<FactoryExecutionInputDisposition, StoreError> {
    apply(self.pool(), request, false).await
  }
  async fn authorize_factory_execution_input_write(
    &self,
    request: &PublishFactoryExecutionInputs,
    artifact: ArtifactId,
  ) -> Result<FactoryExecutionInputDisposition, StoreError> {
    let operation = request.intent.operation_id().map_err(|_| conflict())?;
    let mut checkout = CancellationSafeCheckout::acquire(self.pool()).await?;
    let result = authorize_input_write(checkout.connection(), request, operation, artifact).await;
    checkout.finish(result)
  }
  async fn published_factory_dependency(
    &self,
    operation: FactoryDigest,
    artifact: ArtifactId,
  ) -> Result<Option<PublishedExecutionInput>, StoreError> {
    read_selected(self.pool(), artifact, Some(operation)).await
  }
  async fn publish_factory_execution_inputs(&self, request: PublishFactoryExecutionInputs) -> Result<(), StoreError> {
    apply(self.pool(), request, true).await.map(|_| ())
  }
}

async fn authorize_input_write(
  connection: &mut PgConnection,
  request: &PublishFactoryExecutionInputs,
  operation: FactoryDigest,
  artifact: ArtifactId,
) -> Result<FactoryExecutionInputDisposition, StoreError> {
  let mut tx = begin_cancellable(connection).await?;
  crate::factory::execution::factory_run::verify_node_dispatch(
    &mut tx,
    &request.intent,
    &request.ownership,
    request.published_at,
  )
  .await?;
  let published: bool = sqlx::query_scalar(
      "SELECT manifest.published_at_millis IS NOT NULL FROM factory_execution_inputs input \
       JOIN factory_execution_input_manifests manifest USING (operation_id) \
       WHERE input.operation_id=$1 AND input.artifact_id=$2 AND input.deleted_at_millis IS NULL AND NOT manifest.cleanup_started",
    )
    .bind(operation.as_bytes().as_slice())
    .bind(artifact.as_uuid())
    .fetch_optional(&mut *tx)
    .await
    .map_err(unavailable)?
    .ok_or_else(conflict)?;
  tx.rollback().await.map_err(unavailable)?;
  Ok(if published {
    FactoryExecutionInputDisposition::Published
  } else {
    FactoryExecutionInputDisposition::Pending
  })
}

async fn apply(
  pool: &PgPool,
  request: PublishFactoryExecutionInputs,
  publish: bool,
) -> Result<FactoryExecutionInputDisposition, StoreError> {
  request.validate()?;
  let operation = request.intent.operation_id().map_err(|_| conflict())?;
  let bytes = serde_json::to_vec(&(&request.intent, &request.inputs)).map_err(|_| conflict())?;
  let digest = FactoryDigest::sha256("octacity.factory.execution-input-publication.v1", &[&bytes]);
  let mut checkout = CancellationSafeCheckout::acquire(pool).await?;
  let result = apply_on(checkout.connection(), request, publish, operation, digest).await;
  checkout.finish(result)
}

async fn apply_on(
  connection: &mut PgConnection,
  request: PublishFactoryExecutionInputs,
  publish: bool,
  operation: FactoryDigest,
  digest: FactoryDigest,
) -> Result<FactoryExecutionInputDisposition, StoreError> {
  if let Some((previous, published, cleanup_started)) = retained(&mut *connection, operation).await? {
    identical(previous, digest)?;
    if published {
      return Ok(FactoryExecutionInputDisposition::Published);
    }
    if cleanup_started {
      return Err(conflict());
    }
  }
  let mut tx = begin_cancellable(connection).await?;
  crate::factory::execution::factory_run::verify_node_dispatch(
    &mut tx,
    &request.intent,
    &request.ownership,
    request.published_at,
  )
  .await?;
  match retained(&mut *tx, operation).await? {
    Some((previous, published, cleanup_started)) => {
      identical(previous, digest)?;
      if published {
        tx.rollback().await.map_err(unavailable)?;
        return Ok(FactoryExecutionInputDisposition::Published);
      }
      if cleanup_started {
        return Err(conflict());
      }
      if !publish {
        tx.rollback().await.map_err(unavailable)?;
        return Ok(FactoryExecutionInputDisposition::Pending);
      }
    }
    None => {
      sqlx::query("INSERT INTO factory_execution_input_manifests (operation_id,run_id,manifest_digest,reserved_at_millis,expires_at_millis,cleanup_due_at_millis) VALUES ($1,$2,$3,$4,$5,$5)")
        .bind(operation.as_bytes().as_slice()).bind(request.intent.input().factory_run_id().as_uuid())
        .bind(digest.as_bytes().as_slice()).bind(request.published_at.unix_millis())
        .bind(request.intent.node().deadline().unix_millis()).execute(&mut *tx).await.map_err(unavailable)?;
      for entry in &request.inputs {
        let input = &entry.input;
        let artifact = input.artifact_id.parse::<ArtifactId>().map_err(|_| conflict())?;
        let content = ArtifactContentDigest::from_lower_hex(&input.sha256).map_err(|_| conflict())?;
        sqlx::query("INSERT INTO factory_execution_inputs (artifact_id,upload_id,operation_id,size_bytes,content_digest,media_type) VALUES ($1,$2,$3,$4,$5,$6)")
          .bind(artifact.as_uuid()).bind(entry.upload_id.as_uuid()).bind(operation.as_bytes().as_slice())
          .bind(i64::try_from(input.size_bytes).map_err(|_| conflict())?).bind(content.as_bytes().as_slice())
          .bind(&input.media_type).execute(&mut *tx).await.map_err(unavailable)?;
      }
    }
  }
  if publish {
    let cache_scope = request.dependency_cache_key.map(|key| FactoryDependencyCacheScope {
      project_id: request.intent.input().subject().project_id(),
      key,
    });
    let cache_revision = match cache_scope {
      Some(scope) => Some(next_dependency_cache_revision(&mut tx, scope).await?),
      None => None,
    };
    sqlx::query(concat!(
      "UPDATE factory_execution_input_manifests manifest SET published_at_millis=$2, dependency_cache_key=$3,
        dependency_cache_revision=$5,
        cleanup_due_at_millis=CASE WHEN ",
      retained_by_run!(),
      " THEN NULL ELSE manifest.cleanup_due_at_millis END
        FROM factory_runs run WHERE run.id=manifest.run_id AND manifest.operation_id=$4",
    ))
    .bind(octacity_server_store::FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE)
    .bind(request.published_at.unix_millis())
    .bind(request.dependency_cache_key.map(|key| key.as_bytes().to_vec()))
    .bind(operation.as_bytes().as_slice())
    .bind(cache_revision)
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    if let (Some(scope), Some(owner)) = (cache_scope, request.dependency_fetch_owner) {
      release_dependency_fetch(&mut *tx, scope, owner).await?;
    }
  }
  crate::factory::execution::factory_run::insert_audit(
    &mut tx,
    &FactoryAuditFact::new(
      request.intent.input().factory_run_id(),
      AuditActorKind::Worker,
      None,
      FactoryKey::new(if publish {
        "factory.execution_inputs_published"
      } else {
        "factory.execution_inputs_reserved"
      })
      .map_err(|_| conflict())?,
      digest,
      FactoryKey::new("accepted").map_err(|_| conflict())?,
      request.published_at,
    ),
  )
  .await?;
  tx.commit().await.map_err(unavailable)?;
  Ok(if publish {
    FactoryExecutionInputDisposition::Published
  } else {
    FactoryExecutionInputDisposition::Pending
  })
}

pub(crate) async fn read(pool: &PgPool, artifact: ArtifactId) -> Result<Option<PublishedExecutionInput>, StoreError> {
  read_selected(pool, artifact, None).await
}

async fn read_selected(
  pool: &PgPool,
  artifact: ArtifactId,
  operation: Option<FactoryDigest>,
) -> Result<Option<PublishedExecutionInput>, StoreError> {
  type Row = (uuid::Uuid, i64, Vec<u8>, String, i64);
  let row: Option<Row> = sqlx::query_as("SELECT input.upload_id,input.size_bytes,input.content_digest,input.media_type,manifest.expires_at_millis FROM factory_execution_inputs input JOIN factory_execution_input_manifests manifest USING (operation_id) WHERE input.artifact_id=$1 AND ($2::bytea IS NULL OR input.operation_id=$2) AND manifest.published_at_millis IS NOT NULL AND input.deleted_at_millis IS NULL")
    .bind(artifact.as_uuid()).bind(operation.map(|value| value.as_bytes().to_vec())).fetch_optional(pool).await.map_err(unavailable)?;
  row
    .map(|(upload, size, digest, media, expires)| {
      Ok(PublishedExecutionInput {
        artifact_id: artifact,
        upload_id: ArtifactUploadId::from_uuid(upload).map_err(|_| StoreError::Unavailable)?,
        size_bytes: u64::try_from(size).map_err(|_| StoreError::Unavailable)?,
        digest: ArtifactContentDigest::from_bytes(digest.try_into().map_err(|_| StoreError::Unavailable)?),
        media_type: ArtifactMediaType::new(media).map_err(|_| StoreError::Unavailable)?,
        expires_at: Some(Timestamp::from_unix_millis(expires).map_err(|_| StoreError::Unavailable)?),
      })
    })
    .transpose()
}

#[derive(sqlx::FromRow)]
struct CompilerCleanupCandidate {
  #[sqlx(flatten)]
  row: CleanupRow,
  ordinality: i64,
}

async fn expired_compiler_page(
  pool: &PgPool,
  observed_at: Timestamp,
  limit: u16,
  cursor: Option<&FactoryInputCleanupCursor>,
) -> Result<FactoryInputCleanupPage, StoreError> {
  let sweep = CleanupSweep::new(observed_at, limit, cursor);
  let page: Vec<(i64, Vec<u8>)> = sqlx::query_as(COMPILER_CLEANUP_PAGE)
    .bind(sweep.cutoff.unix_millis())
    .bind(i64::from(sweep.scan_limit))
    .bind(sweep.after.0)
    .bind(sweep.after.1)
    .fetch_all(pool)
    .await
    .map_err(unavailable)?;
  if page.is_empty() {
    return Ok(FactoryInputCleanupPage {
      inputs: Vec::new(),
      next: None,
    });
  }
  let owners: Vec<&[u8]> = page.iter().map(|(_, id)| id.as_slice()).collect();
  let rows: Vec<CompilerCleanupCandidate> = sqlx::query_as(EXPIRED_INPUTS)
    .bind(sweep.cutoff.unix_millis())
    .bind(owners)
    .bind(i64::from(limit))
    .fetch_all(pool)
    .await
    .map_err(unavailable)?;
  let last_selected = rows
    .last()
    .filter(|_| rows.len() == usize::from(limit))
    .map(|row| row.ordinality);
  let next = sweep
    .resume_after(page, last_selected)?
    .map(|(due, id)| sweep.cursor(due, id));
  let inputs = rows
    .into_iter()
    .map(|candidate| candidate.row.input())
    .collect::<Result<_, _>>()?;
  Ok(FactoryInputCleanupPage { inputs, next })
}

#[async_trait]
impl FactoryExecutionInputRetentionStore for PostgresStore {
  async fn expired_execution_inputs_page(
    &self,
    observed_at: Timestamp,
    limit: u16,
    scope: FactoryExecutionInputRetentionScope,
    after: Option<&FactoryInputCleanupCursor>,
  ) -> Result<FactoryInputCleanupPage, StoreError> {
    validate_cleanup_limit(limit)?;
    match scope {
      FactoryExecutionInputRetentionScope::Compiler => {
        expired_compiler_page(self.pool(), observed_at, limit, after).await
      }
      FactoryExecutionInputRetentionScope::ProjectText => {
        crate::projects::project_text_retention::expired_page(self.pool(), observed_at, limit, after).await
      }
      FactoryExecutionInputRetentionScope::ProjectSkill => {
        crate::projects::project_skill_import::expired_page(self.pool(), observed_at, limit, after).await
      }
    }
  }

  async fn begin_factory_execution_input_deletion(
    &self,
    expected: &PublishedExecutionInput,
    observed_at: Timestamp,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<Option<FactoryExecutionInputDeletion>, StoreError> {
    use FactoryExecutionInputRetentionScope::{Compiler, ProjectSkill, ProjectText};
    let claimed = match scope {
      Compiler => return begin_compiler_input_deletion(self.pool(), expected, observed_at).await,
      ProjectText => {
        crate::projects::project_text_retention::authorize_deletion(self.pool(), expected, observed_at).await?
      }
      ProjectSkill => {
        crate::projects::project_skill_import::authorize_deletion(self.pool(), expected, observed_at).await?
      }
    };
    Ok(claimed.then_some(FactoryExecutionInputDeletion::DeleteProjectInput))
  }

  async fn defer_execution_input_deletion(
    &self,
    expected: &PublishedExecutionInput,
    observed_at: Timestamp,
    retry_at: Timestamp,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<(), StoreError> {
    use FactoryExecutionInputRetentionScope::{Compiler, ProjectSkill, ProjectText};
    if retry_at <= observed_at {
      return Err(conflict());
    }
    let recorded = match scope {
      Compiler => return defer_compiler_input(self.pool(), expected, observed_at, retry_at).await,
      ProjectText => {
        crate::projects::project_text_retention::defer(self.pool(), expected, observed_at, retry_at).await?
      }
      ProjectSkill => {
        crate::projects::project_skill_import::defer(self.pool(), expected, observed_at, retry_at).await?
      }
    };
    if recorded { Ok(()) } else { Err(conflict()) }
  }

  async fn complete_factory_execution_input_deletion(
    &self,
    request: CompleteFactoryExecutionInputDeletion,
    scope: FactoryExecutionInputRetentionScope,
  ) -> Result<FactoryExecutionInputDeletionCompletion, StoreError> {
    if request
      .expected
      .expires_at
      .is_none_or(|expires| request.deleted_at < expires)
    {
      return Err(conflict());
    }
    use FactoryExecutionInputRetentionScope::{Compiler, ProjectSkill, ProjectText};
    let outcome = match scope {
      Compiler => return complete_compiler_input_deletion(self.pool(), request).await,
      ProjectText => crate::projects::project_text_retention::complete(self.pool(), &request).await?,
      ProjectSkill => crate::projects::project_skill_import::complete(self.pool(), &request).await?,
    };
    Ok(outcome.unwrap_or(FactoryExecutionInputDeletionCompletion::NoLongerTracked))
  }
}

async fn begin_compiler_input_deletion(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
) -> Result<Option<FactoryExecutionInputDeletion>, StoreError> {
  let mut tx = pool.begin().await.map_err(unavailable)?;
  if !matches!(
    lock_input_run(&mut tx, expected.artifact_id).await?,
    NowaitRow::Locked(_)
  ) {
    return Ok(None);
  }
  let Some(row) = cleanup_input(&mut tx, expected.artifact_id).await? else {
    return Ok(None);
  };
  if row.input()? != *expected || row.deleted_at_millis.is_some() || !row.cleanup_due(observed_at) {
    return Ok(None);
  }
  mark_cleanup_started(&mut tx, expected.artifact_id).await?;
  tx.commit().await.map_err(unavailable)?;
  Ok(Some(FactoryExecutionInputDeletion::RetireCompilerInput))
}

async fn complete_compiler_input_deletion(
  pool: &PgPool,
  request: CompleteFactoryExecutionInputDeletion,
) -> Result<FactoryExecutionInputDeletionCompletion, StoreError> {
  let mut tx = pool.begin().await.map_err(unavailable)?;
  match lock_input_run(&mut tx, request.expected.artifact_id).await? {
    NowaitRow::Locked(_) => {}
    NowaitRow::Contended => return Ok(FactoryExecutionInputDeletionCompletion::Contended),
    NowaitRow::Missing => return Ok(FactoryExecutionInputDeletionCompletion::NoLongerTracked),
  }
  let Some(row) = cleanup_input(&mut tx, request.expected.artifact_id).await? else {
    return Ok(FactoryExecutionInputDeletionCompletion::NoLongerTracked);
  };
  if row.input()? != request.expected || request.deleted_at.unix_millis() < row.expires_at_millis {
    return Err(conflict());
  }
  if row.deleted_at_millis.is_some() {
    return Ok(FactoryExecutionInputDeletionCompletion::Acknowledged);
  }
  // A concurrent failed deletion may have deferred another attempt after
  // this worker had already obtained its retirement fence.
  if row.cleanup_due_at_millis.is_none() || (!row.cleanup_due(request.deleted_at) && !row.cleanup_started) {
    return Err(conflict());
  }
  mark_cleanup_started(&mut tx, request.expected.artifact_id).await?;
  sqlx::query("UPDATE factory_execution_inputs SET deleted_at_millis=$2 WHERE artifact_id=$1")
    .bind(request.expected.artifact_id.as_uuid())
    .bind(request.deleted_at.unix_millis())
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
  refresh_compiler_cleanup_due(&mut tx, request.expected.artifact_id).await?;
  let digest = FactoryDigest::sha256(
    "octacity.factory.execution-input-deleted.v1",
    &[
      request.expected.artifact_id.as_uuid().as_bytes(),
      request.expected.upload_id.as_uuid().as_bytes(),
      &request.expected.digest.as_bytes(),
    ],
  );
  crate::factory::execution::factory_run::insert_audit(
    &mut tx,
    &FactoryAuditFact::new(
      octacity_server_factory::FactoryRunId::from_uuid(row.run_id).map_err(|_| StoreError::Unavailable)?,
      AuditActorKind::Worker,
      None,
      FactoryKey::new("factory.execution_input_deleted").map_err(|_| conflict())?,
      digest,
      FactoryKey::new("accepted").map_err(|_| conflict())?,
      request.deleted_at,
    ),
  )
  .await?;
  tx.commit().await.map_err(unavailable)?;
  Ok(FactoryExecutionInputDeletionCompletion::Acknowledged)
}
async fn defer_compiler_input(
  pool: &PgPool,
  expected: &PublishedExecutionInput,
  observed_at: Timestamp,
  retry_at: Timestamp,
) -> Result<(), StoreError> {
  let mut tx = pool.begin().await.map_err(unavailable)?;
  if !matches!(
    lock_input_run(&mut tx, expected.artifact_id).await?,
    NowaitRow::Locked(_)
  ) {
    return Ok(());
  }
  let row = cleanup_input(&mut tx, expected.artifact_id)
    .await?
    .ok_or_else(conflict)?;
  if row.input()? != *expected || row.deleted_at_millis.is_some() || !row.cleanup_due(observed_at) {
    return Ok(());
  }
  sqlx::query("UPDATE factory_execution_inputs SET cleanup_retry_at_millis=$2 WHERE artifact_id=$1")
    .bind(expected.artifact_id.as_uuid())
    .bind(retry_at.unix_millis())
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
  refresh_compiler_cleanup_due(&mut tx, expected.artifact_id).await?;
  tx.commit().await.map_err(unavailable)
}

async fn refresh_compiler_cleanup_due(
  tx: &mut Transaction<'_, Postgres>,
  artifact: ArtifactId,
) -> Result<(), StoreError> {
  sqlx::query(
    "UPDATE factory_execution_input_manifests manifest
     SET cleanup_due_at_millis=(
       SELECT MIN(GREATEST(manifest.expires_at_millis,input.cleanup_retry_at_millis))
       FROM factory_execution_inputs input
       WHERE input.operation_id=manifest.operation_id AND input.deleted_at_millis IS NULL
     )
     FROM factory_execution_inputs target
     WHERE target.artifact_id=$1 AND manifest.operation_id=target.operation_id",
  )
  .bind(artifact.as_uuid())
  .execute(&mut **tx)
  .await
  .map_err(unavailable)?;
  Ok(())
}

// Publication, Run hiding, and cleanup serialize on the same Run row.
async fn lock_input_run(
  tx: &mut Transaction<'_, Postgres>,
  artifact: ArtifactId,
) -> Result<NowaitRow<i32>, StoreError> {
  nowait_row(
    sqlx::query_scalar(
      "SELECT 1 FROM factory_execution_inputs input JOIN factory_execution_input_manifests manifest USING (operation_id)
       JOIN factory_runs run ON run.id=manifest.run_id WHERE input.artifact_id=$1 FOR UPDATE OF run NOWAIT",
    )
    .bind(artifact.as_uuid())
    .fetch_optional(&mut **tx)
    .await,
  )
}

async fn cleanup_input(
  tx: &mut Transaction<'_, Postgres>,
  artifact: ArtifactId,
) -> Result<Option<CleanupRow>, StoreError> {
  sqlx::query_as(
    "SELECT input.artifact_id,input.upload_id,input.size_bytes,input.content_digest,input.media_type,
      manifest.expires_at_millis,manifest.run_id,input.deleted_at_millis,manifest.cleanup_due_at_millis,
      input.cleanup_retry_at_millis,manifest.cleanup_started
     FROM factory_execution_inputs input JOIN factory_execution_input_manifests manifest USING (operation_id)
     WHERE input.artifact_id=$1",
  )
  .bind(artifact.as_uuid())
  .fetch_optional(&mut **tx)
  .await
  .map_err(unavailable)
}

async fn mark_cleanup_started(tx: &mut Transaction<'_, Postgres>, artifact: ArtifactId) -> Result<(), StoreError> {
  sqlx::query(
    "UPDATE factory_execution_input_manifests manifest SET cleanup_started=true
     FROM factory_execution_inputs input WHERE input.artifact_id=$1
       AND input.operation_id=manifest.operation_id AND NOT manifest.cleanup_started",
  )
  .bind(artifact.as_uuid())
  .execute(&mut **tx)
  .await
  .map_err(unavailable)?;
  Ok(())
}
#[derive(sqlx::FromRow)]
struct CleanupRow {
  artifact_id: uuid::Uuid,
  upload_id: uuid::Uuid,
  size_bytes: i64,
  content_digest: Vec<u8>,
  media_type: String,
  expires_at_millis: i64,
  run_id: uuid::Uuid,
  deleted_at_millis: Option<i64>,
  cleanup_due_at_millis: Option<i64>,
  cleanup_retry_at_millis: Option<i64>,
  cleanup_started: bool,
}
impl CleanupRow {
  fn cleanup_due(&self, at: Timestamp) -> bool {
    self.cleanup_due_at_millis.is_some_and(|due| due <= at.unix_millis())
      && self
        .cleanup_retry_at_millis
        .is_none_or(|retry| retry <= at.unix_millis())
  }

  fn input(&self) -> Result<PublishedExecutionInput, StoreError> {
    Ok(PublishedExecutionInput {
      artifact_id: ArtifactId::from_uuid(self.artifact_id).map_err(|_| StoreError::Unavailable)?,
      upload_id: ArtifactUploadId::from_uuid(self.upload_id).map_err(|_| StoreError::Unavailable)?,
      size_bytes: u64::try_from(self.size_bytes).map_err(|_| StoreError::Unavailable)?,
      digest: ArtifactContentDigest::from_bytes(
        self
          .content_digest
          .as_slice()
          .try_into()
          .map_err(|_| StoreError::Unavailable)?,
      ),
      media_type: ArtifactMediaType::new(self.media_type.clone()).map_err(|_| StoreError::Unavailable)?,
      expires_at: Some(Timestamp::from_unix_millis(self.expires_at_millis).map_err(|_| StoreError::Unavailable)?),
    })
  }
}
