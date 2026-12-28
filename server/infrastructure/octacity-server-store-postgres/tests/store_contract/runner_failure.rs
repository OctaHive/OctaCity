use super::*;
use octacity_server_domain::{AttemptId, JobId, LeaseId};
use octacity_server_store::{
  ClaimExpiredLeases, FactoryRunnerFailure, FactoryRunnerFailureReadStore as _, JobEventReadVisibility, LeaseGrant,
  LeaseRecoveryAction, LeaseRecoveryStore as _, RecoverExpiredLease, WorkerOwner,
};

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn job_image_is_read_from_the_exact_retained_runtime_and_respects_visibility() {
  let database = TestDatabase::migrated().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  let store = PostgresAuthoritativeStore::new(database.pool.clone(), support::test_signer());
  store.accept_trigger(fixture.request.clone()).await.unwrap();
  let attempt = fixture.request.attempt_id;
  let job = JobId::from_uuid(
    sqlx::query_scalar("SELECT id FROM jobs WHERE attempt_id = $1 LIMIT 1")
      .bind(attempt.as_uuid())
      .fetch_one(&database.pool)
      .await
      .unwrap(),
  )
  .unwrap();
  let reader = PostgresStore::new(database.pool.clone());
  let image = format!("local.octacity/factory-delivery@sha256:{}", "a".repeat(64));
  for target in [
    json!({"mode":"oci","platform":{"os":"linux","architecture":"arm64"},"isolation":"hypervisor","image":image}),
    json!({"mode":"virtualization","host_platform":{"os":"macos","architecture":"arm64"},
      "target_platform":{"os":"linux","architecture":"arm64"},"immutable_image":image,
      "required_guarantees":octacity_protocol::guarantees_for(octacity_protocol::ExecutionMode::Virtualization)}),
  ] {
    sqlx::query(
      "UPDATE jobs SET job_spec_template = jsonb_set(job_spec_template, '{policy,runtime,target}', $2)
      WHERE id = $1",
    )
    .bind(job.as_uuid())
    .bind(sqlx::types::Json(target))
    .execute(&database.pool)
    .await
    .unwrap();
    assert_eq!(
      reader
        .read_job_image(job, attempt, JobEventReadVisibility::all())
        .await
        .unwrap(),
      Some(image.clone()),
    );
    assert_eq!(
      reader
        .read_job_image(job, attempt, JobEventReadVisibility::none())
        .await
        .unwrap(),
      None,
    );
    assert_eq!(
      reader
        .read_job_image(job, AttemptId::generate(), JobEventReadVisibility::all())
        .await
        .unwrap(),
      None,
    );
  }
  database.cleanup().await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn runner_failure_belongs_to_the_completing_lease_and_failed_step() {
  assert_restored_runner_failure(
    5,
    JobFailureClass::Execution,
    vec![typed_diagnostic("codex_output_malformed_json")],
    None,
  )
  .await;
  assert_restored_runner_failure(
    5,
    JobFailureClass::Execution,
    vec![legacy_diagnostic(1)],
    Some(FactoryRunnerFailure::CodexOutputInvalid),
  )
  .await;
  assert_restored_runner_failure(
    6,
    JobFailureClass::Execution,
    vec![typed_diagnostic("codex_output_malformed_json")],
    Some(FactoryRunnerFailure::CodexOutputMalformedJson),
  )
  .await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn persisted_decoder_failure_survives_agent_publication_failure() {
  let mut diagnostic = typed_diagnostic("codex_output_malformed_json");
  diagnostic["message"] = json!("stdout ended at\0the decoder");
  assert_restored_runner_failure(
    6,
    JobFailureClass::Infrastructure,
    vec![diagnostic],
    Some(FactoryRunnerFailure::CodexOutputMalformedJson),
  )
  .await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn invalid_typed_codes_cannot_replace_the_valid_runner_failure() {
  assert_restored_runner_failure(
    6,
    JobFailureClass::Execution,
    vec![
      typed_diagnostic("codex_output_malformed_json"),
      typed_diagnostic("codex_output_invalid"),
      typed_diagnostic("unknown_failure_code"),
    ],
    Some(FactoryRunnerFailure::CodexOutputMalformedJson),
  )
  .await;
  assert_restored_runner_failure(
    6,
    JobFailureClass::Execution,
    vec![typed_diagnostic("codex_output_invalid")],
    None,
  )
  .await;
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn legacy_runner_failure_survives_later_unclassified_diagnostics() {
  for schema in [4, 5] {
    assert_restored_runner_failure(
      schema,
      JobFailureClass::Execution,
      vec![
        legacy_diagnostic(1),
        json!({"run_id":0,"step_id":1,"level":"error","message":"Error saving the diagnostic archive"}),
      ],
      Some(FactoryRunnerFailure::CodexOutputInvalid),
    )
    .await;
  }
}

#[tokio::test]
#[ignore = "requires an explicitly configured disposable PostgreSQL service"]
async fn version_six_runner_failure_requires_a_typed_code() {
  assert_restored_runner_failure(6, JobFailureClass::Execution, vec![legacy_diagnostic(1)], None).await;
}

async fn assert_restored_runner_failure(
  schema: u16,
  terminal_class: JobFailureClass,
  diagnostics: Vec<serde_json::Value>,
  expected: Option<FactoryRunnerFailure>,
) {
  let database = TestDatabase::before_runner_failure_index().await;
  let fixture = authoritative_store_contract_fixture();
  seed_authoritative_prerequisites(&database.pool, &fixture)
    .await
    .unwrap();
  sqlx::query("UPDATE build_configuration_versions SET retry_max_attempts=2, retries_infrastructure=true")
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
      LeaseId::generate(),
      LeaseFence::from_bytes([19; 32]),
      fixture.agent_id,
      fixture.registration_epoch,
      fixture.allowed_pool,
      compatible_snapshot(),
      LeaseWindow::new(time(base + start), time(base + end)).unwrap(),
    )
    .unwrap()
  };
  let JobClaimOutcome::Claimed(first) = store.claim_ready_job(claim(1_000, 61_000)).await.unwrap() else {
    panic!("first lease");
  };
  let append = |grant: &LeaseGrant, events, accepted| {
    AppendJobEvents::new(
      LeaseAccess {
        lease_id: grant.lease_id,
        fence: grant.fence,
        agent_id: grant.agent_id,
        registration_epoch: grant.registration_epoch,
      },
      events,
      time(base + accepted),
    )
    .unwrap()
  };
  let step = |step, status| json!({"type":"step_finished","run_id":0,"step":{"id":step},"status":status});
  let finished = || json!({"type":"run_finished","run_id":0,"status":"failed"});
  store
    .append_job_events(append(
      &first,
      vec![
        runner_event(5, 1, "diagnostic", legacy_diagnostic(1), base + 2_000),
        runner_event(5, 2, "execution", step(1, "failed"), base + 2_000),
        runner_event(5, 3, "execution", finished(), base + 2_000),
      ],
      2_000,
    ))
    .await
    .unwrap();
  let expired = store
    .claim_expired_leases(
      ClaimExpiredLeases::new(
        WorkerOwner::new("runner-diagnostics").unwrap(),
        time(base + 62_000),
        time(base + 63_000),
        1,
      )
      .unwrap(),
    )
    .await
    .unwrap()
    .pop()
    .unwrap();
  assert_eq!(
    store
      .recover_expired_lease(RecoverExpiredLease {
        claim: expired,
        recovered_at: time(base + 62_001)
      })
      .await
      .unwrap()
      .action,
    LeaseRecoveryAction::Requeued
  );
  let JobClaimOutcome::Claimed(second) = store.claim_ready_job(claim(64_000, 124_000)).await.unwrap() else {
    panic!("replacement lease");
  };
  assert_eq!(second.job_id, first.job_id);
  let event = |sequence, category, data| runner_event(schema, sequence, category, data, base + 65_000);
  let mut events = vec![
    event(4, "diagnostic", legacy_diagnostic(0)),
    event(5, "execution", step(0, "success")),
  ];
  for diagnostic in diagnostics {
    let next = events.last().unwrap().sequence().get() + 1;
    events.push(event(next, "diagnostic", diagnostic));
  }
  if expected.is_some() {
    // The cause lies outside the old one-page tail by the time the Job ends.
    let next = events.last().unwrap().sequence().get() + 1;
    for sequence in next..=next + octacity_server_store::MAX_JOB_EVENT_READ_PAGE_SIZE as u64 {
      events.push(event(
        sequence,
        "execution",
        json!({"type":"progress","run_id":0,"step_id":1}),
      ));
    }
  }
  let next = events.last().unwrap().sequence().get() + 1;
  events.extend([
    event(next, "execution", step(1, "failed")),
    event(next + 1, "execution", finished()),
  ]);
  for batch in events.chunks(octacity_server_store::MAX_JOB_EVENT_BATCH_SIZE) {
    store
      .append_job_events(append(&second, batch.to_vec(), 65_001))
      .await
      .unwrap();
  }
  store
    .complete_job(JobCompletion {
      completion_id: IdempotencyKey::new("runner-failure-completion").unwrap(),
      lease: LeaseAccess {
        lease_id: second.lease_id,
        fence: second.fence,
        agent_id: second.agent_id,
        registration_epoch: second.registration_epoch,
      },
      final_sequence: Some(EventSequence::new(next + 1).unwrap()),
      kind: JobCompletionKind::Failed(terminal_class),
      execution: None,
      completed_at: time(base + 66_000),
    })
    .await
    .unwrap();
  octacity_server_store_postgres::migrate(&database.pool).await.unwrap();
  // Reopen the store. A single physical connection lets PostgreSQL flush
  // its counters for the exact query before the index assertion.
  let lookup = sqlx::postgres::PgPoolOptions::new()
    .max_connections(1)
    .connect_with(database.pool.connect_options().as_ref().clone())
    .await
    .unwrap();
  sqlx::query("ANALYZE job_events").execute(&lookup).await.unwrap();
  let reader = PostgresStore::new(lookup.clone());
  assert_eq!(
    reader
      .read_terminal_runner_failure(second.job_id, fixture.request.attempt_id, JobEventReadVisibility::all())
      .await
      .unwrap(),
    expected
  );
  assert_eq!(
    reader
      .read_terminal_runner_failure(
        second.job_id,
        fixture.request.attempt_id,
        JobEventReadVisibility::none()
      )
      .await
      .unwrap(),
    None,
  );
  if schema == 6 && expected.is_some() {
    sqlx::query("SELECT pg_stat_force_next_flush()")
      .execute(&lookup)
      .await
      .unwrap();
    let reads: Option<i64> = sqlx::query_scalar(
      "SELECT idx_scan FROM pg_stat_user_indexes WHERE indexrelname = 'job_events_runner_failure_evidence'",
    )
    .fetch_optional(&lookup)
    .await
    .unwrap();
    assert!(
      reads.is_some_and(|reads| reads > 0),
      "diagnostic read must use the selective index: {reads:?}"
    );
  }
  lookup.close().await;
  database.cleanup().await;
}

fn legacy_diagnostic(step_id: u64) -> serde_json::Value {
  json!({"run_id":0,"step_id":step_id,"level":"error",
    "message":"Command execution error: invalid Codex stdout stream"})
}

fn typed_diagnostic(code: &str) -> serde_json::Value {
  json!({"run_id":0,"step_id":1,"level":"error","message":"changed human wording","failure_code":code})
}

fn runner_event(schema: u16, sequence: u64, category: &str, data: serde_json::Value, at: i64) -> DurableJobEvent {
  DurableJobEvent::new(
    EventSequence::new(sequence).unwrap(),
    JobEventKind::new("runner").unwrap(),
    time(at),
    json!({"source":"runner","event":{"schema_version":schema,"sequence":sequence,
      "timestamp":"1970-01-01T00:00:00Z","category":category,"data":data}}),
  )
  .unwrap()
}
