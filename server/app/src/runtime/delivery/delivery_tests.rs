//! Trusted process bridge: ceiling validation precedes materialization and spawn.
use super::{
  FactoryDeliveryInputs, FactoryDeliveryMaterializer, FactoryDeliveryPolicy, FactoryDeliveryPolicyDraft,
  FactoryDeliveryTargetPolicy, HostedFactoryCandidatePublisher,
};
use octacity_delivery_protocol::ReviewMetadata;
use octacity_server_application::{
  ApplicationError, FactoryCandidatePublicationRequest, FactoryCandidatePublisher, FactoryExecutionClock,
};
use octacity_server_delivery::DeliveryAdapterRegistry;
use octacity_server_domain::{ArtifactId, ImmutableRevision, ProjectId, RepositoryId, Timestamp};
use octacity_server_factory::*;
use std::{
  sync::{
    Arc,
    atomic::{AtomicI64, Ordering},
  },
  time::Duration,
};
use tokio_util::sync::CancellationToken;
fn key(s: &str) -> FactoryKey {
  FactoryKey::new(s).unwrap()
}
fn at(n: i64) -> Timestamp {
  Timestamp::from_unix_millis(n).unwrap()
}
struct Clock(AtomicI64, std::sync::Mutex<std::collections::VecDeque<i64>>);
impl Default for Clock {
  fn default() -> Self {
    Self(AtomicI64::new(10), Default::default())
  }
}
impl FactoryExecutionClock for Clock {
  fn now(&self) -> Result<Timestamp, ApplicationError> {
    Ok(at(
      self
        .1
        .lock()
        .unwrap()
        .pop_front()
        .unwrap_or_else(|| self.0.load(Ordering::SeqCst)),
    ))
  }
}
#[cfg(unix)]
struct ElapsedClock(tokio::time::Instant);
#[cfg(unix)]
impl FactoryExecutionClock for ElapsedClock {
  fn now(&self) -> Result<Timestamp, ApplicationError> {
    Ok(at(10 + i64::try_from(self.0.elapsed().as_millis()).unwrap()))
  }
}
struct NoMaterial;
#[async_trait::async_trait]
impl FactoryDeliveryMaterializer for NoMaterial {
  async fn stage(
    &self,
    _: &FactoryCandidatePublicationRequest,
    _: &FactoryDeliveryInputs,
  ) -> Result<(), ApplicationError> {
    panic!("denied delivery must not expose protected input handles")
  }
}
fn fixture(plugin: ImmutableReference) -> (FactoryDeliveryPolicy, FactoryCandidatePublicationRequest) {
  fixture_for(
    plugin,
    ProjectId::generate(),
    RepositoryId::generate(),
    "refs/heads/main",
    FactoryDigest::from_bytes([5; 32]),
  )
}
fn fixture_for(
  plugin: ImmutableReference,
  project: ProjectId,
  repository: RepositoryId,
  base_reference: &str,
  configuration_digest: FactoryDigest,
) -> (FactoryDeliveryPolicy, FactoryCandidatePublicationRequest) {
  let policy = FactoryDeliveryPolicy::new(
    key("review-policy"),
    key("v1"),
    FactoryDeliveryPolicyDraft {
      plugin,
      configuration_digest,
      project_id: project,
      repository_id: repository,
      repository_locator: "repository:accepted-project".into(),
      credential_profile: key("delivery-writer"),
      credential_handle: "protected-delivery-grant".into(),
      network_hosts: vec![NetworkHost::new("forge.example").unwrap()],
      target: FactoryDeliveryTargetPolicy {
        base_reference: base_reference.into(),
        candidate_reference_prefix: "refs/heads/review/accepted-candidate-".into(),
      },
      review: ReviewMetadata {
        title: "Accepted candidate".into(),
        summary: "Verified".into(),
        draft: true,
      },
    },
  )
  .unwrap();
  let target = policy.reference().clone();
  let request = FactoryCandidatePublicationRequest {
    operation_id: FactoryDigest::from_bytes([1; 32]),
    work_id: WorkEnvelopeId::generate(),
    cycle_id: WorkflowCycleId::generate(),
    accepted_input_digest: FactoryDigest::from_bytes([6; 32]),
    candidate: CandidateSubject::new(
      ExactSubject::new(project, repository, ImmutableRevision::new("1".repeat(40)).unwrap()),
      ImmutableRevision::new("2".repeat(40)).unwrap(),
      FactoryDigest::from_bytes([9; 32]),
    ),
    bundle: FactoryArtifactReference::new(ArtifactId::generate(), FactoryDigest::from_bytes([3; 32]), 100).unwrap(),
    manifest: FactoryArtifactReference::new(ArtifactId::generate(), FactoryDigest::from_bytes([2; 32]), 100).unwrap(),
    target,
    review_metadata: None,
    require_review_url: false,
    rework: None,
    permissions: FactoryPermissionSet::default(),
    budget: BudgetLimit::new(1, 1000, 1, 1, 1_048_576).unwrap(),
    deadline: at(1000),
    publish_until: None,
    started_at: at(1),
    authority_expires_at: at(1000),
  };
  (policy, request)
}
#[tokio::test]
async fn delivery_cannot_resolve_credentials_outside_the_frozen_ceiling() {
  let root = tempfile::tempdir().unwrap();
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  let (policy, request) = fixture(ImmutableReference::new(
    key("provider-plugin"),
    key("v1"),
    FactoryDigest::from_bytes([4; 32]),
  ));
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(registry),
    vec![policy],
    Arc::new(NoMaterial),
    Arc::new(Clock::default()),
    Duration::from_secs(1),
    Duration::from_millis(50),
    CancellationToken::new(),
  )
  .unwrap();
  assert!(matches!(
    publisher.publish(&request).await,
    Err(ApplicationError::InvalidInput)
  ));
}

#[cfg(unix)]
#[derive(Default)]
struct Material {
  staged: std::sync::atomic::AtomicUsize,
  expire_during_stage: Option<(Arc<Clock>, Timestamp)>,
  fail_once: std::sync::atomic::AtomicBool,
}
#[cfg(unix)]
#[async_trait::async_trait]
impl FactoryDeliveryMaterializer for Material {
  async fn stage(
    &self,
    request: &FactoryCandidatePublicationRequest,
    inputs: &FactoryDeliveryInputs,
  ) -> Result<(), ApplicationError> {
    assert_eq!(inputs.bundle.sha256, request.bundle.content_digest().to_string());
    assert_eq!(inputs.manifest.sha256, request.manifest.content_digest().to_string());
    assert_ne!(inputs.bundle.handle, inputs.manifest.handle);
    if self.fail_once.swap(false, Ordering::SeqCst) {
      return Err(ApplicationError::unavailable());
    }
    self.staged.fetch_add(1, Ordering::SeqCst);
    if let Some((clock, cutoff)) = &self.expire_during_stage {
      clock.0.store(cutoff.unix_millis(), Ordering::SeqCst);
    }
    Ok(())
  }
}
#[cfg(unix)]
#[tokio::test]
async fn exact_delivery_is_hosted_under_its_ceiling_and_retains_remote_facts() {
  hosted_publication(false, false, Some("refs/heads/production"), 1).await;
}
#[cfg(unix)]
#[tokio::test]
async fn hosted_initial_publication_returns_a_write_ack_and_preserves_read_cooldown() {
  let configuration = FactoryDigest::from_bytes([5; 32]);
  let operation = "01".repeat(32);
  let ack = serde_json::json!({"protocol_version":1,"request_id":operation,"outcome":{
    "status":"write_accepted", "payload":{"delivery_id":operation,"review_identity":"23"}
  }});
  let throttled = serde_json::json!({"protocol_version":1,"request_id":operation,"outcome":{
    "status":"failure", "payload":{"class":"transient","retry_after_millis":19}
  }});
  let prewrite = serde_json::json!({"protocol_version":1,"request_id":operation,"outcome":{
    "status":"failure", "payload":{"class":"before_write_transient","retry_after_millis":19}
  }});
  let root = tempfile::tempdir().unwrap();
  let interpreter = root.path().join("fixture-shell");
  let shell = interpreter.display();
  let script = format!(
    r#"#!{shell}
IFS= read -r frame || exit 91
case "$frame" in
  *'"operation":"publish"'*)
    [ "$OCTACITY_DELIVERY_WRITE_ACK" = 1 ] || exit 92
    if [ -e prepared ]; then reply='{ack}'; else : > prepared; reply='{prewrite}'; fi ;;
  *'"operation":"observe"'*) reply='{throttled}' ;;
  *) exit 93 ;;
esac
printf '%s\n' "$reply"
"#
  );
  let directory = root.path().join("provider-plugin");
  std::fs::create_dir(&directory).unwrap();
  let plugin = install_publication_fixture(&directory, &script, configuration, 1);
  declare_write_acknowledgment(&directory);
  let (policy, mut request) = fixture(plugin);
  request.permissions = policy.required_permissions(None).unwrap();
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
    vec![policy],
    Arc::new(Material {
      fail_once: std::sync::atomic::AtomicBool::new(true),
      ..Material::default()
    }),
    Arc::new(Clock::default()),
    Duration::from_secs(3),
    Duration::from_millis(50),
    CancellationToken::new(),
  )
  .unwrap();
  assert!(matches!(publisher.publish(&request).await,
    Err(ApplicationError::PublicationBeforeWrite(state)) if !state.requires_write_confirmation()
  ));
  assert!(
    !directory.join("prepared").exists(),
    "a staging error must occur before adapter dispatch"
  );
  assert!(
    matches!(publisher.publish(&request).await,
      Err(ApplicationError::PublicationBeforeWrite(state)) if !state.requires_write_confirmation()
    ),
    "a failure to start the adapter must permit another attempt"
  );
  assert!(!directory.join("prepared").exists());
  std::os::unix::fs::symlink("/bin/sh", interpreter).unwrap();
  assert!(matches!(publisher.publish(&request).await,
    Err(ApplicationError::PublicationBeforeWrite(state)) if !state.requires_write_confirmation() && state.retry_at == Some(at(29))
  ));
  assert!(matches!(publisher.publish(&request).await,
    Err(ApplicationError::PublicationWriteAccepted(Some(review))) if review.as_str() == "23"
  ));
  assert!(matches!(publisher.confirm_write(&request, None).await,
    Err(ApplicationError::PublicationDeferred(retry_at)) if retry_at == at(29)
  ));
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn staging_timeout_leaves_time_to_record_a_proven_pre_write_failure() {
  struct StalledMaterializer;
  #[async_trait::async_trait]
  impl FactoryDeliveryMaterializer for StalledMaterializer {
    async fn stage(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: &FactoryDeliveryInputs,
    ) -> Result<(), ApplicationError> {
      std::future::pending().await
    }
  }

  let root = tempfile::tempdir().unwrap();
  let directory = root.path().join("provider-plugin");
  std::fs::create_dir(&directory).unwrap();
  let plugin = install_publication_fixture(
    &directory,
    "#!/bin/sh\nexit 90\n",
    FactoryDigest::from_bytes([5; 32]),
    1,
  );
  let registry = Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap());
  for (deadline, lease_end) in [(4000, 1000), (1000, 4000)] {
    let (policy, mut request) = fixture(plugin.clone());
    request.permissions = policy.required_permissions(None).unwrap();
    request.budget = BudgetLimit::new(1, 6000, 1, 1, 1_048_576).unwrap();
    request.deadline = at(deadline);
    request.authority_expires_at = at(lease_end);
    let clock = Arc::new(ElapsedClock(tokio::time::Instant::now()));
    let publisher = HostedFactoryCandidatePublisher::new(
      registry.clone(),
      vec![policy],
      Arc::new(StalledMaterializer),
      clock.clone(),
      Duration::from_secs(5),
      Duration::from_millis(150),
      CancellationToken::new(),
    )
    .unwrap()
    .with_factory_poll_interval(Duration::from_secs(8));
    assert!(matches!(
      publisher.publish(&request).await,
      Err(ApplicationError::PublicationBeforeWrite(recovery)) if !recovery.requires_write_confirmation()
        && recovery.rejection == FlowResultRejection::PublicationTimedOut { phase: FactoryPublicationPhase::PrepareCandidate }
    ));
    let observed = clock.now().unwrap();
    assert!(
      observed < request.authority_expires_at,
      "the worker still needs authority to commit the failed preparation"
    );
    if deadline < lease_end {
      assert_eq!(
        observed, request.deadline,
        "legacy staging may use the full manual step window"
      );
    }
  }
}

#[cfg(unix)]
#[tokio::test]
async fn invalid_staged_candidate_is_a_confirmed_pre_write_rejection() {
  struct MismatchedMaterializer;
  #[async_trait::async_trait]
  impl FactoryDeliveryMaterializer for MismatchedMaterializer {
    async fn stage(
      &self,
      _: &FactoryCandidatePublicationRequest,
      _: &FactoryDeliveryInputs,
    ) -> Result<(), ApplicationError> {
      Err(ApplicationError::PublicationRejected(
        FactoryPublicationRejection::CandidateProofMismatch,
      ))
    }
  }

  let root = tempfile::tempdir().unwrap();
  let directory = root.path().join("provider-plugin");
  std::fs::create_dir(&directory).unwrap();
  let plugin = install_publication_fixture(
    &directory,
    "#!/bin/sh\n: > published\nexit 90\n",
    FactoryDigest::from_bytes([5; 32]),
    1,
  );
  let (policy, mut request) = fixture(plugin);
  request.permissions = policy.required_permissions(None).unwrap();
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
    vec![policy],
    Arc::new(MismatchedMaterializer),
    Arc::new(Clock::default()),
    Duration::from_secs(3),
    Duration::from_millis(50),
    CancellationToken::new(),
  )
  .unwrap();
  let error = publisher.publish(&request).await.unwrap_err();
  assert!(!directory.join("published").exists());
  assert!(
    matches!(
      error,
      ApplicationError::PublicationBeforeWriteRejected(FactoryPublicationRejection::CandidateProofMismatch)
    ),
    "lost explicit proof of no write: {error:?}"
  );
}

#[cfg(unix)]
#[tokio::test]
async fn hosted_initial_publication_leaves_time_for_confirmation_when_the_step_ends_before_the_lease() {
  let poll_interval = Duration::from_millis(900);
  let operation = "01".repeat(32);
  let ack = serde_json::json!({"protocol_version":1,"request_id":operation,"outcome":{
    "status":"write_accepted", "payload":{"delivery_id":operation,"review_identity":"23"}
  }});
  let absent = serde_json::json!({"protocol_version":1,"request_id":operation,"outcome":{"status":"absent"}});
  let script = format!(
    r#"#!/bin/sh
IFS= read -r frame || exit 91
case "$frame" in
  *'"operation":"publish"'*)
    IFS= read -r cancel || exit 92
    case "$cancel" in *'"operation":"cancel"'*) ;; *) exit 93 ;; esac
    printf '%s\n' '{ack}'
    /bin/sleep 10;;
  *'"operation":"observe"'*) printf '%s\n' '{absent}';;
  *) exit 95;;
esac
"#,
  );
  let root = tempfile::tempdir().unwrap();
  let directory = root.path().join("provider-plugin");
  std::fs::create_dir(&directory).unwrap();
  let plugin = install_publication_fixture(&directory, &script, FactoryDigest::from_bytes([5; 32]), 1);
  declare_write_acknowledgment(&directory);
  let (policy, mut request) = fixture(plugin);
  request.permissions = policy.required_permissions(None).unwrap();
  request.budget = BudgetLimit::new(1, 2500, 1, 1, 1_048_576).unwrap();
  request.deadline = at(2300);
  request.authority_expires_at = at(15_000);
  let clock = Arc::new(ElapsedClock(tokio::time::Instant::now()));
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
    vec![policy],
    Arc::new(Material::default()),
    clock.clone(),
    Duration::from_secs(3),
    Duration::from_millis(650),
    CancellationToken::new(),
  )
  .unwrap()
  .with_factory_poll_interval(poll_interval);
  let mut short_request = request.clone();
  short_request.deadline = at(500);
  let Err(ApplicationError::PublicationBeforeWrite(refusal)) = publisher.publish(&short_request).await else {
    panic!("publication must not start when the attempt cannot fit the confirmation window");
  };
  assert_eq!(
    serde_json::to_value(refusal.rejection).unwrap(),
    serde_json::json!({"kind":"publication_timed_out", "phase":"confirmation_window"}),
  );
  let Err(ApplicationError::PublicationWriteAccepted(Some(review))) = publisher.publish(&request).await else {
    panic!("shutdown must retain the successful write");
  };
  assert_eq!(review.as_str(), "23");
  assert!(
    clock.now().unwrap() < request.deadline,
    "there must be time to settle the ACK"
  );
  // The worker has stored the ACK and waits a full interval before its next pass.
  tokio::time::sleep(poll_interval).await;
  assert!(
    publisher
      .confirm_write(&request, Some(&review))
      .await
      .unwrap()
      .is_none()
  );
}

#[cfg(unix)]
#[tokio::test]
async fn legacy_initial_publication_cannot_run_during_cleanup_after_authority_expires() {
  let configuration = FactoryDigest::from_bytes([5; 32]);
  let root = tempfile::tempdir().unwrap();
  let directory = root.path().join("provider-plugin");
  std::fs::create_dir(&directory).unwrap();
  let plugin = install_publication_fixture(
    &directory,
    "#!/bin/sh\nIFS= read -r frame || exit 91\n: > started\nIFS= read -r cancel || exit 92\n: > cleanup-effect\n",
    configuration,
    1,
  );
  let (policy, mut request) = fixture(plugin);
  request.permissions = policy.required_permissions(None).unwrap();
  request.budget = BudgetLimit::new(1, 5_000, 1, 1, 1_048_576).unwrap();
  request.deadline = at(5000);
  request.authority_expires_at = at(5000);
  request.publish_until = Some(at(1200));
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
    vec![policy],
    Arc::new(Material::default()),
    Arc::new(ElapsedClock(tokio::time::Instant::now())),
    Duration::from_secs(5),
    Duration::from_secs(1),
    CancellationToken::new(),
  )
  .unwrap();
  let error = publisher.publish(&request).await.unwrap_err();
  assert!(
    matches!(
      error,
      ApplicationError::PublicationTimedOut(FactoryPublicationPhase::Adapter)
    ),
    "{error:?}"
  );
  assert!(
    directory.join("started").exists(),
    "fixture must receive the publication request"
  );
  assert!(
    !directory.join("cleanup-effect").exists(),
    "the adapter must be stopped at the evidence deadline before cooperative cleanup"
  );
}

#[cfg(unix)]
#[tokio::test]
async fn a_legacy_adapter_can_read_and_publish_a_receipt_within_the_manual_limit() {
  let configuration = FactoryDigest::from_bytes([5; 32]);
  let manual_limit_millis = 15_000;
  let manual_limit = Duration::from_millis(manual_limit_millis);
  for protocol_max in [1, 4] {
    let repository = RepositoryId::generate();
    let response = publication_receipt_fixture(repository, configuration, "refs/heads/main", "observed");
    let script = format!(
      "#!/bin/sh\nIFS= read -r frame || exit 91\n\
       [ \"$OCTACITY_DELIVERY_WRITE_ACK\" != 1 ] || exit 92\n\
       /bin/sleep 1.8\n\
       printf '%s\\n' '{response}'\n"
    );
    let root = tempfile::tempdir().unwrap();
    let directory = root.path().join("provider-plugin");
    std::fs::create_dir(&directory).unwrap();
    let plugin = install_publication_fixture(&directory, &script, configuration, protocol_max);
    let (policy, mut request) = fixture_for(
      plugin,
      ProjectId::generate(),
      repository,
      "refs/heads/main",
      configuration,
    );
    request.permissions = policy.required_permissions(None).unwrap();
    request.budget = BudgetLimit::new(1, manual_limit_millis, 1, 1, 1_048_576).unwrap();
    request.deadline = at(i64::try_from(manual_limit_millis).unwrap());
    if protocol_max == 1 {
      request.authority_expires_at = at(2400);
    } else {
      request.authority_expires_at = at(60_000);
      request.publish_until = Some(at(2400));
    }
    let publisher = HostedFactoryCandidatePublisher::new(
      Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
      vec![policy],
      Arc::new(Material::default()),
      Arc::new(ElapsedClock(tokio::time::Instant::now())),
      manual_limit,
      Duration::from_millis(800),
      CancellationToken::new(),
    )
    .unwrap()
    .with_factory_poll_interval(manual_limit);
    for read_back in [false, true] {
      if protocol_max == 1 {
        request.authority_expires_at = at(publisher.clock.now().unwrap().unix_millis() + 2400);
      }
      request.publish_until = (protocol_max == 4).then(|| at(publisher.clock.now().unwrap().unix_millis() + 2400));
      let publication = if read_back {
        publisher.observe(&request).await.unwrap().expect("existing PR")
      } else {
        publisher.publish(&request).await.unwrap()
      };
      assert_eq!(
        serde_json::to_value(publication.facts).unwrap()["review_identity"],
        "23"
      );
    }
  }
}

#[cfg(unix)]
#[tokio::test]
async fn hosted_repair_recovers_the_existing_review_when_staging_reaches_the_cutoff() {
  hosted_publication(true, false, Some("refs/heads/production"), 1).await;
  hosted_publication(true, false, Some("refs/heads/production"), 4).await;
}
#[cfg(unix)]
#[tokio::test]
async fn one_installed_publication_policy_supports_distinct_operations_and_stable_replay() {
  hosted_publication(false, true, None, 1).await;
}
#[cfg(unix)]
fn install_publication_fixture(
  directory: &std::path::Path,
  script: &str,
  configuration_digest: FactoryDigest,
  protocol_max: u16,
) -> ImmutableReference {
  use sha2::{Digest as _, Sha256};
  use std::{fs, os::unix::fs::PermissionsExt as _};
  let sha = hex::encode(Sha256::digest(script.as_bytes()));
  fs::write(directory.join("plugin"), script).unwrap();
  fs::set_permissions(directory.join("plugin"), fs::Permissions::from_mode(0o700)).unwrap();
  fs::write(directory.join("adapter.toml"),format!("manifest_version = 1\nadapter_id = \"provider-plugin\"\nexecutable = \"plugin\"\nexecutable_sha256 = {sha:?}\n[protocol]\nmin = 1\nmax = {protocol_max}\n[capabilities]\nobserve = true\npublish = true\ncancel = true\nidempotency = \"observe_before_retry\"\ncredential_class = \"delivery_write\"\nconfiguration_digest = {:?}\n",configuration_digest.to_string())).unwrap();
  ImmutableReference::new(key("provider-plugin"), key("v1"), sha.parse().unwrap())
}

#[cfg(unix)]
fn declare_write_acknowledgment(directory: &std::path::Path) {
  use std::io::Write as _;
  let mut manifest = std::fs::OpenOptions::new()
    .append(true)
    .open(directory.join("adapter.toml"))
    .unwrap();
  manifest.write_all(b"write_acknowledgment = true\n").unwrap();
}

#[cfg(unix)]
fn publication_receipt_fixture(
  repository: RepositoryId,
  configuration: FactoryDigest,
  base_reference: &str,
  status: &str,
) -> serde_json::Value {
  let operation = "01".repeat(32);
  let reference = format!("refs/heads/review/accepted-candidate-{operation}");
  serde_json::json!({"protocol_version":1,"request_id":operation,"outcome":{"status":status,"payload":{
    "delivery_id":operation,"repository_id":repository,
    "base_revision":"1".repeat(40),"candidate_revision":"2".repeat(40),"changeset_digest":"02".repeat(32),
    "decision_digest":"06".repeat(32),"configuration_digest":configuration,
    "target":{"base_reference":base_reference,"candidate_reference":reference},
    "branch_reference":reference,"remote_head":"2".repeat(40),
    "review":{"identity":"23","state":"open","head":"2".repeat(40),"base":"1".repeat(40)}}}})
}

#[cfg(unix)]
async fn hosted_publication(
  repair_required: bool,
  distinct_operations: bool,
  prepared_target: Option<&str>,
  protocol_max: u16,
) {
  use sha2::{Digest as _, Sha256};
  use std::{fs, os::unix::fs::PermissionsExt as _};
  let root = tempfile::tempdir().unwrap();
  let directory = root.path().join("provider-plugin");
  fs::create_dir(&directory).unwrap();
  let (_, original) = fixture(ImmutableReference::new(
    key("provider-plugin"),
    key("v1"),
    FactoryDigest::from_bytes([4; 32]),
  ));
  let configuration_digest = if prepared_target.is_some() {
    fs::set_permissions(&directory, fs::Permissions::from_mode(0o700)).unwrap();
    for name in ["credentials", "inputs"] {
      let path = directory.join(name);
      fs::create_dir(&path).unwrap();
      fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let configuration = format!(
      r#"
config_version = 1
api_base = "https://forge.example/"
api_version = "2026-03-10"
git_path = "/bin/sh"
git_sha256 = {:?}
credential_directory = "credentials"
input_directory = "inputs"
[repositories."repository:accepted-project"]
repository_id = "{}"
owner = "team"
name = "actual-repository"
remote = "https://forge.example/team/actual-repository.git"
"#,
      hex::encode(Sha256::digest(fs::read("/bin/sh").unwrap())),
      original.candidate.exact().repository_id(),
    );
    let path = directory.join("github-plugin.toml");
    fs::write(&path, &configuration).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
    hex::encode(Sha256::digest(configuration))
      .parse::<FactoryDigest>()
      .unwrap()
  } else {
    FactoryDigest::from_bytes([5; 32])
  };
  let base_reference = prepared_target.unwrap_or("refs/heads/main");
  let metadata = serde_json::json!({"title":"Prepared PR","summary":"Verified candidate"});
  let review = serde_json::to_string(&ReviewMetadata {
    title: "Prepared PR".into(),
    summary: "Verified candidate".into(),
    draft: true,
  })
  .unwrap();
  let check_publish = if prepared_target.is_some() {
    format!(
      "printf '%s' \"$frame\" > publish-request.json\ncase \"$frame\" in\n*'\"base_reference\":\"{base_reference}\"'*'\"review\":{review}'*) ;;\n*) exit 93 ;;\nesac\n"
    )
  } else {
    String::new()
  };
  let response = publication_receipt_fixture(
    original.candidate.exact().repository_id(),
    configuration_digest,
    base_reference,
    if repair_required { "repair_required" } else { "observed" },
  );
  let mut second_response = response.clone();
  if distinct_operations {
    second_response["request_id"] = serde_json::json!("08".repeat(32));
    second_response["outcome"]["payload"]["delivery_id"] = serde_json::json!("08".repeat(32));
    second_response["outcome"]["payload"]["target"]["candidate_reference"] =
      serde_json::json!(format!("refs/heads/review/accepted-candidate-{}", "08".repeat(32)));
    second_response["outcome"]["payload"]["branch_reference"] =
      second_response["outcome"]["payload"]["target"]["candidate_reference"].clone();
    second_response["outcome"]["payload"]["candidate_revision"] = serde_json::json!("4".repeat(40));
    second_response["outcome"]["payload"]["remote_head"] = serde_json::json!("4".repeat(40));
    second_response["outcome"]["payload"]["review"]["head"] = serde_json::json!("4".repeat(40));
    second_response["outcome"]["payload"]["review"]["identity"] = serde_json::json!("24");
  }
  let ack = serde_json::json!({"protocol_version":1,"request_id":"01".repeat(32),"outcome":{"status":"acknowledged","payload":{"delivery_id":"01".repeat(32)}}});
  let denied = serde_json::json!({"protocol_version":1,"request_id":"01".repeat(32),
    "outcome":{"status":"failure","payload":{"class":"permanent","retry_after_millis":null}}});
  let mut confirmation = response.clone();
  confirmation["protocol_version"] = serde_json::json!(4);
  confirmation["outcome"]["status"] = serde_json::json!("observed");
  let script = format!(
    "#!/bin/sh\nIFS= read -r frame || exit 91\nif [ \"${{HOME+x}}\" = x ]; then exit 92; fi\ncase \"$frame\" in *'\"operation\":\"publish\"'*) {check_publish} : ;; esac\ncase \"$frame\" in\n*'\"operation\":\"cancel\"'*) printf '%s\\n' '{ack}';;\n*'\"operation\":\"confirm_publication\"'*'\"review_identity\":\"23\"'*) printf '%s' \"$frame\" > confirmation-request.json && printf '%s\\n' '{confirmation}';;\n*'\"title\":\"Blocked by provider\"'*) printf '%s\\n' '{denied}';;\n*'\"title\":\"Long description\"'*) printf '%s' \"$frame\" > observed-review.json && printf '%s\\n' '{response}';;\n*'0808080808080808080808080808080808080808080808080808080808080808'*) printf '%s\\n' '{second_response}';;\n*) printf '%s\\n' '{response}';;\nesac\n"
  );
  let plugin = install_publication_fixture(&directory, &script, configuration_digest, protocol_max);
  let sha = plugin.digest().to_string();
  let (mut policy, mut request) = fixture_for(
    plugin.clone(),
    original.candidate.exact().project_id(),
    original.candidate.exact().repository_id(),
    base_reference,
    configuration_digest,
  );
  request.require_review_url = prepared_target.is_some();
  request.review_metadata = prepared_target.map(|_| serde_json::from_value(metadata).unwrap());
  request.permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![plugin],
    secret_profiles: vec![key("delivery-writer")],
    network_hosts: vec![NetworkHost::new("forge.example").unwrap()],
    ..Default::default()
  })
  .unwrap();
  let clock = Arc::new(Clock::default());
  let cutoff = at(100);
  let material = Arc::new(Material {
    expire_during_stage: repair_required.then(|| (clock.clone(), cutoff)),
    ..Material::default()
  });
  let registry = DeliveryAdapterRegistry::discover(root.path()).unwrap();
  if prepared_target.is_some() {
    super::factory_delivery_file::install_github_review_links(
      &mut policy,
      registry.resolve("provider-plugin", &sha).unwrap(),
    )
    .unwrap();
  }
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(registry),
    vec![policy],
    material.clone(),
    clock.clone(),
    Duration::from_secs(1),
    Duration::from_millis(50),
    CancellationToken::new(),
  )
  .unwrap();
  if prepared_target.is_some() {
    // The stub adapter returns a receipt without reading GitHub files. Resolving
    // its link in the host must use the provider settings pinned at installation.
    fs::remove_file(directory.join("github-plugin.toml")).unwrap();
  }
  if repair_required {
    let known_review = FactorySafeText::new("23").unwrap();
    request.publish_until = Some(cutoff);
    assert!(clock.now().unwrap() < cutoff);
    assert!(
      publisher
        .observe(&request)
        .await
        .expect("repair observation must remain recoverable")
        .is_none()
    );
    let confirmed_before_cutoff = publisher
      .confirm_write(&request, Some(&known_review))
      .await
      .unwrap()
      .expect("read-only confirmation can use the existing PR even when its description has changed");
    assert!(matches!(
      publisher.publish(&request).await,
      Err(ApplicationError::PublicationRejected(
        octacity_server_application::FactoryPublicationRejection::ValidationExpired
      ))
    ));
    assert_eq!(clock.now().unwrap(), cutoff);
    assert_eq!(material.staged.load(Ordering::SeqCst), 1);
    assert!(!directory.join("publish-request.json").exists());
    let recovered = publisher
      .observe(&request)
      .await
      .expect("an owned PR can still be observed after the write cutoff")
      .expect("the existing PR receipt must survive an outdated description");
    assert_eq!(recovered.operation_id, request.operation_id);
    assert_eq!(recovered.candidate, request.candidate);
    let facts = serde_json::to_value(recovered.facts).unwrap();
    assert_eq!(facts["review_identity"], "23");
    assert_eq!(
      facts["review_url"],
      "https://forge.example/team/actual-repository/pull/23"
    );
    let confirmed_after_cutoff = publisher
      .confirm_write(&request, Some(&known_review))
      .await
      .unwrap()
      .unwrap();
    assert_eq!(confirmed_before_cutoff.receipt, recovered.receipt);
    assert_eq!(confirmed_after_cutoff.receipt, recovered.receipt);
    assert_eq!(directory.join("confirmation-request.json").exists(), protocol_max == 4);
    assert!(!directory.join("publish-request.json").exists());
    return;
  }
  assert_ne!(request.candidate.changeset_digest(), request.manifest.content_digest());
  let publication = publisher
    .publish(&request)
    .await
    .expect("the exact authorized candidate must be hosted");
  assert_eq!(publication.operation_id, request.operation_id);
  assert_eq!(publication.candidate, request.candidate);
  let facts = serde_json::to_value(publication.facts).unwrap();
  assert_eq!(facts["review_identity"], "23");
  if prepared_target.is_some() {
    assert_eq!(
      facts["review_url"],
      "https://forge.example/team/actual-repository/pull/23"
    );
    let mut expired = request.clone();
    expired.publish_until = Some(at(10));
    assert!(matches!(
      publisher.publish(&expired).await,
      Err(ApplicationError::PublicationRejected(
        octacity_server_application::FactoryPublicationRejection::ValidationExpired
      ))
    ));
    let observed = publisher.observe(&expired).await.unwrap().unwrap();
    assert_eq!(observed.receipt, publication.receipt);

    use octacity_server_application::FactoryPublicationRejection;
    let mut long_description = request.clone();
    let text = "界".repeat(ReviewMetadata::MAX_SUMMARY_BYTES / '界'.len_utf8() + 1);
    long_description.review_metadata = Some(octacity_server_application::FactoryPublicationReview::verified_fixture(
      "Long description",
      text.clone(),
    ));
    assert!(publisher.observe(&long_description).await.unwrap().is_some());
    let frame = fs::read(directory.join("observed-review.json")).unwrap();
    let wire = octacity_delivery_protocol::decode_request(&frame).unwrap();
    let octacity_delivery_protocol::Command::Observe(intent) = wire.command else {
      panic!("expected a read-only observation");
    };
    assert!(intent.review.summary.len() <= ReviewMetadata::MAX_SUMMARY_BYTES);
    assert!(intent.review.summary.contains("- `fixture.public_test` passed\n"));
    assert!(intent.review.summary.ends_with('界'));

    long_description.review_metadata = Some(
      serde_json::from_value(serde_json::json!({
        "title": "Long description", "summary": text,
      }))
      .unwrap(),
    );
    assert!(matches!(
      publisher.observe(&long_description).await,
      Err(ApplicationError::PublicationRejected(
        FactoryPublicationRejection::InvalidReviewMetadata
      ))
    ));

    for (title, reason) in [
      ("Blocked by provider", FactoryPublicationRejection::ProviderRejected),
      ("   ", FactoryPublicationRejection::InvalidReviewMetadata),
    ] {
      let mut rejected = request.clone();
      rejected.review_metadata = Some(serde_json::from_value(serde_json::json!({"title":title,"summary":""})).unwrap());
      assert!(matches!(
        publisher.observe(&rejected).await,
        Err(ApplicationError::PublicationRejected(actual)) if actual == reason
      ));
    }

    // Granting the Flow action does not also grant its selected provider.
    let mut missing_provider = request.clone();
    missing_provider.permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
      plugins: vec![ImmutableReference::new(
        key("candidate.publisher"),
        key("v1"),
        FactoryDigest::from_bytes([4; 32]),
      )],
      secret_profiles: vec![key("delivery-writer")],
      network_hosts: vec![NetworkHost::new("forge.example").unwrap()],
      ..Default::default()
    })
    .unwrap();
    assert!(matches!(
      publisher.publish(&missing_provider).await,
      Err(ApplicationError::InvalidInput)
    ));
  }
  assert_eq!(facts["remote_head"], "2".repeat(40));
  assert_eq!(material.staged.load(Ordering::SeqCst), 1);
  if distinct_operations {
    let mut second = request.clone();
    second.operation_id = FactoryDigest::from_bytes([8; 32]);
    second.work_id = WorkEnvelopeId::generate();
    second.candidate = CandidateSubject::new(
      second.candidate.exact().clone(),
      octacity_server_domain::ImmutableRevision::new("4".repeat(40)).unwrap(),
      second.candidate.changeset_digest(),
    );
    let published = publisher
      .publish(&second)
      .await
      .expect("a second operation must use its own reference under the same policy");
    assert_ne!(
      serde_json::to_value(&published.facts).unwrap()["branch_reference"],
      facts["branch_reference"]
    );
    let replay = publisher.observe(&request).await.unwrap().unwrap();
    assert_eq!(
      serde_json::to_value(replay.facts).unwrap()["branch_reference"],
      facts["branch_reference"]
    );
    return;
  }
  let stopped = publisher
    .cancel(&request, at(10))
    .await
    .expect("stopping the original identity cannot replay publication")
    .unwrap();
  assert_eq!(stopped.elapsed_millis, 9);
  assert_eq!(material.staged.load(Ordering::SeqCst), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_delivery_stops_the_original_host_before_acknowledging_completion() {
  use sha2::{Digest as _, Sha256};
  use std::{fs, os::unix::fs::PermissionsExt as _};
  let root = tempfile::tempdir().unwrap();
  let directory = root.path().join("provider-plugin");
  fs::create_dir(&directory).unwrap();
  let ack = serde_json::json!({"protocol_version":1,"request_id":"01".repeat(32),"outcome":{"status":"acknowledged","payload":{"delivery_id":"01".repeat(32)}}});
  let cancelled = serde_json::json!({"protocol_version":1,"request_id":"01".repeat(32),"outcome":{"status":"failure","payload":{"class":"cancelled","retry_after_millis":null}}});
  let script = format!(
    "#!/bin/sh\nIFS= read -r frame || exit 91\ncase \"$frame\" in\n*'\"operation\":\"cancel\"'*) printf '%s\\n' '{ack}';;\n*) : > active\nIFS= read -r cancel || exit 92\nprintf '%s\\n' '{cancelled}';;\nesac\n"
  );
  let sha = hex::encode(Sha256::digest(script.as_bytes()));
  fs::write(directory.join("plugin"), &script).unwrap();
  fs::set_permissions(directory.join("plugin"), fs::Permissions::from_mode(0o700)).unwrap();
  fs::write(directory.join("adapter.toml"),format!("manifest_version = 1\nadapter_id = \"provider-plugin\"\nexecutable = \"plugin\"\nexecutable_sha256 = {sha:?}\n[protocol]\nmin = 1\nmax = 1\n[capabilities]\nobserve = true\npublish = true\ncancel = true\nidempotency = \"observe_before_retry\"\ncredential_class = \"delivery_write\"\nconfiguration_digest = {:?}\n","05".repeat(32))).unwrap();
  let plugin = ImmutableReference::new(key("provider-plugin"), key("v1"), sha.parse().unwrap());
  let (policy, mut request) = fixture(plugin.clone());
  request.permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![plugin],
    secret_profiles: vec![key("delivery-writer")],
    network_hosts: vec![NetworkHost::new("forge.example").unwrap()],
    ..Default::default()
  })
  .unwrap();
  let publisher = Arc::new(
    HostedFactoryCandidatePublisher::new(
      Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
      vec![policy],
      Arc::new(Material::default()),
      Arc::new(Clock::default()),
      Duration::from_secs(1),
      Duration::from_millis(50),
      CancellationToken::new(),
    )
    .unwrap(),
  );
  let owned = publisher.clone();
  let intent = request.clone();
  let publication = tokio::spawn(async move { owned.publish(&intent).await });
  tokio::time::timeout(Duration::from_secs(1), async {
    while !directory.join("active").exists() {
      tokio::task::yield_now().await;
    }
  })
  .await
  .unwrap();
  assert!(
    publisher.cancel(&request, at(10)).await.unwrap().is_none(),
    "a second process cannot acknowledge a still-active original host"
  );
  assert!(
    tokio::time::timeout(Duration::from_millis(300), publication)
      .await
      .expect("cancellation must stop the original host promptly")
      .unwrap()
      .is_err()
  );
  assert!(publisher.cancel(&request, at(10)).await.unwrap().is_some());
}

#[cfg(unix)]
#[tokio::test]
async fn hosted_v2_keeps_branch_receipt_and_distinguishes_summary_absence_from_confirmation() {
  hosted_review_publication(2).await;
}

#[cfg(unix)]
#[tokio::test]
async fn hosted_v3_observes_branch_and_managed_summary_independently() {
  hosted_review_publication(3).await;
}

#[cfg(unix)]
async fn hosted_review_publication(version: u16) {
  use super::DeliveryEffect;
  use octacity_server_adapter_host::{HostError, ProcessDispatchGate, ProcessFrameDispatch};
  use octacity_server_application::{
    FactoryPublicationReview, FactoryReviewBranchUpdate, FactoryReviewSummaryObservation,
  };
  use sha2::{Digest as _, Sha256};
  use std::{fs, os::unix::fs::PermissionsExt as _};

  let root = tempfile::tempdir().unwrap();
  let dir = root.path().join("provider-plugin");
  fs::create_dir(&dir).unwrap();
  let original_id = FactoryDigest::from_bytes([7; 32]);
  let branch = format!("refs/heads/review/accepted-candidate-{original_id}");
  let plugin_ref = |digest| ImmutableReference::new(key("provider-plugin"), key("v1"), digest);
  let (_, mut request) = fixture(plugin_ref(original_id));
  let configuration = FactoryDigest::from_bytes([5; 32]);
  let update = FactoryReviewBranchUpdate {
    update_id: FactoryDigest::from_bytes([8; 32]),
    publication: original_id,
    repository: "417".parse().unwrap(),
    review: FactorySafeText::new("23").unwrap(),
    branch: FactorySafeText::new(&branch).unwrap(),
    head: request.candidate.exact().base_revision().clone(),
    decision: FactoryDigest::from_bytes([9; 32]),
    verification: FactoryDigest::from_bytes([10; 32]),
  };
  let receipt = serde_json::json!({
    "delivery_id": update.update_id, "publication_id": update.publication,
    "repository_id": request.candidate.exact().repository_id(), "native_repository_id": "417",
    "review_identity": "23", "target": {"base_reference":"refs/heads/main", "candidate_reference":branch},
    "previous_head": update.head, "remote_head": request.candidate.candidate_revision(),
    "decision_digest": update.decision, "verification_digest": update.verification,
    "manifest_digest": request.manifest.content_digest(), "configuration_digest": configuration,
  });
  let response = |status, payload| {
    serde_json::json!({
      "protocol_version":version, "request_id":request.operation_id, "outcome":{"status":status,"payload":payload}
    })
  };
  let pushed = response("review_branch_updated", receipt.clone());
  let observed = |confirmed, summary_status| {
    response(
      "review_branch_observed",
      serde_json::json!({
        "receipt":receipt,"state":"open","summary_confirmed":confirmed,"summary_status":summary_status
      }),
    )
  };
  let missing = observed(false, "missing");
  let branch_only = response(
    "review_branch_observed",
    serde_json::json!({
      "receipt":receipt,"state":"open","summary_confirmed":false
    }),
  );
  let summary_operation = if version == 3 {
    "observe_review_branch_summary"
  } else {
    "observe_review_branch_update"
  };
  let done = observed(true, "confirmed");
  let throttled = response(
    "failure",
    serde_json::json!({"class":"transient","retry_after_millis":19}),
  );
  let script = format!(
    r#"#!/bin/sh
IFS= read -r frame || exit 91
if [ -f throttled ]; then printf '%s\n' '{throttled}'; exit 0; fi
case "$frame" in
  *'"operation":"update_review_branch"'*) touch write-received; reply='{pushed}' ;;
  *'"operation":"observe_review_branch"'*) reply='{branch_only}' ;;
  *'"operation":"{summary_operation}"'*'fixture.public_test'*) touch observed; reply='{missing}' ;;
  *'"operation":"reconcile_review_branch_summary"'*'fixture.public_test'*) reply='{done}' ;;
  *) exit 92 ;;
esac
printf '%s\n' "$reply"
"#
  );
  let sha = hex::encode(Sha256::digest(script.as_bytes()));
  fs::write(dir.join("plugin"), script).unwrap();
  fs::set_permissions(dir.join("plugin"), fs::Permissions::from_mode(0o700)).unwrap();
  fs::write(dir.join("adapter.toml"), format!(
    "manifest_version=1\nadapter_id=\"provider-plugin\"\nexecutable=\"plugin\"\nexecutable_sha256={sha:?}\n[protocol]\nmin=1\nmax={version}\n[capabilities]\nobserve=true\npublish=true\ncancel=true\nidempotency=\"observe_before_retry\"\ncredential_class=\"delivery_write\"\nconfiguration_digest={:?}\n", configuration.to_string()
  )).unwrap();
  let plugin = plugin_ref(sha.parse().unwrap());
  let (policy, _) = fixture_for(
    plugin.clone(),
    request.candidate.exact().project_id(),
    request.candidate.exact().repository_id(),
    "refs/heads/main",
    configuration,
  );
  request.target = policy.reference().clone();
  request.permissions = policy.required_permissions(None).unwrap();
  request.rework = Some(update);
  let material = Arc::new(Material::default());
  let clock = Arc::new(Clock::default());
  let publisher = HostedFactoryCandidatePublisher::new(
    Arc::new(DeliveryAdapterRegistry::discover(root.path()).unwrap()),
    vec![policy],
    material.clone(),
    clock.clone(),
    Duration::from_secs(3),
    Duration::from_millis(50),
    CancellationToken::new(),
  )
  .unwrap();

  request.budget = BudgetLimit::new(1, 10_000, 1, 1, 1_048_576).unwrap();
  request.deadline = at(10_000);
  request.authority_expires_at = request.deadline;
  request.publish_until = Some(at(5000));
  request.review_metadata = Some(FactoryPublicationReview::verified_fixture(
    "Verified changes",
    "Addressed feedback".into(),
  ));
  let staged_before_unguarded_call = material.staged.load(Ordering::SeqCst);
  assert!(
    matches!(publisher.publish(&request).await, Err(ApplicationError::InvalidInput)),
    "publishing a rework without Run authority must fail before staging"
  );
  assert_eq!(material.staged.load(Ordering::SeqCst), staged_before_unguarded_call);
  struct TestDispatch(bool);
  impl ProcessDispatchGate for TestDispatch {
    fn dispatch<'a>(&'a self, write: ProcessFrameDispatch<'a>) -> ProcessFrameDispatch<'a> {
      if self.0 {
        write
      } else {
        Box::pin(async {
          Err(HostError::DispatchAuthorization(Box::new(ApplicationError::Store(
            octacity_server_store::StoreError::Conflict {
              entity: octacity_server_domain::EntityKind::FactoryRun,
            },
          ))))
        })
      }
    }
  }
  assert!(matches!(
    publisher
      .execute(&request, DeliveryEffect::Publish, Some(&TestDispatch(false)))
      .await,
    Err(ApplicationError::Store(
      octacity_server_store::StoreError::Conflict { .. }
    ))
  ));
  assert!(
    !dir.join("write-received").exists(),
    "a refused handoff must send no command"
  );
  let allowed = TestDispatch(true);
  let publish = || publisher.execute(&request, DeliveryEffect::Publish, Some(&allowed));
  if version == 3 {
    fs::write(dir.join("throttled"), []).unwrap();
    assert!(matches!(
      publish().await,
      Err(ApplicationError::PublicationDeferred(retry_at)) if retry_at == at(29)
    ));
    assert!(matches!(
      publisher.observe(&request).await,
      Err(ApplicationError::PublicationDeferred(retry_at)) if retry_at == at(29)
    ));
    fs::remove_file(dir.join("throttled")).unwrap();
  }
  let staged_before_push = material.staged.load(Ordering::SeqCst);
  let pushed = publish().await.unwrap().unwrap();
  assert!(dir.join("write-received").exists());
  assert!(
    !dir.join("observed").exists(),
    "a push acknowledgment must not wait for the comment lookup"
  );
  if version == 3 {
    let branch = publisher.observe(&request).await.unwrap().unwrap();
    assert_eq!(branch.receipt, pushed.receipt);
    assert!(
      !dir.join("observed").exists(),
      "branch recovery must skip the comment listing"
    );
  }
  let observed = publisher.observe_summary(&request).await.unwrap().unwrap();
  assert_eq!(observed.receipt, pushed.receipt);
  assert_eq!(
    observed.facts,
    pushed
      .facts
      .clone()
      .with_summary_observation(FactoryReviewSummaryObservation::Missing)
  );
  let summarized = publisher.reconcile_summary(&request).await.unwrap();
  assert_eq!(summarized.receipt, pushed.receipt);
  assert_eq!(
    summarized.facts,
    pushed
      .facts
      .with_summary_observation(FactoryReviewSummaryObservation::Confirmed)
  );
  assert_eq!(material.staged.load(Ordering::SeqCst), staged_before_push + 1);

  clock.0.store(5000, Ordering::SeqCst);
  assert!(matches!(
    publisher.reconcile_summary(&request).await,
    Err(ApplicationError::PublicationRejected(_))
  ));
  assert!(publisher.observe(&request).await.unwrap().is_some());

  // Preparation can spend the whole invocation budget while the recovery window is still open.
  request.authority_expires_at = at(21_000);
  let spent = request.started_at.unix_millis() + request.budget.max_elapsed_millis() as i64;
  for (deadline, boundary) in [(20_000, spent), (spent - 1, spent - 1)] {
    request.deadline = at(deadline);
    clock.0.store(boundary, Ordering::SeqCst);
    assert!(matches!(
      publisher.observe_summary(&request).await,
      Err(ApplicationError::Store(octacity_server_store::StoreError::Unavailable))
    ));
    // The host can also cross the active boundary before accepting the response.
    let before = request.started_at.unix_millis() + 1;
    clock.1.lock().unwrap().extend([before, before, boundary + 1]);
    assert!(matches!(
      publisher.observe_summary(&request).await,
      Err(ApplicationError::Store(octacity_server_store::StoreError::Unavailable))
    ));
  }
}
