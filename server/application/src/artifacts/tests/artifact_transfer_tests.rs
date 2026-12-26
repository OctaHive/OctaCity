use std::{
  collections::BTreeMap,
  future::Future,
  sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
  },
  task::{Context, Poll, Waker},
  time::Duration,
};

use crate::test_support::management_query;
use crate::{
  AgentArtifactError, AgentArtifactTransferUseCases, AgentOperation, AgentRegistrationError, AgentRegistrationInput,
  AgentRegistrationOutcome, AgentRegistrationUseCases, ArtifactHandlers, AuthorizeAgentInput,
  AuthorizeArtifactDownloadQuery, AuthorizeProtectedInputsInput, AuthorizedAgent, BeginAgentArtifactUploadInput,
  CompleteAgentArtifactUploadInput, GetArtifactQuery, ListBuildArtifactsQuery,
};
use async_trait::async_trait;
use octacity_artifact_store::{
  ArtifactBytePublisher, ArtifactIntegrityError, ArtifactObject, ArtifactStore, ArtifactStoreError,
  ArtifactStoreOperation, DownloadAuthorization, UploadAuthorization,
};
use octacity_protocol::{
  AgentCredentialToken, BeginOutputUploadRequest, COORDINATOR_PROTOCOL_VERSION, CompleteOutputUploadRequest,
  LeaseFence as ProtocolLeaseFence, OutputKind, OutputUploadMetadata, ProtectedInputManifestV3, ProtectedInputV3,
};
use octacity_server_domain::{AttemptNumber, JobId, LeaseId, Timestamp};
use octacity_server_store::{
  ArtifactRecordStore as _, LeaseAccess, LeaseFence, RegistrationEpoch,
  testing::{ArtifactLeaseFixture, InMemoryArtifactRecordStore},
};

struct RegistrationStub;

#[async_trait]
impl AgentRegistrationUseCases for RegistrationStub {
  async fn register(&self, _input: AgentRegistrationInput) -> Result<AgentRegistrationOutcome, AgentRegistrationError> {
    unreachable!("Artifact operations do not register Agents")
  }

  async fn authorize(&self, input: AuthorizeAgentInput) -> Result<AuthorizedAgent, AgentRegistrationError> {
    assert_eq!(input.operation, AgentOperation::Upload);
    Ok(AuthorizedAgent::for_test(
      id(6),
      RegistrationEpoch::new(1).unwrap(),
      id(7),
      octacity_protocol::HostCapacity {
        logical_cpu_count: 1,
        total_memory_bytes: 1,
        work_disk_total_bytes: 1,
        state_disk_total_bytes: 1,
        virtualization_available: false,
      },
      false,
      input.operation,
    ))
  }
}

struct ByteStoreStub {
  reject_integrity: Arc<AtomicBool>,
  authorized: Mutex<Vec<ArtifactObject>>,
}

#[async_trait]
impl ArtifactStore for ByteStoreStub {
  async fn authorize_upload(
    &self,
    object: &ArtifactObject,
    expires_in: Duration,
  ) -> Result<UploadAuthorization, ArtifactStoreError> {
    self.authorized.lock().unwrap().push(object.clone());
    Ok(UploadAuthorization {
      url: "https://objects.example/upload?signature=secret".to_owned(),
      required_headers: BTreeMap::from([("x-checksum".to_owned(), "secret-value".to_owned())]),
      expires_in,
    })
  }

  async fn complete_upload(&self, _object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    if self.reject_integrity.load(Ordering::Relaxed) {
      Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::DigestMismatch,
      })
    } else {
      Ok(())
    }
  }

  async fn verify_published(&self, _object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    if self.reject_integrity.load(Ordering::Relaxed) {
      Err(ArtifactStoreError::Integrity {
        reason: ArtifactIntegrityError::DigestMismatch,
      })
    } else {
      Ok(())
    }
  }

  async fn authorize_download(
    &self,
    object: &ArtifactObject,
    expires_in: Duration,
  ) -> Result<DownloadAuthorization, ArtifactStoreError> {
    self.authorized.lock().unwrap().push(object.clone());
    Ok(DownloadAuthorization {
      url: "https://objects.example/download?signature=secret".to_owned(),
      expires_in,
    })
  }

  async fn delete(&self, _object: &ArtifactObject) -> Result<(), ArtifactStoreError> {
    Ok(())
  }
}

#[async_trait]
impl ArtifactBytePublisher for ByteStoreStub {
  async fn publish_verified(&self, _object: &ArtifactObject, _bytes: Vec<u8>) -> Result<(), ArtifactStoreError> {
    Ok(())
  }
}

#[test]
fn ordinary_artifact_storage_cannot_publish_or_retire_compiler_inputs() {
  let bytes = ByteStoreStub {
    reject_integrity: Arc::new(AtomicBool::new(false)),
    authorized: Mutex::new(Vec::new()),
  };
  let object = ArtifactObject::new(id(1), id(2), 0, "a".repeat(64), "application/octet-stream").unwrap();
  assert!(run_ready(bytes.publish_verified(&object, Vec::new())).is_ok());
  assert!(run_ready(bytes.delete(&object)).is_ok());
  assert_eq!(
    (
      run_ready(bytes.publish_compiler_input(&object, Vec::new())),
      run_ready(bytes.retire_compiler_input(&object)),
    ),
    (
      Err(ArtifactStoreError::Backend {
        operation: ArtifactStoreOperation::PublishVerified
      }),
      Err(ArtifactStoreError::Backend {
        operation: ArtifactStoreOperation::Delete
      }),
    )
  );
}

#[test]
fn upload_service_replays_reservations_and_publishes_only_verified_bytes() {
  let (store, service) = service(false);
  let first = run_ready(service.begin_upload(begin_input("request-1"))).unwrap();
  let replay = run_ready(service.begin_upload(begin_input("request-2"))).unwrap();
  assert_eq!(first.upload_id, replay.upload_id);
  assert!(format!("{first:?}").contains("<redacted>"));

  let completed = run_ready(service.complete_upload(complete_input("complete-1", &first.upload_id))).unwrap();
  assert_eq!(completed.upload_id, first.upload_id);
  let replayed = run_ready(service.complete_upload(complete_input("complete-2", &first.upload_id))).unwrap();
  assert_eq!(replayed.upload_id, first.upload_id);
  let upload = run_ready(store.artifact_upload(first.upload_id.parse().unwrap())).unwrap();
  assert!(upload.artifact.state().is_visible());
  let artifact_id = upload.artifact.identity().artifact_id;
  let projection = run_ready(management_query(&service, GetArtifactQuery { artifact_id })).unwrap();
  assert_eq!(projection.name, "results.xml");
  assert_eq!(projection.media_type, "application/xml");
  let listed = run_ready(management_query(
    &service,
    ListBuildArtifactsQuery {
      build_id: id(2),
      limit: 10,
    },
  ))
  .unwrap();
  assert_eq!(listed, vec![projection.clone()]);
  let download = run_ready(management_query(
    &service,
    AuthorizeArtifactDownloadQuery {
      artifact_id,
      observed_at_unix_ms: 3_000,
    },
  ))
  .unwrap();
  assert_eq!(download.artifact, projection);
  let debug = format!("{download:?}");
  assert!(debug.contains("<redacted>"));
  assert!(!debug.contains("signature=secret"));
}

#[test]
fn integrity_failure_returns_the_logical_upload_to_unpublished_pending_state() {
  let (store, service) = service(true);
  let begun = run_ready(service.begin_upload(begin_input("request-1"))).unwrap();
  assert_eq!(
    run_ready(service.complete_upload(complete_input("complete-1", &begun.upload_id))),
    Err(AgentArtifactError::Integrity)
  );
  let upload = run_ready(store.artifact_upload(begun.upload_id.parse().unwrap())).unwrap();
  assert!(!upload.artifact.state().is_visible());
}

#[test]
fn published_metadata_is_not_returned_after_its_object_fails_verification() {
  let (store, service, reject_integrity) = service_with_integrity_gate(false);
  let begun = run_ready(service.begin_upload(begin_input("request-1"))).unwrap();
  run_ready(service.complete_upload(complete_input("complete-1", &begun.upload_id))).unwrap();
  let upload = run_ready(store.artifact_upload(begun.upload_id.parse().unwrap())).unwrap();
  let artifact_id = upload.artifact.identity().artifact_id;
  reject_integrity.store(true, Ordering::Relaxed);

  let get = run_ready(management_query(&service, GetArtifactQuery { artifact_id })).unwrap_err();
  assert_eq!(get.classification(), crate::ApplicationFailure::Unavailable);
  let list = run_ready(management_query(
    &service,
    ListBuildArtifactsQuery {
      build_id: id(2),
      limit: 10,
    },
  ))
  .unwrap_err();
  assert_eq!(list.classification(), crate::ApplicationFailure::Unavailable);
}

#[test]
fn protected_downloads_require_the_authoritative_consuming_job_before_minting_a_capability() {
  let (store, service, _, bytes) = service_with_bytes(false);
  let begun = run_ready(service.begin_upload(begin_input("scoped-input"))).unwrap();
  run_ready(service.complete_upload(complete_input("scoped-input-complete", &begun.upload_id))).unwrap();
  let upload = run_ready(store.artifact_upload(begun.upload_id.parse().unwrap())).unwrap();
  let identity = upload.artifact.identity();
  let manifest = ProtectedInputManifestV3 {
    inputs: vec![ProtectedInputV3 {
      artifact_id: identity.artifact_id.to_string(),
      size_bytes: identity.size_bytes,
      sha256: identity.digest.to_string(),
      media_type: identity.media_type.as_str().to_owned(),
      destination: "/octacity/protected/selected.xml".to_owned(),
    }],
  };
  let before = bytes.authorized.lock().unwrap().len();
  let denied = run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
    job_id: id(999),
    manifest: manifest.clone(),
    observed_at_unix_ms: 3_000,
    lease_expires_at: time(8_000),
  }));
  assert!(
    denied.is_err(),
    "knowing immutable input metadata cannot authorize another Job"
  );
  assert_eq!(bytes.authorized.lock().unwrap().len(), before);
  let allowed = run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
    job_id: id(4),
    manifest,
    observed_at_unix_ms: 3_000,
    lease_expires_at: time(8_000),
  }))
  .unwrap();
  assert_eq!(allowed.len(), 1);
}

#[test]
fn protected_manifest_is_fully_authorized_before_any_download_is_minted() {
  let (store, service, _, bytes) = service_with_bytes(false);
  let begun = run_ready(service.begin_upload(begin_input("preflight-input"))).unwrap();
  run_ready(service.complete_upload(complete_input("preflight-input-complete", &begun.upload_id))).unwrap();
  let upload = run_ready(store.artifact_upload(begun.upload_id.parse().unwrap())).unwrap();
  let identity = upload.artifact.identity();
  let selected = ProtectedInputV3 {
    artifact_id: identity.artifact_id.to_string(),
    size_bytes: identity.size_bytes,
    sha256: identity.digest.to_string(),
    media_type: identity.media_type.as_str().to_owned(),
    destination: "/octacity/protected/selected.xml".to_owned(),
  };
  let mut unavailable = selected.clone();
  unavailable.artifact_id = "ffffffff-ffff-4fff-bfff-ffffffffffff".to_owned();
  unavailable.destination = "/octacity/protected/unavailable.xml".to_owned();
  let before = bytes.authorized.lock().unwrap().len();
  let denied = run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
    job_id: id(4),
    manifest: ProtectedInputManifestV3 {
      inputs: vec![selected, unavailable],
    },
    observed_at_unix_ms: 3_000,
    lease_expires_at: time(8_000),
  }));
  assert!(denied.is_err());
  assert_eq!(
    bytes.authorized.lock().unwrap().len(),
    before,
    "a later unauthorized input must prevent every download capability"
  );
}

#[test]
fn protected_downloads_match_published_identity_and_never_outlive_the_lease() {
  let (store, service) = service(false);
  let begun = run_ready(service.begin_upload(begin_input("request-1"))).unwrap();
  run_ready(service.complete_upload(complete_input("complete-1", &begun.upload_id))).unwrap();
  let upload = run_ready(store.artifact_upload(begun.upload_id.parse().unwrap())).unwrap();
  let identity = upload.artifact.identity();
  let manifest = ProtectedInputManifestV3 {
    inputs: vec![ProtectedInputV3 {
      artifact_id: identity.artifact_id.to_string(),
      size_bytes: identity.size_bytes,
      sha256: identity.digest.to_string(),
      media_type: identity.media_type.as_str().to_owned(),
      destination: "/octacity/protected/results.xml".to_owned(),
    }],
  };

  let transfers = run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
    job_id: id(4),
    manifest: manifest.clone(),
    observed_at_unix_ms: 3_000,
    lease_expires_at: time(8_000),
  }))
  .unwrap();
  assert_eq!(transfers.len(), 1);
  assert_eq!(transfers[0].input, manifest.inputs[0]);
  assert_eq!(transfers[0].capability.expires_at_unix_ms, 8_000);
  assert!(!format!("{:?}", transfers[0].capability).contains("signature=secret"));

  let mut mismatched = manifest;
  mismatched.inputs[0].sha256 = "0".repeat(64);
  assert_eq!(
    run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
      job_id: id(4),
      manifest: mismatched,
      observed_at_unix_ms: 3_000,
      lease_expires_at: time(8_000),
    })),
    Err(AgentArtifactError::Integrity)
  );
}

#[test]
fn protected_download_preserves_signed_logical_media_over_generic_upload_transport() {
  let (store, service, _, bytes) = service_with_bytes(false);
  let mut request = begin_input("captured-private-input");
  request.request.output.kind = OutputKind::Artifact;
  request.request.output.report_format = None;
  request.request.output.content_type = Some("application/vnd.example.protected+json".into());
  request.request.output.transport_content_type = "application/octet-stream".into();
  let begun = run_ready(service.begin_upload(request)).unwrap();
  run_ready(service.complete_upload(complete_input("publish-captured", &begun.upload_id))).unwrap();
  let upload = run_ready(store.artifact_upload(begun.upload_id.parse().unwrap())).unwrap();
  let identity = upload.artifact.identity();
  let manifest = ProtectedInputManifestV3 {
    inputs: vec![ProtectedInputV3 {
      artifact_id: identity.artifact_id.to_string(),
      size_bytes: 42,
      sha256: "42".repeat(32),
      media_type: "application/vnd.example.protected+json".into(),
      destination: "/octacity/protected/selected.json".into(),
    }],
  };
  let authorize = |manifest| {
    run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
      job_id: id(4),
      manifest,
      observed_at_unix_ms: 3000,
      lease_expires_at: time(8000),
    }))
  };
  let transfers = authorize(manifest.clone()).unwrap();
  assert_eq!(transfers[0].input, manifest.inputs[0]);
  let downloads = bytes.authorized.lock().unwrap();
  let requested = downloads.last().unwrap();
  assert_eq!(requested.content_type(), "application/vnd.example.protected+json");
  assert_eq!(requested.artifact_id(), identity.artifact_id);
  assert_eq!(requested.sha256(), "42".repeat(32));
  assert_eq!(requested.size_bytes(), 42);
  drop(downloads);
  for forged in 0..3 {
    let mut changed = manifest.clone();
    match forged {
      0 => changed.inputs[0].media_type = "application/octet-stream".into(),
      1 => changed.inputs[0].sha256 = "43".repeat(32),
      _ => changed.inputs[0].size_bytes = 43,
    }
    assert_eq!(
      authorize(changed),
      Err(AgentArtifactError::Integrity),
      "physical HTTP metadata cannot replace the signed logical byte identity"
    );
  }
}

#[test]
fn protected_grants_do_not_include_an_unselected_published_author_artifact() {
  let (store, service) = service(false);
  let mut private = begin_input("private-upload");
  private.request.upload_key = "author-assertions".into();
  private.request.output.name = "hidden-assertions.xml".into();
  let private = run_ready(service.begin_upload(private)).unwrap();
  run_ready(service.complete_upload(complete_input("private-complete", &private.upload_id))).unwrap();
  let private = run_ready(store.artifact_upload(private.upload_id.parse().unwrap())).unwrap();
  let public = run_ready(service.begin_upload(begin_input("public-upload"))).unwrap();
  run_ready(service.complete_upload(complete_input("public-complete", &public.upload_id))).unwrap();
  let public = run_ready(store.artifact_upload(public.upload_id.parse().unwrap())).unwrap();
  let identity = public.artifact.identity();
  let transfers = run_ready(service.authorize_protected_inputs(AuthorizeProtectedInputsInput {
    job_id: id(4),
    manifest: ProtectedInputManifestV3 {
      inputs: vec![ProtectedInputV3 {
        artifact_id: identity.artifact_id.to_string(),
        size_bytes: identity.size_bytes,
        sha256: identity.digest.to_string(),
        media_type: identity.media_type.as_str().into(),
        destination: "/octacity/protected/context/task.xml".into(),
      }],
    },
    observed_at_unix_ms: 3000,
    lease_expires_at: time(8000),
  }))
  .unwrap();
  assert_eq!(
    transfers
      .iter()
      .map(|transfer| transfer.input.artifact_id.as_str())
      .collect::<Vec<_>>(),
    vec![identity.artifact_id.to_string()]
  );
  let logged = format!("{transfers:?}");
  assert!(!logged.contains(&private.artifact.identity().artifact_id.to_string()));
  assert!(!logged.contains("hidden-assertions") && !logged.contains("signature=secret"));
}

fn service(
  reject_completion: bool,
) -> (
  Arc<InMemoryArtifactRecordStore>,
  ArtifactHandlers<InMemoryArtifactRecordStore, ByteStoreStub>,
) {
  let (store, service, _) = service_with_integrity_gate(reject_completion);
  (store, service)
}

fn service_with_integrity_gate(
  reject_integrity: bool,
) -> (
  Arc<InMemoryArtifactRecordStore>,
  ArtifactHandlers<InMemoryArtifactRecordStore, ByteStoreStub>,
  Arc<AtomicBool>,
) {
  let (store, service, reject_integrity, _) = service_with_bytes(reject_integrity);
  (store, service, reject_integrity)
}

fn service_with_bytes(
  reject_integrity: bool,
) -> (
  Arc<InMemoryArtifactRecordStore>,
  ArtifactHandlers<InMemoryArtifactRecordStore, ByteStoreStub>,
  Arc<AtomicBool>,
  Arc<ByteStoreStub>,
) {
  let access = lease_access();
  let store = Arc::new(InMemoryArtifactRecordStore::new(ArtifactLeaseFixture {
    access,
    build_id: id(2),
    attempt_id: id(3),
    attempt: AttemptNumber::new(1).unwrap(),
    job_id: id(4),
    expires_at: time(10_000),
  }));
  let reject_integrity = Arc::new(AtomicBool::new(reject_integrity));
  let bytes = Arc::new(ByteStoreStub {
    reject_integrity: reject_integrity.clone(),
    authorized: Mutex::default(),
  });
  let service = ArtifactHandlers::new(
    Arc::new(RegistrationStub),
    store.clone(),
    bytes.clone(),
    Duration::from_secs(60),
    Duration::from_secs(30),
  )
  .unwrap();
  (store, service, reject_integrity, bytes)
}

fn begin_input(request_id: &str) -> BeginAgentArtifactUploadInput {
  BeginAgentArtifactUploadInput {
    route_lease_id: id::<LeaseId>(5).to_string(),
    request: BeginOutputUploadRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.to_owned(),
      registration_id: "registration-1".to_owned(),
      lease: protocol_lease(),
      upload_key: "output-1".to_owned(),
      output: OutputUploadMetadata {
        run_id: 1,
        task_id: 1,
        kind: OutputKind::Report,
        name: "results.xml".to_owned(),
        content_type: None,
        report_format: Some("junit/custom-v2".to_owned()),
        transport_content_type: "application/xml".to_owned(),
        size_bytes: 42,
        sha256: "42".repeat(32),
      },
    },
    credential: credential(),
    observed_at_unix_ms: 1_000,
  }
}

fn complete_input(request_id: &str, upload_id: &str) -> CompleteAgentArtifactUploadInput {
  CompleteAgentArtifactUploadInput {
    route_lease_id: id::<LeaseId>(5).to_string(),
    request: CompleteOutputUploadRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.to_owned(),
      registration_id: "registration-1".to_owned(),
      lease: protocol_lease(),
      upload_id: upload_id.to_owned(),
    },
    credential: credential(),
    observed_at_unix_ms: 2_000,
  }
}

fn protocol_lease() -> ProtocolLeaseFence {
  ProtocolLeaseFence {
    lease_id: id::<LeaseId>(5).to_string(),
    job_id: id::<JobId>(4).to_string(),
    attempt: 1,
    fencing_token: "05".repeat(32),
  }
}

fn lease_access() -> LeaseAccess {
  LeaseAccess {
    lease_id: id(5),
    fence: LeaseFence::from_bytes([5; 32]),
    agent_id: id(6),
    registration_epoch: RegistrationEpoch::new(1).unwrap(),
  }
}

fn credential() -> AgentCredentialToken {
  AgentCredentialToken::parse(
    "registration.00000000-0000-0000-0000-000000000001.BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
  )
  .unwrap()
}

fn time(value: i64) -> Timestamp {
  Timestamp::from_unix_millis(value).unwrap()
}

fn id<T>(value: u64) -> T
where
  T: std::str::FromStr,
  T::Err: std::fmt::Debug,
{
  format!("00000000-0000-0000-0000-{value:012x}").parse().unwrap()
}

fn run_ready<T>(future: impl Future<Output = T>) -> T {
  let mut future = std::pin::pin!(future);
  let mut context = Context::from_waker(Waker::noop());
  match future.as_mut().poll(&mut context) {
    Poll::Ready(value) => value,
    Poll::Pending => panic!("in-memory Artifact test unexpectedly awaited external I/O"),
  }
}
