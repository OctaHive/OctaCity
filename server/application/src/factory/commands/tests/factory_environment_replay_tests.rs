use super::*;
use octacity_server_domain::NetworkHost;
use std::{
  future::{Future, poll_fn},
  pin::Pin,
  sync::atomic::{AtomicBool, AtomicUsize, Ordering},
  task::{Context as PollContext, Poll, Waker},
  time::{Duration, Instant},
};

struct EnvironmentStore {
  bindings: ProjectEnvironmentBindings,
  publication: Mutex<Option<PublishFactoryExecutionInputs>>,
  retained_publications: Mutex<Vec<PublishFactoryExecutionInputs>>,
  fetch_leases: Arc<Mutex<BTreeMap<FactoryDigest, uuid::Uuid>>>,
  fetch_lease_window: Option<Duration>,
  delay_cleanup: bool,
  cache_lookups: AtomicUsize,
  unavailable_dependency_operation: Option<FactoryDigest>,
  unavailable_dependency_reads: AtomicUsize,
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
    let retained = self.retained_publications.lock().unwrap();
    let publication = publication
      .iter()
      .chain(retained.iter())
      .find(|row| row.intent.operation_id() == Ok(operation))?;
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
  async fn try_acquire_factory_dependency_fetch(
    &self,
    scope: FactoryDependencyCacheScope,
    owner: uuid::Uuid,
    deadline: Instant,
  ) -> Result<Option<Instant>, StoreError> {
    let deadline = self
      .fetch_lease_window
      .map_or(deadline, |window| deadline.min(Instant::now() + window));
    if Instant::now() >= deadline {
      return Ok(None);
    }
    let mut leases = self.fetch_leases.lock().unwrap();
    if let std::collections::btree_map::Entry::Vacant(entry) = leases.entry(scope.key) {
      entry.insert(owner);
      return Ok(Some(deadline));
    }
    Ok(None)
  }
  async fn release_factory_dependency_fetch(
    &self,
    scope: FactoryDependencyCacheScope,
    owner: uuid::Uuid,
  ) -> Result<(), StoreError> {
    if self.delay_cleanup {
      std::future::pending::<()>().await;
    }
    let mut leases = self.fetch_leases.lock().unwrap();
    if leases.get(&scope.key) == Some(&owner) {
      leases.remove(&scope.key);
    }
    Ok(())
  }
  async fn factory_dependency_cache_candidates(
    &self,
    scope: FactoryDependencyCacheScope,
    page: FactoryDependencyCachePage,
  ) -> Result<Vec<FactoryDependencyCacheCandidate>, StoreError> {
    self.cache_lookups.fetch_add(1, Ordering::SeqCst);
    let retained = self.retained_publications.lock().unwrap();
    let mut candidates = retained
      .iter()
      .enumerate()
      .filter(|(_, row)| {
        row.intent.input().subject().project_id() == scope.project_id && row.dependency_cache_key == Some(scope.key)
      })
      .map(|(index, row)| FactoryDependencyCacheCandidate {
        operation: row.intent.operation_id().unwrap(),
        revision: index as i64 + 1,
      })
      .filter(|candidate| match page {
        FactoryDependencyCachePage::History(before) => before.is_none_or(|revision| candidate.revision < revision),
        FactoryDependencyCachePage::After(revision) => candidate.revision > revision,
      })
      .collect::<Vec<_>>();
    if matches!(page, FactoryDependencyCachePage::History(_)) {
      candidates.reverse();
    }
    candidates.truncate(FACTORY_DEPENDENCY_CACHE_PAGE_SIZE);
    Ok(candidates)
  }
  async fn forget_factory_dependency_cache_candidate(
    &self,
    scope: FactoryDependencyCacheScope,
    operation: FactoryDigest,
  ) -> Result<(), StoreError> {
    if self.delay_cleanup {
      std::future::pending::<()>().await;
    }
    for row in self.retained_publications.lock().unwrap().iter_mut() {
      if row.intent.operation_id() == Ok(operation)
        && row.intent.input().subject().project_id() == scope.project_id
        && row.dependency_cache_key == Some(scope.key)
      {
        row.dependency_cache_key = None;
      }
    }
    Ok(())
  }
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
    if self.unavailable_dependency_operation == Some(operation) {
      self.unavailable_dependency_reads.fetch_add(1, Ordering::SeqCst);
      return Err(StoreError::Unavailable);
    }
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
    let lease = request.dependency_cache_key.zip(request.dependency_fetch_owner);
    let project_id = request.intent.input().subject().project_id();
    assert!(self.publication.lock().unwrap().replace(request).is_none());
    if let Some((key, owner)) = lease {
      self
        .release_factory_dependency_fetch(FactoryDependencyCacheScope { project_id, key }, owner)
        .await?;
    }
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
  architecture: Option<octacity_protocol::PlatformArchitecture>,
  image: Option<String>,
  pause_downloads: AtomicBool,
  maximum_fetch_budget: Option<Duration>,
  interrupted_download: Option<usize>,
  stall_git: bool,
  git_error: Option<RevisionResolutionError>,
  candidate_lock: Option<ImmutableRevision>,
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
    candidate: crate::CandidateFileSource<'_>,
    paths: &[FactoryRepositoryPath],
    _: u32,
  ) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, RevisionResolutionError> {
    self.git_calls.fetch_add(1, Ordering::SeqCst);
    if let Some(error) = self.git_error {
      return Err(error);
    }
    assert_eq!(Some(candidate.revision), self.candidate_lock.as_ref());
    assert!(!candidate.bundle.is_empty());
    assert_eq!(paths[0].as_str(), "packages.lock.json");
    let bytes = serde_json::to_vec(&serde_json::json!({"version":1,"files":[{
      "name":"library", "url":"https://packages.example/candidate", "size_bytes":7,
      "sha256": FactoryDigest::content_sha256(b"changed")
    }]}))
    .unwrap();
    Ok(BTreeMap::from([(paths[0].clone(), bytes)]))
  }
}

#[async_trait]
impl FactoryDependencyFetcher for PackageSource {
  fn allows(&self, host: &NetworkHost) -> bool {
    host.as_str() == "packages.example" && !self.revoked.load(Ordering::SeqCst)
  }
  async fn fetch(&self, url: &url::Url, _: usize, budget: Duration) -> Result<Vec<u8>, DependencyFetchError> {
    if let Some(maximum) = self.maximum_fetch_budget {
      assert!(
        budget <= maximum,
        "the registry must receive only the fetch lease budget, got {budget:?}"
      );
    }
    let download = self.downloads.fetch_add(1, Ordering::SeqCst) + 1;
    poll_fn(|_| {
      if self.pause_downloads.load(Ordering::SeqCst) {
        Poll::Pending
      } else {
        Poll::Ready(())
      }
    })
    .await;
    if self.interrupted_download == Some(download) {
      return Err(DependencyFetchError::Interrupted);
    }
    if self.offline.load(Ordering::SeqCst) {
      return Err(DependencyFetchError::Unavailable);
    }
    Ok(
      if url.path() == "/candidate" {
        b"changed"
      } else {
        b"library"
      }
      .to_vec(),
    )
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
  let runtime = &mut context.configuration.definition.runtime;
  if let Some(architecture) = source.architecture {
    runtime.architecture = architecture;
  }
  if let Some(image) = &source.image {
    runtime.immutable_image = Some(image.clone());
  }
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

impl ReplayBytes {
  fn available(fixture: &Fixture) -> Arc<Self> {
    Arc::new(Self {
      bytes: fixture.bytes.clone(),
      failure: None,
      write_failure: None,
    })
  }
}

type TestPreparer =
  FactoryEnvironmentInputPreparer<EnvironmentStore, InMemoryArtifactRecordStore, Queries, ReplayBytes>;
type TestTimer = fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>>;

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
  async fn publish_compiler_input(&self, object: &ArtifactObject, bytes: Vec<u8>) -> Result<(), ArtifactStoreError> {
    self.publish_verified(object, bytes).await
  }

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
        retained_publications: Mutex::new(Vec::new()),
        fetch_leases: Arc::default(),
        fetch_lease_window: None,
        delay_cleanup: false,
        cache_lookups: AtomicUsize::new(0),
        unavailable_dependency_operation: None,
        unavailable_dependency_reads: AtomicUsize::new(0),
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
    let bytes = Arc::new(ReplayBytes {
      bytes: fixture.bytes.clone(),
      failure,
      write_failure,
    });
    let preparer = self.preparer(fixture, bytes.clone(), |_| Box::pin(std::future::ready(())));
    self.materialize_using(fixture, bytes, Arc::new(preparer)).await
  }

  fn preparer(&self, fixture: &Fixture, bytes: Arc<ReplayBytes>, timer: TestTimer) -> TestPreparer {
    let artifacts = Arc::new(FactoryArtifactReader::new(
      fixture.artifacts.clone(),
      Arc::new(fixture.query.clone()),
      bytes,
    ));
    FactoryEnvironmentInputPreparer::new(self.inputs.clone(), self.source.clone(), artifacts, timer)
      .with_dependency_fetcher(Some(self.source.clone()))
      .with_dependency_cache(self.cache_with_maintenance(FactoryPreparedDependencyCache::default()))
  }

  fn cache_with_maintenance(&self, cache: FactoryPreparedDependencyCache) -> FactoryPreparedDependencyCache {
    use futures_util::FutureExt as _;
    let store = self.inputs.clone();
    cache.with_maintenance(move |work| {
      let _ = work.apply(store.as_ref()).now_or_never();
    })
  }

  async fn materialize_using(
    &self,
    fixture: &Fixture,
    bytes: Arc<ReplayBytes>,
    preparer: Arc<dyn FactoryEnvironmentInputSource>,
  ) -> Result<AcceptFactoryBuild, OrdinaryBuildApplicationError> {
    let clock = Arc::new(ReadClock(7));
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
    .with_environment_inputs(preparer);
    let ownership = FactoryClaimOwnership::new(fixture.intent.node().owner().clone(), fixture.intent.node().claim());
    compiler
      .materialize(&fixture.intent, &self.admitted, ownership, at(7))
      .await
  }
}

async fn at_revision(work: &WorkEnvelope, revision: &str) -> Fixture {
  let (_, _, profile) = super::super::factory_command_tests::command_fixture();
  let exact = work.subject().repository().unwrap();
  let work = WorkEnvelope::new(
    WorkEnvelopeId::generate(),
    work.configuration().clone(),
    work.external_identity().clone(),
    ExactSubject::new(
      exact.project_id(),
      exact.repository_id(),
      ImmutableRevision::new(revision).unwrap(),
    ),
    work.artifacts().clone(),
    WorkClassification::new(work.priority(), work.risk(), work.metadata().clone()),
  )
  .unwrap();
  prepared_scoped_report(
    profile,
    "application/json",
    None,
    count_report,
    short_job,
    FixtureAdmission {
      work: Some(work),
      ..Default::default()
    },
  )
  .await
}

async fn cache_build(work: &WorkEnvelope, revision: char, source: PackageSource) -> (Fixture, EnvironmentHarness) {
  let fixture = at_revision(work, &revision.to_string().repeat(40)).await;
  let harness = EnvironmentHarness::new(&fixture, &fixture.profile.program.tasks, true, source).await;
  (fixture, harness)
}

#[test]
fn replacement_candidate_with_a_changed_lockfile_cannot_reuse_the_baseline_packages() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (profile, candidate) = retained_command_candidate_fixture(short_job).await;
    let work = candidate
      .runs
      .factory_run_snapshot(candidate.intent.input().factory_run_id())
      .await
      .unwrap()
      .work;
    let base = at_revision(
      &work,
      candidate
        .intent
        .input()
        .exact_resource()
        .unwrap()
        .base_revision()
        .as_str(),
    )
    .await;
    let baseline = EnvironmentHarness::new(&base, &base.profile.program.tasks, true, PackageSource::default()).await;
    let revision = candidate
      .context
      .candidate()
      .changeset()
      .subject()
      .candidate_revision()
      .clone();
    let replacement = EnvironmentHarness::for_build(
      &profile,
      &candidate.intent,
      candidate.admitted.clone(),
      &profile.program.tasks,
      true,
      PackageSource {
        candidate_lock: Some(revision.clone()),
        ..Default::default()
      },
    );
    let cache = FactoryPreparedDependencyCache::default();
    let build = baseline
      .materialize_using(
        &base,
        ReplayBytes::available(&base),
        shared_preparer(&baseline, &base, &cache),
      )
      .await
      .unwrap();
    let now = candidate.intent.node().started_at();
    let clock = Arc::new(ReadClock(now.unix_millis()));
    let context = Arc::new(FactoryStoredCandidateContextSource::new(
      candidate.runs,
      candidate.source,
      profile.candidate_capture_tool.clone().unwrap(),
      clock.clone(),
    ));
    let preparer = FactoryEnvironmentInputPreparer::new(
      replacement.inputs.clone(),
      replacement.source.clone(),
      candidate.reader,
      |_| Box::pin(std::future::ready(())),
    )
    .with_dependency_fetcher(Some(replacement.source.clone()))
    .with_dependency_cache(replacement.cache_with_maintenance(cache));
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(replacement.context)),
      Arc::new(FactoryExecutionInputPublisher::new(
        replacement.inputs.clone(),
        Arc::new(Bytes::default()),
        clock.clone(),
      )),
      vec![profile],
      clock,
    )
    .unwrap()
    .with_candidate_context_source(context)
    .with_environment_inputs(Arc::new(preparer));
    let owner = || FactoryClaimOwnership::new(candidate.intent.node().owner().clone(), candidate.intent.node().claim());
    replacement.source.offline.store(true, Ordering::SeqCst);
    assert_eq!(
      compiler
        .materialize(&candidate.intent, &replacement.admitted, owner(), now)
        .await
        .unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyDownloadUnavailable),
    );
    assert!(replacement.inputs.publication.lock().unwrap().is_none());
    replacement.source.offline.store(false, Ordering::SeqCst);
    let accepted = compiler
      .materialize(&candidate.intent, &replacement.admitted, owner(), now)
      .await
      .unwrap();
    let baseline = &build.build.input_snapshot["environment"];
    let updated = &accepted.build.input_snapshot["environment"];
    assert_eq!(baseline["binding"], updated["binding"]);
    assert_ne!(baseline["inputs"], updated["inputs"]);
    assert_eq!(updated["revision"], revision.as_str());
    assert!(
      accepted.jobs[0]
        .job_spec_template
        .protected_inputs()
        .unwrap()
        .inputs
        .iter()
        .any(|entry| {
          entry.destination.ends_with("/pkg-library.bin")
            && entry.sha256 == FactoryDigest::content_sha256(b"changed").to_string()
        })
    );
    accepted.validate_fresh().unwrap();
  });
}

#[test]
fn equivalent_build_revisions_reuse_verified_dependencies_with_separate_provenance() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, baseline) = cache_build(&work, 'a', PackageSource::default()).await;
    let (second, next) = cache_build(&work, 'b', PackageSource::default()).await;
    let cache = FactoryPreparedDependencyCache::default();
    let original = baseline
      .materialize_using(
        &first,
        ReplayBytes::available(&first),
        shared_preparer(&baseline, &first, &cache),
      )
      .await
      .unwrap();
    next.source.offline.store(true, Ordering::SeqCst);
    let reused = next
      .materialize_using(
        &second,
        ReplayBytes::available(&second),
        shared_preparer(&next, &second, &cache),
      )
      .await
      .unwrap();
    for build in [&original, &reused] {
      build.validate_fresh().unwrap();
    }
    let receipt = |build: &AcceptFactoryBuild| build.build.input_snapshot["environment"].clone();
    assert_eq!(receipt(&original)["revision"], "a".repeat(40));
    assert_eq!(receipt(&reused)["revision"], "b".repeat(40));
    assert_eq!(receipt(&original)["dependencies"], receipt(&reused)["dependencies"]);
    assert_ne!(
      original.intent.operation_id().unwrap(),
      reused.intent.operation_id().unwrap()
    );
    assert_eq!(baseline.source.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(next.source.downloads.load(Ordering::SeqCst), 0);
  });
}

#[test]
fn dependency_cache_recovers_a_published_set_after_server_restart() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, original) = cache_build(&work, 'a', PackageSource::default()).await;
    original.materialize(&first).await.unwrap();

    let (second, restarted) = cache_build(&work, 'b', PackageSource::default()).await;
    restarted
      .inputs
      .retained_publications
      .lock()
      .unwrap()
      .extend(original.inputs.publication.lock().unwrap().clone());
    restarted.source.offline.store(true, Ordering::SeqCst);
    let preparer = restarted.preparer(&second, ReplayBytes::available(&first), |_| {
      Box::pin(std::future::ready(()))
    });
    let build = restarted
      .materialize_using(&second, ReplayBytes::available(&second), Arc::new(preparer))
      .await
      .unwrap();
    build.validate_fresh().unwrap();
    assert_eq!(build.build.input_snapshot["environment"]["revision"], "b".repeat(40));
    assert_eq!(restarted.source.downloads.load(Ordering::SeqCst), 0);
    assert!(
      restarted
        .inputs
        .published_factory_environment_input(first.intent.operation_id().unwrap())
        .await
        .unwrap()
        .is_some()
    );
  });
}

#[test]
fn dependency_recovery_reaches_the_next_page_when_the_registry_is_offline() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, original) = cache_build(&work, 'a', PackageSource::default()).await;
    original.materialize(&first).await.unwrap();
    let good = original.inputs.publication.lock().unwrap().clone().unwrap();
    let mut donors = vec![good.clone()];
    for revision in ['b', 'c', 'd', 'e'] {
      let fixture = at_revision(&work, &revision.to_string().repeat(40)).await;
      let mut incomplete = good.clone();
      incomplete.intent = fixture.intent;
      incomplete
        .inputs
        .retain(|entry| entry.input.media_type == FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE);
      donors.push(incomplete);
    }
    let (next, mut restarted) = cache_build(&work, 'f', PackageSource::default()).await;
    Arc::get_mut(&mut restarted.inputs).unwrap().delay_cleanup = true;
    *restarted.inputs.retained_publications.lock().unwrap() = donors;
    restarted.source.offline.store(true, Ordering::SeqCst);
    let preparer = restarted.preparer(&next, ReplayBytes::available(&first), |_| {
      Box::pin(std::future::ready(()))
    });
    restarted
      .materialize_using(&next, ReplayBytes::available(&next), Arc::new(preparer))
      .await
      .unwrap()
      .validate_fresh()
      .unwrap();
    assert_eq!(restarted.source.downloads.load(Ordering::SeqCst), 0);
  });
}

#[test]
fn dependency_cache_forgets_partial_or_corrupt_sets_without_releasing_run_inputs() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let source = || PackageSource {
      count: Some(2),
      ..Default::default()
    };
    let (first, original) = cache_build(&work, 'a', source()).await;
    original.materialize(&first).await.unwrap();
    let retained = original.inputs.publication.lock().unwrap().clone().unwrap();
    let suspect = retained
      .inputs
      .iter()
      .find(|entry| entry.input.destination.ends_with("/pkg-library-1.bin"))
      .unwrap()
      .input
      .artifact_id
      .parse()
      .unwrap();
    for (revision, damaged_bytes) in [('b', None), ('c', Some(b"corrupt".as_slice()))] {
      let (fixture, restarted) = cache_build(&work, revision, source()).await;
      restarted
        .inputs
        .retained_publications
        .lock()
        .unwrap()
        .push(retained.clone());
      let mut objects = first.bytes.0.lock().unwrap().clone();
      if let Some(bytes) = damaged_bytes {
        objects.insert(suspect, bytes.to_vec());
      } else {
        objects.remove(&suspect);
      }
      let bytes = Arc::new(ReplayBytes {
        bytes: Arc::new(Bytes(Mutex::new(objects))),
        failure: None,
        write_failure: None,
      });
      let preparer = restarted.preparer(&fixture, bytes.clone(), |_| Box::pin(std::future::ready(())));
      restarted
        .materialize_using(&fixture, ReplayBytes::available(&fixture), Arc::new(preparer))
        .await
        .unwrap()
        .validate_fresh()
        .unwrap();
      assert_eq!(restarted.source.downloads.load(Ordering::SeqCst), 2);
      let publication = &restarted.inputs.retained_publications.lock().unwrap()[0];
      assert!(publication.dependency_cache_key.is_none());
      assert!(
        publication.inputs == retained.inputs,
        "eviction may only discard the cache hint"
      );
      assert_eq!(
        bytes.bytes.0.lock().unwrap().get(&suspect).map(Vec::as_slice),
        damaged_bytes,
      );
    }
  });
}

#[test]
fn a_revoked_dependency_origin_blocks_a_durable_cache_hit() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, original) = cache_build(&work, 'a', PackageSource::default()).await;
    original.materialize(&first).await.unwrap();
    let (second, restarted) = cache_build(
      &work,
      'b',
      PackageSource {
        revoked: AtomicBool::new(true),
        ..Default::default()
      },
    )
    .await;
    restarted
      .inputs
      .retained_publications
      .lock()
      .unwrap()
      .extend(original.inputs.publication.lock().unwrap().clone());
    let preparer = restarted.preparer(&second, ReplayBytes::available(&first), |_| {
      Box::pin(std::future::ready(()))
    });
    assert_eq!(
      restarted
        .materialize_using(&second, ReplayBytes::available(&second), Arc::new(preparer))
        .await
        .unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencySourceDenied),
    );
    assert_eq!(restarted.inputs.cache_lookups.load(Ordering::SeqCst), 0);
    assert_eq!(restarted.source.downloads.load(Ordering::SeqCst), 0);
  });
}

fn shared_preparer(
  harness: &EnvironmentHarness,
  fixture: &Fixture,
  cache: &FactoryPreparedDependencyCache,
) -> Arc<dyn FactoryEnvironmentInputSource> {
  Arc::new(
    harness
      .preparer(fixture, ReplayBytes::available(fixture), |_| {
        Box::pin(std::future::pending())
      })
      .with_dependency_cache(harness.cache_with_maintenance(cache.clone())),
  )
}

#[test]
fn concurrent_equivalent_builds_share_only_complete_verified_dependencies() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, leader) = cache_build(&work, 'a', PackageSource::default()).await;
    let (second, follower) = cache_build(&work, 'b', PackageSource::default()).await;
    let cache = FactoryPreparedDependencyCache::default();
    leader.source.pause_downloads.store(true, Ordering::SeqCst);
    let mut leading = std::pin::pin!(leader.materialize_using(
      &first,
      ReplayBytes::available(&first),
      shared_preparer(&leader, &first, &cache),
    ));
    let mut following = std::pin::pin!(follower.materialize_using(
      &second,
      ReplayBytes::available(&second),
      shared_preparer(&follower, &second, &cache),
    ));
    let mut context = PollContext::from_waker(Waker::noop());
    assert!(leading.as_mut().poll(&mut context).is_pending());
    assert!(following.as_mut().poll(&mut context).is_pending());
    assert!(leader.inputs.publication.lock().unwrap().is_none());
    assert!(follower.inputs.publication.lock().unwrap().is_none());
    assert_eq!(leader.source.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(follower.source.downloads.load(Ordering::SeqCst), 0);
    leader.source.pause_downloads.store(false, Ordering::SeqCst);
    leading.await.unwrap().validate_fresh().unwrap();
    following.await.unwrap().validate_fresh().unwrap();
    assert_eq!(follower.source.downloads.load(Ordering::SeqCst), 0);
  });
}

fn peer_poll(window: Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> {
  if window > Duration::from_millis(100) {
    return Box::pin(std::future::pending());
  }
  let mut waited = false;
  Box::pin(poll_fn(move |_| {
    if std::mem::replace(&mut waited, true) {
      Poll::Ready(())
    } else {
      Poll::Pending
    }
  }))
}

#[test]
fn cold_replicas_wait_without_rereading_an_unavailable_copy() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (archived, archive) = cache_build(&work, 'c', PackageSource::default()).await;
    archive.materialize(&archived).await.unwrap();
    let (first, leader) = cache_build(&work, 'a', PackageSource::default()).await;
    let (second, mut follower) = cache_build(&work, 'b', PackageSource::default()).await;
    let store = Arc::get_mut(&mut follower.inputs).unwrap();
    store.fetch_leases = leader.inputs.fetch_leases.clone();
    store.unavailable_dependency_operation = Some(archived.intent.operation_id().unwrap());
    store
      .retained_publications
      .lock()
      .unwrap()
      .extend(archive.inputs.publication.lock().unwrap().clone());
    leader.source.pause_downloads.store(true, Ordering::SeqCst);
    let mut leading = std::pin::pin!(leader.materialize_using(
      &first,
      ReplayBytes::available(&first),
      shared_preparer(&leader, &first, &FactoryPreparedDependencyCache::default()),
    ));
    let peer = Arc::new(follower.preparer(&second, ReplayBytes::available(&first), peer_poll));
    let mut following = std::pin::pin!(follower.materialize_using(&second, ReplayBytes::available(&second), peer));
    let mut context = PollContext::from_waker(Waker::noop());
    assert!(leading.as_mut().poll(&mut context).is_pending());
    assert!(following.as_mut().poll(&mut context).is_pending());
    assert!(following.as_mut().poll(&mut context).is_pending());
    assert_eq!(follower.inputs.unavailable_dependency_reads.load(Ordering::SeqCst), 1);
    assert_eq!(leader.source.downloads.load(Ordering::SeqCst), 1);
    assert_eq!(follower.source.downloads.load(Ordering::SeqCst), 0);

    leader.source.pause_downloads.store(false, Ordering::SeqCst);
    leading.await.unwrap().validate_fresh().unwrap();
    follower
      .inputs
      .retained_publications
      .lock()
      .unwrap()
      .extend(leader.inputs.publication.lock().unwrap().clone());
    following.await.unwrap().validate_fresh().unwrap();
    assert_eq!(follower.source.downloads.load(Ordering::SeqCst), 0);
    assert_eq!(follower.inputs.unavailable_dependency_reads.load(Ordering::SeqCst), 1);
  });
}

#[test]
fn a_waiter_reuses_a_new_copy_without_taking_over_the_active_fetch() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, warm) = cache_build(&work, 'a', PackageSource::default()).await;
    warm.materialize(&first).await.unwrap();
    let publication = warm.inputs.publication.lock().unwrap().clone().unwrap();
    let key = publication.dependency_cache_key.unwrap();

    let (next, follower) = cache_build(&work, 'b', PackageSource::default()).await;
    follower.source.offline.store(true, Ordering::SeqCst);
    let owner = uuid::Uuid::new_v4();
    follower.inputs.fetch_leases.lock().unwrap().insert(key, owner);
    let peer = Arc::new(follower.preparer(&next, ReplayBytes::available(&first), peer_poll));
    let mut preparing = std::pin::pin!(follower.materialize_using(&next, ReplayBytes::available(&next), peer));
    let mut context = PollContext::from_waker(Waker::noop());
    assert!(preparing.as_mut().poll(&mut context).is_pending());

    // A cached result becomes available while another replica still owns the
    // registry fetch. Its publication does not release that replica's lease.
    follower.inputs.retained_publications.lock().unwrap().push(publication);
    let Poll::Ready(build) = preparing.as_mut().poll(&mut context) else {
      panic!("a visible verified copy should unblock preparation before the active fetch finishes");
    };
    build.unwrap().validate_fresh().unwrap();
    assert_eq!(follower.source.downloads.load(Ordering::SeqCst), 0);
    assert_eq!(follower.inputs.fetch_leases.lock().unwrap().get(&key), Some(&owner));
  });
}

#[test]
fn a_short_fetch_lease_bounds_and_cancels_the_registry_read() {
  const LEASE_WINDOW: Duration = Duration::from_millis(100);
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (build, mut harness) = cache_build(
      &work,
      'a',
      PackageSource {
        pause_downloads: AtomicBool::new(true),
        maximum_fetch_budget: Some(LEASE_WINDOW),
        ..Default::default()
      },
    )
    .await;
    Arc::get_mut(&mut harness.inputs).unwrap().fetch_lease_window = Some(LEASE_WINDOW);
    let preparer = harness.preparer(&build, ReplayBytes::available(&build), |remaining| {
      if remaining <= LEASE_WINDOW {
        Box::pin(std::future::ready(()))
      } else {
        Box::pin(std::future::pending())
      }
    });

    assert_eq!(
      harness
        .materialize_using(&build, ReplayBytes::available(&build), Arc::new(preparer))
        .await
        .unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyPreparationTimeout)
    );
    assert_eq!(harness.source.downloads.load(Ordering::SeqCst), 1);
    assert!(harness.inputs.publication.lock().unwrap().is_none());
    assert!(harness.inputs.fetch_leases.lock().unwrap().is_empty());
  });
}

#[test]
fn a_blocked_lease_release_does_not_hide_the_download_error() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (build, mut harness) = cache_build(
      &fixtures::work(),
      'a',
      PackageSource {
        interrupted_download: Some(1),
        ..Default::default()
      },
    )
    .await;
    Arc::get_mut(&mut harness.inputs).unwrap().delay_cleanup = true;
    let result = harness.materialize(&build).await;
    assert_eq!(
      result.unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyDownloadInterrupted)
    );
  });
}

#[test]
fn interrupted_download_does_not_publish_a_partially_verified_set() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (first, leader) = cache_build(
      &work,
      'a',
      PackageSource {
        count: Some(2),
        interrupted_download: Some(2),
        ..Default::default()
      },
    )
    .await;
    let (second, next) = cache_build(
      &work,
      'b',
      PackageSource {
        count: Some(2),
        ..Default::default()
      },
    )
    .await;
    let cache = FactoryPreparedDependencyCache::default();
    assert_eq!(
      leader
        .materialize_using(
          &first,
          ReplayBytes::available(&first),
          shared_preparer(&leader, &first, &cache)
        )
        .await
        .unwrap_err(),
      OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyDownloadInterrupted)
    );
    assert!(leader.inputs.publication.lock().unwrap().is_none());
    next
      .materialize_using(
        &second,
        ReplayBytes::available(&second),
        shared_preparer(&next, &second, &cache),
      )
      .await
      .unwrap()
      .validate_fresh()
      .unwrap();
    assert_eq!(next.source.downloads.load(Ordering::SeqCst), 2);
  });
}

#[test]
fn reuse_requires_the_exact_project_environment_and_lockfiles() {
  use crate::factory::execution::factory_environment_inputs::{FactoryEnvironmentInvocation, prepare_environment};
  use octacity_protocol::PlatformArchitecture::{Amd64, Arm64};

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let other_project = fixtures::work();
    let (first, original) = cache_build(&work, 'a', PackageSource::default()).await;
    let cache = FactoryPreparedDependencyCache::default();
    original
      .materialize_using(
        &first,
        ReplayBytes::available(&first),
        shared_preparer(&original, &first, &cache),
      )
      .await
      .unwrap();
    let architecture = match original.context.configuration.definition.runtime.architecture {
      Amd64 => Arm64,
      Arm64 => Amd64,
    };
    for (change, work, source, failure, downloads) in [
      (
        "Project",
        &other_project,
        PackageSource::default(),
        FlowPreparationFailure::DependencyDownloadUnavailable,
        1,
      ),
      (
        "platform",
        &work,
        PackageSource {
          architecture: Some(architecture),
          ..Default::default()
        },
        FlowPreparationFailure::DependencyDownloadUnavailable,
        1,
      ),
      (
        "image",
        &work,
        PackageSource {
          image: Some(format!("registry.example/changed@sha256:{}", "9".repeat(64))),
          ..Default::default()
        },
        FlowPreparationFailure::DependencyDownloadUnavailable,
        1,
      ),
      (
        "contract",
        &work,
        PackageSource {
          elapsed_limit: Some(900),
          ..Default::default()
        },
        FlowPreparationFailure::DependencyDownloadUnavailable,
        1,
      ),
      (
        "lockfile",
        &work,
        PackageSource {
          manifest_bytes: Some(4096),
          ..Default::default()
        },
        FlowPreparationFailure::DependencyDownloadUnavailable,
        1,
      ),
      (
        "revoked origin",
        &work,
        PackageSource {
          revoked: AtomicBool::new(true),
          ..Default::default()
        },
        FlowPreparationFailure::DependencySourceDenied,
        0,
      ),
    ] {
      let (fixture, harness) = cache_build(work, 'b', source).await;
      harness.source.offline.store(true, Ordering::SeqCst);
      let preparer = shared_preparer(&harness, &fixture, &cache);
      let ownership = FactoryClaimOwnership::new(fixture.intent.node().owner().clone(), fixture.intent.node().claim());
      let tasks = fixture
        .profile
        .program
        .tasks
        .iter()
        .map(String::as_str)
        .collect::<Vec<_>>();
      let result = prepare_environment(
        Some(preparer.as_ref()),
        &harness.context,
        &fixture.intent,
        &harness.admitted,
        FactoryEnvironmentInvocation {
          task_digest: fixture.profile.task_digest(),
          tasks: &tasks,
          candidate: None,
          documents: &[],
          additional_inputs: &[],
          work_inputs: &[],
        },
        &ownership,
        &ReadClock(7),
      )
      .await;
      assert_eq!(
        result.err(),
        Some(OrdinaryBuildApplicationError::PreparationRejected(failure)),
        "{change}",
      );
      assert_eq!(harness.source.downloads.load(Ordering::SeqCst), downloads, "{change}");
    }
  });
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
