use support::authoritative_fixture;
mod support;

use authoritative_fixture::seed_authoritative_prerequisites;
use std::time::Duration;

use octacity_server_domain::Timestamp;
use octacity_server_factory::{FactoryClaim, FactoryClaimFence, FactoryDigest, FactoryKey, FactoryRunId};
use octacity_server_store::{
  AdvanceFactoryRetentionWork, ClaimFactoryOutbox, ClaimFactoryRetentionWork, FactoryOutboxFailure,
  FactoryOutboxRecord, FactoryOutboxSettlement, FactoryRetentionStore as _, FactoryReviewPublicationCheckpoint,
  FactoryRunStore as _, FailFactoryRetentionWork, RestoreInventoryStore as _, SettleFactoryOutbox, StoreError,
  TriggerAcceptanceStore as _, WorkerOwner, testing::authoritative_store_contract_fixture,
};
use octacity_server_store_postgres::{PostgresAuthoritativeStore, PostgresStore};
use sqlx::{Executor as _, types::Json};
use support::TestDatabase;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn outbox_upgrade_claims_retained_pending_work_without_reopening_a_completed_effect() {
  let database = TestDatabase::empty().await;
  let previous = sqlx::migrate::Migrator::with_migrations(
    octacity_server_store_postgres::MIGRATOR
      .iter()
      .filter(|migration| migration.version < 151)
      .cloned()
      .collect(),
  );
  octacity_server_store_postgres::run_migrator(&database.pool, &previous)
    .await
    .unwrap();
  seed_factory_runs_in_schema(&database.pool, false).await;
  let now = database.database_time_millis().await + 60_000;
  let kind = FactoryKey::new("delivery.review-summary.upgrade").unwrap();
  let pending = |value, run| {
    FactoryOutboxRecord::pending(
      FactoryDigest::from_bytes([value; 32]),
      run,
      kind.clone(),
      FactoryDigest::from_bytes([77; 32]),
      time(now),
      time(now),
    )
  };
  let original = pending(61, run_id(1));
  let next = pending(62, run_id(2));
  let owner = FactoryKey::new("previous-owner").unwrap();
  let lease = FactoryClaim::new(
    FactoryClaimFence::new(FactoryDigest::from_bytes([78; 32])),
    time(now),
    time(now + 100),
  )
  .unwrap();
  let claimed = FactoryOutboxRecord::claimed(&original, owner.clone(), lease, 0, time(now));
  let delivered = FactoryOutboxRecord::terminal(
    &claimed,
    octacity_server_store::FactoryOutboxState::Delivered,
    time(now + 1),
  );
  let mut tx = database.pool.begin().await.unwrap();
  for row in [&original, &delivered, &next] {
    insert_outbox_in_schema(&mut tx, row, false).await;
  }
  tx.commit().await.unwrap();
  octacity_server_store_postgres::migrate(&database.pool).await.unwrap();

  // A delayed claim can arrive after migration. Its later timestamp cannot
  // replace the terminal outcome at the same attempt.
  let late_claim = FactoryOutboxRecord::claimed(&original, owner, lease, 0, time(now + 2));
  let mut tx = database.pool.begin().await.unwrap();
  insert_outbox(&mut tx, &late_claim).await;
  tx.commit().await.unwrap();

  let store = PostgresStore::new(database.pool.clone());
  let claims = store
    .claim_factory_outbox(
      ClaimFactoryOutbox::new(
        FactoryKey::new("next-owner").unwrap(),
        time(now + 100),
        time(now + 200),
        2,
      )
      .unwrap()
      .only_kind(kind),
    )
    .await
    .unwrap();
  assert_eq!(claims.len(), 1);
  assert_eq!(claims[0].record.operation_id, next.operation_id);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn exhausted_outbox_claim_retires_without_blocking_healthy_work() {
  for path in ["settlement", "takeover", "restore"] {
    let database = TestDatabase::migrated().await;
    seed_factory_runs(&database.pool).await;
    let now = database.database_time_millis().await + 60_000;
    let kind = FactoryKey::new("delivery.review-summary.capacity").unwrap();
    let owner = FactoryKey::new("previous-owner").unwrap();
    let claim = FactoryClaim::new(
      FactoryClaimFence::new(FactoryDigest::from_bytes([61; 32])),
      time(now),
      time(now + 100),
    )
    .unwrap();
    let original = FactoryOutboxRecord::pending(
      FactoryDigest::from_bytes([71; 32]),
      run_id(1),
      kind.clone(),
      FactoryDigest::from_bytes([81; 32]),
      time(now),
      time(now),
    );
    let exhausted = FactoryOutboxRecord::claimed(&original, owner.clone(), claim, u16::MAX, time(now));
    let healthy = FactoryOutboxRecord::pending(
      FactoryDigest::from_bytes([72; 32]),
      run_id(2),
      kind.clone(),
      FactoryDigest::from_bytes([82; 32]),
      time(now),
      time(now),
    );
    let mut tx = database.pool.begin().await.unwrap();
    for row in [&original, &exhausted, &healthy] {
      insert_outbox(&mut tx, row).await;
    }
    tx.commit().await.unwrap();
    let store = PostgresStore::new(database.pool.clone());
    if path == "settlement" {
      let settlement = SettleFactoryOutbox {
        operation_id: exhausted.operation_id,
        owner,
        fence: claim.fence(),
        observed_at: time(now + 1),
        settlement: FactoryOutboxSettlement::RetryAt(time(now + 2)),
      };
      let failed = store.settle_factory_outbox(settlement.clone()).await.unwrap();
      assert_eq!(failed.failure, Some(FactoryOutboxFailure::Exhausted));
      assert_eq!(store.settle_factory_outbox(settlement).await.unwrap(), failed);
    } else if path == "restore" {
      let recovery = store.recover_restored_factory_state(time(now + 1), 2).await.unwrap();
      assert!(!recovery.has_more);
      assert_eq!(
        recovery.requeued_outbox, 1,
        "restore also requeues the ordinary fixture claim"
      );
      assert_eq!(recovery.exhausted_outbox, 1);
    }
    let claims = store
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(
          FactoryKey::new("next-owner").unwrap(),
          time(now + 100),
          time(now + 200),
          2,
        )
        .unwrap()
        .only_kind(kind),
      )
      .await
      .unwrap();
    assert_eq!(claims.len(), 1, "{path}");
    assert_eq!(claims[0].record.operation_id, healthy.operation_id);
    let failure: Json<FactoryOutboxFailure> =
      sqlx::query_scalar("SELECT failure FROM factory_outbox_records WHERE operation_id=$1 AND state='failed'")
        .bind(exhausted.operation_id.as_bytes().to_vec())
        .fetch_one(&database.pool)
        .await
        .unwrap();
    assert_eq!(failure.0, FactoryOutboxFailure::Exhausted);
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn hidden_run_cannot_reserve_or_reclaim_an_outbox_write() {
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  let store = PostgresStore::new(database.pool.clone());
  let now = database.database_time_millis().await + 60_000;
  let kind = FactoryKey::new("delivery.review-summary.hidden").unwrap();
  let pending = FactoryOutboxRecord::pending(
    FactoryDigest::from_bytes([73; 32]),
    run_id(3),
    kind.clone(),
    FactoryDigest::from_bytes([83; 32]),
    time(now),
    time(now),
  );
  let mut tx = database.pool.begin().await.unwrap();
  insert_outbox(&mut tx, &pending).await;
  tx.commit().await.unwrap();
  let claim = |at| {
    ClaimFactoryOutbox::new(FactoryKey::new("summary-worker").unwrap(), time(at), time(at + 100), 1)
      .unwrap()
      .only_kind(kind.clone())
  };
  let claimed = store
    .claim_factory_outbox(claim(now))
    .await
    .unwrap()
    .pop()
    .unwrap()
    .record;
  let owner = WorkerOwner::new("hide-run").unwrap();
  assert_eq!(
    store
      .claim_factory_retention_work(
        ClaimFactoryRetentionWork::new(owner.clone(), time(now + 1), time(now + 90), 1).unwrap()
      )
      .await
      .unwrap()
      .len(),
    1
  );
  let pass = store
    .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id(3), owner, time(now + 2), 1).unwrap())
    .await
    .unwrap();
  assert!(!pass.completed);
  assert!(matches!(
    store.reserve_factory_outbox_write(&claimed, time(now + 3)).await,
    Err(StoreError::Conflict { .. } | StoreError::NotFound { .. })
  ));
  assert!(store.claim_factory_outbox(claim(now + 100)).await.unwrap().is_empty());
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn factory_retention_preserves_live_runs_and_retries_bounded_cleanup() {
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  let store = PostgresStore::new(database.pool.clone());
  let owner = WorkerOwner::new("factory-retention:test").unwrap();

  let claims = store
    .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(20), time(30), 8).unwrap())
    .await
    .unwrap();
  assert_eq!(
    claims.iter().map(|claim| claim.run_id).collect::<Vec<_>>(),
    vec![run_id(3)],
    "running and waiting Runs retain their exact state even if malformed work is present"
  );

  let first = store
    .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id(3), owner.clone(), time(21), 2).unwrap())
    .await
    .unwrap();
  assert_eq!(first.released_references, 2);
  assert!(!first.completed);
  assert_eq!(run_visibility(&database.pool, run_id(3)).await, (false, 1));

  let reclaimed = store
    .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(22), time(32), 8).unwrap())
    .await
    .unwrap();
  assert_eq!(reclaimed.len(), 1);
  assert_eq!(reclaimed[0].run_id, run_id(3));
  let second = store
    .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id(3), owner, time(23), 2).unwrap())
    .await
    .unwrap();
  assert_eq!(second.released_references, 1);
  assert_eq!(second.deleted_records, 2);
  assert!(!second.completed);
  assert_eq!(run_visibility(&database.pool, run_id(3)).await, (false, 0));

  let owner = WorkerOwner::new("factory-retention:metadata").unwrap();
  let mut completed = false;
  for observed_at in 24..32 {
    let claims = store
      .claim_factory_retention_work(
        ClaimFactoryRetentionWork::new(owner.clone(), time(observed_at), time(observed_at + 10), 1).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(claims.len(), 1);
    let pass = store
      .advance_factory_retention_work(
        AdvanceFactoryRetentionWork::new(run_id(3), owner.clone(), time(observed_at), 2).unwrap(),
      )
      .await
      .unwrap();
    if pass.completed {
      completed = true;
      break;
    }
  }
  assert!(completed, "bounded metadata cleanup must eventually complete");

  let recovery = store.recover_restored_factory_state(time(40), 1).await.unwrap();
  assert_eq!(recovery.expired_claims, 1);
  assert_eq!(recovery.expired_retention_claims, 1);
  assert_eq!(recovery.requeued_outbox, 1);
  assert!(!recovery.has_more);
  let (claim_id, latest_outbox): (Option<Vec<u8>>, String) = sqlx::query_as(
    "SELECT current.claim_id, latest.state FROM factory_run_current AS current \
     JOIN LATERAL (SELECT state FROM factory_outbox_records WHERE run_id = current.run_id \
       ORDER BY attempt DESC, CASE state WHEN 'pending' THEN 0 WHEN 'claimed' THEN 1 ELSE 2 END DESC, \
         recorded_at DESC, id DESC LIMIT 1) AS latest ON true WHERE current.run_id = $1",
  )
  .bind(run_id(1).as_uuid())
  .fetch_one(&database.pool)
  .await
  .unwrap();
  assert!(claim_id.is_none());
  assert_eq!(latest_outbox, "pending");

  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn active_build_hold_preserves_the_terminal_factory_run() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer())
    .accept_trigger(fixture.request.clone())
    .await
    .unwrap();
  seed_factory_runs(&database.pool).await;
  link_factory_build_and_hold(&database.pool, &fixture).await;
  let store = PostgresStore::new(database.pool.clone());
  let owner = WorkerOwner::new("factory-retention:hold").unwrap();

  assert!(
    store
      .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(20), time(30), 8).unwrap())
      .await
      .unwrap()
      .is_empty(),
    "an active ordinary Build Result hold must retain its terminal Factory Run"
  );
  sqlx::query(
    "UPDATE build_result_retention_holds SET released_at = to_timestamp(0.021), \
       release_actor_kind = 'system', release_request_identity = 'release' WHERE build_id = $1",
  )
  .bind(fixture.request.build.id.as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  let claims = store
    .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner, time(22), time(32), 8).unwrap())
    .await
    .unwrap();
  assert_eq!(claims.len(), 1);
  assert_eq!(claims[0].run_id, run_id(3));

  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn build_origin_preserves_a_held_run_before_execution_receipt_is_recorded() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer())
    .accept_trigger(fixture.request.clone())
    .await
    .unwrap();
  seed_factory_runs(&database.pool).await;
  // Creation committed, but its response was lost before the owner journaled
  // the execution receipt. The ordinary immutable origin still owns the Build.
  sqlx::query("UPDATE builds SET trigger_occurrence_id = NULL, factory_origin = $2, factory_materialization_digest=decode(repeat('41',32),'hex'), factory_permission_digest=decode(repeat('42',32),'hex') WHERE id = $1")
    .bind(fixture.request.build.id.as_uuid())
    .bind(Json(serde_json::json!({
      "operation_id": "33".repeat(32),
      "run_id": run_id(3),
      "node_attempt_id": uuid(3_000).to_string(),
      "input_digest": "32".repeat(32)
    })))
    .execute(&database.pool).await.unwrap();
  let mut transaction = database.pool.begin().await.unwrap();
  insert_build_hold(&mut transaction, &fixture).await;
  transaction.commit().await.unwrap();
  let claims = PostgresStore::new(database.pool.clone())
    .claim_factory_retention_work(
      ClaimFactoryRetentionWork::new(
        WorkerOwner::new("factory-retention:lost-response").unwrap(),
        time(20),
        time(30),
        8,
      )
      .unwrap(),
    )
    .await
    .unwrap();
  assert!(
    claims.is_empty(),
    "a lost creation response must not sever the Build hold from its owning Run"
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn a_concurrent_build_hold_wins_before_factory_retention_hides_the_run() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer())
    .accept_trigger(fixture.request.clone())
    .await
    .unwrap();
  seed_factory_runs(&database.pool).await;
  link_factory_build(&database.pool, &fixture).await;

  let owner = WorkerOwner::new("factory-retention:hold-race").unwrap();
  let store = PostgresStore::new(database.pool.clone());
  let claims = store
    .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(20), time(30), 8).unwrap())
    .await
    .unwrap();
  assert_eq!(claims.len(), 1);

  let mut hold_transaction = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM builds WHERE id = $1 FOR UPDATE")
    .bind(fixture.request.build.id.as_uuid())
    .execute(&mut *hold_transaction)
    .await
    .unwrap();

  let pool = database.pool.clone();
  let advancing = tokio::spawn(async move {
    PostgresStore::new(pool)
      .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id(3), owner, time(21), 2).unwrap())
      .await
  });
  let mut advancing = Box::pin(advancing);
  assert!(
    tokio::time::timeout(Duration::from_millis(100), &mut advancing)
      .await
      .is_err(),
    "retention must wait for an in-flight Build hold decision"
  );

  insert_build_hold(&mut hold_transaction, &fixture).await;
  hold_transaction.commit().await.unwrap();
  assert!(matches!(
    advancing.await.unwrap().unwrap_err(),
    octacity_server_store::StoreError::Conflict { .. }
  ));
  assert_eq!(run_visibility(&database.pool, run_id(3)).await, (true, 3));

  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn factory_retention_failure_is_exactly_replay_safe() {
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  let store = PostgresStore::new(database.pool.clone());
  let owner = WorkerOwner::new("factory-retention:failure").unwrap();
  let claims = store
    .claim_factory_retention_work(ClaimFactoryRetentionWork::new(owner.clone(), time(20), time(30), 1).unwrap())
    .await
    .unwrap();
  assert_eq!(claims.len(), 1);
  let failure = FailFactoryRetentionWork {
    run_id: claims[0].run_id,
    owner,
    failed_at: time(21),
    error_code: "object-store-unavailable".to_owned(),
    retry_at: Some(time(40)),
  };
  store.fail_factory_retention_work(failure.clone()).await.unwrap();
  store.fail_factory_retention_work(failure.clone()).await.unwrap();
  let mut conflicting = failure;
  conflicting.error_code = "different-classification".to_owned();
  assert!(matches!(
    store.fail_factory_retention_work(conflicting).await.unwrap_err(),
    octacity_server_store::StoreError::Conflict { .. }
  ));

  database.cleanup().await;
}

async fn link_factory_build_and_hold(
  pool: &sqlx::PgPool,
  fixture: &octacity_server_store::testing::StoreContractFixture,
) {
  link_factory_build(pool, fixture).await;
  let mut transaction = pool.begin().await.unwrap();
  insert_build_hold(&mut transaction, fixture).await;
  transaction.commit().await.unwrap();
}

async fn link_factory_build(pool: &sqlx::PgPool, fixture: &octacity_server_store::testing::StoreContractFixture) {
  let node_id = uuid(3_000);
  sqlx::query(
    "INSERT INTO factory_node_attempts \
       (id, run_id, flow_run_id, workflow_cycle_id, node_key, attempt_number, node_kind, input_digest, node_attempt, created_at) \
     VALUES ($1, $2, $2, $2, 'configured.command', 1, 'build_command', \
       decode(repeat('32', 32), 'hex'), '{}', to_timestamp(0))",
  )
  .bind(node_id)
  .bind(run_id(3).as_uuid())
  .execute(pool)
  .await
  .unwrap();
  sqlx::query("INSERT INTO factory_flow_inputs (run_id,id,flow_run_id,cycle_id,generation,schema_reference,document) VALUES ($1,decode(repeat('32',32),'hex'),$1,$1,0,'{}',decode('7b7d','hex'))")
    .bind(run_id(3).as_uuid()).execute(pool).await.unwrap();
  sqlx::query("INSERT INTO factory_flow_build_intents (run_id,node_attempt_id,operation_id,input_digest,document) VALUES ($1,$2,decode(repeat('33',32),'hex'),decode(repeat('32',32),'hex'),decode('7b7d','hex'))")
    .bind(run_id(3).as_uuid()).bind(node_id).execute(pool).await.unwrap();
  sqlx::query("INSERT INTO factory_flow_build_executions (run_id,id,node_attempt_id,operation_id,build_id,attempt_id,document) VALUES ($1,decode(repeat('34',32),'hex'),$2,decode(repeat('33',32),'hex'),$3,$4,decode('7b7d','hex'))")
    .bind(run_id(3).as_uuid()).bind(node_id).bind(fixture.request.build.id.as_uuid()).bind(fixture.request.attempt_id.as_uuid()).execute(pool).await.unwrap();
}

async fn insert_build_hold(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  fixture: &octacity_server_store::testing::StoreContractFixture,
) {
  sqlx::query(
    "INSERT INTO build_result_retention_holds \
       (build_id, version, reason, created_at, actor_kind, request_identity) \
     VALUES ($1, 1, 'Factory investigation', to_timestamp(0.001), 'system', 'hold')",
  )
  .bind(fixture.request.build.id.as_uuid())
  .execute(&mut **transaction)
  .await
  .unwrap();
}

async fn seed_factory_runs(pool: &sqlx::PgPool) {
  seed_factory_runs_in_schema(pool, true).await;
}

async fn seed_factory_runs_in_schema(pool: &sqlx::PgPool, project_current: bool) {
  let mut transaction = pool.begin().await.unwrap();
  transaction
    .execute(
      "INSERT INTO projects (id, parent_id, name, version, created_at, updated_at) \
       VALUES ('00000000-0000-0000-0000-000000000101', NULL, 'factory-retention', 1, now(), now())",
    )
    .await
    .unwrap();
  transaction
    .execute(
      "INSERT INTO repositories (id, project_id, name, created_at) \
       VALUES ('00000000-0000-0000-0000-000000000102', \
               '00000000-0000-0000-0000-000000000101', 'repository', now()); \
       INSERT INTO repository_versions \
         (repository_id, version, vcs_integration_id, repository_locator, selection_policy, published_at) \
       VALUES ('00000000-0000-0000-0000-000000000102', 1, \
               '00000000-0000-0000-0000-000000000103', 'https://example.invalid/repository', '{}', now())",
    )
    .await
    .unwrap();
  transaction
    .execute(
      "INSERT INTO factory_configurations (id, project_id, current_version, created_at, updated_at) \
       VALUES ('00000000-0000-0000-0000-000000000104', \
               '00000000-0000-0000-0000-000000000101', 1, now(), now()); \
       INSERT INTO factory_configuration_versions \
         (factory_configuration_id, version, definition_digest, definition, enabled, published_at) \
       VALUES ('00000000-0000-0000-0000-000000000104', 1, decode(repeat('01', 32), 'hex'), '{}', true, now())",
    )
    .await
    .unwrap();
  transaction
    .execute(
      "INSERT INTO factory_flow_definition_versions \
         (id, version, definition_digest, definition) \
       VALUES ('00000000-0000-0000-0000-000000000104', 1, decode(repeat('01', 32), 'hex'), '{}'); \
       INSERT INTO factory_configuration_flow_definitions \
         (factory_configuration_id, factory_configuration_version, flow_definition_id, \
          flow_definition_version, ordinal, is_root) \
       VALUES ('00000000-0000-0000-0000-000000000104', 1, \
               '00000000-0000-0000-0000-000000000104', 1, 0, true)",
    )
    .await
    .unwrap();

  for (ordinal, state) in [(1_u8, "running"), (2, "waiting"), (3, "completed")] {
    let work_id = uuid(200 + u128::from(ordinal));
    let run_id = uuid(u128::from(ordinal));
    let external_identity = format!("work-{ordinal}");
    sqlx::query(
      "INSERT INTO factory_work_envelopes \
         (id, project_id, factory_configuration_id, factory_configuration_version, source_kind, \
          security_scope_digest, external_identity, repository_id, repository_version, exact_revision, \
          intent_digest, envelope_digest, envelope, admitted_at) \
       VALUES ($1, '00000000-0000-0000-0000-000000000101', \
         '00000000-0000-0000-0000-000000000104', 1, 'test', decode(repeat('02', 32), 'hex'), $2, \
         '00000000-0000-0000-0000-000000000102', 1, 'revision', decode(repeat($3, 32), 'hex'), \
         decode(repeat($4, 32), 'hex'), $5, to_timestamp(0))",
    )
    .bind(work_id)
    .bind(external_identity)
    .bind(format!("{ordinal:02x}"))
    .bind(format!("{:02x}", ordinal + 8))
    .bind(Json(serde_json::json!({
      "fixture": ordinal,
      "subject": {
        "project_id": "00000000-0000-0000-0000-000000000101",
        "repository_id": "00000000-0000-0000-0000-000000000102",
        "base_revision": "revision"
      }
    })))
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_runs \
         (id, project_id, work_envelope_id, factory_configuration_id, factory_configuration_version, \
          state, version, subject_digest, flow_admission_limits, admitted_at, updated_at) \
       VALUES ($1, '00000000-0000-0000-0000-000000000101', $2, \
         '00000000-0000-0000-0000-000000000104', 1, $3, 1, decode(repeat($4, 32), 'hex'), '{}'::jsonb, \
         to_timestamp(0), to_timestamp(0))",
    )
    .bind(run_id)
    .bind(work_id)
    .bind(state)
    .bind(format!("{:02x}", ordinal + 16))
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_flow_runs \
         (id, factory_run_id, flow_definition_id, flow_definition_version, created_at) \
       VALUES ($1, $1, '00000000-0000-0000-0000-000000000104', 1, to_timestamp(0))",
    )
    .bind(run_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_workflow_cycles \
         (id, factory_run_id, flow_run_id, cycle_number, created_at) \
       VALUES ($1, $1, $1, 1, to_timestamp(0))",
    )
    .bind(run_id)
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::query("INSERT INTO factory_retention_work (run_id, available_at) VALUES ($1, to_timestamp(0))")
      .bind(run_id)
      .execute(&mut *transaction)
      .await
      .unwrap();
    for reference in 0_u128..3 {
      sqlx::query(
        "INSERT INTO factory_artifact_references (run_id, artifact_id, role, created_at) \
         VALUES ($1, $2, 'specification', to_timestamp(0))",
      )
      .bind(run_id)
      .bind(uuid(1_000 + u128::from(ordinal) * 10 + reference))
      .execute(&mut *transaction)
      .await
      .unwrap();
    }
  }
  seed_ambiguous_ownership(&mut transaction, project_current).await;
  transaction.commit().await.unwrap();
}

async fn seed_ambiguous_ownership(transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>, project_current: bool) {
  let claim_id = vec![31_u8; 32];
  sqlx::query(
    "INSERT INTO factory_run_claims (id, run_id, owner, fence, claimed_at, expires_at) \
     VALUES ($1, $2, 'restored-owner', decode(repeat('20', 32), 'hex'), to_timestamp(1), to_timestamp(100))",
  )
  .bind(&claim_id)
  .bind(run_id(1).as_uuid())
  .execute(&mut **transaction)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_run_budgets (id, run_id, run_version, usage, recorded_at) \
     VALUES (decode(repeat('21', 32), 'hex'), $1, 1, '{}', to_timestamp(0))",
  )
  .bind(run_id(1).as_uuid())
  .execute(&mut **transaction)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_lifecycle_checkpoints \
       (id, run_id, run_version, lifecycle, cancellation_requested, recorded_at) \
     VALUES (decode(repeat('22', 32), 'hex'), $1, 1, '{}', false, to_timestamp(0))",
  )
  .bind(run_id(1).as_uuid())
  .execute(&mut **transaction)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO factory_run_current \
       (run_id, run_version, claim_id, budget_id, lifecycle_checkpoint_id) \
     VALUES ($1, 1, $2, decode(repeat('21', 32), 'hex'), decode(repeat('22', 32), 'hex'))",
  )
  .bind(run_id(1).as_uuid())
  .bind(&claim_id)
  .execute(&mut **transaction)
  .await
  .unwrap();

  let pending = FactoryOutboxRecord::pending(
    FactoryDigest::from_bytes([41; 32]),
    run_id(1),
    FactoryKey::new("fixture").unwrap(),
    FactoryDigest::from_bytes([42; 32]),
    time(1),
    time(1),
  );
  let claimed = FactoryOutboxRecord::claimed(
    &pending,
    FactoryKey::new("restored-owner").unwrap(),
    FactoryClaim::new(
      FactoryClaimFence::new(FactoryDigest::from_bytes([43; 32])),
      time(2),
      time(100_000),
    )
    .unwrap(),
    0,
    time(2),
  );
  insert_outbox_in_schema(transaction, &pending, project_current).await;
  insert_outbox_in_schema(transaction, &claimed, project_current).await;
  sqlx::query(
    "UPDATE factory_retention_work SET claim_owner = 'restored-retention-owner', \
       claim_expires_at = to_timestamp(100) WHERE run_id = $1",
  )
  .bind(run_id(2).as_uuid())
  .execute(&mut **transaction)
  .await
  .unwrap();
}

async fn insert_outbox(transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>, record: &FactoryOutboxRecord) {
  insert_outbox_in_schema(transaction, record, true).await;
}

async fn insert_outbox_in_schema(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  record: &FactoryOutboxRecord,
  project_current: bool,
) {
  let append = "INSERT INTO factory_outbox_records \
       (id, operation_id, run_id, kind, input_digest, state, attempt, available_at, recorded_at, \
        owner, fence, claimed_at, claim_expires_at) \
     VALUES ($1,$2,$3,$4,$5,$6,$7,to_timestamp($8::double precision / 1000.0), \
       to_timestamp($9::double precision / 1000.0),$10,$11, \
       CASE WHEN $12::BIGINT IS NULL THEN NULL ELSE to_timestamp($12::double precision / 1000.0) END, \
       CASE WHEN $13::BIGINT IS NULL THEN NULL ELSE to_timestamp($13::double precision / 1000.0) END)";
  let query = if project_current {
    support::project_outbox_append(append)
  } else {
    sqlx::AssertSqlSafe(append.to_owned())
  };
  sqlx::query(query)
    .bind(record.id.as_bytes().as_slice())
    .bind(record.operation_id.as_bytes().as_slice())
    .bind(record.subject.run_id().unwrap().as_uuid())
    .bind(record.kind.as_str())
    .bind(record.input_digest.as_bytes().as_slice())
    .bind(match record.state {
      octacity_server_store::FactoryOutboxState::Pending => "pending",
      octacity_server_store::FactoryOutboxState::Claimed => "claimed",
      octacity_server_store::FactoryOutboxState::Delivered => "delivered",
      octacity_server_store::FactoryOutboxState::Failed => "failed",
    })
    .bind(i32::from(record.attempt))
    .bind(record.available_at.unix_millis())
    .bind(record.recorded_at.unix_millis())
    .bind(record.owner.as_ref().map(FactoryKey::as_str))
    .bind(record.claim.map(|value| value.fence().digest().as_bytes().to_vec()))
    .bind(record.claim.map(|value| value.claimed_at().unix_millis()))
    .bind(record.claim.map(|value| value.expires_at().unix_millis()))
    .execute(&mut **transaction)
    .await
    .unwrap();
}

async fn run_visibility(pool: &sqlx::PgPool, run_id: FactoryRunId) -> (bool, i64) {
  sqlx::query_as(
    "SELECT run.visible, (SELECT COUNT(*) FROM factory_artifact_references AS reference \
       WHERE reference.run_id = run.id AND reference.released_at IS NULL) \
     FROM factory_runs AS run WHERE run.id = $1",
  )
  .bind(run_id.as_uuid())
  .fetch_one(pool)
  .await
  .unwrap()
}

fn run_id(value: u128) -> FactoryRunId {
  FactoryRunId::from_uuid(uuid(value)).unwrap()
}

fn uuid(value: u128) -> uuid::Uuid {
  uuid::Uuid::from_u128(value)
}

fn time(value: i64) -> Timestamp {
  Timestamp::from_unix_millis(value).unwrap()
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn restored_factory_claims_and_requeued_work_have_one_immutable_audit_each() {
  use octacity_server_store::{
    FactoryRunDiagnosticKind, FactoryRunDiagnosticRecord, FactoryRunStore as _, ListFactoryRunDiagnostics,
  };
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  let store = PostgresStore::new(database.pool.clone());
  let recovery = store.recover_restored_factory_state(time(40), 1).await.unwrap();
  let query = ListFactoryRunDiagnostics::new(run_id(1), FactoryRunDiagnosticKind::Audit, None, 100).unwrap();
  let retention_query = ListFactoryRunDiagnostics::new(run_id(2), FactoryRunDiagnosticKind::Audit, None, 100).unwrap();
  let mut facts = store.list_factory_run_diagnostics(query.clone()).await.unwrap();
  facts.items.extend(
    store
      .list_factory_run_diagnostics(retention_query.clone())
      .await
      .unwrap()
      .items,
  );
  let replay = store.recover_restored_factory_state(time(41), 1).await.unwrap();
  let mut replayed_facts = store.list_factory_run_diagnostics(query).await.unwrap();
  replayed_facts
    .items
    .extend(store.list_factory_run_diagnostics(retention_query).await.unwrap().items);
  database.cleanup().await;
  assert_eq!(
    (
      recovery.expired_claims,
      recovery.requeued_outbox,
      recovery.expired_retention_claims
    ),
    (1, 1, 1)
  );
  let operations = facts
    .items
    .iter()
    .filter_map(|record| match record {
      FactoryRunDiagnosticRecord::Audit(fact) => Some(fact.operation.as_str()),
      _ => None,
    })
    .collect::<std::collections::BTreeSet<_>>();
  assert_eq!(
    operations,
    std::collections::BTreeSet::from([
      "factory.restore.claim_invalidated",
      "factory.restore.outbox_requeued",
      "factory.restore.retention_claim_invalidated"
    ])
  );
  assert_eq!(facts.items.len(), 3);
  assert_eq!(
    (
      replay.expired_claims,
      replay.requeued_outbox,
      replay.expired_retention_claims
    ),
    (0, 0, 0)
  );
  assert_eq!(
    replayed_facts, facts,
    "restart recovery does not recreate accepted mutation facts"
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn rejected_restore_audit_rolls_back_claim_invalidation_and_outbox_retry() {
  use octacity_server_store::{FactoryRunDiagnosticKind, FactoryRunStore as _, ListFactoryRunDiagnostics};
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  let store = PostgresStore::new(database.pool.clone());
  sqlx::query("ALTER TABLE factory_audit_links ADD CONSTRAINT reject_test_restore_audit CHECK (operation <> 'factory.restore.outbox_requeued')")
    .execute(&database.pool).await.unwrap();
  let result = store.recover_restored_factory_state(time(40), 1).await;
  let audits = store
    .list_factory_run_diagnostics(
      ListFactoryRunDiagnostics::new(run_id(1), FactoryRunDiagnosticKind::Audit, None, 100).unwrap(),
    )
    .await
    .unwrap();
  sqlx::query("ALTER TABLE factory_audit_links DROP CONSTRAINT reject_test_restore_audit")
    .execute(&database.pool)
    .await
    .unwrap();
  let recovered = store.recover_restored_factory_state(time(41), 1).await.unwrap();
  database.cleanup().await;
  assert!(result.is_err());
  assert!(
    audits.items.is_empty(),
    "a failed restored mutation leaves no Factory audit link"
  );
  assert_eq!(
    (
      recovered.expired_claims,
      recovered.requeued_outbox,
      recovered.expired_retention_claims
    ),
    (1, 1, 1),
    "all original authority and work remain available after the rejected transaction"
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_retention_removes_derived_action_bodies_and_checkpoint_in_bounded_passes() {
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  sqlx::query("INSERT INTO factory_action_projections(run_id,source_version,observed_at_millis) VALUES($1,1,1)")
    .bind(run_id(3).as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  // Opaque retained cache data must be purged even if its old schema is no longer readable.
  sqlx::query("INSERT INTO factory_action_items(run_id,node_attempt_id,description) VALUES($1,$2,$3)")
    .bind(run_id(3).as_uuid())
    .bind(uuid(500))
    .bind(Json(serde_json::json!({"retained":"legacy action shape"})))
    .execute(&database.pool)
    .await
    .unwrap();
  let attempt = octacity_server_factory::NodeAttemptId::from_uuid(uuid(500)).unwrap();
  sqlx::query(
    "INSERT INTO factory_node_attempts \
     (id,run_id,flow_run_id,workflow_cycle_id,node_key,attempt_number,node_kind,input_digest,node_attempt,created_at) \
     VALUES($1,$2,$2,$2,'publish',1,'trusted_action',decode(repeat('32',32),'hex'),'{}',to_timestamp(0))",
  )
  .bind(attempt.as_uuid())
  .bind(run_id(3).as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query("INSERT INTO factory_publication_write_reservations (attempt_id,fence,reservation_id) VALUES ($1,$2,$3)")
    .bind(attempt.as_uuid())
    .bind(vec![3_u8; 32])
    .bind(vec![4_u8; 32])
    .execute(&database.pool)
    .await
    .unwrap();
  let store = PostgresStore::new(database.pool.clone());
  let observation_deadline = (database.future_times().await)(0);
  assert!(
    store
      .factory_publication_write_reserved(run_id(3), attempt, observation_deadline)
      .await
      .unwrap()
  );
  let owner = WorkerOwner::new("action-retention").unwrap();
  let operation = FactoryDigest::from_bytes([61; 32]);
  let checkpoint = FactoryReviewPublicationCheckpoint {
    review: octacity_server_factory::FactorySafeText::new("23").unwrap(),
    retry_at: None,
  };
  store
    .save_factory_review_publication_checkpoint(run_id(3), operation, &checkpoint)
    .await
    .unwrap();
  let mut complete = false;
  for now in 20..100 {
    let claims = store
      .claim_factory_retention_work(
        ClaimFactoryRetentionWork::new(owner.clone(), time(now), time(now + 10), 1).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(claims.len(), 1);
    let pass = store
      .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id(3), owner.clone(), time(now), 1).unwrap())
      .await
      .unwrap();
    assert!(pass.deleted_records <= 1);
    if pass.completed {
      complete = true;
      break;
    }
  }
  assert!(complete);
  assert!(
    !store
      .factory_publication_write_reserved(run_id(3), attempt, observation_deadline)
      .await
      .unwrap()
  );
  assert_eq!(
    store
      .factory_review_publication_checkpoint(run_id(3), operation)
      .await
      .unwrap(),
    None
  );
  assert!(matches!(
    store
      .save_factory_review_publication_checkpoint(run_id(3), operation, &checkpoint)
      .await,
    Err(StoreError::NotFound { .. } | StoreError::Conflict { .. }),
  ));
  let retained: i64 = sqlx::query_scalar("SELECT (SELECT count(*) FROM factory_action_items WHERE run_id=$1)+(SELECT count(*) FROM factory_action_projections WHERE run_id=$1)").bind(run_id(3).as_uuid()).fetch_one(&database.pool).await.unwrap();
  assert_eq!(
    retained, 0,
    "completed cleanup cannot leave derived response shapes behind"
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn completed_retention_removes_profile_selection_before_its_frozen_input() {
  let database = TestDatabase::migrated().await;
  seed_factory_runs(&database.pool).await;
  sqlx::query("INSERT INTO factory_flow_inputs (run_id,id,flow_run_id,cycle_id,generation,schema_reference,document) VALUES ($1,decode(repeat('32',32),'hex'),$1,$1,0,'{}',decode('7b7d','hex'))")
    .bind(run_id(3).as_uuid()).execute(&database.pool).await.unwrap();
  sqlx::query("INSERT INTO factory_flow_profile_selections (run_id,id,input_digest,document) VALUES ($1,decode(repeat('33',32),'hex'),decode(repeat('32',32),'hex'),decode('7b7d','hex'))")
    .bind(run_id(3).as_uuid()).execute(&database.pool).await.unwrap();
  let store = PostgresStore::new(database.pool.clone());
  let owner = WorkerOwner::new("profile-selection-retention").unwrap();
  let mut completed = false;
  for now in 20..100 {
    let claims = store
      .claim_factory_retention_work(
        ClaimFactoryRetentionWork::new(owner.clone(), time(now), time(now + 10), 1).unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(claims.len(), 1);
    let pass = store
      .advance_factory_retention_work(AdvanceFactoryRetentionWork::new(run_id(3), owner.clone(), time(now), 1).unwrap())
      .await
      .unwrap();
    assert!(
      pass.deleted_records <= 1,
      "selection metadata obeys the common cleanup page bound"
    );
    if pass.completed {
      completed = true;
      break;
    }
  }
  assert!(
    completed,
    "a pending selection cannot pin metadata after ordinary Run expiry"
  );
  database.cleanup().await;
}
