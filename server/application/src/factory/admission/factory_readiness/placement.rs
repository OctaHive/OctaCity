//! Authorized current Agent metadata; no Lease or capacity reservation APIs.
use super::super::factory_execution_resolution::node_build_binding_results;
use super::*;
use crate::factory::execution::factory_code_sources::requires_project_verifier_environment;
use octacity_server_domain::{
  BuildConfigurationId, BuildConfigurationVersion, PipelineId, ProjectId, ProjectPolicyVersion,
};
use octacity_server_store::ProjectEnvironmentBindings;
use std::collections::{BTreeMap, btree_map::Entry};

type ReadinessStatus = (FactoryReadinessState, &'static str);
type BuildVersion = (BuildConfigurationId, BuildConfigurationVersion);
type ObservedPolicyBindings = BTreeMap<(ProjectId, ProjectPolicyVersion), Option<ProjectEnvironmentBindings>>;

pub(super) fn steps_to_observe<'a>(
  flow: &'a FactoryFlowConfiguration,
  choices: Option<&FactoryConfigurationChoices>,
) -> Vec<(FlowDefinitionRef, &'a FlowNodeDefinition)> {
  flow
    .closure
    .definitions()
    .iter()
    .flat_map(|definition| std::iter::repeat(definition.reference()).zip(definition.nodes()))
    .filter(|(definition, node)| requires_observation(*definition, node, choices))
    .collect()
}

fn requires_observation(
  definition: FlowDefinitionRef,
  node: &FlowNodeDefinition,
  choices: Option<&FactoryConfigurationChoices>,
) -> bool {
  if node.is_required() || requires_project_verifier_environment(node, None) {
    return node.build_bindings().next().is_some();
  }
  // Earlier verifier steps carry this requirement in their installed command.
  let (Some(choices), Some(binding)) = (choices, node.build()) else {
    return false;
  };
  let contract = if binding.execution_contract.is_none() {
    choices.build_pipeline_contract(binding)
  } else {
    node_build_binding_results(definition, node, choices)
      .next()
      .and_then(Result::ok)
      .and_then(|resolved| choices.build_pipeline_contract(&resolved))
  };
  requires_project_verifier_environment(node, contract.and_then(|selected| selected.command.as_ref()))
}

#[derive(Default)]
struct ReadinessLookups {
  builds: BTreeMap<BuildVersion, Result<Arc<BuildExecutionContext>, ReadinessStatus>>,
  policies: ObservedPolicyBindings,
  environments: BTreeMap<BuildVersion, Result<(), ReadinessStatus>>,
}
/// Existing execution-context and management readers used by normal placement.
pub struct FactoryReadinessPlacement {
  pub(super) contexts: Arc<dyn BuildExecutionContextSource>,
  agents: Arc<dyn AuthorizedManagementQueryHandler<ListAgentsQuery, Error = ApplicationError>>,
  details: Arc<dyn AuthorizedManagementQueryHandler<GetAgentQuery, Error = ApplicationError>>,
  pools: Arc<dyn AuthorizedManagementQueryHandler<GetAgentPoolQuery, Error = ApplicationError>>,
  environments: Option<EnvironmentReadiness>,
}
struct PlacementBuild {
  execution: Arc<BuildExecutionContext>,
  plugin: ImmutableReference,
  enforcement: Vec<octacity_protocol::FactoryEnforcementCapabilityV3>,
}
struct EnvironmentReadiness {
  configurations: Arc<dyn octacity_server_store::ConfigurationStore>,
  fetcher: Option<Arc<dyn crate::FactoryDependencyFetcher>>,
}

#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
struct PlacementReference {
  build: BuildConfigurationId,
  pipeline: PipelineId,
}

type ReadinessStep = (FlowDefinitionRef, FactoryKey);

struct PlacementCandidate {
  step: ReadinessStep,
  reference: PlacementReference,
  environment: Option<FactoryReadinessCheck>,
}

#[derive(Default)]
struct PlacementDetails {
  candidates: Vec<PlacementCandidate>,
  references: BTreeSet<PlacementReference>,
  incomplete_steps: BTreeSet<ReadinessStep>,
}

pub(super) struct PlacementChecks {
  agent: FactoryReadinessCheck,
  details: PlacementDetails,
}

impl PlacementChecks {
  /// Metadata observations can only be returned while their exact subjects remain visible.
  pub(super) async fn visible_checks(
    self,
    context: &ManagementRequestContext,
    policy: &dyn ManagementAuthorizationPolicy,
  ) -> Vec<FactoryReadinessCheck> {
    use crate::factory::authoring::factory_configuration_choices::require_visible_reference;
    let PlacementDetails {
      candidates,
      references,
      mut incomplete_steps,
    } = self.details;
    let mut hidden = BTreeSet::new();
    for reference in references {
      if require_visible_reference(
        policy,
        context,
        ManagementResourceKind::BuildConfiguration,
        reference.build,
      )
      .await
      .is_err()
        || require_visible_reference(policy, context, ManagementResourceKind::Pipeline, reference.pipeline)
          .await
          .is_err()
      {
        hidden.insert(reference);
      }
    }
    let mut agent = self.agent;
    if !hidden.is_empty() && !matches!(agent.reason.as_str(), "capacity_absent" | "inventory_unavailable") {
      agent.state = FactoryReadinessState::Unknown;
      agent.reason = "execution_context_unavailable".into();
    }
    let mut environments = BTreeMap::new();
    use FactoryReadinessState::*;
    for candidate in candidates {
      if hidden.contains(&candidate.reference) {
        incomplete_steps.insert(candidate.step);
        continue;
      }
      let Some(fact) = candidate.environment else {
        continue;
      };
      match environments.entry(candidate.step) {
        Entry::Vacant(entry) => {
          entry.insert(fact);
        }
        Entry::Occupied(mut entry) => {
          let current: &FactoryReadinessCheck = entry.get();
          if matches!(
            (current.state, fact.state),
            (Ready, Unknown | Blocked) | (Unknown, Blocked)
          ) {
            entry.insert(fact);
          }
        }
      }
    }
    for step in incomplete_steps {
      if let Some(check) = environments.get_mut(&step)
        && check.state == Ready
      {
        check.state = Unknown;
        check.reason = "dependency_contract_unavailable".into();
      }
    }
    environments.into_values().chain([agent]).collect()
  }
}
pub(super) struct PlacementObservation<'a> {
  pub(super) context: &'a ManagementRequestContext,
  pub(super) policy: &'a dyn ManagementAuthorizationPolicy,
  pub(super) project: ProjectId,
  pub(super) steps: &'a [(FlowDefinitionRef, &'a FlowNodeDefinition)],
  pub(super) repository: &'a WorkSourceRepositoryRef,
  pub(super) now: Timestamp,
  pub(super) end: Timestamp,
  pub(super) maximum_age: Duration,
  pub(super) choices: Option<&'a FactoryConfigurationChoices>,
}
impl FactoryReadinessPlacement {
  /// Installs ordinary authorized readers, never providers or execution writers.
  pub fn new<A, P>(contexts: Arc<dyn BuildExecutionContextSource>, agents: Arc<A>, pools: Arc<P>) -> Self
  where
    A: AuthorizedManagementQueryHandler<ListAgentsQuery, Error = ApplicationError>
      + AuthorizedManagementQueryHandler<GetAgentQuery, Error = ApplicationError>
      + 'static,
    P: AuthorizedManagementQueryHandler<GetAgentPoolQuery, Error = ApplicationError> + 'static,
  {
    Self {
      contexts,
      agents: agents.clone(),
      details: agents,
      pools,
      environments: None,
    }
  }
  /// Qualifies exact installed dependency source authority without accessing the network.
  pub fn with_dependency_preparation(
    mut self,
    configurations: Arc<dyn octacity_server_store::ConfigurationStore>,
    fetcher: Option<Arc<dyn crate::FactoryDependencyFetcher>>,
  ) -> Self {
    self.environments = Some(EnvironmentReadiness {
      configurations,
      fetcher,
    });
    self
  }
  pub(super) async fn observe(&self, observation: PlacementObservation<'_>) -> PlacementChecks {
    let mut details = PlacementDetails::default();
    let agent = self.observe_placement(observation, &mut details).await;
    PlacementChecks { agent, details }
  }

  async fn observe_placement(
    &self,
    observation: PlacementObservation<'_>,
    details: &mut PlacementDetails,
  ) -> FactoryReadinessCheck {
    let PlacementObservation {
      context,
      now,
      end,
      maximum_age,
      ..
    } = observation;
    use FactoryReadinessState::*;
    let result = |state, reason, expiry| check("agent", state, reason, true, now, expiry);
    let mut remaining = factory_configuration_document_bounds().choice_entries;
    let inventory = self
      .agents
      .handle_authorized_query(
        context,
        ListAgentsQuery {
          pool_id: None,
          after: None,
          limit: octacity_server_store::MAX_AGENT_PAGE_SIZE,
        },
      )
      .await
      .map_err(|_| (Unknown, "inventory_unavailable"))
      .and_then(|page| {
        if page.agents.is_empty() {
          Err((
            if page.next_cursor.is_none() { Blocked } else { Unknown },
            "capacity_absent",
          ))
        } else {
          Ok(page)
        }
      });
    if let Err((state, reason)) = &inventory
      && self.environments.is_none()
    {
      return result(*state, reason, end);
    }
    let builds = self.qualify_builds(&observation, &mut remaining, details).await;
    let page = match inventory {
      Ok(page) => page,
      Err((state, reason)) => return result(state, reason, end),
    };

    let qualified = match builds {
      Ok(builds) => builds,
      Err((state, reason)) => return result(state, reason, end),
    };
    let mut agents = Vec::new();
    let mut incomplete = page.next_cursor.is_some();
    for summary in page
      .agents
      .iter()
      .take(usize::from(octacity_server_store::MAX_AGENT_PAGE_SIZE))
    {
      if !take(&mut remaining) {
        return result(Unknown, "observation_limit", end);
      }
      match self
        .details
        .handle_authorized_query(context, GetAgentQuery { agent_id: summary.id })
        .await
      {
        Ok(agent) if agent.id == summary.id => agents.push(ObservedAgent::new(agent, now, maximum_age)),
        _ => incomplete = true,
      }
    }
    let mut pools = std::collections::BTreeMap::new();
    let mut expiry = end;
    let mut queue = false;
    for PlacementBuild {
      execution,
      plugin,
      enforcement,
    } in qualified
    {
      let definition = &execution.configuration.definition;
      let mut toolchain = execution.job_spec_toolchain.clone();
      toolchain
        .octa
        .plugin_digests
        .retain(|name, _| name == plugin.identity().as_str());
      let Ok(job_policy) = crate::builds::build_configuration_job_policy::configuration_definition_job_policy(
        definition,
        &toolchain,
        definition.secrets_profile.clone(),
      ) else {
        return result(Blocked, "execution_policy_incompatible", end);
      };
      for job in execution.pipeline.dag.nodes() {
        let requirements =
          crate::builds::build_configuration_job_policy::configuration_job_requirements(definition, job);
        let required = octacity_server_scheduler::PlacementRequirements {
          job: &requirements,
          policy: job_policy.placement_policy(octacity_protocol::EXECUTION_CONTRACT_V3),
          factory_enforcement: Some(&enforcement),
          workspace_anchor: true,
          tool_control: None,
        };
        let mut matched = false;
        let mut unobserved = incomplete;
        for observed in &agents {
          let agent = &observed.details;
          if !agent.enabled
            || agent.status != AgentStatusProjection::Online
            || !definition.allowed_pools.contains(&agent.pool_id)
            || !execution.effective_policy.policy.pools.contains(&agent.pool_id)
          {
            continue;
          }
          if let std::collections::btree_map::Entry::Vacant(entry) = pools.entry(agent.pool_id) {
            if !take(&mut remaining) {
              return result(Unknown, "observation_limit", end);
            }
            let pool = self
              .pools
              .handle_authorized_query(
                context,
                GetAgentPoolQuery {
                  pool_id: agent.pool_id,
                  version: None,
                },
              )
              .await
              .ok();
            entry.insert(pool);
          }
          let Some(pool) = pools.get(&agent.pool_id).and_then(Option::as_ref) else {
            unobserved = true;
            continue;
          };
          if pool.id != agent.pool_id
            || !pool.enabled
            || pool.drain_state != AgentPoolDrainStateProjection::Accepting
            || pool.version != agent.pool_version
          {
            continue;
          }
          let Some((snapshot, deadline)) = &observed.availability else {
            unobserved = true;
            continue;
          };
          let inventory = &observed.inventory;
          let Some(contract) = octacity_protocol::SUPPORTED_EXECUTION_CONTRACTS.negotiate(inventory.execution_contract)
          else {
            continue;
          };
          if !take(&mut remaining) {
            return result(Unknown, "observation_limit", end);
          }
          let available = octacity_server_scheduler::matches_placement(inventory, snapshot, &required, contract);
          // An active Lease may consume otherwise compatible physical capacity.
          // This separately observed ceiling describes queueing, never free capacity.
          let pending = if !available && agent.current_execution.is_some() {
            if !take(&mut remaining) {
              return result(Unknown, "observation_limit", end);
            }
            let capacity = octacity_protocol::HostSnapshot {
              available_cpu_millis: u64::from(agent.capacity.logical_cpu_count) * 1000,
              available_memory_bytes: agent.capacity.total_memory_bytes,
              work_disk_free_bytes: agent.capacity.work_disk_total_bytes,
              state_disk_free_bytes: agent.capacity.state_disk_total_bytes,
              ..snapshot.clone()
            };
            octacity_server_scheduler::matches_placement(inventory, &capacity, &required, contract)
          } else {
            false
          };
          if available || pending {
            matched = true;
            expiry = expiry.min(*deadline);
            queue |= agent.current_execution.is_some();
            break;
          }
        }
        if !matched {
          return result(
            if unobserved { Unknown } else { Blocked },
            if unobserved { "stale" } else { "capacity_incompatible" },
            end,
          );
        }
      }
    }
    result(Ready, if queue { "queue_pending" } else { "compatible" }, expiry)
  }

  async fn qualify_builds(
    &self,
    observation: &PlacementObservation<'_>,
    remaining: &mut usize,
    details: &mut PlacementDetails,
  ) -> Result<Vec<PlacementBuild>, ReadinessStatus> {
    let &PlacementObservation {
      steps,
      now,
      end,
      choices,
      ..
    } = observation;
    use FactoryReadinessState::*;
    let choices = choices.ok_or((Unknown, "pipeline_contract_unobserved"))?;
    let mut first_failure = None;
    let mut lookups = ReadinessLookups::default();
    let mut placement_keys = BTreeSet::new();
    let mut qualified = Vec::new();
    'steps: for &(flow_definition, node) in steps {
      // Agent tool control is independent of the installed dependency preparation.
      if node.permissions().tools().next().is_some() {
        let failure = (Unknown, "tool_control_unobserved");
        if self.environments.is_none() {
          return Err(failure);
        }
        first_failure.get_or_insert(failure);
      }
      for binding in node_build_binding_results(flow_definition, node, choices) {
        let result = match binding {
          Ok(binding) => {
            self
              .qualify_build(
                observation,
                &binding,
                node,
                remaining,
                &mut lookups,
                &mut details.references,
              )
              .await
          }
          Err(_) => Err((Unknown, "pipeline_contract_unobserved")),
        };
        let (build, environment) = match result {
          Ok(build) => build,
          Err(failure) => {
            details.incomplete_steps.insert((flow_definition, node.key().clone()));
            first_failure.get_or_insert(failure);
            if *remaining == 0 || self.environments.is_none() {
              break 'steps;
            }
            continue;
          }
        };
        let reference = PlacementReference {
          build: build.execution.configuration.id,
          pipeline: build.execution.pipeline.id,
        };
        details.candidates.push(PlacementCandidate {
          step: (flow_definition, node.key().clone()),
          reference,
          environment: environment.map(|(state, reason)| {
            at_node(
              check("environment", state, reason, true, now, end),
              flow_definition,
              node.key(),
              None,
            )
          }),
        });
        let key = (
          build.execution.configuration.id,
          build.execution.configuration.version,
          build.plugin.clone(),
          build.enforcement.clone(),
        );
        if placement_keys.insert(key) {
          qualified.push(build);
        }
      }
    }
    first_failure.map_or(Ok(qualified), Err)
  }

  async fn qualify_build(
    &self,
    observation: &PlacementObservation<'_>,
    binding: &FlowBuildBinding,
    node: &octacity_server_factory::FlowNodeDefinition,
    remaining: &mut usize,
    lookups: &mut ReadinessLookups,
    references: &mut BTreeSet<PlacementReference>,
  ) -> Result<(PlacementBuild, Option<ReadinessStatus>), ReadinessStatus> {
    let repository = observation.repository;
    use FactoryReadinessState::*;
    let contract = observation
      .choices
      .and_then(|choices| choices.build_pipeline_contract(binding))
      .ok_or((Unknown, "pipeline_contract_unobserved"))?;
    let pin = &binding.build_configuration;
    let execution = match lookups.builds.entry((pin.id(), pin.version())) {
      Entry::Occupied(entry) => entry.get().clone()?,
      Entry::Vacant(entry) => entry
        .insert(self.load_visible_build(observation, pin, remaining, references).await)
        .clone()?,
    };
    if !contract.matches_nodes(execution.pipeline.dag.nodes().iter().map(|node| node.id())) {
      return Err((Blocked, "pipeline_incompatible"));
    }
    let definition = &execution.configuration.definition;
    // Source-free workers have no checkout binding. Repository-backed workers
    // still require the exact selected Repository and immutable configuration pins.
    let source_compatible = match (definition.source, execution.repository.as_ref()) {
      (Some(octacity_server_domain::BuildSourceMode::SourceFreeV1), None) => {
        definition.repository_id.is_none() && definition.repository_version.is_none()
      }
      (None, Some(execution_repository)) => {
        execution_repository.id == repository.id
          && execution_repository.project_id == repository.project_id
          && execution_repository.version == repository.version
          && Some(execution_repository.id) == definition.repository_id
          && Some(execution_repository.version) == definition.repository_version
      }
      (None, None) => return Err((Blocked, "repository_binding_unavailable")),
      _ => false,
    };
    if !source_compatible
      || execution.configuration.id != pin.id()
      || execution.configuration.version != pin.version()
      || execution.configuration.project_id != pin.project_id()
      || execution.pipeline.id != definition.pipeline_id
      || execution.pipeline.version != definition.pipeline_version
      || execution.pipeline.project_id != pin.project_id()
      || !definition.enabled
      || crate::builds::build_configuration_policy::validate_execution_policy(&execution).is_err()
    {
      return Err((Blocked, "execution_policy_incompatible"));
    }
    // The materializer selects the exact task plugin from the ordinary pinned toolchain.
    if execution
      .job_spec_toolchain
      .octa
      .plugin_digests
      .get(binding.plugin.identity().as_str())
      != Some(&binding.plugin.digest().to_string())
    {
      return Err((Blocked, "plugin_incompatible"));
    }
    let mut enforcement = octacity_protocol::FactoryEnforcementCapabilityV3::ALL.to_vec();
    enforcement.extend(
      contract
        .compilation
        .as_ref()
        .and_then(|compiler| compiler.capture_commit_style)
        .map(octacity_protocol::ChangeSetCommitStyleV3::required_enforcement),
    );
    // Both halves of a Project verifier need the exact reviewed Pipeline node.
    // Observe it here after Build and Pipeline visibility have been established.
    let selection = definition.environment.as_ref();
    let project_verifier = requires_project_verifier_environment(node, contract.command.as_ref());
    let environment =
      if project_verifier && selection.is_none_or(|value| !value.nodes.contains_key(&contract.pipeline_node)) {
        Some((Blocked, "dependency_contract_unavailable"))
      } else if let Some(selection) = selection {
        Some(
          self
            .qualify_environment(&execution, selection, contract, remaining, lookups)
            .await,
        )
      } else {
        None
      };
    Ok((
      PlacementBuild {
        execution,
        plugin: binding.plugin.clone(),
        enforcement,
      },
      environment,
    ))
  }

  async fn load_visible_build(
    &self,
    observation: &PlacementObservation<'_>,
    pin: &BuildConfigurationRef,
    remaining: &mut usize,
    references: &mut BTreeSet<PlacementReference>,
  ) -> Result<Arc<BuildExecutionContext>, ReadinessStatus> {
    use crate::factory::authoring::factory_configuration_choices::require_visible_reference;
    use FactoryReadinessState::Unknown;
    let unavailable = (Unknown, "execution_context_unavailable");
    require_visible_reference(
      observation.policy,
      observation.context,
      ManagementResourceKind::BuildConfiguration,
      pin.id(),
    )
    .await
    .map_err(|_| unavailable)?;
    if !take(remaining) {
      return Err((Unknown, "observation_limit"));
    }
    let execution = self
      .contexts
      .load(observation.project, pin.id(), pin.version())
      .await
      .map_err(|_| unavailable)?;
    // Failed compatibility observations depend on the same permissions as successful ones.
    references.insert(PlacementReference {
      build: pin.id(),
      pipeline: execution.pipeline.id,
    });
    require_visible_reference(
      observation.policy,
      observation.context,
      ManagementResourceKind::Pipeline,
      execution.pipeline.id,
    )
    .await
    .map_err(|_| unavailable)?;
    Ok(Arc::new(execution))
  }

  async fn qualify_environment(
    &self,
    execution: &crate::BuildExecutionContext,
    selection: &octacity_server_store::BuildEnvironmentSelection,
    native: &FactoryBuildPipelineContract,
    remaining: &mut usize,
    lookups: &mut ReadinessLookups,
  ) -> ReadinessStatus {
    use crate::factory::execution::factory_dependency_preparation::matches_dependency_invocation;
    use FactoryReadinessState::*;
    let Some(environment) = &self.environments else {
      return (Blocked, "dependency_adapter_unavailable");
    };
    let key = (execution.configuration.project_id, selection.project_policy_version);
    let bindings = match lookups.policies.entry(key) {
      Entry::Occupied(entry) => entry.into_mut(),
      Entry::Vacant(entry) => {
        if !take(remaining) {
          return (Unknown, "observation_limit");
        }
        entry.insert(
          environment
            .configurations
            .project_environment_bindings(key.0, key.1)
            .await
            .ok(),
        )
      }
    };
    let Some(bindings) = bindings.as_ref() else {
      return (Unknown, "dependency_contract_unavailable");
    };
    // Both verifier commands share this reviewed Build and source authority.
    // Their exact task invocations must still be checked independently.
    if let Err(failure) = *lookups
      .environments
      .entry((execution.configuration.id, execution.configuration.version))
      .or_insert_with(|| qualify_environment_sources(execution, selection, bindings, environment.fetcher.as_deref()))
    {
      return failure;
    }
    let installed_task = native
      .command
      .as_ref()
      .map(|command| command.task_digest)
      .or_else(|| native.compilation.as_ref().map(|compilation| compilation.task_digest));
    let tasks = native
      .command
      .as_ref()
      .map(|command| command.tasks.iter().map(String::as_str).collect::<Vec<_>>());
    let mut unverified = false;
    for contract in selection.contracts(bindings) {
      let Ok((_, _, contract)) = contract else {
        return (Blocked, "dependency_contract_unavailable");
      };
      match matches_dependency_invocation(contract, installed_task, tasks.as_deref()) {
        Some(true) => {}
        Some(false) => return (Blocked, "dependency_invocation_mismatch"),
        None => unverified = true,
      }
    }
    if unverified {
      (Unknown, "dependency_invocation_unverified")
    } else {
      (Ready, "compatible")
    }
  }
}

fn qualify_environment_sources(
  execution: &BuildExecutionContext,
  selection: &octacity_server_store::BuildEnvironmentSelection,
  bindings: &ProjectEnvironmentBindings,
  fetcher: Option<&dyn crate::FactoryDependencyFetcher>,
) -> Result<(), ReadinessStatus> {
  use crate::factory::execution::factory_dependency_preparation::qualify_dependency_contract;
  use FactoryReadinessState::Blocked;
  let unavailable = (Blocked, "dependency_contract_unavailable");
  execution
    .configuration
    .definition
    .validate_environment_bindings(bindings, &execution.pipeline.dag)
    .map_err(|_| unavailable)?;
  for contract in selection.contracts(bindings) {
    let (_, _, contract) = contract.map_err(|_| unavailable)?;
    qualify_dependency_contract(contract, fetcher).map_err(|failure| {
      (
        Blocked,
        match failure {
          octacity_server_factory::FlowPreparationFailure::DependencySourceDenied => "dependency_source_denied",
          _ => "dependency_adapter_unavailable",
        },
      )
    })?;
  }
  Ok(())
}

// A request-local observation; rebuilding policy requirements does not reread Agent facts.
struct ObservedAgent {
  details: AgentProjection,
  inventory: octacity_protocol::AgentInventory,
  availability: Option<(octacity_protocol::HostSnapshot, Timestamp)>,
}
impl ObservedAgent {
  fn new(details: AgentProjection, now: Timestamp, maximum_age: Duration) -> Self {
    let availability = (|| {
      let resources = details.resources.as_ref()?;
      let deadline = fresh_until(resources.observed_at.min(details.last_seen_at), maximum_age)?
        .min(resources.registration_expires_at?);
      if resources.observed_at > now || details.last_seen_at > now || deadline <= now {
        return None;
      }
      Some((
        octacity_protocol::HostSnapshot {
          available_cpu_millis: resources.available_cpu_millis,
          available_memory_bytes: resources.available_memory_bytes,
          work_disk_free_bytes: resources.work_disk_free_bytes,
          state_disk_free_bytes: resources.state_disk_free_bytes,
          active_job: None,
          backends: resources.backends.clone()?,
        },
        deadline,
      ))
    })();
    Self {
      inventory: inventory(&details),
      details,
      availability,
    }
  }
}
fn fresh_until(observed: Timestamp, maximum_age: Duration) -> Option<Timestamp> {
  Timestamp::from_unix_millis(
    observed
      .unix_millis()
      .checked_add(i64::try_from(maximum_age.as_millis()).ok()?)?,
  )
  .ok()
}
fn inventory(agent: &AgentProjection) -> octacity_protocol::AgentInventory {
  let value = &agent.inventory;
  let capacity = &agent.capacity;
  octacity_protocol::AgentInventory {
    agent_id: agent.id.to_string(),
    agent_version: value.agent_version.clone(),
    coordinator_protocols: value.coordinator_protocols.clone(),
    execution_contract: value.execution_contract,
    labels: value.labels.clone(),
    host_platform: value.host_platform,
    host_details: value.host_details.clone(),
    host_capacity: octacity_protocol::HostCapacity {
      logical_cpu_count: capacity.logical_cpu_count,
      total_memory_bytes: capacity.total_memory_bytes,
      work_disk_total_bytes: capacity.work_disk_total_bytes,
      state_disk_total_bytes: capacity.state_disk_total_bytes,
      virtualization_available: capacity.virtualization_available,
    },
    runtimes: value.runtimes.clone(),
    executions: value.executions.clone(),
    factory_executions: value.factory_executions.clone(),
    octa: value.octa.clone(),
    source_plugins: value.source_plugins.clone(),
    cache: value.cache.clone(),
  }
}

fn take(remaining: &mut usize) -> bool {
  if *remaining == 0 {
    false
  } else {
    *remaining -= 1;
    true
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::factory::admission::tests::factory_admission_tests::{context, run_ready, time};

  struct HiddenPipeline(PipelineId);

  #[async_trait::async_trait]
  impl ManagementAuthorizationPolicy for HiddenPipeline {
    async fn authorize(
      &self,
      context: &ManagementRequestContext,
      action: ManagementAction,
      resource: &ManagementResource,
    ) -> Result<ManagementAuthorizationGrant, ManagementAuthorizationDenial> {
      if resource == &management_security::instance_resource(ManagementResourceKind::Pipeline, self.0).unwrap() {
        return Err(ManagementAuthorizationDenial::forbidden());
      }
      TrustedNetworkManagementPolicy
        .authorize(context, action, resource)
        .await
    }
  }

  #[test]
  fn readiness_keeps_environment_unknown_when_a_candidate_becomes_hidden() {
    run_ready(async {
      use FactoryReadinessState::*;
      let visible = PlacementReference {
        build: BuildConfigurationId::generate(),
        pipeline: PipelineId::generate(),
      };
      let hidden = PlacementReference {
        build: BuildConfigurationId::generate(),
        pipeline: PipelineId::generate(),
      };
      let definition = FlowDefinitionRef::new(
        FlowDefinitionId::generate(),
        FlowDefinitionVersion::INITIAL,
        FactoryDigest::content_sha256(b"flow"),
      );
      let node = FactoryKey::new("checks").unwrap();
      let fact = |state, reason| {
        at_node(
          check("environment", state, reason, true, time(1), time(2)),
          definition,
          &node,
          None,
        )
      };
      for hidden_environment in [Some(fact(Blocked, "dependency_source_denied")), None] {
        let checks = PlacementChecks {
          agent: check("agent", Ready, "compatible", true, time(1), time(2)),
          details: PlacementDetails {
            candidates: vec![
              PlacementCandidate {
                step: (definition, node.clone()),
                reference: visible,
                environment: Some(fact(Ready, "compatible")),
              },
              PlacementCandidate {
                step: (definition, node.clone()),
                reference: hidden,
                environment: hidden_environment,
              },
            ],
            references: [visible, hidden].into(),
            ..PlacementDetails::default()
          },
        };
        let result = checks
          .visible_checks(&context(), &HiddenPipeline(hidden.pipeline))
          .await;
        let environment = result.iter().find(|check| check.aspect == "environment").unwrap();
        assert_eq!(environment.state, Unknown);
        assert_eq!(environment.reason, "dependency_contract_unavailable");
      }
    });
  }
}
