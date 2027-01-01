use std::collections::{BTreeMap, BTreeSet};

use octacity_server_domain::{EntityKind, Timestamp};
use octacity_server_factory::{
  FactoryDigest, FactoryKey, FactoryRunId, MAX_PHASE_POOL_BATCH, MAX_PHASE_POOL_WIP, NodeAttemptId, PhasePoolOrder,
  PhasePoolPolicy,
};
use octacity_server_store::{
  FactoryAuditFact, FactoryRunSnapshot, PhasePoolEntry, PhasePoolInput, PhasePoolSelection, SelectPhasePool,
  StoreError, StoreInputError, StoreOperation, derive_phase_pool_entry, observe_phase_pool_candidate,
  phase_pool_has_capacity, plan_phase_pool_selection,
};
use sqlx::{PgPool, Postgres, Transaction, types::Json};

use super::{
  conflict, insert_audit, insert_claim,
  publication_checkpoint::active_review_handoffs,
  read_run,
  snapshot::{read_snapshot_in_transaction, restore_snapshot},
};
use crate::database::{lock_not_available, unavailable};

// Pool operations serialize capacity reservations before acquiring Run locks.
async fn lock_capacity(transaction: &mut Transaction<'_, Postgres>) -> Result<(), StoreError> {
  sqlx::query("SELECT pg_advisory_xact_lock(739450)")
    .execute(&mut **transaction)
    .await
    .map_err(unavailable)?;
  Ok(())
}

pub(crate) async fn publish_phase_ready(
  pool: &PgPool,
  policy: PhasePoolPolicy,
  input: PhasePoolInput,
) -> Result<PhasePoolEntry, StoreError> {
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  lock_capacity(&mut transaction).await?;
  let snapshot = read_snapshot_in_transaction(&mut transaction, input.run_id).await?;
  let entry = derive_phase_pool_entry(&policy, input, &snapshot)?;
  let existing: Option<Json<PhasePoolEntry>> =
    sqlx::query_scalar("SELECT entry FROM factory_phase_pool_entries WHERE id = $1")
      .bind(entry.id.as_bytes().as_slice())
      .fetch_optional(&mut *transaction)
      .await
      .map_err(unavailable)?;
  if let Some(Json(existing)) = existing {
    if existing != entry {
      return Err(conflict());
    }
    transaction.commit().await.map_err(unavailable)?;
    return Ok(existing);
  }
  let occupied: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM factory_phase_pool_entries WHERE policy_id = $1 AND run_id = $2 AND run_version = $3 AND flow_run_id = $4 AND cycle_id = $5 AND node_key = $6 AND generation = $7)")
    .bind(entry.policy_digest.as_bytes().as_slice()).bind(entry.input.run_id.as_uuid()).bind(i64::try_from(entry.input.run_version.get()).map_err(|_| invalid())?)
    .bind(entry.input.flow_run_id.as_uuid()).bind(entry.input.cycle_id.as_uuid()).bind(entry.input.node.as_str()).bind(i64::from(entry.input.generation)).fetch_one(&mut *transaction).await.map_err(unavailable)?;
  if occupied {
    return Err(conflict());
  }
  sqlx::query("INSERT INTO factory_phase_pool_policies (id, policy) VALUES ($1, $2) ON CONFLICT (id) DO NOTHING")
    .bind(policy.digest().as_bytes().as_slice())
    .bind(Json(&policy))
    .execute(&mut *transaction)
    .await
    .map_err(unavailable)?;
  let rank = rank(&policy, &entry);
  sqlx::query("INSERT INTO factory_phase_pool_entries (id, policy_id, run_id, run_version, flow_run_id, cycle_id, node_key, entry, rank_one, rank_two, rank_three, work_id, generation) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13)")
    .bind(entry.id.as_bytes().as_slice()).bind(entry.policy_digest.as_bytes().as_slice()).bind(entry.input.run_id.as_uuid())
    .bind(i64::try_from(entry.input.run_version.get()).map_err(|_| invalid())?).bind(entry.input.flow_run_id.as_uuid())
    .bind(entry.input.cycle_id.as_uuid()).bind(entry.input.node.as_str()).bind(Json(&entry))
    .bind(rank[0]).bind(rank[1]).bind(rank[2]).bind(entry.work_id.as_uuid()).bind(i64::from(entry.input.generation))
    .execute(&mut *transaction).await.map_err(unavailable)?;
  transaction.commit().await.map_err(unavailable)?;
  Ok(entry)
}

pub(crate) async fn phase_ready_entries(
  pool: &PgPool,
  policy: FactoryDigest,
  after: Option<FactoryDigest>,
  limit: u16,
) -> Result<Vec<PhasePoolEntry>, StoreError> {
  if limit == 0 || limit > MAX_PHASE_POOL_BATCH {
    return Err(invalid());
  }
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  lock_capacity(&mut transaction).await?;
  let policy = read_policy(&mut transaction, policy).await?;
  if let Some(after) = after {
    let exists: bool =
      sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM factory_phase_pool_entries WHERE id = $1 AND policy_id = $2)")
        .bind(after.as_bytes().as_slice())
        .bind(policy.digest().as_bytes().as_slice())
        .fetch_one(&mut *transaction)
        .await
        .map_err(unavailable)?;
    if !exists {
      return Err(invalid());
    }
  }
  let entries = ordered_entries(&mut transaction, policy.digest(), after, limit).await?;
  let mut current = Vec::new();
  for entry in entries {
    let snapshot = read_snapshot_in_transaction(&mut transaction, entry.input.run_id).await?;
    if derive_phase_pool_entry(&policy, entry.input.clone(), &snapshot).is_ok_and(|derived| derived == entry) {
      current.push(entry);
    }
  }
  transaction.commit().await.map_err(unavailable)?;
  Ok(current)
}

pub(crate) async fn select_phase_ready(
  pool: &PgPool,
  request: SelectPhasePool,
) -> Result<Vec<PhasePoolSelection>, StoreError> {
  request.validate()?;
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  lock_capacity(&mut transaction).await?;
  let existing: Option<(Json<SelectPhasePool>, Json<Vec<PhasePoolSelection>>)> =
    sqlx::query_as("SELECT request, selections FROM factory_phase_pool_passes WHERE id = $1")
      .bind(request.request_id.as_bytes().as_slice())
      .fetch_optional(&mut *transaction)
      .await
      .map_err(unavailable)?;
  if let Some((Json(existing), Json(selections))) = existing {
    if existing != request {
      return Err(conflict());
    }
    transaction.commit().await.map_err(unavailable)?;
    return Ok(selections);
  }
  let policy = read_policy(&mut transaction, request.policy_digest).await?;
  // An unrelated Run lock must not keep an expired selection alive. Attempt
  // admission fences expiry on the reservation row in its own transaction.
  let expired = sqlx::query(include_str!("expire_phase_reservations.sql"))
    .bind(policy.digest().as_bytes().as_slice())
    .bind(request.observed_at.unix_millis())
    .bind(i64::from(MAX_PHASE_POOL_WIP))
    .execute(&mut *transaction)
    .await
    .map_err(unavailable)?
    .rows_affected();
  if expired == u64::from(MAX_PHASE_POOL_WIP) {
    // Let subsequent passes drain any backlog restored from older data.
    transaction.commit().await.map_err(unavailable)?;
    return Err(StoreError::CapacityUnavailable);
  }
  // Keep the reservation set stable through the pass. A concurrent settlement
  // can hold a reservation lock, so defer instead of waiting while selecting.
  let locked: Vec<(Json<PhasePoolSelection>, bool, Option<i64>)> =
    sqlx::query_as(include_str!("active_phase_reservations.sql"))
      .bind(policy.digest().as_bytes().as_slice())
      .bind(i64::from(MAX_PHASE_POOL_WIP) + 1)
      .fetch_all(&mut *transaction)
      .await
      .map_err(|error| {
        if lock_not_available(&error) {
          StoreError::CapacityUnavailable
        } else {
          unavailable(error)
        }
      })?;
  let exceeded_scan_limit = locked.len() > usize::from(MAX_PHASE_POOL_WIP);
  // A dispatch may have rolled back after the expiry sweep skipped its row.
  // Decide using the deadline and dispatch state read under the row lock.
  let active: Vec<_> = locked
    .into_iter()
    .filter(|(_, dispatched, deadline)| {
      *dispatched || deadline.is_none_or(|deadline| request.observed_at.unix_millis() < deadline)
    })
    .map(|(Json(selection), _, _)| selection)
    .collect();
  if exceeded_scan_limit {
    if active.len() <= usize::from(MAX_PHASE_POOL_WIP) {
      // Earlier expired rows may have displaced a live reservation from the
      // bounded page. Retry the sweep without recording a selection receipt.
      transaction.commit().await.map_err(unavailable)?;
      return Err(StoreError::CapacityUnavailable);
    }
    return Err(invalid());
  }
  if !phase_pool_has_capacity(&policy, &active)? {
    record_selection_pass(&mut transaction, &request, None, &[]).await?;
    transaction.commit().await.map_err(unavailable)?;
    return Ok(Vec::new());
  }
  let reservations: Vec<_> = active.iter().map(|selection| selection.entry.id).collect();
  let (scan_after, guard): (Option<Vec<u8>>, Option<Vec<u8>>) =
    sqlx::query_as("SELECT scan_after, scan_guard FROM factory_phase_pool_policies WHERE id = $1")
      .bind(policy.digest().as_bytes().as_slice())
      .fetch_one(&mut *transaction)
      .await
      .map_err(unavailable)?;
  let scan_after = scan_after
    .map(|bytes| {
      bytes
        .try_into()
        .map(FactoryDigest::from_bytes)
        .map_err(|_| StoreError::Unavailable)
    })
    .transpose()?;
  let scan_after = if let Some(cursor) = scan_after {
    let current = scan_guard(&mut transaction, &request, cursor, &reservations).await?;
    (guard.as_deref() == Some(current.as_bytes().as_slice())).then_some(cursor)
  } else {
    None
  };
  let mut entries = ordered_entries(&mut transaction, policy.digest(), scan_after, MAX_PHASE_POOL_BATCH).await?;
  let next_scan = if entries.len() == usize::from(MAX_PHASE_POOL_BATCH) {
    entries.last().map(|entry| entry.id)
  } else {
    None
  };
  // An admitted sender can hold its Run lock while flushing the write permit.
  // Omit its candidate before locking the batch. Another candidate may still
  // need that Run as a dependency.
  let candidate_runs: Vec<_> = entries.iter().map(|entry| entry.input.run_id.as_uuid()).collect();
  let admitted = active_review_handoffs(&mut transaction, &candidate_runs).await?;
  entries.retain(|entry| !admitted.contains(&entry.input.run_id.as_uuid()));
  let required_runs = |entries: &[PhasePoolEntry]| {
    let mut runs = BTreeSet::new();
    for entry in entries {
      runs.insert(entry.input.run_id);
      runs.extend(entry.input.dependencies.iter().map(|dep| dep.run_id));
    }
    runs
  };
  let locked = try_lock_pool_runs(&mut transaction, &required_runs(&entries)).await?;
  let gated = active_review_handoffs(&mut transaction, &candidate_runs).await?;
  if !admitted.is_subset(&gated) {
    // Reconsider higher-ranked candidates whose admission ended during locking.
    return Err(StoreError::CapacityUnavailable);
  }
  entries.retain(|entry| !gated.contains(&entry.input.run_id.as_uuid()));
  let mut snapshots = BTreeMap::new();
  read_pool_snapshots(&mut transaction, &required_runs(&entries), &locked, &mut snapshots).await?;
  let mut candidates = Vec::new();
  for entry in entries {
    if let Some(snapshot) = snapshots.get(&entry.input.run_id) {
      let dependencies = entry
        .input
        .dependencies
        .iter()
        .map(|dep| snapshots.get(&dep.run_id))
        .collect::<Vec<_>>();
      candidates.push(observe_phase_pool_candidate(
        &policy,
        &entry,
        snapshot,
        &dependencies,
        request.observed_at,
      ));
    }
  }
  let selected = plan_phase_pool_selection(&policy, &request, &candidates, &active)?;
  let next_scan = if selected.is_empty() { next_scan } else { None };
  let next_guard = if let Some(cursor) = next_scan {
    let guard = scan_guard(&mut transaction, &request, cursor, &reservations).await?;
    if !gated.is_empty() && !gated.is_subset(&active_review_handoffs(&mut transaction, &candidate_runs).await?) {
      return Err(StoreError::CapacityUnavailable);
    }
    Some(guard)
  } else {
    None
  };
  // Candidate and dependency Runs are locked. Earlier skipped Runs need only
  // this final optimistic recheck: concurrent changes discard the pass rather
  // than select lower-ranked Work or freeze unchecked facts into continuation.
  if let Some(cursor) = scan_after {
    let current = scan_guard(&mut transaction, &request, cursor, &reservations).await?;
    if guard.as_deref() != Some(current.as_bytes().as_slice()) {
      return Err(StoreError::CapacityUnavailable);
    }
  }
  record_selection_pass(&mut transaction, &request, next_scan.zip(next_guard), &selected).await?;
  let mut audits = Vec::with_capacity(selected.len());
  for selection in &selected {
    let entry = &selection.entry;
    let claim = selection.run_claim();
    insert_claim(&mut transaction, entry.input.run_id, &claim).await?;
    let audit = FactoryAuditFact::new(
      entry.input.run_id,
      octacity_server_store::AuditActorKind::Worker,
      Some(FactoryDigest::sha256(
        "phase-pool-owner",
        &[&serde_json::to_vec(&selection.owner).map_err(|_| invalid())?],
      )),
      FactoryKey::new("factory.phase_selected").expect("static key"),
      selection.input_digest,
      FactoryKey::new("accepted").expect("static key"),
      request.observed_at,
    );
    insert_audit(&mut transaction, &audit).await?;
    audits.push(audit.id);
    sqlx::query("UPDATE factory_run_current SET claim_id = $1 WHERE run_id = $2")
      .bind(claim.id.as_bytes().as_slice())
      .bind(entry.input.run_id.as_uuid())
      .execute(&mut *transaction)
      .await
      .map_err(unavailable)?;
    sqlx::query(
      "INSERT INTO factory_phase_pool_selections (entry_id,pass_id,policy_id,run_id,flow_run_id,cycle_id,node_key,claim_id,selection,generation)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)",
    )
      .bind(entry.id.as_bytes().as_slice()).bind(request.request_id.as_bytes().as_slice()).bind(request.policy_digest.as_bytes().as_slice())
      .bind(entry.input.run_id.as_uuid()).bind(entry.input.flow_run_id.as_uuid()).bind(entry.input.cycle_id.as_uuid()).bind(entry.input.node.as_str())
      .bind(claim.id.as_bytes().as_slice()).bind(Json(selection)).bind(i64::from(entry.input.generation))
      .execute(&mut *transaction).await.map_err(unavailable)?;
  }
  transaction.commit().await.map_err(unavailable)?;
  for (selection, audit) in selected.iter().zip(audits) {
    let entry = &selection.entry;
    tracing::info!(
      event.name = "octacity.factory.pool.selected",
      factory.run.id = %entry.input.run_id,
      factory.flow.id = %entry.input.flow_run_id,
      factory.cycle.id = %entry.input.cycle_id,
      factory.node.digest = %FactoryDigest::sha256("octacity.factory.trace-node.v1", &[entry.input.node.as_str().as_bytes()]),
      factory.node.generation = entry.input.generation,
      factory.pool.policy.digest = %entry.policy_digest,
      factory.pool.entry.id = %entry.id,
      factory.pool.selection.digest = %selection.input_digest,
      factory.pool.request.id = %selection.request_id,
      factory.claim.id = %selection.run_claim().id,
      factory.claim.fence = %selection.claim.fence().digest(),
      factory.claim.expires_ms = selection.claim.expires_at().unix_millis(),
      factory.audit.id = %audit,
      "Factory pool selection committed"
    );
  }
  Ok(selected)
}

async fn record_selection_pass(
  transaction: &mut Transaction<'_, Postgres>,
  request: &SelectPhasePool,
  continuation: Option<(FactoryDigest, FactoryDigest)>,
  selections: &[PhasePoolSelection],
) -> Result<(), StoreError> {
  let (next_scan, next_guard) = continuation.unzip();
  sqlx::query("UPDATE factory_phase_pool_policies SET scan_after = $2, scan_guard = $3 WHERE id = $1")
    .bind(request.policy_digest.as_bytes().as_slice())
    .bind(next_scan.map(|id| id.as_bytes().to_vec()))
    .bind(next_guard.map(|id| id.as_bytes().to_vec()))
    .execute(&mut **transaction)
    .await
    .map_err(unavailable)?;
  sqlx::query("INSERT INTO factory_phase_pool_passes (id, policy_id, request, selections) VALUES ($1,$2,$3,$4)")
    .bind(request.request_id.as_bytes().as_slice())
    .bind(request.policy_digest.as_bytes().as_slice())
    .bind(Json(request))
    .bind(Json(selections))
    .execute(&mut **transaction)
    .await
    .map_err(unavailable)?;
  Ok(())
}

async fn try_lock_pool_runs(
  transaction: &mut Transaction<'_, Postgres>,
  runs: &BTreeSet<FactoryRunId>,
) -> Result<BTreeSet<FactoryRunId>, StoreError> {
  if runs.is_empty() {
    return Ok(BTreeSet::new());
  }
  let ids: Vec<_> = runs.iter().map(|id| id.as_uuid()).collect();
  let locked: Vec<uuid::Uuid> = sqlx::query_scalar(
    "SELECT run.id FROM factory_runs run JOIN factory_run_current current ON current.run_id = run.id \
     WHERE run.id = ANY($1) AND run.visible ORDER BY run.id FOR UPDATE OF run, current SKIP LOCKED",
  )
  .bind(ids)
  .fetch_all(&mut **transaction)
  .await
  .map_err(unavailable)?;
  locked
    .into_iter()
    .map(|id| FactoryRunId::from_uuid(id).map_err(|_| StoreError::Unavailable))
    .collect()
}

async fn read_pool_snapshots(
  transaction: &mut Transaction<'_, Postgres>,
  required: &BTreeSet<FactoryRunId>,
  locked: &BTreeSet<FactoryRunId>,
  snapshots: &mut BTreeMap<FactoryRunId, FactoryRunSnapshot>,
) -> Result<(), StoreError> {
  let missing: Vec<_> = required.difference(locked).map(|id| id.as_uuid()).collect();
  if !missing.is_empty() {
    // Missing or hidden Runs contribute no facts. A busy visible Run must
    // defer selection so its ranking and capacity cannot be guessed.
    let contended: bool =
      sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM factory_runs WHERE id = ANY($1) AND visible)")
        .bind(missing)
        .fetch_one(&mut **transaction)
        .await
        .map_err(unavailable)?;
    if contended {
      return Err(StoreError::CapacityUnavailable);
    }
  }
  for run_id in required.intersection(locked) {
    // Both rows are already locked. Read the joined state in a fresh statement.
    let run = read_run(transaction, *run_id).await?;
    let (snapshot, _) = restore_snapshot(transaction, *run_id, run).await?;
    snapshots.insert(*run_id, snapshot);
  }
  Ok(())
}

// The selector and its cursor must agree on which queue entries can become ready.
const READY_ENTRY_FILTER: &str = "run.visible AND run.version = entry.run_version \
  AND run.state NOT IN ('cancelled','completed') \
  AND NOT EXISTS (SELECT 1 FROM factory_phase_pool_selections selected WHERE selected.run_id = entry.run_id \
    AND selected.flow_run_id = entry.flow_run_id AND selected.cycle_id = entry.cycle_id AND selected.node_key = entry.node_key AND selected.generation = entry.generation) \
  AND entry.generation = (SELECT count(*) FROM factory_node_attempts node WHERE node.run_id = entry.run_id \
    AND node.workflow_cycle_id = entry.cycle_id AND node.node_key = entry.node_key)";

// Only the skipped prefix and reserved capacity contribute lightweight metadata.
// Changes that can make higher-ranked Work eligible invalidate continuation;
// unrelated lower-ranked publications cannot starve Work behind the prefix.
async fn scan_guard(
  transaction: &mut Transaction<'_, Postgres>,
  request: &SelectPhasePool,
  cursor: FactoryDigest,
  reservations: &[FactoryDigest],
) -> Result<FactoryDigest, StoreError> {
  let metadata: Vec<u8> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
    "WITH entries AS (SELECT entry.id, entry.run_id, entry.entry FROM factory_phase_pool_entries entry \
       JOIN factory_runs run ON run.id = entry.run_id \
       JOIN factory_phase_pool_entries cursor ON cursor.id = $3 WHERE entry.policy_id = $1 AND {READY_ENTRY_FILTER} AND \
         (entry.rank_one,entry.rank_two,entry.rank_three,entry.work_id,entry.run_id,entry.flow_run_id,entry.cycle_id,entry.node_key,entry.id) <= \
         (cursor.rank_one,cursor.rank_two,cursor.rank_three,cursor.work_id,cursor.run_id,cursor.flow_run_id,cursor.cycle_id,cursor.node_key,cursor.id)), \
     run_ids AS (SELECT run_id FROM entries UNION \
       SELECT (dep->>'run_id')::uuid FROM entries, LATERAL jsonb_array_elements(entry->'input'->'dependencies') dep), \
     observations AS (SELECT jsonb_build_array('entry', encode(entry.id, 'hex'), \
         EXISTS (SELECT 1 FROM factory_review_update_handoffs handoff \
           WHERE handoff.run_id = entry.run_id AND handoff.expires_at > statement_timestamp())) AS fact FROM entries entry UNION ALL \
       SELECT jsonb_build_array('run', run.id, run.version, run.visible, run.state, to_jsonb(current), \
         claim.expires_at > to_timestamp($2::double precision / 1000.0), \
         run.admitted_at <= to_timestamp($2::double precision / 1000.0)) \
       FROM run_ids JOIN factory_runs run ON run.id = run_ids.run_id \
       JOIN factory_run_current current ON current.run_id = run.id \
       LEFT JOIN factory_run_claims claim ON claim.id = current.claim_id) \
     SELECT sha256(convert_to(COALESCE(jsonb_agg(fact ORDER BY fact), '[]'::jsonb)::text, 'UTF8')) FROM observations"
  )))
  .bind(request.policy_digest.as_bytes().as_slice())
  .bind(request.observed_at.unix_millis())
  .bind(cursor.as_bytes().as_slice())
  .fetch_one(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(FactoryDigest::sha256(
    "phase-pool-scan",
    &[
      &metadata,
      &serde_json::to_vec(&(&request.capabilities, reservations)).map_err(|_| invalid())?,
    ],
  ))
}

async fn read_policy(
  transaction: &mut Transaction<'_, Postgres>,
  id: FactoryDigest,
) -> Result<PhasePoolPolicy, StoreError> {
  let Json(policy): Json<PhasePoolPolicy> =
    sqlx::query_scalar("SELECT policy FROM factory_phase_pool_policies WHERE id = $1")
      .bind(id.as_bytes().as_slice())
      .fetch_optional(&mut **transaction)
      .await
      .map_err(unavailable)?
      .ok_or(StoreError::NotFound {
        entity: EntityKind::FactoryRun,
      })?;
  policy.validate().map_err(|_| StoreError::Unavailable)?;
  if policy.digest() != id {
    return Err(StoreError::Unavailable);
  }
  Ok(policy)
}

async fn ordered_entries(
  transaction: &mut Transaction<'_, Postgres>,
  policy: FactoryDigest,
  after: Option<FactoryDigest>,
  limit: u16,
) -> Result<Vec<PhasePoolEntry>, StoreError> {
  let rows: Vec<Json<PhasePoolEntry>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
    "SELECT entry.entry FROM factory_phase_pool_entries entry JOIN factory_runs run ON run.id = entry.run_id \
     LEFT JOIN factory_phase_pool_entries cursor ON cursor.id = $2 \
     WHERE entry.policy_id = $1 AND {READY_ENTRY_FILTER} \
       AND ($2::bytea IS NULL OR (entry.rank_one,entry.rank_two,entry.rank_three,entry.work_id,entry.run_id,entry.flow_run_id,entry.cycle_id,entry.node_key,entry.id) > \
         (cursor.rank_one,cursor.rank_two,cursor.rank_three,cursor.work_id,cursor.run_id,cursor.flow_run_id,cursor.cycle_id,cursor.node_key,cursor.id)) \
     ORDER BY entry.rank_one,entry.rank_two,entry.rank_three,entry.work_id,entry.run_id,entry.flow_run_id,entry.cycle_id,entry.node_key,entry.id LIMIT $3"
  )))
    .bind(policy.as_bytes().as_slice()).bind(after.map(|id| id.as_bytes().to_vec())).bind(i64::from(limit))
    .fetch_all(&mut **transaction).await.map_err(unavailable)?;
  Ok(rows.into_iter().map(|Json(row)| row).collect())
}

fn rank(policy: &PhasePoolPolicy, entry: &PhasePoolEntry) -> [i64; 3] {
  std::array::from_fn(|index| match policy.order[index] {
    PhasePoolOrder::Severity => -(entry.input.severity as i64),
    PhasePoolOrder::ProjectPriority => -i64::from(entry.input.project_priority),
    PhasePoolOrder::Age => entry.admitted_at.unix_millis(),
  })
}

fn invalid() -> StoreError {
  StoreError::InvalidInput {
    operation: StoreOperation::SelectFactoryPhasePool,
    source: StoreInputError::InvalidFactoryPhasePool,
  }
}

pub(super) async fn record_dispatch(
  transaction: &mut Transaction<'_, Postgres>,
  entry: FactoryDigest,
  attempt: NodeAttemptId,
  profile_deadline: Option<Timestamp>,
  observed_at: Timestamp,
) -> Result<(), StoreError> {
  // Sample the database clock only after owning the pending reservation row.
  // The attempt and this admission are committed by the same transaction.
  let updated = sqlx::query(
    "WITH pending AS MATERIALIZED (
       SELECT entry_id FROM factory_phase_pool_active_reservations
       WHERE entry_id = $1 AND NOT dispatched FOR UPDATE
     ), checked AS MATERIALIZED (
       SELECT entry_id, FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT AS checked_at FROM pending
     )
     UPDATE factory_phase_pool_active_reservations active SET dispatched = TRUE, node_attempt_id = $4
     FROM checked WHERE active.entry_id = checked.entry_id
       AND ($2::bigint IS NULL OR GREATEST(checked.checked_at, $3::bigint) < $2)",
  )
  .bind(entry.as_bytes().as_slice())
  .bind(profile_deadline.map(Timestamp::unix_millis))
  .bind(observed_at.unix_millis())
  .bind(attempt.as_uuid())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?
  .rows_affected();
  if updated == 0 {
    return Err(conflict());
  }
  Ok(())
}

/// Reads a retained selection by the exact authoritative claim, without current-policy lookup.
pub(crate) async fn selection_for_claim(
  connection: &mut sqlx::PgConnection,
  run: FactoryRunId,
  claim: FactoryDigest,
) -> Result<Option<PhasePoolSelection>, StoreError> {
  let selection: Option<Json<PhasePoolSelection>> =
    sqlx::query_scalar("SELECT selection FROM factory_phase_pool_selections WHERE run_id=$1 AND claim_id=$2")
      .bind(run.as_uuid())
      .bind(claim.as_bytes().as_slice())
      .fetch_optional(&mut *connection)
      .await
      .map_err(unavailable)?;
  if selection.is_none() {
    // A new current owner resumes the original capacity reservation. No row or
    // claim in the immutable selection is rewritten, and arbitrary claim IDs
    // cannot obtain this fallback.
    let recovered: Option<Json<PhasePoolSelection>> = sqlx::query_scalar(
      "SELECT retained.selection FROM factory_phase_pool_active_reservations active \
       JOIN factory_run_current current ON current.run_id = active.run_id \
       JOIN factory_runs run ON run.id = active.run_id \
       JOIN LATERAL (SELECT selection, claim_id FROM factory_phase_pool_selections WHERE entry_id = active.entry_id LIMIT 1) retained ON true \
       JOIN factory_run_claims original ON original.id = retained.claim_id \
       WHERE active.run_id = $1 AND current.claim_id = $2 AND run.visible \
         AND run.state NOT IN ('cancelled','completed') \
       ORDER BY original.claimed_at DESC, active.entry_id DESC LIMIT 1",
    )
    .bind(run.as_uuid())
    .bind(claim.as_bytes().as_slice())
    .fetch_optional(connection)
    .await
    .map_err(unavailable)?;
    return recovered
      .map(|Json(selection)| {
        if selection.entry.input.run_id == run {
          Ok(selection)
        } else {
          Err(StoreError::Unavailable)
        }
      })
      .transpose();
  }
  selection
    .map(|Json(selection)| {
      if selection.entry.input.run_id == run && selection.run_claim().id == claim {
        Ok(selection)
      } else {
        Err(StoreError::Unavailable)
      }
    })
    .transpose()
}

/// Management pagination never resolves a cursor anchor or scans hidden Run snapshots.
pub(crate) async fn list_phase_ready_entries(
  pool: &PgPool,
  request: octacity_server_store::ListPhaseReadyEntries,
) -> Result<octacity_server_store::PhaseReadyPage, StoreError> {
  use octacity_server_store::{PhaseReadyPage, PhaseReadyPagePosition, ReadVisibilityKind};
  if request.visibility().kind() == ReadVisibilityKind::None {
    return Ok(PhaseReadyPage::default());
  }
  let mut tx = pool.begin().await.map_err(unavailable)?;
  sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
  let visibility = crate::read_visibility::sql_read_visibility(request.visibility().view(), |id| id.as_uuid());
  const MANAGEMENT_SCOPE: &str =
    "($1 OR run.id=ANY($2::uuid[])) AND ($3::uuid IS NULL OR run.project_id=$3) AND entry.policy_id=$4";
  let project = request.project_id().map(|id| id.as_uuid());
  let policy_id = request.policy();
  let total: i64 = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
    "SELECT COUNT(*) FROM factory_phase_pool_entries entry JOIN factory_runs run ON run.id=entry.run_id \
     WHERE {MANAGEMENT_SCOPE} AND {READY_ENTRY_FILTER}"
  )))
  .bind(visibility.all)
  .bind(&visibility.identities)
  .bind(project)
  .bind(policy_id.as_bytes().as_slice())
  .fetch_one(&mut *tx)
  .await
  .map_err(unavailable)?;
  if total == 0 {
    tx.commit().await.map_err(unavailable)?;
    return Ok(PhaseReadyPage::default());
  }
  let policy = read_policy(&mut tx, policy_id).await?;
  let after = request.after();
  let mut rows: Vec<Json<PhasePoolEntry>> = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
    "SELECT entry.entry FROM factory_phase_pool_entries entry JOIN factory_runs run ON run.id=entry.run_id \
     WHERE {MANAGEMENT_SCOPE} AND {READY_ENTRY_FILTER} \
       AND ($5::bigint IS NULL OR (entry.rank_one,entry.rank_two,entry.rank_three,entry.work_id,entry.run_id,entry.flow_run_id,entry.cycle_id,entry.node_key,entry.id)>($5,$6,$7,$8::uuid,$9::uuid,$10::uuid,$11::uuid,$12::text,$13::bytea)) \
     ORDER BY entry.rank_one,entry.rank_two,entry.rank_three,entry.work_id,entry.run_id,entry.flow_run_id,entry.cycle_id,entry.node_key,entry.id LIMIT $14"
  )))
    .bind(visibility.all).bind(&visibility.identities).bind(project).bind(policy_id.as_bytes().as_slice())
    .bind(after.map(|p|p.rank[0])).bind(after.map(|p|p.rank[1])).bind(after.map(|p|p.rank[2]))
    .bind(after.map(|p|p.work_id.as_uuid())).bind(after.map(|p|p.run_id.as_uuid())).bind(after.map(|p|p.flow_run_id.as_uuid())).bind(after.map(|p|p.cycle_id.as_uuid())).bind(after.map(|p|p.node.as_str())).bind(after.map(|p|p.entry_id.as_bytes().to_vec())).bind(i64::from(request.limit())+1).fetch_all(&mut *tx).await.map_err(unavailable)?;
  let more = rows.len() > usize::from(request.limit());
  rows.truncate(usize::from(request.limit()));
  let items = rows.into_iter().map(|Json(entry)| entry).collect::<Vec<_>>();
  // Publication derived every entry under the Run lock. The exact retained Run
  // version above proves that its graph, frozen input, cycle and lifecycle facts
  // have not changed. Discovery needs no history reconstruction or worker locks.
  tx.commit().await.map_err(unavailable)?;
  let next_cursor = more
    .then(|| items.last().map(|entry| PhaseReadyPagePosition::of(&policy, entry)))
    .flatten();
  Ok(PhaseReadyPage {
    total: u64::try_from(total).map_err(|_| StoreError::Unavailable)?,
    items,
    next_cursor,
  })
}

pub(crate) async fn ready_phase_policies(
  pool: &PgPool,
  after: Option<FactoryDigest>,
  limit: u16,
) -> Result<Vec<FactoryDigest>, StoreError> {
  if limit == 0 || limit > MAX_PHASE_POOL_BATCH {
    return Err(invalid());
  }
  let ids: Vec<Vec<u8>> = sqlx::query_scalar(
    "SELECT policy.id FROM factory_phase_pool_policies policy \
     WHERE ($1::bytea IS NULL OR policy.id > $1) AND EXISTS ( \
       SELECT 1 FROM factory_phase_pool_entries entry JOIN factory_runs run ON run.id = entry.run_id \
       WHERE entry.policy_id = policy.id AND run.visible AND run.state NOT IN ('cancelled','completed') \
         AND entry.run_version = run.version AND NOT EXISTS ( \
           SELECT 1 FROM factory_phase_pool_selections selected WHERE selected.run_id = entry.run_id \
             AND selected.flow_run_id = entry.flow_run_id AND selected.cycle_id = entry.cycle_id \
             AND selected.node_key = entry.node_key AND selected.generation = entry.generation)) \
     ORDER BY policy.id LIMIT $2",
  )
  .bind(after.map(|digest| digest.as_bytes().to_vec()))
  .bind(i64::from(limit))
  .fetch_all(pool)
  .await
  .map_err(unavailable)?;
  ids
    .into_iter()
    .map(|bytes| {
      bytes
        .try_into()
        .map(FactoryDigest::from_bytes)
        .map_err(|_| StoreError::Unavailable)
    })
    .collect()
}
