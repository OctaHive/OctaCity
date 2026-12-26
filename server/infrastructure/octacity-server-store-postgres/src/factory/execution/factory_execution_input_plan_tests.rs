use super::{
  COMPILER_CLEANUP_PAGE, DEPENDENCY_CACHE_HISTORY, DEPENDENCY_CACHE_UPDATES, EXPIRED_INPUTS,
  dependency_fetch::EXPIRED_DEPENDENCY_FETCH_LEASE_PAGE,
};
use serde_json::Value;
use sqlx::{Connection as _, PgConnection};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn dependency_cache_deep_page_seeks_to_the_cursor_with_a_generic_plan() {
  let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
  let mut db = PgConnection::connect(&url).await.unwrap();
  // The actual migration creates a sequence. Roll back the fixture schema
  // together with its temporary tables when this test finishes.
  let mut tx = db.begin().await.unwrap();
  sqlx::raw_sql(
    "CREATE TEMP TABLE factory_runs (id integer PRIMARY KEY, project_id uuid NOT NULL, visible boolean NOT NULL);
     CREATE TEMP TABLE factory_execution_input_manifests (
       operation_id bytea PRIMARY KEY, run_id integer, published_at_millis bigint
     );
     CREATE TEMP TABLE factory_execution_inputs (operation_id bytea, media_type text, deleted_at_millis bigint);",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  sqlx::raw_sql(include_str!("../../../migrations/0158_factory_dependency_cache.sql"))
    .execute(&mut *tx)
    .await
    .unwrap();
  sqlx::raw_sql(
    "INSERT INTO factory_runs VALUES (1, '00000000-0000-0000-0000-000000000001', true);
     INSERT INTO factory_execution_input_manifests
       SELECT int8send(n),1,(n-1)/1000,decode(repeat('ff',32),'hex') FROM generate_series(1,12000) n;
     INSERT INTO factory_execution_inputs SELECT operation_id,'receipt',NULL FROM factory_execution_input_manifests;",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  sqlx::raw_sql(include_str!(
    "../../../migrations/0162_factory_dependency_cache_revision.sql"
  ))
  .execute(&mut *tx)
  .await
  .unwrap();
  sqlx::raw_sql(
    "ANALYZE factory_runs;
     ANALYZE factory_execution_input_manifests;
     ANALYZE factory_execution_inputs;
     SET plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "PREPARE dependency_cache_history(bytea,uuid,text,bigint,bigint) AS {DEPENDENCY_CACHE_HISTORY};
     PREPARE dependency_cache_updates(bytea,uuid,text,bigint,bigint) AS {DEPENDENCY_CACHE_UPDATES};"
  )))
  .execute(&mut *tx)
  .await
  .unwrap();
  const PAGE: &str =
    "EXECUTE dependency_cache_history(decode(repeat('ff',32),'hex'), '00000000-0000-0000-0000-000000000001',
      'receipt',4,4)";
  let plan: sqlx::types::Json<Value> =
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE, FORMAT JSON) {PAGE}")))
      .fetch_one(&mut *tx)
      .await
      .unwrap();
  let plan = &plan.0[0]["Plan"];
  assert_eq!(plan["Actual Rows"].as_f64(), Some(4.0));
  let examined = rows_examined(plan, "factory_execution_input_manifests");
  assert!(
    examined <= 12,
    "deep page examined {examined} manifests for four results"
  );
  let rows: Vec<(Vec<u8>, i64)> = sqlx::query_as(PAGE).fetch_all(&mut *tx).await.unwrap();
  let operations = rows
    .into_iter()
    .map(|(operation, _)| i64::from_be_bytes(operation.try_into().unwrap()))
    .collect::<Vec<_>>();
  assert_eq!(operations, [4, 3, 2, 1]);

  const POLL: &str =
    "EXECUTE dependency_cache_updates(decode(repeat('ff',32),'hex'), '00000000-0000-0000-0000-000000000001',
      'receipt',12000,4)";
  let waiting: sqlx::types::Json<Value> =
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE, FORMAT JSON) {POLL}")))
      .fetch_one(&mut *tx)
      .await
      .unwrap();
  let plan = &waiting.0[0]["Plan"];
  assert_eq!(plan["Actual Rows"].as_f64(), Some(0.0));
  let examined = rows_examined(plan, "factory_execution_input_manifests");
  assert!(
    examined <= 4,
    "a wait poll examined {examined} already checked publications"
  );

  // A replica's reported time can be older even though its publication is new.
  sqlx::raw_sql(
    "INSERT INTO factory_execution_input_manifests
       VALUES (int8send(12001),1,-1,decode(repeat('ff',32),'hex'),nextval('factory_dependency_cache_revision_seq'));
     INSERT INTO factory_execution_inputs VALUES (int8send(12001),'receipt',NULL);",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  let updates: Vec<(Vec<u8>, i64)> = sqlx::query_as(POLL).fetch_all(&mut *tx).await.unwrap();
  assert_eq!(updates, [(12001_i64.to_be_bytes().to_vec(), 12001)]);
  tx.rollback().await.unwrap();
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn cleanup_reads_the_ready_queue_instead_of_retained_history() {
  let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
  let mut db = PgConnection::connect(&url).await.unwrap();
  sqlx::raw_sql(
    "CREATE TEMP TABLE factory_runs (id integer PRIMARY KEY, visible boolean NOT NULL);
     CREATE TEMP TABLE factory_execution_input_manifests (
       operation_id bytea PRIMARY KEY, run_id integer, expires_at_millis bigint,
       published_at_millis bigint, cleanup_due_at_millis bigint, cleanup_started boolean
     );
     CREATE TEMP TABLE factory_execution_inputs (
       artifact_id integer PRIMARY KEY, operation_id bytea, upload_id integer, size_bytes bigint,
       content_digest bytea, media_type text, deleted_at_millis bigint, cleanup_retry_at_millis bigint
     );
     CREATE INDEX ON factory_execution_input_manifests (expires_at_millis, operation_id);
     CREATE INDEX ON factory_execution_input_manifests (cleanup_due_at_millis, operation_id)
       WHERE cleanup_due_at_millis IS NOT NULL;
     CREATE INDEX ON factory_execution_inputs (operation_id, media_type);
     CREATE INDEX ON factory_execution_inputs (operation_id, artifact_id) WHERE deleted_at_millis IS NULL;
     INSERT INTO factory_runs SELECT id, id <= 5000 FROM generate_series(1,5500) id;
     INSERT INTO factory_execution_input_manifests
       SELECT int8send(id),id,id,1,CASE WHEN NOT visible THEN id END,false FROM factory_runs;
     INSERT INTO factory_execution_inputs
       SELECT id,int8send(id),id,1,'', 'application/vnd.octacity.environment-inputs.v1+json',NULL FROM factory_runs;
     ANALYZE factory_runs;
     ANALYZE factory_execution_input_manifests;
     ANALYZE factory_execution_inputs;
     SET plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "PREPARE compiler_page(bigint,bigint,bigint,bytea) AS {COMPILER_CLEANUP_PAGE};
     PREPARE compiler_inputs(bigint,bytea[],bigint) AS {EXPIRED_INPUTS};"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  const PAGE: &str = "EXECUTE compiler_page(6000,6,5490,int8send(5490))";
  let plan: sqlx::types::Json<Value> =
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE, FORMAT JSON) {PAGE}")))
      .fetch_one(&mut db)
      .await
      .unwrap();
  let plan = &plan.0[0]["Plan"];
  assert_eq!(plan["Actual Rows"].as_f64(), Some(6.0));
  let examined = rows_examined(plan, "factory_execution_input_manifests");
  assert!(examined <= 6, "page examined {examined} manifests for six results");
  const INPUTS: &str = "EXECUTE compiler_inputs(6000,ARRAY[int8send(5491),int8send(5492),int8send(5493)],2)";
  let plan: sqlx::types::Json<Value> =
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE, FORMAT JSON) {INPUTS}")))
      .fetch_one(&mut db)
      .await
      .unwrap();
  let plan = &plan.0[0]["Plan"];
  assert_eq!(plan["Actual Rows"].as_f64(), Some(2.0));
  let examined = rows_examined(plan, "factory_execution_input_manifests");
  assert!(
    examined <= 3,
    "input selection examined {examined} manifests from three page keys"
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn lease_cleanup_skips_active_leases_with_a_generic_plan() {
  let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
  let mut db = PgConnection::connect(&url).await.unwrap();
  sqlx::raw_sql(
    "CREATE TEMP TABLE factory_dependency_fetch_leases (
       project_id uuid, cache_key bytea, owner uuid, expires_at timestamptz NOT NULL,
       PRIMARY KEY (project_id, cache_key)
     );
     CREATE INDEX factory_dependency_fetch_expiry
       ON factory_dependency_fetch_leases (expires_at, project_id, cache_key);
     INSERT INTO factory_dependency_fetch_leases
       SELECT '00000000-0000-0000-0000-000000000001', int8send(n),
         '00000000-0000-0000-0000-000000000002', statement_timestamp() + INTERVAL '1 day'
       FROM generate_series(1,12000) n;
     ANALYZE factory_dependency_fetch_leases;
     SET plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "PREPARE expire_fetch_leases(bigint,timestamptz,timestamptz,uuid,bytea) AS {EXPIRED_DEPENDENCY_FETCH_LEASE_PAGE}"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  let plan: sqlx::types::Json<Value> = sqlx::query_scalar(
    "EXPLAIN (ANALYZE,FORMAT JSON) EXECUTE expire_fetch_leases(50,NULL,NULL,'00000000-0000-0000-0000-000000000000','')",
  )
  .fetch_one(&mut db)
  .await
  .unwrap();
  let examined = rows_examined(&plan.0[0]["Plan"], "factory_dependency_fetch_leases");
  assert!(examined <= 2, "cleanup examined {examined} rows with no expired leases");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn lease_cleanup_bounds_the_index_scan_when_earlier_leases_are_locked() {
  let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
  let mut db = PgConnection::connect(&url).await.unwrap();
  let mut locker = PgConnection::connect(&url).await.unwrap();
  let schema = format!("lease_plan_{}", uuid::Uuid::new_v4().simple());
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "CREATE SCHEMA {schema}; SET search_path={schema};"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!("SET search_path={schema};")))
    .execute(&mut locker)
    .await
    .unwrap();
  sqlx::raw_sql(
    "CREATE TABLE factory_dependency_fetch_leases (
       project_id uuid, cache_key bytea, owner uuid, expires_at timestamptz NOT NULL,
       PRIMARY KEY (project_id, cache_key)
     );
     CREATE INDEX ON factory_dependency_fetch_leases (expires_at, project_id, cache_key);
     INSERT INTO factory_dependency_fetch_leases
       SELECT '00000000-0000-0000-0000-000000000001', int8send(n),
         '00000000-0000-0000-0000-000000000002',
         TIMESTAMPTZ '2000-01-01Z' + n * INTERVAL '1 microsecond'
       FROM generate_series(1,257) n;
     ANALYZE factory_dependency_fetch_leases;
     SET plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut db)
  .await
  .unwrap();
  let mut blocker = locker.begin().await.unwrap();
  sqlx::query("SELECT FROM factory_dependency_fetch_leases WHERE cache_key < int8send(257) FOR UPDATE")
    .execute(&mut *blocker)
    .await
    .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "PREPARE expire_locked_leases(bigint,timestamptz,timestamptz,uuid,bytea) AS {EXPIRED_DEPENDENCY_FETCH_LEASE_PAGE}"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  let plan = tokio::time::timeout(
    std::time::Duration::from_secs(2),
    sqlx::query_scalar::<_, sqlx::types::Json<Value>>(
      "EXPLAIN (ANALYZE,FORMAT JSON) EXECUTE expire_locked_leases(1,NULL,NULL,'00000000-0000-0000-0000-000000000000','')",
    )
    .fetch_one(&mut db),
  )
  .await;
  blocker.rollback().await.unwrap();
  let plan = plan.expect("lease cleanup must not wait on locked owners").unwrap();
  let examined = rows_examined(&plan.0[0]["Plan"], "factory_dependency_fetch_leases");
  assert!(
    examined <= 2,
    "one cleanup slot examined {examined} rows behind the busy head"
  );

  let mut tx = db.begin().await.unwrap();
  sqlx::raw_sql(include_str!(
    "../../../migrations/0166_factory_dependency_lease_batch.sql"
  ))
  .execute(&mut *tx)
  .await
  .unwrap();
  let delete: String = sqlx::query_scalar(
    "SELECT prosrc FROM pg_proc WHERE oid='factory_delete_expired_dependency_fetch_lease(text)'::regprocedure",
  )
  .fetch_one(&mut *tx)
  .await
  .unwrap();
  let tid: String = sqlx::query_scalar(
    "SELECT ctid::text FROM factory_dependency_fetch_leases WHERE cache_key=int8send(257) FOR UPDATE",
  )
  .fetch_one(&mut *tx)
  .await
  .unwrap();
  let plan: sqlx::types::Json<Value> =
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE,FORMAT JSON) {delete}")))
      .bind(tid)
      .fetch_one(&mut *tx)
      .await
      .unwrap();
  tx.rollback().await.unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!("DROP SCHEMA {schema} CASCADE")))
    .execute(&mut db)
    .await
    .unwrap();
  let examined = rows_examined(&plan.0[0]["Plan"], "factory_dependency_fetch_leases");
  assert_eq!(examined, 1, "deleting a locked lease must visit only its tuple");
}

fn rows_examined(plan: &Value, relation: &str) -> u64 {
  let mut rows = 0;
  if plan["Relation Name"] == relation {
    let count = |field: &str| plan[field].as_f64().unwrap_or(0.0);
    rows = ((count("Actual Rows") + count("Rows Removed by Filter")) * count("Actual Loops")).ceil() as u64;
  }
  if let Some(children) = plan["Plans"].as_array() {
    rows += children.iter().map(|plan| rows_examined(plan, relation)).sum::<u64>();
  }
  rows
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn project_text_cleanup_seeks_to_the_admitted_run_with_a_generic_plan() {
  use crate::projects::project_text_retention::{LOCK_PROJECT_TEXT_BUILDS, PROJECT_TEXT_BUILDS_SAFE_TO_CLEAN};

  let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
  let mut db = PgConnection::connect(&url).await.unwrap();
  sqlx::raw_sql(
    "CREATE TEMP TABLE builds (id uuid PRIMARY KEY, factory_origin jsonb);
     CREATE TEMP TABLE factory_flow_build_executions (run_id uuid, build_id uuid);
     CREATE INDEX ON factory_flow_build_executions (run_id);
     CREATE TEMP TABLE build_result_retention_holds (
       build_id uuid, version integer, released_at timestamptz, expired_at timestamptz, expires_at timestamptz,
       PRIMARY KEY (build_id,version)
     );",
  )
  .execute(&mut db)
  .await
  .unwrap();
  let factory_links = include_str!("../../../migrations/0051_factory_flow_data.sql");
  let (_, definitions) = factory_links
    .split_once("CREATE UNIQUE INDEX builds_factory_operation_idx")
    .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "CREATE UNIQUE INDEX builds_factory_operation_idx{definitions}"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(
    "INSERT INTO builds
       SELECT md5(n::text)::uuid, CASE WHEN n > 40000 THEN NULL ELSE
         jsonb_build_object('run_id',md5((n+50000)::text)::uuid,'operation_id',md5(n::text)) END
       FROM generate_series(1,50000) n;
     ANALYZE builds;
     SET plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(include_str!("../../../migrations/0165_factory_build_origin_run.sql"))
    .execute(&mut db)
    .await
    .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "PREPARE lock_linked_builds(uuid) AS {LOCK_PROJECT_TEXT_BUILDS};
     PREPARE verify_linked_builds(uuid,bigint,uuid[]) AS {PROJECT_TEXT_BUILDS_SAFE_TO_CLEAN};"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  const LOCK: &str = "EXECUTE lock_linked_builds(md5('50001')::uuid)";
  const VERIFY: &str = "EXECUTE verify_linked_builds(md5('50001')::uuid,0,ARRAY[md5('1')::uuid])";
  for statement in [LOCK, VERIFY] {
    let plan: sqlx::types::Json<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
      "EXPLAIN (ANALYZE,FORMAT JSON) {statement}"
    )))
    .fetch_one(&mut db)
    .await
    .unwrap();
    let examined = rows_examined(&plan.0[0]["Plan"], "builds");
    assert!(
      examined <= 8,
      "{statement} examined {examined} rows to find one linked Build"
    );
  }
  let ids: Vec<uuid::Uuid> = sqlx::query_scalar(LOCK).fetch_all(&mut db).await.unwrap();
  assert_eq!(
    ids,
    ["c4ca4238-a0b9-2382-0dcc-509a6f75849b".parse::<uuid::Uuid>().unwrap()]
  );
  assert!(sqlx::query_scalar::<_, bool>(VERIFY).fetch_one(&mut db).await.unwrap());
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn skill_cleanup_seeks_to_due_inputs_with_a_generic_plan() {
  use crate::projects::project_skill_import::{EXPIRED_PROJECT_SKILLS, SKILL_CLEANUP_PAGE};

  let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
  let mut db = PgConnection::connect(&url).await.unwrap();
  sqlx::raw_sql(
    "CREATE TEMP TABLE project_skill_imports (
       id integer PRIMARY KEY, published_at_millis bigint, staging_until_millis bigint NOT NULL, document jsonb
     );
     CREATE TEMP TABLE project_skill_input_objects (
       artifact_id uuid PRIMARY KEY, import_id integer NOT NULL, recheck_at_millis bigint,
       upload_id uuid, size_bytes bigint, content_digest bytea
     );
     CREATE INDEX project_skill_import_staging_cleanup
       ON project_skill_imports(staging_until_millis,id) WHERE published_at_millis IS NULL;
     CREATE INDEX project_skill_input_import ON project_skill_input_objects(import_id);
     INSERT INTO project_skill_imports SELECT n,NULL,n,'{}' FROM generate_series(1,20000) n;
     INSERT INTO project_skill_input_objects (artifact_id,import_id,recheck_at_millis)
       SELECT md5(n::text)::uuid,n,CASE WHEN n=1 THEN NULL WHEN n=2 OR n>16 THEN 30000 ELSE n END
       FROM generate_series(1,20000) n;",
  )
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(include_str!("../../../migrations/0164_project_skill_cleanup_due.sql"))
    .execute(&mut db)
    .await
    .unwrap();
  sqlx::raw_sql(
    "ANALYZE project_skill_imports; ANALYZE project_skill_input_objects; SET plan_cache_mode=force_generic_plan;",
  )
  .execute(&mut db)
  .await
  .unwrap();
  sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
    "PREPARE skill_page(bigint,bigint,bigint,uuid) AS {SKILL_CLEANUP_PAGE};
     PREPARE skill_claim(bigint,uuid[],bigint) AS {EXPIRED_PROJECT_SKILLS};"
  )))
  .execute(&mut db)
  .await
  .unwrap();
  let plan: sqlx::types::Json<Value> = sqlx::query_scalar(
    "EXPLAIN (ANALYZE,FORMAT JSON) EXECUTE skill_page(21000,4,0,'00000000-0000-0000-0000-000000000000')",
  )
  .fetch_one(&mut db)
  .await
  .unwrap();
  let plan = &plan.0[0]["Plan"];
  assert_eq!(plan["Actual Rows"].as_f64(), Some(4.0));
  let examined = rows_examined(plan, "project_skill_input_objects");
  assert!(
    examined <= 4,
    "skill cleanup examined {examined} objects to return four"
  );
  let due: Vec<i32> = sqlx::query_scalar(
    "EXECUTE skill_claim(21000,ARRAY[md5('1')::uuid,md5('3')::uuid,md5('4')::uuid,md5('5')::uuid],4)",
  )
  .fetch_all(&mut db)
  .await
  .unwrap();
  assert_eq!(due, [1, 3, 4, 5]);
  sqlx::query(
    "UPDATE project_skill_input_objects SET import_id=1 WHERE artifact_id=ANY(ARRAY[md5('3')::uuid,md5('4')::uuid,md5('5')::uuid])",
  )
  .execute(&mut db)
  .await
  .unwrap();
  let plan: sqlx::types::Json<Value> = sqlx::query_scalar(
    "EXPLAIN (ANALYZE,FORMAT JSON) EXECUTE skill_claim(21000,ARRAY[md5('1')::uuid,md5('3')::uuid,md5('4')::uuid,md5('5')::uuid],4)",
  )
  .fetch_one(&mut db)
  .await
  .unwrap();
  assert_eq!(
    rows_examined(&plan.0[0]["Plan"], "project_skill_imports"),
    1,
    "four files of one import must share a single parent lookup"
  );
}
