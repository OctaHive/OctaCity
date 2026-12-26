use super::*;
use std::{
  future::Future,
  time::{Duration, Instant},
};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn full_lease_cleanup_page_commits_over_a_delayed_database_connection() {
  use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
  };

  let (database, _, build) = prepared_factory_build(true).await;
  sqlx::query(
    "INSERT INTO factory_dependency_fetch_leases (project_id,cache_key,owner,expires_at)
     SELECT $1,decode(lpad(to_hex(n),64,'0'),'hex'),$2,
       CASE WHEN n <= 100 THEN statement_timestamp() - INTERVAL '1 day'
         ELSE statement_timestamp() + INTERVAL '1 day' END
     FROM generate_series(1,101) n",
  )
  .bind(build.build.project_id.as_uuid())
  .bind(uuid::Uuid::new_v4())
  .execute(&database.pool)
  .await
  .unwrap();
  let options = database.pool.connect_options();
  let upstream = TcpStream::connect((options.get_host(), options.get_port()))
    .await
    .unwrap();
  let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await.unwrap();
  let port = listener.local_addr().unwrap().port();
  let proxy = tokio::spawn(async move {
    let (client, _) = listener.accept().await.unwrap();
    let (mut client_read, mut client_write) = client.into_split();
    let (mut db_read, mut db_write) = upstream.into_split();
    tokio::select! {
      _ = tokio::io::copy(&mut client_read, &mut db_write) => {},
      _ = async {
        let mut buffer = [0; 8192];
        loop {
          let size = db_read.read(&mut buffer).await?;
          if size == 0 { return Ok::<(), std::io::Error>(()); }
          tokio::time::sleep(Duration::from_millis(40)).await;
          client_write.write_all(&buffer[..size]).await?;
        }
      } => {},
    }
  });
  let delayed = sqlx::postgres::PgPoolOptions::new()
    .max_connections(1)
    .connect_with((*options).clone().host("127.0.0.1").port(port))
    .await
    .unwrap();
  let mut sweep = octacity_server_store_postgres::DependencyFetchLeaseSweep::default();
  let cleanup = tokio::time::timeout(
    Duration::from_secs(2),
    PostgresStore::new(delayed.clone()).expire_factory_dependency_fetch_leases(&mut sweep, 100),
  )
  .await;
  proxy.abort();
  let remaining: Vec<i32> = sqlx::query_scalar("SELECT get_byte(cache_key,31) FROM factory_dependency_fetch_leases")
    .fetch_all(&database.pool)
    .await
    .unwrap();
  database.cleanup().await;
  cleanup
    .expect("a full page must fit without a round trip for every lease")
    .unwrap();
  assert_eq!(remaining, [101], "the page must commit and leave the live lease alone");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn lease_cleanup_resumes_across_session_formats_without_losing_microseconds() {
  let (database, _, build) = prepared_factory_build(true).await;
  let connect = async |settings: &'static str| {
    sqlx::postgres::PgPoolOptions::new()
      .max_connections(1)
      .after_connect(move |connection, _| {
        Box::pin(async move { sqlx::raw_sql(settings).execute(connection).await.map(|_| ()) })
      })
      .connect_with((*database.pool.connect_options()).clone())
      .await
      .unwrap()
  };
  let first = connect("SET DateStyle TO 'SQL, DMY'; SET TimeZone TO 'Asia/Kolkata'").await;
  let second = connect("SET DateStyle TO 'ISO, MDY'; SET TimeZone TO 'UTC'").await;
  sqlx::query(
    "INSERT INTO factory_dependency_fetch_leases (project_id,cache_key,owner,expires_at)
     SELECT $1,decode(lpad(to_hex(4-n),64,'0'),'hex'),$2,
       TIMESTAMPTZ '2020-05-31T00:00:00Z' + n * INTERVAL '1 microsecond'
     FROM generate_series(1,3) n",
  )
  .bind(build.build.project_id.as_uuid())
  .bind(uuid::Uuid::new_v4())
  .execute(&database.pool)
  .await
  .unwrap();
  let mut busy = database.pool.begin().await.unwrap();
  sqlx::query("SELECT owner FROM factory_dependency_fetch_leases WHERE get_byte(cache_key,31)=3 FOR UPDATE")
    .execute(&mut *busy)
    .await
    .unwrap();
  let mut sweep = octacity_server_store_postgres::DependencyFetchLeaseSweep::default();
  let initial = tokio::time::timeout(
    Duration::from_secs(2),
    PostgresStore::new(first.clone()).expire_factory_dependency_fetch_leases(&mut sweep, 1),
  )
  .await;
  busy.rollback().await.unwrap();
  initial.expect("the first page must skip its locked lease").unwrap();
  PostgresStore::new(second.clone())
    .expire_factory_dependency_fetch_leases(&mut sweep, 1)
    .await
    .expect("a continuation must be portable between sessions");
  let remaining: Vec<i32> =
    sqlx::query_scalar("SELECT get_byte(cache_key,31) FROM factory_dependency_fetch_leases ORDER BY expires_at")
      .fetch_all(&database.pool)
      .await
      .unwrap();
  assert_eq!(
    remaining,
    [3, 1],
    "the next page must delete only the lease one microsecond later"
  );
  first.close().await;
  second.close().await;
  database.cleanup().await;
}

async fn wait_for_blocked_query(pool: &sqlx::PgPool, query: &str) {
  wait_for_query_lock_state(pool, query, true).await;
}

async fn wait_for_query_lock_state(pool: &sqlx::PgPool, query: &str, expected: bool) {
  tokio::time::timeout(Duration::from_secs(5), async {
    loop {
      let blocked: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM pg_stat_activity WHERE datname=current_database()
         AND wait_event_type='Lock' AND query LIKE $1)",
      )
      .bind(query)
      .fetch_one(pool)
      .await
      .unwrap();
      if blocked == expected {
        break;
      }
      tokio::time::sleep(Duration::from_millis(5)).await;
    }
  })
  .await
  .unwrap_or_else(|_| panic!("the statement must have lock wait state {expected} before the blocker is released"));
}

async fn single_connection_pool(pool: &sqlx::PgPool) -> sqlx::PgPool {
  sqlx::postgres::PgPoolOptions::new()
    .max_connections(1)
    .connect_with((*pool.connect_options()).clone())
    .await
    .unwrap()
}

async fn cancel_blocked_query_and_borrow<T: std::fmt::Debug>(
  observer: &sqlx::PgPool,
  waiting_pool: &sqlx::PgPool,
  query: &str,
  operation: impl Future<Output = T>,
) -> Result<i32, tokio::time::error::Elapsed> {
  {
    let mut operation = std::pin::pin!(operation);
    tokio::select! {
      () = wait_for_blocked_query(observer, query) => {}
      result = &mut operation => panic!("the operation returned before reaching the lock: {result:?}"),
    }
    assert!(
      tokio::time::timeout(Duration::from_millis(10), operation)
        .await
        .is_err()
    );
  }
  tokio::time::timeout(
    Duration::from_secs(1),
    sqlx::query_scalar("SELECT 42").fetch_one(waiting_pool),
  )
  .await
  .map(Result::unwrap)
}

fn dependency_publication(
  build: &AcceptFactoryBuild,
  dependency_cache_key: Option<FactoryDigest>,
) -> PublishFactoryExecutionInputs {
  let input = |media_type: &str, destination: &str| FactoryExecutionInputPublication {
    upload_id: ArtifactUploadId::generate(),
    input: octacity_protocol::ProtectedInputV3 {
      artifact_id: ArtifactId::generate().to_string(),
      size_bytes: 5,
      sha256: FactoryDigest::content_sha256(b"hello").to_string(),
      media_type: media_type.to_owned(),
      destination: destination.to_owned(),
    },
  };
  let mut inputs = vec![
    input(
      FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE,
      "/octacity/protected/environment-inputs.json",
    ),
    input(
      "application/octet-stream",
      "/octacity/protected/environment-dependencies/node-build-inputs/pkg-a.bin",
    ),
  ];
  inputs.sort_by(|left, right| left.input.artifact_id.cmp(&right.input.artifact_id));
  PublishFactoryExecutionInputs {
    intent: build.intent.clone(),
    ownership: build.ownership.clone(),
    published_at: at(12),
    dependency_cache_key,
    dependency_fetch_owner: None,
    inputs,
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn dependency_fetch_lease_is_shared_and_released_by_publication() {
  let (database, first, build) = prepared_factory_build(true).await;
  let second = PostgresStore::new(database.pool.clone());
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"same preparation on two replicas"),
  };
  let owner = uuid::Uuid::new_v4();
  let follower = uuid::Uuid::new_v4();
  let ttl = Duration::from_secs(30);
  assert!(
    first
      .try_acquire_factory_dependency_fetch(scope, owner, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );
  assert!(
    second
      .try_acquire_factory_dependency_fetch(scope, follower, Instant::now() + ttl)
      .await
      .unwrap()
      .is_none()
  );
  second.release_factory_dependency_fetch(scope, follower).await.unwrap();
  assert!(
    second
      .try_acquire_factory_dependency_fetch(scope, follower, Instant::now() + ttl)
      .await
      .unwrap()
      .is_none()
  );

  let mut request = dependency_publication(&build, Some(scope.key));
  request.dependency_fetch_owner = Some(owner);
  first.publish_factory_execution_inputs(request).await.unwrap();
  assert!(
    second
      .try_acquire_factory_dependency_fetch(scope, follower, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );
  let candidates = second
    .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
    .await
    .unwrap();
  assert_eq!(
    candidates.first().unwrap().operation,
    build.intent.operation_id().unwrap()
  );
  sqlx::query("UPDATE factory_dependency_fetch_leases SET expires_at=clock_timestamp() WHERE project_id=$1")
    .bind(scope.project_id.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  assert!(
    first
      .try_acquire_factory_dependency_fetch(scope, owner, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );
  second.release_factory_dependency_fetch(scope, follower).await.unwrap();
  assert!(
    second
      .try_acquire_factory_dependency_fetch(scope, follower, Instant::now() + ttl)
      .await
      .unwrap()
      .is_none()
  );
  first.release_factory_dependency_fetch(scope, owner).await.unwrap();
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn a_blocked_fetch_cannot_acquire_a_lease_after_its_preparation_deadline() {
  let (database, store, build) = prepared_factory_build(true).await;
  for existing_lease in [true, false] {
    let scope = FactoryDependencyCacheScope {
      project_id: build.build.project_id,
      key: FactoryDigest::content_sha256(&[u8::from(existing_lease)]),
    };
    let previous = uuid::Uuid::new_v4();
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query(
      "INSERT INTO factory_dependency_fetch_leases (project_id,cache_key,owner,expires_at)
       VALUES ($1,$2,$3,clock_timestamp())",
    )
    .bind(scope.project_id.as_uuid())
    .bind(scope.key.as_bytes().as_slice())
    .bind(previous)
    .execute(&mut *blocker)
    .await
    .unwrap();
    if existing_lease {
      blocker.commit().await.unwrap();
      blocker = database.pool.begin().await.unwrap();
      sqlx::query("SELECT owner FROM factory_dependency_fetch_leases WHERE project_id=$1 AND cache_key=$2 FOR UPDATE")
        .bind(scope.project_id.as_uuid())
        .bind(scope.key.as_bytes().as_slice())
        .fetch_one(&mut *blocker)
        .await
        .unwrap();
    }

    let budget = Duration::from_millis(200);
    let waiting = {
      let replica = store.clone();
      tokio::spawn(async move {
        replica
          .try_acquire_factory_dependency_fetch(scope, uuid::Uuid::new_v4(), Instant::now() + budget)
          .await
          .unwrap()
      })
    };
    wait_for_blocked_query(&database.pool, "INSERT INTO factory_dependency_fetch_leases AS lease%").await;
    tokio::time::sleep(budget).await;
    blocker.rollback().await.unwrap();
    assert!(
      waiting.await.unwrap().is_none(),
      "an expired contender must never own the fetch lease"
    );
    assert!(
      store
        .try_acquire_factory_dependency_fetch(scope, previous, Instant::now() + Duration::from_secs(30))
        .await
        .unwrap()
        .is_some(),
      "the expired contender must leave the lease available"
    );
  }
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn timing_out_a_fetch_leaves_the_pool_available_while_the_lease_is_locked() {
  let (database, store, build) = prepared_factory_build(true).await;
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"lease contention must not pin the connection pool"),
  };
  let held_by = uuid::Uuid::new_v4();
  assert!(
    store
      .try_acquire_factory_dependency_fetch(scope, held_by, Instant::now() + Duration::from_secs(30))
      .await
      .unwrap()
      .is_some()
  );
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT owner FROM factory_dependency_fetch_leases WHERE project_id=$1 AND cache_key=$2 FOR UPDATE")
    .bind(scope.project_id.as_uuid())
    .bind(scope.key.as_bytes().as_slice())
    .fetch_one(&mut *blocker)
    .await
    .unwrap();

  let waiting_pool = single_connection_pool(&database.pool).await;
  let replica = PostgresStore::new(waiting_pool.clone());
  let borrower = cancel_blocked_query_and_borrow(
    &database.pool,
    &waiting_pool,
    "INSERT INTO factory_dependency_fetch_leases AS lease%",
    replica.try_acquire_factory_dependency_fetch(scope, uuid::Uuid::new_v4(), Instant::now() + Duration::from_secs(10)),
  )
  .await;
  blocker.rollback().await.unwrap();
  waiting_pool.close().await;
  database.cleanup().await;

  assert_eq!(
    borrower.expect("an unrelated borrower must not wait for the lease lock"),
    42
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn timing_out_a_release_leaves_the_pool_available_while_the_lease_is_locked() {
  let (database, store, build) = prepared_factory_build(true).await;
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"blocked lease release"),
  };
  let owner = uuid::Uuid::new_v4();
  let ttl = Duration::from_secs(30);
  assert!(
    store
      .try_acquire_factory_dependency_fetch(scope, owner, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT owner FROM factory_dependency_fetch_leases WHERE project_id=$1 AND cache_key=$2 FOR UPDATE")
    .bind(scope.project_id.as_uuid())
    .bind(scope.key.as_bytes().as_slice())
    .fetch_one(&mut *blocker)
    .await
    .unwrap();

  let waiting_pool = single_connection_pool(&database.pool).await;
  let replica = PostgresStore::new(waiting_pool.clone());
  let borrower = cancel_blocked_query_and_borrow(
    &database.pool,
    &waiting_pool,
    "%DELETE FROM factory_dependency_fetch_leases WHERE project_id=%",
    replica.release_factory_dependency_fetch(scope, owner),
  )
  .await;
  wait_for_query_lock_state(
    &database.pool,
    "%DELETE FROM factory_dependency_fetch_leases WHERE project_id=%",
    false,
  )
  .await;
  blocker.rollback().await.unwrap();
  assert!(
    store
      .try_acquire_factory_dependency_fetch(scope, uuid::Uuid::new_v4(), Instant::now() + ttl)
      .await
      .unwrap()
      .is_none()
  );
  waiting_pool.close().await;
  database.cleanup().await;
  assert_eq!(
    borrower.expect("an unrelated borrower must not wait for the release lock"),
    42
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn timing_out_write_authorization_leaves_the_pool_available_while_the_run_is_locked() {
  let (database, store, build) = prepared_factory_build(true).await;
  let request = dependency_publication(&build, None);
  let artifact = request.inputs[0].input.artifact_id.parse().unwrap();
  store.reserve_factory_execution_inputs(request.clone()).await.unwrap();
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE")
    .bind(build.intent.input().factory_run_id().as_uuid())
    .fetch_one(&mut *blocker)
    .await
    .unwrap();

  let waiting_pool = single_connection_pool(&database.pool).await;
  let replica = PostgresStore::new(waiting_pool.clone());
  let borrower = cancel_blocked_query_and_borrow(
    &database.pool,
    &waiting_pool,
    "SELECT id FROM factory_runs WHERE id=%FOR UPDATE%",
    replica.authorize_factory_execution_input_write(&request, artifact),
  )
  .await;
  blocker.rollback().await.unwrap();
  waiting_pool.close().await;
  assert_eq!(
    store
      .authorize_factory_execution_input_write(&request, artifact)
      .await
      .unwrap(),
    octacity_server_store::FactoryExecutionInputDisposition::Pending
  );
  database.cleanup().await;
  assert_eq!(
    borrower.expect("an unrelated borrower must not wait for write authorization"),
    42
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn timing_out_cache_invalidation_leaves_the_pool_available_while_the_manifest_is_locked() {
  let (database, store, build) = prepared_factory_build(true).await;
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"blocked cache invalidation"),
  };
  let operation = build.intent.operation_id().unwrap();
  store
    .publish_factory_execution_inputs(dependency_publication(&build, Some(scope.key)))
    .await
    .unwrap();
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT operation_id FROM factory_execution_input_manifests WHERE operation_id=$1 FOR UPDATE")
    .bind(operation.as_bytes().as_slice())
    .fetch_one(&mut *blocker)
    .await
    .unwrap();

  let waiting_pool = single_connection_pool(&database.pool).await;
  let replica = PostgresStore::new(waiting_pool.clone());
  let borrower = cancel_blocked_query_and_borrow(
    &database.pool,
    &waiting_pool,
    "UPDATE factory_execution_input_manifests%dependency_cache_key=NULL%",
    replica.forget_factory_dependency_cache_candidate(scope, operation),
  )
  .await;
  wait_for_query_lock_state(
    &database.pool,
    "UPDATE factory_execution_input_manifests%dependency_cache_key=NULL%",
    false,
  )
  .await;
  blocker.rollback().await.unwrap();
  waiting_pool.close().await;
  assert_eq!(
    store
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .len(),
    1
  );
  store
    .forget_factory_dependency_cache_candidate(scope, operation)
    .await
    .unwrap();
  assert!(
    store
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );
  assert!(
    store
      .published_factory_environment_input(operation)
      .await
      .unwrap()
      .is_some()
  );
  database.cleanup().await;
  assert_eq!(
    borrower.expect("an unrelated borrower must not wait for invalidation"),
    42
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn timing_out_a_publication_leaves_the_pool_available_while_the_revision_is_locked() {
  let (database, store, build) = prepared_factory_build(true).await;
  let key = FactoryDigest::content_sha256(b"blocked dependency cache publication");
  let request = dependency_publication(&build, Some(key));
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key,
  };
  let mut blocker = database.pool.begin().await.unwrap();
  sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended('octacity.factory.dependency-publication:' || $1::uuid::text || ':' || encode($2,'hex'), 0))")
    .bind(scope.project_id.as_uuid())
    .bind(scope.key.as_bytes().as_slice())
    .execute(&mut *blocker)
    .await
    .unwrap();

  let waiting_pool = single_connection_pool(&database.pool).await;
  let replica = PostgresStore::new(waiting_pool.clone());
  let borrower = cancel_blocked_query_and_borrow(
    &database.pool,
    &waiting_pool,
    "%WITH locked AS MATERIALIZED%pg_advisory_xact_lock%",
    replica.publish_factory_execution_inputs(request.clone()),
  )
  .await;
  let run = build.intent.input().factory_run_id();
  let run_released = tokio::time::timeout(
    Duration::from_secs(5),
    sqlx::query_scalar::<_, uuid::Uuid>("SELECT id FROM factory_runs WHERE id=$1 FOR UPDATE")
      .bind(run.as_uuid())
      .fetch_one(&database.pool),
  )
  .await;
  blocker.rollback().await.unwrap();
  waiting_pool.close().await;
  assert!(
    store
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );
  store.publish_factory_execution_inputs(request).await.unwrap();
  assert_eq!(
    store
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .len(),
    1
  );
  database.cleanup().await;
  assert_eq!(
    borrower.expect("an unrelated borrower must not wait for the revision lock"),
    42
  );
  assert_eq!(
    run_released
      .expect("the canceled publication must release the Run before the revision lock is released")
      .unwrap(),
    run.as_uuid()
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn cache_hit_publication_preserves_another_replicas_fetch_lease() {
  let (database, store, build) = prepared_factory_build(true).await;
  let replica = PostgresStore::new(database.pool.clone());
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"warm replica publishes during another cold fetch"),
  };
  let owner = uuid::Uuid::new_v4();
  let next = uuid::Uuid::new_v4();
  let ttl = Duration::from_secs(30);
  assert!(
    store
      .try_acquire_factory_dependency_fetch(scope, owner, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );
  replica
    .publish_factory_execution_inputs(dependency_publication(&build, Some(scope.key)))
    .await
    .unwrap();
  assert_eq!(
    replica
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .len(),
    1
  );
  let acquired_while_owned = replica
    .try_acquire_factory_dependency_fetch(scope, next, Instant::now() + ttl)
    .await
    .unwrap();
  database.cleanup().await;
  assert!(
    acquired_while_owned.is_none(),
    "a cache hit must not release another replica's active fetch"
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn late_publication_cannot_release_a_replacement_fetch_lease() {
  let (database, store, build) = prepared_factory_build(true).await;
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"expired fetch publishes after another replica acquired"),
  };
  let previous = uuid::Uuid::new_v4();
  let current = uuid::Uuid::new_v4();
  let ttl = Duration::from_secs(30);
  assert!(
    store
      .try_acquire_factory_dependency_fetch(scope, previous, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );
  sqlx::query("UPDATE factory_dependency_fetch_leases SET expires_at=clock_timestamp() WHERE project_id=$1")
    .bind(scope.project_id.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  assert!(
    store
      .try_acquire_factory_dependency_fetch(scope, current, Instant::now() + ttl)
      .await
      .unwrap()
      .is_some()
  );

  let mut request = dependency_publication(&build, Some(scope.key));
  request.dependency_fetch_owner = Some(previous);
  store.publish_factory_execution_inputs(request).await.unwrap();
  let stolen = store
    .try_acquire_factory_dependency_fetch(scope, previous, Instant::now() + ttl)
    .await
    .unwrap();
  database.cleanup().await;
  assert!(stolen.is_none(), "an older fetch owner cannot release its replacement");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn cleanup_preserves_the_published_environment_of_a_visible_legacy_run() {
  let (database, store, build) = prepared_factory_build(true).await;
  let request = dependency_publication(&build, None);
  let deadline = build.intent.node().deadline();
  store.reserve_factory_execution_inputs(request.clone()).await.unwrap();
  let candidates = store.expired_factory_execution_inputs(deadline, 10).await.unwrap();
  assert_eq!(candidates.len(), 2);
  store.publish_factory_execution_inputs(request.clone()).await.unwrap();

  let restarted = Arc::new(PostgresStore::new(database.pool.clone()));
  for candidate in &candidates {
    assert!(
      restarted
        .begin_factory_execution_input_deletion(candidate, deadline, FactoryExecutionInputRetentionScope::Compiler)
        .await
        .unwrap()
        .is_none()
    );
  }
  let cleanup =
    FactoryExecutionInputRetentionWorker::new(restarted.clone(), protected_input_transfer::retention_bytes());
  assert_eq!(
    cleanup
      .run_once(deadline, at(deadline.unix_millis() + 1), 10)
      .await
      .unwrap(),
    0
  );
  let operation = build.intent.operation_id().unwrap();
  assert!(
    restarted
      .published_factory_environment_input(operation)
      .await
      .unwrap()
      .is_some()
  );
  for entry in &request.inputs {
    let artifact = entry.input.artifact_id.parse().unwrap();
    assert!(restarted.published_execution_input(artifact).await.is_ok());
  }

  hide_factory_run_for_retention(
    &database.pool,
    &restarted,
    build.intent.input().factory_run_id(),
    deadline,
  )
  .await;
  assert_eq!(
    cleanup
      .run_once(deadline, at(deadline.unix_millis() + 1), 10)
      .await
      .unwrap(),
    2
  );
  assert!(
    restarted
      .published_factory_environment_input(operation)
      .await
      .unwrap()
      .is_none()
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn cleanup_claim_prevents_late_publication_and_survives_restart() {
  let (database, store, build) = prepared_factory_build(true).await;
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"cleanup and publication cannot both win"),
  };
  let request = dependency_publication(&build, Some(scope.key));
  store.reserve_factory_execution_inputs(request.clone()).await.unwrap();
  let deadline = build.intent.node().deadline();
  let inputs = store.expired_factory_execution_inputs(deadline, 10).await.unwrap();
  assert_eq!(inputs.len(), 2);
  assert!(
    store
      .begin_factory_execution_input_deletion(&inputs[0], deadline, FactoryExecutionInputRetentionScope::Compiler)
      .await
      .unwrap()
      .is_some()
  );

  let restarted = Arc::new(PostgresStore::new(database.pool.clone()));
  assert!(
    restarted
      .publish_factory_execution_inputs(request.clone())
      .await
      .is_err()
  );
  assert!(
    restarted
      .authorize_factory_execution_input_write(&request, inputs[1].artifact_id)
      .await
      .is_err()
  );
  assert!(
    restarted
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );
  let cleanup = FactoryExecutionInputRetentionWorker::new(restarted, protected_input_transfer::retention_bytes());
  assert_eq!(
    cleanup
      .run_once(deadline, at(deadline.unix_millis() + 1), 10)
      .await
      .unwrap(),
    2
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn only_the_owning_project_can_recover_or_forget_a_complete_dependency_hint() {
  let (database, store, build) = prepared_factory_build(true).await;
  let scope = FactoryDependencyCacheScope {
    project_id: build.build.project_id,
    key: FactoryDigest::content_sha256(b"reviewed preparation"),
  };
  let other_project = FactoryDependencyCacheScope {
    project_id: ProjectId::generate(),
    ..scope
  };
  let request = dependency_publication(&build, Some(scope.key));
  store.reserve_factory_execution_inputs(request.clone()).await.unwrap();
  assert!(
    store
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );
  store.publish_factory_execution_inputs(request.clone()).await.unwrap();

  let restarted = Arc::new(PostgresStore::new(database.pool.clone()));
  let operation = build.intent.operation_id().unwrap();
  let retained = restarted
    .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
    .await
    .unwrap();
  assert_eq!(retained.len(), 1);
  assert_eq!(retained[0].operation, operation);
  assert!(
    restarted
      .factory_dependency_cache_candidates(other_project, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );
  assert!(
    restarted
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::After(retained[0].revision))
      .await
      .unwrap()
      .is_empty(),
    "a waiter can skip a copy without invalidating the shared hint"
  );
  restarted
    .forget_factory_dependency_cache_candidate(other_project, operation)
    .await
    .unwrap();
  assert_eq!(
    restarted
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap(),
    retained
  );
  restarted
    .forget_factory_dependency_cache_candidate(scope, operation)
    .await
    .unwrap();
  assert!(
    restarted
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );

  let cleanup =
    FactoryExecutionInputRetentionWorker::new(restarted.clone(), protected_input_transfer::retention_bytes());
  assert_eq!(
    cleanup
      .run_once(
        build.intent.node().deadline(),
        at(build.intent.node().deadline().unix_millis() + 1),
        10
      )
      .await
      .unwrap(),
    0
  );
  for entry in &request.inputs {
    let artifact = entry.input.artifact_id.parse().unwrap();
    assert!(
      restarted
        .published_factory_dependency(operation, artifact)
        .await
        .unwrap()
        .is_some()
    );
  }
  // An exact replay cannot resurrect a hint that another preparation forgot.
  restarted.publish_factory_execution_inputs(request).await.unwrap();
  assert!(
    restarted
      .factory_dependency_cache_candidates(scope, FactoryDependencyCachePage::History(None))
      .await
      .unwrap()
      .is_empty()
  );
  database.cleanup().await;
}
