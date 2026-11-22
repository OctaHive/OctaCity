use octacity_server_domain::Timestamp;
use octacity_server_domain::{AttemptNumber, JobId};
use octacity_server_store::{LeaseAccess, LeaseFence, StoreError, StoreOperation};
use sha2::{Digest as _, Sha256};
use sqlx::{FromRow, Postgres, Transaction};
use uuid::Uuid;

use crate::database::{number, unavailable};

const CURRENT_STATES: [&str; 3] = ["active", "cancellation_requested", "drain_requested"];

#[derive(FromRow)]
pub(crate) struct LeaseRow {
  pub(crate) job_id: Uuid,
  pub(crate) build_id: Uuid,
  pub(crate) project_id: Uuid,
  pub(crate) attempt_id: Uuid,
  pub(crate) attempt_number: i64,
  pub(crate) registration_id: Uuid,
  pub(crate) agent_id: Uuid,
  pub(crate) epoch: i64,
  fence_hash: Vec<u8>,
  pub(crate) state: String,
  registration_revoked: bool,
  registration_expires_at_millis: i64,
  expired: bool,
  pub(crate) expires_at_millis: i64,
}

pub(crate) async fn load(
  transaction: &mut Transaction<'_, Postgres>,
  access: LeaseAccess,
  operation: StoreOperation,
) -> Result<LeaseRow, StoreError> {
  let epoch = number(access.registration_epoch.get(), operation)?;
  let row: LeaseRow = sqlx::query_as(
    "SELECT lease.job_id, attempt.build_id, build.project_id, job.attempt_id, attempt.attempt_number, \
            registration.id AS registration_id, agent.id AS agent_id, lease.registration_epoch AS epoch, \
            lease.fence_hash, lease.state, \
            registration.revoked_at IS NOT NULL AS registration_revoked, \
            FLOOR(EXTRACT(EPOCH FROM registration.expires_at) * 1000)::BIGINT AS registration_expires_at_millis, \
            lease.expires_at <= now() AS expired, \
            FLOOR(EXTRACT(EPOCH FROM lease.expires_at) * 1000)::BIGINT AS expires_at_millis \
     FROM leases AS lease \
     JOIN jobs AS job ON job.id = lease.job_id \
     JOIN attempts AS attempt ON attempt.id = job.attempt_id \
     JOIN builds AS build ON build.id = attempt.build_id \
     JOIN agent_registrations AS registration ON registration.id = lease.registration_id \
     JOIN agents AS agent ON agent.id = registration.agent_id \
     WHERE lease.id = $1 \
     FOR UPDATE OF lease, job",
  )
  .bind(access.lease_id.as_uuid())
  .fetch_optional(&mut **transaction)
  .await
  .map_err(unavailable)?
  .ok_or(StoreError::Fenced { lease: access.lease_id })?;
  if row.agent_id != access.agent_id.as_uuid() || row.epoch != epoch || row.fence_hash != fence_hash(access.fence) {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  Ok(row)
}

pub(crate) fn require_current(row: &LeaseRow, access: LeaseAccess, observed_at: Timestamp) -> Result<(), StoreError> {
  if row.expired || row.state == "expired" || observed_at.unix_millis() >= row.expires_at_millis {
    return Err(StoreError::Expired { lease: access.lease_id });
  }
  require_assignment_owner(row, access, observed_at)
}

/// Coordinator compensation may finish an undelivered assignment after its
/// time window, but must never complete a Lease already replaced or fenced.
pub(crate) fn require_assignment_owner(
  row: &LeaseRow,
  access: LeaseAccess,
  observed_at: Timestamp,
) -> Result<(), StoreError> {
  if row.registration_revoked || observed_at.unix_millis() >= row.registration_expires_at_millis {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  if !CURRENT_STATES.contains(&row.state.as_str()) {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  Ok(())
}

/// Serializes a fresh assignment-proof mutation with registration revocation.
pub(crate) async fn lock_assignment_registration(
  transaction: &mut Transaction<'_, Postgres>,
  access: LeaseAccess,
) -> Result<(), StoreError> {
  let registration: Option<Uuid> = sqlx::query_scalar(
    "SELECT registration.id FROM agent_registrations registration JOIN leases lease ON lease.registration_id = registration.id \
     WHERE lease.id = $1 FOR UPDATE OF registration",
  ).bind(access.lease_id.as_uuid()).fetch_optional(&mut **transaction).await.map_err(unavailable)?;
  registration
    .ok_or(StoreError::Fenced { lease: access.lease_id })
    .map(|_| ())
}

/// Lease expiry is allowed for a refusal; registration expiry is not. Read live
/// time after the graph locks, since waiting can consume registration validity.
pub(crate) async fn require_assignment_registration(
  transaction: &mut Transaction<'_, Postgres>,
  row: &LeaseRow,
  access: LeaseAccess,
  observed_at: Timestamp,
) -> Result<(), StoreError> {
  let now: i64 = sqlx::query_scalar("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
    .fetch_one(&mut **transaction)
    .await
    .map_err(unavailable)?;
  if row.registration_revoked || now.max(observed_at.unix_millis()) >= row.registration_expires_at_millis {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  Ok(())
}

pub(crate) async fn authorize_tool_action(
  pool: &sqlx::PgPool,
  access: LeaseAccess,
  job_id: JobId,
  attempt: AttemptNumber,
  observed_at: Timestamp,
) -> Result<(), StoreError> {
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  let row = load(&mut transaction, access, StoreOperation::AuthorizeToolAction).await?;
  require_current(&row, access, observed_at)?;
  if row.job_id != job_id.as_uuid() || row.attempt_number != number(attempt.get(), StoreOperation::AuthorizeToolAction)?
  {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  transaction.commit().await.map_err(unavailable)
}

/// Keeps registration revocation and ordinary lease completion serialized with
/// a caller's existing transaction. No independent connection or earlier read
/// can act as the authority for the transaction's external dispatch reservation.
pub(crate) async fn authorize_tool_action_in_transaction(
  transaction: &mut Transaction<'_, Postgres>,
  access: LeaseAccess,
  job_id: JobId,
  attempt: AttemptNumber,
  observed_at: Timestamp,
) -> Result<LeaseRow, StoreError> {
  // Registration operations take the registration before changing its epoch.
  // Acquire that row before lease/job rows and retain every lock until commit.
  let registration: Option<Uuid> = sqlx::query_scalar(
    "SELECT registration.id FROM agent_registrations registration \
     JOIN leases lease ON lease.registration_id=registration.id \
     WHERE lease.id=$1 FOR UPDATE OF registration",
  )
  .bind(access.lease_id.as_uuid())
  .fetch_optional(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if registration.is_none() {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  let row = load(transaction, access, StoreOperation::AuthorizeToolAction).await?;
  require_current(&row, access, observed_at)?;
  // now() is frozen at transaction start. Read live time only after all rows
  // are locked, since waiting on the Run or ordinary Lease can consume the
  // entire ownership window without changing those rows.
  let current_millis: i64 = sqlx::query_scalar("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
    .fetch_one(&mut **transaction)
    .await
    .map_err(unavailable)?;
  if current_millis >= row.expires_at_millis {
    return Err(StoreError::Expired { lease: access.lease_id });
  }
  if current_millis >= row.registration_expires_at_millis {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  if row.state == "cancellation_requested"
    || row.job_id != job_id.as_uuid()
    || row.attempt_number != number(attempt.get(), StoreOperation::AuthorizeToolAction)?
  {
    return Err(StoreError::Fenced { lease: access.lease_id });
  }
  Ok(row)
}

pub(crate) fn fence_hash(fence: LeaseFence) -> Vec<u8> {
  Sha256::digest(fence.expose()).to_vec()
}
