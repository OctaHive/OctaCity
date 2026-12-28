use std::sync::LazyLock;

use crate::database::cap_abandoned_lock_wait;
use sqlx::{
  PgPool, SqlSafeStr as _,
  migrate::{MigrateError, Migration, MigrationType, Migrator},
};

/// Historical released schema pinned by the rollback rehearsal.
///
/// Operational rollback restores the pre-upgrade snapshot verified against
/// the specific binary being restored.
pub const PREVIOUS_BINARY_SCHEMA_VERSION: i64 = 46;

/// Ordered embedded forward migrations for the authoritative PostgreSQL store.
pub static MIGRATOR: sqlx::migrate::Migrator = sqlx::migrate!();

// Databases that already built the original index retain its exact historical
// receipt. Newly upgraded databases defer the index until the NUL-safe 0168.
const RUNNER_FAILURE_INDEX_VERSION: i64 = 137;
static ORIGINAL_RUNNER_FAILURE_INDEX: LazyLock<Migration> = LazyLock::new(|| {
  Migration::new(
    RUNNER_FAILURE_INDEX_VERSION,
    "runner failure evidence index".into(),
    MigrationType::Simple,
    include_str!("migration/0137_runner_failure_evidence_index.sql").into_sql_str(),
    false,
  )
});

/// Returns the newest embedded forward-migration version.
pub fn current_schema_version() -> i64 {
  MIGRATOR
    .iter()
    .filter(|migration| !migration.migration_type.is_down_migration())
    .map(|migration| migration.version)
    .max()
    .unwrap_or(0)
}

/// Applies every pending forward migration to one PostgreSQL database.
pub async fn migrate(pool: &PgPool) -> Result<(), MigrateError> {
  match run_migrator(pool, &MIGRATOR).await {
    Err(MigrateError::VersionMismatch(RUNNER_FAILURE_INDEX_VERSION)) => {
      // SQLx found an applied receipt at this version. Let it validate the
      // original checksum on a new session before applying pending migrations.
      let compatible = Migrator::with_migrations(
        MIGRATOR
          .iter()
          .map(|migration| {
            if migration.version == RUNNER_FAILURE_INDEX_VERSION {
              ORIGINAL_RUNNER_FAILURE_INDEX.clone()
            } else {
              migration.clone()
            }
          })
          .collect(),
      );
      run_migrator(pool, &compatible).await?;
    }
    result => result?,
  }
  crate::issues::issue_reporter::recover_publications(pool)
    .await
    .map_err(|_| {
      MigrateError::Execute(sqlx::Error::Protocol(
        "Issue Reporter publication recovery failed".into(),
      ))
    })
}

/// Runs an explicit migration set in a disposable database session.
///
/// SQLx uses a session-level PostgreSQL advisory lock while migrating.
/// The backend polls for client disconnects during statements, including
/// waits for table locks. A bounded lock wait covers servers without that
/// socket-polling support. Shorter configured limits are preserved.
/// Normal server startup should call [`migrate`];
/// this entry point also supports release migration rehearsals.
pub async fn run_migrator(pool: &PgPool, migrator: &Migrator) -> Result<(), MigrateError> {
  let mut connection = pool.acquire().await?;
  connection.close_on_drop();
  cap_abandoned_lock_wait(&mut connection, false).await?;
  migrator.run_direct(None, &mut *connection, false).await
}

/// Read-only compatibility and completion state of database migration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MigrationStatus {
  /// Forward migrations and retained publication recovery are complete.
  Current,
  /// SQL history or its recoverable retained-publication phase is incomplete.
  Pending,
  /// Applied history is dirty, newer, discontinuous, or has a changed checksum.
  Incompatible,
}

/// Inspects migration compatibility without taking the migrator advisory lock.
///
/// Readiness can call this frequently. The comparatively expensive, locking
/// migration path is needed only while schema or publication recovery is pending. Applied
/// migrations must be an exact checksum-matching prefix: a newer, reordered,
/// or gapped history is incompatible with this binary. Version 0137 also
/// accepts the exact receipt from the original runner failure index.
pub async fn migration_status(pool: &PgPool) -> Result<MigrationStatus, sqlx::Error> {
  let table_exists = sqlx::query_scalar::<_, bool>("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
    .fetch_one(pool)
    .await?;
  if !table_exists {
    return Ok(MigrationStatus::Pending);
  }

  let applied = sqlx::query_as::<_, (i64, bool, Vec<u8>)>(
    "SELECT version, success, checksum FROM _sqlx_migrations ORDER BY version",
  )
  .fetch_all(pool)
  .await?;
  if applied.iter().any(|(_, success, _)| !success) {
    return Ok(MigrationStatus::Incompatible);
  }

  let expected: Vec<_> = MIGRATOR
    .iter()
    .filter(|migration| !migration.migration_type.is_down_migration())
    .collect();
  if applied.len() > expected.len() {
    return Ok(MigrationStatus::Incompatible);
  }

  for ((version, _, checksum), migration) in applied.iter().zip(&expected) {
    let original_runner_index =
      *version == RUNNER_FAILURE_INDEX_VERSION && ORIGINAL_RUNNER_FAILURE_INDEX.checksum.as_ref() == checksum;
    if *version != migration.version || (migration.checksum.as_ref() != checksum && !original_runner_index) {
      return Ok(MigrationStatus::Incompatible);
    }
  }

  Ok(
    if applied.len() == expected.len() && !crate::issues::issue_reporter::has_pending_publications(pool).await? {
      MigrationStatus::Current
    } else {
      MigrationStatus::Pending
    },
  )
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn rollback_rehearsal_keeps_its_historical_schema_boundary() {
    assert_eq!(PREVIOUS_BINARY_SCHEMA_VERSION, 46);
    assert!(current_schema_version() > PREVIOUS_BINARY_SCHEMA_VERSION);
  }
}
