//! Read-only execution binding resolution from existing installation and Role/Profile facts.
use crate::*;
use octacity_server_factory::*;
use octacity_server_store::{
  FactoryConfigurationStore, FactoryRoleProfileStore, IntegrationAdministrationStore, IntegrationConnectionStore,
  IntegrationProjectAccessStore,
};

pub(crate) fn capability_contract<'a>(
  choices: &'a FactoryConfigurationChoices,
  capability: &FactoryRoleProfileCapability,
) -> Option<&'a FactoryExecutionContractRef> {
  choices
    .role_profile_implementation(capability)
    .and_then(|installed| installed.execution_contract.as_ref())
    .map(|contract| contract.reference())
}

pub(crate) fn for_profile(
  choices: &FactoryConfigurationChoices,
  profile: &FactoryRoleProfile,
  result_outcome: &FactoryKey,
  verify_mcp_evidence: bool,
) -> Option<FlowBuildBinding> {
  let mut current = choices.role_profile_capabilities().values().filter_map(|capability| {
    let native = choices.role_profile_implementation(capability)?;
    if native.execution_contract.is_none() || capability.validate_for_implementation(profile, native).is_err() {
      return None;
    }
    for_implementation(choices, profile, result_outcome, verify_mcp_evidence, native)
  });
  if let Some(first) = current.next() {
    return current.all(|binding| binding == first).then_some(first);
  }
  for_profile_build(
    choices,
    profile,
    result_outcome,
    verify_mcp_evidence,
    &profile.definition().build_configuration,
  )
}

fn for_profile_build(
  choices: &FactoryConfigurationChoices,
  profile: &FactoryRoleProfile,
  result_outcome: &FactoryKey,
  verify_mcp_evidence: bool,
  configuration: &BuildConfigurationRef,
) -> Option<FlowBuildBinding> {
  let mut candidates = choices
    .build_pipeline_contracts()
    .iter()
    .filter(|installed| &installed.build_configuration == configuration)
    .filter_map(|installed| for_implementation(choices, profile, result_outcome, verify_mcp_evidence, installed));
  let first = candidates.next()?;
  candidates.next().is_none().then_some(first)
}

/// Keep the capability's exact native selection: other retained compilers on the
/// same Build belong to admitted Runs and must not compete during discovery.
fn for_implementation(
  choices: &FactoryConfigurationChoices,
  profile: &FactoryRoleProfile,
  result_outcome: &FactoryKey,
  verify_mcp_evidence: bool,
  installed: &FactoryBuildPipelineContract,
) -> Option<FlowBuildBinding> {
  if choices.execution_is_retained(installed) {
    return None;
  }
  let definition = profile.definition();
  if (installed.tool != definition.toolchain.executable
    && !(installed.execution_contract.is_some()
      && installed.tool.identity() == definition.toolchain.executable.identity()))
    || installed.plugin != definition.toolchain.plugin
    || installed.model_or_tool != definition.toolchain.model
  {
    return None;
  }
  let compilation = installed.compilation.as_ref()?;
  let result_tool = if verify_mcp_evidence {
    Some(compilation.mcp_result_tool.clone()?)
  } else {
    None
  };
  let build = FlowBuildBinding {
    execution_contract: installed
      .execution_contract
      .as_ref()
      .map(|contract| contract.reference().clone()),
    execution_permissions: (!definition.execution_binding.is_profile())
      .then(|| compilation.permissions.clone())
      .flatten()
      .map(Box::new),
    tool: installed.tool.clone(),
    plugin: installed.plugin.clone(),
    model_or_tool: installed.model_or_tool.clone(),
    build_configuration: installed.build_configuration.clone(),
    task_digest: if compilation.role_profiles {
      crate::factory_role_task_digest(compilation.task_digest, profile)
    } else {
      compilation.task_digest
    },
    result_output: compilation.result_output.clone(),
    result_output_kind: compilation.result_output_kind,
    result_outcome: result_outcome.clone(),
    result_tool,
    capture_write_paths: compilation.capture_write_paths.clone(),
    capture_deliverables: None,
    evidence: compilation.evidence.clone(),
  };
  choices.supports_build_binding(&build).then_some(build)
}

/// Resolves one ordinary node binding without an existing Flow or any publication.
#[derive(Clone, Debug)]
pub struct ResolveFactoryExecutionBindingQuery {
  /// Authorized owning Project.
  pub project_id: octacity_server_domain::ProjectId,
  /// Exact already-published executor profile; never mutable inline settings.
  pub profile: FactoryRoleProfileRef,
  /// Explicit installed capability selected from the authorized Project catalog.
  pub capability: FactoryKey,
  /// Caller-declared finite observation outcome; no business routing is inferred.
  pub result_outcome: FactoryKey,
}
impl Query for ResolveFactoryExecutionBindingQuery {
  type Outcome = FactoryExecutionBindingResolution;
}
impl ManagementAuthorizationTarget for ResolveFactoryExecutionBindingQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = GetFactoryRoleProfileQuery::AUTHORIZATION;
  fn management_resource(&self) -> ManagementResourceResult {
    crate::management_security::instance_resource(ManagementResourceKind::Project, self.project_id)
  }
}
/// Safe prerequisites, without hidden dependency identities or credential details.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryExecutionBindingProblem {
  /// The retained profile does not fit the currently authorized installed ceiling.
  ProfileIncompatible,
  /// No unique installed compiler/result contract matches the selected profile.
  BuildUnavailable,
}
/// Exact compiler facts for review, or an actionable prerequisite; not an execution grant.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FactoryExecutionBindingResolution {
  /// Ordinary immutable binding with its server-derived profile task digest.
  pub build: Option<FlowBuildBinding>,
  /// Missing/incompatible installation prerequisite, absent only with a binding.
  pub incompatibility: Option<FactoryExecutionBindingProblem>,
}
#[async_trait::async_trait]
impl<
  S: FactoryConfigurationStore
    + FactoryRoleProfileStore
    + IntegrationProjectAccessStore
    + IntegrationConnectionStore
    + IntegrationAdministrationStore
    + 'static,
> ManagementQueryUseCase<ResolveFactoryExecutionBindingQuery> for FactoryRoleProfileHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    context: &ManagementRequestContext,
    grant: &ManagementAuthorizationGrant,
    query: ResolveFactoryExecutionBindingQuery,
  ) -> Result<FactoryExecutionBindingResolution, ApplicationError> {
    crate::factory::profiles::factory_role_profiles::require_project_visibility(grant, query.project_id)?;
    if query.profile.project_id != query.project_id {
      return Err(ApplicationError::invalid());
    }
    let profile = self
      .store
      .factory_role_profile(query.project_id, query.profile.id, Some(query.profile.version))
      .await?;
    if profile.reference() != &query.profile {
      return Err(ApplicationError::invalid());
    }
    let (capability, choices) = self
      .profile_capability(context, query.project_id, &query.capability)
      .await?;
    // The installed capability selects its current logical implementation. Exact
    // user settings stay in the original Profile; no publication happens here.
    let current = choices
      .role_profile_implementation(&capability)
      .filter(|native| native.execution_contract.is_some());
    let build = if let Some(native) = current {
      for_implementation(&choices, &profile, &query.result_outcome, false, native)
    } else {
      let configuration = if profile.definition().execution_binding.is_profile() {
        &profile.definition().build_configuration
      } else {
        &capability.ceiling.build_configuration
      };
      for_profile_build(&choices, &profile, &query.result_outcome, false, configuration)
    };
    let compatible = build
      .as_ref()
      .map_or_else(
        || capability.validate(&profile),
        |build| capability.validate_for_execution(&profile, build),
      )
      .is_ok();
    if !choices.role_is_available(profile.role().id) || !compatible {
      return Ok(FactoryExecutionBindingResolution {
        build: None,
        incompatibility: Some(FactoryExecutionBindingProblem::ProfileIncompatible),
      });
    }
    let build = build.filter(|build| {
      choices.build_pipeline_contract(build).is_some_and(|installed| {
        installed
          .compilation
          .as_ref()
          .is_some_and(|compiler| compiler.role_profiles)
      })
    });
    let incompatibility = build
      .is_none()
      .then_some(FactoryExecutionBindingProblem::BuildUnavailable);
    Ok(FactoryExecutionBindingResolution { build, incompatibility })
  }
}
