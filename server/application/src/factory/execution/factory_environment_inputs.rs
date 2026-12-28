//! Materializes reviewed dependency inputs from the precise Build source.

use std::{
  collections::BTreeMap,
  future::{Future, poll_fn},
  pin::Pin,
  sync::Arc,
  task::Poll,
  time::{Duration, Instant},
};

use crate::{
  BuildExecutionContext, CandidateFileSource, FactoryArtifactReader, FactoryCandidateContext, FactoryExecutionDocument,
  OrdinaryBuildApplicationError, ReadFactoryArtifact, RevisionResolutionError, RevisionResolver,
};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octacity_artifact_store::{ArtifactByteReader, MAX_ARTIFACT_READ_BYTES};
use octacity_server_domain::{ImmutableRevision, PipelineNodeId, ProjectId, Timestamp};
use octacity_server_factory::{
  AdmittedFlow, FactoryDigest, FactoryKey, FactoryRepositoryPath, FlowBuildIntent, FlowEnvironmentPin,
  FlowPreparationFailure,
};
use octacity_server_store::{
  ArtifactRecordStore, BuildEnvironmentSelection, BuildQueryStore, ConfigurationStore,
  FACTORY_DEPENDENCY_CACHE_PAGE_SIZE, FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE, FactoryDependencyCachePage,
  FactoryDependencyCacheScope, FactoryExecutionInputStore, ProjectEnvironmentBindings, PublishedRepository,
};
use serde::{Deserialize, Serialize};

use super::{
  factory_dependency_cache::{FactoryDependencyCacheMaintenance, FactoryPreparedDependencyCache, VerifiedDependencies},
  factory_dependency_preparation::{
    DependencyCapacity, DependencyPlan, FactoryDependencyFetcher, LockedDependency, dependency_data_limit,
    download_dependency, matches_dependency_invocation, plan_dependencies, qualify_dependency_contract,
  },
};
use crate::factory::artifacts::{
  factory_artifact_reader::ArtifactReadError,
  factory_execution_input_publisher::{ExecutionInputStageError, execution_input_publication},
};

fn preparation_input_read_failure(error: &ArtifactReadError) -> OrdinaryBuildApplicationError {
  error.environment_failure().map_or(
    OrdinaryBuildApplicationError::Unavailable,
    OrdinaryBuildApplicationError::PreparationRejected,
  )
}

/// Combined lockfile byte limit for one Build input selection.
const MAX_DEPENDENCY_FILE_BYTES: u32 = 1024 * 1024;
const DEPENDENCY_INPUT_DIRECTORY: &str = "environment-dependencies";
const DEPENDENCY_MEDIA_TYPE: &str = "application/octet-stream";
/// Maximum portion of a claim reserved for persisting an observed failure.
const MAX_PREPARATION_REPORT_MILLIS: i64 = 1_000;
/// Delay between lease checks while a peer prepares the same inputs.
const DEPENDENCY_FETCH_POLL_INTERVAL: Duration = Duration::from_millis(100);

pub(super) async fn read_environment_files(
  revisions: &dyn RevisionResolver,
  repository: &PublishedRepository,
  base: &ImmutableRevision,
  candidate: Option<CandidateFileSource<'_>>,
  paths: &[FactoryRepositoryPath],
  mut remaining: u32,
) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, RevisionResolutionError> {
  if paths.is_empty() {
    return Ok(BTreeMap::new());
  }
  let mut result = BTreeMap::new();
  for paths in paths.chunks(octacity_server_store::MAX_PREPARATION_INPUTS) {
    if remaining == 0 {
      return Err(RevisionResolutionError::ResourceLimit);
    }
    let files = match candidate {
      Some(candidate) if candidate.base == base => {
        revisions
          .read_candidate_files(repository, candidate, paths, remaining)
          .await?
      }
      Some(_) => return Err(RevisionResolutionError::Invalid),
      None => revisions.read_files(repository, base, paths, remaining).await?,
    };
    if files.len() != paths.len() || paths.iter().any(|path| !files.contains_key(path)) {
      return Err(RevisionResolutionError::Invalid);
    }
    for (path, bytes) in files {
      remaining = remaining
        .checked_sub(u32::try_from(bytes.len()).map_err(|_| RevisionResolutionError::ResourceLimit)?)
        .ok_or(RevisionResolutionError::ResourceLimit)?;
      result.insert(path, bytes);
    }
  }
  Ok(result)
}

type PreparationTimer = fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>>;

async fn within_preparation<T>(
  timer: PreparationTimer,
  deadline: Instant,
  operation: impl Future<Output = Result<T, OrdinaryBuildApplicationError>>,
) -> Result<T, OrdinaryBuildApplicationError> {
  let timeout =
    OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyPreparationTimeout);
  let remaining = deadline.saturating_duration_since(Instant::now());
  if remaining.is_zero() {
    return Err(timeout);
  }
  let mut timer = timer(remaining);
  let mut operation = std::pin::pin!(operation);
  poll_fn(|context| {
    if Instant::now() >= deadline {
      return Poll::Ready(Err(timeout.clone()));
    }
    match operation.as_mut().poll(context) {
      Poll::Ready(result) if Instant::now() < deadline => Poll::Ready(result),
      Poll::Ready(_) => Poll::Ready(Err(timeout.clone())),
      Poll::Pending if timer.as_mut().poll(context).is_ready() => Poll::Ready(Err(timeout.clone())),
      Poll::Pending => Poll::Pending,
    }
  })
  .await
}

/// Shared preparer for ordinary Command and Codex Build compilers.
pub struct FactoryEnvironmentInputPreparer<S, A, Q, B> {
  store: Arc<S>,
  revisions: Arc<dyn RevisionResolver>,
  artifacts: Arc<FactoryArtifactReader<A, Q, B>>,
  fetcher: Option<Arc<dyn FactoryDependencyFetcher>>,
  dependency_cache: FactoryPreparedDependencyCache,
  timer: PreparationTimer,
}

impl<S, A, Q, B> FactoryEnvironmentInputPreparer<S, A, Q, B> {
  /// Uses existing immutable stores and a host timer to bound preparation I/O.
  pub fn new(
    store: Arc<S>,
    revisions: Arc<dyn RevisionResolver>,
    artifacts: Arc<FactoryArtifactReader<A, Q, B>>,
    timer: PreparationTimer,
  ) -> Self {
    Self {
      store,
      revisions,
      artifacts,
      fetcher: None,
      dependency_cache: FactoryPreparedDependencyCache::default(),
      timer,
    }
  }

  /// Installs the operator-scoped dependency fetcher for this server runtime.
  pub fn with_dependency_fetcher(mut self, fetcher: Option<Arc<dyn FactoryDependencyFetcher>>) -> Self {
    self.fetcher = fetcher;
    self
  }

  /// Shares verified preparations with other compilers in the same runtime.
  pub fn with_dependency_cache(mut self, cache: FactoryPreparedDependencyCache) -> Self {
    self.dependency_cache = cache;
    self
  }
}

/// Verified lockfile receipt and its private content, qualified for one exact step.
pub struct PreparedFactoryEnvironment {
  receipt: FactoryEnvironmentReceipt,
  document: FactoryExecutionDocument,
  dependencies: Vec<FactoryExecutionDocument>,
  dependency_cache_key: Option<FactoryDigest>,
  fetch_lease: Option<DependencyFetchLease>,
  dependency_cache: FactoryPreparedDependencyCache,
  deadline: Instant,
  timer: PreparationTimer,
}

#[derive(Clone, Copy)]
struct DependencyFetchLease {
  scope: FactoryDependencyCacheScope,
  owner: uuid::Uuid,
}

/// Build snapshot provenance for an immutable environment input selection.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryEnvironmentReceipt {
  binding: FlowEnvironmentPin,
  image: String,
  revision: Option<ImmutableRevision>,
  candidate: Option<FactoryDigest>,
  inputs: BTreeMap<FactoryRepositoryPath, FactoryDigest>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  dependencies: BTreeMap<PipelineNodeId, BTreeMap<FactoryKey, FactoryDigest>>,
}

impl FactoryEnvironmentReceipt {
  fn dependency_cache_key(&self, project: ProjectId) -> Result<FactoryDigest, OrdinaryBuildApplicationError> {
    // The pinned contract includes the platform, image, adapter and reviewed
    // authority. The Build receipt separately retains its own source revision.
    let inputs = serde_json::to_vec(&(project, &self.binding, &self.inputs))
      .map_err(|_| OrdinaryBuildApplicationError::Invalid)?;
    Ok(FactoryDigest::sha256(
      "octacity.factory.prepared-dependencies.v1",
      &[&inputs],
    ))
  }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct EnvironmentInputDocument {
  receipt: FactoryEnvironmentReceipt,
  files: BTreeMap<FactoryRepositoryPath, String>,
}

fn restore_environment_document(
  bytes: &[u8],
  expected: &FactoryEnvironmentReceipt,
  paths: &[FactoryRepositoryPath],
) -> Result<(FactoryEnvironmentReceipt, BTreeMap<FactoryRepositoryPath, Vec<u8>>), OrdinaryBuildApplicationError> {
  use OrdinaryBuildApplicationError::Invalid;
  let document: EnvironmentInputDocument = serde_json::from_slice(bytes).map_err(|_| Invalid)?;
  let mut remaining = MAX_DEPENDENCY_FILE_BYTES as usize;
  let mut receipt = expected.clone();
  let mut files = BTreeMap::new();
  if document.files.len() != paths.len() {
    return Err(Invalid);
  }
  for path in paths {
    let bytes = STANDARD
      .decode(document.files.get(path).ok_or(Invalid)?)
      .map_err(|_| Invalid)?;
    remaining = remaining.checked_sub(bytes.len()).ok_or(Invalid)?;
    receipt
      .inputs
      .insert(path.clone(), FactoryDigest::content_sha256(&bytes));
    files.insert(path.clone(), bytes);
  }
  if receipt != document.receipt {
    return Err(Invalid);
  }
  Ok((receipt, files))
}

/// Exact preparation request assembled only after ordinary Build and candidate policy checks.
pub struct PrepareFactoryEnvironment<'a> {
  pub(crate) context: &'a BuildExecutionContext,
  pub(crate) intent: &'a FlowBuildIntent,
  pub(crate) pin: &'a FlowEnvironmentPin,
  pub(crate) candidate: Option<&'a FactoryCandidateContext>,
  pub(crate) at: Timestamp,
  pub(crate) deadline: Timestamp,
  invocation: FactoryEnvironmentInvocation<'a>,
}

/// Existing compiler inputs and the installed task selected for a managed Job.
pub(crate) struct FactoryEnvironmentInvocation<'a> {
  pub task_digest: FactoryDigest,
  pub tasks: &'a [&'a str],
  pub candidate: Option<&'a FactoryCandidateContext>,
  pub documents: &'a [FactoryExecutionDocument],
  pub additional_inputs: &'a [octacity_protocol::ProtectedInputV3],
  pub work_inputs: &'a [octacity_protocol::ProtectedInputV3],
}

impl PrepareFactoryEnvironment<'_> {
  fn require_retained(&self, expires_at: Option<Timestamp>) -> Result<(), OrdinaryBuildApplicationError> {
    if expires_at.is_some_and(|expires| expires > self.at && expires >= self.intent.node().deadline()) {
      return Ok(());
    }
    Err(OrdinaryBuildApplicationError::PreparationRejected(
      FlowPreparationFailure::DependencyDownloadUnavailable,
    ))
  }

  fn existing_protected_inputs(
    &self,
  ) -> Result<Vec<octacity_protocol::ProtectedInputV3>, OrdinaryBuildApplicationError> {
    let mut existing = self
      .invocation
      .additional_inputs
      .iter()
      .chain(self.invocation.work_inputs)
      .cloned()
      .collect::<Vec<_>>();
    if let Some(candidate) = self.candidate {
      for input in candidate
        .candidate()
        .materialization(self.intent.input(), self.at)?
        .wire_inputs()
        .1
      {
        if !existing.contains(&input) {
          existing.push(input);
        }
      }
    }
    Ok(existing)
  }

  fn available_capacity(
    &self,
    private_bytes: usize,
    existing: &[octacity_protocol::ProtectedInputV3],
  ) -> Result<DependencyCapacity, OrdinaryBuildApplicationError> {
    use octacity_protocol::{MAX_PROTECTED_INPUT_BYTES, MAX_PROTECTED_INPUTS};
    let limit = || OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyResourceLimit);
    let documents = self.invocation.documents;
    let generated = documents.iter().map(FactoryExecutionDocument::size_bytes).sum::<u64>();
    let signed = existing
      .iter()
      .try_fold(0_u64, |total, input| total.checked_add(input.size_bytes))
      .ok_or_else(limit)?;
    let reserved_bytes = generated
      .checked_add(signed.max(private_bytes as u64))
      .ok_or_else(limit)?;
    let slots = MAX_PROTECTED_INPUTS
      .checked_sub(documents.len() + existing.len().max(1))
      .ok_or_else(limit)?;
    let bytes = MAX_PROTECTED_INPUT_BYTES
      .checked_sub(reserved_bytes)
      .ok_or_else(limit)?
      .min(MAX_ARTIFACT_READ_BYTES) as usize;
    Ok(DependencyCapacity { slots, bytes })
  }

  fn validate_destinations(
    &self,
    existing: &[octacity_protocol::ProtectedInputV3],
    plan: &DependencyPlan,
  ) -> Result<(), OrdinaryBuildApplicationError> {
    let private = environment_document_destination();
    let compiler = || {
      self
        .invocation
        .documents
        .iter()
        .map(FactoryExecutionDocument::destination)
    };
    let packages = plan
      .iter()
      .map(|(node, packages)| {
        packages
          .keys()
          .map(|name| dependency_destination(node, name))
          .collect::<Vec<_>>()
      })
      .collect::<Vec<_>>();
    let validate = |result: Result<(), String>| {
      result.map_err(|_| {
        OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::DependencyManifestInvalid)
      })
    };
    use octacity_protocol::ProtectedInputManifestV3;
    let schema = self.intent.input().payload().schema();
    use super::factory_code_sources::{is_project_baseline, uses_project_check_plan};
    if is_project_baseline(schema) || uses_project_check_plan(schema) {
      // Only verified dependency inputs may be visible to repository commands
      // when the rest of the protected input tree is hidden by the verifier.
      let directory = format!(
        "{}/{DEPENDENCY_INPUT_DIRECTORY}",
        octacity_protocol::PROTECTED_INPUT_ROOT
      );
      validate(ProtectedInputManifestV3::validate_destinations(
        compiler()
          .chain(existing.iter().map(|input| input.destination.as_str()))
          .chain([directory.as_str()]),
      ))?;
    }
    validate(ProtectedInputManifestV3::validate_destinations(
      compiler()
        .chain([private.as_str()])
        .chain(packages.iter().flatten().map(String::as_str)),
    ))?;
    for paths in &packages {
      validate(ProtectedInputManifestV3::validate_destinations(
        compiler()
          .chain(existing.iter().map(|input| input.destination.as_str()))
          .chain(paths.iter().map(String::as_str)),
      ))?;
    }
    Ok(())
  }
}

/// Trusted environment input materialization shared by the two managed compilers.
#[async_trait::async_trait]
pub trait FactoryEnvironmentInputSource: Send + Sync {
  /// Projects and verifies the reviewed dependency set before any Job is admitted.
  async fn prepare(
    &self,
    request: PrepareFactoryEnvironment<'_>,
  ) -> Result<PreparedFactoryEnvironment, OrdinaryBuildApplicationError>;
}

#[async_trait::async_trait]
impl<
  S: ConfigurationStore + FactoryExecutionInputStore,
  A: ArtifactRecordStore,
  Q: BuildQueryStore,
  B: ArtifactByteReader,
> FactoryEnvironmentInputSource for FactoryEnvironmentInputPreparer<S, A, Q, B>
{
  async fn prepare(
    &self,
    request: PrepareFactoryEnvironment<'_>,
  ) -> Result<PreparedFactoryEnvironment, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, Unavailable};
    let started = Instant::now();
    let remaining = request.deadline.unix_millis().saturating_sub(request.at.unix_millis());
    let mut deadline = started
      .checked_add(Duration::from_millis(u64::try_from(remaining).unwrap_or_default()))
      .ok_or(Invalid)?;
    let definition = &request.context.configuration.definition;
    let selection = definition.environment.as_ref().ok_or(Invalid)?;
    if selection.project_policy_version != request.pin.project_policy_version {
      return Err(Invalid);
    }
    let bindings = within_preparation(self.timer, deadline, async {
      self
        .store
        .project_environment_bindings(
          request.context.configuration.project_id,
          selection.project_policy_version,
        )
        .await
        .map_err(|_| Unavailable)
    })
    .await?;
    let pin = definition
      .qualify_environment_pin(&bindings, &request.context.pipeline.dag)
      .map_err(|_| Invalid)?;
    if pin.as_ref() != Some(request.pin) {
      return Err(Invalid);
    }
    for contract in selection.contracts(&bindings) {
      let (_, _, contract) = contract.map_err(|_| Invalid)?;
      if matches_dependency_invocation(
        contract,
        Some(request.invocation.task_digest),
        Some(request.invocation.tasks),
      ) != Some(true)
      {
        return Err(OrdinaryBuildApplicationError::PreparationRejected(
          FlowPreparationFailure::DependencyInvocationMismatch,
        ));
      }
      // This serial preparer reserves no extra compute while waiting on I/O.
      // Charge elapsed time against the one-core allowance, including receipt publication.
      let cpu_millis = u64::from(contract.limits.cpu_millis.min(1_000));
      let window = Duration::from_micros(contract.limits.elapsed_millis.saturating_mul(cpu_millis));
      deadline = deadline.min(started.checked_add(window).ok_or(Invalid)?);
    }
    within_preparation(
      self.timer,
      deadline,
      self.prepare_inputs(&request, selection, &bindings, deadline),
    )
    .await
  }
}

impl<
  S: ConfigurationStore + FactoryExecutionInputStore,
  A: ArtifactRecordStore,
  Q: BuildQueryStore,
  B: ArtifactByteReader,
> FactoryEnvironmentInputPreparer<S, A, Q, B>
{
  async fn prepare_inputs(
    &self,
    request: &PrepareFactoryEnvironment<'_>,
    selection: &BuildEnvironmentSelection,
    bindings: &ProjectEnvironmentBindings,
    deadline: Instant,
  ) -> Result<PreparedFactoryEnvironment, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, Unavailable};
    let definition = &request.context.configuration.definition;
    let paths = selection
      .dependency_paths(bindings)
      .map_err(|_| Invalid)?
      .into_iter()
      .collect::<Vec<_>>();
    let resource = request.intent.input().exact_resource().ok();
    let candidate = request
      .candidate
      .map(|context| context.candidate().changeset().subject());
    if candidate.is_some_and(|candidate| Some(candidate.exact()) != resource) {
      return Err(Invalid);
    }
    let mut receipt = FactoryEnvironmentReceipt {
      binding: request.pin.clone(),
      image: definition.runtime.immutable_image.clone().ok_or(Invalid)?,
      revision: candidate
        .map(|subject| subject.candidate_revision().clone())
        .or_else(|| resource.map(|subject| subject.base_revision().clone())),
      candidate: candidate.map(|subject| subject.changeset_digest()),
      inputs: BTreeMap::new(),
      dependencies: BTreeMap::new(),
    };
    let operation = request.intent.operation_id().map_err(|_| Invalid)?;
    let existing = request.existing_protected_inputs()?;
    let (receipt, document, files, replay) = if let Some(retained) = self
      .store
      .published_factory_environment_input(operation)
      .await
      .map_err(|_| Unavailable)?
    {
      request.require_retained(retained.expires_at)?;
      let bytes = self
        .artifacts
        .read_published_execution_input(&retained)
        .await
        .map_err(|error| preparation_input_read_failure(&error))?;
      let (receipt, files) = restore_environment_document(&bytes, &receipt, &paths)?;
      (receipt, bytes, files, true)
    } else {
      let files = if paths.is_empty() {
        BTreeMap::new()
      } else {
        self
          .read_exact_files(
            request,
            selection,
            bindings,
            request.available_capacity(0, &existing)?.bytes,
          )
          .await?
      };
      receipt.inputs = files
        .iter()
        .map(|(path, bytes)| (path.clone(), FactoryDigest::content_sha256(bytes)))
        .collect();
      let document = EnvironmentInputDocument {
        receipt: receipt.clone(),
        files: files
          .iter()
          .map(|(path, bytes)| (path.clone(), STANDARD.encode(bytes)))
          .collect(),
      };
      (
        receipt,
        serde_json::to_vec(&document).map_err(|_| Invalid)?,
        files,
        false,
      )
    };
    let capacity = request.available_capacity(document.len(), &existing)?;
    let plan = plan_dependencies(
      self.fetcher.as_deref(),
      selection,
      bindings,
      &files,
      capacity,
      (!replay).then_some(document.len()),
    )
    .map_err(OrdinaryBuildApplicationError::PreparationRejected)?;
    request.validate_destinations(&existing, &plan)?;
    let scope = if !replay && plan.values().any(|packages| !packages.is_empty()) {
      let project_id = request.context.configuration.project_id;
      Some(FactoryDependencyCacheScope {
        project_id,
        key: receipt.dependency_cache_key(project_id)?,
      })
    } else {
      None
    };
    let mut fetch_lease = None;
    let dependencies = if let Some(scope) = scope {
      let verified = self
        .dependency_cache
        .prepare(
          scope.key,
          self.recover_or_download_dependencies(scope, &plan, deadline, &mut fetch_lease),
        )
        .await?;
      // Another Build may have provided the set while this request was waiting.
      // Confirm its approved origins against the current operator allowlist.
      for contract in selection.contracts(bindings) {
        let (_, _, contract) = contract.map_err(|_| Invalid)?;
        qualify_dependency_contract(contract, self.fetcher.as_deref())
          .map_err(OrdinaryBuildApplicationError::PreparationRejected)?;
      }
      (*verified).clone()
    } else {
      let source = if replay {
        DependencySource::Published(operation, Some(request))
      } else {
        DependencySource::Registry
      };
      self.verify_dependencies(source, &plan, deadline).await?
    };
    let mut prepared = PreparedFactoryEnvironment::new(receipt, document, dependencies, deadline, self.timer)?;
    prepared.dependency_cache_key = scope.map(|scope| scope.key);
    prepared.fetch_lease = fetch_lease;
    prepared.dependency_cache = self.dependency_cache.clone();
    Ok(prepared)
  }

  async fn recover_or_download_dependencies(
    &self,
    scope: FactoryDependencyCacheScope,
    plan: &DependencyPlan,
    deadline: Instant,
    fetch_lease: &mut Option<DependencyFetchLease>,
  ) -> Result<VerifiedDependencies, OrdinaryBuildApplicationError> {
    let owner = uuid::Uuid::new_v4();
    let mut latest = 0;
    let mut page = FactoryDependencyCachePage::History(None);
    let lease_until = loop {
      if let Some(verified) = self
        .recover_dependencies(scope, plan, deadline, page, &mut latest)
        .await?
      {
        return Ok(verified);
      }
      if let Some(lease_until) = self
        .store
        .try_acquire_factory_dependency_fetch(scope, owner, deadline)
        .await
        .map_err(|_| OrdinaryBuildApplicationError::Unavailable)?
      {
        break lease_until;
      }
      let remaining = preparation_time_remaining(deadline)?;
      (self.timer)(remaining.min(DEPENDENCY_FETCH_POLL_INTERVAL)).await;
      page = FactoryDependencyCachePage::After(latest);
    };

    // A peer may have published between the first lookup and lease acquisition.
    // Successful downloads keep the lease until fenced input publication.
    let outcome = match self
      .recover_dependencies(
        scope,
        plan,
        deadline,
        FactoryDependencyCachePage::After(latest),
        &mut latest,
      )
      .await
    {
      Ok(None) => match within_preparation(
        self.timer,
        lease_until,
        self.verify_dependencies(DependencySource::Registry, plan, lease_until),
      )
      .await
      {
        Ok(verified) => {
          *fetch_lease = Some(DependencyFetchLease { scope, owner });
          return Ok(verified);
        }
        Err(error) => Err(error),
      },
      Ok(Some(verified)) => Ok(verified),
      Err(error) => Err(error),
    };
    // A dropped request or failed release is recovered by the lease's deadline.
    self
      .dependency_cache
      .schedule(FactoryDependencyCacheMaintenance::Release { scope, owner });
    outcome
  }

  async fn recover_dependencies(
    &self,
    scope: FactoryDependencyCacheScope,
    plan: &DependencyPlan,
    deadline: Instant,
    mut page: FactoryDependencyCachePage,
    latest: &mut i64,
  ) -> Result<Option<VerifiedDependencies>, OrdinaryBuildApplicationError> {
    use FlowPreparationFailure::{
      DependencyDownloadUnavailable, DependencyIntegrityMismatch, DependencyPreparationTimeout,
    };
    use OrdinaryBuildApplicationError::{PreparationRejected, Unavailable};
    loop {
      preparation_time_remaining(deadline)?;
      let candidates = self
        .store
        .factory_dependency_cache_candidates(scope, page)
        .await
        .map_err(|_| Unavailable)?;
      for candidate in &candidates {
        *latest = (*latest).max(candidate.revision);
        preparation_time_remaining(deadline)?;
        match self
          .verify_dependencies(DependencySource::Published(candidate.operation, None), plan, deadline)
          .await
        {
          Ok(verified) => return Ok(Some(verified)),
          Err(PreparationRejected(DependencyDownloadUnavailable | DependencyIntegrityMismatch)) => {
            self
              .dependency_cache
              .schedule(FactoryDependencyCacheMaintenance::Forget {
                scope,
                operation: candidate.operation,
              });
          }
          // Keep the hint for a later request. This request's cursor advances
          // past the copy regardless of whether it could read it.
          Err(Unavailable | PreparationRejected(DependencyPreparationTimeout)) => {}
          Err(error) => return Err(error),
        }
      }
      if candidates.len() < FACTORY_DEPENDENCY_CACHE_PAGE_SIZE {
        return Ok(None);
      }
      page = match page {
        FactoryDependencyCachePage::History(_) => {
          FactoryDependencyCachePage::History(candidates.last().map(|candidate| candidate.revision))
        }
        FactoryDependencyCachePage::After(_) => FactoryDependencyCachePage::After(*latest),
      };
    }
  }

  async fn verify_dependencies(
    &self,
    source: DependencySource<'_>,
    plan: &DependencyPlan,
    deadline: Instant,
  ) -> Result<VerifiedDependencies, OrdinaryBuildApplicationError> {
    let mut dependencies = BTreeMap::new();
    for (node, packages) in plan {
      let mut verified = Vec::with_capacity(packages.len());
      for (name, file) in packages {
        let bytes = match source {
          DependencySource::Published(operation, retained_for) => {
            self
              .restore_dependency(operation, dependency_destination(node, name), file, retained_for)
              .await?
          }
          DependencySource::Registry => {
            let fetcher = self.fetcher.as_deref().ok_or(OrdinaryBuildApplicationError::Invalid)?;
            download_dependency(fetcher, file, deadline)
              .await
              .map_err(OrdinaryBuildApplicationError::PreparationRejected)?
          }
        };
        verified.push(
          file
            .verify(bytes, deadline)
            .map_err(OrdinaryBuildApplicationError::PreparationRejected)?,
        );
      }
      dependencies.insert(node.clone(), verified);
    }
    Ok(dependencies)
  }
}

fn preparation_time_remaining(deadline: Instant) -> Result<Duration, OrdinaryBuildApplicationError> {
  let remaining = deadline.saturating_duration_since(Instant::now());
  if remaining.is_zero() {
    return Err(OrdinaryBuildApplicationError::PreparationRejected(
      FlowPreparationFailure::DependencyPreparationTimeout,
    ));
  }
  Ok(remaining)
}

#[derive(Clone, Copy)]
enum DependencySource<'a> {
  Registry,
  // An exact Build replay still requires its original Job input coverage.
  Published(FactoryDigest, Option<&'a PrepareFactoryEnvironment<'a>>),
}

impl<S: FactoryExecutionInputStore, A: ArtifactRecordStore, Q: BuildQueryStore, B: ArtifactByteReader>
  FactoryEnvironmentInputPreparer<S, A, Q, B>
{
  async fn restore_dependency(
    &self,
    operation: FactoryDigest,
    destination: String,
    file: &LockedDependency,
    retained_for: Option<&PrepareFactoryEnvironment<'_>>,
  ) -> Result<Vec<u8>, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, PreparationRejected, Unavailable};
    let expected = execution_input_publication(
      operation,
      destination,
      DEPENDENCY_MEDIA_TYPE,
      file.size_bytes as u64,
      file.sha256,
    )
    .map_err(|_| Invalid)?;
    let artifact = expected.input.artifact_id.parse().map_err(|_| Invalid)?;
    let retained = self
      .store
      .published_factory_dependency(operation, artifact)
      .await
      .map_err(|_| Unavailable)?
      .ok_or(PreparationRejected(
        FlowPreparationFailure::DependencyDownloadUnavailable,
      ))?;
    if retained.artifact_id != artifact
      || retained.upload_id != expected.upload_id
      || retained.size_bytes != expected.input.size_bytes
      || retained.digest.to_string() != expected.input.sha256
      || retained.media_type.as_str() != DEPENDENCY_MEDIA_TYPE
    {
      return Err(PreparationRejected(FlowPreparationFailure::DependencyIntegrityMismatch));
    }
    if let Some(request) = retained_for {
      request.require_retained(retained.expires_at)?;
    }
    self
      .artifacts
      .read_published_execution_input(&retained)
      .await
      .map_err(|error| preparation_input_read_failure(&error))
  }
}

impl<S, A: ArtifactRecordStore, Q: BuildQueryStore, B: ArtifactByteReader> FactoryEnvironmentInputPreparer<S, A, Q, B> {
  async fn read_exact_files(
    &self,
    request: &PrepareFactoryEnvironment<'_>,
    selection: &BuildEnvironmentSelection,
    bindings: &ProjectEnvironmentBindings,
    capacity: usize,
  ) -> Result<BTreeMap<FactoryRepositoryPath, Vec<u8>>, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, PreparationRejected, Unavailable};
    let limit = PreparationRejected(FlowPreparationFailure::DependencyResourceLimit);
    let base = request
      .intent
      .input()
      .exact_resource()
      .map_err(|_| Invalid)?
      .base_revision();
    let repository = request.context.repository.as_ref().ok_or(Invalid)?;
    let contracts = selection
      .contracts(bindings)
      .map(|entry| entry.map(|(_, _, contract)| contract).map_err(|_| Invalid))
      .collect::<Result<Vec<_>, _>>()?;
    let mut budget = capacity as u64;
    let bundle_size = request
      .candidate
      .map_or(0, |context| context.bundle_reference().encoded_size());
    let bundle_limit = contracts
      .iter()
      .filter(|contract| !contract.dependency_inputs.is_empty())
      .map(|contract| dependency_data_limit(contract))
      .fold(MAX_ARTIFACT_READ_BYTES, u64::min);
    if bundle_size >= bundle_limit || bundle_size >= budget {
      return Err(limit);
    }
    budget = (budget - bundle_size).min(u64::from(MAX_DEPENDENCY_FILE_BYTES));
    let bundle = if let Some(context) = request.candidate {
      Some(
        self
          .artifacts
          .read_preparation_evidence(ReadFactoryArtifact {
            project_id: repository.project_id,
            artifact: context.bundle_reference().clone(),
            maximum_bytes: bundle_limit.min(capacity as u64),
            observed_at: request.at,
            required_until: request.intent.node().deadline(),
          })
          .await
          .map_err(|error| preparation_input_read_failure(&error))?,
      )
    } else {
      None
    };
    let source = request
      .candidate
      .zip(bundle.as_ref())
      .map(|(context, bundle)| CandidateFileSource {
        base,
        parent: context.capture_parent(),
        revision: context.candidate().changeset().subject().candidate_revision(),
        bundle: bundle.bytes(),
      });
    let mut files: BTreeMap<_, Vec<u8>> = BTreeMap::new();
    for contract in contracts {
      let mut node_budget = dependency_data_limit(contract).saturating_sub(bundle_size);
      let mut missing = Vec::new();
      for input in &contract.dependency_inputs {
        if let Some(bytes) = files.get(&input.path) {
          node_budget = node_budget
            .checked_sub(bytes.len() as u64)
            .ok_or_else(|| limit.clone())?;
        } else {
          missing.push(input.path.clone());
        }
      }
      let allowance = node_budget.min(budget) as u32;
      let read = read_environment_files(self.revisions.as_ref(), repository, base, source, &missing, allowance)
        .await
        .map_err(|error| match error {
          RevisionResolutionError::Invalid | RevisionResolutionError::NotFound => {
            PreparationRejected(FlowPreparationFailure::DependencyManifestInvalid)
          }
          RevisionResolutionError::CandidateBundleInvalid => {
            PreparationRejected(FlowPreparationFailure::DependencyCandidateInvalid)
          }
          RevisionResolutionError::ResourceLimit => limit.clone(),
          RevisionResolutionError::TimedOut => {
            PreparationRejected(FlowPreparationFailure::DependencyPreparationTimeout)
          }
          _ => Unavailable,
        })?;
      budget -= read.values().map(|bytes| bytes.len() as u64).sum::<u64>();
      files.extend(read);
    }
    Ok(files)
  }
}

pub(crate) async fn prepare_environment(
  source: Option<&dyn FactoryEnvironmentInputSource>,
  context: &BuildExecutionContext,
  intent: &FlowBuildIntent,
  admitted: &AdmittedFlow,
  invocation: FactoryEnvironmentInvocation<'_>,
  ownership: &octacity_server_factory::FactoryClaimOwnership,
  clock: &dyn crate::FactoryExecutionClock,
) -> Result<Option<PreparedFactoryEnvironment>, OrdinaryBuildApplicationError> {
  use OrdinaryBuildApplicationError::Invalid;
  match (
    context.configuration.definition.environment.as_ref(),
    environment_pin(admitted, intent),
  ) {
    (None, None) => Ok(None),
    (Some(_), Some(pin)) => {
      let at = clock.now().map_err(|_| OrdinaryBuildApplicationError::Unavailable)?;
      if intent.node().verify_observer(ownership, at).is_err() {
        return Err(OrdinaryBuildApplicationError::Conflict);
      }
      let lease_end = ownership.claim().expires_at().unix_millis();
      let lease_remaining = lease_end - at.unix_millis();
      let report = (lease_remaining / 4).clamp(1, MAX_PREPARATION_REPORT_MILLIS);
      let deadline = Timestamp::from_unix_millis(lease_end - report)
        .map_err(|_| Invalid)?
        .min(intent.node().deadline());
      if at >= deadline {
        return Err(OrdinaryBuildApplicationError::PreparationRejected(
          FlowPreparationFailure::DependencyPreparationTimeout,
        ));
      }
      source
        .ok_or(Invalid)?
        .prepare(PrepareFactoryEnvironment {
          context,
          intent,
          pin,
          candidate: invocation.candidate,
          at,
          deadline,
          invocation,
        })
        .await
        .map(Some)
    }
    _ => Err(Invalid),
  }
}

pub(crate) fn environment_pin<'a>(
  admitted: &'a AdmittedFlow,
  intent: &FlowBuildIntent,
) -> Option<&'a FlowEnvironmentPin> {
  admitted
    .execution_bindings()
    .iter()
    .find(|pin| {
      pin.definition == intent.input().definition()
        && &pin.node == intent.input().node()
        && pin.binding.build_configuration == intent.profile().build_configuration
    })
    .and_then(|pin| pin.environment.as_ref())
}

impl PreparedFactoryEnvironment {
  fn new(
    mut receipt: FactoryEnvironmentReceipt,
    bytes: Vec<u8>,
    dependencies: VerifiedDependencies,
    deadline: Instant,
    timer: PreparationTimer,
  ) -> Result<Self, OrdinaryBuildApplicationError> {
    let document = FactoryExecutionDocument::new(
      environment_document_destination(),
      FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE,
      bytes,
    )
    .map_err(|_| OrdinaryBuildApplicationError::Invalid)?;
    let mut documents = Vec::new();
    for (node, files) in dependencies {
      let mut digests = BTreeMap::new();
      for file in files {
        documents.push(
          FactoryExecutionDocument::new(
            dependency_destination(&node, &file.name),
            DEPENDENCY_MEDIA_TYPE,
            file.bytes.into_vec(),
          )
          .map_err(|_| OrdinaryBuildApplicationError::Invalid)?,
        );
        digests.insert(file.name, file.digest);
      }
      receipt.dependencies.insert(node, digests);
    }
    Ok(Self {
      receipt,
      document,
      dependencies: documents,
      dependency_cache_key: None,
      fetch_lease: None,
      dependency_cache: FactoryPreparedDependencyCache::default(),
      deadline,
      timer,
    })
  }
}

fn environment_document_destination() -> String {
  format!("{}/environment-inputs.json", octacity_protocol::PROTECTED_INPUT_ROOT)
}

fn dependency_directory(node: &PipelineNodeId) -> String {
  format!(
    "{}/{DEPENDENCY_INPUT_DIRECTORY}/node-{node}-inputs/",
    octacity_protocol::PROTECTED_INPUT_ROOT
  )
}

fn dependency_destination(node: &PipelineNodeId, name: &FactoryKey) -> String {
  format!("{}pkg-{name}.bin", dependency_directory(node))
}

/// Recovers the compiler's input set from an authoritative Build receipt and signed Job.
pub(crate) fn without_prepared_dependencies(
  mut manifest: octacity_protocol::ProtectedInputManifestV3,
  intent: &FlowBuildIntent,
  admitted: &AdmittedFlow,
  node: &PipelineNodeId,
  snapshot: &serde_json::Value,
) -> Result<octacity_protocol::ProtectedInputManifestV3, OrdinaryBuildApplicationError> {
  use OrdinaryBuildApplicationError::Invalid;
  match (environment_pin(admitted, intent), snapshot.get("environment")) {
    (None, None | Some(serde_json::Value::Null)) => {}
    (Some(pin), Some(receipt)) => {
      let receipt: FactoryEnvironmentReceipt = FactoryEnvironmentReceipt::deserialize(receipt).map_err(|_| Invalid)?;
      if &receipt.binding != pin {
        return Err(Invalid);
      }
      let input = intent.input();
      let schema = input.payload().schema();
      if super::factory_code_sources::is_project_baseline(schema)
        || super::factory_code_sources::uses_project_check_plan(schema)
      {
        let candidate = input.context().and_then(|context| context.subject().candidate());
        let revision = candidate.map_or(input.exact_resource().map_err(|_| Invalid)?.base_revision(), |value| {
          value.candidate_revision()
        });
        if receipt.revision.as_ref() != Some(revision)
          || receipt.candidate != candidate.map(|value| value.changeset_digest())
        {
          return Err(Invalid);
        }
      }
      let operation = intent.operation_id().map_err(|_| Invalid)?;
      if let Some(packages) = receipt.dependencies.get(node) {
        for (name, digest) in packages {
          take_dependency(&mut manifest, operation, node, name, *digest)?;
        }
      }
    }
    _ => return Err(Invalid),
  }
  Ok(manifest)
}

fn take_dependency(
  manifest: &mut octacity_protocol::ProtectedInputManifestV3,
  operation: FactoryDigest,
  node: &PipelineNodeId,
  name: &FactoryKey,
  digest: FactoryDigest,
) -> Result<octacity_protocol::ProtectedInputV3, OrdinaryBuildApplicationError> {
  use OrdinaryBuildApplicationError::Invalid;
  let expected = execution_input_publication(
    operation,
    dependency_destination(node, name),
    DEPENDENCY_MEDIA_TYPE,
    0,
    digest,
  )
  .map_err(|_| Invalid)?
  .input;
  let index = manifest
    .inputs
    .iter()
    .position(|input| {
      input.artifact_id == expected.artifact_id
        && input.destination == expected.destination
        && input.media_type == expected.media_type
        && input.sha256 == expected.sha256
    })
    .ok_or(Invalid)?;
  Ok(manifest.inputs.remove(index))
}

/// Verified dependency mounts kept outside the compiler document and authority proof.
pub(crate) struct PublishedFactoryEnvironment {
  pub(super) receipt: FactoryEnvironmentReceipt,
  pub(super) job_inputs: BTreeMap<PipelineNodeId, Vec<octacity_protocol::ProtectedInputV3>>,
}

fn separate_published_environment(
  manifest: &mut octacity_protocol::ProtectedInputManifestV3,
  receipt: FactoryEnvironmentReceipt,
  operation: FactoryDigest,
  private_lockfile: &octacity_protocol::ProtectedInputV3,
) -> Result<PublishedFactoryEnvironment, OrdinaryBuildApplicationError> {
  let index = manifest
    .inputs
    .iter()
    .position(|input| input == private_lockfile)
    .ok_or(OrdinaryBuildApplicationError::Invalid)?;
  manifest.inputs.remove(index);
  let mut job_inputs = BTreeMap::new();
  for (node, digests) in &receipt.dependencies {
    let inputs = digests
      .iter()
      .map(|(name, digest)| take_dependency(manifest, operation, node, name, *digest))
      .collect::<Result<Vec<_>, _>>()?;
    job_inputs.insert(node.clone(), inputs);
  }
  Ok(PublishedFactoryEnvironment { receipt, job_inputs })
}

pub(crate) async fn publish_with_environment<
  S: octacity_server_store::FactoryExecutionInputStore,
  B: octacity_artifact_store::ArtifactBytePublisher,
>(
  publisher: &crate::FactoryExecutionInputPublisher<S, B>,
  intent: &FlowBuildIntent,
  ownership: &octacity_server_factory::FactoryClaimOwnership,
  mut documents: Vec<FactoryExecutionDocument>,
  environment: Option<PreparedFactoryEnvironment>,
) -> Result<
  (
    octacity_protocol::ProtectedInputManifestV3,
    Option<PublishedFactoryEnvironment>,
  ),
  OrdinaryBuildApplicationError,
> {
  let Some(environment) = environment else {
    let manifest = publisher
      .publish(intent, ownership, documents)
      .await
      .map_err(|_| OrdinaryBuildApplicationError::Unavailable)?;
    return Ok((manifest, None));
  };
  let operation = intent
    .operation_id()
    .map_err(|_| OrdinaryBuildApplicationError::Invalid)?;
  let private_lockfile = environment
    .document
    .publication(operation)
    .map_err(|_| OrdinaryBuildApplicationError::Invalid)?
    .input;
  documents.push(environment.document);
  documents.extend(environment.dependencies);
  if documents.len() > octacity_protocol::MAX_PROTECTED_INPUTS {
    return Err(OrdinaryBuildApplicationError::PreparationRejected(
      FlowPreparationFailure::DependencyResourceLimit,
    ));
  }
  let published = within_preparation(environment.timer, environment.deadline, async {
    publisher
      .stage(
        intent,
        ownership,
        documents,
        environment.dependency_cache_key,
        environment.fetch_lease.as_ref().map(|lease| lease.owner),
      )
      .await
      .map_err(|error| match error {
        ExecutionInputStageError::Bytes(error) => preparation_input_read_failure(&ArtifactReadError::Storage(error)),
        ExecutionInputStageError::Application(_) => OrdinaryBuildApplicationError::Unavailable,
      })
  })
  .await;
  let published = match published {
    Ok(staged) => {
      // The store may have committed even if its acknowledgement missed the deadline.
      within_preparation(environment.timer, environment.deadline, async {
        publisher
          .commit(staged)
          .await
          .map_err(|_| OrdinaryBuildApplicationError::Unavailable)
      })
      .await
      .map_err(|_| OrdinaryBuildApplicationError::Unavailable)
    }
    Err(error) => Err(error),
  };
  if published.is_err()
    && let Some(lease) = environment.fetch_lease
  {
    environment
      .dependency_cache
      .schedule(FactoryDependencyCacheMaintenance::Release {
        scope: lease.scope,
        owner: lease.owner,
      });
  }
  let mut manifest = published?;
  let environment = separate_published_environment(&mut manifest, environment.receipt, operation, &private_lockfile)?;
  Ok((manifest, Some(environment)))
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn an_acknowledged_preparation_is_reusable_only_for_the_original_build_source() {
    let path = FactoryRepositoryPath::new("Cargo.lock").unwrap();
    let bytes = b"frozen candidate dependencies";
    let mut expected = FactoryEnvironmentReceipt {
      binding: FlowEnvironmentPin {
        project_policy_version: octacity_server_domain::ProjectPolicyVersion::INITIAL,
        contracts_digest: FactoryDigest::content_sha256(b"approved environment"),
      },
      image: format!("registry.example/image@sha256:{}", "a".repeat(64)),
      revision: Some(ImmutableRevision::new("b".repeat(40)).unwrap()),
      candidate: Some(FactoryDigest::content_sha256(b"candidate")),
      inputs: BTreeMap::new(),
      dependencies: BTreeMap::new(),
    };
    let mut receipt = expected.clone();
    receipt
      .inputs
      .insert(path.clone(), FactoryDigest::content_sha256(bytes));
    let document =
      serde_json::to_vec(&serde_json::json!({"receipt":receipt, "files":{(path.as_str()):STANDARD.encode(bytes)}}))
        .unwrap();
    let (restored, _) = restore_environment_document(&document, &expected, std::slice::from_ref(&path)).unwrap();
    assert_eq!(restored, receipt);
    expected.revision = Some(ImmutableRevision::new("c".repeat(40)).unwrap());
    assert!(restore_environment_document(&document, &expected, &[path]).is_err());
  }

  #[test]
  fn prepared_packages_stay_separate_from_compiler_inputs_and_from_other_jobs() {
    use octacity_protocol::{ProtectedInputManifestV3, ProtectedInputV3};
    let node: PipelineNodeId = "verify".parse().unwrap();
    let other: PipelineNodeId = "verify-extra".parse().unwrap();
    let name: FactoryKey = "package.tar".parse().unwrap();
    let digest = FactoryDigest::content_sha256(b"approved package");
    let receipt = FactoryEnvironmentReceipt {
      binding: FlowEnvironmentPin {
        project_policy_version: octacity_server_domain::ProjectPolicyVersion::INITIAL,
        contracts_digest: digest,
      },
      image: format!("registry.example/image@sha256:{digest}"),
      revision: None,
      candidate: None,
      inputs: BTreeMap::new(),
      dependencies: BTreeMap::from([
        (node.clone(), BTreeMap::from([(name.clone(), digest)])),
        (other.clone(), BTreeMap::from([(name.clone(), digest)])),
      ]),
    };
    let input = |id: &str, media: &str, destination: String| ProtectedInputV3 {
      artifact_id: id.to_owned(),
      size_bytes: 16,
      sha256: digest.to_string(),
      media_type: media.to_owned(),
      destination,
    };
    let compiler = input(
      "compiler",
      "application/json",
      format!("{}/Octafile", octacity_protocol::PROTECTED_INPUT_ROOT),
    );
    let lock = input(
      "lock",
      FACTORY_ENVIRONMENT_INPUT_MEDIA_TYPE,
      format!("{}/environment-inputs.json", octacity_protocol::PROTECTED_INPUT_ROOT),
    );
    let operation = FactoryDigest::content_sha256(b"operation");
    let package = |node| {
      execution_input_publication(
        operation,
        dependency_destination(node, &name),
        DEPENDENCY_MEDIA_TYPE,
        16,
        digest,
      )
      .unwrap()
      .input
    };
    let only_verify = package(&node);
    let only_other = package(&other);
    let mut manifest = ProtectedInputManifestV3 {
      inputs: vec![compiler.clone(), lock.clone(), only_verify.clone(), only_other.clone()],
    };
    let separated = separate_published_environment(&mut manifest, receipt, operation, &lock).unwrap();
    assert_eq!(manifest.inputs, [compiler]);
    assert_eq!(separated.job_inputs[&node], [only_verify]);
    assert_eq!(separated.job_inputs[&other], [only_other]);
  }
}
