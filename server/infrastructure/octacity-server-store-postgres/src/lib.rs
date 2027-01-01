//! PostgreSQL persistence adapter.
//!
//! Migrations, SQL rows, transaction mechanics, locks, and conversion to the
//! backend-neutral store contract are isolated here.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod artifacts;
mod cicd;
mod database;
mod discovery;
mod factory;
mod input_retention;
mod integrations;
mod issues;
mod migration;
mod mutation;
mod operations;
mod projects;
mod read_visibility;
mod store;
mod telemetry;

use sqlx::{PgPool, postgres::PgPoolOptions};

pub use cicd::builds::ready_queue_notification::ready_job_count;
pub use factory::execution::factory_execution_input::dependency_fetch::DependencyFetchLeaseSweep;
pub use migration::{
  MIGRATOR, MigrationStatus, PREVIOUS_BINARY_SCHEMA_VERSION, current_schema_version, migrate, migration_status,
  run_migrator,
};
pub use operations::log_search::{LogSearchRebuildSummary, PostgresLogSearchIndex};
pub use store::{FactoryCapabilitySource, PostgresAuthoritativeStore, PostgresStore};

/// PostgreSQL notification channel emitted after a ready-queue transaction commits.
pub const READY_JOB_NOTIFICATION_CHANNEL: &str = "octacity_ready_jobs";

/// Enables disconnect polling on Factory pool connections where PostgreSQL supports it.
/// Run transactions apply any fallback locally, preserving shared session settings.
#[must_use]
pub fn factory_pool_options() -> PgPoolOptions {
  PgPoolOptions::new().after_connect(|connection, _| Box::pin(database::configure_factory_connection(connection)))
}

/// Checks that PostgreSQL can execute a trivial query through the pool.
pub async fn health_check(pool: &PgPool) -> bool {
  sqlx::query_scalar::<_, i32>("SELECT 1")
    .fetch_one(pool)
    .await
    .is_ok_and(|value| value == 1)
}
