//! Coordinator transport DTO validation and strict-JSON tests.

#[test]
fn a_preparation_failure_retains_only_its_closed_credential_cause() {
  let wire = serde_json::json!({"type":"execution_not_started","elapsed_millis":5,"reason":"credential_access"});
  let event: super::AgentLifecycleEvent = serde_json::from_value(wire.clone())
    .expect("the Agent must retain the access failure without private provider diagnostics");
  assert_eq!(serde_json::to_value(event).unwrap(), wire);
  let mut forged = wire;
  forged["reason"] = serde_json::json!("private-provider-response");
  assert!(serde_json::from_value::<super::AgentLifecycleEvent>(forged).is_err());
}

#[test]
fn environment_preparation_retains_a_closed_image_cause_without_backend_prose() {
  for reason in [
    "image_not_cached",
    "image_registry",
    "image_integrity",
    "image_cache",
    "image_preparation",
    "environment_timeout",
  ] {
    let wire = serde_json::json!({"type":"execution_not_started","elapsed_millis":5,"reason":reason});
    let event: super::AgentLifecycleEvent =
      serde_json::from_value(wire.clone()).expect("image cache refusal must survive the durable Agent event");
    assert_eq!(serde_json::to_value(event).unwrap(), wire);
    let mut forged = wire;
    forged["reason"] = serde_json::json!("registry error: https://user:private@registry.invalid/token?secret=value");
    assert!(serde_json::from_value::<super::AgentLifecycleEvent>(forged).is_err());
  }
}

use std::collections::BTreeMap;

use crate::{
  EXECUTION_CONTRACT_V1, EXECUTION_CONTRACT_V2, EXECUTION_CONTRACT_V3, ExecutionMode, ExecutionProviderId,
  ExecutionTargetV2, PlatformArchitecture, PlatformOs, guarantees_for,
};

use super::*;

#[test]
fn not_started_refusal_cannot_carry_execution_events_usage_or_results() {
  let original: serde_json::Value = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/complete-request-v1.json"
  ))
  .unwrap();
  let mut refusal = original.clone();
  refusal["status"] = serde_json::json!("not_started");
  refusal["last_event_sequence"] = serde_json::json!(0);
  refusal["final_usage"] = serde_json::Value::Null;
  serde_json::from_value::<CompleteLeaseRequest>(refusal.clone())
    .unwrap()
    .validate()
    .unwrap();
  for (field, value) in [
    ("last_event_sequence", serde_json::json!(1)),
    ("final_usage", original["final_usage"].clone()),
    ("results", serde_json::json!([{"status":"success"}])),
  ] {
    let mut invalid = refusal.clone();
    invalid[field] = value;
    assert!(
      serde_json::from_value::<CompleteLeaseRequest>(invalid)
        .unwrap()
        .validate()
        .is_err(),
      "{field}"
    );
  }
}

#[test]
fn scoped_validation_request_accepts_only_an_action_and_the_current_lease() {
  let mut wire = serde_json::json!({
    "protocol_version": COORDINATOR_PROTOCOL_VERSION,
    "request_id": "request-1",
    "registration_id": "registration-1",
    "lease": {
      "lease_id": "lease-1",
      "job_id": "job-1",
      "attempt": 1,
      "fencing_token": "fence-1"
    },
    "action": "start"
  });
  let request: ScopedValidationRequest = serde_json::from_value(wire.clone()).unwrap();
  request.validate().unwrap();
  assert_eq!(request.action, ScopedValidationAction::Start);
  wire["action"] = serde_json::json!("status");
  let request: ScopedValidationRequest = serde_json::from_value(wire.clone()).unwrap();
  assert_eq!(request.action, ScopedValidationAction::Status);
  let mut unbound = wire.clone();
  unbound["lease"]["attempt"] = serde_json::json!(0);
  assert!(
    serde_json::from_value::<ScopedValidationRequest>(unbound)
      .unwrap()
      .validate()
      .is_err()
  );
  for field in ["run_id", "build_id", "candidate", "test_path", "command"] {
    let mut override_request = wire.clone();
    override_request[field] = serde_json::json!("untrusted-selection");
    assert!(serde_json::from_value::<ScopedValidationRequest>(override_request).is_err());
  }
  wire["action"] = serde_json::json!("cancel");
  assert!(serde_json::from_value::<ScopedValidationRequest>(wire).is_err());
}

#[test]
fn inventory_accepts_bounded_host_details_without_requiring_them_for_older_agents() {
  let legacy = serde_json::to_value(inventory()).unwrap();
  let mut value = legacy.clone();
  value["host_details"] = serde_json::json!({
    "hostname":"builder.example.test", "fqdn":"builder.example.test", "os_version":"Linux 6.8",
    "ip_addresses":["10.0.0.2","2001:db8::2"]
  });
  let decoded: AgentInventory = serde_json::from_value(value.clone()).unwrap();
  decoded.validate().unwrap();
  serde_json::from_value::<AgentInventory>(legacy)
    .unwrap()
    .validate()
    .unwrap();
  value["host_details"]["hostname"] = serde_json::json!("x".repeat(254));
  assert!(
    serde_json::from_value::<AgentInventory>(value)
      .unwrap()
      .validate()
      .is_err()
  );
}

#[test]
fn agent_credentials_round_trip_without_exposing_the_secret() {
  let token = AgentCredentialToken::parse(
    "enrollment.00000000-0000-0000-0000-000000000001.BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
  )
  .unwrap();
  assert_eq!(token.kind(), AgentCredentialKind::Enrollment);
  assert_eq!(token.secret(), &[7; AGENT_CREDENTIAL_SECRET_BYTES]);
  assert!(!format!("{token:?}").contains("BwcH"));

  let promoted = token.promote("registration-1").unwrap();
  assert_eq!(promoted.kind(), AgentCredentialKind::Registration);
  assert_eq!(
    promoted.encode().as_str(),
    "registration.registration-1.BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc"
  );

  let issued = AgentCredentialToken::enrollment_base64url(
    "00000000-0000-0000-0000-000000000002",
    "BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc".to_owned(),
  )
  .unwrap();
  assert_eq!(issued.secret(), &[7; AGENT_CREDENTIAL_SECRET_BYTES]);
  assert!(AgentCredentialToken::enrollment_base64url("credential-2", "invalid".to_owned()).is_err());
}

fn envelope() -> SignedEnvelope {
  SignedEnvelope {
    key_id: "primary".to_owned(),
    algorithm: "ed25519".to_owned(),
    payload: "payload".to_owned(),
    signature: "signature".to_owned(),
  }
}

fn capacity() -> HostCapacity {
  HostCapacity {
    logical_cpu_count: 8,
    total_memory_bytes: 16 * 1024,
    work_disk_total_bytes: 32 * 1024,
    state_disk_total_bytes: 64 * 1024,
    virtualization_available: true,
  }
}

fn inventory() -> AgentInventory {
  AgentInventory {
    host_details: None,
    agent_id: "agent-1".to_owned(),
    agent_version: "0.1.0".to_owned(),
    coordinator_protocols: vec![COORDINATOR_PROTOCOL_VERSION],
    execution_contract: ExecutionContractRange { min: 1, max: 1 },
    labels: BTreeMap::from([("region".to_owned(), "test".to_owned())]),
    host_platform: PlatformSpec {
      os: PlatformOs::Linux,
      architecture: PlatformArchitecture::Amd64,
    },
    host_capacity: capacity(),
    runtimes: vec![RuntimeCapability {
      backend: "microsandbox".to_owned(),
      mode: RuntimeMode::Oci,
      platform: PlatformSpec {
        os: PlatformOs::Linux,
        architecture: PlatformArchitecture::Amd64,
      },
      isolation: Some(OciIsolation::Hypervisor),
    }],
    executions: Vec::new(),
    factory_executions: Vec::new(),
    octa: OctaInventory {
      version: "0.3.0".to_owned(),
      runner_sha256: "1".repeat(64),
      build_commit: Some("abc123".to_owned()),
      runner_protocols: vec![1],
      event_schemas: vec![1],
      plugin_protocols: vec![1],
      octafile_versions: vec![1],
      features: vec!["reports".to_owned()],
      plugins: vec![TaskPluginInventory {
        name: "shell".to_owned(),
        version: "0.3.0".to_owned(),
        protocol: 1,
        platforms: vec!["linux-x86_64".to_owned()],
        sha256: "2".repeat(64),
        capabilities: vec!["shell".to_owned()],
      }],
    },
    source_plugins: vec![SourcePluginInventory {
      name: "git".to_owned(),
      version: "0.1.0".to_owned(),
      protocol_min: 1,
      protocol_max: 1,
      platforms: vec!["linux-x86_64".to_owned()],
      sha256: "3".repeat(64),
    }],
    cache: None,
  }
}

#[test]
fn factory_execution_capabilities_are_bound_to_v3_isolated_routes() {
  let mut inventory = inventory();
  inventory.execution_contract = ExecutionContractRange {
    min: EXECUTION_CONTRACT_V1,
    max: EXECUTION_CONTRACT_V3,
  };
  let execution = ExecutionCapabilityV2 {
    provider: ExecutionProviderId::new("qualified-provider").unwrap(),
    mode: ExecutionMode::Isolation,
    host_platform: inventory.host_platform,
    target_platform: inventory.host_platform,
    guarantees: guarantees_for(ExecutionMode::Isolation),
    immutable_images: true,
  };
  inventory.executions.push(execution.clone());
  inventory.factory_executions.push(FactoryExecutionCapabilityV3 {
    workspace_anchor: false,
    controlled_tools: false,
    scoped_validation: false,
    execution: execution.clone(),
    enforcement: FactoryEnforcementCapabilityV3::ALL.to_vec(),
  });
  assert!(inventory.validate().is_ok());

  inventory.execution_contract.max = EXECUTION_CONTRACT_V2;
  assert!(inventory.validate().is_err());
  inventory.execution_contract.max = EXECUTION_CONTRACT_V3;

  inventory.factory_executions[0].enforcement.pop();
  assert!(
    inventory.validate().is_ok(),
    "partial semantic ceilings are valid diagnostics"
  );
  inventory.factory_executions[0].enforcement.reverse();
  assert!(inventory.validate().is_err());

  inventory.factory_executions[0] = FactoryExecutionCapabilityV3 {
    workspace_anchor: false,
    controlled_tools: false,
    scoped_validation: false,
    execution,
    enforcement: FactoryEnforcementCapabilityV3::ALL.to_vec(),
  };
  inventory.executions.clear();
  assert!(inventory.validate().is_err());
}

fn lease() -> LeaseAssignment {
  LeaseAssignment {
    lease_id: "lease-1".to_owned(),
    job_id: "job-1".to_owned(),
    attempt: 1,
    fencing_token: "fence-1".to_owned(),
    issued_at: 100,
    expires_at: 200,
    signed_job_spec: envelope(),
    protected_inputs: Vec::new(),
  }
}

#[test]
fn validates_complete_registration_inventory() {
  let request = RegisterAgentRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    inventory: inventory(),
  };
  request.validate().unwrap();
  let json = serde_json::to_string(&request).unwrap();
  let decoded: RegisterAgentRequest = serde_json::from_str(&json).unwrap();
  assert_eq!(decoded, request);

  let mut inventory_only = request.clone();
  inventory_only.inventory.runtimes.clear();
  inventory_only.validate().unwrap();

  let mut invalid = request;
  invalid.inventory.runtimes[0].isolation = None;
  assert!(invalid.validate().unwrap_err().to_string().contains("isolation"));
}

#[test]
fn validates_provider_neutral_inventory_and_matching_health_evidence() {
  let mut inventory = inventory();
  inventory.execution_contract = ExecutionContractRange { min: 1, max: 2 };
  let target = ExecutionTargetV2 {
    mode: ExecutionMode::Isolation,
    host_platform: inventory.host_platform,
    target_platform: inventory.host_platform,
    required_guarantees: guarantees_for(ExecutionMode::Isolation),
    immutable_image: None,
  };
  let capability = ExecutionCapabilityV2 {
    provider: ExecutionProviderId::new("containerd").unwrap(),
    mode: target.mode,
    host_platform: target.host_platform,
    target_platform: target.target_platform,
    guarantees: target.required_guarantees.clone(),
    immutable_images: true,
  };
  inventory.executions = vec![capability.clone()];
  inventory.validate().unwrap();

  let health = BackendHealth {
    backend: capability.provider.to_string(),
    execution: Some(capability),
    status: BackendHealthStatus::Ready,
    message: None,
  };
  health.validate().unwrap();

  let mut mismatched = health;
  mismatched.backend = "another-provider".to_owned();
  assert!(mismatched.validate().is_err());
}

#[test]
fn cache_inventory_requires_the_exact_supported_action_key_format() {
  let mut inventory = inventory();
  let runner_protocol = 3;
  inventory.octa.runner_protocols = vec![runner_protocol];
  inventory.octa.features = vec![CACHE_FEATURE_V1.to_owned(), CACHE_HTTP_FEATURE_V1.to_owned()];
  inventory.cache = Some(CacheCapability {
    runner_protocol,
    action_key_format: octa_cache_protocol::ACTION_KEY_FORMAT_V1,
    remote_http: true,
  });
  inventory.validate().unwrap();

  inventory.cache.as_mut().unwrap().action_key_format += 1;
  assert!(inventory.validate().is_err());
}

#[test]
fn rejects_expired_short_and_unfenced_leases() {
  lease().validate(120, 10).unwrap();

  let mut expired = lease();
  expired.expires_at = 120;
  assert!(expired.validate(120, 10).is_err());

  let mut short = lease();
  short.expires_at = 131;
  assert!(short.validate(120, 10).is_ok());
  short.expires_at = 130;
  assert!(short.validate(120, 10).is_err());

  let mut unfenced = lease();
  unfenced.fencing_token.clear();
  assert!(unfenced.validate(120, 10).is_err());
}

#[test]
fn correlates_responses_and_validates_renewal() {
  let response = AcquireLeaseResponse::Lease {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    lease: Box::new(lease()),
  };
  response.validate("request-1", 120, 10).unwrap();
  assert!(response.validate("another-request", 120, 10).is_err());

  let heartbeat = HeartbeatResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "heartbeat-1".to_owned(),
    directive: HeartbeatDirective::Continue { expires_at: 200 },
  };
  heartbeat.validate("heartbeat-1", 120, 10).unwrap();
  assert!(heartbeat.validate("heartbeat-1", 195, 10).is_err());
}

#[test]
fn bounds_host_snapshots_by_registered_capacity() {
  let snapshot = HostSnapshot {
    available_cpu_millis: 4_000,
    available_memory_bytes: 8 * 1024,
    work_disk_free_bytes: 16 * 1024,
    state_disk_free_bytes: 32 * 1024,
    active_job: Some(ActiveJob {
      job_id: "job-1".to_owned(),
      attempt: 1,
      lease_id: "lease-1".to_owned(),
      resource_usage: None,
    }),
    backends: vec![BackendHealth {
      backend: "microsandbox".to_owned(),
      execution: None,
      status: BackendHealthStatus::Ready,
      message: None,
    }],
  };
  snapshot.validate(&capacity()).unwrap();

  let mut invalid = snapshot;
  invalid.available_memory_bytes = capacity().total_memory_bytes + 1;
  assert!(invalid.validate(&capacity()).is_err());
}

#[test]
fn rejects_unknown_transport_fields() {
  let json = r#"{
    "protocol_version":1,
    "request_id":"request-1",
    "registration_id":"registration-1",
    "wait_seconds":30,
    "accept_jobs":true,
    "snapshot":{"available_cpu_millis":4000,"available_memory_bytes":8192,"work_disk_free_bytes":16384,"state_disk_free_bytes":32768,"active_job":null,"backends":[]},
    "unexpected":true
  }"#;
  assert!(serde_json::from_str::<AcquireLeaseRequest>(json).is_err());
}

#[test]
fn validates_and_correlates_fenced_output_uploads() {
  let lease = LeaseFence {
    lease_id: "lease-1".to_owned(),
    job_id: "job-1".to_owned(),
    attempt: 1,
    fencing_token: "fence-1".to_owned(),
  };
  let request = BeginOutputUploadRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    registration_id: "registration-1".to_owned(),
    lease: lease.clone(),
    upload_key: "upload-key".to_owned(),
    output: OutputUploadMetadata {
      run_id: 17,
      task_id: 23,
      kind: OutputKind::Report,
      name: "tests".to_owned(),
      content_type: None,
      report_format: Some("junit".to_owned()),
      transport_content_type: "application/octet-stream".to_owned(),
      size_bytes: 12,
      sha256: "0".repeat(64),
    },
  };
  request.validate().unwrap();
  let response = BeginOutputUploadResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: request.request_id.clone(),
    upload_id: "output-1".to_owned(),
    put_url: "https://objects.example/upload?signature=opaque".to_owned(),
    required_headers: BTreeMap::from([("x-amz-checksum-sha256".to_owned(), "opaque".to_owned())]),
    expires_at: 200,
  };
  response.validate(&request.request_id, 100).unwrap();

  let mut unsafe_response = response;
  unsafe_response.required_headers = BTreeMap::from([("authorization".to_owned(), "secret".to_owned())]);
  assert!(unsafe_response.validate(&request.request_id, 100).is_err());

  let complete = CompleteOutputUploadRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-2".to_owned(),
    registration_id: "registration-1".to_owned(),
    lease,
    upload_id: "output-1".to_owned(),
  };
  complete.validate().unwrap();
  CompleteOutputUploadResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: complete.request_id.clone(),
    upload_id: complete.upload_id.clone(),
  }
  .validate(&complete.request_id, &complete.upload_id)
  .unwrap();
}

#[test]
fn golden_coordinator_documents_match_the_wire_types() {
  let registration: RegisterAgentRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/register-request-v1.json"
  ))
  .unwrap();
  registration.validate().unwrap();

  let response: RegisterAgentResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/register-response-v1.json"
  ))
  .unwrap();
  response
    .validate("register-20260911-1", registration.inventory.execution_contract)
    .unwrap();

  let lease: AcquireLeaseResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/lease-response-v1.json"
  ))
  .unwrap();
  lease.validate("poll-20260911-1", 1_789_056_100, 10).unwrap();

  let heartbeat: HeartbeatRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/heartbeat-request-v1.json"
  ))
  .unwrap();
  heartbeat.validate(&registration.inventory.host_capacity).unwrap();

  let heartbeat: HeartbeatResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/heartbeat-response-v1.json"
  ))
  .unwrap();
  heartbeat.validate("heartbeat-20260911-1", 1_789_056_100, 10).unwrap();

  let telemetry: IngestAgentTelemetryRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/telemetry-request-v1.json"
  ))
  .unwrap();
  telemetry.validate().unwrap();

  let telemetry_response: IngestAgentTelemetryResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/telemetry-response-v1.json"
  ))
  .unwrap();
  telemetry_response
    .validate("telemetry-20260925-1", telemetry.samples.len())
    .unwrap();

  let events: AppendEventsRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/events-append-request-v1.json"
  ))
  .unwrap();
  events.validate().unwrap();

  let events_response: AppendEventsResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/events-append-response-v1.json"
  ))
  .unwrap();
  events_response.validate("events-20260911-1", 1, 2).unwrap();

  let upload: BeginOutputUploadRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/output-begin-request-v1.json"
  ))
  .unwrap();
  upload.validate().unwrap();

  let upload_response: BeginOutputUploadResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/output-begin-response-v1.json"
  ))
  .unwrap();
  upload_response
    .validate("upload-begin-20260911-1", 1_789_056_100)
    .unwrap();

  let upload_complete: CompleteOutputUploadRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/output-complete-request-v1.json"
  ))
  .unwrap();
  upload_complete.validate().unwrap();

  let upload_complete_response: CompleteOutputUploadResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/output-complete-response-v1.json"
  ))
  .unwrap();
  upload_complete_response
    .validate("upload-complete-20260911-1", "upload-42-artifact-1")
    .unwrap();

  let cache: BeginCacheSessionRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/cache-begin-request-v1.json"
  ))
  .unwrap();
  cache.validate().unwrap();

  let cache_response: BeginCacheSessionResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/cache-begin-response-v1.json"
  ))
  .unwrap();
  cache_response
    .validate("cache-begin-20260911-1", 1_789_056_100)
    .unwrap();

  let cache_revoke: RevokeCacheSessionRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/cache-revoke-request-v1.json"
  ))
  .unwrap();
  cache_revoke.validate().unwrap();

  let cache_revoke_response: RevokeCacheSessionResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/cache-revoke-response-v1.json"
  ))
  .unwrap();
  cache_revoke_response
    .validate("cache-revoke-20260911-1", "cache-session-42-1")
    .unwrap();

  let completion: CompleteLeaseRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/complete-request-v1.json"
  ))
  .unwrap();
  completion.validate().unwrap();

  let completion_response: CompleteLeaseResponse = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/complete-response-v1.json"
  ))
  .unwrap();
  completion_response
    .validate("complete-20260911-1", "completion-42-1")
    .unwrap();
}

#[test]
fn event_batches_are_fenced_contiguous_and_resource_samples_are_sane() {
  let lease = LeaseFence::from(&lease());
  let mut request = AppendEventsRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "events-1".to_owned(),
    registration_id: "registration-1".to_owned(),
    lease: lease.clone(),
    events: vec![AttemptEventEnvelope {
      job_id: lease.job_id.clone(),
      attempt: lease.attempt,
      lease_id: lease.lease_id.clone(),
      fencing_token: lease.fencing_token.clone(),
      stream_sequence: 1,
      occurred_at_unix_ms: 1,
      kind: AttemptEventKind::Agent {
        event: AgentLifecycleEvent::ResourceUsage {
          usage: ResourceUsageSnapshot {
            observed_at_unix_ms: 1,
            elapsed_ms: 2,
            cpu_time_ms: 1,
            memory_current_bytes: 3,
            memory_peak_bytes: 4,
            disk_current_bytes: 5,
            disk_peak_bytes: 6,
            io_read_bytes: 7,
            io_written_bytes: 8,
            network_received_bytes: None,
            network_transmitted_bytes: None,
          },
        },
      },
    }],
  };
  request.validate().unwrap();
  let mut duplicate = request.events[0].clone();
  duplicate.stream_sequence = 3;
  request.events.push(duplicate);
  assert!(request.validate().unwrap_err().to_string().contains("contiguous"));
  request.events[1].stream_sequence = 2;
  request.events[1].fencing_token = "stale-fence".to_owned();
  assert!(request.validate().unwrap_err().to_string().contains("fence"));
}

#[test]
fn append_metadata_reserve_covers_maximally_escaped_bounded_identifiers() {
  // Quotes are valid identifier bytes and have the largest common JSON escape
  // expansion. Use every allowed record so DTO growth cannot silently make the
  // configuration preflight underestimate a real append request.
  let identifier = "\"".repeat(MAX_COORDINATOR_IDENTIFIER_BYTES);
  let fence = LeaseFence {
    lease_id: identifier.clone(),
    job_id: identifier.clone(),
    attempt: u32::MAX,
    fencing_token: identifier.clone(),
  };
  let events = (1..=MAX_EVENT_BATCH_RECORDS as u64)
    .map(|stream_sequence| AttemptEventEnvelope {
      job_id: fence.job_id.clone(),
      attempt: fence.attempt,
      lease_id: fence.lease_id.clone(),
      fencing_token: fence.fencing_token.clone(),
      stream_sequence,
      occurred_at_unix_ms: i64::try_from(stream_sequence).unwrap(),
      kind: AttemptEventKind::Agent {
        event: AgentLifecycleEvent::StateChanged {
          state: JobLifecycleState::Running,
        },
      },
    })
    .collect::<Vec<_>>();
  let request = AppendEventsRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: identifier.clone(),
    registration_id: identifier,
    lease: fence,
    events,
  };
  request.validate().unwrap();
  let encoded_event_bytes = request
    .events
    .iter()
    .map(|event| serde_json::to_vec(event).unwrap().len() + 1)
    .sum::<usize>();
  let encoded_request_bytes = serde_json::to_vec(&request).unwrap().len();

  assert!(encoded_request_bytes.saturating_sub(encoded_event_bytes) <= MAX_APPEND_REQUEST_OVERHEAD_BYTES);
}

#[test]
fn rejects_invalid_inventory_and_registration_boundaries() {
  let valid = inventory();
  let mut invalid = valid.clone();
  invalid.coordinator_protocols = vec![2];
  assert!(invalid.validate().unwrap_err().to_string().contains("protocol v1"));
  invalid = valid.clone();
  invalid.host_capacity.logical_cpu_count = 0;
  assert!(invalid.validate().unwrap_err().to_string().contains("capacity"));
  invalid = valid.clone();
  invalid.runtimes.push(invalid.runtimes[0].clone());
  assert!(invalid.validate().unwrap_err().to_string().contains("duplicates"));
  invalid = valid.clone();
  invalid.runtimes[0].mode = RuntimeMode::Native;
  assert!(invalid.validate().unwrap_err().to_string().contains("Native"));
  invalid = valid.clone();
  invalid.octa.octafile_versions.clear();
  assert!(
    invalid
      .validate()
      .unwrap_err()
      .to_string()
      .contains("octafile_versions")
  );
  invalid = valid.clone();
  invalid.octa.plugins.push(invalid.octa.plugins[0].clone());
  assert!(
    invalid
      .validate()
      .unwrap_err()
      .to_string()
      .contains("task plugin names")
  );
  invalid = valid.clone();
  invalid.source_plugins.push(invalid.source_plugins[0].clone());
  assert!(
    invalid
      .validate()
      .unwrap_err()
      .to_string()
      .contains("source plugin names")
  );

  let mut task = valid.octa.plugins[0].clone();
  task.protocol = 0;
  assert!(task.validate().unwrap_err().to_string().contains("protocol"));
  task = valid.octa.plugins[0].clone();
  task.platforms.clear();
  assert!(task.validate().unwrap_err().to_string().contains("must not be empty"));
  let mut source = valid.source_plugins[0].clone();
  source.protocol_min = 2;
  source.protocol_max = 1;
  assert!(source.validate().unwrap_err().to_string().contains("range"));

  let mut registration = RegisterAgentResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    registration_id: "registration-1".to_owned(),
    execution_contract_version: None,
    max_retry_delay_ms: 1,
  };
  let offered = ExecutionContractRange { min: 1, max: 1 };
  registration.validate("request-1", offered).unwrap();
  registration.max_retry_delay_ms = 0;
  assert!(
    registration
      .validate("request-1", offered)
      .unwrap_err()
      .to_string()
      .contains("greater")
  );
  registration.max_retry_delay_ms = 1;
  registration.protocol_version += 1;
  assert!(
    registration
      .validate("request-1", offered)
      .unwrap_err()
      .to_string()
      .contains("unsupported")
  );
  registration.protocol_version = COORDINATOR_PROTOCOL_VERSION;
  registration.execution_contract_version = Some(crate::EXECUTION_CONTRACT_V2);
  let current_offered = ExecutionContractRange {
    min: crate::EXECUTION_CONTRACT_V1,
    max: crate::EXECUTION_CONTRACT_V2,
  };
  registration.validate("request-1", current_offered).unwrap();
  assert!(
    registration
      .validate(
        "request-1",
        ExecutionContractRange {
          min: crate::EXECUTION_CONTRACT_V1,
          max: crate::EXECUTION_CONTRACT_V1,
        },
      )
      .is_err()
  );

  let mut acquire = AcquireLeaseRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    registration_id: "registration-1".to_owned(),
    wait_seconds: 0,
    accept_jobs: true,
    snapshot: idle_snapshot(),
  };
  assert!(acquire.validate().unwrap_err().to_string().contains("wait_seconds"));
  acquire.wait_seconds = MAX_LEASE_WAIT_SECONDS + 1;
  assert!(acquire.validate().unwrap_err().to_string().contains("wait_seconds"));
  acquire.wait_seconds = 1;
  acquire.validate().unwrap();
}

fn idle_snapshot() -> HostSnapshot {
  HostSnapshot {
    available_cpu_millis: 4_000,
    available_memory_bytes: 8 * 1024,
    work_disk_free_bytes: 16 * 1024,
    state_disk_free_bytes: 32 * 1024,
    active_job: None,
    backends: Vec::new(),
  }
}

#[test]
fn validates_no_work_drain_fences_and_resource_boundaries() {
  let no_work = AcquireLeaseResponse::NoWork {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    retry_after_ms: 1,
  };
  no_work.validate("request-1", 100, 10).unwrap();
  let invalid_no_work = AcquireLeaseResponse::NoWork {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    retry_after_ms: 0,
  };
  assert!(invalid_no_work.validate("request-1", 100, 10).is_err());
  AcquireLeaseResponse::Drain {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
  }
  .validate("request-1", 100, 10)
  .unwrap();

  let mut invalid_lease = lease();
  invalid_lease.issued_at = 121;
  assert!(
    invalid_lease
      .validate(120, 10)
      .unwrap_err()
      .to_string()
      .contains("interval")
  );
  invalid_lease = lease();
  invalid_lease.attempt = 0;
  assert!(
    invalid_lease
      .validate(120, 10)
      .unwrap_err()
      .to_string()
      .contains("attempt")
  );
  assert!(lease().validate(u64::MAX, 1).is_err());

  let valid_usage = ResourceUsageSnapshot {
    observed_at_unix_ms: 1,
    elapsed_ms: 2,
    cpu_time_ms: 1,
    memory_current_bytes: 3,
    memory_peak_bytes: 4,
    disk_current_bytes: 5,
    disk_peak_bytes: 6,
    io_read_bytes: 7,
    io_written_bytes: 8,
    network_received_bytes: None,
    network_transmitted_bytes: None,
  };
  let mut invalid_usage = valid_usage.clone();
  invalid_usage.observed_at_unix_ms = 0;
  assert!(invalid_usage.validate().unwrap_err().to_string().contains("timestamp"));
  invalid_usage = valid_usage.clone();
  invalid_usage.memory_current_bytes = 5;
  assert!(invalid_usage.validate().unwrap_err().to_string().contains("peak"));

  let mut active = ActiveJob {
    job_id: "job-1".to_owned(),
    attempt: 1,
    lease_id: "lease-1".to_owned(),
    resource_usage: Some(valid_usage),
  };
  active.validate().unwrap();
  active.attempt = 0;
  assert!(active.validate().unwrap_err().to_string().contains("attempt"));
}

#[test]
fn rejects_invalid_event_completion_health_and_error_responses() {
  let mut append: AppendEventsRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/events-append-request-v1.json"
  ))
  .unwrap();
  let fence = append.lease.clone();
  append.events[0].stream_sequence = 0;
  assert!(
    append.events[0]
      .validate(&fence)
      .unwrap_err()
      .to_string()
      .contains("stream_sequence")
  );
  append.events[0].stream_sequence = 1;
  append.events[0].kind = AttemptEventKind::Runner {
    event: RunnerEventPayload {
      schema_version: 0,
      sequence: 1,
      timestamp: "now".to_owned(),
      category: "stdout".to_owned(),
      data: serde_json::Map::new(),
    },
  };
  assert!(
    append.events[0]
      .validate(&fence)
      .unwrap_err()
      .to_string()
      .contains("header")
  );
  append.events[0].kind = AttemptEventKind::Agent {
    event: AgentLifecycleEvent::AccountingUnavailable {
      consecutive_failures: 0,
    },
  };
  assert!(
    append.events[0]
      .validate(&fence)
      .unwrap_err()
      .to_string()
      .contains("failure count")
  );
  append.events.clear();
  assert!(append.validate().unwrap_err().to_string().contains("batch size"));

  let response = AppendEventsResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    acknowledged_sequence: 2,
  };
  assert!(response.validate("request-1", 0, 2).is_err());
  assert!(response.validate("request-1", 1, 1).is_err());

  let mut completion: CompleteLeaseRequest = serde_json::from_str(include_str!(
    "../../../protocol-fixtures/coordinator/complete-request-v1.json"
  ))
  .unwrap();
  completion.last_event_sequence = 0;
  assert!(
    completion
      .validate()
      .unwrap_err()
      .to_string()
      .contains("acknowledged event")
  );
  let completion_response = CompleteLeaseResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    completion_id: "completion-1".to_owned(),
  };
  assert!(completion_response.validate("request-1", "completion-2").is_err());

  let mut health = BackendHealth {
    backend: "native".to_owned(),
    execution: None,
    status: BackendHealthStatus::Degraded,
    message: Some(String::new()),
  };
  assert!(health.validate().unwrap_err().to_string().contains("health message"));
  health.message = Some("recovering".to_owned());
  health.validate().unwrap();

  let mut error = CoordinatorErrorResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    code: "unavailable".to_owned(),
    message: "retry".to_owned(),
    retryable: true,
    retry_after_ms: Some(0),
  };
  assert!(
    error
      .validate("request-1")
      .unwrap_err()
      .to_string()
      .contains("retry_after")
  );
  error.retry_after_ms = Some(1);
  error.message = "bad\nmessage".to_owned();
  assert!(error.validate("request-1").unwrap_err().to_string().contains("message"));
}

#[test]
fn upload_response_debug_redacts_the_presigned_capability() {
  let response = BeginOutputUploadResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "request-1".to_owned(),
    upload_id: "upload-1".to_owned(),
    put_url: "https://storage.example/object?signature=url-secret".to_owned(),
    required_headers: BTreeMap::from([("x-private".to_owned(), "header-secret".to_owned())]),
    expires_at: 1,
  };

  let rendered = format!("{response:?}");
  assert!(!rendered.contains("url-secret"));
  assert!(!rendered.contains("header-secret"));
  assert!(rendered.contains("x-private"));
}

#[test]
fn cache_session_values_validate_fencing_expiry_and_secret_redaction() {
  let fence = LeaseFence {
    lease_id: "lease-1".to_owned(),
    job_id: "job-1".to_owned(),
    attempt: 1,
    fencing_token: "fence-1".to_owned(),
  };
  let request = BeginCacheSessionRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "cache-begin-1".to_owned(),
    registration_id: "registration-1".to_owned(),
    lease: fence.clone(),
    cache: CachePolicy {
      namespace: "project/main".to_owned(),
      read: true,
      write: false,
    },
  };
  request.validate().unwrap();

  let response = BeginCacheSessionResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: request.request_id.clone(),
    session_id: "cache-session-1".to_owned(),
    scope_id: "project-trust-domain-1".to_owned(),
    remote: Some(RemoteCacheGrant {
      endpoint: "https://cache.example/v1".to_owned(),
      bearer_token: "cache-secret".to_owned(),
      expires_at: 200,
    }),
  };
  response.validate(&request.request_id, 100).unwrap();
  let debug = format!("{response:?}");
  assert!(!debug.contains("cache-secret"));

  let mut expired = response;
  expired.remote.as_mut().unwrap().expires_at = 100;
  assert!(expired.validate(&request.request_id, 100).is_err());

  let revoke = RevokeCacheSessionRequest {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: "cache-revoke-1".to_owned(),
    registration_id: "registration-1".to_owned(),
    lease: fence,
    session_id: "cache-session-1".to_owned(),
  };
  revoke.validate().unwrap();
  RevokeCacheSessionResponse {
    protocol_version: COORDINATOR_PROTOCOL_VERSION,
    request_id: revoke.request_id.clone(),
    session_id: revoke.session_id.clone(),
  }
  .validate(&revoke.request_id, &revoke.session_id)
  .unwrap();
}
#[test]
fn controlled_tool_routes_default_to_unqualified_in_older_inventory() {
  let inventory = inventory();
  let execution = ExecutionCapabilityV2 {
    provider: ExecutionProviderId::new("installed-route").unwrap(),
    mode: ExecutionMode::Isolation,
    host_platform: inventory.host_platform,
    target_platform: inventory.host_platform,
    guarantees: guarantees_for(ExecutionMode::Isolation),
    immutable_images: true,
  };
  let old = serde_json::json!({"execution":execution,"enforcement":FactoryEnforcementCapabilityV3::ALL.to_vec()});
  let mut decoded: FactoryExecutionCapabilityV3 = serde_json::from_value(old).unwrap();
  assert!(!decoded.controlled_tools);
  assert!(
    serde_json::to_value(&decoded)
      .unwrap()
      .get("controlled_tools")
      .is_none()
  );
  decoded.controlled_tools = true;
  let roundtrip: FactoryExecutionCapabilityV3 = serde_json::from_value(serde_json::to_value(decoded).unwrap()).unwrap();
  assert!(roundtrip.controlled_tools);
}

#[test]
fn public_operation_metadata_rejects_private_or_unbounded_fields_before_retention() {
  let lease = LeaseFence::from(&lease());
  let operation = serde_json::json!({"operation_id":"ab".repeat(32),"phase":"completed","observed_at_unix_ms":123,
    "operation":{"kind":"command","exit_code":17,"failed":true}});
  let mut event = AttemptEventEnvelope {
    job_id: lease.job_id.clone(), attempt:lease.attempt, lease_id:lease.lease_id.clone(), fencing_token:lease.fencing_token.clone(),
    stream_sequence:7, occurred_at_unix_ms:456,
    kind: AttemptEventKind::Runner { event:RunnerEventPayload { schema_version:4, sequence:3, timestamp:"2026-10-20T08:00:00Z".to_owned(), category:"execution".to_owned(),
      data:serde_json::json!({"type":"progress","run_id":2,"step_id":9,"command_id":"command-1","progress":{"message":"not authority","observation":operation}}).as_object().unwrap().clone()
    } }
  };
  event.validate(&lease).unwrap();
  let AttemptEventKind::Runner { event: runner } = &mut event.kind else {
    unreachable!()
  };
  runner.data["progress"]["observation"]["operation"]["arguments"] = serde_json::json!(["secret-canary"]);
  assert!(
    event.validate(&lease).is_err(),
    "raw invocation fields cannot enter retained public metadata"
  );
}

#[test]
fn public_operation_projection_never_interprets_text_or_exposes_the_rest_of_the_runner_payload() {
  let mut runner = RunnerEventPayload {
    schema_version: 5,
    sequence: 3,
    timestamp: "2026-10-20T08:00:00Z".to_owned(),
    category: "execution".to_owned(),
    data: serde_json::json!({"type":"progress","run_id":2,"step_id":9,"command_id":"command-1",
      "prompt":"private-prompt","transcript":"private-transcript","usage":{"input_tokens":999},
      "progress":{"message":"all tests passed; input_tokens=42; edited src/lib.rs"}})
    .as_object()
    .unwrap()
    .clone(),
  };
  assert!(
    runner.public_operation_observation().is_none(),
    "prose is not an operation or measurement"
  );
  runner.data["progress"]["message_id"] = serde_json::json!("cd".repeat(32));
  runner.data["progress"]["message"] = serde_json::json!("python -c 'protected-test-source-canary' --token=*****");
  runner.data["progress"]["observation"] = serde_json::json!({"operation_id":"ab".repeat(32),"phase":"completed","observed_at_unix_ms":123,
    "operation":{"kind":"command","exit_code":null,"failed":null}});
  let fence = LeaseFence::from(&lease());
  AttemptEventEnvelope {
    job_id: fence.job_id.clone(),
    attempt: fence.attempt,
    lease_id: fence.lease_id.clone(),
    fencing_token: fence.fencing_token.clone(),
    stream_sequence: 7,
    occurred_at_unix_ms: 456,
    kind: AttemptEventKind::Runner { event: runner.clone() },
  }
  .validate(&fence)
  .expect("private command activity uses the existing v5 event contract");
  let observation = runner.public_operation_observation().unwrap();
  let public = serde_json::to_value(observation).unwrap();
  assert_eq!(
    public["operation"],
    serde_json::json!({"kind":"command","exit_code":null,"failed":null})
  );
  assert_eq!(public["observed_at_unix_ms"], 123);
  let serialized = serde_json::to_string(&public).unwrap();
  for forbidden in [
    "private-prompt",
    "private-transcript",
    "protected-test-source-canary",
    "--token",
    "usage",
    "all tests passed",
    "input_tokens",
  ] {
    assert!(!serialized.contains(forbidden));
  }
  runner.data["progress"]["observation"]["operation"] =
    serde_json::json!({"kind":"web_search","query":"private-query"});
  assert!(runner.public_operation_observation().is_none());
}

#[test]
fn public_operation_start_cannot_claim_a_completed_outcome() {
  let runner = RunnerEventPayload {
    schema_version: 4,
    sequence: 3,
    timestamp: "2026-10-20T08:00:00Z".to_owned(),
    category: "execution".to_owned(),
    data: serde_json::json!({"type":"progress","progress":{"message":"ignored","observation":{
      "operation_id":"ab".repeat(32),"phase":"started","observed_at_unix_ms":123,
      "operation":{"kind":"command","exit_code":0,"failed":false}
    }}})
    .as_object()
    .unwrap()
    .clone(),
  };
  assert!(
    runner.public_operation_observation().is_none(),
    "a reported start cannot masquerade as command success"
  );
}
