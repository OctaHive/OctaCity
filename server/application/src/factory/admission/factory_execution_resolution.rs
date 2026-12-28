//! Resolve once against one owned catalog value; installation updates cannot mix slots.
use crate::factory::execution::factory_code_sources::{
  ProjectVerifierBuild, qualify_project_verifier_builds, requires_project_verifier_environment,
  resolve_project_verifier_builds,
};
use crate::{ApplicationError, FactoryValidationDiagnostics};
use octacity_server_factory::{
  AdmittedFlow, FactoryConfigurationChoices, FlowBuildBinding, FlowDefinitionRef, FlowExecutionBinding,
  FlowNodeDefinition,
};
use std::collections::{BTreeMap, BTreeSet};

/// Every admission ingress resolves against one catalog view before retaining its Run.
pub(crate) async fn resolve_installed(
  flow: AdmittedFlow,
  catalog: Option<&dyn octacity_server_store::FactoryConfigurationStore>,
  project: octacity_server_domain::ProjectId,
) -> Result<AdmittedFlow, ApplicationError> {
  crate::factory::validation::factory_access_profile_compatibility::validate_admitted(&flow)?;
  let requires_catalog = !flow.execution_requirements().is_empty();
  let project_verification = flow.closure().definitions().iter().any(|definition| {
    definition
      .nodes()
      .iter()
      .any(|node| requires_project_verifier_environment(node, None))
  });
  let Some(catalog) = catalog else {
    return if requires_catalog || project_verification {
      Err(unavailable())
    } else {
      Ok(flow)
    };
  };
  let (flow, verifier_builds) =
    if requires_catalog || project_verification || !flow.exact_command_requirements().is_empty() {
      let availability = if requires_catalog {
        catalog.factory_configuration_availability(project).await?
      } else {
        // Exact commands do not depend on Project Runtime settings for their elapsed ceiling.
        catalog.factory_configuration_installation(project).await?
      };
      match availability {
        octacity_server_store::FactoryConfigurationAvailability::Available(choices) => resolve(flow, &choices)?,
        _ if requires_catalog || project_verification => return Err(unavailable()),
        _ => (flow, Vec::new()),
      }
    } else {
      (flow, Vec::new())
    };
  freeze_environments(flow, catalog, project, &verifier_builds).await
}

async fn freeze_environments(
  flow: AdmittedFlow,
  catalog: &dyn octacity_server_store::FactoryConfigurationStore,
  project: octacity_server_domain::ProjectId,
  verifier_builds: &[ProjectVerifierBuild],
) -> Result<AdmittedFlow, ApplicationError> {
  let mut pins = flow.execution_bindings().to_vec();
  let resolved = pins
    .iter()
    .map(|pin| (pin.definition, &pin.node, &pin.candidate))
    .collect::<BTreeSet<_>>();
  let exact = flow
    .execution_slots()
    .into_iter()
    .filter(|pin| !resolved.contains(&(pin.definition, &pin.node, &pin.candidate)))
    .collect::<Vec<_>>();
  pins.extend(exact);
  if pins.is_empty() {
    return Ok(flow);
  }

  let builds = pins
    .iter()
    .map(|pin| pin.binding.build_configuration.clone())
    .collect::<BTreeSet<_>>();
  let environments = catalog
    .factory_build_environments(project, &builds.iter().collect::<Vec<_>>())
    .await?;
  if environments.len() != builds.len() {
    return Err(unavailable());
  }
  let environments: BTreeMap<_, _> = builds.into_iter().zip(environments).collect();
  qualify_project_verifier_builds(catalog, verifier_builds, |build| {
    environments.get(build).and_then(Option::as_ref)
  })?;
  for pin in &mut pins {
    pin.environment = environments
      .get(&pin.binding.build_configuration)
      .ok_or_else(unavailable)?
      .as_ref()
      .map(|environment| environment.pin.clone());
  }
  pins.retain(|pin| {
    pin.binding.execution_contract.is_some() || pin.command_elapsed_limit_millis.is_some() || pin.environment.is_some()
  });
  flow.with_execution_bindings(pins).map_err(|_| unavailable())
}

fn resolve(
  flow: AdmittedFlow,
  choices: &FactoryConfigurationChoices,
) -> Result<(AdmittedFlow, Vec<ProjectVerifierBuild>), ApplicationError> {
  let mut pins = flow.execution_requirements();
  for pin in &mut pins {
    let node = flow
      .closure()
      .definition(pin.definition)
      .and_then(|definition| definition.node(&pin.node))
      .ok_or_else(|| unavailable_slot(pin))?;
    *pin = resolve_binding(pin, node, choices)?;
  }
  pins.extend(flow.exact_command_requirements().into_iter().filter_map(|mut pin| {
    let command = choices.build_pipeline_contract(&pin.binding)?.command.as_ref()?;
    pin.command_elapsed_limit_millis = Some(command.elapsed_limit_millis());
    Some(pin)
  }));
  let mut verifier_builds = Vec::new();
  for definition in flow.closure().definitions() {
    // Admission qualifies the published pair without adopting a new report contract.
    verifier_builds.extend(resolve_project_verifier_builds(definition, choices, |node| {
      pins
        .iter()
        .find(|pin| pin.definition == definition.reference() && &pin.node == node.key() && pin.candidate.is_none())
        .map(|pin| &pin.binding)
        .or_else(|| node.build())
    })?);
  }
  let flow = flow.with_execution_bindings(pins).map_err(|_| unavailable())?;
  Ok((flow, verifier_builds))
}
/// Node bindings for authoring and readiness, resolved with the same rules as Run admission.
pub(crate) fn resolve_node_build_bindings(
  definition: FlowDefinitionRef,
  node: &FlowNodeDefinition,
  choices: &FactoryConfigurationChoices,
) -> Result<Vec<FlowBuildBinding>, ApplicationError> {
  node_build_binding_results(definition, node, choices).collect()
}

// Readiness can report the remaining candidates when an individual binding is unavailable.
pub(super) fn node_build_binding_results<'a>(
  definition: FlowDefinitionRef,
  node: &'a FlowNodeDefinition,
  choices: &'a FactoryConfigurationChoices,
) -> impl Iterator<Item = Result<FlowBuildBinding, ApplicationError>> + 'a {
  node
    .build()
    .map(|binding| (None, binding))
    .into_iter()
    .chain(node.profile_selection().into_iter().flat_map(|selection| {
      selection
        .candidates
        .iter()
        .map(|(key, candidate)| (Some(key), &candidate.build))
    }))
    .map(move |(candidate, binding)| {
      if binding.execution_contract.is_none() {
        return Ok(binding.clone());
      }
      let pin = FlowExecutionBinding {
        definition,
        node: node.key().clone(),
        candidate: candidate.cloned(),
        binding: binding.clone(),
        command_elapsed_limit_millis: None,
        environment: None,
      };
      resolve_binding(&pin, node, choices).map(|pin| pin.binding)
    })
}

/// Qualify one logical slot without changing its published definition.
fn resolve_binding(
  pin: &FlowExecutionBinding,
  node: &FlowNodeDefinition,
  choices: &FactoryConfigurationChoices,
) -> Result<FlowExecutionBinding, ApplicationError> {
  let unavailable = || unavailable_slot(pin);
  let requirement = pin
    .binding
    .execution_contract
    .as_ref()
    .ok_or_else(ApplicationError::invalid)?;
  let implementation = {
    let mut implementations = choices.execution_implementations(requirement);
    let selected = implementations.next().ok_or_else(unavailable)?;
    if implementations.next().is_some() {
      return Err(unavailable());
    }
    selected
  };
  if implementation.tool.identity() != pin.binding.tool.identity()
    || implementation.plugin != pin.binding.plugin
    || implementation.model_or_tool != pin.binding.model_or_tool
    || implementation.build_configuration.project_id() != pin.binding.build_configuration.project_id()
  {
    return Err(unavailable());
  }
  if let Some(field) = implementation.missing_node_prerequisite(node) {
    return Err(FactoryValidationDiagnostics::invalid_binding(
      pin.definition,
      node.key(),
      field,
    ));
  }
  let schema = node
    .outcome(&pin.binding.result_outcome)
    .map(|outcome| outcome.schema())
    .ok_or_else(unavailable)?;
  let mut selected = pin
    .binding
    .with_execution_implementation(implementation.build_configuration.clone(), implementation.tool.clone())
    .map_err(|_| unavailable())?;
  let native_outputs = implementation
    .command
    .as_ref()
    .map(|command| command.outputs.as_slice())
    .or_else(|| {
      implementation
        .compilation
        .as_ref()
        .map(|compiler| compiler.evidence.as_slice())
    })
    .unwrap_or_default();
  for (selected, original) in selected.evidence.iter_mut().zip(&pin.binding.evidence) {
    if native_outputs.contains(original) {
      *selected = original.clone();
    }
  }
  let mut profile_candidate = None;
  let task = if let Some(command) = &implementation.command {
    if pin.candidate.is_some() || !selected.matches_outputs(schema, &command.outputs) {
      return Err(unavailable());
    }
    command.task_digest
  } else if let Some(compiler) = implementation.legacy_command() {
    selected.task_digest = compiler.task_digest;
    if pin.candidate.is_some() || !implementation.matches_command(&selected, schema) {
      return Err(unavailable());
    }
    compiler.task_digest
  } else {
    let compiler = implementation.compilation.as_ref().ok_or_else(unavailable)?;
    let candidate = pin
      .candidate
      .as_ref()
      .and_then(|key| node.profile_selection()?.candidates.get(key))
      .ok_or_else(unavailable)?;
    if !compiler.role_profiles
      || compiler.result_output != pin.binding.result_output
      || compiler.result_output_kind != pin.binding.result_output_kind
      || compiler.evidence != selected.evidence
      || match (&compiler.capture_write_paths, &pin.binding.capture_write_paths) {
        (None, None) => false,
        (Some(ceiling), Some(paths)) => paths
          .iter()
          .any(|path| !ceiling.iter().any(|parent| path.is_within(parent))),
        _ => true,
      }
    {
      return Err(unavailable());
    }
    // MCP verification is an installed option. Preserve the Flow's explicit
    // result verifier; ordinary native results do not opt into that mode.
    if selected.result_tool() != &implementation.tool
      && compiler.mcp_result_tool.as_ref() != Some(selected.result_tool())
    {
      return Err(unavailable());
    }
    profile_candidate = Some(candidate);
    crate::factory_role_task_digest(compiler.task_digest, &candidate.profile)
  };
  selected.task_digest = task;
  if let Some(candidate) = profile_candidate {
    candidate
      .validate_execution_capabilities(choices, &selected)
      .map_err(|_| unavailable())?;
  } else if !choices.supports_build_binding(&selected) {
    return Err(unavailable());
  }
  let command_elapsed_limit_millis = if node.kind() == octacity_server_factory::FlowNodeKind::BuildCommand {
    implementation
      .command
      .as_ref()
      .map(octacity_server_factory::FactoryBuildCommandContract::elapsed_limit_millis)
  } else {
    None
  };
  Ok(octacity_server_factory::FlowExecutionBinding {
    binding: selected,
    command_elapsed_limit_millis,
    ..pin.clone()
  })
}
pub(super) fn unavailable() -> ApplicationError {
  FactoryValidationDiagnostics::unavailable_with_code("/execution_contracts", "execution_contract_unavailable")
}

fn unavailable_slot(pin: &octacity_server_factory::FlowExecutionBinding) -> ApplicationError {
  let field = pin.candidate.as_ref().map_or_else(
    || "/build/execution_contract".to_owned(),
    |candidate| format!("/profile_selection/candidates/{candidate}/build/execution_contract"),
  );
  ApplicationError::FactoryValidation(Box::new(FactoryValidationDiagnostics {
    errors: vec![crate::FactoryValidationIssue {
      field: field.clone(),
      code: "execution_contract_unavailable",
      definition: Some(pin.definition),
      node: Some(pin.node.clone()),
      ..Default::default()
    }],
    unavailable_references: vec![field],
    ..Default::default()
  }))
}
