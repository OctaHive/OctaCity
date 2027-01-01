use std::{
  cmp::Reverse,
  collections::{BTreeMap, BTreeSet},
  sync::{Mutex, MutexGuard},
};

use async_trait::async_trait;
use octacity_server_domain::{EntityKind, ProjectId};
use octacity_server_factory::{
  ExternalWorkIdentity, FactoryConfigurationChoices, FactoryConfigurationId, FactoryConfigurationVersion, FactoryDigest,
};

use crate::factory::execution::testing::factory_run_testing::StoredFactoryRun;
use crate::factory::execution::testing::factory_run_testing::StoredFactoryRunControl;
use crate::pagination::finish_bounded_page;
use crate::testing::{
  ManagementAuditProbe, MutationEvidenceCounts, MutationEvidenceProbe, RecordedManagementAuditFact,
  recorded_management_audit,
};
use crate::{
  AdmitFactoryWork, CreateFactoryConfiguration, FactoryAdmissionContext, FactoryAdmissionIdentity,
  FactoryAdmissionMutationOutcome, FactoryAdmissionProbe, FactoryAdmissionStore, FactoryConfigurationAvailability,
  FactoryConfigurationMutationIntent, FactoryConfigurationMutationOutcome, FactoryConfigurationStore,
  FactoryDiscoveryStore, FactoryRunListVisibility, FactoryRunPage, FactoryRunSummary, FactoryWorkSourceScope,
  ListFactoryRuns, ListProjectFactoryConfigurations, ManagementIdempotencyKey, ManagementMutation, MutationDisposition,
  PublishedFactoryAdmission, PublishedFactoryConfiguration, PublishedRepository, ReadFactoryAdmissionContext,
  ReadVisibilityKind, ReplaceFactoryConfiguration, ReplaceFactoryConfigurationError,
  ReplayFactoryConfigurationMutation, StoreError, StoreOperation,
};
use crate::{CurrentFactoryConfigurationPage, CurrentFactoryConfigurationSummary};

/// Deterministic process-local Factory Configuration adapter for application tests.
#[derive(Default)]
pub struct InMemoryFactoryConfigurationStore {
  state: Mutex<FactoryConfigurationMemoryState>,
  pub(crate) capabilities: Option<std::sync::Arc<dyn crate::FactoryCapabilitySource>>,
}

impl InMemoryFactoryConfigurationStore {
  /// Makes a terminal Run unavailable to snapshot readers, as retention would.
  pub fn forget_factory_run_fixture(&self, run: octacity_server_factory::FactoryRunId) -> Result<(), StoreError> {
    let mut state = self.lock()?;
    state.factory_runs.remove(&run).ok_or(StoreError::Unavailable)?;
    state
      .review_publication_checkpoints
      .retain(|(owner, _), _| *owner != run);
    Ok(())
  }

  /// Simulates unavailable snapshot projection without removing the retained journal.
  pub fn set_factory_snapshot_unavailable_fixture(
    &self,
    run: octacity_server_factory::FactoryRunId,
    unavailable: bool,
  ) -> Result<(), StoreError> {
    let mut state = self.lock()?;
    if unavailable {
      state.unavailable_factory_snapshots.insert(run);
    } else {
      state.unavailable_factory_snapshots.remove(&run);
    }
    Ok(())
  }

  /// Creates an empty adapter with Factory mode disabled for every Project.
  #[must_use]
  pub fn new() -> Self {
    Self::default()
  }

  /// Simulates unavailable exact Configuration reads while the current version is observable.
  pub fn set_configuration_history_unavailable_fixture(&self) -> Result<(), StoreError> {
    self.lock()?.configuration_history_unavailable = true;
    Ok(())
  }

  /// Installs the same runtime inventory port used by persistent composition.
  pub fn with_factory_capabilities(mut self, source: std::sync::Arc<dyn crate::FactoryCapabilitySource>) -> Self {
    self.capabilities = Some(source);
    self
  }

  /// Seeds one Project without enabling Factory mode.
  pub fn seed_project(&self, project_id: ProjectId) -> Result<(), StoreError> {
    self.lock()?.projects.insert(project_id);
    Ok(())
  }

  /// Records a fixture's immutable Build environment independently of installed capabilities.
  pub fn seed_factory_build_environment(
    &self,
    build: &octacity_server_factory::BuildConfigurationRef,
    environment: octacity_server_factory::FlowEnvironmentPin,
  ) -> Result<(), StoreError> {
    self.seed_factory_build_environment_contracts(
      build,
      crate::FactoryBuildEnvironment {
        pin: environment,
        pipeline: None,
        contracts: BTreeMap::new(),
      },
    )
  }

  /// Seeds the exact reviewed Pipeline contracts as well as their Run pin.
  pub fn seed_factory_build_environment_contracts(
    &self,
    build: &octacity_server_factory::BuildConfigurationRef,
    environment: crate::FactoryBuildEnvironment,
  ) -> Result<(), StoreError> {
    self.lock()?.build_environments.insert(build.clone(), environment);
    Ok(())
  }

  /// Number of exact Build references read by admission's environment lookup.
  pub fn factory_build_environment_read_count(&self) -> Result<usize, StoreError> {
    Ok(self.lock()?.build_environment_reads)
  }

  /// Enables Factory mode for one seeded Project with trusted exact choices.
  pub fn enable_project(&self, project_id: ProjectId, choices: FactoryConfigurationChoices) -> Result<(), StoreError> {
    let mut state = self.lock()?;
    if !state.projects.contains(&project_id) {
      return Err(not_found(EntityKind::Project));
    }
    state.choices.insert(project_id, choices);
    Ok(())
  }

  /// Disables Factory mode for one seeded Project without deleting immutable history.
  pub fn disable_project(&self, project_id: ProjectId) -> Result<(), StoreError> {
    let mut state = self.lock()?;
    if !state.projects.contains(&project_id) {
      return Err(not_found(EntityKind::Project));
    }
    state.choices.remove(&project_id);
    Ok(())
  }

  /// Seeds one exact immutable Factory Configuration version for admission tests.
  pub fn seed_factory_configuration_version(
    &self,
    configuration: PublishedFactoryConfiguration,
  ) -> Result<(), StoreError> {
    let reference = configuration.configuration.reference();
    let mut state = self.lock()?;
    if !state.projects.contains(&reference.project_id()) {
      return Err(not_found(EntityKind::Project));
    }
    let key = (reference.id(), reference.version());
    if state
      .versions
      .get(&key)
      .is_some_and(|current| current != &configuration)
    {
      return Err(conflict());
    }
    state.current_versions.insert(reference.id(), reference.version());
    state.versions.insert(key, configuration);
    Ok(())
  }

  /// Seeds an explicitly resolved policy context for one exact retained Configuration.
  /// Missing entries remain unresolved; seeding a Configuration never grants launch access.
  pub fn seed_factory_configuration_policies(
    &self,
    reference: &octacity_server_factory::FactoryConfigurationRef,
    policies: crate::FactoryResolvedConfigurationPolicies,
  ) -> Result<(), StoreError> {
    let mut state = self.lock()?;
    let key = (reference.id(), reference.version());
    let configuration = state
      .versions
      .get(&key)
      .filter(|saved| saved.configuration.reference() == reference)
      .ok_or_else(|| not_found(EntityKind::FactoryConfiguration))?;
    if policies.launch_policy.reference().project_id != reference.project_id()
      || policies.access_profile.reference().project_id != reference.project_id()
      || configuration
        .configuration
        .admission_policy()
        .project_policy()
        .is_some_and(|pin| pin != policies.launch_policy.reference())
      || configuration
        .configuration
        .permission_ceiling()
        .project_policy()
        .is_some_and(|pin| pin != policies.access_profile.reference())
      || state
        .project_policies
        .get(&key)
        .is_some_and(|saved| saved.as_ref() != &policies)
    {
      return Err(conflict());
    }
    state.project_policies.insert(key, Box::new(policies));
    Ok(())
  }

  /// Seeds one admitted Factory Run for worker and store contract tests.
  pub fn seed_factory_run(
    &self,
    admission: PublishedFactoryAdmission,
    intent_digest: FactoryDigest,
    audit: &crate::MutationAuditContext,
  ) -> Result<(), StoreError> {
    let run_id = admission.run.id();
    let mut state = self.lock()?;
    if state.factory_runs.contains_key(&run_id) {
      return Err(StoreError::Duplicate {
        entity: EntityKind::FactoryRun,
      });
    }
    let stored = StoredFactoryRun::admitted(&admission, intent_digest, audit)?;
    state.factory_runs.insert(run_id, stored);
    Ok(())
  }

  /// Seeds a validated admission and its discovery index for cross-boundary read fixtures.
  pub fn seed_factory_admission(
    &self,
    admission: PublishedFactoryAdmission,
    source_scope: FactoryWorkSourceScope,
    intent_digest: FactoryDigest,
    audit: &crate::MutationAuditContext,
  ) -> Result<(), StoreError> {
    self.seed_factory_admission_with_incoming(admission, source_scope, intent_digest, audit, None)
  }

  /// Seeds an admission with its exact owner-selected incoming payload.
  pub fn seed_factory_admission_with_incoming(
    &self,
    admission: PublishedFactoryAdmission,
    source_scope: FactoryWorkSourceScope,
    intent_digest: FactoryDigest,
    audit: &crate::MutationAuditContext,
    incoming: Option<octacity_server_factory::FlowIncomingData>,
  ) -> Result<(), StoreError> {
    admission.validate()?;
    let mut stored = StoredFactoryRun::admitted(&admission, intent_digest, audit)?;
    if let Some(incoming) = incoming {
      incoming
        .verify(&admission.work, &admission.flow)
        .map_err(|_| StoreError::Unavailable)?;
      stored.insert_initial_incoming(incoming)?;
    }
    let mut state = self.lock()?;
    if state.factory_runs.contains_key(&admission.run.id())
      || state
        .admissions
        .contains_key(&(source_scope.clone(), admission.work.external_identity().clone()))
    {
      return Err(StoreError::Duplicate {
        entity: EntityKind::FactoryRun,
      });
    }
    state.factory_runs.insert(admission.run.id(), stored);
    state.admissions.insert(
      (source_scope.clone(), admission.work.external_identity().clone()),
      StoredAdmission {
        source_scope,
        external_identity: admission.work.external_identity().clone(),
        intent_digest,
        outcome: admission,
      },
    );
    Ok(())
  }

  /// Seeds one exact immutable Repository version for admission tests.
  pub fn seed_repository_version(&self, repository: PublishedRepository) -> Result<(), StoreError> {
    repository
      .definition
      .validate()
      .map_err(|source| StoreError::invalid(StoreOperation::ReadFactoryAdmissionContext, source))?;
    let mut state = self.lock()?;
    if !state.projects.contains(&repository.project_id) {
      return Err(not_found(EntityKind::Project));
    }
    let key = (repository.id, repository.version);
    if state
      .repositories
      .get(&key)
      .is_some_and(|current| current != &repository)
    {
      return Err(StoreError::Conflict {
        entity: EntityKind::Repository,
      });
    }
    state.repositories.insert(key, repository);
    Ok(())
  }

  pub(crate) fn lock(&self) -> Result<MutexGuard<'_, FactoryConfigurationMemoryState>, StoreError> {
    self.state.lock().map_err(|_| StoreError::Unavailable)
  }
}

#[derive(Default)]
pub(crate) struct FactoryConfigurationMemoryState {
  build_environment_reads: usize,
  build_environments: BTreeMap<octacity_server_factory::BuildConfigurationRef, crate::FactoryBuildEnvironment>,
  pub(crate) runtime_settings:
    crate::factory::authoring::testing::factory_runtime_settings_testing::RuntimeSettingsMemoryState,
  pub(crate) role_invocations: BTreeMap<FactoryDigest, crate::RetainedFactoryRoleInvocation>,
  pub(crate) skill_imports: BTreeMap<(ProjectId, ManagementIdempotencyKey), crate::ProjectSkillImportRecord>,
  pub(crate) role_profiles: crate::factory::authoring::testing::factory_role_profile_testing::RoleProfileMemoryState,
  pub(crate) project_text: crate::projects::testing::project_text_input_testing::ProjectTextMemoryState,
  pub(crate) integrations: crate::integrations::testing::integration_connection_testing::IntegrationMemoryState,
  pub(crate) sources: crate::factory::sources::testing::factory_source_testing::SourceMemoryState,
  pub(crate) projects: BTreeSet<ProjectId>,
  pub(crate) choices: BTreeMap<ProjectId, FactoryConfigurationChoices>,
  current_versions: BTreeMap<FactoryConfigurationId, FactoryConfigurationVersion>,
  pub(crate) versions: BTreeMap<(FactoryConfigurationId, FactoryConfigurationVersion), PublishedFactoryConfiguration>,
  configuration_history_unavailable: bool,
  project_policies:
    BTreeMap<(FactoryConfigurationId, FactoryConfigurationVersion), Box<crate::FactoryResolvedConfigurationPolicies>>,
  pub(crate) repositories: BTreeMap<
    (
      octacity_server_domain::RepositoryId,
      octacity_server_domain::RepositoryVersion,
    ),
    PublishedRepository,
  >,
  mutations: BTreeMap<(&'static str, ManagementIdempotencyKey), StoredMutation>,
  admission_mutations: BTreeMap<ManagementIdempotencyKey, StoredAdmission>,
  admissions: BTreeMap<(FactoryWorkSourceScope, ExternalWorkIdentity), StoredAdmission>,
  pub(crate) evidence: BTreeSet<String>,
  pub(crate) audit: BTreeSet<RecordedManagementAuditFact>,
  pub(crate) factory_runs: BTreeMap<octacity_server_factory::FactoryRunId, StoredFactoryRun>,
  pub(crate) review_handoffs: BTreeSet<octacity_server_factory::FactoryRunId>,
  pub(crate) unavailable_factory_snapshots: BTreeSet<octacity_server_factory::FactoryRunId>,
  pub(crate) unavailable_outbox_attempts: BTreeSet<FactoryDigest>,
  pub(crate) removed_outbox_on_settlement: BTreeSet<FactoryDigest>,
  pub(crate) review_publication_checkpoints:
    BTreeMap<(octacity_server_factory::FactoryRunId, FactoryDigest), crate::FactoryReviewPublicationCheckpoint>,
  pub(crate) outbox_write_reservations: BTreeSet<FactoryDigest>,
  pub(crate) factory_actions: BTreeMap<octacity_server_factory::FactoryRunId, crate::FactoryActionProjection>,
  pub(crate) phase_pools: crate::factory::execution::testing::factory_phase_pool_testing::PhasePoolMemoryState,
  pub(crate) factory_run_controls: BTreeMap<(&'static str, ManagementIdempotencyKey), StoredFactoryRunControl>,
}

#[derive(Clone)]
struct StoredMutation {
  intent: FactoryConfigurationMutationIntent,
  outcome: PublishedFactoryConfiguration,
}

impl FactoryConfigurationMemoryState {
  pub(crate) fn has_admission(&self, identity: &FactoryAdmissionIdentity) -> bool {
    self
      .admissions
      .contains_key(&(identity.source_scope.clone(), identity.external_identity.clone()))
  }
}

#[derive(Clone)]
struct StoredAdmission {
  source_scope: FactoryWorkSourceScope,
  external_identity: ExternalWorkIdentity,
  intent_digest: FactoryDigest,
  outcome: PublishedFactoryAdmission,
}

#[async_trait]
impl MutationEvidenceProbe for InMemoryFactoryConfigurationStore {
  async fn mutation_evidence_counts(&self) -> MutationEvidenceCounts {
    let state = self.lock().expect("in-memory Factory Configuration store is available");
    let count = state.evidence.len();
    MutationEvidenceCounts {
      idempotency: count,
      audit: state.audit.len(),
      outbox: count,
    }
  }
}

#[async_trait]
impl ManagementAuditProbe for InMemoryFactoryConfigurationStore {
  async fn management_audit_facts(&self) -> Vec<RecordedManagementAuditFact> {
    self
      .lock()
      .expect("in-memory Factory Configuration store is available")
      .audit
      .iter()
      .cloned()
      .collect()
  }
}

#[async_trait]
impl FactoryConfigurationStore for InMemoryFactoryConfigurationStore {
  fn factory_dependency_source(&self, host: &octacity_server_domain::NetworkHost) -> Option<bool> {
    self.capabilities.as_ref()?.factory_dependency_source(host)
  }

  async fn factory_build_environments(
    &self,
    project: ProjectId,
    builds: &[&octacity_server_factory::BuildConfigurationRef],
  ) -> Result<Vec<Option<crate::FactoryBuildEnvironment>>, StoreError> {
    let mut state = self.lock()?;
    state.build_environment_reads += builds.len();
    Ok(
      builds
        .iter()
        .map(|build| {
          (build.project_id() == project)
            .then(|| state.build_environments.get(*build).cloned())
            .flatten()
        })
        .collect(),
    )
  }

  async fn replay_factory_configuration_mutation(
    &self,
    request: ManagementMutation<ReplayFactoryConfigurationMutation>,
  ) -> Result<Option<FactoryConfigurationMutationOutcome>, StoreError> {
    let (request, audit) = request.into_parts();
    let scope = mutation_scope(&request.intent);
    let idempotency = audit.scoped_idempotency_key(&request.idempotency_key);
    let state = self.lock()?;
    replay(&state, scope, &idempotency, &request.intent)
  }

  async fn factory_configuration_availability(
    &self,
    project_id: ProjectId,
  ) -> Result<FactoryConfigurationAvailability, StoreError> {
    let installed = self.factory_configuration_installation(project_id).await?;
    let settings = self
      .lock()?
      .runtime_settings
      .current(project_id)
      .cloned()
      .collect::<Vec<_>>();
    crate::configured_factory_catalog(installed, settings).map_err(|_| StoreError::Unavailable)
  }

  async fn factory_configuration_installation(
    &self,
    project_id: ProjectId,
  ) -> Result<FactoryConfigurationAvailability, StoreError> {
    {
      let state = self.lock()?;
      if !state.projects.contains(&project_id) {
        return Err(not_found(EntityKind::Project));
      }
    }
    let mut availability = if let Some(source) = &self.capabilities {
      source.availability(project_id).await?
    } else {
      self.lock()?.choices.get(&project_id).cloned().map_or(
        FactoryConfigurationAvailability::Disabled,
        FactoryConfigurationAvailability::Available,
      )
    };
    if let FactoryConfigurationAvailability::Available(choices) = &mut availability {
      self.lock()?.role_profiles.exclude_deleted(choices);
    }
    Ok(availability)
  }

  async fn refresh_factory_role_models(
    &self,
    project: ProjectId,
    alias: &octacity_server_factory::FactoryKey,
  ) -> Result<(), StoreError> {
    if !self.lock()?.projects.contains(&project) {
      return Err(not_found(EntityKind::Project));
    }
    self
      .capabilities
      .as_ref()
      .ok_or(StoreError::Unavailable)?
      .refresh_role_models(project, alias)
      .await
  }

  async fn create_factory_configuration(
    &self,
    request: ManagementMutation<CreateFactoryConfiguration>,
  ) -> Result<FactoryConfigurationMutationOutcome, StoreError> {
    let (request, audit) = request.into_parts();
    let scope = "create-factory-configuration";
    let idempotency = audit.scoped_idempotency_key(&request.idempotency_key);
    request.validate_publication()?;
    let reference = request.configuration.reference();
    let id = reference.id();
    let project_id = reference.project_id();
    let version = reference.version();
    let mut state = self.lock()?;
    if let Some(outcome) = replay(&state, scope, &idempotency, &request.intent)? {
      return Ok(outcome);
    }
    if !state.projects.contains(&project_id) {
      return Err(not_found(EntityKind::Project));
    }
    if !state.choices.contains_key(&project_id) {
      return Err(StoreError::Unavailable);
    }
    if version != FactoryConfigurationVersion::INITIAL || state.current_versions.contains_key(&id) {
      return Err(conflict());
    }
    let published = PublishedFactoryConfiguration {
      configuration: request.configuration,
      published_at: request.published_at,
    };
    state.current_versions.insert(id, version);
    state.versions.insert((id, version), published.clone());
    record(
      &mut state,
      scope,
      idempotency,
      request.intent,
      published.clone(),
      recorded_management_audit(
        &audit,
        StoreOperation::CreateFactoryConfiguration,
        EntityKind::FactoryConfiguration,
        id,
      ),
    );
    Ok(FactoryConfigurationMutationOutcome {
      disposition: MutationDisposition::Applied,
      configuration: published,
    })
  }

  async fn replace_factory_configuration(
    &self,
    request: ManagementMutation<ReplaceFactoryConfiguration>,
  ) -> Result<FactoryConfigurationMutationOutcome, ReplaceFactoryConfigurationError> {
    let (request, audit) = request.into_parts();
    let scope = "replace-factory-configuration";
    let idempotency = audit.scoped_idempotency_key(&request.idempotency_key);
    request.validate_publication()?;
    let reference = request.configuration.reference();
    let id = reference.id();
    let project_id = reference.project_id();
    let version = reference.version();
    let mut state = self.lock()?;
    if let Some(outcome) = replay(&state, scope, &idempotency, &request.intent)? {
      return Ok(outcome);
    }
    if !state.choices.contains_key(&project_id) {
      return Err(StoreError::Unavailable.into());
    }
    let current_version = state
      .current_versions
      .get(&id)
      .copied()
      .ok_or_else(|| ReplaceFactoryConfigurationError::Store(not_found(EntityKind::FactoryConfiguration)))?;
    if current_version != request.expected_current_version {
      return Err(ReplaceFactoryConfigurationError::PreconditionFailed);
    }
    let current = state
      .versions
      .get(&(id, current_version))
      .ok_or(StoreError::Unavailable)?;
    if current.configuration.reference().project_id() != project_id || request.published_at < current.published_at {
      return Err(conflict().into());
    }
    let expected_next = current_version
      .get()
      .checked_add(1)
      .and_then(|value| FactoryConfigurationVersion::new(value).ok())
      .ok_or(StoreError::Unavailable)?;
    if version != expected_next {
      return Err(conflict().into());
    }
    let published = PublishedFactoryConfiguration {
      configuration: request.configuration,
      published_at: request.published_at,
    };
    state.current_versions.insert(id, version);
    state.versions.insert((id, version), published.clone());
    record(
      &mut state,
      scope,
      idempotency,
      request.intent,
      published.clone(),
      recorded_management_audit(
        &audit,
        StoreOperation::ReplaceFactoryConfiguration,
        EntityKind::FactoryConfiguration,
        id,
      ),
    );
    Ok(FactoryConfigurationMutationOutcome {
      disposition: MutationDisposition::Applied,
      configuration: published,
    })
  }

  async fn factory_configuration_version(
    &self,
    id: FactoryConfigurationId,
    version: FactoryConfigurationVersion,
  ) -> Result<PublishedFactoryConfiguration, StoreError> {
    let state = self.lock()?;
    if state.configuration_history_unavailable {
      return Err(StoreError::Unavailable);
    }
    state
      .versions
      .get(&(id, version))
      .cloned()
      .ok_or_else(|| not_found(EntityKind::FactoryConfiguration))
  }

  async fn current_factory_configuration(
    &self,
    id: FactoryConfigurationId,
  ) -> Result<PublishedFactoryConfiguration, StoreError> {
    let state = self.lock()?;
    let version = state
      .current_versions
      .get(&id)
      .copied()
      .ok_or_else(|| not_found(EntityKind::FactoryConfiguration))?;
    state
      .versions
      .get(&(id, version))
      .cloned()
      .ok_or(StoreError::Unavailable)
  }

  async fn current_factory_configuration_version(
    &self,
    project: ProjectId,
    id: FactoryConfigurationId,
  ) -> Result<Option<FactoryConfigurationVersion>, StoreError> {
    let state = self.lock()?;
    Ok(state.current_versions.get(&id).copied().filter(|version| {
      state
        .versions
        .get(&(id, *version))
        .is_some_and(|publication| publication.configuration.reference().project_id() == project)
    }))
  }
}

#[async_trait]
impl FactoryAdmissionStore for InMemoryFactoryConfigurationStore {
  async fn recover_factory_admission(
    &self,
    identity: &FactoryAdmissionIdentity,
  ) -> Result<Option<PublishedFactoryAdmission>, StoreError> {
    let state = self.lock()?;
    Ok(
      state
        .admissions
        .get(&(identity.source_scope.clone(), identity.external_identity.clone()))
        .map(|stored| stored.outcome.clone()),
    )
  }

  async fn replay_factory_admission(
    &self,
    probe: &FactoryAdmissionProbe,
  ) -> Result<Option<FactoryAdmissionMutationOutcome>, StoreError> {
    let state = self.lock()?;
    replay_admission(&state, probe)
  }

  async fn factory_admission_context(
    &self,
    request: ReadFactoryAdmissionContext,
  ) -> Result<FactoryAdmissionContext, StoreError> {
    let state = self.lock()?;
    if !state.projects.contains(&request.project_id) {
      return Err(not_found(EntityKind::Project));
    }
    let configuration = state
      .versions
      .get(&(request.configuration_id, request.configuration_version))
      .filter(|published| published.configuration.reference().project_id() == request.project_id)
      .cloned()
      .ok_or_else(|| not_found(EntityKind::FactoryConfiguration))?;
    let repository = match (request.repository_id, request.repository_version) {
      (Some(id), Some(version)) => Some(
        state
          .repositories
          .get(&(id, version))
          .filter(|published| published.project_id == request.project_id)
          .cloned()
          .ok_or_else(|| not_found(EntityKind::Repository))?,
      ),
      (None, None) => None,
      _ => return Err(conflict()),
    };
    Ok(FactoryAdmissionContext {
      project_policies: state
        .project_policies
        .get(&(request.configuration_id, request.configuration_version))
        .cloned()
        .ok_or(crate::FactoryPolicyPrerequisite::LaunchUnmapped),
      configuration,
      repository,
    })
  }

  async fn admit_factory_work(
    &self,
    request: ManagementMutation<AdmitFactoryWork>,
  ) -> Result<FactoryAdmissionMutationOutcome, StoreError> {
    admit_factory_work_locked(&mut *self.lock()?, request)
  }
}

#[async_trait]
impl FactoryDiscoveryStore for InMemoryFactoryConfigurationStore {
  async fn list_phase_ready_entries(
    &self,
    request: crate::ListPhaseReadyEntries,
  ) -> Result<crate::PhaseReadyPage, StoreError> {
    let state = self.lock()?;
    if request.visibility().kind() == ReadVisibilityKind::None {
      return Ok(crate::PhaseReadyPage::default());
    }
    let visible = state
      .phase_pools
      .entries
      .values()
      .filter(|entry| request.visibility().allows(&entry.input.run_id))
      .filter(|entry| {
        request.project_id().is_none_or(|project| project == entry.project_id)
          && entry.policy_digest == request.policy()
      })
      .filter(|entry| {
        !state.phase_pools.selections.values().any(|selected| {
          selected.entry.input.run_id == entry.input.run_id
            && selected.entry.input.flow_run_id == entry.input.flow_run_id
            && selected.entry.input.cycle_id == entry.input.cycle_id
            && selected.entry.input.node == entry.input.node
            && selected.entry.input.generation == entry.input.generation
        })
      })
      .collect::<Vec<_>>();
    if visible.is_empty() {
      return Ok(crate::PhaseReadyPage::default());
    }
    let policy = state
      .phase_pools
      .policies
      .get(&request.policy())
      .ok_or(StoreError::Unavailable)?;
    let mut items = vec![];
    for entry in visible {
      let snapshot = state
        .factory_runs
        .get(&entry.input.run_id)
        .ok_or(StoreError::Unavailable)?
        .snapshot()?;
      if crate::derive_phase_pool_entry(policy, entry.input.clone(), &snapshot).is_ok_and(|current| current == *entry) {
        items.push(entry.clone());
      }
    }
    let total = items.len() as u64;
    items.retain(|entry| {
      request
        .after()
        .is_none_or(|after| crate::PhaseReadyPagePosition::of(policy, entry) > *after)
    });
    items.sort_by_key(|entry| crate::PhaseReadyPagePosition::of(policy, entry));
    let more = items.len() > usize::from(request.limit());
    items.truncate(usize::from(request.limit()));
    let next_cursor = more
      .then(|| {
        items
          .last()
          .map(|entry| crate::PhaseReadyPagePosition::of(policy, entry))
      })
      .flatten();
    Ok(crate::PhaseReadyPage {
      total,
      items,
      next_cursor,
    })
  }

  async fn list_project_factory_configurations(
    &self,
    request: ListProjectFactoryConfigurations,
  ) -> Result<CurrentFactoryConfigurationPage, StoreError> {
    let state = self.lock()?;
    if request.visibility().kind() == ReadVisibilityKind::None {
      return Ok(CurrentFactoryConfigurationPage {
        total: 0,
        items: Vec::new(),
        next_cursor: None,
      });
    }
    if !state.projects.contains(&request.project_id()) {
      return Err(not_found(EntityKind::Project));
    }
    let mut items = state
      .current_versions
      .iter()
      .filter(|(id, _)| request.visibility().allows(id))
      .filter_map(|(id, version)| {
        let current = state.versions.get(&(*id, *version))?;
        (current.configuration.reference().project_id() == request.project_id()).then(|| {
          let created_at = state
            .versions
            .get(&(*id, FactoryConfigurationVersion::INITIAL))
            .map_or(current.published_at, |initial| initial.published_at);
          CurrentFactoryConfigurationSummary {
            id: *id,
            project_id: request.project_id(),
            version: *version,
            enabled: current.configuration.is_enabled(),
            flow_name: {
              let closure = &current.configuration.flow().closure;
              closure
                .definition(closure.root())
                .and_then(|root| root.name())
                .map(|name| name.as_str().to_owned())
            },
            created_at,
            published_at: current.published_at,
          }
        })
      })
      .collect::<Vec<_>>();
    let total = u64::try_from(items.len()).map_err(|_| StoreError::Unavailable)?;
    items.retain(|summary| request.after().is_none_or(|after| summary.page_position() < after));
    items.sort_unstable_by_key(|summary| Reverse(summary.page_position()));
    items.truncate(usize::from(request.limit().get()).saturating_add(1));
    let next_cursor = finish_bounded_page(
      &mut items,
      request.limit(),
      CurrentFactoryConfigurationSummary::page_position,
    );
    Ok(CurrentFactoryConfigurationPage {
      total,
      items,
      next_cursor,
    })
  }

  async fn list_factory_runs(&self, request: ListFactoryRuns) -> Result<FactoryRunPage, StoreError> {
    let state = self.lock()?;
    if request.visibility().kind() == ReadVisibilityKind::None {
      return Ok(FactoryRunPage {
        total: 0,
        items: Vec::new(),
        next_cursor: None,
      });
    }
    if request
      .project_id()
      .is_some_and(|project_id| !state.projects.contains(&project_id))
    {
      return Err(not_found(EntityKind::Project));
    }
    let mut items = state
      .factory_runs
      .values()
      .filter(|stored| request.visibility().allows(&stored.run().id()))
      .filter_map(|stored| factory_run_summary(&state, stored).transpose())
      .collect::<Result<Vec<_>, _>>()?;
    let filter = request.filter();
    items.retain(|summary| {
      request.project_id().is_none_or(|id| summary.project_id == id)
        && filter.configuration_id.is_none_or(|id| summary.configuration_id == id)
        && filter.source.as_ref().is_none_or(|source| &summary.source == source)
        && filter.state.is_none_or(|state| summary.state == state)
        && filter.decision.is_none_or(|outcome| {
          summary
            .diagnostics
            .latest_decision
            .as_ref()
            .is_some_and(|decision| decision.outcome == outcome)
        })
        && filter.delivery_state.is_none_or(|state| {
          summary
            .diagnostics
            .delivery
            .as_ref()
            .is_some_and(|delivery| delivery.state == state)
        })
        && filter.admitted_from.is_none_or(|from| summary.admitted_at >= from)
        && filter.admitted_before.is_none_or(|before| summary.admitted_at < before)
    });
    let total = u64::try_from(items.len()).map_err(|_| StoreError::Unavailable)?;
    items.retain(|summary| request.after().is_none_or(|after| summary.page_position() < after));
    items.sort_unstable_by_key(|summary| Reverse(summary.page_position()));
    items.truncate(usize::from(request.limit().get()).saturating_add(1));
    let next_cursor = finish_bounded_page(&mut items, request.limit(), FactoryRunSummary::page_position);
    Ok(FactoryRunPage {
      total,
      items,
      next_cursor,
    })
  }

  async fn factory_run_summary(
    &self,
    run_id: octacity_server_factory::FactoryRunId,
    visibility: FactoryRunListVisibility,
  ) -> Result<FactoryRunSummary, StoreError> {
    if !visibility.allows(&run_id) {
      return Err(not_found(EntityKind::FactoryRun));
    }
    let state = self.lock()?;
    let stored = state
      .factory_runs
      .get(&run_id)
      .ok_or_else(|| not_found(EntityKind::FactoryRun))?;
    factory_run_summary(&state, stored)?.ok_or_else(|| not_found(EntityKind::FactoryRun))
  }
}

fn factory_run_summary(
  state: &FactoryConfigurationMemoryState,
  stored: &StoredFactoryRun,
) -> Result<Option<FactoryRunSummary>, StoreError> {
  let work = stored.work();
  let Some(admission) = state
    .admissions
    .values()
    .find(|admission| admission.outcome.work.id() == work.id())
  else {
    return Ok(None);
  };
  let run = stored.run();
  Ok(Some(FactoryRunSummary {
    issue_association: None,
    diagnostics: crate::FactoryRunSummaryDiagnostics::from_snapshot(&stored.snapshot()?)?,
    id: run.id(),
    project_id: run.subject().project_id(),
    work_id: work.id(),
    configuration_id: run.configuration().id(),
    configuration_version: run.configuration().version(),
    source: admission.source_scope.source.clone(),
    external_identity: work.external_identity().clone(),
    state: run.state(),
    version: run.version(),
    admitted_at: stored.admitted_at(),
    updated_at: stored.updated_at()?,
  }))
}

pub(crate) fn replay_admission(
  state: &FactoryConfigurationMemoryState,
  probe: &FactoryAdmissionProbe,
) -> Result<Option<FactoryAdmissionMutationOutcome>, StoreError> {
  let idempotency =
    ManagementIdempotencyKey::new(probe.source_scope.security_scope.clone(), probe.idempotency_key.clone());
  let stored = state.admission_mutations.get(&idempotency).or_else(|| {
    state
      .admissions
      .get(&(probe.source_scope.clone(), probe.external_identity.clone()))
  });
  let Some(stored) = stored else {
    return Ok(None);
  };
  if stored.source_scope != probe.source_scope
    || stored.external_identity != probe.external_identity
    || stored.intent_digest != probe.intent_digest
  {
    return Err(StoreError::Conflict {
      entity: EntityKind::FactoryRun,
    });
  }
  Ok(Some(FactoryAdmissionMutationOutcome {
    disposition: MutationDisposition::Replayed,
    admission: stored.outcome.clone(),
  }))
}

fn replay(
  state: &FactoryConfigurationMemoryState,
  scope: &'static str,
  key: &ManagementIdempotencyKey,
  intent: &FactoryConfigurationMutationIntent,
) -> Result<Option<FactoryConfigurationMutationOutcome>, StoreError> {
  let Some(stored) = state.mutations.get(&(scope, key.clone())) else {
    return Ok(None);
  };
  if &stored.intent != intent {
    return Err(conflict());
  }
  Ok(Some(FactoryConfigurationMutationOutcome {
    disposition: MutationDisposition::Replayed,
    configuration: stored.outcome.clone(),
  }))
}

fn record(
  state: &mut FactoryConfigurationMemoryState,
  scope: &'static str,
  key: ManagementIdempotencyKey,
  intent: FactoryConfigurationMutationIntent,
  outcome: PublishedFactoryConfiguration,
  audit: RecordedManagementAuditFact,
) {
  let evidence = format!("{scope}:{}", key.caller_key().as_str());
  state.mutations.insert((scope, key), StoredMutation { intent, outcome });
  state.evidence.insert(evidence);
  state.audit.insert(audit);
}

fn mutation_scope(intent: &FactoryConfigurationMutationIntent) -> &'static str {
  match intent {
    FactoryConfigurationMutationIntent::Create { .. } => "create-factory-configuration",
    FactoryConfigurationMutationIntent::Replace { .. } => "replace-factory-configuration",
  }
}

fn not_found(entity: EntityKind) -> StoreError {
  StoreError::NotFound { entity }
}

fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::FactoryConfiguration,
  }
}

pub(crate) fn admit_factory_work_locked(
  state: &mut FactoryConfigurationMemoryState,
  request: ManagementMutation<AdmitFactoryWork>,
) -> Result<FactoryAdmissionMutationOutcome, StoreError> {
  let (request, audit) = request.into_parts();
  request.validate(audit.security_scope())?;
  let idempotency = audit.scoped_idempotency_key(&request.probe.idempotency_key);
  if let Some(outcome) = replay_admission(state, &request.probe)? {
    return Ok(outcome);
  }
  let configuration = state
    .versions
    .get(&(
      request.work.configuration().id(),
      request.work.configuration().version(),
    ))
    .ok_or_else(|| not_found(EntityKind::FactoryConfiguration))?;
  if let (Ok(subject), Some(version)) = (request.work.subject().repository(), request.repository_version) {
    let repository = state
      .repositories
      .get(&(subject.repository_id(), version))
      .ok_or_else(|| not_found(EntityKind::Repository))?;
    if repository.project_id != request.work.subject().project_id() {
      return Err(conflict());
    }
  }
  if !configuration.configuration.is_enabled()
    || configuration.configuration.reference() != request.work.configuration()
  {
    return Err(StoreError::invalid(
      StoreOperation::AdmitFactoryWork,
      crate::StoreInputError::InvalidFactoryAdmission,
    ));
  }
  request.validate_configuration(&configuration.configuration)?;
  request.validate_access_profile(
    state
      .project_policies
      .get(&(
        request.work.configuration().id(),
        request.work.configuration().version(),
      ))
      .map(|policies| policies.access_profile.reference()),
  )?;
  let active_runs = state
    .factory_runs
    .values()
    .filter(|stored| stored.run().configuration() == request.work.configuration() && stored.run().state().is_active())
    .count();
  if active_runs >= configuration.configuration.wip_limits().max_active_runs() as usize {
    return Err(StoreError::FactoryRunLimitReached {
      active_runs: active_runs as u64,
      max_active_runs: configuration.configuration.wip_limits().max_active_runs(),
    });
  }
  let outcome = PublishedFactoryAdmission {
    work: request.work,
    run: request.run,
    flow: request.flow,
    admitted_at: request.admitted_at,
  };
  if state.factory_runs.contains_key(&outcome.run.id()) {
    return Err(StoreError::Duplicate {
      entity: EntityKind::FactoryRun,
    });
  }
  let mut stored_run = StoredFactoryRun::admitted(&outcome, request.probe.intent_digest, &audit)?;
  if let Some(incoming) = request.incoming {
    stored_run.insert_initial_incoming(incoming)?;
  }
  let stored = StoredAdmission {
    source_scope: request.probe.source_scope.clone(),
    external_identity: request.probe.external_identity.clone(),
    intent_digest: request.probe.intent_digest,
    outcome: outcome.clone(),
  };
  state.admission_mutations.insert(idempotency.clone(), stored.clone());
  state
    .admissions
    .insert((request.probe.source_scope, request.probe.external_identity), stored);
  state.factory_runs.insert(outcome.run.id(), stored_run);
  state
    .evidence
    .insert(format!("admit-factory-work:{}", idempotency.caller_key().as_str()));
  state.audit.insert(recorded_management_audit(
    &audit,
    StoreOperation::AdmitFactoryWork,
    EntityKind::FactoryRun,
    outcome.run.id(),
  ));
  Ok(FactoryAdmissionMutationOutcome {
    disposition: MutationDisposition::Applied,
    admission: outcome,
  })
}
/// Read partition from the authoritative admission, without reading a private Source snapshot.
pub(crate) fn source_admission_partition(
  state: &FactoryConfigurationMemoryState,
  work: octacity_server_factory::WorkEnvelopeId,
) -> Option<FactoryDigest> {
  state
    .admissions
    .values()
    .find(|a| a.outcome.work.id() == work)
    .map(|a| crate::source_security_partition(&a.source_scope.security_scope))
}
