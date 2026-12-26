mod support;
use octacity_server_domain::ProjectId;
use octacity_server_store::{
  testing::{management_mutation, skill_import_contract_request, verify_project_skill_import_publication},
  *,
};
use octacity_server_store_postgres::PostgresStore;
use support::TestDatabase;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn cleanup_fences_a_multi_file_import_once_and_keeps_artifact_page_order() {
  use octacity_server_domain::{ArtifactId, ArtifactUploadId};
  use octacity_server_factory::{
    FactoryArtifactReference, FactoryDigest, FactoryRepositoryPath, FactoryRoleSkillBundle,
  };

  let db = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id,name,version,created_at,updated_at) VALUES ($1,'skill owner',1,to_timestamp(0),to_timestamp(0))")
    .bind(project.as_uuid()).execute(&db.pool).await.unwrap();
  let store = PostgresStore::new(db.pool.clone());
  let mut request = skill_import_contract_request(project);
  let mut files = request.intent.bundle.files().clone();
  for path in ["references/a.md", "references/b.md"] {
    let id = ArtifactId::generate();
    files.insert(
      FactoryRepositoryPath::new(path).unwrap(),
      FactoryArtifactReference::new(id, FactoryDigest::content_sha256(b"example"), 7).unwrap(),
    );
    request.intent.uploads.insert(id, ArtifactUploadId::generate());
  }
  request.intent.bundle = FactoryRoleSkillBundle::new(
    request.intent.bundle.reference().identity().clone(),
    request.intent.bundle.reference().version().clone(),
    files,
  )
  .unwrap();
  let staged = store
    .reserve_project_skill_import(management_mutation(request.clone()))
    .await
    .unwrap();
  sqlx::raw_sql(
    "CREATE TABLE skill_fence_writes (import_id bytea NOT NULL);
     CREATE FUNCTION count_skill_fence_writes() RETURNS trigger LANGUAGE plpgsql AS $$
       BEGIN INSERT INTO skill_fence_writes VALUES (NEW.id); RETURN NEW; END $$;
     CREATE TRIGGER count_skill_fence_writes AFTER UPDATE OF cleanup_started_at_millis ON project_skill_imports
       FOR EACH ROW EXECUTE FUNCTION count_skill_fence_writes();",
  )
  .execute(&db.pool)
  .await
  .unwrap();
  let scope = FactoryExecutionInputRetentionScope::ProjectSkill;
  let first = store
    .expired_execution_inputs_page(staged.staging_until, 2, scope, None)
    .await
    .unwrap();
  let second = store
    .expired_execution_inputs_page(staged.staging_until, 2, scope, first.next.as_ref())
    .await
    .unwrap();
  let mut expected = staged.inputs().unwrap();
  expected.sort_by_key(|input| input.artifact_id.as_uuid());
  assert_eq!(first.inputs, expected[..2]);
  assert_eq!(second.inputs, expected[2..]);
  assert!(second.next.is_none());
  let writes: i64 = sqlx::query_scalar("SELECT count(*) FROM skill_fence_writes")
    .fetch_one(&db.pool)
    .await
    .unwrap();
  assert_eq!(writes, 1, "an import fence must be written only once even across pages");
  assert!(
    store
      .publish_project_skill_import(management_mutation(request))
      .await
      .is_err()
  );

  // The byte deletion and retry acknowledgement need the exact per-file
  // identity, even when the skill document is not available to the worker.
  sqlx::query("ALTER TABLE project_skill_imports RENAME COLUMN document TO skill_document")
    .execute(&db.pool)
    .await
    .unwrap();
  let observed_at = staged.staging_until;
  let retry_at = octacity_server_domain::Timestamp::from_unix_millis(observed_at.unix_millis() + 30).unwrap();
  let mut mismatched = expected[0].clone();
  mismatched.upload_id = ArtifactUploadId::generate();
  assert!(matches!(
    store
      .complete_factory_execution_input_deletion(
        CompleteFactoryExecutionInputDeletion {
          expected: mismatched,
          deleted_at: observed_at,
        },
        scope
      )
      .await,
    Err(StoreError::Conflict { .. })
  ));
  store
    .defer_execution_input_deletion(&expected[0], observed_at, retry_at, scope)
    .await
    .unwrap();
  for input in &expected[1..] {
    assert_eq!(
      store
        .complete_factory_execution_input_deletion(
          CompleteFactoryExecutionInputDeletion {
            expected: input.clone(),
            deleted_at: observed_at,
          },
          scope
        )
        .await
        .unwrap(),
      FactoryExecutionInputDeletionCompletion::Acknowledged
    );
  }
  sqlx::query("ALTER TABLE project_skill_imports RENAME COLUMN skill_document TO document")
    .execute(&db.pool)
    .await
    .unwrap();
  assert_eq!(
    store.expired_execution_inputs(retry_at, 3, scope).await.unwrap(),
    expected[..1]
  );
  db.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn cleanup_identity_upgrade_preserves_legacy_imports_and_retry_times() {
  use octacity_server_store_postgres::{MIGRATOR, migrate, run_migrator};
  use sqlx::{migrate::Migrator, types::Json};

  let db = TestDatabase::empty().await;
  let prefix = Migrator::with_migrations(
    MIGRATOR
      .iter()
      .filter(|migration| migration.version < 167)
      .cloned()
      .collect(),
  );
  run_migrator(&db.pool, &prefix).await.unwrap();
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id,name,version,created_at,updated_at) VALUES ($1,'legacy skill owner',1,to_timestamp(0),to_timestamp(0))")
    .bind(project.as_uuid()).execute(&db.pool).await.unwrap();
  let pending = skill_import_contract_request(project);
  let published = skill_import_contract_request(project);
  let mut records = Vec::new();
  for (request, published) in [(pending, false), (published, true)] {
    let mut record = ProjectSkillImportRecord::reserve(request.intent, request.now).unwrap();
    record.published_at = published.then_some(request.now);
    let reference = record.intent.bundle.reference();
    let import_digest = reference.digest().as_bytes();
    let import = import_digest.as_slice();
    let retry_at =
      octacity_server_domain::Timestamp::from_unix_millis(record.staging_until.unix_millis() + 30).unwrap();
    sqlx::query("INSERT INTO project_skill_imports (id,project_id,security_scope,replay_key,skill_identity,skill_version,document,staging_until_millis,published_at_millis) VALUES ($1,$2,'legacy',$3,$4,$5,$6,$7,$8)")
      .bind(import).bind(project.as_uuid()).bind(reference.version().as_str()).bind(reference.identity().as_str())
      .bind(reference.version().as_str()).bind(Json(&record)).bind(record.staging_until.unix_millis())
      .bind(record.published_at.map(|timestamp| timestamp.unix_millis())).execute(&db.pool).await.unwrap();
    for input in record.inputs().unwrap() {
      sqlx::query(
        "INSERT INTO project_skill_input_objects (artifact_id,import_id,recheck_at_millis) VALUES ($1,$2,$3)",
      )
      .bind(input.artifact_id.as_uuid())
      .bind(import)
      .bind((!published).then_some(retry_at.unix_millis()))
      .execute(&db.pool)
      .await
      .unwrap();
    }
    records.push((record, retry_at));
  }
  migrate(&db.pool).await.unwrap();

  let store = PostgresStore::new(db.pool.clone());
  let [(pending, retry_at), (published, _)] = records.try_into().unwrap();
  let scope = FactoryExecutionInputRetentionScope::ProjectSkill;
  assert!(
    store
      .expired_execution_inputs(pending.staging_until, 10, scope)
      .await
      .unwrap()
      .is_empty()
  );
  assert_eq!(
    store.expired_execution_inputs(retry_at, 10, scope).await.unwrap(),
    pending.inputs().unwrap()
  );
  assert_eq!(
    store
      .project_skill_import(project, published.intent.bundle.reference())
      .await
      .unwrap(),
    Some(published.clone())
  );

  // Artifact transfer needs only the migrated file row and its publication
  // state. Hide the bundle document after verifying it survived the upgrade.
  sqlx::query("ALTER TABLE project_skill_imports RENAME COLUMN document TO skill_document")
    .execute(&db.pool)
    .await
    .unwrap();
  for file in published.inputs().unwrap() {
    assert_eq!(store.published_execution_input(file.artifact_id).await.unwrap(), file);
  }
  for file in pending.inputs().unwrap() {
    assert!(matches!(
      store.published_execution_input(file.artifact_id).await,
      Err(StoreError::NotFound { .. })
    ));
  }
  db.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn project_skill_import_is_atomic_durable_and_uses_existing_transfer_and_cleanup() {
  let db = TestDatabase::migrated().await;
  let project = ProjectId::generate();
  sqlx::query("INSERT INTO projects (id,name,version,created_at,updated_at) VALUES ($1,'skill owner',1,to_timestamp(0),to_timestamp(0))").bind(project.as_uuid()).execute(&db.pool).await.unwrap();
  let store = PostgresStore::new(db.pool.clone());
  let original_contract = verify_project_skill_import_publication(
    &store,
    &support::evidence::PostgresEvidenceProbe(db.pool.clone()),
    project,
  )
  .await;
  let mut request = skill_import_contract_request(project);
  request.intent.idempotency_key = "transfer".parse().unwrap();
  let pending = store
    .reserve_project_skill_import(management_mutation(request.clone()))
    .await
    .unwrap();
  assert!(pending.published_at.is_none());
  assert!(
    store
      .project_skill_import(project, request.intent.bundle.reference())
      .await
      .unwrap()
      .is_none()
  );
  let artifact = *request.intent.uploads.keys().next().unwrap();
  assert!(store.published_execution_input(artifact).await.is_err());
  let original = store
    .publish_project_skill_import(management_mutation(request.clone()))
    .await
    .unwrap();
  let restarted = PostgresStore::new(db.pool.clone());
  assert_eq!(
    restarted
      .reserve_project_skill_import(management_mutation(request.clone()))
      .await
      .unwrap(),
    original
  );
  assert_eq!(
    restarted
      .project_skill_import(project, request.intent.bundle.reference())
      .await
      .unwrap(),
    Some(original.clone())
  );
  assert!(
    restarted
      .project_skill_import(ProjectId::generate(), request.intent.bundle.reference())
      .await
      .unwrap()
      .is_none()
  );
  assert_eq!(
    restarted.published_execution_input(artifact).await.unwrap(),
    original.inputs().unwrap()[0]
  );
  let mut conflict = request.clone();
  conflict.intent.bundle = skill_import_contract_request(project).intent.bundle;
  assert!(
    restarted
      .reserve_project_skill_import(management_mutation(conflict))
      .await
      .is_err()
  );
  let mut abandoned = skill_import_contract_request(project);
  abandoned.intent.idempotency_key = "abandoned".parse().unwrap();
  let staged = store
    .reserve_project_skill_import(management_mutation(abandoned.clone()))
    .await
    .unwrap();
  let expired = store
    .expired_factory_execution_inputs(staged.staging_until, 100)
    .await
    .unwrap();
  assert_eq!(expired, staged.inputs().unwrap());
  assert_eq!(
    store
      .begin_factory_execution_input_deletion(
        &expired[0],
        staged.staging_until,
        FactoryExecutionInputRetentionScope::ProjectSkill
      )
      .await
      .unwrap(),
    Some(FactoryExecutionInputDeletion::DeleteProjectInput)
  );
  // A publisher can have sampled time before waiting on a transaction lock.
  // Cleanup claiming this import must permanently fence that stale publication.
  assert!(
    store
      .publish_project_skill_import(management_mutation(abandoned.clone()))
      .await
      .is_err()
  );
  abandoned.now = staged.staging_until;
  assert!(
    store
      .publish_project_skill_import(management_mutation(abandoned))
      .await
      .is_err()
  );
  store
    .complete_factory_execution_input_deletion(
      CompleteFactoryExecutionInputDeletion {
        expected: expired[0].clone(),
        deleted_at: staged.staging_until,
      },
      FactoryExecutionInputRetentionScope::ProjectSkill,
    )
    .await
    .unwrap();
  assert!(
    store
      .expired_factory_execution_inputs(staged.staging_until, 100)
      .await
      .unwrap()
      .is_empty()
  );
  assert!(original_contract.published_at.is_some());
  // Published profile content must not be deleted as abandoned staging.
  assert!(
    store
      .project_skill_import(project, original.intent.bundle.reference())
      .await
      .unwrap()
      .is_some()
  );
  db.cleanup().await;
}
