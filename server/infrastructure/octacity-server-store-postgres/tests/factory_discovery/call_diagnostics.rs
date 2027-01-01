use octacity_server_store::MAX_FACTORY_RUN_DIAGNOSTIC_PAGE_SIZE;
use serde_json::{Value, json};
use sqlx::types::Json;

use super::support::TestDatabase;

const CALL_PAGE: &str = include_str!("../../src/factory/execution/factory_run/call_diagnostics.sql");

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn full_call_page_returns_only_lossless_metadata_for_large_intents() {
  let database = TestDatabase::migrated().await;
  let mut transaction = database.pool.begin().await.unwrap();
  sqlx::raw_sql(
    "CREATE TEMP TABLE factory_node_attempts (LIKE public.factory_node_attempts INCLUDING INDEXES);
     CREATE TEMP TABLE factory_flow_build_intents (LIKE public.factory_flow_build_intents INCLUDING INDEXES);",
  )
  .execute(&mut *transaction)
  .await
  .unwrap();

  let metadata = json!({
    "profile": {"label": "nul:\0 marker:\u{1}n escaped:\\u0000"},
    "context": {"label": "marker:\u{1}e escaped:\\u0001e"},
    "permissions": {"label": "controls:\u{1}\0"},
    "selected_profile": {"label": "profile:\0"},
  });
  let intent = json!({
    "profile": metadata["profile"],
    "permissions": metadata["permissions"],
    "input": {"context": metadata["context"], "payload": "x".repeat(256 * 1024) + "\0"},
    "selection": {"profile": metadata["selected_profile"]},
  });
  let run = uuid::Uuid::new_v4();
  let page_rows = i32::from(MAX_FACTORY_RUN_DIAGNOSTIC_PAGE_SIZE) + 1;
  sqlx::query(
    "WITH seeded AS (
       INSERT INTO factory_node_attempts
         (id,run_id,flow_run_id,workflow_cycle_id,node_key,attempt_number,node_kind,input_digest,node_attempt,created_at)
       SELECT gen_random_uuid(),$1,$2,$3,'work',n,'build_command',sha256(int4send(n)),
              '{\"execution\":{\"kind\":\"external\"}}',clock_timestamp()
       FROM generate_series(1,$4) n
       RETURNING id, input_digest
     )
     INSERT INTO factory_flow_build_intents (run_id,node_attempt_id,operation_id,input_digest,document)
     SELECT $1,id,input_digest,input_digest,$5 FROM seeded",
  )
  .bind(run)
  .bind(uuid::Uuid::new_v4())
  .bind(uuid::Uuid::new_v4())
  .bind(page_rows + 1)
  .bind(serde_json::to_vec(&intent).unwrap())
  .execute(&mut *transaction)
  .await
  .unwrap();

  let Json(plan) = sqlx::query_scalar::<_, Json<Value>>(sqlx::AssertSqlSafe(format!(
    "EXPLAIN (ANALYZE, SERIALIZE BINARY, FORMAT JSON, TIMING OFF) {CALL_PAGE}"
  )))
  .bind(run)
  .bind(None::<uuid::Uuid>)
  .bind(i64::from(page_rows))
  .fetch_one(&mut *transaction)
  .await
  .unwrap();
  assert_eq!(plan[0]["Plan"]["Actual Rows"].as_f64(), Some(f64::from(page_rows)));
  let kibibytes = plan[0]["Serialization"]["Output Volume"].as_u64().unwrap();
  // The fixture's Node Attempt and metadata fit within one KiB per result row,
  // including binary framing. A Flow payload is hundreds of KiB on its own.
  assert!(
    kibibytes <= u64::try_from(page_rows).unwrap(),
    "the page serialized {kibibytes} KiB"
  );

  let (_, _, projected): (Json<Value>, Vec<u8>, String) = sqlx::query_as(CALL_PAGE)
    .bind(run)
    .bind(None::<uuid::Uuid>)
    .bind(1_i64)
    .fetch_one(&mut *transaction)
    .await
    .unwrap();
  assert_eq!(serde_json::from_str::<Value>(&projected).unwrap(), metadata);
  transaction.rollback().await.unwrap();
  database.cleanup().await;
}
