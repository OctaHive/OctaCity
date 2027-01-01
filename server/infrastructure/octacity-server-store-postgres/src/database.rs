use octacity_server_domain::{EntityKind, JobId};
use octacity_server_store::{StoreError, StoreInputError, StoreOperation};
use sqlx::{Connection as _, PgConnection, PgPool, Postgres, Transaction, pool::PoolConnection};
use uuid::Uuid;

/// A checkout for operations whose caller can cancel while PostgreSQL is busy.
pub(crate) struct CancellationSafeCheckout {
  connection: PoolConnection<Postgres>,
  reusable: bool,
}

impl CancellationSafeCheckout {
  pub(crate) async fn acquire(pool: &PgPool) -> Result<Self, StoreError> {
    Ok(Self {
      connection: pool.acquire().await.map_err(unavailable)?,
      reusable: false,
    })
  }

  pub(crate) fn try_acquire(pool: &PgPool) -> Result<Self, StoreError> {
    Ok(Self {
      connection: pool.try_acquire().ok_or(StoreError::Unavailable)?,
      reusable: false,
    })
  }

  pub(crate) fn connection(&mut self) -> &mut PgConnection {
    &mut self.connection
  }

  /// Successful operations must finish their statements and any transaction before returning.
  pub(crate) fn finish<T>(mut self, result: Result<T, StoreError>) -> Result<T, StoreError> {
    self.reusable = result.is_ok();
    result
  }
}

const ABANDONED_LOCK_WAIT_MILLIS: i32 = 3_000;

pub(crate) async fn configure_factory_connection(connection: &mut PgConnection) -> Result<(), sqlx::Error> {
  cap_disconnect_polling(connection, false).await.map(|_| ())
}

/// Starts a Run transaction with a local fallback for pools without disconnect polling.
pub(crate) async fn begin_factory_run(
  connection: &mut PgConnection,
  read_only: bool,
) -> Result<Transaction<'_, Postgres>, StoreError> {
  let mode = if read_only {
    " ISOLATION LEVEL REPEATABLE READ READ ONLY"
  } else {
    ""
  };
  // Use one round trip. A shared connection keeps its configured lock timeout on commit or rollback.
  connection
    .begin_with(sqlx::AssertSqlSafe(format!(
      "BEGIN{mode};
       SELECT CASE WHEN COALESCE(current_setting('client_connection_check_interval', true), '0') = '0' THEN
         (SELECT CASE WHEN setting::integer NOT BETWEEN 1 AND {ABANDONED_LOCK_WAIT_MILLIS}
                  THEN pg_catalog.set_config(name, '{ABANDONED_LOCK_WAIT_MILLIS}', true) END
          FROM pg_catalog.pg_settings WHERE name = 'lock_timeout')
       END"
    )))
    .await
    .map_err(unavailable)
}

impl Drop for CancellationSafeCheckout {
  fn drop(&mut self) {
    if !self.reusable {
      // Pool reuse waits for pending SQL before sending a ping. Close a
      // canceled checkout instead so an unrelated borrower can make progress.
      self.connection.close_on_drop();
    }
  }
}

/// Separates the operation result from failure to finish its transaction.
/// A checked-out connection can be reused after either commit or rollback succeeds.
pub(crate) async fn settle_cancellable_transaction<T>(
  transaction: Transaction<'_, Postgres>,
  result: Result<T, StoreError>,
) -> Result<Result<T, StoreError>, StoreError> {
  if result.is_ok() {
    transaction.commit().await.map_err(unavailable)?;
  } else {
    transaction.rollback().await.map_err(unavailable)?;
  }
  Ok(result)
}

/// Starts a transaction that stops holding locks when its checkout is closed.
pub(crate) async fn begin_cancellable(connection: &mut PgConnection) -> Result<Transaction<'_, Postgres>, StoreError> {
  let mut transaction = connection.begin().await.map_err(unavailable)?;
  cap_abandoned_lock_wait(&mut transaction, true)
    .await
    .map_err(unavailable)?;
  Ok(transaction)
}

/// Enables disconnect polling or bounds lock waits on PostgreSQL builds that lack it.
/// The transaction-local form requires an open transaction.
pub(crate) async fn cap_abandoned_lock_wait(
  connection: &mut PgConnection,
  transaction_local: bool,
) -> Result<(), sqlx::Error> {
  let polling = if transaction_local {
    // An unsupported GUC value aborts the current transaction. Contain that
    // error in a savepoint so the caller can still set the lock timeout.
    let mut setup = connection.begin().await?;
    let polling = cap_disconnect_polling(&mut setup, true).await?;
    if polling {
      setup.commit().await?;
    } else {
      setup.rollback().await?;
    }
    polling
  } else {
    cap_disconnect_polling(connection, false).await?
  };
  if !polling {
    cap_timeout(
      connection,
      "lock_timeout",
      ABANDONED_LOCK_WAIT_MILLIS,
      transaction_local,
    )
    .await?;
  }
  Ok(())
}

async fn cap_disconnect_polling(connection: &mut PgConnection, transaction_local: bool) -> Result<bool, sqlx::Error> {
  match cap_timeout(connection, "client_connection_check_interval", 1_000, transaction_local).await {
    Ok(()) => Ok(true),
    // A valid nonzero interval is rejected with invalid_parameter_value on
    // PostgreSQL builds without support for polling disconnected clients.
    Err(error) if error.as_database_error().and_then(|error| error.code()).as_deref() == Some("22023") => Ok(false),
    Err(error) => Err(error),
  }
}

/// Caps a PostgreSQL setting reported in milliseconds. Zero disables its limit.
pub(crate) async fn cap_timeout(
  connection: &mut PgConnection,
  name: &str,
  ceiling_millis: i32,
  transaction_local: bool,
) -> Result<(), sqlx::Error> {
  sqlx::query(
    "SELECT CASE WHEN setting::integer NOT BETWEEN 1 AND $2::integer
            THEN pg_catalog.set_config(name, $2::integer::text, $3) END
     FROM pg_catalog.pg_settings WHERE name = $1",
  )
  .bind(name)
  .bind(ceiling_millis)
  .bind(transaction_local)
  .fetch_one(connection)
  .await?;
  Ok(())
}

pub(crate) fn number(value: u64, operation: StoreOperation) -> Result<i64, StoreError> {
  i64::try_from(value).map_err(|_| StoreError::InvalidInput {
    operation,
    source: StoreInputError::NumericOutOfRange,
  })
}

pub(crate) fn classify(error: sqlx::Error, entity: EntityKind) -> StoreError {
  let sql_state = error.as_database_error().and_then(|error| error.code());
  match sql_state.as_deref() {
    Some("23505") => StoreError::Duplicate { entity },
    Some("23503") => StoreError::NotFound { entity },
    Some("23514" | "23P01") => StoreError::Conflict { entity },
    _ => StoreError::Unavailable,
  }
}

pub(crate) enum NowaitRow<T> {
  Locked(T),
  Missing,
  Contended,
}

pub(crate) fn lock_not_available(error: &sqlx::Error) -> bool {
  error.as_database_error().and_then(|error| error.code()).as_deref() == Some("55P03")
}

/// Distinguishes an expected NOWAIT collision from a missing row or backend failure.
pub(crate) fn nowait_row<T>(result: Result<Option<T>, sqlx::Error>) -> Result<NowaitRow<T>, StoreError> {
  match result {
    Ok(Some(row)) => Ok(NowaitRow::Locked(row)),
    Ok(None) => Ok(NowaitRow::Missing),
    Err(error) if lock_not_available(&error) => Ok(NowaitRow::Contended),
    Err(error) => Err(unavailable(error)),
  }
}

pub(crate) fn unavailable(_: sqlx::Error) -> StoreError {
  StoreError::Unavailable
}

pub(crate) fn job_ids(ids: Vec<Uuid>) -> Result<Vec<JobId>, StoreError> {
  ids
    .into_iter()
    .map(|id| JobId::from_uuid(id).map_err(|_| StoreError::Unavailable))
    .collect()
}
