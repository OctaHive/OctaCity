use super::*;
use octacity_server_store::*;

fn visited_rework_intents(plan: &serde_json::Value) -> f64 {
  let rows = |key| plan[key].as_f64().unwrap_or_default();
  let visited = if plan["Relation Name"] == "delivery_pr_rework_intents" {
    (rows("Actual Rows") + rows("Rows Removed by Filter") + rows("Rows Removed by Index Recheck"))
      * rows("Actual Loops")
  } else {
    0.0
  };
  visited
    + plan["Plans"]
      .as_array()
      .into_iter()
      .flatten()
      .map(visited_rework_intents)
      .sum::<f64>()
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn publication_history_seeks_by_run_grant_and_cursor() {
  let database = TestDatabase::empty().await;
  let mut tx = database.pool.begin().await.unwrap();
  sqlx::raw_sql("CREATE TABLE delivery_pr_rework_intents (monitor_id bigint, run_id uuid PRIMARY KEY,
      publication_attempt_id uuid, published_at_millis bigint, admitted_at timestamptz, run_visible bool);
    CREATE INDEX delivery_pr_rework_publication ON delivery_pr_rework_intents
      (monitor_id, published_at_millis DESC, admitted_at DESC, run_id DESC)
      WHERE run_visible AND publication_attempt_id IS NOT NULL;
    CREATE TABLE factory_runs (id uuid PRIMARY KEY, visible bool);
    INSERT INTO factory_runs SELECT lpad(n::text,32,'0')::uuid,true FROM generate_series(1,4096) n;
    INSERT INTO delivery_pr_rework_intents SELECT 1,lpad(n::text,32,'0')::uuid,lpad(n::text,32,'0')::uuid,n,to_timestamp(n),true FROM generate_series(1,4096) n;
    ANALYZE; SET LOCAL plan_cache_mode=force_generic_plan;")
    .execute(&mut *tx).await.unwrap();
  const PAGE: &str = concat!(
    "SELECT candidate.run_id FROM (VALUES (1::bigint)) m(id)
     CROSS JOIN (SELECT $1::uuid[] AS visible_run_ids,$2::uuid AS before_publication,$3::bigint AS publication_limit) bounds
     CROSS JOIN LATERAL (", include_str!("../../src/issues/issue_pr_publication_candidates.sql"), ") candidate
     ORDER BY candidate.published_at_millis DESC,candidate.admitted_at DESC,candidate.run_id DESC"
  );
  let uuid = |n| format!("{n:032}").parse::<uuid::Uuid>().unwrap();
  let prepare = format!("PREPARE issue_pr_plan(uuid[],uuid,bigint) AS {PAGE}");
  sqlx::raw_sql(sqlx::AssertSqlSafe(prepare.as_str()))
    .execute(&mut *tx)
    .await
    .unwrap();
  for (grant, before, expected, limit, arguments) in [
    (
      Some(vec![uuid(1)]),
      None,
      vec![uuid(1)],
      1_i64,
      "ARRAY['00000000-0000-0000-0000-000000000001']::uuid[],NULL,1",
    ),
    (
      None,
      Some(uuid(2048)),
      (2016..2048).rev().map(uuid).collect(),
      32_i64,
      "NULL,'00000000-0000-0000-0000-000000002048',32",
    ),
  ] {
    let rows: Vec<uuid::Uuid> = sqlx::query_scalar(PAGE)
      .bind(&grant)
      .bind(before)
      .bind(limit)
      .fetch_all(&mut *tx)
      .await
      .unwrap();
    assert_eq!(rows, expected);
    let explain = format!("EXPLAIN (ANALYZE,FORMAT JSON,TIMING OFF) EXECUTE issue_pr_plan({arguments})");
    let plan: sqlx::types::Json<serde_json::Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(explain.as_str()))
      .fetch_one(&mut *tx)
      .await
      .unwrap();
    let visited = visited_rework_intents(&plan[0]["Plan"]);
    assert!(
      visited <= limit as f64 + 4.0,
      "publication lookup inspected {visited} intents for a window of {limit}"
    );
  }
  tx.rollback().await.unwrap();
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn recent_pr_runs_seek_history_and_keep_the_active_run_first() {
  let database = TestDatabase::empty().await;
  let mut tx = database.pool.begin().await.unwrap();
  sqlx::raw_sql(
    "CREATE TABLE delivery_pr_monitors (id bigint PRIMARY KEY, project_id bigint, issue_id bigint);
     CREATE TABLE factory_runs (id uuid PRIMARY KEY, state text, visible boolean, admitted_at timestamptz NOT NULL, hidden_at timestamptz);
     CREATE TABLE issue_work_associations (run_id uuid PRIMARY KEY, project_id bigint, issue_id bigint, document jsonb);
     CREATE TABLE factory_execution_input_manifests (
       operation_id bytea PRIMARY KEY, run_id uuid, dependency_cache_key bytea,
       cleanup_due_at_millis bigint, cleanup_started boolean, expires_at_millis bigint
     );
     CREATE TABLE factory_execution_inputs (operation_id bytea, deleted_at_millis bigint);
     INSERT INTO delivery_pr_monitors VALUES (1, 21, 42), (2, 22, 43);
     INSERT INTO factory_runs
       SELECT lpad(n::text, 32, '0')::uuid, CASE WHEN n = 1 THEN 'stopped' ELSE 'completed' END,
         n <> 4096, to_timestamp(LEAST(n, 4094))
       FROM generate_series(1, 8192) n;
     INSERT INTO issue_work_associations
       SELECT id, CASE WHEN ord > 4096 THEN 22 ELSE 21 END, CASE WHEN ord > 4096 THEN 43 ELSE 42 END, to_jsonb(ord)
       FROM (SELECT id, row_number() OVER (ORDER BY id) AS ord FROM factory_runs) runs;
     INSERT INTO factory_execution_input_manifests
       SELECT int8send(n),lpad(n::text,32,'0')::uuid,sha256(int8send(n)),NULL,false,17 FROM (VALUES (1),(4097)) AS run(n);
     INSERT INTO factory_execution_inputs SELECT operation_id,NULL FROM factory_execution_input_manifests;",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  sqlx::raw_sql(include_str!("../../migrations/0143_delivery_pr_rework_admissions.sql"))
    .execute(&mut *tx)
    .await
    .unwrap();
  sqlx::raw_sql(
    "INSERT INTO delivery_pr_rework_intents
       SELECT CASE WHEN ord > 4096 THEN 2 ELSE 1 END, sha256(int8send(ord)), id, '{}'::jsonb, ord = 1
       FROM (SELECT id, row_number() OVER (ORDER BY id) AS ord FROM factory_runs) runs;
     ANALYZE delivery_pr_monitors; ANALYZE delivery_pr_rework_intents;
     ANALYZE factory_runs; ANALYZE issue_work_associations;",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  sqlx::raw_sql(include_str!("../../migrations/0155_delivery_pr_rework_history.sql"))
    .execute(&mut *tx)
    .await
    .unwrap();
  sqlx::raw_sql(include_str!(
    "../../migrations/0156_delivery_pr_rework_visible_history.sql"
  ))
  .execute(&mut *tx)
  .await
  .unwrap();
  // An old writer still omits admitted_at, including when completing a rolling update.
  sqlx::raw_sql(
    "DELETE FROM delivery_pr_rework_intents WHERE run_id=lpad('4095', 32, '0')::uuid;
     INSERT INTO delivery_pr_rework_intents (monitor_id, digest, run_id, intent, active)
     VALUES (1, sha256(int8send(4095)), lpad('4095', 32, '0')::uuid, '{}'::jsonb, false);
     ANALYZE delivery_pr_rework_intents;",
  )
  .execute(&mut *tx)
  .await
  .unwrap();
  const PAGE: &str = concat!(
    "SELECT recent.document FROM delivery_pr_monitors m
     CROSS JOIN (VALUES ($2::bigint, NULL::uuid[],NULL::uuid)) bounds(history_limit, visible_run_ids, before_history)
     CROSS JOIN LATERAL (",
    include_str!("../../src/issues/issue_pr_recent_runs.sql"),
    ") recent WHERE m.id = $1
    ORDER BY recent.active DESC, recent.admitted_at DESC, recent.run_id DESC"
  );
  let page_plan = format!("EXPLAIN (ANALYZE, FORMAT JSON, TIMING OFF) {PAGE}");
  sqlx::query("SET LOCAL plan_cache_mode = force_generic_plan")
    .execute(&mut *tx)
    .await
    .unwrap();
  for (change, expected) in [
    (None, &[1, 4095, 4094][..]),
    (
      Some("UPDATE factory_runs SET state='completed' WHERE id=lpad('1', 32, '0')::uuid"),
      &[4095, 4094, 4093],
    ),
    (None, &[]),
  ] {
    if expected.is_empty() {
      let runs: Vec<uuid::Uuid> =
        sqlx::query_scalar("SELECT id FROM factory_runs WHERE id <= lpad('4096', 32, '0')::uuid")
          .fetch_all(&mut *tx)
          .await
          .unwrap();
      sqlx::query(include_str!("../../src/factory/execution/factory_hide_run.sql"))
        .bind(10_i64)
        .bind(runs)
        .execute(&mut *tx)
        .await
        .unwrap();
      let cleanup: Vec<(bool, Option<i64>)> = sqlx::query_as(
        "SELECT dependency_cache_key IS NOT NULL,cleanup_due_at_millis FROM factory_execution_input_manifests ORDER BY run_id",
      )
      .fetch_all(&mut *tx)
      .await
      .unwrap();
      assert_eq!(cleanup, [(false, Some(17)), (true, None)]);
    }
    if let Some(change) = change {
      sqlx::query(change).execute(&mut *tx).await.unwrap();
    }
    for limit in [1_i64, 3] {
      let plan: sqlx::types::Json<serde_json::Value> = sqlx::query_scalar(sqlx::AssertSqlSafe(page_plan.as_str()))
        .bind(1_i64)
        .bind(limit)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
      let visited = visited_rework_intents(&plan[0]["Plan"]);
      assert!(
        visited <= 12.0,
        "recent Run read inspected {visited} intents for {limit} results"
      );
      let rows: Vec<sqlx::types::Json<i64>> = sqlx::query_scalar(PAGE)
        .bind(1_i64)
        .bind(limit)
        .fetch_all(&mut *tx)
        .await
        .unwrap();
      assert_eq!(
        rows.into_iter().map(|row| row.0).collect::<Vec<_>>(),
        expected[..expected.len().min(limit as usize)]
      );
    }
  }
  tx.rollback().await.unwrap();
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn delivery_pr_monitor_enrollment_and_poll_lease_survive_restart() {
  use octacity_server_domain::RepositoryId;
  use octacity_server_factory::{
    CandidateSubject, ExactSubject, FactoryConfigurationId, FactoryConfigurationRef, FactoryConfigurationVersion,
    FactoryDigest, FactoryRunId, WorkEnvelopeId,
  };

  let database = TestDatabase::migrated().await;
  let at = database.future_times().await;
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "monitor-issue")))
    .await
    .unwrap()
    .issue;
  let scope = management_mutation(()).audit().security_scope().clone();
  let configuration = FactoryConfigurationRef::new(
    FactoryConfigurationId::generate(),
    FactoryConfigurationVersion::INITIAL,
    project.id,
    FactoryDigest::from_bytes([32; 32]),
  );
  assert!(
    store
      .pr_monitor_sources(&scope, &configuration, FactoryDigest::from_bytes([32; 32]), None, 1)
      .await
      .unwrap()
      .is_empty()
  );
  let mut request = attach(&issue, "confirmed-delivery", "42");
  let manual = store
    .attach_issue_code_review(management_mutation(attach(&issue, "manual-link", "43")))
    .await
    .unwrap();
  let policy = FactoryDigest::from_bytes([32; 32]);
  let branch = "refs/heads/delivery".parse().unwrap();
  assert!(
    store
      .enroll_pr_monitor(&scope, &manual.association, policy, &branch, None, at(10))
      .await
      .is_err()
  );

  request.provenance = IssueCodeReviewProvenance::Delivery {
    receipt: FactoryDigest::from_bytes([31; 32]),
  };
  request.intent.binding = Some(IssueCodeReviewBinding {
    association: IssueWorkAssociation {
      project_id: project.id,
      issue_id: issue.id,
      request_id: None,
      requirements_version: Some(issue.version),
      work_id: WorkEnvelopeId::generate(),
      run_id: FactoryRunId::generate(),
    },
    record: FactoryDigest::from_bytes([30; 32]),
    candidate: CandidateSubject::new(
      ExactSubject::new(project.id, RepositoryId::generate(), "base".parse().unwrap()),
      "old-head".parse().unwrap(),
      FactoryDigest::from_bytes([29; 32]),
    ),
  });
  let confirmed = store
    .attach_issue_code_review(management_mutation(request.clone()))
    .await
    .unwrap();
  let new_pool = sqlx::PgPool::connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let restarted = PostgresStore::new(new_pool.clone());
  for owner in [&store, &restarted] {
    owner
      .enroll_pr_monitor(&scope, &confirmed.association, policy, &branch, None, at(10))
      .await
      .unwrap();
  }
  let review_page = async |owner: &PostgresStore| {
    let rows = owner.issue_code_reviews(read(&issue, 10)).await.unwrap().items;
    let row = rows
      .iter()
      .find(|row| row.association.id == confirmed.association.id)
      .unwrap();
    let manual_row = rows
      .iter()
      .find(|row| row.association.id == manual.association.id)
      .unwrap();
    assert!(serde_json::to_value(manual_row).unwrap()["monitor"].is_null());
    serde_json::to_value(row).unwrap()
  };
  let waiting = review_page(&store).await;
  assert_eq!(waiting["monitor"]["status"], "waiting");
  assert!(waiting["monitor"]["observation"].is_null());
  assert_eq!(
    waiting["observation"]["observed_at"],
    request.observation.observed_at.unix_millis()
  );
  let first = store.claim_pr_monitors(&scope, at(10), at(20), 5).await.unwrap();
  assert_eq!(first.len(), 1);
  assert!(
    restarted
      .claim_pr_monitors(&scope, at(19), at(30), 5)
      .await
      .unwrap()
      .is_empty()
  );
  let mut recovered = restarted.claim_pr_monitors(&scope, at(20), at(30), 5).await.unwrap();
  assert_eq!(recovered.len(), 1);
  let normalized = FactoryDigest::from_bytes([33; 32]);
  assert!(
    !store
      .rekey_pr_monitor_policy(&scope, &first[0], normalized, at(20))
      .await
      .unwrap()
  );
  assert!(
    restarted
      .rekey_pr_monitor_policy(&scope, &recovered[0], normalized, at(21))
      .await
      .unwrap()
  );
  assert!(
    !store
      .finish_pr_monitor(&scope, &first[0], at(20), at(40), PrMonitorPoll::Unavailable)
      .await
      .unwrap()
  );
  assert!(
    !restarted
      .finish_pr_monitor(&scope, &recovered[0], at(21), at(50), PrMonitorPoll::Unavailable)
      .await
      .unwrap(),
    "settlement must use the current policy on the recovered claim"
  );
  recovered[0].policy = normalized;
  assert!(
    restarted
      .finish_pr_monitor(&scope, &recovered[0], at(21), at(50), PrMonitorPoll::Unavailable)
      .await
      .unwrap()
  );
  let unavailable = review_page(&restarted).await;
  assert_eq!(unavailable["monitor"]["status"], "unavailable");
  assert_eq!(
    unavailable["observation"]["observed_at"],
    waiting["observation"]["observed_at"]
  );
  assert!(
    store
      .claim_pr_monitors(&scope, at(49), at(59), 5)
      .await
      .unwrap()
      .is_empty()
  );
  let deferred = store.claim_pr_monitors(&scope, at(50), at(60), 5).await.unwrap();
  assert_eq!(deferred.len(), 1);
  assert_eq!(deferred[0].policy, normalized);
  assert_eq!(deferred[0].association, confirmed.association);
  assert_eq!(deferred[0].branch, branch);
  assert_eq!(deferred[0].failures, 1);
  assert!(
    !store
      .renew_pr_monitor_lease(&scope, &recovered[0], at(51), at(80))
      .await
      .unwrap()
  );
  assert!(
    restarted
      .renew_pr_monitor_lease(&scope, &deferred[0], at(51), at(80))
      .await
      .unwrap()
  );
  assert!(
    store
      .claim_pr_monitors(&scope, at(60), at(70), 5)
      .await
      .unwrap()
      .is_empty()
  );
  assert_eq!(
    store
      .latest_issue_code_review_observation(&confirmed.association, &scope)
      .await
      .unwrap(),
    Some(request.observation.clone())
  );
  assert!(
    store
      .renew_pr_monitor_lease(&scope, &deferred[0], at(61), at(64))
      .await
      .unwrap()
  );
  let short_recovery = restarted.claim_pr_monitors(&scope, at(64), at(69), 5).await.unwrap();
  assert_eq!(
    short_recovery.len(),
    1,
    "an older, longer lease must not delay recovery past its renewal"
  );
  assert_ne!(short_recovery[0].fence, deferred[0].fence);
  let mut observed = request.observation.clone();
  observed.observed_at = at(65);
  let checks = (0..40)
    .map(|index| IssueExternalCheck {
      id: format!("required/{index}").parse().unwrap(),
      name: format!("{} · {index}", "\\\"".repeat(500)).parse().unwrap(),
      producer: None,
      state: IssueCheckState::Missing,
      required: Some(true),
    })
    .collect::<Vec<_>>();
  observed.check_details = Some(IssueExternalChecks {
    source: IssueExternalCheckSource::ExternalCi,
    head: observed.head.clone().unwrap(),
    observed_at: observed.observed_at,
    has_more: false,
    items: checks.clone(),
  });
  assert!(
    store
      .finish_pr_monitor(
        &scope,
        &short_recovery[0],
        at(66),
        at(70),
        PrMonitorPoll::Observed(Box::new(observed.clone()))
      )
      .await
      .expect("an oversized check projection must not roll back the completed poll")
  );
  let mut retained = store
    .latest_issue_code_review_observation(&confirmed.association, &scope)
    .await
    .unwrap()
    .unwrap();
  let retained_checks = retained.check_details.take().unwrap();
  assert!(retained_checks.has_more);
  assert!(!retained_checks.items.is_empty());
  assert!(retained_checks.items.len() < checks.len());
  assert_eq!(retained_checks.items, checks[..retained_checks.items.len()]);
  observed.check_details = None;
  assert_eq!(retained, observed);
  assert_eq!(
    review_page(&store).await["monitor"]["observation"]["observed_at"],
    at(65).unix_millis()
  );
  let next = store.claim_pr_monitors(&scope, at(70), at(80), 5).await.unwrap();
  assert_eq!(next.len(), 1);
  let mut closed = request.observation.clone();
  closed.state = Some(IssueCodeReviewState::Merged);
  closed.observed_at = at(71);
  let explicit = store
    .observe_issue_code_review(management_mutation(ObserveIssueCodeReview {
      intent: ObserveIssueCodeReviewIntent {
        project_id: issue.project_id,
        issue_id: issue.id,
        association_id: confirmed.association.id,
      },
      observation: closed.clone(),
      idempotency_key: key("observe-merge"),
      recorded_at: at(71),
    }))
    .await
    .unwrap();
  assert_eq!(explicit.disposition, MutationDisposition::Applied);
  let after_manual = review_page(&store).await;
  assert_eq!(after_manual["observation"]["state"], "merged");
  assert_eq!(
    after_manual["monitor"]["observation"]["observed_at"],
    at(65).unix_millis()
  );
  let mut earlier = closed.clone();
  earlier.state = Some(IssueCodeReviewState::Open);
  earlier.review = Some("changes_requested".parse().unwrap());
  assert!(
    store
      .finish_pr_monitor(
        &scope,
        &next[0],
        at(72),
        at(90),
        PrMonitorPoll::Rechecked {
          earlier: Box::new(earlier.clone()),
          current: Box::new(closed.clone()),
        }
      )
      .await
      .unwrap()
  );
  restarted
    .enroll_pr_monitor(&scope, &confirmed.association, policy, &branch, None, at(55))
    .await
    .unwrap();
  assert!(
    restarted
      .claim_pr_monitors(&scope, at(100), at(120), 5)
      .await
      .unwrap()
      .is_empty()
  );
  assert_eq!(
    restarted
      .latest_issue_code_review_observation(&confirmed.association, &scope)
      .await
      .unwrap(),
    Some(closed.clone())
  );
  let finished = review_page(&restarted).await;
  assert_eq!(finished["monitor"]["status"], "finished");
  assert_eq!(finished["monitor"]["observation"]["state"], "merged");
  let history = store
    .issue_code_review_observations(read(&issue, 10), confirmed.association.id)
    .await
    .unwrap();
  assert_eq!(history.items.len(), 4);
  assert_eq!(history.items[2], explicit.observation);
  assert_eq!(history.items.last().unwrap().observation, earlier);
  let allocations: (i64, i64, i64, i64) = sqlx::query_as(
    "SELECT (SELECT count(*) FROM factory_runs),(SELECT count(*) FROM builds),\
     (SELECT count(*) FROM jobs),(SELECT count(*) FROM factory_run_budgets)",
  )
  .fetch_one(&database.pool)
  .await
  .unwrap();
  assert_eq!(allocations, (0, 0, 0, 0));
  assert_eq!(store.issue(issue.project_id, issue.id, None).await.unwrap(), issue);
  new_pool.close().await;
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn terminal_pr_poll_waiting_for_a_lock_cannot_settle_after_lease_expiry() {
  reject_pr_operation_after_lease_expiry(WaitingPrOperation::Finish).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn pr_lease_renewal_waiting_for_a_lock_cannot_revive_an_expired_lease() {
  reject_pr_operation_after_lease_expiry(WaitingPrOperation::Renew).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn pr_lease_renewal_waiting_to_write_cannot_revive_an_expired_lease() {
  reject_pr_operation_after_lease_expiry(WaitingPrOperation::RenewWhileWritesAreBlocked).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn pr_policy_rekey_waiting_for_a_lock_cannot_use_an_expired_lease() {
  reject_pr_operation_after_lease_expiry(WaitingPrOperation::Rekey).await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn pr_reconciliation_waiting_for_issue_lock_preserves_pending_rework_after_lease_expiry() {
  reject_pr_operation_after_lease_expiry(WaitingPrOperation::Reconcile).await;
}

enum WaitingPrOperation {
  Finish,
  Renew,
  RenewWhileWritesAreBlocked,
  Rekey,
  Reconcile,
}

async fn reject_pr_operation_after_lease_expiry(operation: WaitingPrOperation) {
  use octacity_server_factory::{CandidateSubject, FactoryDigest};
  use std::num::NonZeroU16;

  let database = TestDatabase::migrated().await;
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "lease-expiry-issue")))
    .await
    .unwrap()
    .issue;
  let audit = management_mutation(()).audit().clone();
  let scope = audit.security_scope().clone();
  let origin = support::factory_configuration::admit_repository_work(&store, project.id, &audit, at(3)).await;
  let mut request = attach(&issue, "lease-expiry-pr", "42");
  request.observation.draft = Some(false);
  request.provenance = IssueCodeReviewProvenance::Delivery {
    receipt: FactoryDigest::from_bytes([31; 32]),
  };
  request.intent.binding = Some(IssueCodeReviewBinding {
    association: IssueWorkAssociation {
      project_id: project.id,
      issue_id: issue.id,
      request_id: None,
      requirements_version: Some(issue.version),
      work_id: origin.work.id(),
      run_id: origin.run.id(),
    },
    record: FactoryDigest::from_bytes([30; 32]),
    candidate: CandidateSubject::new(
      origin.work.subject().repository().unwrap().clone(),
      request.observation.head.clone().unwrap(),
      FactoryDigest::from_bytes([29; 32]),
    ),
  });
  let mut open = request.observation.clone();
  let association = store
    .attach_issue_code_review(management_mutation(request))
    .await
    .unwrap()
    .association;
  store
    .enroll_pr_monitor(
      &scope,
      &association,
      FactoryDigest::from_bytes([32; 32]),
      &"refs/heads/delivery".parse().unwrap(),
      Some(NonZeroU16::MIN),
      at(10),
    )
    .await
    .unwrap();
  let now = database.database_time_millis().await;
  let expires = now + 3_000;
  let claim = store
    .claim_pr_monitors(&scope, at(now), at(expires), 1)
    .await
    .unwrap()
    .pop()
    .unwrap();
  open.observed_at = at(now);
  assert!(matches!(
    store
      .reconcile_pr_rework(
        &scope,
        &claim,
        &open,
        &[PrReworkTrigger::HumanReview { id: 8 }],
        at(now)
      )
      .await
      .unwrap(),
    PrReworkDecision::Ready(_)
  ));
  let mut blocker = database.pool.begin().await.unwrap();
  if matches!(operation, WaitingPrOperation::RenewWhileWritesAreBlocked) {
    // Let SELECT FOR UPDATE take the monitor row. Only the later UPDATE
    // requires the table lock that conflicts with SHARE.
    sqlx::query("LOCK TABLE delivery_pr_monitors IN SHARE MODE")
      .execute(&mut *blocker)
      .await
      .unwrap();
  } else if matches!(operation, WaitingPrOperation::Reconcile) {
    sqlx::query("SELECT id FROM issues WHERE project_id=$1 AND id=$2 FOR UPDATE")
      .bind(issue.project_id.as_uuid())
      .bind(issue.id.as_uuid())
      .execute(&mut *blocker)
      .await
      .unwrap();
  } else {
    sqlx::query("SELECT id FROM delivery_pr_monitors WHERE id=$1 FOR UPDATE")
      .bind(claim.id)
      .execute(&mut *blocker)
      .await
      .unwrap();
  }
  let attempt = async {
    match operation {
      WaitingPrOperation::Finish => {
        let mut closed = open.clone();
        closed.state = Some(IssueCodeReviewState::Merged);
        store
          .finish_pr_monitor(
            &scope,
            &claim,
            at(now),
            at(expires + 1_000),
            PrMonitorPoll::Observed(Box::new(closed)),
          )
          .await
      }
      WaitingPrOperation::Renew | WaitingPrOperation::RenewWhileWritesAreBlocked => {
        store
          .renew_pr_monitor_lease(&scope, &claim, at(now), at(expires + 10_000))
          .await
      }
      WaitingPrOperation::Rekey => {
        store
          .rekey_pr_monitor_policy(&scope, &claim, FactoryDigest::from_bytes([33; 32]), at(now))
          .await
      }
      WaitingPrOperation::Reconcile => {
        let mut passed = open.clone();
        passed.review = Some("approved".parse().unwrap());
        match store.reconcile_pr_rework(&scope, &claim, &passed, &[], at(now)).await {
          Err(StoreError::Conflict { .. }) => Ok(false),
          other => other.map(|_| true),
        }
      }
    }
  };
  let (result, released) = tokio::join!(attempt, database.release_blocker_at(blocker, expires, None));
  released.expect("release the monitor test lock at lease expiry");
  assert!(!result.unwrap(), "an expired lease cannot change the monitor");
  assert_eq!(
    store
      .latest_issue_code_review_observation(&association, &scope)
      .await
      .unwrap(),
    Some(open)
  );
  let pending: bool = sqlx::query_scalar("SELECT pending_rework IS NOT NULL FROM delivery_pr_monitors WHERE id=$1")
    .bind(claim.id)
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert!(pending, "expiry must preserve the pending rework");
  let [recovered] = store
    .claim_pr_monitors(&scope, at(expires), at(expires + 1_000), 1)
    .await
    .unwrap()
    .try_into()
    .unwrap();
  assert_eq!(recovered.policy, claim.policy);
  assert_ne!(recovered.fence, claim.fence);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn confirmed_delivery_registers_an_existing_manual_pr_without_replacing_its_history() {
  use octacity_server_factory::{CandidateSubject, ExactSubject, FactoryDigest, FactoryRunId, WorkEnvelopeId};

  let database = TestDatabase::migrated().await;
  let at = database.future_times().await;
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "manual-first")))
    .await
    .unwrap()
    .issue;
  let scope = management_mutation(()).audit().security_scope().clone();
  let original = store
    .attach_issue_code_review(management_mutation(attach(&issue, "manual-first", "42")))
    .await
    .unwrap()
    .association;
  let branch = "refs/heads/delivery".parse().unwrap();
  let policy = FactoryDigest::from_bytes([61; 32]);
  assert!(
    store
      .enroll_pr_monitor(&scope, &original, policy, &branch, None, at(10))
      .await
      .is_err()
  );
  let mut verified = original.clone();
  verified.provenance = IssueCodeReviewProvenance::Delivery {
    receipt: FactoryDigest::from_bytes([62; 32]),
  };
  verified.binding = Some(IssueCodeReviewBinding {
    association: IssueWorkAssociation {
      project_id: issue.project_id,
      issue_id: issue.id,
      request_id: None,
      requirements_version: Some(issue.version),
      work_id: WorkEnvelopeId::generate(),
      run_id: FactoryRunId::generate(),
    },
    record: FactoryDigest::from_bytes([63; 32]),
    candidate: CandidateSubject::new(
      ExactSubject::new(
        issue.project_id,
        octacity_server_domain::RepositoryId::generate(),
        "base".parse().unwrap(),
      ),
      "old-head".parse().unwrap(),
      FactoryDigest::from_bytes([64; 32]),
    ),
  });
  store
    .enroll_pr_monitor(&scope, &verified, policy, &branch, None, at(10))
    .await
    .unwrap();
  let pool = sqlx::PgPool::connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let restarted = PostgresStore::new(pool.clone());
  restarted
    .enroll_pr_monitor(&scope, &verified, policy, &branch, None, at(10))
    .await
    .unwrap();
  let claims = restarted.claim_pr_monitors(&scope, at(10), at(20), 5).await.unwrap();
  assert_eq!(claims.len(), 1);
  assert_eq!(claims[0].association, verified);
  assert_eq!(
    restarted
      .issue_code_review(issue.project_id, issue.id, &scope, original.id)
      .await
      .unwrap(),
    original
  );
  let page = restarted
    .issue_code_review_observations(read(&issue, 10), original.id)
    .await
    .unwrap();
  assert_eq!(page.items.len(), 1);
  assert_eq!(page.items[0].observation.observed_at, super::at(3));
  let mut observed = page.items[0].observation.clone();
  observed.observed_at = at(11);
  observed.review = Some("changes_requested".parse().unwrap());
  observed.check_details = Some(IssueExternalChecks {
    source: IssueExternalCheckSource::ExternalCi,
    head: observed.head.clone().unwrap(),
    observed_at: at(11),
    has_more: false,
    items: vec![IssueExternalCheck {
      id: "17".parse().unwrap(),
      name: "test".parse().unwrap(),
      producer: None,
      state: IssueCheckState::Fail,
      required: Some(true),
    }],
  });
  let mut manual_refresh = page.items[0].observation.clone();
  manual_refresh.observed_at = at(12);
  restarted
    .observe_issue_code_review(management_mutation(ObserveIssueCodeReview {
      intent: ObserveIssueCodeReviewIntent {
        project_id: issue.project_id,
        issue_id: issue.id,
        association_id: original.id,
      },
      observation: manual_refresh.clone(),
      idempotency_key: key("observed-before-preflight"),
      recorded_at: at(12),
    }))
    .await
    .unwrap();
  let mut current = manual_refresh.clone();
  current.head = Some("new-head".parse().unwrap());
  current.observed_at = at(13);
  current.state = Some(IssueCodeReviewState::Merged);
  current.review = None;
  assert!(
    restarted
      .finish_pr_monitor(
        &scope,
        &claims[0],
        at(14),
        at(25),
        PrMonitorPoll::Rechecked {
          earlier: Box::new(observed.clone()),
          current: Box::new(current.clone()),
        }
      )
      .await
      .unwrap()
  );
  let page = restarted
    .issue_code_review_observations(read(&issue, 10), original.id)
    .await
    .unwrap();
  assert_eq!(page.items.len(), 4);
  assert_eq!(page.items[1].observation, manual_refresh);
  assert_eq!(page.items[2].observation, observed);
  assert_eq!(page.items[3].observation, current);
  assert_eq!(
    restarted
      .latest_issue_code_review_observation(&original, &scope)
      .await
      .unwrap(),
    Some(current)
  );
  assert!(
    restarted
      .claim_pr_monitors(&scope, at(40), at(50), 5)
      .await
      .unwrap()
      .is_empty()
  );
  pool.close().await;
  database.cleanup().await;
}

fn attach(issue: &IssueRevision, replay: &str, review: &str) -> AttachIssueCodeReview {
  let selection: IssueCodeReviewSelection = serde_json::from_value(serde_json::json!({"source":{"installation":{"identity":"independent-code-forge","version":"v1","digest":"01".repeat(32)},"capability":{"identity":"read-reviews","version":"v1","digest":"02".repeat(32)},"configuration":{"identity":"review-config","version":"v1","digest":"03".repeat(32)},"resource":{"identity":"code-repository","version":"v1","digest":"04".repeat(32)}},"item":{"resource":"native-repository","item":review}})).unwrap();
  AttachIssueCodeReview {
    intent: AttachIssueCodeReviewIntent {
      project_id: issue.project_id,
      issue_id: issue.id,
      expected_version: issue.version,
      selection: selection.clone(),
      binding: None,
    },
    observation: IssueCodeReviewObservation {
      selection,
      observed_at: at(3),
      title: Some("Code review".parse().unwrap()),
      number: Some("42".parse().unwrap()),
      url: None,
      author: None,
      state: Some(IssueCodeReviewState::Open),
      draft: Some(false),
      head: Some("old-head".parse().unwrap()),
      base: None,
      changed_files: None,
      additions: None,
      deletions: None,
      review: None,
      checks: None,
      check_details: None,
    },
    provenance: IssueCodeReviewProvenance::Explicit {
      actor: management_mutation(()).audit().actor().clone(),
    },
    idempotency_key: key(replay),
    attached_at: at(4),
  }
}
fn read(issue: &IssueRevision, limit: u16) -> ReadIssueCodeReviews {
  ReadIssueCodeReviews {
    run_id: None,
    project_id: issue.project_id,
    issue_id: issue.id,
    scope: management_mutation(()).audit().security_scope().clone(),
    boundary: None,
    after: None,
    limit,
    visibility: IssueCodeReviewRepositoryVisibility::all(),
    run_visibility: octacity_server_store::FactoryRunListVisibility::all(),
  }
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_review_large_observation_keeps_its_identity_and_replays_legacy_rows() {
  use octacity_server_factory::FactoryDigest;
  let database = TestDatabase::migrated().await;
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "review-journal-size")))
    .await
    .unwrap()
    .issue;
  let request = attach(&issue, "review-attachment", "42");
  let association = store
    .attach_issue_code_review(management_mutation(request.clone()))
    .await
    .unwrap()
    .association;
  let scope = management_mutation(()).audit().security_scope().clone();
  let mut observation = request.observation;
  observation.observed_at = at(10);
  observation.check_details = Some(IssueExternalChecks {
    source: IssueExternalCheckSource::ExternalCi,
    head: observation.head.clone().unwrap(),
    observed_at: observation.observed_at,
    has_more: false,
    items: (0..30)
      .map(|index| IssueExternalCheck {
        id: format!("check-{index:02}").parse().unwrap(),
        name: "x".repeat(950).parse().unwrap(),
        producer: Some("ci".parse().unwrap()),
        state: IssueCheckState::Fail,
        required: Some(true),
      })
      .collect(),
  });
  observation.title = Some("x".repeat(437).parse().unwrap());
  let first = IssueCodeReviewObservationRecord::new(association.id, 9, observation.clone()).unwrap();
  let second = IssueCodeReviewObservationRecord::new(association.id, 10, observation.clone()).unwrap();
  assert_eq!(first.id, second.id);
  observation.title = Some("x".repeat(2048).parse().unwrap());
  let partial = IssueCodeReviewObservationRecord::new(association.id, 2, observation.clone())
    .unwrap()
    .observation;
  assert!(partial.check_details.as_ref().unwrap().has_more);
  let observe = |observation: IssueCodeReviewObservation, replay| {
    let recorded_at = observation.observed_at;
    management_mutation(ObserveIssueCodeReview {
      intent: ObserveIssueCodeReviewIntent {
        project_id: issue.project_id,
        issue_id: issue.id,
        association_id: association.id,
      },
      observation,
      idempotency_key: key(replay),
      recorded_at,
    })
  };
  let partial = store
    .observe_issue_code_review(observe(partial, "partial"))
    .await
    .unwrap();
  let complete = store
    .observe_issue_code_review(observe(observation.clone(), "complete"))
    .await
    .unwrap();
  assert_eq!(complete.disposition, MutationDisposition::Applied);
  assert_ne!(partial.observation.id, complete.observation.id);

  // Simulate history written by a Server that hashed the retained check prefix.
  observation.observed_at = at(12);
  observation.check_details.as_mut().unwrap().observed_at = at(12);
  let mut legacy = IssueCodeReviewObservationRecord::new(association.id, 9, observation.clone()).unwrap();
  assert!(legacy.observation.check_details.as_ref().unwrap().has_more);
  legacy.id = FactoryDigest::sha256(
    "octacity.issue-code-review-observation.v1",
    &[
      &association.id.as_bytes(),
      &serde_json::to_vec(&legacy.observation).unwrap(),
    ],
  );
  sqlx::query("INSERT INTO issue_code_review_observations (project_id,issue_id,security_scope,association_id,id,sequence,observed_at,document) VALUES ($1,$2,$3,$4,$5,9,$6,$7)")
    .bind(issue.project_id.as_uuid())
    .bind(issue.id.as_uuid())
    .bind(scope.as_str())
    .bind(association.id.as_bytes().as_slice())
    .bind(legacy.id.as_bytes().as_slice())
    .bind(observation.observed_at.unix_millis())
    .bind(sqlx::types::Json(&legacy))
    .execute(&database.pool)
    .await
    .unwrap();
  let replay = store
    .observe_issue_code_review(observe(observation, "replay-large-observation"))
    .await
    .unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.observation, legacy);
  assert_eq!(
    store
      .issue_code_review_observations(read(&issue, 10), association.id)
      .await
      .unwrap()
      .items
      .len(),
    4
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_reviews_match_memory_and_recover_original_receipts_and_head_history_after_restart() {
  let database = TestDatabase::migrated().await;
  let postgres = PostgresStore::new(database.pool.clone());
  let memory = InMemoryProjectStore::new();
  let project = project(&postgres).await;
  memory
    .create_project(management_mutation(project.clone()))
    .await
    .unwrap();
  let draft = draft(project.id, "manual-review");
  let issue = postgres
    .create_issue(management_mutation(draft.clone()))
    .await
    .unwrap()
    .issue;
  memory.create_issue(management_mutation(draft)).await.unwrap();
  let request = attach(&issue, "attach-review", "pr-42");
  let expected = memory
    .attach_issue_code_review(management_mutation(request.clone()))
    .await
    .unwrap();
  let original = postgres
    .attach_issue_code_review(management_mutation(request.clone()))
    .await
    .unwrap();
  assert_eq!(original, expected);
  let mut observation = request.observation.clone();
  observation.head = Some("new-head".parse().unwrap());
  observation.observed_at = at(5);
  observation.state = Some(IssueCodeReviewState::Merged);
  let refresh = ObserveIssueCodeReview {
    intent: ObserveIssueCodeReviewIntent {
      project_id: issue.project_id,
      issue_id: issue.id,
      association_id: original.association.id,
    },
    observation,
    idempotency_key: key("refresh-review"),
    recorded_at: at(6),
  };
  let expected_refresh = memory
    .observe_issue_code_review(management_mutation(refresh.clone()))
    .await
    .unwrap();
  let observed = postgres
    .observe_issue_code_review(management_mutation(refresh.clone()))
    .await
    .unwrap();
  assert_eq!(observed, expected_refresh);
  let pool = sqlx::PgPool::connect_with((*database.pool.connect_options()).clone())
    .await
    .unwrap();
  let restarted = PostgresStore::new(pool.clone());
  let mut retry = request.clone();
  retry.attached_at = at(99);
  retry.observation.head = Some("unrelated-later-head".parse().unwrap());
  assert_eq!(
    restarted
      .attach_issue_code_review(management_mutation(retry))
      .await
      .unwrap()
      .association,
    original.association
  );
  let mut refresh_retry = refresh.clone();
  refresh_retry.recorded_at = at(99);
  refresh_retry.observation.head = Some("unrelated-later-head".parse().unwrap());
  assert_eq!(
    restarted
      .observe_issue_code_review(management_mutation(refresh_retry))
      .await
      .unwrap()
      .observation,
    observed.observation
  );
  let first = restarted
    .issue_code_review_observations(read(&issue, 1), original.association.id)
    .await
    .unwrap();
  assert_eq!(first.items[0].observation.head.as_ref().unwrap().as_str(), "old-head");
  let mut continuation = read(&issue, 1);
  continuation.boundary = Some(first.boundary);
  continuation.after = first.next;
  let next = restarted
    .issue_code_review_observations(continuation, original.association.id)
    .await
    .unwrap();
  assert_eq!(next.items[0].observation.head.as_ref().unwrap().as_str(), "new-head");
  assert!(next.next.is_none());
  assert_eq!(
    restarted.issue_code_reviews(read(&issue, 10)).await.unwrap().items,
    memory.issue_code_reviews(read(&issue, 10)).await.unwrap().items
  );
  assert_eq!(restarted.issue(issue.project_id, issue.id, None).await.unwrap(), issue);
  let mut foreign = read(&issue, 10);
  foreign.scope = ManagementSecurityScope::new("foreign-reader").unwrap();
  assert!(
    restarted
      .issue_code_reviews(foreign.clone())
      .await
      .unwrap()
      .items
      .is_empty()
  );
  assert!(
    restarted
      .issue_code_review_observations(foreign, original.association.id)
      .await
      .is_err()
  );
  let mut changed = request;
  changed.intent.selection.item.item = "pr-999".parse().unwrap();
  assert!(
    restarted
      .attach_issue_code_review(management_mutation(changed))
      .await
      .is_err()
  );
  pool.close().await;
  database.cleanup().await;
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_reviews_concurrent_canonical_attach_and_observation_membership_are_bounded_and_immutable() {
  let database = TestDatabase::migrated().await;
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "manual-review")))
    .await
    .unwrap()
    .issue;
  let a = attach(&issue, "a", "pr-42");
  let b = attach(&issue, "b", "pr-42");
  let (a, b) = tokio::join!(
    store.attach_issue_code_review(management_mutation(a)),
    store.attach_issue_code_review(management_mutation(b))
  );
  let a = a.unwrap();
  let b = b.unwrap();
  assert_eq!(a.association, b.association);
  assert_eq!(
    [a.disposition, b.disposition]
      .iter()
      .filter(|d| **d == MutationDisposition::Applied)
      .count(),
    1
  );
  assert_eq!(store.issue_code_reviews(read(&issue, 10)).await.unwrap().items.len(), 1);
  store
    .attach_issue_code_review(management_mutation(attach(&issue, "second", "mr-77")))
    .await
    .unwrap();
  let first = store.issue_code_reviews(read(&issue, 1)).await.unwrap();
  store
    .attach_issue_code_review(management_mutation(attach(&issue, "later", "review-88")))
    .await
    .unwrap();
  let mut continuation = read(&issue, 1);
  continuation.boundary = Some(first.boundary);
  continuation.after = first.next;
  let next = store.issue_code_reviews(continuation).await.unwrap();
  assert_eq!(next.items.len(), 1);
  assert_eq!(next.items[0].association.selection.item.item.as_str(), "mr-77");
  assert!(next.next.is_none());
  for limit in [0, 201] {
    assert!(store.issue_code_reviews(read(&issue, limit)).await.is_err());
  }
  assert_eq!(store.issue(issue.project_id, issue.id, None).await.unwrap(), issue);
  database.cleanup().await;
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_review_repository_visibility_precedes_watermarks_paging_and_observation_lookup_in_both_stores() {
  let database = TestDatabase::migrated().await;
  let postgres = PostgresStore::new(database.pool.clone());
  let memory = InMemoryProjectStore::new();
  let project = project(&postgres).await;
  memory
    .create_project(management_mutation(project.clone()))
    .await
    .unwrap();
  let draft = draft(project.id, "visibility-task");
  let issue = postgres
    .create_issue(management_mutation(draft.clone()))
    .await
    .unwrap()
    .issue;
  memory.create_issue(management_mutation(draft)).await.unwrap();
  let hidden = attach(&issue, "hidden", "hidden-pr");
  let mut visible = attach(&issue, "visible", "visible-mr");
  visible.intent.selection.item.resource = "another-native-code-repository".parse().unwrap();
  visible.observation.selection = visible.intent.selection.clone();
  for store in [
    &postgres as &dyn IssueCodeReviewStore,
    &memory as &dyn IssueCodeReviewStore,
  ] {
    let original = store
      .attach_issue_code_review(management_mutation(hidden.clone()))
      .await
      .unwrap();
    store
      .attach_issue_code_review(management_mutation(visible.clone()))
      .await
      .unwrap();
    let mut request = read(&issue, 1);
    request.visibility =
      IssueCodeReviewRepositoryVisibility::restricted([visible.intent.selection.repository_identity()]).unwrap();
    let page = store.issue_code_reviews(request.clone()).await.unwrap();
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].association.selection.item.item.as_str(), "visible-mr");
    assert!(page.next.is_none());
    assert!(
      store
        .issue_code_review_observations(request, original.association.id)
        .await
        .is_err()
    );
    let mut none = read(&issue, 1);
    none.visibility = IssueCodeReviewRepositoryVisibility::none();
    let empty = store.issue_code_reviews(none).await.unwrap();
    assert!(empty.items.is_empty());
    assert_eq!(empty.boundary, 0);
    assert!(empty.next.is_none());
  }
  database.cleanup().await;
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_review_continuations_reject_future_positions_and_watermarks_in_memory_and_postgres() {
  let database = TestDatabase::migrated().await;
  let postgres = PostgresStore::new(database.pool.clone());
  let memory = InMemoryProjectStore::new();
  let project = project(&postgres).await;
  memory
    .create_project(management_mutation(project.clone()))
    .await
    .unwrap();
  let draft = draft(project.id, "cursor-task");
  let issue = postgres
    .create_issue(management_mutation(draft.clone()))
    .await
    .unwrap()
    .issue;
  memory.create_issue(management_mutation(draft)).await.unwrap();
  for store in [
    &postgres as &dyn IssueCodeReviewStore,
    &memory as &dyn IssueCodeReviewStore,
  ] {
    let original = store
      .attach_issue_code_review(management_mutation(attach(&issue, "attached", "pr-42")))
      .await
      .unwrap();
    for (boundary, after) in [(Some(999), None), (Some(1), Some(2)), (None, Some(u64::MAX))] {
      let mut request = read(&issue, 1);
      request.boundary = boundary;
      request.after = after;
      assert!(store.issue_code_reviews(request.clone()).await.is_err());
      assert!(
        store
          .issue_code_review_observations(request, original.association.id)
          .await
          .is_err()
      );
    }
  }
  database.cleanup().await;
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_review_publication_recovers_each_common_transaction_failure_without_retargeting_candidate_lineage() {
  use octacity_server_factory::{CandidateSubject, ExactSubject, FactoryDigest, FactoryRunId, WorkEnvelopeId};
  let database = TestDatabase::migrated().await;
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "failure-task")))
    .await
    .unwrap()
    .issue;
  let mut request = attach(&issue, "recover-attachment", "pr-42");
  request.observation.title = Some("never-in-generic-review-evidence".parse().unwrap());
  let binding = IssueCodeReviewBinding {
    association: IssueWorkAssociation {
      project_id: issue.project_id,
      issue_id: issue.id,
      request_id: None,
      requirements_version: None,
      work_id: WorkEnvelopeId::generate(),
      run_id: FactoryRunId::generate(),
    },
    record: FactoryDigest::from_bytes([73; 32]),
    candidate: CandidateSubject::new(
      ExactSubject::new(
        issue.project_id,
        octacity_server_domain::RepositoryId::generate(),
        "base".parse().unwrap(),
      ),
      "accepted-head".parse().unwrap(),
      FactoryDigest::from_bytes([74; 32]),
    ),
  };
  request.intent.binding = Some(binding.clone());
  request.observation.head = Some("accepted-head".parse().unwrap());
  for (table, condition) in [
    ("audit_facts", "operation <> 'attach-issue-code-review'"),
    ("outbox_entries", "topic <> 'issue.code-review-attached'"),
    (
      "idempotency_records",
      "scope <> 'attach-issue-code-review' OR COALESCE(outcome->>'status','') = 'pending'",
    ),
  ] {
    sqlx::query(sqlx::AssertSqlSafe(format!(
      "ALTER TABLE {table} ADD CONSTRAINT interrupt_review CHECK ({condition}) NOT VALID"
    )))
    .execute(&database.pool)
    .await
    .unwrap();
    assert_eq!(
      store
        .attach_issue_code_review(management_mutation(request.clone()))
        .await
        .unwrap_err(),
      StoreError::Unavailable
    );
    assert!(
      store
        .issue_code_reviews(read(&issue, 10))
        .await
        .unwrap()
        .items
        .is_empty()
    );
    assert!(
      store
        .issue_code_review_replay(
          management_mutation(()).audit().security_scope(),
          &request.intent,
          &request.idempotency_key
        )
        .await
        .unwrap()
        .is_none()
    );
    sqlx::query(sqlx::AssertSqlSafe(format!(
      "ALTER TABLE {table} DROP CONSTRAINT interrupt_review"
    )))
    .execute(&database.pool)
    .await
    .unwrap();
  }
  let original = store
    .attach_issue_code_review(management_mutation(request.clone()))
    .await
    .unwrap();
  assert_eq!(original.association.sequence, 1);
  let mut observation = request.observation.clone();
  observation.head = Some("new-remote-head".parse().unwrap());
  observation.observed_at = at(5);
  let refresh = ObserveIssueCodeReview {
    intent: ObserveIssueCodeReviewIntent {
      project_id: issue.project_id,
      issue_id: issue.id,
      association_id: original.association.id,
    },
    observation,
    idempotency_key: key("recover-observation"),
    recorded_at: at(6),
  };
  for (table, condition) in [
    ("audit_facts", "operation <> 'observe-issue-code-review'"),
    ("outbox_entries", "topic <> 'issue.code-review-observed'"),
    (
      "idempotency_records",
      "scope <> 'observe-issue-code-review' OR COALESCE(outcome->>'status','') = 'pending'",
    ),
  ] {
    sqlx::query(sqlx::AssertSqlSafe(format!(
      "ALTER TABLE {table} ADD CONSTRAINT interrupt_review CHECK ({condition}) NOT VALID"
    )))
    .execute(&database.pool)
    .await
    .unwrap();
    assert_eq!(
      store
        .observe_issue_code_review(management_mutation(refresh.clone()))
        .await
        .unwrap_err(),
      StoreError::Unavailable
    );
    let history = store
      .issue_code_review_observations(read(&issue, 10), original.association.id)
      .await
      .unwrap();
    assert_eq!(history.items.len(), 1);
    assert_eq!(
      history.items[0].observation.head.as_ref().unwrap().as_str(),
      "accepted-head"
    );
    assert!(
      store
        .issue_code_review_observation_replay(
          management_mutation(()).audit().security_scope(),
          &refresh.intent,
          &refresh.idempotency_key
        )
        .await
        .unwrap()
        .is_none()
    );
    sqlx::query(sqlx::AssertSqlSafe(format!(
      "ALTER TABLE {table} DROP CONSTRAINT interrupt_review"
    )))
    .execute(&database.pool)
    .await
    .unwrap();
  }
  let restarted = PostgresStore::new(database.pool.clone());
  let observed = restarted
    .observe_issue_code_review(management_mutation(refresh))
    .await
    .unwrap();
  assert_eq!(observed.observation.sequence, 2);
  let current = restarted.issue_code_reviews(read(&issue, 10)).await.unwrap();
  assert_eq!(current.items[0].association.binding, Some(binding.clone()));
  assert_eq!(
    current.items[0]
      .observation
      .as_ref()
      .unwrap()
      .head
      .as_ref()
      .unwrap()
      .as_str(),
    "new-remote-head"
  );
  let mut retarget = request;
  retarget.idempotency_key = key("retarget");
  retarget.intent.binding.as_mut().unwrap().record = FactoryDigest::from_bytes([75; 32]);
  assert!(matches!(
    restarted.attach_issue_code_review(management_mutation(retarget)).await,
    Err(StoreError::Conflict { .. })
  ));
  let leaked:bool=sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM audit_facts a WHERE to_jsonb(a)::text LIKE $1) OR EXISTS(SELECT 1 FROM outbox_entries o WHERE to_jsonb(o)::text LIKE $1)").bind("%never-in-generic-review-evidence%").fetch_one(&database.pool).await.unwrap();
  assert!(!leaked);
  assert_eq!(store.issue(issue.project_id, issue.id, None).await.unwrap(), issue);
  database.cleanup().await;
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_reviews_additive_upgrade_preserves_manual_tasks_and_reenters_without_publication() {
  let database = TestDatabase::empty().await;
  let previous = sqlx::migrate::Migrator::with_migrations(
    octacity_server_store_postgres::MIGRATOR
      .iter()
      .filter(|m| m.version <= 89)
      .cloned()
      .collect(),
  );
  octacity_server_store_postgres::run_migrator(&database.pool, &previous)
    .await
    .unwrap();
  let store = PostgresStore::new(database.pool.clone());
  let project = project(&store).await;
  let issue = store
    .create_issue(management_mutation(draft(project.id, "legacy-review-task")))
    .await
    .unwrap()
    .issue;
  octacity_server_store_postgres::migrate(&database.pool).await.unwrap();
  octacity_server_store_postgres::migrate(&database.pool).await.unwrap();
  assert_eq!(store.issue(project.id, issue.id, None).await.unwrap(), issue);
  assert!(
    store
      .issue_code_reviews(read(&issue, 10))
      .await
      .unwrap()
      .items
      .is_empty()
  );
  let association = store
    .attach_issue_code_review(management_mutation(attach(&issue, "after-upgrade", "mr-77")))
    .await
    .unwrap();
  assert_eq!(association.association.sequence, 1);
  assert_eq!(store.issue(project.id, issue.id, None).await.unwrap(), issue);
  database.cleanup().await;
}
#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn code_review_equal_time_observation_replay_cannot_replace_a_later_retained_head_in_either_store() {
  let database = TestDatabase::empty().await;
  let before_feedback_order = sqlx::migrate::Migrator::with_migrations(
    octacity_server_store_postgres::MIGRATOR
      .iter()
      .filter(|migration| migration.version < 146)
      .cloned()
      .collect(),
  );
  octacity_server_store_postgres::run_migrator(&database.pool, &before_feedback_order)
    .await
    .unwrap();
  let postgres = PostgresStore::new(database.pool.clone());
  let memory = InMemoryProjectStore::new();
  let project = project(&postgres).await;
  memory
    .create_project(management_mutation(project.clone()))
    .await
    .unwrap();
  let draft = draft(project.id, "equal-time-task");
  let issue = postgres
    .create_issue(management_mutation(draft.clone()))
    .await
    .unwrap()
    .issue;
  memory.create_issue(management_mutation(draft)).await.unwrap();
  for store in [
    &postgres as &dyn IssueCodeReviewStore,
    &memory as &dyn IssueCodeReviewStore,
  ] {
    let request = attach(&issue, "old-head", "review-42");
    let original = store
      .attach_issue_code_review(management_mutation(request.clone()))
      .await
      .unwrap();
    let intent = ObserveIssueCodeReviewIntent {
      project_id: issue.project_id,
      issue_id: issue.id,
      association_id: original.association.id,
    };
    let mut updated = request.observation.clone();
    updated.head = Some("new-head-at-same-time".parse().unwrap());
    store
      .observe_issue_code_review(management_mutation(ObserveIssueCodeReview {
        intent: intent.clone(),
        observation: updated,
        idempotency_key: key("new-head"),
        recorded_at: at(5),
      }))
      .await
      .unwrap();
    let replay = store
      .observe_issue_code_review(management_mutation(ObserveIssueCodeReview {
        intent,
        observation: request.observation,
        idempotency_key: key("old-head-again"),
        recorded_at: at(6),
      }))
      .await
      .unwrap();
    assert_eq!(replay.disposition, MutationDisposition::Replayed);
    octacity_server_store_postgres::migrate(&database.pool).await.unwrap();
    let current = store.issue_code_reviews(read(&issue, 1)).await.unwrap();
    assert_eq!(
      current.items[0]
        .observation
        .as_ref()
        .unwrap()
        .head
        .as_ref()
        .unwrap()
        .as_str(),
      "new-head-at-same-time"
    );
    assert_eq!(
      store
        .issue_code_review_observations(read(&issue, 10), original.association.id)
        .await
        .unwrap()
        .items
        .len(),
      2
    );
  }
  database.cleanup().await;
}
