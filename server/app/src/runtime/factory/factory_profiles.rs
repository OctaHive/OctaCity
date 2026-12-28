//! Native composition of exact installed profiles and Project-scoped choices.
use crate::runtime::factory::*;
use async_trait::async_trait;
use octacity_server_application::*;
use octacity_server_domain::ProjectId;
use octacity_server_factory::{
  DecisionSignalProvider, DecisionSignalPurpose, FactoryChoiceKind, FactoryConfigurationChoices, FactoryKey,
  FlowNodeKind, PermissionCategory,
};
use octacity_server_store::{FactoryConfigurationAvailability, StoreError};
use octacity_server_store_postgres::FactoryCapabilitySource;
use std::sync::Arc;

/// One installed provider with exact routing operations and independent authority.
#[derive(Clone)]
pub struct FactoryRuntimeSignalProfile {
  /// Credential-resolved provider selected by the trusted deployment.
  pub provider: Arc<dyn DecisionSignalProvider>,
  /// Bounded Project-owned actions; logical node names never select them.
  pub bindings: Vec<FactoryDecisionSignalNodeBinding>,
}
/// Deployment-owned catalog; contains no Flow or stage routing rules.
#[derive(Clone)]
pub struct FactoryRuntimeProfileCatalog {
  /// Exact selectable references, scoped independently for each Project.
  pub projects: Vec<(ProjectId, FactoryConfigurationChoices)>,
  /// Qualified ordinary Build compilers and retained output verification profiles.
  pub codex: Vec<FactoryCodexBuildProfile>,
  /// Separate installed routing providers; tool-risk uses its own authorization seam.
  pub signals: Vec<FactoryRuntimeSignalProfile>,
  /// Separate pre-dispatch policies using the same installed connector registry.
  pub profile_selectors: Vec<FactoryProfileSelector>,
  /// Exact workload-bound tool-risk connectors; credentials stay server-owned.
  pub tool_risk: Vec<FactoryToolRiskNodeProfile>,
  /// Exact installed review policies, executed against the native fenced journal.
  pub review_planning: Vec<(
    octacity_server_factory::ImmutableReference,
    FactoryReviewPlanningProfile,
  )>,
  /// Other qualified technical executors, including trusted delivery and promotion.
  pub executors: Vec<FactoryNodeExecutorBinding>,
}
/// Installs native journals, selected Artifact context and ordinary Build ports.
/// Dependencies are not probed here; the scoped readiness monitor owns availability.
pub struct FactoryProfileRuntimeInstaller {
  catalog: FactoryRuntimeProfileCatalog,
  readiness: Arc<dyn FactoryRuntimeReadiness>,
  outbox: Vec<Arc<dyn FactoryOutboxDispatcher>>,
  work_sources: Option<Arc<dyn crate::runtime::FactorySourceRuntime>>,
  model_discovery: std::collections::BTreeMap<
    (ProjectId, FactoryKey),
    crate::runtime::factory::factory_model_catalog::PluginModelDiscovery,
  >,
}
impl FactoryProfileRuntimeInstaller {
  pub(in crate::runtime) fn with_model_discovery(
    mut self,
    sources: std::collections::BTreeMap<
      (ProjectId, FactoryKey),
      crate::runtime::factory::factory_model_catalog::PluginModelDiscovery,
    >,
  ) -> Self {
    self.model_discovery = sources;
    self
  }
  /// Enables independent Source polling; availability never gates manual Factory admission.
  pub fn with_work_sources(mut self, worker: Arc<dyn crate::runtime::FactorySourceRuntime>) -> Self {
    self.work_sources = Some(worker);
    self
  }
  /// Rejects ambiguous Projects, foreign Build choices and profiles missing
  /// their exact Project-owned Build choice before I/O.
  pub fn new(
    catalog: FactoryRuntimeProfileCatalog,
    readiness: Arc<dyn FactoryRuntimeReadiness>,
    outbox: Vec<Arc<dyn FactoryOutboxDispatcher>>,
  ) -> Result<Self, FactoryRuntimeInstallationError> {
    catalog.validate(outbox.len())?;
    Ok(Self {
      catalog,
      readiness,
      outbox,
      work_sources: None,
      model_discovery: Default::default(),
    })
  }
}
impl FactoryRuntimeProfileCatalog {
  pub(in crate::runtime) fn validate(&self, outbox_count: usize) -> Result<(), FactoryRuntimeInstallationError> {
    let catalog = self;
    use FactoryRuntimeInstallationError::Invalid;
    if catalog.projects.is_empty()
      || catalog.projects.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog.codex.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog.signals.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog.profile_selectors.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog.tool_risk.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog.review_planning.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog.executors.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || outbox_count > MAX_FACTORY_EXECUTOR_BINDINGS
      || catalog
        .signals
        .iter()
        .any(|profile| profile.bindings.len() > MAX_FACTORY_EXECUTOR_BINDINGS)
    {
      return Err(Invalid);
    }
    for (index, (project, choices)) in catalog.projects.iter().enumerate() {
      if catalog.projects[..index]
        .iter()
        .any(|(previous, _)| previous == project)
        || choices
          .entries()
          .build_configurations
          .iter()
          .any(|(_, config)| config.project_id() != *project)
      {
        return Err(Invalid);
      }
    }
    for profile in &catalog.codex {
      if !catalog.projects.iter().any(|(project, choices)| {
        *project == profile.build_configuration.project_id()
          && choices
            .entries()
            .build_configurations
            .iter()
            .any(|(_, config)| config == &profile.build_configuration)
      }) {
        return Err(Invalid);
      }
    }
    if catalog
      .signals
      .iter()
      .flat_map(|profile| &profile.bindings)
      .any(|binding| {
        !catalog
          .projects
          .iter()
          .any(|(project, _)| *project == binding.project_id)
      })
    {
      return Err(Invalid);
    }
    for profile in &catalog.profile_selectors {
      profile.validate().map_err(|_| Invalid)?;
      if !catalog
        .projects
        .iter()
        .any(|(project, _)| *project == profile.project_id)
      {
        return Err(Invalid);
      }
    }
    if catalog.tool_risk.iter().any(|profile| {
      !catalog.projects.iter().any(|(project, choices)| {
        *project == profile.binding.project_id
          && choices
            .entries()
            .build_configurations
            .iter()
            .any(|(_, config)| config == &profile.build_configuration)
      })
    }) {
      return Err(Invalid);
    }
    if catalog.review_planning.iter().any(|(identity, profile)| {
      !profile.digest().is_ok_and(|digest| identity.digest() == digest)
        || profile.criterion_packs.iter().any(|pack| {
          !catalog
            .projects
            .iter()
            .any(|(project, _)| *project == pack.project_id())
        })
    }) {
      return Err(Invalid);
    }
    Ok(())
  }
}
struct ProjectCatalog {
  projects: tokio::sync::RwLock<Vec<(ProjectId, FactoryConfigurationChoices)>>,
  dependency_fetcher: Option<Arc<dyn octacity_server_application::FactoryDependencyFetcher>>,
  discovery: std::collections::BTreeMap<
    (ProjectId, FactoryKey),
    crate::runtime::factory::factory_model_catalog::PluginModelDiscovery,
  >,
}

#[async_trait]
impl FactoryCapabilitySource for ProjectCatalog {
  fn factory_dependency_source(&self, host: &octacity_server_domain::NetworkHost) -> Option<bool> {
    self.dependency_fetcher.as_ref().map(|fetcher| fetcher.allows(host))
  }

  async fn availability(&self, project: ProjectId) -> Result<FactoryConfigurationAvailability, StoreError> {
    Ok(
      self
        .projects
        .read()
        .await
        .iter()
        .find(|(owner, _)| *owner == project)
        .map_or(FactoryConfigurationAvailability::Disabled, |(_, choices)| {
          FactoryConfigurationAvailability::Available(choices.clone())
        }),
    )
  }
  async fn refresh_role_models(&self, project: ProjectId, alias: &FactoryKey) -> Result<(), StoreError> {
    let source = self
      .discovery
      .get(&(project, alias.clone()))
      .ok_or(StoreError::Unavailable)?;
    // Serialize only this source through replacement, without an unbounded queue
    // or delaying refreshes for other installed capabilities.
    let _refresh = source.refresh.try_lock().map_err(|_| StoreError::Unavailable)?;
    let (catalog, parameters) = source.discover().await?;
    let mut projects = self.projects.write().await;
    let (_, choices) = projects
      .iter_mut()
      .find(|(id, _)| *id == project)
      .ok_or(StoreError::Unavailable)?;
    let mut cap = choices
      .role_profile_capabilities()
      .get(alias)
      .cloned()
      .ok_or(StoreError::Unavailable)?;
    if !catalog.available && cap.model_catalog.as_ref().is_some_and(|old| old.available) {
      return Err(StoreError::Unavailable);
    }
    cap.model_catalog = Some(catalog);
    cap.parameters = parameters;
    *choices = choices
      .clone()
      .with_role_profile_capability(alias.clone(), cap)
      .map_err(|_| StoreError::Unavailable)?;
    Ok(())
  }
}
#[async_trait]
impl FactoryRuntimeInstaller for FactoryProfileRuntimeInstaller {
  async fn install(
    &self,
    resources: FactoryRuntimeResources,
  ) -> Result<FactoryRuntimeInstallation, FactoryRuntimeInstallationError> {
    let mut projects = self.catalog.projects.clone();
    for profile in &self.catalog.codex {
      install_pipeline_contract(&mut projects, profile.pipeline_contract());
    }
    for (project, choices) in &mut projects {
      for entry in choices.entries().references {
        if entry.kind != FactoryChoiceKind::DecisionSignalPolicy {
          continue;
        }
        let mut bindings = self
          .catalog
          .signals
          .iter()
          .flat_map(|profile| &profile.bindings)
          .filter(|binding| binding.project_id == *project && binding.plan.profile.policy() == &entry.reference);
        let Some(binding) = bindings.next() else {
          continue;
        };
        let mut metadata = choices
          .choice_metadata(entry.kind, &entry.alias)
          .cloned()
          .unwrap_or_default();
        // Retained exact bindings remain executable; their order cannot choose a new contract.
        if bindings.next().is_some() {
          metadata.decision_signal = None;
        } else {
          if !metadata.node_kinds.contains(&FlowNodeKind::DecisionSignal) {
            metadata.node_kinds.push(FlowNodeKind::DecisionSignal);
          }
          if !metadata.signal_purposes.contains(&DecisionSignalPurpose::Routing) {
            metadata.signal_purposes.push(DecisionSignalPurpose::Routing);
          }
          metadata.enforcement = PermissionCategory::ALL
            .into_iter()
            .filter(|category| binding.local_permissions.can_enforce(*category))
            .collect();
          metadata.permission_declarations = Some(binding.project_permissions.clone());
          metadata.decision_signal = Some(binding.authoring_contract());
        }
        *choices = choices
          .clone()
          .with_choice_metadata(entry.kind, entry.alias, metadata)
          .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
      }
    }
    for selector in &self.catalog.profile_selectors {
      for (project, choices) in &mut projects {
        if *project != selector.project_id {
          continue;
        }
        for entry in choices.entries().references {
          if entry.kind == FactoryChoiceKind::DecisionSignalPolicy && entry.reference == selector.selection_policy {
            let mut metadata = choices
              .choice_metadata(entry.kind, &entry.alias)
              .cloned()
              .unwrap_or_default();
            let installed = selector
              .choice_metadata()
              .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
            metadata.node_kinds.extend(installed.node_kinds);
            metadata.signal_purposes.extend(installed.signal_purposes);
            metadata.profile_selection = installed.profile_selection;
            *choices = choices
              .clone()
              .with_choice_metadata(entry.kind, entry.alias, metadata)
              .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
          }
        }
      }
    }
    let capabilities = Arc::new(ProjectCatalog {
      projects: tokio::sync::RwLock::new(projects),
      discovery: self.model_discovery.clone(),
      dependency_fetcher: resources.dependency_fetcher.clone(),
    });
    // Executors must consult the same installed authority as management reads.
    // The input resource store predates this installation and deliberately has
    // no capability catalog; retaining it would reject every authenticated MCP.
    let resources = FactoryRuntimeResources {
      runs: Arc::new(
        resources
          .runs
          .as_ref()
          .clone()
          .with_factory_capability_source(capabilities.clone()),
      ),
      ..resources
    };
    let mut executors = self.catalog.executors.clone();
    for (identity, profile) in &self.catalog.review_planning {
      let action = FactoryReviewPlanningAction::new(
        identity.clone(),
        resources.runs.clone(),
        profile.clone(),
        Arc::new(SystemFactoryExecutionClock),
      );
      executors.push((
        octacity_server_factory::FlowNodeKind::TrustedAction,
        octacity_server_factory::NodeExecutionIdentity::External(identity.clone()),
        Arc::new(FactoryFlowActionAdapter::new(Arc::new(action))),
      ));
    }
    let mut remaining = self.catalog.codex.clone();
    while let Some(first) = remaining.pop() {
      let mut profiles = vec![first];
      let mut index = 0;
      while index < remaining.len() {
        if remaining[index].toolchain.executable == profiles[0].toolchain.executable {
          profiles.push(remaining.remove(index));
        } else {
          index += 1;
        }
      }
      executors.push(resources.codex_executor(profiles)?);
    }
    let mut remaining = self
      .catalog
      .signals
      .iter()
      .flat_map(|profile| {
        profile.bindings.iter().map(|binding| FactoryDecisionSignalNodeProfile {
          provider: profile.provider.clone(),
          binding: binding.clone(),
        })
      })
      .collect::<Vec<_>>();
    while let Some(first) = remaining.pop() {
      let mut profiles = vec![first];
      let mut index = 0;
      while index < remaining.len() {
        if remaining[index].binding.action.plugin() == profiles[0].binding.action.plugin() {
          profiles.push(remaining.remove(index));
        } else {
          index += 1;
        }
      }
      executors.push(resources.decision_signal_executor(profiles)?);
    }
    FactoryNodeExecutorRegistry::new(executors.clone()).map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    let tool_authorizer = if self.catalog.tool_risk.is_empty() {
      None
    } else {
      Some(resources.tool_risk_authorizer(self.catalog.tool_risk.clone())?)
    };
    let reader = resources.retained_artifact_reader();
    let profile_selectors = if self.catalog.profile_selectors.is_empty() {
      None
    } else {
      Some(resources.profile_selectors(self.catalog.profile_selectors.clone())?)
    };
    // Advisory model discovery belongs to explicit refresh. Waiting here could consume
    // the installation deadline and discard otherwise usable authoring/execution capabilities.
    Ok(FactoryRuntimeInstallation {
      capabilities,
      executors,
      inputs: Arc::new(FactoryIssueInputs::new(
        resources.runs.clone(),
        resources.runs.clone(),
        Arc::new(FactoryArtifactFlowInputs::new(
          reader,
          Arc::new(SystemFactoryExecutionClock),
        )),
      )),
      readiness: self.readiness.clone(),
      outbox_dispatchers: self.outbox.clone(),
      tool_authorizer,
      output_finalizer: None,
      work_sources: self.work_sources.clone(),
      profile_selectors,
    })
  }
}

// Derive advisory readiness metadata from native compilers without adding selectable identities.
// Missing or unselectable declarations must not prevent the native installation itself.
pub(in crate::runtime) fn install_pipeline_contract(
  projects: &mut [(ProjectId, FactoryConfigurationChoices)],
  contract: octacity_server_factory::FactoryBuildPipelineContract,
) {
  let Some((_, choices)) = projects
    .iter_mut()
    .find(|(project, _)| *project == contract.build_configuration.project_id())
  else {
    return;
  };
  // File installation already qualified this exact compiler. Reinstalling its
  // native facts must not add an unqualified duplicate or drop the logical pin.
  if choices.build_pipeline_contracts().iter().any(|installed| {
    let mut native = installed.clone();
    native.execution_contract = None;
    native == contract
  }) {
    return;
  }
  if let Ok(qualified) = choices.clone().with_build_pipeline_contract(contract) {
    *choices = qualified;
  }
}
