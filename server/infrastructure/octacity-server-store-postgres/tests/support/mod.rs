use std::{env, str::FromStr as _, sync::Arc};

use octacity_server_job::JobSpecSigner;

use sqlx::{Connection as _, PgConnection, PgPool, postgres::PgConnectOptions};

const DATABASE_URL_ENV: &str = "OCTACITY_POSTGRES_URL";

pub async fn database_time_millis(pool: &PgPool) -> i64 {
  sqlx::query_scalar("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
    .fetch_one(pool)
    .await
    .unwrap()
}

pub async fn future_time_origin(pool: &PgPool) -> i64 {
  // Give a controlled timeline room to run while the database uses its live clock.
  database_time_millis(pool).await + 60_000
}

#[allow(dead_code)]
pub fn project_outbox_append(append: &'static str) -> sqlx::AssertSqlSafe<String> {
  sqlx::AssertSqlSafe(format!(
    "WITH appended AS ({append} RETURNING *) {}",
    include_str!("../../src/factory/execution/factory_run/project_outbox_current.sql")
  ))
}

#[allow(dead_code)]
pub fn test_signer() -> Arc<JobSpecSigner> {
  Arc::new(JobSpecSigner::new("postgres-contract-key", [7; 32]).expect("static signing fixture is valid"))
}

pub struct TestDatabase {
  pub pool: PgPool,
  pub(crate) admin: PgConnection,
  pub(crate) name: String,
}

impl TestDatabase {
  pub async fn empty() -> Self {
    Self::create(None).await
  }

  pub async fn migrated() -> Self {
    let database = Self::empty().await;
    octacity_server_store_postgres::migrate(&database.pool)
      .await
      .expect("migrate empty PostgreSQL database");
    database
  }

  #[allow(dead_code)]
  pub async fn future_times(&self) -> impl Fn(i64) -> octacity_server_domain::Timestamp + use<> {
    let origin = future_time_origin(&self.pool).await;
    move |millis| octacity_server_domain::Timestamp::from_unix_millis(origin + millis).unwrap()
  }

  #[allow(dead_code)]
  pub async fn database_time_millis(&self) -> i64 {
    database_time_millis(&self.pool).await
  }

  #[allow(dead_code)]
  pub async fn wait_for_blocked_backend(&self, pid: i32) {
    use std::time::Duration;

    tokio::time::timeout(Duration::from_secs(5), async {
      loop {
        let waiting: bool = sqlx::query_scalar(
          "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database() AND $1=ANY(pg_blocking_pids(pid)))",
        )
        .bind(pid)
        .fetch_one(&self.pool)
        .await
        .unwrap();
        if waiting {
          break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
      }
    })
    .await
    .expect("the operation must reach the held row lock");
  }

  #[allow(dead_code)]
  pub async fn release_blocker_at(
    &self,
    mut blocker: sqlx::Transaction<'_, sqlx::Postgres>,
    until: i64,
    origin: Option<octacity_server_factory::FactoryRunId>,
  ) -> Result<(), sqlx::Error> {
    let pid: i32 = sqlx::query_scalar("SELECT pg_backend_pid()")
      .fetch_one(&mut *blocker)
      .await
      .unwrap();
    self.wait_for_blocked_backend(pid).await;
    let order = if let Some(origin) = origin {
      sqlx::query("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE NOWAIT")
        .bind(origin.as_uuid())
        .execute(&mut *blocker)
        .await
        .map(|_| ())
    } else {
      Ok(())
    };
    if order.is_err() {
      blocker.rollback().await.unwrap();
      return order;
    }
    sqlx::query("SELECT pg_sleep(GREATEST(0, $1::bigint / 1000.0 - EXTRACT(EPOCH FROM clock_timestamp())))")
      .bind(until)
      .execute(&mut *blocker)
      .await
      .unwrap();
    blocker.commit().await.unwrap();
    Ok(())
  }

  /// Opens the last schema without the runner failure evidence index.
  #[allow(dead_code)]
  pub async fn before_runner_failure_index() -> Self {
    let database = Self::empty().await;
    let migrator = sqlx::migrate::Migrator::with_migrations(
      octacity_server_store_postgres::MIGRATOR
        .iter()
        .filter(|migration| migration.version < 137)
        .cloned()
        .collect(),
    );
    octacity_server_store_postgres::run_migrator(&database.pool, &migrator)
      .await
      .unwrap();
    database
  }

  /// Rehearses the last schema before the frozen legacy Work migration.
  #[allow(dead_code)]
  pub async fn before_issue_backfill() -> Self {
    let database = Self::empty().await;
    let migrator = sqlx::migrate::Migrator::with_migrations(
      octacity_server_store_postgres::MIGRATOR
        .iter()
        .filter(|m| m.version < 93)
        .cloned()
        .collect(),
    );
    octacity_server_store_postgres::run_migrator(&database.pool, &migrator)
      .await
      .unwrap();
    database
  }

  pub async fn cleanup(mut self) {
    self.pool.close().await;
    let drop_database = sqlx::AssertSqlSafe(format!("DROP DATABASE \"{}\" WITH (FORCE)", self.name));
    sqlx::query(drop_database)
      .execute(&mut self.admin)
      .await
      .expect("drop migration database");
  }

  pub(crate) async fn create(template: Option<&str>) -> Self {
    let base_options = base_options();
    let name = database_name("migration");
    let mut admin = PgConnection::connect_with(&base_options)
      .await
      .expect("connect to PostgreSQL administration database");
    // Every identifier is generated locally from a fixed ASCII prefix and a
    // simple UUID, so quoting cannot include attacker-controlled SQL.
    let statement = match template {
      Some(template) => format!("CREATE DATABASE \"{name}\" TEMPLATE \"{template}\""),
      None => format!("CREATE DATABASE \"{name}\""),
    };
    sqlx::query(sqlx::AssertSqlSafe(statement))
      .execute(&mut admin)
      .await
      .expect("create disposable PostgreSQL database");
    let pool = octacity_server_store_postgres::factory_pool_options()
      .connect_with(base_options.database(&name))
      .await
      .expect("connect to disposable PostgreSQL database");
    Self { pool, admin, name }
  }
}

fn base_options() -> PgConnectOptions {
  let base_url = env::var(DATABASE_URL_ENV).expect("OCTACITY_POSTGRES_URL must name a disposable PostgreSQL server");
  PgConnectOptions::from_str(&base_url).expect("invalid OCTACITY_POSTGRES_URL")
}

fn database_name(kind: &str) -> String {
  format!("octacity_{kind}_{}", uuid::Uuid::new_v4().simple())
}

#[allow(dead_code)]
pub mod factory_build;
#[allow(dead_code)]
pub mod factory_configuration;

#[allow(dead_code)]
pub mod evidence;

#[allow(dead_code)]
pub mod protected_input_job;

#[allow(dead_code)]
pub mod authoritative_fixture;
#[allow(dead_code)] // Only historical migration contracts construct these rows.
pub mod legacy_factory_admission;

#[allow(dead_code)] // Shared by Issue persistence and execution upgrade contracts.
pub mod issue_revision;
