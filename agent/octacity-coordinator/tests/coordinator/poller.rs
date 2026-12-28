struct ScriptedClient {
  leases: Mutex<VecDeque<Result<AcquireLeaseResponse, CoordinatorError>>>,
  heartbeats: Mutex<VecDeque<Result<HeartbeatDirective, CoordinatorError>>>,
}

#[async_trait]
impl CoordinatorClient for ScriptedClient {
  async fn register(
    &self,
    _inventory: &AgentInventory,
    _cancellation: CancellationToken,
  ) -> Result<Registration, CoordinatorError> {
    Ok(registration())
  }

  async fn acquire_lease(
    &self,
    _registration: &Registration,
    _wait: Duration,
    _lease_safety_margin: Duration,
    _accept_jobs: bool,
    _snapshot: &HostSnapshot,
    cancellation: CancellationToken,
  ) -> Result<AcquireLeaseResponse, CoordinatorError> {
    if let Some(result) = self.leases.lock().unwrap().pop_front() {
      return result;
    }
    cancellation.cancelled().await;
    Err(CoordinatorError::Cancelled)
  }

  async fn heartbeat(
    &self,
    _registration: &Registration,
    _lease: &LeaseAssignment,
    _snapshot: &HostSnapshot,
    _capacity: &HostCapacity,
    _lease_safety_margin: Duration,
    cancellation: CancellationToken,
  ) -> Result<HeartbeatDirective, CoordinatorError> {
    if let Some(result) = self.heartbeats.lock().unwrap().pop_front() {
      return result;
    }
    cancellation.cancelled().await;
    Err(CoordinatorError::Cancelled)
  }

  async fn append_events(
    &self,
    _registration: &Registration,
    _lease: &LeaseAssignment,
    _events: &[AttemptEventEnvelope],
    _cancellation: CancellationToken,
  ) -> Result<AppendEventsResponse, CoordinatorError> {
    unreachable!("event delivery is not used by lease-monitor tests")
  }

  async fn complete_lease(
    &self,
    _registration: &Registration,
    _lease: &LeaseAssignment,
    _completion: &CompleteLeaseRequest,
    _cancellation: CancellationToken,
  ) -> Result<(), CoordinatorError> {
    unreachable!("completion is not used by lease-monitor tests")
  }
}

fn signed_lease(signing_key: &SigningKey, now: u64) -> LeaseAssignment {
  let spec = JobSpecV1 {
    protocol_version: 1,
    job_id: "job-1".to_owned(),
    attempt: 1,
    issued_at: now.saturating_sub(1),
    expires_at: now + 300,
    source: SourceSpec {
      provider: "git".to_owned(),
      plugin_version: "0.1.0".to_owned(),
      plugin_sha256: "1".repeat(64),
      revision: "a".repeat(40),
      reference: None,
      parameters: BTreeMap::from([("url".to_owned(), json!("https://example.com/repository.git"))]),
    },
    octa: OctaSpec {
      version: "0.3.0".to_owned(),
      runner_sha256: "2".repeat(64),
      runner_protocol: 1,
      event_schema: 1,
      plugin_protocol: 1,
      plugin_digests: BTreeMap::new(),
    },
    execution: ExecutionSpec {
      octafile: None,
      commands: vec!["build".to_owned()],
      variables: BTreeMap::new(),
      arguments: Vec::new(),
      concurrency: None,
      parallel: false,
      failfast: true,
      secrets_profile: None,
    },
    runtime: RuntimeSpec {
      target: RuntimeTarget::Oci {
        platform: platform(),
        isolation: OciIsolation::Hypervisor,
        image: format!("example/build@sha256:{}", "3".repeat(64)),
      },
      cpu_millis: 1000,
      memory_bytes: 1024,
      writable_disk_bytes: 1024,
      timeout_seconds: 60,
      network: NetworkPolicy::Disabled,
      workload_identity_profile: None,
    },
    cache: None,
    outputs: OutputLimits {
      artifact_count: 1,
      artifact_bytes: 1024,
      report_count: 1,
      report_bytes: 1024,
      single_output_bytes: 1024,
    },
  };
  let payload = serde_json::to_vec(&spec).unwrap();
  LeaseAssignment {
    lease_id: "lease-1".to_owned(),
    job_id: spec.job_id.clone(),
    attempt: spec.attempt,
    fencing_token: "fence-1".to_owned(),
    issued_at: now.saturating_sub(1),
    expires_at: now + 120,
    signed_job_spec: SignedEnvelope {
      key_id: "primary".to_owned(),
      algorithm: SIGNATURE_ALGORITHM.to_owned(),
      payload: BASE64.encode(&payload),
      signature: BASE64.encode(signing_key.sign(&payload).to_bytes()),
    },
    protected_inputs: Vec::new(),
  }
}

fn unix_now() -> u64 {
  std::time::SystemTime::now()
    .duration_since(std::time::UNIX_EPOCH)
    .unwrap()
    .as_secs()
}

#[tokio::test]
async fn source_free_lease_requires_v4_negotiation_and_exact_signed_input_transfers() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let now = unix_now();
  let mut wire: serde_json::Value = serde_json::from_str(include_str!("../../../../shared/protocol-fixtures/job-spec/job-spec-v3.json")).unwrap();
  wire["protocol_version"] = json!(4);
  wire["source"] = json!({"kind":"source_free_v1"});
  wire["issued_at"] = json!(now - 1);
  wire["expires_at"] = json!(now + 300);
  wire["execution_deadline_unix_ms"] = json!((now + 300) * 1000);
  wire.as_object_mut().unwrap().remove("factory");
  wire["permissions"]["mounts"].as_array_mut().unwrap().retain(|mount| mount["root"] != "/workspace/source");
  let spec: octacity_protocol::JobSpecV4 = serde_json::from_value(wire.clone()).unwrap();
  let payload = serde_json::to_vec(&wire).unwrap();
  for (version, omit_input, allowed) in [(3, false, false), (4, false, true), (4, true, false)] {
    let mut lease = signed_lease(&signing_key, now);
    lease.signed_job_spec.payload = BASE64.encode(&payload);
    lease.signed_job_spec.signature = BASE64.encode(signing_key.sign(&payload).to_bytes());
    lease.protected_inputs = spec.protected_inputs.inputs.iter().cloned().map(|input| octacity_protocol::ProtectedInputTransferV3 {
      input, capability: octacity_protocol::ArtifactTransferCapability {
        url: "https://objects.example/exact-input".into(), required_headers: BTreeMap::new(), expires_at_unix_ms: (now + 120) * 1000,
      },
    }).collect();
    if omit_input { lease.protected_inputs.pop(); }
    let client = Arc::new(ScriptedClient {
      leases: Mutex::new(VecDeque::from([Ok(AcquireLeaseResponse::Lease {
        protocol_version: 1, request_id: "source-free-lease".into(), lease: Box::new(lease),
      })])), heartbeats: Mutex::new(VecDeque::new()),
    });
    let mut registration = registration();
    registration.execution_contract_version = version;
    let state = PrivateDirectoryFixture::new().unwrap();
    let poller = LeasePoller::new(client, registration,
      Arc::new(BTreeMap::from([("primary".to_owned(), signing_key.verifying_key())])),
      Duration::from_secs(1), Duration::from_secs(10), state.path()).unwrap();
    let result = poller.next(true, &snapshot(), CancellationToken::new()).await;
    assert_eq!(matches!(result, Ok(LeasePollOutcome::Lease(_))), allowed,
      "negotiated v{version}, omitted input {omit_input}: {:?}", result.err());
  }
}

#[tokio::test]
async fn expired_assignment_does_not_stop_polling_or_hide_the_next_verified_job() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let client = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::from([
      Err(CoordinatorError::Rejected {
        operation: "acquire lease", status: 409, code: "lease_expired".into(),
        message: "lease has expired".into(), retryable: false,
      }),
      Ok(AcquireLeaseResponse::Lease {
        protocol_version: 1, request_id: "fresh-poll".into(),
        lease: Box::new(signed_lease(&signing_key, unix_now())),
      }),
      Ok(AcquireLeaseResponse::Drain { protocol_version: 1, request_id: "drain".into() }),
    ])),
    heartbeats: Mutex::new(VecDeque::new()),
  });
  let registration = registration();
  let retry_bound = registration.max_retry_delay;
  let state = PrivateDirectoryFixture::new().unwrap();
  let poller = LeasePoller::new(client, registration,
    Arc::new(BTreeMap::from([("primary".to_owned(), signing_key.verifying_key())])),
    Duration::from_secs(1), Duration::from_secs(10), state.path()).unwrap();
  assert!(matches!(poller.next(true, &snapshot(), CancellationToken::new()).await.unwrap(),
    LeasePollOutcome::NoWork { retry_after } if !retry_after.is_zero() && retry_after <= retry_bound));
  let LeasePollOutcome::Lease(lease) = poller.next(true, &snapshot(), CancellationToken::new()).await.unwrap()
    else { panic!("the next valid job must remain available"); };
  assert_eq!(lease.spec.job_id(), "job-1");
  assert!(matches!(poller.next(true, &snapshot(), CancellationToken::new()).await.unwrap(), LeasePollOutcome::Drain));
}

#[tokio::test]
async fn delayed_successful_assignment_is_declined_without_executing_or_stopping_polling() {
  let key = SigningKey::from_bytes(&[7; 32]);
  let mut stale = signed_lease(&key, unix_now());
  stale.expires_at = unix_now() + 1;
  let server = MockServer::start(vec![
    Action::Delay(Duration::from_secs(2), Box::new(Action::Acquire(stale))),
    Action::Complete,
    Action::Acquire(signed_lease(&key, unix_now())),
  ]).await;
  let client = Arc::new(client(&server, 1, Duration::from_secs(3), 4096));
  let state = PrivateDirectoryFixture::new().unwrap();
  let poller = LeasePoller::new(client, registration(),
    Arc::new(BTreeMap::from([("primary".to_owned(), key.verifying_key())])),
    Duration::from_secs(1), Duration::from_secs(1), state.path()).unwrap();
  let mut idle = snapshot();
  idle.active_job = None;
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(),
    LeasePollOutcome::NoWork { .. }));
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(),
    LeasePollOutcome::Lease(_)));
  let records = server.records.lock().unwrap();
  assert_eq!(records.len(), 3);
  assert_eq!(records[1].body["status"], "not_started");
  assert_eq!(records[1].body["last_event_sequence"], 0);
  assert_ne!(records[0].request_id, records[2].request_id);
}

#[tokio::test]
async fn expired_signed_intent_is_declined_only_after_authentication_and_binding_checks() {
  let key = SigningKey::from_bytes(&[7; 32]);
  let expired = signed_lease(&key, unix_now() - 301);
  let server = MockServer::start(vec![Action::Acquire(expired.clone()), Action::Complete]).await;
  let mut idle = snapshot();
  idle.active_job = None;
  let keys = Arc::new(BTreeMap::from([("primary".to_owned(), key.verifying_key())]));
  let state = PrivateDirectoryFixture::new().unwrap();
  let poller = LeasePoller::new(Arc::new(client(&server, 1, Duration::from_secs(1), 4096)),
    registration(), keys.clone(), Duration::from_secs(1), Duration::from_secs(1), state.path()).unwrap();
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(), LeasePollOutcome::NoWork { .. }));
  assert_eq!(server.records.lock().unwrap()[1].body["status"], "not_started");
  let mut bad_signature = expired.clone();
  bad_signature.signed_job_spec.signature = BASE64.encode([0_u8; 64]);
  let mut wrong_binding = expired;
  wrong_binding.job_id = "different-job".into();
  for invalid in [bad_signature, wrong_binding] {
    let server = MockServer::start(vec![Action::Acquire(invalid)]).await;
    let state = PrivateDirectoryFixture::new().unwrap();
    let poller = LeasePoller::new(Arc::new(client(&server, 1, Duration::from_secs(1), 4096)),
      registration(), keys.clone(), Duration::from_secs(1), Duration::from_secs(1), state.path()).unwrap();
    assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await,
      Err(CoordinatorError::JobSpec(_))));
    assert_eq!(server.records.lock().unwrap().len(), 1);
  }
}

#[tokio::test]
async fn not_started_survives_an_outage_and_process_restart_before_new_acquisition() {
  let key = SigningKey::from_bytes(&[7; 32]);
  let server = MockServer::start(vec![
    Action::Acquire(signed_lease(&key, unix_now() - 301)),
    Action::Error { status: 503, retryable: true },
    Action::Error { status: 503, retryable: true },
    Action::Complete,
    Action::Acquire(signed_lease(&key, unix_now())),
  ]).await;
  let state = PrivateDirectoryFixture::new().unwrap();
  let keys = Arc::new(BTreeMap::from([("primary".to_owned(), key.verifying_key())]));
  let mut idle = snapshot(); idle.active_job = None;
  let poller = LeasePoller::new(Arc::new(client(&server, 1, Duration::from_secs(1), 4096)),
    registration(), keys.clone(), Duration::from_secs(1), Duration::from_secs(1), state.path()).unwrap();
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(), LeasePollOutcome::NoWork { .. }));
  assert_eq!(server.records.lock().unwrap().len(), 2);
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(), LeasePollOutcome::NoWork { .. }));
  assert_eq!(server.records.lock().unwrap().len(), 3);
  drop(poller);
  let restarted: Arc<dyn CoordinatorClient> = Arc::new(client(&server, 1, Duration::from_secs(1), 4096));
  let shutdown = CancellationToken::new();
  shutdown.cancel();
  // An already-cancelled daemon must not call the transport at all. The
  // scripted client panics if recovery tries to submit a completion.
  let no_transport = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::new()),
    heartbeats: Mutex::new(VecDeque::new()),
  });
  assert!(matches!(
    octacity_coordinator::recover_assignment_refusal(no_transport, state.path(), &registration().agent_id, shutdown)
      .await,
    Err(CoordinatorError::Cancelled)
  ));
  tokio::time::timeout(
    Duration::from_secs(5),
    octacity_coordinator::recover_assignment_refusal(
      restarted.clone(),
      state.path(),
      &registration().agent_id,
      CancellationToken::new(),
    ),
  )
  .await
  .expect("recovery must acknowledge the retained refusal once transport is available")
  .unwrap();
  let poller = LeasePoller::new(restarted, registration(), keys,
    Duration::from_secs(1), Duration::from_secs(1), state.path()).unwrap();
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(), LeasePollOutcome::Lease(_)));
  let records = server.records.lock().unwrap();
  assert_eq!(records.len(), 5);
  assert_eq!(records[1].body, records[2].body, "recovery must retain registration, fence and idempotency identities");
  assert_eq!(records[1].body, records[3].body);
  assert!(records[3].path.ends_with("/complete"));
  assert!(records[4].path.ends_with("/leases:acquire"));
}

#[tokio::test]
#[cfg(unix)]
async fn refusal_state_does_not_require_changing_an_existing_readable_state_root() {
  use std::os::unix::fs::PermissionsExt;
  let state = PrivateDirectoryFixture::new().unwrap();
  fs::set_permissions(state.path(), fs::Permissions::from_mode(0o755)).unwrap();
  let key = SigningKey::from_bytes(&[7; 32]);
  let server = MockServer::start(vec![Action::Acquire(signed_lease(&key, unix_now() - 301)), Action::Complete]).await;
  let poller = LeasePoller::new(Arc::new(client(&server, 1, Duration::from_secs(1), 4096)), registration(),
    Arc::new(BTreeMap::from([("primary".to_owned(), key.verifying_key())])),
    Duration::from_secs(1), Duration::from_secs(1), state.path()).unwrap();
  let mut idle = snapshot(); idle.active_job = None;
  assert!(matches!(poller.next(true, &idle, CancellationToken::new()).await.unwrap(), LeasePollOutcome::NoWork { .. }));
}

#[tokio::test]
async fn poller_exposes_no_work_then_a_verified_lease() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let lease = signed_lease(&signing_key, unix_now());
  let client = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::from([
      Ok(AcquireLeaseResponse::NoWork {
        protocol_version: 1,
        request_id: "poll-1".to_owned(),
        retry_after_ms: 1,
      }),
      Ok(AcquireLeaseResponse::Lease {
        protocol_version: 1,
        request_id: "poll-2".to_owned(),
        lease: Box::new(lease),
      }),
    ])),
    heartbeats: Mutex::new(VecDeque::new()),
  });
  let keys: BTreeMap<String, VerifyingKey> = BTreeMap::from([("primary".to_owned(), signing_key.verifying_key())]);
  let state = PrivateDirectoryFixture::new().unwrap();
  let poller = LeasePoller::new(
    client,
    registration(),
    Arc::new(keys),
    Duration::from_secs(1),
    Duration::from_secs(10), state.path())
  .unwrap();

  assert!(matches!(
    poller.next(true, &snapshot(), CancellationToken::new()).await.unwrap(),
    LeasePollOutcome::NoWork { retry_after } if retry_after == Duration::from_millis(1)
  ));
  let LeasePollOutcome::Lease(lease) = poller.next(true, &snapshot(), CancellationToken::new()).await.unwrap() else {
    panic!("expected a lease");
  };
  assert_eq!(lease.spec.job_id(), "job-1");
  assert_eq!(lease.lease.fencing_token, "fence-1");
}

#[tokio::test]
async fn poller_rejects_a_job_signature_that_does_not_match_the_lease() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let mut lease = signed_lease(&signing_key, unix_now());
  lease.signed_job_spec.signature = BASE64.encode([0_u8; 64]);
  let client = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::from([Ok(AcquireLeaseResponse::Lease {
      protocol_version: 1,
      request_id: "poll-1".to_owned(),
      lease: Box::new(lease),
    })])),
    heartbeats: Mutex::new(VecDeque::new()),
  });
  let keys = BTreeMap::from([("primary".to_owned(), signing_key.verifying_key())]);
  let state = PrivateDirectoryFixture::new().unwrap();
  let poller = LeasePoller::new(
    client,
    registration(),
    Arc::new(keys),
    Duration::from_secs(1),
    Duration::from_secs(10), state.path())
  .unwrap();
  assert!(matches!(
    poller.next(true, &snapshot(), CancellationToken::new()).await,
    Err(CoordinatorError::JobSpec(_))
  ));
}

#[tokio::test]
async fn poller_rejects_a_lease_while_local_admission_is_paused() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let lease = signed_lease(&signing_key, unix_now());
  let client = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::from([Ok(AcquireLeaseResponse::Lease {
      protocol_version: 1,
      request_id: "poll-1".to_owned(),
      lease: Box::new(lease),
    })])),
    heartbeats: Mutex::new(VecDeque::new()),
  });
  let keys = BTreeMap::from([("primary".to_owned(), signing_key.verifying_key())]);
  let state = PrivateDirectoryFixture::new().unwrap();
  let poller = LeasePoller::new(
    client,
    registration(),
    Arc::new(keys),
    Duration::from_secs(1),
    Duration::from_secs(10), state.path())
  .unwrap();

  assert!(matches!(
    poller.next(false, &snapshot(), CancellationToken::new()).await,
    Err(CoordinatorError::Invalid(message)) if message.contains("not accepting jobs")
  ));
}

#[tokio::test]
async fn heartbeat_keeps_drain_sticky_then_fences_and_cancels_the_job() {
  let now = unix_now();
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let lease = signed_lease(&signing_key, now);
  let client = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::new()),
    heartbeats: Mutex::new(VecDeque::from([
      Ok(HeartbeatDirective::Drain { expires_at: now + 120 }),
      Ok(HeartbeatDirective::Fenced),
    ])),
  });
  let (_snapshot_sender, snapshots) = watch::channel(snapshot());
  let monitor = LeaseMonitor::start(
    client,
    registration(),
    lease,
    capacity(),
    snapshots,
    LeaseMonitorPolicy {
      heartbeat_interval: Duration::from_millis(10),
      lease_safety_margin: Duration::from_secs(10),
    },
    CancellationToken::new(),
  )
  .unwrap();
  let cancellation = monitor.job_cancellation();
  let draining = monitor.draining();
  let outcome = monitor.wait().await.unwrap();

  assert!(matches!(outcome, LeaseMonitorOutcome::Fenced));
  assert!(cancellation.is_cancelled());
  assert!(*draining.borrow());
}

#[tokio::test(start_paused = true)]
async fn heartbeat_failure_cancels_at_the_lease_safety_deadline() {
  let now = unix_now();
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let mut lease = signed_lease(&signing_key, now);
  let failures = (0..20)
    .map(|_| {
      Err(CoordinatorError::Rejected {
        operation: "heartbeat lease",
        status: 503,
        code: "unavailable".to_owned(),
        message: "retry".to_owned(),
        retryable: true,
      })
    })
    .collect();
  let client = Arc::new(ScriptedClient {
    leases: Mutex::new(VecDeque::new()),
    heartbeats: Mutex::new(failures),
  });
  let (_snapshot_sender, snapshots) = watch::channel(snapshot());
  // Start the wall-clock TTL after fixture setup; Tokio drives its safety deadline virtually.
  lease.expires_at = unix_now() + 120;
  let monitor = LeaseMonitor::start(
    client.clone(),
    registration(),
    lease,
    capacity(),
    snapshots,
    LeaseMonitorPolicy {
      heartbeat_interval: Duration::from_millis(50),
      lease_safety_margin: Duration::from_secs(1),
    },
    CancellationToken::new(),
  )
  .unwrap();
  let cancellation = monitor.job_cancellation();
  tokio::time::sleep(Duration::from_millis(50)).await;
  assert!(!cancellation.is_cancelled(), "a failed heartbeat alone cannot cancel the job");
  assert!(client.heartbeats.lock().unwrap().len() < 20, "the monitor must attempt a heartbeat");
  let outcome = tokio::time::timeout(Duration::from_secs(120), monitor.wait())
    .await
    .expect("the lease safety deadline must bound failed heartbeats")
    .unwrap();

  assert!(matches!(outcome, LeaseMonitorOutcome::Expired));
  assert!(cancellation.is_cancelled());
}
