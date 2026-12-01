#[async_trait]
impl CoordinatorClient for ReplayCoordinator {
  async fn register(
    &self,
    _inventory: &AgentInventory,
    _cancellation: CancellationToken,
  ) -> Result<Registration, CoordinatorError> {
    unreachable!()
  }

  async fn acquire_lease(
    &self,
    _registration: &Registration,
    _wait: Duration,
    _lease_safety_margin: Duration,
    _accept_jobs: bool,
    _snapshot: &octacity_protocol::HostSnapshot,
    _cancellation: CancellationToken,
  ) -> Result<AcquireLeaseResponse, CoordinatorError> {
    unreachable!()
  }

  async fn heartbeat(
    &self,
    _registration: &Registration,
    _lease: &octacity_protocol::LeaseAssignment,
    _snapshot: &HostSnapshot,
    _capacity: &HostCapacity,
    _lease_safety_margin: Duration,
    _cancellation: CancellationToken,
  ) -> Result<HeartbeatDirective, CoordinatorError> {
    unreachable!()
  }

  async fn append_events(
    &self,
    _registration: &Registration,
    _lease: &octacity_protocol::LeaseAssignment,
    events: &[octacity_protocol::AttemptEventEnvelope],
    _cancellation: CancellationToken,
  ) -> Result<AppendEventsResponse, CoordinatorError> {
    self
      .calls
      .lock()
      .unwrap()
      .push(events.iter().map(|event| event.stream_sequence).collect());
    if self.reject_permanently {
      return Err(CoordinatorError::Rejected {
        operation: "append job events",
        status: 403,
        code: "forbidden".to_owned(),
        message: "event append is not authorized".to_owned(),
        retryable: false,
      });
    }
    if self.fail_first.swap(false, Ordering::SeqCst) {
      return Err(CoordinatorError::Rejected {
        operation: "append job events",
        status: 503,
        code: "unavailable".to_owned(),
        message: "retry".to_owned(),
        retryable: true,
      });
    }
    Ok(AppendEventsResponse {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: "mock".to_owned(),
      acknowledged_sequence: events.last().unwrap().stream_sequence,
    })
  }

  async fn complete_lease(
    &self,
    _registration: &Registration,
    _lease: &octacity_protocol::LeaseAssignment,
    _completion: &CompleteLeaseRequest,
    _cancellation: CancellationToken,
  ) -> Result<(), CoordinatorError> {
    unreachable!()
  }
}

#[test]
fn recovery_removes_only_recognized_attempt_state() {
  let directory = tempfile::tempdir().unwrap();
  let jobs = directory.path().join("jobs");
  fs::create_dir(&jobs).unwrap();
  let fence = LeaseFence {
    lease_id: "lease-1".to_owned(),
    job_id: "job-1".to_owned(),
    attempt: 1,
    fencing_token: "fence-1".to_owned(),
  };
  let owned = jobs.join(attempt_directory(&fence));
  fs::create_dir(&owned).unwrap();
  let mut journal = JobJournal::create(&owned.join("journal.jsonl")).unwrap();
  journal.transition(JobLifecycleState::Preparing).unwrap();
  fs::create_dir(owned.join("events")).unwrap();
  fs::write(owned.join("events/00000000000000000001.json"), "event").unwrap();
  fs::write(owned.join("events/00000000000000000002.json"), "event").unwrap();
  fs::write(owned.join("completion.json"), "completion").unwrap();
  let foreign = jobs.join(format!("attempt-{}", "a".repeat(64)));
  fs::create_dir(&foreign).unwrap();
  fs::write(foreign.join("journal.jsonl"), "foreign").unwrap();

  let recovered = cleanup_incomplete_attempts(directory.path()).unwrap();
  assert_eq!(recovered.len(), 1);
  assert_eq!(recovered[0].attempt_id, attempt_directory(&fence));
  assert_eq!(recovered[0].last_state, JobLifecycleState::Preparing);
  assert_eq!(recovered[0].unacknowledged_events, 2);
  assert!(recovered[0].completion_persisted);
  assert!(!owned.exists());
  assert!(foreign.exists());
}

#[tokio::test]
async fn diagnostic_retention_evicts_old_attempts_but_preserves_active_and_foreign_files() {
  let state = tempfile::tempdir().unwrap();
  let work = tempfile::tempdir().unwrap();
  let coordinator = Arc::new(LifecycleCoordinator::default());
  let (_cache, mut lifecycle, lease, snapshot) = lifecycle_fixture(
    coordinator,
    Arc::new(NoopOutputPublisher),
    state.path(),
    work.path(),
    false,
  );
  lifecycle.config.diagnostics = crate::DiagnosticArchiveLimits {
    max_attempt_bytes: 4096,
    max_total_bytes: 8192,
    max_archives: 2,
  };
  for number in 1..=3 {
    let mut next = lease.clone();
    next.lease.attempt = number;
    next.lease.lease_id = format!("lease-{number}");
    lifecycle
      .run(next, snapshot.clone(), CancellationToken::new())
      .await
      .unwrap();
  }
  let root = state.path().join("diagnostics");
  let files = fs::read_dir(&root)
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .collect::<Vec<_>>();
  assert_eq!(files.len(), 2, "only the two newest attempt archives remain");
  let retained = files
    .iter()
    .map(|path| {
      let bytes = fs::read_to_string(path).unwrap();
      serde_json::from_str::<serde_json::Value>(bytes.lines().next().unwrap()).unwrap()["attempt"]
        .as_u64()
        .unwrap()
    })
    .collect::<std::collections::BTreeSet<_>>();
  assert_eq!(retained, std::collections::BTreeSet::from([2, 3]));
  let foreign = root.join(format!("attempt-{}.jsonl", "f".repeat(64)));
  fs::write(&foreign, "foreign").unwrap();
  let active_archive = files[0].clone();
  let active_root = state.path().join("jobs").join(active_archive.file_stem().unwrap());
  fs::create_dir(&active_root).unwrap();
  let active_bytes = fs::read(&active_archive).unwrap();
  let mut next = lease;
  next.lease.attempt = 4;
  next.lease.lease_id = "lease-4".to_owned();
  lifecycle.run(next, snapshot, CancellationToken::new()).await.unwrap();
  assert_eq!(
    fs::read(&active_archive).unwrap(),
    active_bytes,
    "active archive cannot be evicted"
  );
  assert_eq!(fs::read_to_string(foreign).unwrap(), "foreign");
  assert!(
    fs::read_dir(root)
      .unwrap()
      .filter_map(Result::ok)
      .map(|file| file.metadata().unwrap().len())
      .sum::<u64>()
      <= 8192
  );
}

#[tokio::test]
#[cfg(unix)]
async fn octa_stderr_survives_workspace_cleanup_in_the_private_attempt_archive() {
  let state = tempfile::tempdir().unwrap();
  let work = tempfile::tempdir().unwrap();
  let coordinator = Arc::new(LifecycleCoordinator {
    retain_codex_stderr: true,
    ..Default::default()
  });
  let (_cache, lifecycle, lease, snapshot) = lifecycle_fixture(
    coordinator.clone(),
    Arc::new(NoopOutputPublisher),
    state.path(),
    work.path(),
    false,
  );
  let outcome = lifecycle.run(lease, snapshot, CancellationToken::new()).await.unwrap();
  assert_eq!(outcome.status, JobCompletionStatus::Succeeded);
  assert_eq!(fs::read_dir(work.path()).unwrap().count(), 0);
  let archive = fs::read_dir(state.path().join("diagnostics"))
    .unwrap()
    .next()
    .unwrap()
    .unwrap()
    .path();
  let archive = fs::read_to_string(archive).unwrap();
  let rows = archive.lines().map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap());
  assert!(rows.into_iter().any(|row| row["type"] == "codex_stderr"
    && row["message"] == "Codex could not read the requirements\n"), "{archive}");
  let delivered = serde_json::to_string(&*coordinator.events.lock().unwrap()).unwrap();
  assert!(!delivered.contains("Codex could not read"));
}

#[tokio::test]
async fn diagnostic_byte_limit_marks_a_prefix_without_changing_job_outcome() {
  let state = tempfile::tempdir().unwrap();
  let work = tempfile::tempdir().unwrap();
  let coordinator = Arc::new(LifecycleCoordinator::default());
  let (_cache, mut lifecycle, lease, snapshot) = lifecycle_fixture(
    coordinator,
    Arc::new(NoopOutputPublisher),
    state.path(),
    work.path(),
    false,
  );
  lifecycle.config.diagnostics = crate::DiagnosticArchiveLimits {
    max_attempt_bytes: 1024,
    max_total_bytes: 4096,
    max_archives: 4,
  };
  let outcome = lifecycle.run(lease, snapshot, CancellationToken::new()).await.unwrap();
  assert_eq!(outcome.status, JobCompletionStatus::Succeeded);
  let archive = fs::read_dir(state.path().join("diagnostics"))
    .unwrap()
    .next()
    .unwrap()
    .unwrap()
    .path();
  let bytes = fs::read(archive).unwrap();
  assert!(bytes.len() <= 1024);
  let rows = std::str::from_utf8(&bytes)
    .unwrap()
    .lines()
    .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
    .collect::<Vec<_>>();
  assert!(rows.iter().any(|row| row["type"] == "event"));
  assert_eq!(rows.last().unwrap()["status"], "succeeded");
  assert_eq!(rows.last().unwrap()["truncated"], true);
}

#[tokio::test]
async fn timeout_retains_acknowledged_events_on_the_agent_without_lease_credentials() {
  // The fixture samples resources every millisecond until the one-second
  // timeout. Cover both a bounded prefix and space for the entire sampled stream;
  // its event count depends on filesystem speed and must not be assumed constant.
  for (archive_bytes, truncated) in [(1024, true), (1024 * 1024, false)] {
    let state_root = tempfile::tempdir().unwrap();
    let work_root = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(LifecycleCoordinator::default());
    let (_cache_root, mut lifecycle, mut lease, snapshot) = lifecycle_fixture(
      coordinator.clone(),
      Arc::new(NoopOutputPublisher),
      state_root.path(),
      work_root.path(),
      true,
    );
    lifecycle.config.diagnostics = crate::DiagnosticArchiveLimits {
      max_attempt_bytes: archive_bytes,
      max_total_bytes: archive_bytes,
      max_archives: 1,
    };
    let job_id = lease.lease.job_id.clone();
    let attempt = lease.lease.attempt;
    let octacity_protocol::VerifiedJobSpec::V1(spec) = &mut lease.spec else {
      panic!("legacy fixture");
    };
    spec.runtime.timeout_seconds = 1;
    let outcome = lifecycle.run(lease, snapshot, CancellationToken::new()).await.unwrap();
    assert_eq!(outcome.status, JobCompletionStatus::TimedOut);
    let files = fs::read_dir(state_root.path().join("diagnostics"))
      .expect("diagnostic archive survives cleanup")
      .map(|entry| entry.unwrap().path())
      .collect::<Vec<_>>();
    assert_eq!(files.len(), 1);
    let bytes = fs::read_to_string(&files[0]).unwrap();
    assert!(bytes.len() as u64 <= archive_bytes);
    let rows = bytes
      .lines()
      .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
      .collect::<Vec<_>>();
    assert_eq!(rows[0]["format"], "octacity-attempt-diagnostics");
    assert_eq!(rows[0]["version"], 1);
    assert_eq!(rows[0]["coverage"], "observed_runner_events");
    assert_eq!(rows[0]["job_id"], job_id);
    assert_eq!(rows[0]["attempt"], attempt);
    let events = coordinator.events.lock().unwrap();
    let archived = rows.iter().filter(|row| row["type"] == "event").collect::<Vec<_>>();
    assert!(!archived.is_empty(), "the acknowledged prefix must survive cleanup");
    if truncated {
      assert!(archived.len() < events.len());
    } else {
      assert_eq!(archived.len(), events.len());
    }
    for (saved, delivered) in archived.iter().zip(events.iter()) {
      assert_eq!(saved["sequence"], delivered.stream_sequence);
      assert_eq!(saved["kind"], serde_json::to_value(&delivered.kind).unwrap());
      assert!(saved.get("lease_id").is_none());
      assert!(saved.get("fencing_token").is_none());
    }
    assert_eq!(rows.last().unwrap()["status"], "timed_out");
    assert_eq!(rows.last().unwrap()["truncated"], truncated);
    assert!(fs::read_dir(state_root.path().join("jobs")).unwrap().next().is_none());
  }
}

#[tokio::test]
async fn timeout_completion_replays_the_same_document_after_retryable_service_failures() {
  let state_root = tempfile::tempdir().unwrap();
  let work_root = tempfile::tempdir().unwrap();
  let coordinator = Arc::new(LifecycleCoordinator {
    completion_failures: 2,
    ..LifecycleCoordinator::default()
  });
  let (_cache_root, lifecycle, mut lease, snapshot) = lifecycle_fixture(
    coordinator.clone(), Arc::new(NoopOutputPublisher), state_root.path(), work_root.path(), true,
  );
  let octacity_protocol::VerifiedJobSpec::V1(spec) = &mut lease.spec else {
    panic!("fixture must use the legacy JobSpec");
  };
  spec.runtime.timeout_seconds = 1;
  let result = tokio::time::timeout(Duration::from_secs(30),
    lifecycle.run(lease, snapshot, CancellationToken::new())).await.unwrap();
  assert!(result.is_ok(), "retryable completion failure must not abandon the timeout: {result:?}");
  assert_eq!(result.unwrap().status, JobCompletionStatus::TimedOut);
  let requests = coordinator.completions.lock().unwrap();
  assert_eq!(requests.len(), 3);
  for request in requests.iter() {
    assert_eq!(request.status, JobCompletionStatus::TimedOut);
    assert_eq!(serde_json::to_value(request).unwrap(), serde_json::to_value(&requests[0]).unwrap(),
      "delivery retries must reuse the saved request, fence and completion identity");
  }
  assert_eq!(lifecycle_states(&coordinator.events.lock().unwrap()).iter()
    .filter(|state| **state == JobLifecycleState::Running).count(), 1);
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
  assert!(fs::read_dir(state_root.path().join("jobs")).unwrap().next().is_none());
}

#[tokio::test]
async fn completion_replay_stops_at_authoritative_lease_loss_after_service_failure() {
  for (code, expected) in [("lease_fenced", LeaseMonitorOutcome::Fenced), ("lease_expired", LeaseMonitorOutcome::Expired)] {
    let state_root = tempfile::tempdir().unwrap();
    let work_root = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(LifecycleCoordinator {
      completion_failures: 1, completion_lease_loss: Some(code), ..LifecycleCoordinator::default()
    });
    let (_cache_root, lifecycle, lease, snapshot) = lifecycle_fixture(
      coordinator.clone(), Arc::new(NoopOutputPublisher), state_root.path(), work_root.path(), false,
    );
    let error = tokio::time::timeout(Duration::from_secs(30),
      lifecycle.run(lease, snapshot, CancellationToken::new())).await.unwrap().unwrap_err();
    assert!(matches!(error, JobLifecycleError::LeaseLost(actual) if actual == expected),
      "completion fencing must remain an attempt-scoped loss: {error:?}");
    assert_eq!(coordinator.completions.lock().unwrap().len(), 2);
    assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
    let attempt = fs::read_dir(state_root.path().join("jobs")).unwrap().next().unwrap().unwrap().path();
    assert!(attempt.join("completion.json").is_file());
    let archive = fs::read_dir(state_root.path().join("diagnostics")).unwrap().next().unwrap().unwrap().path();
    let bytes = fs::read(&archive).unwrap();
    let text = std::str::from_utf8(&bytes).unwrap();
    let terminal: serde_json::Value = serde_json::from_str(text.lines().last().unwrap()).unwrap();
    assert_eq!(terminal["status"], "interrupted", "fenced delivery cannot claim an acknowledged completion");
    cleanup_incomplete_attempts(state_root.path()).unwrap();
    assert_eq!(fs::read(archive).unwrap(), bytes, "startup recovery must preserve diagnostic evidence");
  }
}

#[tokio::test]
async fn backend_start_failure_retains_proof_that_no_task_was_started() {
  for exit_before_hello in [false, true] {
    let state_root = tempfile::tempdir().unwrap();
    let work_root = tempfile::tempdir().unwrap();
    let coordinator = Arc::new(LifecycleCoordinator::default());
    coordinator.fail_backend_start.store(!exit_before_hello, Ordering::SeqCst);
    coordinator.exit_before_hello.store(exit_before_hello, Ordering::SeqCst);
    let (_cache_root, lifecycle, lease, snapshot) = lifecycle_fixture(
      coordinator.clone(),
      Arc::new(NoopOutputPublisher),
      state_root.path(),
      work_root.path(),
      false,
    );
    let outcome = lifecycle.run(lease, snapshot, CancellationToken::new()).await.unwrap();
    assert_eq!(outcome.status, JobCompletionStatus::InfrastructureFailed);
    let events = coordinator.events.lock().unwrap();
    let wire = serde_json::to_value(&*events).unwrap();
    let proof = wire.as_array().unwrap().iter().find(|item| {
      item["kind"]["event"]["type"] == "execution_not_started"
    }).expect("a backend startup refusal must be durably distinguishable from missing accounting after execution");
    assert!(proof["kind"]["event"]["elapsed_millis"].as_u64().is_some());
    assert!(!wire.to_string().contains("private image registry diagnostic"));
    assert!(!lifecycle_states(&events).contains(&JobLifecycleState::Running));
    let completions = coordinator.completions.lock().unwrap();
    assert_eq!(completions.len(), 1);
    assert_eq!(completions[0].last_event_sequence, events.last().unwrap().stream_sequence);
    assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
  }
}

#[tokio::test]
async fn backend_start_timeout_retains_the_preparation_reason_and_timeout_completion() {
  let state_root = tempfile::tempdir().unwrap();
  let work_root = tempfile::tempdir().unwrap();
  let coordinator = Arc::new(LifecycleCoordinator::default());
  coordinator.timeout_backend_start.store(true, Ordering::SeqCst);
  let (_cache_root, lifecycle, lease, snapshot) = lifecycle_fixture(
    coordinator.clone(),
    Arc::new(NoopOutputPublisher),
    state_root.path(),
    work_root.path(),
    false,
  );
  let outcome = lifecycle.run(lease, snapshot, CancellationToken::new()).await.unwrap();
  let events = coordinator.events.lock().unwrap();
  let wire = serde_json::to_value(&*events).unwrap();
  let proofs = wire.as_array().unwrap().iter().filter(|item| {
    item["kind"]["event"]["type"] == "execution_not_started"
  }).collect::<Vec<_>>();
  assert_eq!(proofs.len(), 1, "backend startup timeout must retain positive no-Start evidence");
  assert_eq!(proofs[0]["kind"]["event"]["reason"], "environment_timeout");
  assert!(proofs[0]["kind"]["event"]["elapsed_millis"].as_u64().is_some());
  assert!(!wire.to_string().contains("private backend startup diagnostic"));
  assert!(!lifecycle_states(&events).contains(&JobLifecycleState::Running));
  assert_eq!(outcome.status, JobCompletionStatus::TimedOut);
  let completions = coordinator.completions.lock().unwrap();
  assert_eq!(completions.len(), 1);
  assert_eq!(completions[0].status, JobCompletionStatus::TimedOut);
  assert_eq!(completions[0].last_event_sequence, events.last().unwrap().stream_sequence);
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
}

#[test]
fn stable_completion_identity_contains_no_server_controlled_text() {
  let fence = LeaseFence {
    lease_id: "../lease\n".to_owned(),
    job_id: "job".to_owned(),
    attempt: 1,
    fencing_token: "../../fence".to_owned(),
  };
  let attempt = attempt_directory(&fence);
  assert!(is_attempt_directory(&attempt));
  assert_eq!(completion_id(&fence).len(), 75);
}

#[tokio::test]
async fn network_failure_replays_without_loss_or_reordering() {
  const EVENT_COUNT: u64 = 12;

  let directory = tempfile::tempdir().unwrap();
  let attempt_root = directory.path().join("attempt");
  fs::create_dir(&attempt_root).unwrap();
  let fence = LeaseFence {
    lease_id: "lease-1".to_owned(),
    job_id: "job-1".to_owned(),
    attempt: 1,
    fencing_token: "fence-1".to_owned(),
  };
  let spool = Arc::new(Mutex::new(
    EventSpool::create(
      attempt_root,
      fence.clone(),
      SpoolLimits {
        max_bytes: 16 * 1024,
        max_records: 3,
        batch_bytes: 8 * 1024,
        batch_records: 2,
      },
    )
    .unwrap(),
  ));
  let coordinator = Arc::new(ReplayCoordinator {
    fail_first: AtomicBool::new(true),
    reject_permanently: false,
    calls: StdMutex::new(Vec::new()),
  });
  let lease = octacity_protocol::LeaseAssignment {
    lease_id: fence.lease_id.clone(),
    job_id: fence.job_id.clone(),
    attempt: fence.attempt,
    fencing_token: fence.fencing_token.clone(),
    issued_at: 1,
    expires_at: u64::MAX,
    signed_job_spec: octacity_protocol::SignedEnvelope {
      key_id: "unused".to_owned(),
      algorithm: "unused".to_owned(),
      payload: String::new(),
      signature: String::new(),
    },
    protected_inputs: Vec::new(),
  };
  let work_available = Arc::new(Notify::new());
  let (progress_sender, progress) = watch::channel(0_u64);
  let stop = CancellationToken::new();
  let delivery = DeliveryTask {
    coordinator: coordinator.clone(),
    registration: Registration {
      agent_id: "agent-1".to_owned(),
      registration_id: "registration-1".to_owned(),
      max_retry_delay: Duration::from_secs(1),
      execution_contract_version: octacity_protocol::EXECUTION_CONTRACT_V1,
    },
    lease,
    spool: spool.clone(),
    work_available: work_available.clone(),
    progress: progress_sender,
    retry_delay: Duration::from_millis(1),
    stop: stop.clone(),
  }
  .spawn();
  // More than three spool capacities exercises repeated backpressure and
  // batching without making this correctness test a durable-disk benchmark.
  tokio::time::timeout(Duration::from_secs(30), async {
    for runner_sequence in 1..=EVENT_COUNT {
      append(
        &spool,
        &work_available,
        &progress,
        AttemptEventKind::Runner {
          event: RunnerEventPayload {
            schema_version: 3,
            sequence: runner_sequence,
            timestamp: "2026-09-11T12:00:00Z".to_owned(),
            category: "stdout".to_owned(),
            data: serde_json::Map::new(),
          },
        },
        &stop,
      )
      .await
      .unwrap();
    }
    flush(&spool, &work_available, &progress, &stop).await.unwrap();
  })
  .await
  .unwrap_or_else(|_| panic!("delivery timed out after calls {:?}", coordinator.calls.lock().unwrap()));
  stop.cancel();
  work_available.notify_waiters();
  delivery.await.unwrap().unwrap();

  let calls = coordinator.calls.lock().unwrap();
  let minimum_calls = EVENT_COUNT.div_ceil(2) as usize + 1;
  assert!(calls.len() >= minimum_calls);
  assert_eq!(calls[1], calls[0]);
  assert!(
    calls
      .iter()
      .all(|batch| batch.windows(2).all(|pair| pair[1] == pair[0] + 1))
  );
  let delivered = calls.iter().skip(1).flatten().copied().collect::<Vec<_>>();
  assert_eq!(delivered, (1..=EVENT_COUNT).collect::<Vec<_>>());
}

#[tokio::test]
async fn permanent_event_rejection_stops_delivery_without_a_retry_loop() {
  let directory = tempfile::tempdir().unwrap();
  let attempt_root = directory.path().join("attempt");
  fs::create_dir(&attempt_root).unwrap();
  let fence = LeaseFence {
    lease_id: "lease-1".to_owned(),
    job_id: "job-1".to_owned(),
    attempt: 1,
    fencing_token: "fence-1".to_owned(),
  };
  let spool = Arc::new(Mutex::new(
    EventSpool::create(
      attempt_root,
      fence.clone(),
      SpoolLimits {
        max_bytes: 16 * 1024,
        max_records: 3,
        batch_bytes: 8 * 1024,
        batch_records: 2,
      },
    )
    .unwrap(),
  ));
  spool
    .lock()
    .await
    .append(AttemptEventKind::Agent {
      event: AgentLifecycleEvent::StateChanged {
        state: JobLifecycleState::Preparing,
      },
    })
    .unwrap();
  let coordinator = Arc::new(ReplayCoordinator {
    fail_first: AtomicBool::new(false),
    reject_permanently: true,
    calls: StdMutex::new(Vec::new()),
  });
  let work_available = Arc::new(Notify::new());
  let (progress, _) = watch::channel(0_u64);
  let stop = CancellationToken::new();
  let delivery = DeliveryTask {
    coordinator: coordinator.clone(),
    registration: Registration {
      agent_id: "agent-1".to_owned(),
      registration_id: "registration-1".to_owned(),
      max_retry_delay: Duration::from_secs(1),
      execution_contract_version: octacity_protocol::EXECUTION_CONTRACT_V1,
    },
    lease: octacity_protocol::LeaseAssignment {
      lease_id: fence.lease_id,
      job_id: fence.job_id,
      attempt: fence.attempt,
      fencing_token: fence.fencing_token,
      issued_at: 1,
      expires_at: u64::MAX,
      signed_job_spec: octacity_protocol::SignedEnvelope {
        key_id: "unused".to_owned(),
        algorithm: "unused".to_owned(),
        payload: String::new(),
        signature: String::new(),
      },
      protected_inputs: Vec::new(),
    },
    spool,
    work_available: work_available.clone(),
    progress,
    retry_delay: Duration::from_millis(1),
    stop,
  }
  .spawn();
  work_available.notify_one();

  let error = tokio::time::timeout(Duration::from_secs(1), delivery)
    .await
    .unwrap()
    .unwrap()
    .unwrap_err();
  assert!(matches!(
    error,
    JobLifecycleError::Coordinator(CoordinatorError::Rejected { retryable: false, .. })
  ));
  assert_eq!(coordinator.calls.lock().unwrap().len(), 1);
}

#[test]
fn validates_lifecycle_configuration_boundaries() {
  let state = tempfile::tempdir().unwrap();
  let valid = JobLifecycleConfig {
    state_root: state.path().to_owned(),
    event_channel_capacity: 1,
    event_retry_delay: Duration::from_millis(1),
    diagnostics: crate::DiagnosticArchiveLimits { max_attempt_bytes: 16 * 1024, max_total_bytes: 64 * 1024, max_archives: 4 },
    spool: SpoolLimits {
      max_bytes: 1024,
      max_records: 2,
      batch_bytes: 512,
      batch_records: 1,
    },
    lease_monitor: LeaseMonitorPolicy {
      heartbeat_interval: Duration::from_millis(1),
      lease_safety_margin: Duration::from_millis(2),
    },
  };
  assert!(valid.validate().is_ok());

  let mut invalid = valid.clone();
  invalid.state_root = PathBuf::from("relative");
  assert!(invalid.validate().unwrap_err().to_string().contains("state_root"));
  invalid = valid.clone();
  invalid.event_channel_capacity = 0;
  assert!(invalid.validate().unwrap_err().to_string().contains("channel capacity"));
  invalid = valid.clone();
  invalid.spool.batch_records = 3;
  assert!(invalid.validate().unwrap_err().to_string().contains("batch"));
  invalid = valid;
  invalid.lease_monitor.heartbeat_interval = invalid.lease_monitor.lease_safety_margin;
  assert!(invalid.validate().unwrap_err().to_string().contains("shorter"));
}

#[test]
fn maps_runner_items_and_terminal_statuses_without_losing_meaning() {
  assert_eq!(runner_status(RunStatus::Failed), JobCompletionStatus::Failed);
  assert_eq!(job_error_status(&JobError::Cancelled), JobCompletionStatus::Cancelled);
  assert_eq!(job_error_status(&JobError::TimedOut), JobCompletionStatus::TimedOut);
  assert_eq!(
    job_error_status(&JobError::Invalid("broken".to_owned())),
    JobCompletionStatus::InfrastructureFailed
  );
  assert!(matches!(
    stream_kind(RunnerStreamItem::AccountingUnavailable {
      consecutive_failures: 3,
    }),
    AttemptEventKind::Agent {
      event: AgentLifecycleEvent::AccountingUnavailable {
        consecutive_failures: 3
      }
    }
  ));
  assert!(!fatal_lease(&LeaseMonitorOutcome::Cancelled));
  assert!(!fatal_lease(&LeaseMonitorOutcome::Stopped));
  assert!(fatal_lease(&LeaseMonitorOutcome::Fenced));
  assert!(fatal_lease(&LeaseMonitorOutcome::Expired));
  assert!(fatal_lease(&LeaseMonitorOutcome::Shutdown));
}

#[tokio::test]
async fn classifies_delivery_task_termination_and_stops_only_once() {
  assert!(matches!(
    delivery_failure(Ok(Ok(()))),
    JobLifecycleError::Invalid(message) if message.contains("stopped before")
  ));
  assert!(matches!(
    delivery_failure(Ok(Err(JobLifecycleError::Invalid("delivery".to_owned())))),
    JobLifecycleError::Invalid(message) if message == "delivery"
  ));
  let join_error = tokio::spawn(async { panic!("delivery panic") }).await.unwrap_err();
  assert!(matches!(delivery_failure(Err(join_error)), JobLifecycleError::Join(_)));

  let stop = CancellationToken::new();
  let work = Notify::new();
  let mut task = tokio::spawn(async { Ok(()) });
  let mut finished = true;
  stop_delivery(&stop, &work, &mut task, &mut finished).await.unwrap();
  assert!(stop.is_cancelled());
  task.await.unwrap().unwrap();
}
