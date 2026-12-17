use octacity_server_factory::{FactoryClaim, FactoryClaimFence, FactoryDigest, FactoryKey, NodeAttempt};
use octacity_server_store::{
  AuditActorKind, ClaimFactoryOutbox, ClaimedFactoryOutbox, FactoryAuditFact, FactoryOutboxRecord,
  FactoryOutboxSettlement, FactoryOutboxState, SettleFactoryOutbox, StoreError, StoreInputError, StoreOperation,
};
use sqlx::{PgPool, Postgres, QueryBuilder, Transaction};

use super::{OutboxRow, conflict, decode_outbox, insert_audit, insert_outbox, invalid};
use crate::database::unavailable;

pub(crate) async fn outbox_attempt(
  pool: &PgPool,
  record: &FactoryOutboxRecord,
) -> Result<Option<NodeAttempt>, StoreError> {
  let Some(run) = record.subject.run_id() else {
    return Ok(None);
  };
  sqlx::query_scalar::<_, sqlx::types::Json<NodeAttempt>>(
    "SELECT attempt.node_attempt FROM factory_flow_records AS record \
     JOIN factory_node_attempt_completions AS completion ON completion.node_attempt_id = record.node_attempt_id \
       AND completion.run_id = record.run_id AND completion.output_digest = record.id \
     JOIN factory_node_attempts AS attempt ON attempt.id = record.node_attempt_id AND attempt.run_id = record.run_id \
     WHERE record.run_id = $1 AND record.id = $2",
  )
  .bind(run.as_uuid())
  .bind(record.input_digest.as_bytes().to_vec())
  .fetch_optional(pool)
  .await
  .map(|value| value.map(|row| row.0))
  .map_err(unavailable)
}

pub(crate) async fn claim_outbox(
  pool: &PgPool,
  request: ClaimFactoryOutbox,
) -> Result<Vec<ClaimedFactoryOutbox>, StoreError> {
  // A restarted worker must not dispatch a partial legacy publication batch.
  // Work-only consumers remain independent of Issue recovery.
  if (request.kinds.is_empty()
    || request
      .kinds
      .iter()
      .any(|kind| kind.as_str() == "issue.status.projection"))
    && crate::issues::issue_reporter::has_pending_publications(pool)
      .await
      .map_err(unavailable)?
  {
    return Err(StoreError::Unavailable);
  }
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let mut sql = claim_candidates(&request);
  let mut query = sql
    .build_query_scalar()
    .bind(request.observed_at.unix_millis())
    .bind(i64::from(request.limit.get()))
    .bind((!request.kinds.is_empty()).then(|| request.kinds.iter().map(FactoryKey::as_str).collect::<Vec<_>>()));
  if !request.projection_capabilities.is_empty() {
    query = query.bind(sqlx::types::Json(&request.projection_capabilities));
  }
  let operation_ids: Vec<Vec<u8>> = query.fetch_all(&mut *transaction).await.map_err(unavailable)?;
  let mut claimed = Vec::with_capacity(operation_ids.len());
  for operation_id in operation_ids {
    let operation_id = super::digest(&operation_id)?;
    let Some(initial) = latest(&mut transaction, operation_id).await? else {
      continue;
    };
    match lock_subject(&mut transaction, initial.subject).await {
      Err(StoreError::NotFound { .. }) => continue,
      result => result?,
    }
    let Some(current) = latest(&mut transaction, operation_id).await? else {
      continue;
    };
    if !request.kinds.is_empty() && !request.kinds.contains(&current.kind) {
      continue;
    }
    let is_pending = current.state == FactoryOutboxState::Pending && current.available_at <= request.observed_at;
    let is_expired = current.state == FactoryOutboxState::Claimed
      && current
        .claim
        .is_some_and(|claim| claim.expires_at() <= request.observed_at);
    if !is_pending && !is_expired {
      continue;
    }
    // Legacy metadata can contain several intents for one Issue revision. Its
    // SQL routing is conservative; prove the exact original operation before
    // appending even a retry/claim row. Current publication carries push_operation.
    if !request.projection_capabilities.is_empty()
      && matches!(current.subject, octacity_server_store::FactoryOutboxSubject::Issue(_))
    {
      let original = crate::issues::issue_reporter::read(&mut transaction, operation_id).await?;
      if !original
        .intent
        .desired
        .as_ref()
        .is_some_and(|desired| request.projection_capabilities.contains(&desired.reporter.capability))
      {
        continue;
      }
    }
    let pending = if is_expired {
      let retry = FactoryOutboxRecord::retry_or_exhaust(&current, request.observed_at, request.observed_at);
      insert_outbox(&mut transaction, &retry).await?;
      if retry.state == FactoryOutboxState::Failed {
        continue;
      }
      retry
    } else {
      current
    };
    let attempt = pending.attempt.to_be_bytes();
    let observed = request.observed_at.unix_millis().to_be_bytes();
    let expires = request.claim_expires_at.unix_millis().to_be_bytes();
    let fence = FactoryClaimFence::new(FactoryDigest::sha256(
      "octacity.factory.outbox-fence.v1",
      &[
        &pending.operation_id.as_bytes(),
        request.owner.as_str().as_bytes(),
        &attempt,
        &observed,
        &expires,
      ],
    ));
    let claim = FactoryClaim::new(fence, request.observed_at, request.claim_expires_at)
      .map_err(|_| invalid(StoreOperation::ClaimFactoryOutbox, StoreInputError::InvalidWorkerClaim))?;
    let record = FactoryOutboxRecord::claimed(
      &pending,
      request.owner.clone(),
      claim,
      pending.attempt,
      request.observed_at,
    );
    insert_outbox(&mut transaction, &record).await?;
    if let Some(audit) = worker_audit(&request.owner, &record, "factory.outbox.claimed", "accepted") {
      insert_audit(&mut transaction, &audit).await?;
    }
    claimed.push(ClaimedFactoryOutbox { record });
  }
  transaction.commit().await.map_err(unavailable)?;
  Ok(claimed)
}

fn claim_candidates(request: &ClaimFactoryOutbox) -> QueryBuilder<Postgres> {
  let mut sql = QueryBuilder::<Postgres>::new("SELECT latest.operation_id FROM factory_outbox_current latest ");
  if !request.projection_capabilities.is_empty() {
    sql.push("JOIN factory_outbox_records record ON record.id = latest.record_id ");
  }
  // A scalar lookup by primary key considers only each candidate's Run. An
  // EXISTS under OR can be planned as a hash of the entire visible Run table.
  sql.push(
    "WHERE latest.due_at <= to_timestamp($1::double precision / 1000.0) \
     AND (latest.run_id IS NULL OR (SELECT visible FROM factory_runs WHERE id = latest.run_id) IS TRUE) AND ",
  );
  sql.push(if request.kinds.is_empty() {
    "$3::text[] IS NULL"
  } else {
    "latest.kind = ANY($3::text[])"
  });
  // PostgreSQL locks every referenced table when planning, even behind a true
  // OR branch. Ordinary claims must not depend on publication history or Flow
  // definitions when the caller has requested no capability routing.
  if !request.projection_capabilities.is_empty() {
    sql.push(
      " AND ((latest.kind='work.status.projection' AND EXISTS ( \
       SELECT 1 FROM factory_flow_records r \
       JOIN factory_node_attempts a ON a.id=r.node_attempt_id AND a.run_id=r.run_id \
       JOIN factory_flow_runs f ON f.id=a.flow_run_id AND f.factory_run_id=r.run_id \
       JOIN factory_flow_definition_versions d ON d.id=f.flow_definition_id AND d.version=f.flow_definition_version \
       CROSS JOIN LATERAL jsonb_array_elements(d.definition->'nodes') AS n(node) \
       WHERE r.run_id=latest.run_id AND r.id=record.input_digest \
         AND n.node->>'key'=a.node_key AND n.node->>'kind'='trusted_action' \
         AND n.node #>> '{action,action}'='set_status' \
         AND $4 @> jsonb_build_array(n.node #> '{action,plugin}') \
     )) OR (latest.kind='issue.status.projection' AND EXISTS ( \
       SELECT 1 FROM outbox_entries e \
       WHERE e.aggregate_identity=record.issue->>'issue_id' \
         AND e.payload #>> '{push_intent,project_id}'=record.issue->>'project_id' \
         AND e.payload #>> '{push_intent,version}'=record.issue->>'version' \
         AND (e.payload->>'push_operation'=encode(latest.operation_id,'hex') OR ( \
           e.payload->>'push_operation' IS NULL \
           AND NOT EXISTS (SELECT 1 FROM outbox_entries exact \
             WHERE exact.aggregate_identity=e.aggregate_identity \
               AND exact.payload #>> '{push_intent,project_id}'=e.payload #>> '{push_intent,project_id}' \
               AND exact.payload #>> '{push_intent,version}'=e.payload #>> '{push_intent,version}' \
               AND exact.payload->>'push_operation'=encode(latest.operation_id,'hex')) \
           AND NOT EXISTS (SELECT 1 FROM outbox_entries other \
             WHERE other.aggregate_identity=e.aggregate_identity \
               AND other.payload #>> '{push_intent,project_id}'=e.payload #>> '{push_intent,project_id}' \
               AND other.payload #>> '{push_intent,version}'=e.payload #>> '{push_intent,version}' \
               AND other.payload->>'push_operation' IS NULL \
               AND other.payload #> '{push_intent,desired}' IS NOT NULL \
               AND other.payload #> '{push_intent,desired}'<>'null'::jsonb \
               AND NOT ($4 @> jsonb_build_array(other.payload #> '{push_intent,desired,reporter,capability}'))) \
         )) \
         AND $4 @> jsonb_build_array(e.payload #> '{push_intent,desired,reporter,capability}') \
     ))) ",
    );
  }
  sql.push(" ORDER BY latest.available_at, latest.operation_id LIMIT $2");
  sql
}

pub(crate) async fn settle_outbox(
  pool: &PgPool,
  request: SettleFactoryOutbox,
) -> Result<FactoryOutboxRecord, StoreError> {
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let current = latest(&mut transaction, request.operation_id)
    .await?
    .ok_or(StoreError::NotFound {
      entity: octacity_server_domain::EntityKind::FactoryRun,
    })?;
  lock_subject(&mut transaction, current.subject).await?;
  let current = latest(&mut transaction, request.operation_id)
    .await?
    .ok_or(StoreError::NotFound {
      entity: octacity_server_domain::EntityKind::FactoryRun,
    })?;
  if request.settlement.matches_terminal(&current, request.observed_at)
    && current.owner.as_ref() == Some(&request.owner)
    && current.claim.is_some_and(|claim| claim.fence() == request.fence)
  {
    transaction.commit().await.map_err(unavailable)?;
    return Ok(current);
  }
  if current.state != FactoryOutboxState::Claimed || current.owner.as_ref() != Some(&request.owner) {
    return Err(conflict());
  }
  let observed_at = locked_observation_time(&mut transaction, request.observed_at).await?;
  current
    .claim
    .ok_or_else(conflict)?
    .verify_fence(request.fence, observed_at)
    .map_err(|_| conflict())?;
  let (next, outcome) = match request.settlement {
    FactoryOutboxSettlement::Delivered => (
      FactoryOutboxRecord::terminal(&current, FactoryOutboxState::Delivered, request.observed_at),
      "delivered",
    ),
    FactoryOutboxSettlement::Rejected(reason) => (
      FactoryOutboxRecord::rejected(&current, reason, request.observed_at),
      "rejected",
    ),
    FactoryOutboxSettlement::Failed => (
      FactoryOutboxRecord::terminal(&current, FactoryOutboxState::Failed, request.observed_at),
      "failed",
    ),
    FactoryOutboxSettlement::RetryAt(available_at) if available_at >= request.observed_at => {
      let next = FactoryOutboxRecord::retry_or_exhaust(&current, available_at, request.observed_at);
      let outcome = if next.state == FactoryOutboxState::Pending {
        "retry_scheduled"
      } else {
        "rejected"
      };
      (next, outcome)
    }
    FactoryOutboxSettlement::RetryAt(_) => {
      return Err(invalid(
        StoreOperation::SettleFactoryOutbox,
        StoreInputError::InvalidFactoryRunTransition,
      ));
    }
  };
  insert_outbox(&mut transaction, &next).await?;
  if let Some(audit) = worker_audit(&request.owner, &next, "factory.outbox.settled", outcome) {
    insert_audit(&mut transaction, &audit).await?;
  }
  transaction.commit().await.map_err(unavailable)?;
  Ok(next)
}

pub(crate) async fn reserve_outbox_write(
  pool: &PgPool,
  claimed: &FactoryOutboxRecord,
  at: octacity_server_domain::Timestamp,
) -> Result<bool, StoreError> {
  let run = claimed.subject.run_id().ok_or_else(conflict)?;
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  lock_subject(&mut transaction, claimed.subject).await?;
  let current = latest(&mut transaction, claimed.operation_id)
    .await?
    .ok_or_else(conflict)?;
  if &current != claimed || current.state != FactoryOutboxState::Claimed {
    return Err(conflict());
  }
  let claim = current.claim.ok_or_else(conflict)?;
  claim.verify_fence(claim.fence(), at).map_err(|_| conflict())?;
  let reservation = sqlx::query(
    "INSERT INTO factory_outbox_write_reservations (operation_id, run_id, claim_id) VALUES ($1, $2, $3) \
     ON CONFLICT (operation_id) DO NOTHING",
  )
  .bind(current.operation_id.as_bytes().to_vec())
  .bind(run.as_uuid())
  .bind(current.id.as_bytes().to_vec())
  .execute(&mut *transaction)
  .await
  .map_err(unavailable)?;
  // The caller's timestamp predates database waits. This check is under the
  // subject lock, after the insert, so an expired owner cannot consume the permit.
  let now = locked_observation_time(&mut transaction, at).await?;
  claim.verify_fence(claim.fence(), now).map_err(|_| conflict())?;
  transaction.commit().await.map_err(unavailable)?;
  Ok(reservation.rows_affected() == 1)
}

async fn locked_observation_time(
  transaction: &mut Transaction<'_, Postgres>,
  at: octacity_server_domain::Timestamp,
) -> Result<octacity_server_domain::Timestamp, StoreError> {
  let now: i64 = sqlx::query_scalar("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
    .fetch_one(&mut **transaction)
    .await
    .map_err(unavailable)?;
  let now = octacity_server_domain::Timestamp::from_unix_millis(now).map_err(|_| StoreError::Unavailable)?;
  Ok(now.max(at))
}

pub(crate) async fn latest(
  transaction: &mut Transaction<'_, Postgres>,
  operation_id: FactoryDigest,
) -> Result<Option<FactoryOutboxRecord>, StoreError> {
  sqlx::query_as::<_, OutboxRow>(
    "SELECT id, operation_id, run_id, issue, kind, input_digest, state, failure, attempt, \
            FLOOR(EXTRACT(EPOCH FROM available_at) * 1000)::BIGINT AS available_at_millis, \
            FLOOR(EXTRACT(EPOCH FROM recorded_at) * 1000)::BIGINT AS recorded_at_millis, \
            owner, fence, FLOOR(EXTRACT(EPOCH FROM claimed_at) * 1000)::BIGINT AS claimed_at_millis, \
            FLOOR(EXTRACT(EPOCH FROM claim_expires_at) * 1000)::BIGINT AS claim_expires_at_millis \
     FROM factory_outbox_records WHERE id = (SELECT record_id FROM factory_outbox_current WHERE operation_id = $1)",
  )
  .bind(operation_id.as_bytes().as_slice())
  .fetch_optional(&mut **transaction)
  .await
  .map_err(unavailable)?
  .map(decode_outbox)
  .transpose()
}

fn worker_audit(
  owner: &FactoryKey,
  record: &FactoryOutboxRecord,
  operation: &str,
  outcome: &str,
) -> Option<FactoryAuditFact> {
  Some(FactoryAuditFact::new(
    record.subject.run_id()?,
    AuditActorKind::Worker,
    Some(FactoryDigest::sha256(
      "octacity.factory.audit-worker.v1",
      &[owner.as_str().as_bytes()],
    )),
    FactoryKey::new(operation).expect("static Factory key is valid"),
    record.operation_id,
    FactoryKey::new(outcome).expect("static Factory key is valid"),
    record.recorded_at,
  ))
}

// Lock the accepted owner, never create a Run for an Issue-owned effect.
pub(crate) async fn lock_subject(
  tx: &mut Transaction<'_, Postgres>,
  subject: octacity_server_store::FactoryOutboxSubject,
) -> Result<(), StoreError> {
  match subject {
    octacity_server_store::FactoryOutboxSubject::Run(run) => {
      sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM factory_runs WHERE id=$1 AND visible FOR UPDATE")
        .bind(run.as_uuid())
        .fetch_optional(&mut **tx)
        .await
        .map_err(unavailable)?
        .ok_or(StoreError::NotFound {
          entity: octacity_server_domain::EntityKind::FactoryRun,
        })?;
    }
    octacity_server_store::FactoryOutboxSubject::Issue(issue) => {
      sqlx::query("SELECT id FROM issues WHERE project_id=$1 AND id=$2 FOR NO KEY UPDATE")
        .bind(issue.project_id.as_uuid())
        .bind(issue.issue_id.as_uuid())
        .execute(&mut **tx)
        .await
        .map_err(unavailable)?;
    }
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  use octacity_server_domain::Timestamp;
  use serde_json::Value;

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn run_reads_skip_intermediate_outbox_history() {
    let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
    let pool = PgPool::connect(&url).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    let run = uuid::Uuid::from_u128(42);
    sqlx::raw_sql(
      "CREATE SCHEMA outbox_snapshot_plan_fixture;
       SET LOCAL search_path TO outbox_snapshot_plan_fixture;
       CREATE TABLE factory_outbox_records (
         operation_id bytea, run_id uuid, issue jsonb, input_digest bytea, kind text,
         state text, failure jsonb, attempt integer, available_at timestamptz, claim_expires_at timestamptz,
         recorded_at timestamptz, id bytea PRIMARY KEY, owner text, fence bytea, claimed_at timestamptz,
         UNIQUE (operation_id, attempt, state)
       );
       CREATE INDEX ON factory_outbox_records (operation_id, recorded_at DESC, id DESC);",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query(
      "INSERT INTO factory_outbox_records (id, operation_id, run_id, kind, state, attempt, available_at, recorded_at) \
       SELECT int4send(n), int4send(n / 4), CASE WHEN n < 8 THEN $1 ELSE md5((n / 20)::text)::uuid END, \
         'summary', CASE WHEN n % 2 = 0 THEN 'pending' ELSE 'claimed' END, (n % 4) / 2, now(), now() \
       FROM generate_series(0, 30000) AS n \
       UNION ALL \
       SELECT int4send(32000 + n), int4send(0), $1, 'summary', \
         CASE WHEN n % 2 = 0 THEN 'pending' ELSE 'claimed' END, n / 2, now(), now() \
       FROM generate_series(4, 32767) AS n \
       UNION ALL SELECT int4send(70000), int4send(50000), $1, 'summary', 'pending', 0, now(), now()",
    )
    .bind(run)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::raw_sql(concat!(
      include_str!("../../../../migrations/0150_factory_outbox_run_history.sql"),
      include_str!("../../../../migrations/0151_factory_outbox_current.sql"),
      include_str!("../../../../migrations/0153_factory_outbox_current_run.sql"),
      "ANALYZE factory_outbox_records; ANALYZE factory_outbox_current;"
    ))
    .execute(&mut *tx)
    .await
    .unwrap();

    let count_sql = super::super::snapshot::COUNT_RUN_OUTBOX;
    let snapshot_sql = super::super::snapshot::OUTBOX_SNAPSHOT;
    let count: i64 = sqlx::query_scalar(count_sql)
      .bind(run)
      .fetch_one(&mut *tx)
      .await
      .unwrap();
    assert_eq!(count, 3);
    let ids: Vec<Vec<u8>> = sqlx::query_scalar(snapshot_sql)
      .bind(run)
      .fetch_all(&mut *tx)
      .await
      .unwrap();
    assert_eq!(ids, [0_i32, 4, 7, 64767, 70000].map(i32::to_be_bytes));

    for (name, query) in [("count", count_sql), ("snapshot", snapshot_sql)] {
      let plan: sqlx::types::Json<Value> =
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE, FORMAT JSON) {query}")))
          .bind(run)
          .fetch_one(&mut *tx)
          .await
          .unwrap();
      let count = relation_rows(&plan[0]["Plan"]);
      assert!(count <= 12.0, "{name} read {count} outbox rows for 3 operations");
    }

    let delivery_sql = super::super::diagnostics::EFFECT_DELIVERY;
    for (after, operation, record) in [(None, 0_i32, 64767_i32), (Some(0_i32), 1_i32, 7_i32)] {
      let row: sqlx::types::Json<Value> = sqlx::query_scalar(delivery_sql)
        .bind(run)
        .bind(after.map(|id| id.to_be_bytes().to_vec()))
        .bind(1_i64)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
      assert_eq!(row["id"], format!("{operation:08x}"));
      assert_eq!(row["record_id"], format!("{record:08x}"));
    }
    let plan: sqlx::types::Json<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
      "EXPLAIN (ANALYZE, FORMAT JSON) {delivery_sql}"
    )))
    .bind(run)
    .bind(None::<Vec<u8>>)
    .bind(1_i64)
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let count = relation_rows(&plan[0]["Plan"]);
    assert!(
      count <= 4.0,
      "diagnostic page read {count} outbox rows for one operation"
    );
    tx.rollback().await.unwrap();
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_deep_diagnostic_page_seeks_to_its_cursor_in_a_generic_plan() {
    let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
    let pool = PgPool::connect(&url).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(concat!(
      "CREATE SCHEMA outbox_deep_page_fixture;
       SET LOCAL search_path TO outbox_deep_page_fixture;
       SET LOCAL plan_cache_mode = force_generic_plan;
       CREATE TABLE factory_outbox_records (
         id bytea PRIMARY KEY, operation_id bytea NOT NULL CHECK (octet_length(operation_id) = 32),
         run_id uuid, kind text, state text, failure jsonb, input_digest bytea, attempt integer,
         available_at timestamptz, claim_expires_at timestamptz, recorded_at timestamptz
       );
       INSERT INTO factory_outbox_records (id, operation_id, run_id, kind, state, attempt, available_at, recorded_at)
       SELECT digest, digest,
         CASE WHEN n < 8000 THEN '00000000-0000-0000-0000-00000000002a'::uuid ELSE md5(n::text)::uuid END,
         'summary', 'delivered', 0, to_timestamp(0), to_timestamp(0)
       FROM generate_series(0, 47999) AS n
       CROSS JOIN LATERAL (SELECT decode(lpad(to_hex(n), 64, '0'), 'hex') AS digest) AS identity;",
      include_str!("../../../../migrations/0151_factory_outbox_current.sql"),
      include_str!("../../../../migrations/0153_factory_outbox_current_run.sql"),
      "ANALYZE factory_outbox_records; ANALYZE factory_outbox_current;"
    ))
    .execute(&mut *tx)
    .await
    .unwrap();
    let delivery_sql = super::super::diagnostics::EFFECT_DELIVERY;
    sqlx::raw_sql(sqlx::AssertSqlSafe(format!(
      "PREPARE delivery_page(uuid, bytea, bigint) AS {delivery_sql}"
    )))
    .execute(&mut *tx)
    .await
    .unwrap();

    for (cursor, first) in [("NULL", 0), ("decode(repeat('00', 32), 'hex')", 1)] {
      let row: sqlx::types::Json<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "EXECUTE delivery_page('00000000-0000-0000-0000-00000000002a', {cursor}, 1)"
      )))
      .fetch_one(&mut *tx)
      .await
      .unwrap();
      assert_eq!(row["id"], format!("{first:064x}"));
    }

    let page =
      "EXECUTE delivery_page('00000000-0000-0000-0000-00000000002a', decode(lpad(to_hex(7990), 64, '0'), 'hex'), 3)";
    let rows: Vec<sqlx::types::Json<Value>> = sqlx::query_scalar(page).fetch_all(&mut *tx).await.unwrap();
    let ids = rows.iter().map(|row| row["id"].as_str().unwrap()).collect::<Vec<_>>();
    assert_eq!(ids, [7991, 7992, 7993].map(|id| format!("{id:064x}")));

    let plan: sqlx::types::Json<Value> =
      sqlx::query_scalar(sqlx::AssertSqlSafe(format!("EXPLAIN (ANALYZE, FORMAT JSON) {page}")))
        .fetch_one(&mut *tx)
        .await
        .unwrap();
    let visited = relation_rows(&plan[0]["Plan"]);
    assert!(
      visited <= 6.0,
      "deep diagnostic page read {visited} outbox rows for 3 operations"
    );
    tx.rollback().await.unwrap();
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_ready_outbox_claim_checks_only_candidate_run_visibility() {
    let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
    let pool = PgPool::connect(&url).await.unwrap();
    let mut tx = pool.begin().await.unwrap();
    sqlx::raw_sql(
      "CREATE TEMP TABLE factory_runs (id uuid PRIMARY KEY, visible boolean NOT NULL);
       INSERT INTO factory_runs SELECT md5(n::text)::uuid, n <> 1 FROM generate_series(1, 200000) AS n;
       CREATE TEMP TABLE factory_outbox_current (
         operation_id bytea PRIMARY KEY, run_id uuid, kind text NOT NULL,
         available_at timestamptz NOT NULL, due_at timestamptz
       );
       CREATE INDEX ON factory_outbox_current (kind, due_at) WHERE due_at IS NOT NULL;
       INSERT INTO factory_outbox_current
       SELECT int4send(n), md5(n::text)::uuid, 'review-summary', to_timestamp(0),
         CASE WHEN n <= 1000 THEN to_timestamp(0) END FROM generate_series(1, 200000) AS n;
       ANALYZE factory_runs; ANALYZE factory_outbox_current;",
    )
    .execute(&mut *tx)
    .await
    .unwrap();
    let mut sql = claim_candidates(
      &ClaimFactoryOutbox::new(
        FactoryKey::new("fixture.worker").unwrap(),
        Timestamp::from_unix_millis(100).unwrap(),
        Timestamp::from_unix_millis(200).unwrap(),
        1,
      )
      .unwrap()
      .only_kind(FactoryKey::new("review-summary").unwrap()),
    );
    let first: Vec<u8> = sql
      .build_query_scalar()
      .bind(100_i64)
      .bind(1_i64)
      .bind(["review-summary"])
      .fetch_one(&mut *tx)
      .await
      .unwrap();
    assert_eq!(first, 2_i32.to_be_bytes());

    let plan: sqlx::types::Json<Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
      "EXPLAIN (ANALYZE, FORMAT JSON) {}",
      sql.sql().as_str()
    )))
    .bind(100_i64)
    .bind(1_i64)
    .bind(["review-summary"])
    .fetch_one(&mut *tx)
    .await
    .unwrap();
    let count = rows_read_from(&plan[0]["Plan"], &["factory_runs"]);
    assert!(
      count <= 1000.0,
      "checked visibility of {count} Runs for 1,000 due operations"
    );
    tx.rollback().await.unwrap();
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn an_idle_summary_claim_skips_completed_outbox_history() {
    let url = std::env::var("OCTACITY_POSTGRES_URL").unwrap();
    let pool = PgPool::connect(&url).await.unwrap();
    let mut transaction = pool.begin().await.unwrap();
    sqlx::raw_sql(
      "CREATE SCHEMA outbox_plan_fixture;
       SET LOCAL search_path TO outbox_plan_fixture;
       CREATE TABLE factory_runs (id uuid PRIMARY KEY, visible boolean);
       CREATE TABLE factory_outbox_records (
         operation_id bytea, run_id uuid, issue jsonb, input_digest bytea, kind text,
         state text, attempt smallint, available_at timestamptz, claim_expires_at timestamptz,
         recorded_at timestamptz, id bytea PRIMARY KEY
       );
       CREATE INDEX ON factory_outbox_records (operation_id, recorded_at DESC, id DESC);
       INSERT INTO factory_outbox_records
       SELECT int4send(n / 3), NULL, NULL, NULL,
         CASE WHEN n < 15000 THEN 'delivery.review-summary.fixture' ELSE 'unrelated.effect' END,
         CASE n % 3 WHEN 0 THEN 'pending' WHEN 1 THEN 'claimed' ELSE 'delivered' END,
         0, to_timestamp(0), to_timestamp(0), to_timestamp(0), int4send(n)
       FROM generate_series(0, 29999) AS n;",
    )
    .execute(&mut *transaction)
    .await
    .unwrap();
    sqlx::raw_sql(include_str!("../../../../migrations/0151_factory_outbox_current.sql"))
      .execute(&mut *transaction)
      .await
      .unwrap();
    sqlx::raw_sql(concat!(
      "WITH appended AS (INSERT INTO factory_outbox_records
       SELECT int4send(n), NULL, NULL, NULL, 'unrelated.effect',
         'pending', 0, to_timestamp(0), NULL, to_timestamp(0), int4send(n)
       FROM generate_series(30000, 34999) AS n RETURNING *) ",
      include_str!("project_outbox_current.sql"),
      "; ANALYZE factory_outbox_records; ANALYZE factory_outbox_current;"
    ))
    .execute(&mut *transaction)
    .await
    .unwrap();
    let request = ClaimFactoryOutbox::new(
      FactoryKey::new("fixture.worker").unwrap(),
      Timestamp::from_unix_millis(100).unwrap(),
      Timestamp::from_unix_millis(200).unwrap(),
      1,
    )
    .unwrap()
    .only_kind(FactoryKey::new("delivery.review-summary.fixture").unwrap());
    let mut sql = QueryBuilder::<Postgres>::new("EXPLAIN (ANALYZE, FORMAT JSON) ");
    sql.push(claim_candidates(&request).sql().as_str());
    let plan: sqlx::types::Json<Value> = sql
      .build_query_scalar()
      .bind(request.observed_at.unix_millis())
      .bind(i64::from(request.limit.get()))
      .bind([request.kinds[0].as_str()])
      .fetch_one(&mut *transaction)
      .await
      .unwrap();
    let count = relation_rows(&plan[0]["Plan"]);
    assert_eq!(plan[0]["Plan"]["Actual Rows"], 0.0);
    assert!(
      count < 10.0,
      "an empty summary route examined {count} completed history rows"
    );
    transaction.rollback().await.unwrap();
  }

  fn relation_rows(node: &Value) -> f64 {
    rows_read_from(node, &["factory_outbox_records", "factory_outbox_current"])
  }

  fn rows_read_from(node: &Value, relations: &[&str]) -> f64 {
    let number = |name| node[name].as_f64().unwrap_or(0.0);
    let rows = if node["Relation Name"]
      .as_str()
      .is_some_and(|table| relations.contains(&table))
    {
      (number("Actual Rows") + number("Rows Removed by Filter") + number("Rows Removed by Index Recheck"))
        * number("Actual Loops")
    } else {
      0.0
    };
    rows
      + node["Plans"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|child| rows_read_from(child, relations))
        .sum::<f64>()
  }
}
