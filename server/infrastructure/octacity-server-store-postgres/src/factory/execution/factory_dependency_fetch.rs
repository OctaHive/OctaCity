//! Deadline-bound acquisition of the private dependency download lease.
use crate::{
  PostgresStore,
  database::{CancellationSafeCheckout, begin_cancellable, cap_timeout, unavailable},
  input_retention::validate_cleanup_limit,
};
use chrono::{DateTime, Utc};
use octacity_server_store::{FactoryDependencyCacheScope, StoreError};
use sqlx::{Connection as _, PgConnection, PgPool};
use std::time::{Duration, Instant};

// Select a bounded index page before locking any candidate. Keep skipped
// entries in the result so the sweep advances past a busy page.
pub(super) const EXPIRED_DEPENDENCY_FETCH_LEASE_PAGE: &str = "WITH cutoff AS (
     SELECT COALESCE($2::timestamptz,statement_timestamp()) AS scan_through
   ), page AS MATERIALIZED (
     SELECT expires_at,project_id,cache_key,ctid AS lease_tid FROM factory_dependency_fetch_leases
     WHERE expires_at <= (SELECT LEAST(scan_through,statement_timestamp()) FROM cutoff)
       AND (expires_at,project_id,cache_key) > (COALESCE($3::timestamptz,'-infinity'),$4,$5)
     ORDER BY expires_at,project_id,cache_key LIMIT $1
   )
   SELECT page.expires_at,page.project_id,page.cache_key,cutoff.scan_through,locked.ctid::text AS locked_tid
   FROM page CROSS JOIN cutoff LEFT JOIN LATERAL (
     SELECT lease.ctid FROM factory_dependency_fetch_leases lease
     WHERE lease.ctid=page.lease_tid
       AND (lease.project_id,lease.cache_key,lease.expires_at) = (page.project_id,page.cache_key,page.expires_at)
     LIMIT 1 FOR UPDATE SKIP LOCKED
   ) locked ON true
   ORDER BY page.expires_at,page.project_id,page.cache_key";

/// Progress of the independent dependency fetch lease cleanup worker.
#[derive(Default)]
pub struct DependencyFetchLeaseSweep {
  after: Option<LeaseCleanupPosition>,
}

#[derive(sqlx::FromRow)]
struct LeaseCleanupPosition {
  expires_at: DateTime<Utc>,
  project_id: uuid::Uuid,
  cache_key: Vec<u8>,
  scan_through: DateTime<Utc>,
}

#[derive(sqlx::FromRow)]
struct LeaseCleanupCandidate {
  #[sqlx(flatten)]
  position: LeaseCleanupPosition,
  locked_tid: Option<String>,
}

impl PostgresStore {
  /// Deletes expired fetch leases from a bounded index page, skipping busy owners.
  pub async fn expire_factory_dependency_fetch_leases(
    &self,
    sweep: &mut DependencyFetchLeaseSweep,
    limit: u16,
  ) -> Result<(), StoreError> {
    validate_cleanup_limit(limit)?;
    let mut checkout = CancellationSafeCheckout::acquire(self.pool()).await?;
    let next = expire_page(checkout.connection(), sweep.after.as_ref(), limit).await;
    sweep.after = checkout.finish(next)?;
    Ok(())
  }
}

async fn expire_page(
  connection: &mut PgConnection,
  after: Option<&LeaseCleanupPosition>,
  limit: u16,
) -> Result<Option<LeaseCleanupPosition>, StoreError> {
  let mut tx = begin_cancellable(connection).await?;
  let page: Vec<LeaseCleanupCandidate> = sqlx::query_as(EXPIRED_DEPENDENCY_FETCH_LEASE_PAGE)
    .bind(i64::from(limit))
    .bind(after.map(|position| position.scan_through))
    .bind(after.map(|position| position.expires_at))
    .bind(after.map_or_else(uuid::Uuid::nil, |position| position.project_id))
    .bind(after.map_or(&[][..], |position| position.cache_key.as_slice()))
    .fetch_all(&mut *tx)
    .await
    .map_err(unavailable)?;
  let locked: Vec<_> = page
    .iter()
    .filter_map(|candidate| candidate.locked_tid.as_deref())
    .collect();
  if !locked.is_empty() {
    // Send the page in one round trip. PostgreSQL still deletes by scalar TID
    // inside the function, preserving the point plan under a generic query plan.
    sqlx::query("SELECT factory_delete_expired_dependency_fetch_lease(tid) FROM unnest($1::text[]) AS page(tid)")
      .bind(locked)
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
  }
  tx.commit().await.map_err(unavailable)?;
  if page.len() == usize::from(limit) {
    Ok(page.into_iter().last().map(|candidate| candidate.position))
  } else {
    Ok(None)
  }
}

pub(super) async fn acquire(
  pool: &PgPool,
  scope: FactoryDependencyCacheScope,
  owner: uuid::Uuid,
  deadline: Instant,
) -> Result<Option<Instant>, StoreError> {
  if Instant::now() >= deadline {
    return Ok(None);
  }
  let mut checkout = CancellationSafeCheckout::acquire(pool).await?;
  let result = acquire_on(checkout.connection(), scope, owner, deadline).await;
  checkout.finish(result)
}

async fn acquire_on(
  connection: &mut PgConnection,
  scope: FactoryDependencyCacheScope,
  owner: uuid::Uuid,
  deadline: Instant,
) -> Result<Option<Instant>, StoreError> {
  let before_begin = Instant::now();
  if before_begin >= deadline {
    return Ok(None);
  }
  let mut tx = connection.begin().await.map_err(unavailable)?;
  let remaining = deadline.saturating_duration_since(Instant::now());
  let micros = i64::try_from(remaining.as_micros()).map_err(|_| super::conflict())?;
  // The server starts its transaction after this local sample. Anchoring the
  // same lease length here gives callers a cutoff no later than the DB expiry.
  let lease_until = before_begin + Duration::from_micros(micros as u64);
  let timeout_ms = lease_until
    .saturating_duration_since(Instant::now())
    .as_millis()
    .min(i32::MAX as u128) as i32;
  if timeout_ms == 0 {
    tx.rollback().await.map_err(unavailable)?;
    return Ok(None);
  }
  // Bound the backend query even if the request future is canceled. Keep
  // stricter session settings and restore them when the transaction ends.
  cap_timeout(&mut tx, "statement_timeout", timeout_ms, true)
    .await
    .map_err(unavailable)?;
  if Instant::now() >= lease_until {
    tx.rollback().await.map_err(unavailable)?;
    return Ok(None);
  }

  // The transaction timestamp is fixed before the lock wait. A late
  // insertion after a conflicting transaction rolls back stays uncommitted.
  let acquired: Result<Option<bool>, sqlx::Error> = sqlx::query_scalar(
    "INSERT INTO factory_dependency_fetch_leases AS lease (project_id,cache_key,owner,expires_at)
     VALUES ($1,$2,$3,transaction_timestamp() + $4 * INTERVAL '1 microsecond')
     ON CONFLICT (project_id,cache_key) DO UPDATE SET owner=EXCLUDED.owner,expires_at=EXCLUDED.expires_at
     WHERE lease.expires_at <= clock_timestamp()
       AND EXCLUDED.expires_at > clock_timestamp()
     RETURNING expires_at > clock_timestamp()",
  )
  .bind(scope.project_id.as_uuid())
  .bind(scope.key.as_bytes().as_slice())
  .bind(owner)
  .bind(micros)
  .fetch_optional(&mut *tx)
  .await;
  match acquired {
    Ok(Some(true)) if Instant::now() < lease_until => {
      tx.commit().await.map_err(unavailable)?;
      Ok((Instant::now() < lease_until).then_some(lease_until))
    }
    Err(error)
      if !matches!(
        error.as_database_error().and_then(|error| error.code()).as_deref(),
        Some("57014" | "55P03")
      ) =>
    {
      Err(unavailable(error))
    }
    _ => {
      tx.rollback().await.map_err(unavailable)?;
      Ok(None)
    }
  }
}
