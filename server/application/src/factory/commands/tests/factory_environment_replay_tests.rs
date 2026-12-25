use super::*;
use octacity_server_domain::NetworkHost;
use std::{
  sync::atomic::{AtomicBool, AtomicUsize, Ordering},
  time::Duration,
};

struct EnvironmentStore {
  bindings: ProjectEnvironmentBindings,
  publication: Mutex<Option<PublishFactoryExecutionInputs>>,
  lose_reply: AtomicBool,
  delay_reply: AtomicBool,
  reservations: AtomicUsize,
  write_authorizations: AtomicUsize,
  delay_reservation: AtomicBool,
}

impl EnvironmentStore {
  fn published_input(
    &self,
    operation: FactoryDigest,
    select: impl Fn(&octacity_protocol::ProtectedInputV3) -> bool,
  ) -> Option<PublishedExecutionInput> {
    let publication = self.publication.lock().unwrap();
    let publication = publication
      .as_ref()
      .filter(|row| row.intent.operation_id() == Ok(operation))?;
    let entry = publication.inputs.iter().find(|entry| select(&entry.input))?;
    Some(PublishedExecutionInput {
      artifact_id: entry.input.artifact_id.parse().unwrap(),
      upload_id: entry.upload_id,
      size_bytes: entry.input.size_bytes,
      digest: ArtifactContentDigest::from_lower_hex(&entry.input.sha256).unwrap(),
      media_type: ArtifactMediaType::new(&entry.input.media_type).unwrap(),
      expires_at: Some(publication.intent.node().deadline()),
    })
  }
}

#[async_trait]
impl ConfigurationStore for EnvironmentStore {
  async fn project_environment_bindings(
    &self,
    _: ProjectId,
    _: ProjectPolicyVersion,
  ) -> Result<ProjectEnvironmentBindings, StoreError> {
    Ok(self.bindings.clone())
  }
  async fn create_repository(
    &self,
    _: ManagementMutation<CreateRepository>,
  ) -> Result<RepositoryMutationOutcome, StoreError> {
    unreachable!()
  }
  async fn publish_repository_version(
    &self,
    _: ManagementMutation<PublishRepositoryVersion>,
  ) -> Result<RepositoryMutationOutcome, StoreError> {
    unreachable!()
  }
  async fn repository_version(&self, _: RepositoryId, _: RepositoryVersion) -> Result<PublishedRepository, StoreError> {
    unreachable!()
  }
  async fn create_build_configuration(
    &self,
    _: ManagementMutation<CreateBuildConfiguration>,
  ) -> Result<BuildConfigurationMutationOutcome, StoreError> {
    unreachable!()
  }
  async fn publish_build_configuration_version(
    &self,
    _: ManagementMutation<PublishBuildConfigurationVersion>,
  ) -> Result<BuildConfigurationMutationOutcome, StoreError> {
    unreachable!()
  }
  async fn build_configuration_version(
    &self,
    _: BuildConfigurationId,
    _: BuildConfigurationVersion,
  ) -> Result<PublishedBuildConfiguration, StoreError> {
    unreachable!()
  }
}

#[async_trait]
impl FactoryExecutionInputStore for EnvironmentStore {
  async fn published_factory_environment_input(
    &self,
    operation: FactoryDigest,
  ) -> Result<Option<PublishedExecutionInput>, StoreError> {
    Ok(self.published_input(operation, |input| {
      input.media_type == FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE
    }))
  }
  async fn published_factory_dependency(
    &self,
    operation: FactoryDigest,
    artifact: ArtifactId,
  ) -> Result<Option<PublishedExecutionInput>, StoreError> {
    Ok(self.published_input(operation, |input| input.artifact_id == artifact.to_string()))
  }
  async fn reserve_factory_execution_inputs(
    &self,
    request: PublishFactoryExecutionInputs,
  ) -> Result<FactoryExecutionInputDisposition, StoreError> {
    self.reservations.fetch_add(1, Ordering::SeqCst);
    if self.delay_reservation.load(Ordering::SeqCst) {
      std::thread::sleep(Duration::from_millis(25));
    }
    request.validate()?;
    if let Some(retained) = self.publication.lock().unwrap().as_ref() {
      assert_eq!(
        request.inputs.iter().map(|entry| &entry.input).collect::<Vec<_>>(),
        retained.inputs.iter().map(|entry| &entry.input).collect::<Vec<_>>()
      );
      return Ok(FactoryExecutionInputDisposition::Published);
    }
    Ok(FactoryExecutionInputDisposition::Pending)
  }
  async fn publish_factory_execution_inputs(&self, request: PublishFactoryExecutionInputs) -> Result<(), StoreError> {
    request.validate()?;
    assert!(self.publication.lock().unwrap().replace(request).is_none());
    if self.delay_reply.swap(false, Ordering::SeqCst) {
      std::future::pending::<()>().await;
    }
    if self.lose_reply.swap(false, Ordering::SeqCst) {
      return Err(StoreError::Unavailable);
    }
    Ok(())
  }
  async fn authorize_factory_execution_input_write(
    &self,
    _: &PublishFactoryExecutionInputs,
    _: ArtifactId,
  ) -> Result<FactoryExecutionInputDisposition, StoreError> {
    self.write_authorizations.fetch_add(1, Ordering::SeqCst);
    Ok(FactoryExecutionInputDisposition::Pending)
  }
}

#[derive(Default)]
struct PackageSource {
  git_calls: AtomicUsize,
  downloads: AtomicUsize,
  offline: AtomicBool,
  revoked: AtomicBool,
  count: Option<usize>,
  memory_limit: Option<u64>,
  disk_limit: Option<u64>,
  elapsed_limit: Option<u64>,
  manifest_bytes: Option<usize>,
  stall_git: bool,
  git_error: Option<RevisionResolutionError>,
  git_byte_limit: AtomicUsize,
}

#[async_trait]
impl RevisionResolver for PackageSource {
  async fn resolve(&self, _: RevisionResolutionRequest) -> Result<ImmutableRevision, RevisionResolutionError> {
    unreachable!()
  }
  async fn read_files(
    &self,
    _: &PublishedRepository,
    _: &ImmutableRevision,
    paths: &[FactoryRepositoryPath],
    max_bytes: u32,
  ) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, RevisionResolutionError> {
    self.git_calls.fetch_add(1, Ordering::SeqCst);
    self.git_byte_limit.store(max_bytes as usize, Ordering::SeqCst);
    if self.stall_git {
      std::future::pending::<()>().await;
    }
    if let Some(error) = self.git_error {
      return Err(error);
    }
    assert_eq!(paths[0].as_str(), "packages.lock.json");
    let files = (0..self.count.unwrap_or(1))
      .map(|index| {
        let name = if index == 0 {
          "library".to_owned()
        } else {
          format!("library-{index}")
        };
        serde_json::json!({
          "name":name, "url":"https://packages.example/library", "size_bytes":7,
          "sha256": FactoryDigest::content_sha256(b"library"),
        })
      })
      .collect::<Vec<_>>();
    let manifest = serde_json::json!({"version":1,"files":files});
    let mut bytes = serde_json::to_vec(&manifest).unwrap();
    if let Some(size) = self.manifest_bytes {
      assert!(size >= bytes.len());
      bytes.resize(size, b' ');
    }
    Ok(BTreeMap::from([(paths[0].clone(), bytes)]))
  }

  async fn read_candidate_files(
    &self,
    _: &PublishedRepository,
    _: crate::CandidateFileSource<'_>,
    _: &[FactoryRepositoryPath],
    _: u32,
  ) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, RevisionResolutionError> {
    self.git_calls.fetch_add(1, Ordering::SeqCst);
    Err(self.git_error.expect("the candidate read is configured to fail"))
  }
}

#[async_trait]
impl FactoryDependencyFetcher for PackageSource {
  fn allows(&self, host: &NetworkHost) -> bool {
    host.as_str() == "packages.example" && !self.revoked.load(Ordering::SeqCst)
  }
  async fn fetch(&self, _: &url::Url, _: usize, _: Duration) -> Result<Vec<u8>, DependencyFetchError> {
    self.downloads.fetch_add(1, Ordering::SeqCst);
    if self.offline.load(Ordering::SeqCst) {
      return Err(DependencyFetchError::Unavailable);
    }
    Ok(b"library".to_vec())
  }
}

fn environment(
  profile: &FactoryCommandBuildProfile,
  intent: &FlowBuildIntent,
  flow: AdmittedFlow,
  commands: &[String],
  download: bool,
  source: &PackageSource,
) -> (BuildExecutionContext, ProjectEnvironmentBindings, AdmittedFlow) {
  use octacity_server_pipeline::{CapabilityCatalog, PipelineNode, PublishablePipelineDag};
  let mut context = super::super::factory_command_materializer_tests::managed_context(
    &profile.build_configuration,
    &profile.pipeline_node,
    &profile.plugin,
    intent,
  );
  let node = &context.pipeline.dag.nodes()[0];
  let execution = serde_json::json!({"commands":commands});
  context.pipeline.dag = PublishablePipelineDag::new(
    vec![
      PipelineNode::new(
        node.id().clone(),
        node.name().clone(),
        node.dependency_policy(),
        vec![],
        execution.clone(),
      )
      .unwrap(),
    ],
    vec![],
    &CapabilityCatalog::new([]),
  )
  .unwrap()
  .into_dag();
  let runtime = &context.configuration.definition.runtime;
  let mut contract = serde_json::json!({
    "version":"v1", "execution":execution, "base_image":runtime.immutable_image,
    "platform":{"os":runtime.operating_system,"architecture":runtime.architecture},
    "dependency_inputs":[], "allowed_sources":[],
    "limits":{"cpu_millis":1000,"memory_bytes":source.memory_limit.unwrap_or(1048576),"disk_bytes":source.disk_limit.unwrap_or(1048576),"elapsed_millis":source.elapsed_limit.unwrap_or(1000)},
  });
  if download {
    contract["adapter"] = serde_json::to_value(https_dependency_adapter()).unwrap();
    contract["dependency_inputs"] = serde_json::json!([{"path":"packages.lock.json","source":"packages.example"}]);
    contract["allowed_sources"] = serde_json::json!(["packages.example"]);
  }
  let bindings = serde_json::from_value(serde_json::json!({"checks":contract})).unwrap();
  let selection: BuildEnvironmentSelection = serde_json::from_value(serde_json::json!({
    "project_policy_version":1,"nodes":{(profile.pipeline_node.as_str()):"checks"},
  }))
  .unwrap();
  let matches = |pin: &octacity_server_factory::FlowExecutionBinding| {
    pin.definition == intent.input().definition() && &pin.node == intent.input().node()
  };
  let mut pins = flow.execution_bindings().to_vec();
  let environment = Some(selection.pin(&bindings).unwrap());
  if let Some(pin) = pins.iter_mut().find(|pin| matches(pin)) {
    pin.environment = environment;
  } else {
    let mut pin = flow.execution_slots().into_iter().find(matches).unwrap();
    pin.environment = environment;
    pins.push(pin);
  }
  context.configuration.definition.environment = Some(selection);
  (context, bindings, flow.with_execution_bindings(pins).unwrap())
}

use super::super::factory_command_materializer_tests::Context;

fn short_job(profile: &mut FactoryCommandBuildProfile) {
  let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
  grants["resources"]["elapsed_millis"] = serde_json::json!(1000);
  profile.project_permissions = serde_json::from_value(grants).unwrap();
  profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
}

struct EnvironmentHarness {
  context: BuildExecutionContext,
  inputs: Arc<EnvironmentStore>,
  source: Arc<PackageSource>,
  admitted: AdmittedFlow,
}

struct ReplayBytes {
  bytes: Arc<Bytes>,
  failure: Option<ArtifactStoreError>,
  write_failure: Option<ArtifactStoreError>,
}

#[async_trait]
impl ArtifactByteReader for ReplayBytes {
  async fn read_published(&self, object: &ArtifactObject, maximum: u64) -> Result<Vec<u8>, ArtifactStoreError> {
    if let Some(error) = self
      .failure
      .filter(|_| object.content_type() == "application/octet-stream")
    {
      return Err(error);
    }
    self.bytes.read_published(object, maximum).await
  }
}
#[async_trait]
impl ArtifactBytePublisher for ReplayBytes {
  async fn publish_verified(&self, object: &ArtifactObject, bytes: Vec<u8>) -> Result<(), ArtifactStoreError> {
    if let Some(error) = self
      .write_failure
      .filter(|_| object.content_type() == "application/octet-stream")
    {
      return Err(error);
    }
    self.bytes.publish_verified(object, bytes).await
  }
}
impl EnvironmentHarness {
  async fn new(fixture: &Fixture, commands: &[String], download: bool, source: PackageSource) -> Self {
    let flow = fixture
      .runs
      .factory_run_snapshot(fixture.intent.input().factory_run_id())
      .await
      .unwrap()
      .admitted_flow;
    Self::for_build(&fixture.profile, &fixture.intent, flow, commands, download, source)
  }

  fn for_build(
    profile: &FactoryCommandBuildProfile,
    intent: &FlowBuildIntent,
    flow: AdmittedFlow,
    commands: &[String],
    download: bool,
    source: PackageSource,
  ) -> Self {
    let (context, bindings, admitted) = environment(profile, intent, flow, commands, download, &source);
    Self {
      context,
      admitted,
      source: Arc::new(source),
      inputs: Arc::new(EnvironmentStore {
        bindings,
        publication: Mutex::new(None),
        lose_reply: AtomicBool::new(false),
        delay_reply: AtomicBool::new(false),
        reservations: AtomicUsize::new(0),
        write_authorizations: AtomicUsize::new(0),
        delay_reservation: AtomicBool::new(false),
      }),
    }
  }

  async fn materialize(&self, fixture: &Fixture) -> Result<AcceptFactoryBuild, OrdinaryBuildApplicationError> {
    self.materialize_with_read_failure(fixture, None).await
  }

  async fn materialize_with_read_failure(
    &self,
    fixture: &Fixture,
    failure: Option<ArtifactStoreError>,
  ) -> Result<AcceptFactoryBuild, OrdinaryBuildApplicationError> {
    self.materialize_with_storage_failure(fixture, failure, None).await
  }

  async fn materialize_with_storage_failure(
    &self,
    fixture: &Fixture,
    failure: Option<ArtifactStoreError>,
    write_failure: Option<ArtifactStoreError>,
  ) -> Result<AcceptFactoryBuild, OrdinaryBuildApplicationError> {
    let clock = Arc::new(ReadClock(7));
    let bytes = Arc::new(ReplayBytes {
      bytes: fixture.bytes.clone(),
      failure,
      write_failure,
    });
    let artifacts = Arc::new(FactoryArtifactReader::new(
      fixture.artifacts.clone(),
      Arc::new(fixture.query.clone()),
      bytes.clone(),
    ));
    let preparer = FactoryEnvironmentInputPreparer::new(self.inputs.clone(), self.source.clone(), artifacts, |_| {
      Box::pin(std::future::ready(()))
    })
    .with_dependency_fetcher(Some(self.source.clone()));
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(self.context.clone())),
      Arc::new(FactoryExecutionInputPublisher::new(
        self.inputs.clone(),
        bytes,
        clock.clone(),
      )),
      vec![fixture.profile.clone()],
      clock,
    )
    .unwrap()
    .with_environment_inputs(Arc::new(preparer));
    let ownership = FactoryClaimOwnership::new(fixture.intent.node().owner().clone(), fixture.intent.node().claim());
    compiler
      .materialize(&fixture.intent, &self.admitted, ownership, at(7))
      .await
  }
}

#[test]
fn environment_replay_reports_the_storage_failure_while_staging_packages() {
  use octacity_artifact_store::{ArtifactIntegrityError, ArtifactStoreOperation};
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let harness =
      EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, PackageSource::default()).await;
    for (error, expected) in [
      (
        ArtifactStoreError::Integrity {
          reason: ArtifactIntegrityError::BodyMismatch,
        },
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyIntegrityMismatch),
      ),
      (
        ArtifactStoreError::TimedOut {
          operation: ArtifactStoreOperation::PublishVerified,
        },
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyPreparationTimeout),
      ),
      (
        ArtifactStoreError::Backend {
          operation: ArtifactStoreOperation::PublishVerified,
        },
        OrdinaryBuildApplicationError::Unavailable,
      ),
    ] {
      assert_eq!(
        harness
          .materialize_with_storage_failure(&fixture, None, Some(error))
          .await
          .unwrap_err(),
        expected
      );
      assert!(harness.inputs.publication.lock().unwrap().is_none());
    }
  });
}

#[test]
fn environment_replay_reserves_the_complete_manifest_once_for_multiple_packages() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let source = PackageSource {
      count: Some(3),
      ..Default::default()
    };
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
    harness.materialize(&fixture).await.unwrap().validate_fresh().unwrap();
    assert_eq!(harness.inputs.reservations.load(Ordering::SeqCst), 1);
    assert_eq!(
      harness.inputs.write_authorizations.load(Ordering::SeqCst),
      harness
        .inputs
        .publication
        .lock()
        .unwrap()
        .as_ref()
        .unwrap()
        .inputs
        .len()
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 3);
  });
}

#[test]
fn environment_replay_reports_why_it_cannot_read_the_candidate() {
  use crate::factory::execution::factory_environment_inputs::{FactoryEnvironmentInvocation, prepare_environment};
  use octacity_artifact_store::{ArtifactIntegrityError, ArtifactStoreOperation};
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (profile, candidate) = retained_command_candidate_fixture(short_job).await;
    let harness = EnvironmentHarness::for_build(
      &profile,
      &candidate.intent,
      candidate.admitted.clone(),
      &profile.program.tasks,
      true,
      PackageSource {
        git_error: Some(RevisionResolutionError::CandidateBundleInvalid),
        ..Default::default()
      },
    );
    let preparer = FactoryEnvironmentInputPreparer::new(
      harness.inputs.clone(),
      harness.source.clone(),
      candidate.reader.clone(),
      |_| Box::pin(std::future::ready(())),
    )
    .with_dependency_fetcher(Some(harness.source.clone()));
    let ownership =
      FactoryClaimOwnership::new(candidate.intent.node().owner().clone(), candidate.intent.node().claim());
    let clock = ReadClock(candidate.intent.node().started_at().unix_millis());
    for (error, expected) in [
      (
        Some(ArtifactStoreError::NotFound),
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyDownloadUnavailable),
      ),
      (
        Some(ArtifactStoreError::Integrity {
          reason: ArtifactIntegrityError::BodyMismatch,
        }),
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyIntegrityMismatch),
      ),
      (
        Some(ArtifactStoreError::Backend {
          operation: ArtifactStoreOperation::ReadPublished,
        }),
        OrdinaryBuildApplicationError::Unavailable,
      ),
      (
        None,
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyCandidateInvalid),
      ),
    ] {
      *candidate.bytes.failure.lock().unwrap() = error.map(|error| (candidate.bundle_id, error));
      let prepared = prepare_environment(
        Some(&preparer),
        &harness.context,
        &candidate.intent,
        &harness.admitted,
        FactoryEnvironmentInvocation {
          task_digest: profile.task_digest(),
          tasks: &profile.program.tasks.iter().map(String::as_str).collect::<Vec<_>>(),
          candidate: Some(&candidate.context),
          documents: &[],
          additional_inputs: &[],
          work_inputs: &[],
        },
        &ownership,
        &clock,
      )
      .await;
      assert_eq!(prepared.err(), Some(expected));
    }
    assert_eq!(
      candidate
        .bytes
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|id| **id == candidate.bundle_id)
        .count(),
      4
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 1);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn the_storage_budget_includes_the_encoded_lockfile_receipt_before_download() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let source = PackageSource {
      disk_limit: Some(1024),
      manifest_bytes: Some(900),
      ..Default::default()
    };
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyResourceLimit)
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn a_publication_timeout_after_commit_allows_the_same_build_to_resume_offline() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let harness =
      EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, PackageSource::default()).await;
    harness.inputs.delay_reply.store(true, Ordering::SeqCst);
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::Unavailable
    );
    assert!(harness.inputs.publication.lock().unwrap().is_some());
    harness.source.offline.store(true, Ordering::SeqCst);
    harness.materialize(&fixture).await.unwrap().validate_fresh().unwrap();
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 1);
  });
}

#[test]
fn replay_reports_the_storage_failure_for_a_published_package() {
  use octacity_artifact_store::{ArtifactIntegrityError, ArtifactStoreOperation};
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let harness =
      EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, PackageSource::default()).await;
    harness.materialize(&fixture).await.unwrap();
    harness.source.offline.store(true, Ordering::SeqCst);
    for (error, expected) in [
      (
        ArtifactStoreError::NotFound,
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyDownloadUnavailable),
      ),
      (
        ArtifactStoreError::Integrity {
          reason: ArtifactIntegrityError::BodyMismatch,
        },
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyIntegrityMismatch),
      ),
      (
        ArtifactStoreError::Backend {
          operation: ArtifactStoreOperation::ReadPublished,
        },
        OrdinaryBuildApplicationError::Unavailable,
      ),
    ] {
      assert_eq!(
        harness
          .materialize_with_read_failure(&fixture, Some(error))
          .await
          .unwrap_err(),
        expected
      );
    }
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 1);
  });
}

#[test]
fn a_build_recovers_published_dependencies_when_the_registry_is_offline() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let harness =
      EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, PackageSource::default()).await;
    harness.inputs.lose_reply.store(true, Ordering::SeqCst);
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::Unavailable
    );
    assert!(
      harness.inputs.publication.lock().unwrap().is_some(),
      "only the acknowledgement was lost"
    );
    harness.source.offline.store(true, Ordering::SeqCst);
    harness.source.revoked.store(true, Ordering::SeqCst);
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencySourceDenied)
    );
    harness.source.revoked.store(false, Ordering::SeqCst);
    let accepted = harness.materialize(&fixture).await.unwrap();
    accepted.validate_fresh().unwrap();
    let protected = &accepted.jobs[0].job_spec_template.protected_inputs().unwrap().inputs;
    assert!(
      protected
        .iter()
        .any(|entry| entry.destination.ends_with("/pkg-library.bin")
          && entry.sha256 == FactoryDigest::content_sha256(b"library").to_string())
    );
    assert!(
      protected
        .iter()
        .all(|entry| entry.media_type != FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE)
    );
    let node = &accepted.jobs[0].pipeline_node_id;
    let manifest = accepted.jobs[0].job_spec_template.protected_inputs().unwrap();
    let compiler = crate::factory::execution::factory_environment_inputs::without_prepared_dependencies(
      manifest.clone(),
      &fixture.intent,
      &harness.admitted,
      node,
      &accepted.build.input_snapshot,
    )
    .unwrap();
    assert_eq!(compiler.inputs.len() + 1, manifest.inputs.len());
    let mut invalid = manifest.clone();
    invalid
      .inputs
      .retain(|entry| !entry.destination.ends_with("/pkg-library.bin"));
    assert!(
      crate::factory::execution::factory_environment_inputs::without_prepared_dependencies(
        invalid,
        &fixture.intent,
        &harness.admitted,
        node,
        &accepted.build.input_snapshot,
      )
      .is_err()
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 1);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 1);
  });
}

#[test]
fn preparation_checks_the_frozen_policy_and_pipeline_before_reading_dependencies() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let tasks = &fixture.profile.program.tasks;
    let mut harness = EnvironmentHarness::new(&fixture, tasks, true, PackageSource::default()).await;
    let different_policy = EnvironmentHarness::new(
      &fixture,
      tasks,
      true,
      PackageSource {
        elapsed_limit: Some(900),
        ..Default::default()
      },
    )
    .await;
    let original_policy = std::mem::replace(&mut harness.inputs, different_policy.inputs);
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::Invalid
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 0);
    harness.inputs = original_policy;

    let different_pipeline =
      EnvironmentHarness::new(&fixture, &["different-check".into()], true, PackageSource::default()).await;
    let original_pipeline = std::mem::replace(
      &mut harness.context.pipeline.dag,
      different_pipeline.context.pipeline.dag,
    );
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::Invalid
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 0);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
    harness.context.pipeline.dag = original_pipeline;

    harness.materialize(&fixture).await.unwrap();
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 1);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 1);
  });
}

#[test]
fn an_environment_for_a_different_managed_invocation_fails_before_git_or_download() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let harness = EnvironmentHarness::new(&fixture, &["different-check".into()], true, PackageSource::default()).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyInvocationMismatch)
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 0);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn dependencies_reserve_slots_for_existing_job_inputs_before_downloading() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let source = PackageSource {
      count: Some(octacity_protocol::MAX_PROTECTED_INPUTS - 1),
      ..Default::default()
    };
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyResourceLimit)
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn an_environment_does_not_consume_a_compiler_document_with_the_same_path_prefix() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", |profile| {
      short_job(profile);
      profile.input_destination = format!(
        "/octacity/protected/environment-dependencies/node-{}-inputs/compiler.json",
        profile.pipeline_node
      );
    })
    .await;
    let harness = EnvironmentHarness::new(
      &fixture,
      &fixture.profile.program.tasks,
      false,
      PackageSource::default(),
    )
    .await;
    let accepted = harness.materialize(&fixture).await.unwrap();
    accepted.validate_fresh().unwrap();
    assert!(
      accepted.jobs[0]
        .job_spec_template
        .protected_inputs()
        .unwrap()
        .inputs
        .iter()
        .any(|entry| entry.destination == fixture.profile.input_destination)
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
  });
}

#[test]
fn a_dependency_destination_collision_stops_before_downloading() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", |profile| {
      short_job(profile);
      profile.input_destination = format!(
        "/octacity/protected/environment-dependencies/node-{}-inputs",
        profile.pipeline_node
      );
    })
    .await;
    let harness =
      EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, PackageSource::default()).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyManifestInvalid)
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn the_preparation_byte_budget_includes_the_declared_lockfile() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let source = PackageSource {
      memory_limit: Some(16),
      ..Default::default()
    };
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyResourceLimit)
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert_eq!(harness.source.git_byte_limit.load(Ordering::SeqCst), 16);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn a_git_adapter_timeout_rejects_build_preparation_before_downloading() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let source = PackageSource {
      git_error: Some(RevisionResolutionError::TimedOut),
      ..Default::default()
    };
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyPreparationTimeout)
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 1);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn a_stalled_exact_git_read_uses_the_preparation_deadline() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let source = PackageSource {
      stall_git: true,
      ..Default::default()
    };
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
    assert_eq!(
      harness.materialize(&fixture).await.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyPreparationTimeout)
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 1);
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn prebuilt_environment_receipt_respects_storage_limit() {
  check_prebuilt_receipt_limit(
    PackageSource {
      disk_limit: Some(1),
      ..Default::default()
    },
    false,
    FlowPreparationFailure::DependencyResourceLimit,
  );
}

#[test]
fn prebuilt_environment_receipt_respects_time_limit() {
  check_prebuilt_receipt_limit(
    PackageSource {
      elapsed_limit: Some(5),
      ..Default::default()
    },
    true,
    FlowPreparationFailure::DependencyPreparationTimeout,
  );
}

fn check_prebuilt_receipt_limit(settings: PackageSource, delayed: bool, reason: FlowPreparationFailure) {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, profile) = super::super::factory_command_tests::command_fixture();
    let fixture = prepared_with_profile(profile, "application/json", short_job).await;
    let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, false, settings).await;
    harness.inputs.delay_reservation.store(delayed, Ordering::SeqCst);
    assert_eq!(
      harness.materialize(&fixture).await.err(),
      Some(OrdinaryBuildApplicationError::PreparationRejected(reason))
    );
    assert_eq!(harness.source.git_calls.load(Ordering::SeqCst), 0);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}

#[test]
fn command_materializer_reports_missing_candidate_bundle_metadata() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (profile, candidate) = retained_command_candidate_fixture(short_job).await;
    let harness = EnvironmentHarness::for_build(
      &profile,
      &candidate.intent,
      candidate.admitted.clone(),
      &profile.program.tasks,
      true,
      PackageSource::default(),
    );
    let now = candidate.intent.node().started_at();
    let clock = Arc::new(ReadClock(now.unix_millis()));
    let source = Arc::new(FactoryStoredCandidateContextSource::new(
      candidate.runs,
      candidate.source,
      profile.candidate_capture_tool.clone().unwrap(),
      clock.clone(),
    ));
    let bytes = Arc::new(Bytes::default());
    let owner = FactoryClaimOwnership::new(candidate.intent.node().owner().clone(), candidate.intent.node().claim());
    candidate.artifacts.remove_published_artifact(candidate.bundle_id);
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(harness.context)),
      Arc::new(FactoryExecutionInputPublisher::new(
        harness.inputs.clone(),
        bytes,
        clock.clone(),
      )),
      vec![profile],
      clock,
    )
    .unwrap()
    .with_candidate_context_source(source);
    assert_eq!(
      compiler
        .materialize(&candidate.intent, &harness.admitted, owner, now)
        .await
        .err(),
      Some(OrdinaryBuildApplicationError::PreparationRejected(
        FlowPreparationFailure::DependencyDownloadUnavailable
      )),
    );
    assert!(harness.inputs.publication.lock().unwrap().is_none());
  });
}
