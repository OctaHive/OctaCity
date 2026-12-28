#[path = "store_contract/runner_failure.rs"]
mod runner_failure;
#[path = "store_contract/source_free_lifecycle.rs"]
mod source_free_lifecycle;
use support::authoritative_fixture;
mod support;

use std::{fmt::Debug, str::FromStr, sync::Arc};

use authoritative_fixture::seed_authoritative_prerequisites;
use octacity_server_domain::{
  AgentVersion, EntityKind, PipelineId, PoolId, ProjectId, ProjectName, Timestamp, TriggerId,
};
use octacity_server_job::{JobFailureClass, JobState};
use octacity_server_orchestrator::{AttemptState, BuildState};
use octacity_server_store::{
  AgentCredentialStore as _, AgentListVisibility, AgentPoolStore as _, AgentRegistrationProof, AgentStore as _,
  AppendJobEvents, AuditActor, AuditActorKind, BuildControlStore as _, BuildQueryStore as _, CreateProject,
  CredentialSecret, DurableJobEvent, EventSequence, FreshRegistrationCredential, IdempotencyKey, JobClaim,
  JobClaimOutcome, JobCompletion, JobCompletionKind, JobEventKind, JobEventReadStore as _, JobExecutionStore as _,
  LeaseAccess, LeaseFence, LeaseWindow, ListAgents, ManagementMutation, MutationAuditContext, MutationDisposition,
  ProjectStore as _, ReadJobEvents, ReassignAgentPool, RegisterAgent, RegistrationValidity, StoreError,
  TriggerAcceptanceStore as _,
  testing::{
    MutationEvidenceCounts, MutationEvidenceProbe, agent_credential_store_contract_fixture,
    authoritative_store_contract_fixture, compatible_snapshot, management_mutation, retry_request,
    verify_agent_credential_store_contract, verify_agent_pool_store_contract, verify_authoritative_store_contract,
    verify_configuration_store_contract, verify_management_trigger_audit_contract, verify_pipeline_store_contract,
    verify_project_store_contract, verify_security_scoped_project_replay,
  },
};
use octacity_server_store_postgres::{PostgresAuthoritativeStore, PostgresStore};
use serde_json::json;
use sqlx::PgPool;
use support::TestDatabase;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn source_free_build_retains_ordinary_intent_after_postgres_restart() {
  let database = TestDatabase::migrated().await;
  for _ in 0..2 {
    sqlx::raw_sql(include_str!("../migrations/0111_source_free_build_input.sql"))
      .execute(&database.pool)
      .await
      .unwrap();
  }
  let fixture = octacity_server_store::testing::source_free_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  let accepted = store.accept_trigger(fixture.request.clone()).await;
  assert!(accepted.is_ok(), "source-free ordinary Build acceptance: {accepted:?}");
  let restarted = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  let retained = restarted.build(fixture.request.build.id).await.unwrap();
  assert_eq!(retained.build, fixture.request.build);
  assert!(matches!(
    retained.origin,
    octacity_server_store::BuildOrigin::Trigger(_)
  ));
  let replay = restarted.accept_trigger(fixture.request.clone()).await.unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  let attempt = restarted.latest_attempt(retained.build.id).await.unwrap();
  for job in attempt.jobs {
    assert!(job.job.job_spec_template.source_revision().is_none());
    assert!(job.job.job_spec_template.managed_intent().unwrap().factory().is_none());
  }
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn build_restore_rejects_an_unsupported_retained_source_mode_instead_of_assuming_repository_defaults() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  store.accept_trigger(fixture.request.clone()).await.unwrap();
  // Emulate a retained version written by an incompatible consumer. The public
  // reader must qualify intent, rather than silently reinterpret its source mode.
  sqlx::query("UPDATE builds SET input_snapshot=jsonb_set(input_snapshot,'{source}',$1) WHERE id=$2")
    .bind(sqlx::types::Json(json!({"kind":"future_source_mode"})))
    .bind(fixture.request.build.id.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  assert_eq!(
    store.build(fixture.request.build.id).await.unwrap_err(),
    StoreError::Unavailable
  );
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn build_queries_restore_an_exact_factory_origin_without_a_trigger_after_restart() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  store.accept_trigger(fixture.request.clone()).await.unwrap();
  let build_id = fixture.request.build.id;
  assert!(matches!(
    store.build(build_id).await.unwrap().origin,
    octacity_server_store::BuildOrigin::Trigger(_)
  ));
  let origin = octacity_server_store::FactoryBuildOrigin {
    operation_id: octacity_server_factory::FactoryDigest::from_bytes([41; 32]),
    run_id: octacity_server_factory::FactoryRunId::generate(),
    node_attempt_id: octacity_server_factory::NodeAttemptId::generate(),
    input_digest: octacity_server_factory::FactoryDigest::from_bytes([42; 32]),
  };
  // Restore a durable operation-owned Build directly; no Trigger exists for this origin.
  assert!(
    sqlx::query("UPDATE builds SET trigger_occurrence_id=NULL, factory_origin=$1 WHERE id=$2")
      .bind(sqlx::types::Json(&origin))
      .bind(build_id.as_uuid())
      .execute(&database.pool)
      .await
      .is_err(),
    "a Factory origin requires its complete retained acceptance receipt"
  );
  sqlx::query("UPDATE builds SET trigger_occurrence_id=NULL, factory_origin=$1, factory_materialization_digest=decode(repeat('41',32),'hex'), factory_permission_digest=decode(repeat('42',32),'hex') WHERE id=$2")
    .bind(sqlx::types::Json(&origin))
    .bind(build_id.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  sqlx::query("DELETE FROM trigger_occurrences WHERE id=$1")
    .bind(fixture.request.trigger.id.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  let restarted = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  let restored = restarted.build(build_id).await.unwrap();
  assert_eq!(
    restored.origin,
    octacity_server_store::BuildOrigin::Factory(origin.clone())
  );
  assert_eq!(restored.build, fixture.request.build);
  assert_eq!(
    restarted.latest_attempt(build_id).await.unwrap().jobs.len(),
    fixture.request.jobs.len()
  );
  let page = octacity_server_store::BuildDiscoveryStore::list_project_builds(
    &PostgresStore::new(database.pool.clone()),
    octacity_server_store::ListProjectBuilds::new(
      fixture.request.build.project_id,
      Default::default(),
      None,
      10,
      octacity_server_store::BuildListVisibility::all(),
    )
    .unwrap(),
  )
  .await
  .unwrap();
  assert_eq!(
    page.items.len(),
    1,
    "Factory Builds remain visible in ordinary Project discovery"
  );
  assert_eq!(
    page.items[0].origin,
    octacity_server_store::BuildSummaryOrigin::Factory(origin)
  );
  database.cleanup().await;
}

use support::evidence::PostgresEvidenceProbe;

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_persists_the_supplied_management_actor_once() {
  let database = TestDatabase::migrated().await;
  let store = PostgresStore::new(database.pool.clone());
  let request = CreateProject {
    id: id::<ProjectId>(991),
    parent_id: None,
    name: ProjectName::new("authenticated-actor").unwrap(),
    idempotency_key: IdempotencyKey::new("authenticated-actor").unwrap(),
    created_at: time(991),
  };
  let audit = MutationAuditContext::try_new(
    AuditActor {
      kind: AuditActorKind::AuthenticatedManagement,
      identity: Some("operator-42".to_owned()),
    },
    octacity_server_store::ManagementSecurityScope::new("operator:42").unwrap(),
    "request-42",
  )
  .unwrap();

  assert_eq!(
    store
      .create_project(ManagementMutation::new(request.clone(), audit.clone()))
      .await
      .unwrap()
      .disposition,
    MutationDisposition::Applied
  );
  assert_eq!(
    store
      .create_project(ManagementMutation::new(request, audit))
      .await
      .unwrap()
      .disposition,
    MutationDisposition::Replayed
  );

  let counts = PostgresEvidenceProbe(database.pool.clone())
    .mutation_evidence_counts()
    .await;
  let fact: (String, Option<String>, String, String, String, String) = sqlx::query_as(
    "SELECT actor_kind, actor_identity, operation, target_kind, target_identity, request_identity \
     FROM audit_facts",
  )
  .fetch_one(&database.pool)
  .await
  .unwrap();
  database.cleanup().await;

  assert_eq!(
    counts,
    MutationEvidenceCounts {
      idempotency: 1,
      audit: 1,
      outbox: 1
    }
  );
  assert_eq!(
    fact,
    (
      "authenticated_management".to_owned(),
      Some("operator-42".to_owned()),
      "create-project".to_owned(),
      "project".to_owned(),
      id::<ProjectId>(991).to_string(),
      "request-42".to_owned(),
    )
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_preserves_management_trigger_actor_operation_and_target() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = Arc::new(PostgresAuthoritativeStore::new(
    database.pool.clone(),
    support::test_signer(),
  ));
  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));

  let result = tokio::spawn(verify_management_trigger_audit_contract(
    store,
    evidence,
    fixture.allowed_pool,
  ))
  .await;
  database.cleanup().await;
  result.expect("PostgreSQL management Trigger audit contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn timeout_completion_fails_the_graph_and_replays_after_restart() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  store.accept_trigger(fixture.request.clone()).await.unwrap();
  let claim = JobClaim::new(
    id(980),
    LeaseFence::from_bytes([9; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(1_000), time(253_402_300_799_000)).unwrap(),
  )
  .unwrap();
  let JobClaimOutcome::Claimed(grant) = store.claim_ready_job(claim).await.unwrap() else {
    panic!("ready root Job must be claimable");
  };
  let access = LeaseAccess {
    lease_id: grant.lease_id,
    fence: grant.fence,
    agent_id: grant.agent_id,
    registration_epoch: grant.registration_epoch,
  };
  store.append_job_events(one_event(access)).await.unwrap();
  let completion = JobCompletion {
    completion_id: IdempotencyKey::new("timeout-completion").unwrap(),
    lease: access,
    final_sequence: Some(EventSequence::new(1).unwrap()),
    kind: JobCompletionKind::TimedOut,
    execution: None,
    completed_at: time(2_000),
  };
  let result = store.complete_job(completion.clone()).await;
  assert!(result.is_ok(), "a timeout must persist its terminal result: {result:?}");
  let completed = result.unwrap();
  assert_eq!(completed.failure_class, Some(JobFailureClass::Execution));
  assert_eq!(completed.build_state, BuildState::Failed);
  assert_eq!(completed.attempt_state, AttemptState::Failed);
  assert!(completed.ready_jobs.is_empty());
  assert_eq!(completed.skipped_jobs.len(), 1);
  assert_eq!(store.job(grant.job_id).await.unwrap().state, JobState::Failed);
  let recovered = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  let replay = recovered.complete_job(completion).await.unwrap();
  assert_eq!(replay.disposition, MutationDisposition::Replayed);
  assert_eq!(replay.build_state, BuildState::Failed);
  assert_eq!(replay.skipped_jobs, completed.skipped_jobs);
  let retained = recovered.job(grant.job_id).await.unwrap().terminal.unwrap();
  assert!(retained.timed_out);
  assert_eq!(retained.failure_class, Some(JobFailureClass::Execution));
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_satisfies_the_authoritative_store_contract() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = Arc::new(PostgresAuthoritativeStore::new(
    database.pool.clone(),
    support::test_signer(),
  ));

  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_authoritative_store_contract(store, evidence)).await;
  let orchestrator_audit_count: i64 =
    sqlx::query_scalar("SELECT COUNT(*) FROM audit_facts WHERE operation = 'reconcile-job-completion'")
      .fetch_one(&database.pool)
      .await
      .unwrap();
  let terminal_graph_counts: (i64, i64, i64) = sqlx::query_as(
    "SELECT \
       (SELECT COUNT(*) FROM builds WHERE state = 'failed'), \
       (SELECT COUNT(*) FROM attempts WHERE state = 'failed'), \
       (SELECT COUNT(*) FROM jobs WHERE state = 'skipped')",
  )
  .fetch_one(&database.pool)
  .await
  .unwrap();
  database.cleanup().await;
  result.expect("PostgreSQL authoritative-store contract failed");
  assert_eq!(
    orchestrator_audit_count, 3,
    "each accepted Job completion must append one distinct Orchestrator reconciliation fact"
  );
  assert_eq!(
    terminal_graph_counts,
    (0, 1, 1),
    "retry reactivates the Build while preserving the failed Attempt and skipped Job"
  );
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn undelivered_assignment_proof_survives_restart_and_cannot_be_inferred_from_empty_events() {
  for coordinator_failure in [false, true] {
    let database = TestDatabase::migrated().await;
    let fixture = authoritative_store_contract_fixture();
    seed_authoritative_prerequisites(&database.pool, &fixture)
      .await
      .unwrap();
    let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
    store.accept_trigger(fixture.request.clone()).await.unwrap();
    let claim = JobClaim::new(
      octacity_server_domain::LeaseId::generate(),
      LeaseFence::from_bytes([8; 32]),
      fixture.agent_id,
      fixture.registration_epoch,
      fixture.allowed_pool,
      compatible_snapshot(),
      LeaseWindow::new(time(1_000), time(253_402_300_799_000)).unwrap(),
    )
    .unwrap();
    let JobClaimOutcome::Claimed(grant) = store.claim_ready_job(claim).await.unwrap() else {
      panic!("ready root");
    };
    let completion = JobCompletion {
      completion_id: IdempotencyKey::new(format!("assignment-proof-{coordinator_failure}")).unwrap(),
      lease: LeaseAccess {
        lease_id: grant.lease_id,
        fence: grant.fence,
        agent_id: grant.agent_id,
        registration_epoch: grant.registration_epoch,
      },
      final_sequence: None,
      kind: JobCompletionKind::Failed(JobFailureClass::Infrastructure),
      execution: None,
      completed_at: time(2_000),
    };
    if coordinator_failure {
      store.fail_lease_assignment(completion.clone()).await.unwrap();
    } else {
      store.complete_job(completion.clone()).await.unwrap();
    }
    let restarted = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
    let job = restarted.job(grant.job_id).await.unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.event_cursor, 0);
    assert_eq!(
      job.terminal.unwrap().assignment_not_delivered,
      coordinator_failure,
      "only explicit coordinator compensation proves that execution was not delivered"
    );
    if coordinator_failure {
      let invalid = sqlx::query("UPDATE job_completions SET failure_class = NULL WHERE job_id = $1")
        .bind(grant.job_id.as_uuid())
        .execute(&database.pool)
        .await;
      assert!(invalid.is_err(), "undelivered proof requires an infrastructure failure");
      store.fail_lease_assignment(completion).await.unwrap();
      assert!(
        restarted
          .job(grant.job_id)
          .await
          .unwrap()
          .terminal
          .unwrap()
          .assignment_not_delivered
      );
    }
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn expired_undelivered_assignment_is_compensated_even_after_expiry_recovery() {
  use octacity_server_store::{ClaimExpiredLeases, LeaseRecoveryStore as _, RecoverExpiredLease, WorkerOwner};
  #[derive(Clone, Copy)]
  enum RegistrationChange {
    Unchanged,
    Revoke,
    Expire,
  }
  for (recovered_first, cancelled, change) in [
    (false, false, RegistrationChange::Unchanged),
    (true, false, RegistrationChange::Unchanged),
    (true, true, RegistrationChange::Unchanged),
    (true, false, RegistrationChange::Revoke),
    (true, false, RegistrationChange::Expire),
  ] {
    let database = TestDatabase::migrated().await;
    let fixture = authoritative_store_contract_fixture();
    seed_authoritative_prerequisites(&database.pool, &fixture)
      .await
      .unwrap();
    sqlx::query("UPDATE build_configuration_versions SET retries_infrastructure = false")
      .execute(&database.pool)
      .await
      .unwrap();
    let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
    store.accept_trigger(fixture.request.clone()).await.unwrap();
    let JobClaimOutcome::Claimed(grant) = store
      .claim_ready_job(
        JobClaim::new(
          octacity_server_domain::LeaseId::generate(),
          LeaseFence::from_bytes([8; 32]),
          fixture.agent_id,
          fixture.registration_epoch,
          fixture.allowed_pool,
          compatible_snapshot(),
          LeaseWindow::new(time(1_000), time(2_000)).unwrap(),
        )
        .unwrap(),
      )
      .await
      .unwrap()
    else {
      panic!("ready root");
    };
    let completion = JobCompletion {
      completion_id: IdempotencyKey::new("expired-delivery").unwrap(),
      lease: LeaseAccess {
        lease_id: grant.lease_id,
        fence: grant.fence,
        agent_id: grant.agent_id,
        registration_epoch: grant.registration_epoch,
      },
      final_sequence: None,
      kind: JobCompletionKind::Failed(JobFailureClass::Infrastructure),
      execution: None,
      completed_at: time(3_000),
    };
    assert!(
      matches!(
        store.complete_job(completion.clone()).await,
        Err(StoreError::Expired { .. })
      ),
      "an expired Agent must not gain completion authority"
    );
    if cancelled {
      store
        .cancel_build(management_mutation(octacity_server_store::CancelBuild {
          build_id: fixture.request.build.id,
          idempotency_key: IdempotencyKey::new("cancel-expired-delivery").unwrap(),
          requested_at: time(2_100),
        }))
        .await
        .unwrap();
    }
    if recovered_first {
      let claims = store
        .claim_expired_leases(
          ClaimExpiredLeases::new(WorkerOwner::new("expiry-first").unwrap(), time(2_500), time(4_000), 1).unwrap(),
        )
        .await
        .unwrap();
      assert_eq!(claims.len(), 1);
      store
        .recover_expired_lease(RecoverExpiredLease {
          claim: claims[0].clone(),
          recovered_at: time(2_501),
        })
        .await
        .unwrap();
    }
    let registration_fenced = !matches!(change, RegistrationChange::Unchanged);
    let compensated = if registration_fenced {
      let mut revocation = database.pool.begin().await.unwrap();
      sqlx::query("SELECT id FROM agent_registrations WHERE agent_id = $1 FOR UPDATE")
        .bind(fixture.agent_id.as_uuid())
        .execute(&mut *revocation)
        .await
        .unwrap();
      let writer = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
      let request = completion.clone();
      let write = tokio::spawn(async move { writer.fail_lease_assignment(request).await });
      tokio::time::timeout(std::time::Duration::from_secs(5), async {
        loop {
          let waiting: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM pg_stat_activity WHERE datname = current_database() AND cardinality(pg_blocking_pids(pid)) > 0)")
            .fetch_one(&database.pool).await.unwrap();
          if waiting { break; }
          tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
      }).await.expect("proof must serialize with the held registration fence");
      let update = match change {
        RegistrationChange::Revoke => "UPDATE agent_registrations SET revoked_at = now() WHERE agent_id = $1",
        RegistrationChange::Expire => {
          "UPDATE agent_registrations SET expires_at = now() - interval '1 second' WHERE agent_id = $1"
        }
        RegistrationChange::Unchanged => unreachable!(),
      };
      sqlx::query(update)
        .bind(fixture.agent_id.as_uuid())
        .execute(&mut *revocation)
        .await
        .unwrap();
      revocation.commit().await.unwrap();
      write.await.unwrap()
    } else {
      store.fail_lease_assignment(completion.clone()).await
    };
    if cancelled || registration_fenced {
      assert!(
        matches!(compensated, Err(StoreError::Fenced { .. })),
        "a fresh proof must respect cancellation and registration fencing"
      );
    } else {
      compensated.expect("coordinator compensation must survive lease expiry");
    }
    let restarted = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
    let job = restarted.job(grant.job_id).await.unwrap();
    assert_eq!(
      job.state,
      if cancelled {
        JobState::Cancelled
      } else {
        JobState::Failed
      }
    );
    assert_eq!(
      job.terminal.unwrap().assignment_not_delivered,
      !cancelled && !registration_fenced
    );
    if !cancelled && !registration_fenced {
      assert_eq!(
        store.fail_lease_assignment(completion).await.unwrap().disposition,
        MutationDisposition::Replayed
      );
    }
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn undelivered_reissued_job_does_not_erase_the_previous_leases_unknown_usage() {
  use octacity_server_store::{
    ClaimExpiredLeases, LeaseRecoveryAction, LeaseRecoveryStore as _, RecoverExpiredLease, WorkerOwner,
  };
  for durable_events in [false, true] {
    let database = TestDatabase::migrated().await;
    let fixture = authoritative_store_contract_fixture();
    seed_authoritative_prerequisites(&database.pool, &fixture)
      .await
      .unwrap();
    sqlx::query("UPDATE build_configuration_versions SET retries_infrastructure = true, retry_max_attempts = 2")
      .execute(&database.pool)
      .await
      .unwrap();
    let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
    store.accept_trigger(fixture.request.clone()).await.unwrap();
    let base = i64::try_from(
      std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis(),
    )
    .unwrap();
    let claim = |start, end| {
      JobClaim::new(
        octacity_server_domain::LeaseId::generate(),
        LeaseFence::from_bytes([8; 32]),
        fixture.agent_id,
        fixture.registration_epoch,
        fixture.allowed_pool,
        compatible_snapshot(),
        LeaseWindow::new(time(start), time(end)).unwrap(),
      )
      .unwrap()
    };
    let JobClaimOutcome::Claimed(first) = store.claim_ready_job(claim(base, base + 60_000)).await.unwrap() else {
      panic!("ready root");
    };
    let first_access = LeaseAccess {
      lease_id: first.lease_id,
      fence: first.fence,
      agent_id: first.agent_id,
      registration_epoch: first.registration_epoch,
    };
    if durable_events {
      store
        .append_job_events(
          AppendJobEvents::new(
            first_access,
            vec![
              DurableJobEvent::new(
                EventSequence::new(1).unwrap(),
                JobEventKind::new("agent").unwrap(),
                time(base + 1),
                json!({"state":"running"}),
              )
              .unwrap(),
            ],
            time(base + 2),
          )
          .unwrap(),
        )
        .await
        .unwrap();
      assert!(
        matches!(
          store
            .fail_lease_assignment(JobCompletion {
              completion_id: IdempotencyKey::new("cannot-decline-started-assignment").unwrap(),
              lease: first_access,
              final_sequence: None,
              kind: JobCompletionKind::Failed(JobFailureClass::Infrastructure),
              execution: None,
              completed_at: time(base + 3),
            })
            .await,
          Err(StoreError::Conflict { .. })
        ),
        "an assignment with its own events cannot be declared unstarted"
      );
    }
    // Execution may have started while its events were still in the Agent spool.
    let claims = store
      .claim_expired_leases(
        ClaimExpiredLeases::new(
          WorkerOwner::new("requeue").unwrap(),
          time(base + 61_000),
          time(base + 70_000),
          1,
        )
        .unwrap(),
      )
      .await
      .unwrap();
    let recovered = store
      .recover_expired_lease(RecoverExpiredLease {
        claim: claims[0].clone(),
        recovered_at: time(base + 61_001),
      })
      .await
      .unwrap();
    assert_eq!(recovered.action, LeaseRecoveryAction::Requeued);
    let JobClaimOutcome::Claimed(second) = store
      .claim_ready_job(claim(base + 62_000, 253_402_300_799_000))
      .await
      .unwrap()
    else {
      panic!("reissued root");
    };
    assert_eq!(first.job_id, second.job_id);
    assert_eq!(second.attempt.get(), 1);
    let completion = JobCompletion {
      completion_id: IdempotencyKey::new("second-delivery-failed").unwrap(),
      lease: LeaseAccess {
        lease_id: second.lease_id,
        fence: second.fence,
        agent_id: second.agent_id,
        registration_epoch: second.registration_epoch,
      },
      final_sequence: None,
      kind: JobCompletionKind::Failed(JobFailureClass::Infrastructure),
      execution: None,
      completed_at: time(base + 63_000),
    };
    store.fail_lease_assignment(completion).await.unwrap();
    let restarted = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
    let job = restarted.job(second.job_id).await.unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert_eq!(job.event_cursor, if durable_events { 1 } else { 0 });
    assert!(
      !job.terminal.unwrap().assignment_not_delivered,
      "non-delivery of the last Lease cannot prove zero usage of earlier Leases of this Job"
    );
    let obsolete = JobCompletion {
      completion_id: IdempotencyKey::new("obsolete-first-delivery").unwrap(),
      lease: LeaseAccess {
        lease_id: first.lease_id,
        fence: first.fence,
        agent_id: first.agent_id,
        registration_epoch: first.registration_epoch,
      },
      final_sequence: None,
      kind: JobCompletionKind::Failed(JobFailureClass::Infrastructure),
      execution: None,
      completed_at: time(base + 64_000),
    };
    assert!(
      matches!(
        store.fail_lease_assignment(obsolete).await,
        Err(StoreError::Fenced { .. })
      ),
      "an obsolete assignment is fenced rather than treated as a retryable outage"
    );
    assert_eq!(restarted.job(second.job_id).await.unwrap(), job);
    database.cleanup().await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn active_lease_prevents_postgres_agent_pool_reassignment() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let execution = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  execution.accept_trigger(fixture.request.clone()).await.unwrap();
  let claim = JobClaim::new(
    id(850),
    LeaseFence::from_bytes([8; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(1_000), time(10_000)).unwrap(),
  )
  .unwrap();
  assert!(matches!(
    execution.claim_ready_job(claim).await.unwrap(),
    JobClaimOutcome::Claimed(_)
  ));

  let management = PostgresStore::new(database.pool.clone());
  let result = management
    .reassign_agent_pool(management_mutation(ReassignAgentPool {
      agent_id: fixture.agent_id,
      expected_version: AgentVersion::INITIAL,
      target_pool_id: fixture.other_pool,
      idempotency_key: IdempotencyKey::new("active-lease-reassignment").unwrap(),
      reassigned_at: time(2_000),
    }))
    .await;
  assert_eq!(
    result.unwrap_err(),
    StoreError::Conflict {
      entity: EntityKind::Lease
    }
  );
  let stored_pool: uuid::Uuid = sqlx::query_scalar("SELECT pool_id FROM agents WHERE id = $1")
    .bind(fixture.agent_id.as_uuid())
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!(stored_pool, fixture.allowed_pool.as_uuid());
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn concurrent_retry_has_one_winner_and_preserves_prior_history() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let request = fixture.request.clone();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  store.accept_trigger(request.clone()).await.unwrap();
  let claim = JobClaim::new(
    id(900),
    LeaseFence::from_bytes([9; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(1_000), time(253_402_300_799_000)).unwrap(),
  )
  .unwrap();
  let grant = match store.claim_ready_job(claim).await.unwrap() {
    JobClaimOutcome::Claimed(grant) => *grant,
    JobClaimOutcome::Empty => panic!("root Job must be claimable"),
  };
  let access = LeaseAccess {
    lease_id: grant.lease_id,
    fence: grant.fence,
    agent_id: grant.agent_id,
    registration_epoch: grant.registration_epoch,
  };
  store.append_job_events(one_event(access)).await.unwrap();
  sqlx::query(
    "INSERT INTO artifacts \
       (id, build_id, attempt_id, job_id, lease_id, logical_name, artifact_type, media_type, report_format, \
        byte_length, sha256, object_identity, object_generation, state, retention_until, version, created_at, \
        published_at) \
     VALUES ($1, $2, $3, $4, $5, 'result.txt', 'artifact', 'text/plain', NULL, 3, $6, \
             'object/history', 'generation-1', 'published', NULL, 1, now(), now())",
  )
  .bind(id::<octacity_server_domain::ArtifactId>(901).as_uuid())
  .bind(request.build.id.as_uuid())
  .bind(request.attempt_id.as_uuid())
  .bind(grant.job_id.as_uuid())
  .bind(grant.lease_id.as_uuid())
  .bind(vec![0x41_u8; 32])
  .execute(&database.pool)
  .await
  .unwrap();
  store
    .complete_job(JobCompletion {
      completion_id: octacity_server_store::IdempotencyKey::new("rollback-completion").unwrap(),
      lease: access,
      final_sequence: Some(EventSequence::new(1).unwrap()),
      kind: JobCompletionKind::Failed(JobFailureClass::Execution),
      execution: None,
      completed_at: time(2_000),
    })
    .await
    .unwrap();
  let event_before: (serde_json::Value, Vec<u8>) =
    sqlx::query_as("SELECT payload, event_digest FROM job_events WHERE job_id = $1 AND sequence = 1")
      .bind(grant.job_id.as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap();
  let artifact_before: (uuid::Uuid, String, Vec<u8>, String) =
    sqlx::query_as("SELECT attempt_id, logical_name, sha256, state FROM artifacts WHERE job_id = $1")
      .bind(grant.job_id.as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap();

  let left = retry_request(&request, 910, "concurrent-retry-left", time(2_100));
  let right = retry_request(&request, 920, "concurrent-retry-right", time(2_100));
  let (left_result, right_result) = tokio::join!(
    store.retry_build(management_mutation(left)),
    store.retry_build(management_mutation(right))
  );
  let outcomes = [left_result, right_result];
  assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
  assert_eq!(
    outcomes
      .iter()
      .filter(|outcome| matches!(
        outcome,
        Err(StoreError::Conflict {
          entity: EntityKind::Build
        })
      ))
      .count(),
    1
  );
  let attempts: Vec<(i64, Option<uuid::Uuid>)> = sqlx::query_as(
    "SELECT attempt_number, retry_of_attempt_id FROM attempts WHERE build_id = $1 ORDER BY attempt_number",
  )
  .bind(request.build.id.as_uuid())
  .fetch_all(&database.pool)
  .await
  .unwrap();
  assert_eq!(attempts, [(1, None), (2, Some(request.attempt_id.as_uuid()))]);
  let event_after: (serde_json::Value, Vec<u8>) =
    sqlx::query_as("SELECT payload, event_digest FROM job_events WHERE job_id = $1 AND sequence = 1")
      .bind(grant.job_id.as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap();
  let artifact_after: (uuid::Uuid, String, Vec<u8>, String) =
    sqlx::query_as("SELECT attempt_id, logical_name, sha256, state FROM artifacts WHERE job_id = $1")
      .bind(grant.job_id.as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap();
  database.cleanup().await;
  assert_eq!(event_after, event_before);
  assert_eq!(artifact_after, artifact_before);
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_satisfies_the_agent_credential_contract() {
  let database = TestDatabase::migrated().await;
  let fixture = agent_credential_store_contract_fixture();
  seed_credential_pool(&database.pool, &fixture.enrollment).await;
  let store = Arc::new(PostgresStore::new(database.pool.clone()));

  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_agent_credential_store_contract(store, evidence)).await;
  database.cleanup().await;
  result.expect("PostgreSQL Agent credential contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_satisfies_the_project_store_contract() {
  let database = TestDatabase::migrated().await;
  let store = Arc::new(PostgresStore::new(database.pool.clone()));
  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_project_store_contract(store, evidence)).await;
  database.cleanup().await;
  result.expect("PostgreSQL Project-store contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_isolates_management_replay_by_security_scope() {
  let database = TestDatabase::migrated().await;
  let store = Arc::new(PostgresStore::new(database.pool.clone()));
  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_security_scoped_project_replay(store, evidence)).await;
  database.cleanup().await;
  result.expect("PostgreSQL security-scoped Project replay contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_satisfies_the_agent_pool_store_contract() {
  let database = TestDatabase::migrated().await;
  let store = Arc::new(PostgresStore::new(database.pool.clone()));
  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_agent_pool_store_contract(store, evidence)).await;
  database.cleanup().await;
  result.expect("PostgreSQL Agent Pool-store contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_satisfies_the_pipeline_store_contract() {
  let database = TestDatabase::migrated().await;
  let project_id = id::<ProjectId>(1);
  sqlx::query(
    "INSERT INTO projects (id, parent_id, name, version, created_at, updated_at) \
     VALUES ($1, NULL, 'pipeline-contract', 1, now(), now())",
  )
  .bind(project_id.as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  let store = Arc::new(PostgresStore::new(database.pool.clone()));
  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_pipeline_store_contract(store, evidence, project_id)).await;
  database.cleanup().await;
  result.expect("PostgreSQL Pipeline-store contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_satisfies_the_configuration_store_contract() {
  let database = TestDatabase::migrated().await;
  let project_id = id::<ProjectId>(1);
  let pipeline_id = id::<PipelineId>(2);
  let pool_id = id::<PoolId>(3);
  sqlx::query(
    "INSERT INTO projects (id, parent_id, name, version, created_at, updated_at) \
     VALUES ($1, NULL, 'configuration-contract', 1, now(), now())",
  )
  .bind(project_id.as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query("INSERT INTO pipelines (id, project_id, name, created_at) VALUES ($1, $2, 'main', now())")
    .bind(pipeline_id.as_uuid())
    .bind(project_id.as_uuid())
    .execute(&database.pool)
    .await
    .unwrap();
  sqlx::query(
    "INSERT INTO pipeline_versions (pipeline_id, version, dag_snapshot, published_at) \
     VALUES ($1, 1, '{}', now()), ($1, 2, '{}', now())",
  )
  .bind(pipeline_id.as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  sqlx::query(
    "INSERT INTO pools (id, version, name, enabled, drain_state, admission_policy, concurrency_limit, created_at) \
     VALUES ($1, 1, 'configuration-pool', true, 'accepting', '{}', 1, now())",
  )
  .bind(pool_id.as_uuid())
  .execute(&database.pool)
  .await
  .unwrap();
  let store = Arc::new(PostgresStore::new(database.pool.clone()));
  let evidence = Arc::new(PostgresEvidenceProbe(database.pool.clone()));
  let result = tokio::spawn(verify_configuration_store_contract(
    store,
    evidence,
    project_id,
    pipeline_id,
    pool_id,
  ))
  .await;
  database.cleanup().await;
  result.expect("PostgreSQL Configuration-store contract failed");
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn agent_credentials_are_hashed_at_rest_and_replay_survives_adapter_restart() {
  let database = TestDatabase::migrated().await;
  let fixture = agent_credential_store_contract_fixture();
  seed_credential_pool(&database.pool, &fixture.enrollment).await;
  let first_store = PostgresStore::new(database.pool.clone());
  first_store
    .issue_agent_enrollment(management_mutation(fixture.enrollment.clone()))
    .await
    .unwrap();

  let enrollment_hash: Vec<u8> =
    sqlx::query_scalar("SELECT credential_hash FROM agent_enrollment_credentials WHERE id = $1")
      .bind(fixture.enrollment.credential_id.as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap();
  assert_eq!(enrollment_hash, fixture.enrollment.credential.digest().as_bytes());
  assert_ne!(enrollment_hash, [0x11; 32]);

  let restarted_store = PostgresStore::new(database.pool.clone());
  assert_eq!(
    restarted_store
      .issue_agent_enrollment(management_mutation(fixture.enrollment.clone()))
      .await
      .unwrap()
      .disposition,
    MutationDisposition::Replayed
  );
  let registration = RegisterAgent::new(
    FreshRegistrationCredential {
      id: id(700),
      secret: CredentialSecret::from_bytes([0x61; 32]),
    },
    fixture.agent_id,
    octacity_server_domain::AgentName::new("at-rest-agent").unwrap(),
    AgentRegistrationProof::Enrollment {
      credential_id: fixture.enrollment.credential_id,
      credential: fixture.enrollment.credential,
    },
    octacity_server_store::AgentRegistrationInventory {
      platform: octacity_server_store::AgentPlatform::new("linux", "amd64").unwrap(),
      execution_contract_version: octacity_protocol::EXECUTION_CONTRACT_V1,
      inventory: registration_inventory(),
    },
    RegistrationValidity {
      registered_at: time(200),
      expires_at: time(900),
    },
  )
  .unwrap();
  let expected_hash = registration.credential.digest().as_bytes();
  let registered = restarted_store.register_agent(registration).await.unwrap();
  let registration_hash: Vec<u8> = sqlx::query_scalar("SELECT credential_hash FROM agent_registrations WHERE id = $1")
    .bind(registered.credential_id.as_uuid())
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!(registration_hash, expected_hash);
  assert_ne!(registration_hash, [0x61; 32]);

  let sensitive_audit_fields: i64 = sqlx::query_scalar(
    "SELECT COUNT(*) FROM audit_facts \
     WHERE safe_metadata ?| ARRAY['credential', 'credential_hash', 'secret']",
  )
  .fetch_one(&database.pool)
  .await
  .unwrap();
  assert_eq!(sensitive_audit_fields, 0);
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn concurrent_enrollment_consumption_creates_exactly_one_agent() {
  let database = TestDatabase::migrated().await;
  let fixture = agent_credential_store_contract_fixture();
  seed_credential_pool(&database.pool, &fixture.enrollment).await;
  let store = PostgresStore::new(database.pool.clone());
  store
    .issue_agent_enrollment(management_mutation(fixture.enrollment.clone()))
    .await
    .unwrap();

  let request = |registration: u64, agent: u64, secret: u8| {
    RegisterAgent::new(
      FreshRegistrationCredential {
        id: id(registration),
        secret: CredentialSecret::from_bytes([secret; 32]),
      },
      id(agent),
      octacity_server_domain::AgentName::new(format!("concurrent-agent-{agent}")).unwrap(),
      AgentRegistrationProof::Enrollment {
        credential_id: fixture.enrollment.credential_id,
        credential: fixture.enrollment.credential.clone(),
      },
      octacity_server_store::AgentRegistrationInventory {
        platform: octacity_server_store::AgentPlatform::new("linux", "amd64").unwrap(),
        execution_contract_version: octacity_protocol::EXECUTION_CONTRACT_V1,
        inventory: registration_inventory(),
      },
      RegistrationValidity {
        registered_at: time(200),
        expires_at: time(900),
      },
    )
    .unwrap()
  };
  let left = store.clone();
  let right = store.clone();
  let (left_result, right_result) = tokio::join!(
    left.register_agent(request(710, 711, 0x71)),
    right.register_agent(request(720, 721, 0x72)),
  );
  let outcomes = [left_result, right_result];
  assert_eq!(outcomes.iter().filter(|outcome| outcome.is_ok()).count(), 1);
  assert_eq!(
    outcomes
      .iter()
      .filter(|outcome| matches!(outcome, Err(StoreError::CredentialRejected)))
      .count(),
    1
  );
  let agent_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agents")
    .fetch_one(&database.pool)
    .await
    .unwrap();
  let registration_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_registrations")
    .fetch_one(&database.pool)
    .await
    .unwrap();
  assert_eq!((agent_count, registration_count), (1, 1));
  database.cleanup().await;
}

async fn seed_credential_pool(pool: &PgPool, enrollment: &octacity_server_store::IssueAgentEnrollment) {
  sqlx::query(
    "INSERT INTO pools \
       (id, version, name, enabled, drain_state, admission_policy, concurrency_limit, created_at) \
     VALUES ($1, $2, 'credential-contract', true, 'accepting', '{}', 1, now())",
  )
  .bind(enrollment.pool_id.as_uuid())
  .bind(i64::try_from(enrollment.pool_version.get()).unwrap())
  .execute(pool)
  .await
  .unwrap();
}

fn registration_inventory() -> octacity_protocol::AgentInventory {
  serde_json::from_str::<octacity_protocol::RegisterAgentRequest>(include_str!(
    "../../../../shared/protocol-fixtures/coordinator/register-request-v1.json"
  ))
  .unwrap()
  .inventory
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn postgres_classifies_missing_fenced_and_expired_mutations() {
  let database = TestDatabase::migrated().await;
  let result = verify_classified_outcomes(&database.pool).await;
  database.cleanup().await;
  result.unwrap();
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn accepted_mutations_atomically_persist_replay_audit_and_outbox() {
  let database = TestDatabase::migrated().await;
  let result = verify_mutation_envelopes(&database.pool).await;
  database.cleanup().await;
  result.unwrap();
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn auxiliary_record_failure_rolls_back_the_domain_mutation() {
  let database = TestDatabase::migrated().await;
  let result = verify_auxiliary_failure_rollback(&database.pool).await;
  database.cleanup().await;
  result.unwrap();
}

async fn verify_classified_outcomes(pool: &PgPool) -> Result<(), Box<dyn std::error::Error>> {
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(pool, &fixture).await?;
  let store = PostgresAuthoritativeStore::new(pool.clone(), support::test_signer());

  let mut missing = fixture.request.clone();
  missing.trigger.trigger.id = id::<TriggerId>(999);
  assert_eq!(
    store.accept_trigger(missing).await.unwrap_err(),
    StoreError::NotFound {
      entity: EntityKind::Trigger
    }
  );

  store.accept_trigger(fixture.request.clone()).await?;
  let claim = JobClaim::new(
    id(500),
    LeaseFence::from_bytes([5; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(1_000), time(2_000))?,
  )?;
  let grant = match store.claim_ready_job(claim.clone()).await? {
    JobClaimOutcome::Claimed(grant) => *grant,
    JobClaimOutcome::Empty => return Err("seeded root Job was not claimable".into()),
  };
  let access = LeaseAccess {
    lease_id: grant.lease_id,
    fence: grant.fence,
    agent_id: grant.agent_id,
    registration_epoch: grant.registration_epoch,
  };
  let fenced = LeaseAccess {
    fence: LeaseFence::from_bytes([0xff; 32]),
    ..access
  };
  assert_eq!(
    store.append_job_events(one_event(fenced)).await.unwrap_err(),
    StoreError::Fenced { lease: grant.lease_id }
  );
  assert_eq!(
    store.append_job_events(one_event(access)).await.unwrap_err(),
    StoreError::Expired { lease: grant.lease_id }
  );
  Ok(())
}

async fn verify_mutation_envelopes(pool: &PgPool) -> Result<(), Box<dyn std::error::Error>> {
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(pool, &fixture).await?;
  let request = fixture.request.clone();
  let store = PostgresAuthoritativeStore::new(pool.clone(), support::test_signer());
  let accepted = store.accept_trigger(request.clone()).await?;
  let management = PostgresStore::new(pool.clone());
  let all_agents = management
    .list_agents(ListAgents::new(None, 10, AgentListVisibility::all())?)
    .await?;
  assert!(all_agents.agents.iter().any(|agent| agent.id == fixture.agent_id));
  let restricted_agents = management
    .list_agents(ListAgents::new(
      None,
      10,
      AgentListVisibility::restricted([fixture.agent_id])?,
    )?)
    .await?;
  assert_eq!(restricted_agents.agents.len(), 1);
  assert_eq!(restricted_agents.agents[0].id, fixture.agent_id);
  assert_eq!(restricted_agents.next_cursor, None);
  let pool_agents = management
    .list_agents(ListAgents::new(None, 10, AgentListVisibility::all())?.for_pool(Some(fixture.allowed_pool)))
    .await?;
  assert_eq!(
    pool_agents.agents.iter().map(|agent| agent.id).collect::<Vec<_>>(),
    vec![fixture.agent_id, fixture.expired_agent_id, fixture.revoked_agent_id],
    "Pool discovery includes every enrolled Agent regardless of registration readiness"
  );
  assert_eq!(pool_agents.agents[0].id, fixture.agent_id);
  let other_pool_agents = management
    .list_agents(ListAgents::new(None, 10, AgentListVisibility::all())?.for_pool(Some(id(999))))
    .await?;
  assert!(other_pool_agents.agents.is_empty());
  assert_eq!(
    management.current_agent_pool(fixture.allowed_pool).await?.id,
    fixture.allowed_pool
  );
  for visibility in [AgentListVisibility::restricted([id(999)])?, AgentListVisibility::none()] {
    let hidden = management.list_agents(ListAgents::new(None, 10, visibility)?).await?;
    assert!(hidden.agents.is_empty());
    assert_eq!(hidden.next_cursor, None);
  }
  let persisted_job_specs: Vec<Option<serde_json::Value>> =
    sqlx::query_scalar("SELECT signed_job_spec FROM jobs ORDER BY id")
      .fetch_all(pool)
      .await?;
  assert_eq!(persisted_job_specs.iter().filter(|spec| spec.is_some()).count(), 1);
  assert_eq!(persisted_job_specs.iter().filter(|spec| spec.is_none()).count(), 1);
  let claim = JobClaim::new(
    id(800),
    LeaseFence::from_bytes([8; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(1_000), time(253_402_300_799_000))?,
  )?;
  let grant = match store.claim_ready_job(claim.clone()).await? {
    JobClaimOutcome::Claimed(grant) => *grant,
    JobClaimOutcome::Empty => return Err("seeded root Job was not claimable".into()),
  };
  let detail = management.agent_detail(fixture.agent_id).await?;
  let current_execution = detail.current_execution.expect("claimed Job is the current execution");
  assert_eq!(current_execution.lease_id, grant.lease_id);
  assert_eq!(current_execution.job_id, grant.job_id);
  assert_eq!(current_execution.attempt_id, accepted.attempt_id);
  assert_eq!(current_execution.build_id, accepted.build_id);
  assert_eq!(
    current_execution.lease_state,
    octacity_server_store::AgentCurrentLeaseState::Active
  );
  let access = LeaseAccess {
    lease_id: grant.lease_id,
    fence: grant.fence,
    agent_id: grant.agent_id,
    registration_epoch: grant.registration_epoch,
  };
  let event = one_event(access);
  let appended = store.append_job_events(event.clone()).await?;
  let event_page = store
    .read_job_events(ReadJobEvents::new(
      grant.job_id,
      0,
      10,
      octacity_server_store::JobEventReadVisibility::all(),
    )?)
    .await?;
  assert_eq!(event_page.events.len(), 1);
  assert_eq!(event_page.events[0].sequence().get(), 1);
  assert_eq!(event_page.events[0].payload(), &json!({"state": "running"}));
  assert_eq!(event_page.cursor, 1);
  let restricted_event_page = store
    .read_job_events(ReadJobEvents::new(
      grant.job_id,
      0,
      10,
      octacity_server_store::JobEventReadVisibility::restricted([grant.job_id])?,
    )?)
    .await?;
  assert_eq!(restricted_event_page, event_page);
  for visibility in [
    octacity_server_store::JobEventReadVisibility::restricted([id(999)])?,
    octacity_server_store::JobEventReadVisibility::none(),
  ] {
    let hidden = store
      .read_job_events(ReadJobEvents::new(grant.job_id, 0, 10, visibility)?)
      .await?;
    assert!(hidden.events.is_empty());
    assert_eq!(hidden.cursor, 0);
  }
  let empty_page = store
    .read_job_events(ReadJobEvents::new(
      grant.job_id,
      1,
      10,
      octacity_server_store::JobEventReadVisibility::all(),
    )?)
    .await?;
  assert!(empty_page.events.is_empty());
  assert_eq!(empty_page.cursor, 1);
  let completion = JobCompletion {
    completion_id: octacity_server_store::IdempotencyKey::new("restart-completion")?,
    lease: access,
    final_sequence: Some(EventSequence::new(1)?),
    kind: JobCompletionKind::Succeeded,
    execution: None,
    completed_at: time(2_000),
  };
  let completed = store.complete_job(completion.clone()).await?;
  let signed_after_unblock: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM jobs WHERE signed_job_spec IS NOT NULL")
    .fetch_one(pool)
    .await?;
  assert_eq!(
    signed_after_unblock, 2,
    "the child is signed in the transaction that makes it ready"
  );
  let graph_before_restart =
    persisted_graph_state(pool, request.build.id.as_uuid(), request.attempt_id.as_uuid()).await?;

  assert_eq!(mutation_record_count(pool, "idempotency_records").await?, 4);
  assert_eq!(mutation_record_count(pool, "audit_facts").await?, 5);
  assert_eq!(mutation_record_count(pool, "outbox_entries").await?, 4);
  let topics: Vec<String> = sqlx::query_scalar("SELECT topic FROM outbox_entries ORDER BY topic")
    .fetch_all(pool)
    .await?;
  assert_eq!(
    topics,
    ["build.accepted", "job.claimed", "job.completed", "job.events-appended"]
  );

  drop(store);
  let recovered = PostgresAuthoritativeStore::new(pool.clone(), support::test_signer());
  assert_eq!(
    recovered.accept_trigger(request.clone()).await?.disposition,
    MutationDisposition::Replayed
  );
  assert_eq!(
    recovered.claim_ready_job(claim.clone()).await?,
    JobClaimOutcome::Claimed(Box::new(grant.clone()))
  );
  assert_eq!(recovered.append_job_events(event).await?, appended);
  assert_eq!(
    recovered
      .read_job_events(ReadJobEvents::new(
        grant.job_id,
        0,
        10,
        octacity_server_store::JobEventReadVisibility::all(),
      )?)
      .await?,
    event_page,
    "a fresh adapter must reconstruct the event page from durable state"
  );
  let mut expected_replay = completed.clone();
  expected_replay.disposition = MutationDisposition::Replayed;
  assert_eq!(recovered.complete_job(completion).await?, expected_replay);
  assert_eq!(
    persisted_graph_state(pool, request.build.id.as_uuid(), request.attempt_id.as_uuid(),).await?,
    graph_before_restart,
    "adapter restart and duplicate completion must not change graph state"
  );
  assert_eq!(completed.job_id, grant.job_id);
  assert_eq!(accepted.ready_jobs, [grant.job_id]);
  assert_eq!(mutation_record_count(pool, "idempotency_records").await?, 4);
  assert_eq!(mutation_record_count(pool, "audit_facts").await?, 5);
  assert_eq!(mutation_record_count(pool, "outbox_entries").await?, 4);

  let mismatched_claim = JobClaim {
    expires_at: time(253_402_300_798_999),
    ..claim
  };
  assert_eq!(
    recovered.claim_ready_job(mismatched_claim).await?,
    JobClaimOutcome::Claimed(Box::new(grant))
  );

  let child_claim = JobClaim::new(
    id(801),
    LeaseFence::from_bytes([9; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(3_000), time(253_402_300_799_000))?,
  )?;
  let child = match recovered.claim_ready_job(child_claim).await? {
    JobClaimOutcome::Claimed(grant) => *grant,
    JobClaimOutcome::Empty => return Err("unblocked child Job was not claimable".into()),
  };
  let child_access = LeaseAccess {
    lease_id: child.lease_id,
    fence: child.fence,
    agent_id: child.agent_id,
    registration_epoch: child.registration_epoch,
  };
  recovered.append_job_events(one_event(child_access)).await?;
  recovered
    .complete_job(JobCompletion {
      completion_id: IdempotencyKey::new("child-completion")?,
      lease: child_access,
      final_sequence: Some(EventSequence::new(1)?),
      kind: JobCompletionKind::Succeeded,
      execution: None,
      completed_at: time(4_000),
    })
    .await?;

  let build = recovered.build(request.build.id).await?;
  let attempt = recovered.attempt(request.attempt_id).await?;
  let child_diagnostics = recovered.job(child.job_id).await?;
  assert_eq!(build.state, BuildState::Succeeded);
  assert_eq!(attempt.state, AttemptState::Succeeded);
  assert_eq!(attempt.jobs.len(), 2);
  assert!(attempt.jobs.iter().all(|job| job.state == JobState::Succeeded));
  assert_eq!(child_diagnostics.event_cursor, 1);
  assert_eq!(child_diagnostics.assignment.unwrap().agent_id, fixture.agent_id);
  assert_eq!(child_diagnostics.terminal.unwrap().state, JobState::Succeeded);

  Ok(())
}

#[derive(Debug, Eq, PartialEq)]
struct PersistedGraphState {
  jobs: Vec<(uuid::Uuid, String, i64)>,
  ready_jobs: Vec<uuid::Uuid>,
  attempt: (String, i64),
  build: (String, i64),
}

async fn persisted_graph_state(
  pool: &PgPool,
  build_id: uuid::Uuid,
  attempt_id: uuid::Uuid,
) -> Result<PersistedGraphState, sqlx::Error> {
  Ok(PersistedGraphState {
    jobs: sqlx::query_as("SELECT id, state, version FROM jobs WHERE attempt_id = $1 ORDER BY id")
      .bind(attempt_id)
      .fetch_all(pool)
      .await?,
    ready_jobs: sqlx::query_scalar(
      "SELECT queue.job_id FROM ready_queue_entries AS queue \
       JOIN jobs AS job ON job.id = queue.job_id \
       WHERE job.attempt_id = $1 ORDER BY queue.job_id",
    )
    .bind(attempt_id)
    .fetch_all(pool)
    .await?,
    attempt: sqlx::query_as("SELECT state, version FROM attempts WHERE id = $1")
      .bind(attempt_id)
      .fetch_one(pool)
      .await?,
    build: sqlx::query_as("SELECT state, version FROM builds WHERE id = $1")
      .bind(build_id)
      .fetch_one(pool)
      .await?,
  })
}

async fn verify_auxiliary_failure_rollback(pool: &PgPool) -> Result<(), Box<dyn std::error::Error>> {
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(pool, &fixture).await?;
  sqlx::query(
    "ALTER TABLE audit_facts ADD CONSTRAINT reject_accept_trigger_audit \
     CHECK (operation <> 'accept-trigger')",
  )
  .execute(pool)
  .await?;

  let store = PostgresAuthoritativeStore::new(pool.clone(), support::test_signer());
  assert_eq!(
    store.accept_trigger(fixture.request.clone()).await.unwrap_err(),
    StoreError::Unavailable
  );
  for table in [
    "trigger_occurrences",
    "builds",
    "attempts",
    "jobs",
    "ready_queue_entries",
    "idempotency_records",
    "audit_facts",
    "outbox_entries",
  ] {
    assert_eq!(
      mutation_record_count(pool, table).await?,
      0,
      "{table} leaked partial state"
    );
  }

  sqlx::query("ALTER TABLE audit_facts DROP CONSTRAINT reject_accept_trigger_audit")
    .execute(pool)
    .await?;
  assert_eq!(
    store.accept_trigger(fixture.request).await?.disposition,
    MutationDisposition::Applied
  );
  Ok(())
}

async fn mutation_record_count(pool: &PgPool, table: &str) -> Result<i64, sqlx::Error> {
  let query = sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}"));
  sqlx::query_scalar(query).fetch_one(pool).await
}

fn one_event(lease: LeaseAccess) -> AppendJobEvents {
  AppendJobEvents::new(
    lease,
    vec![
      DurableJobEvent::new(
        EventSequence::new(1).unwrap(),
        JobEventKind::new("progress").unwrap(),
        time(1_500),
        json!({"state": "running"}),
      )
      .unwrap(),
    ],
    time(1_600),
  )
  .unwrap()
}

fn time(milliseconds: i64) -> Timestamp {
  Timestamp::from_unix_millis(milliseconds).unwrap()
}

fn id<T>(value: u64) -> T
where
  T: FromStr,
  T::Err: Debug,
{
  format!("00000000-0000-0000-0000-{value:012x}").parse().unwrap()
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn nul_bearing_job_output_survives_upgrade_replay_and_terminal_completion() {
  let database = TestDatabase::empty().await;
  let previous = sqlx::migrate::Migrator::with_migrations(
    octacity_server_store_postgres::MIGRATOR
      .iter()
      .filter(|migration| migration.version <= 117)
      .cloned()
      .collect(),
  );
  octacity_server_store_postgres::run_migrator(&database.pool, &previous)
    .await
    .unwrap();
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  store.accept_trigger(fixture.request.clone()).await.unwrap();
  let claim = JobClaim::new(
    id(980),
    LeaseFence::from_bytes([8; 32]),
    fixture.agent_id,
    fixture.registration_epoch,
    fixture.allowed_pool,
    compatible_snapshot(),
    LeaseWindow::new(time(1_000), time(253_402_300_799_000)).unwrap(),
  )
  .unwrap();
  let JobClaimOutcome::Claimed(grant) = store.claim_ready_job(claim).await.unwrap() else {
    panic!("seeded root Job must be claimable");
  };
  let access = LeaseAccess {
    lease_id: grant.lease_id,
    fence: grant.fence,
    agent_id: grant.agent_id,
    registration_epoch: grant.registration_epoch,
  };
  let legacy = one_event(access);
  store.append_job_events(legacy.clone()).await.unwrap();
  let lossless = sqlx::migrate::Migrator::with_migrations(
    octacity_server_store_postgres::MIGRATOR
      .iter()
      .filter(|migration| migration.version < 137)
      .cloned()
      .collect(),
  );
  octacity_server_store_postgres::run_migrator(&database.pool, &lossless)
    .await
    .unwrap();
  let event = DurableJobEvent::new(
    EventSequence::new(2).unwrap(),
    JobEventKind::new("runner").unwrap(),
    time(1_501),
    json!({"line\0key":"left\0right", "literal":r"\u0000", "nested":["\0", "😀"]}),
  )
  .unwrap();
  let request = AppendJobEvents::new(access, vec![event.clone()], time(1_601)).unwrap();
  let retained_outcome = store.append_job_events(request.clone()).await.unwrap();
  // A database could already contain these events before diagnostics were indexed.
  octacity_server_store_postgres::migrate(&database.pool)
    .await
    .expect("retained NUL-bearing output must survive the index migration");
  let next = DurableJobEvent::new(
    EventSequence::new(3).unwrap(),
    JobEventKind::new("runner").unwrap(),
    time(1_502),
    json!({"source":"runner", "event":{"category":"stdout", "data":"after\0upgrade"}}),
  )
  .unwrap();
  let appended = store
    .append_job_events(AppendJobEvents::new(access, vec![next.clone()], time(1_602)).unwrap())
    .await
    .expect("valid bounded JSON output must not prevent Job settlement");
  assert_eq!(appended.acknowledged_through.get(), 3);
  assert_eq!(appended.inserted, 1);
  let restarted = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  let retained = restarted
    .read_job_events(
      ReadJobEvents::new(
        grant.job_id,
        0,
        10,
        octacity_server_store::JobEventReadVisibility::all(),
      )
      .unwrap(),
    )
    .await
    .unwrap();
  assert_eq!(retained.events, vec![legacy.events[0].clone(), event.clone(), next]);
  assert_eq!(restarted.append_job_events(request).await.unwrap(), retained_outcome);
  let overlap = AppendJobEvents::new(access, retained.events, time(1_603)).unwrap();
  assert_eq!(restarted.append_job_events(overlap).await.unwrap().inserted, 0);
  let substituted = DurableJobEvent::new(
    event.sequence(),
    event.kind().clone(),
    event.occurred_at(),
    json!({"line":"changed"}),
  )
  .unwrap();
  assert!(matches!(
    restarted
      .append_job_events(AppendJobEvents::new(access, vec![substituted], time(1_603)).unwrap())
      .await,
    Err(StoreError::Conflict {
      entity: EntityKind::Job
    })
  ));
  restarted
    .complete_job(JobCompletion {
      completion_id: IdempotencyKey::new("nul-output-completion").unwrap(),
      lease: access,
      final_sequence: Some(appended.acknowledged_through),
      kind: JobCompletionKind::Failed(JobFailureClass::Execution),
      execution: None,
      completed_at: time(2_000),
    })
    .await
    .expect("acknowledged binary-bearing output must allow terminal completion");
  database.cleanup().await;
}
