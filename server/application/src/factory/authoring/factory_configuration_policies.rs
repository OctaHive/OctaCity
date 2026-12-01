//! Exact Project policy resolution for Configuration management; defaults never repin a document.
use crate::{ApplicationError, FactoryConfigurationValidation, FactoryValidationDiagnostics};
use octacity_server_domain::ProjectId;
use octacity_server_factory::*;
use octacity_server_store::{FactoryProjectPolicyStore, FactoryResolvedConfigurationPolicies};

pub(crate) async fn resolve_for_publication(
  owner: Option<&dyn FactoryProjectPolicyStore>,
  policy: &dyn crate::ManagementAuthorizationPolicy,
  context: &crate::ManagementRequestContext,
  project: ProjectId,
  draft: &mut FactoryConfigurationDraft,
  choices: &FactoryConfigurationChoices,
) -> Result<Option<Box<FactoryResolvedConfigurationPolicies>>, ApplicationError> {
  let Some(owner) = owner else {
    return Ok(None);
  };
  crate::factory::authoring::factory_configuration_choices::require_visible_reference(
    policy,
    context,
    crate::ManagementResourceKind::Project,
    project,
  )
  .await?;
  let bindings = draft
    .resolve_policy_bindings(project, choices)
    .map_err(FactoryValidationDiagnostics::from_factory_error)?;
  let policies = octacity_server_store::resolve_factory_policy_bindings(
    owner,
    project,
    &bindings.admission_policy,
    &bindings.permission_ceiling,
  )
  .await?
  .map_err(prerequisite)?;
  if !crate::factory::authoring::factory_project_policies::access_fits_choices(&policies.access_profile, choices) {
    return Err(access_limit());
  }
  draft.admission_policy = FactoryPolicySelection::Project {
    project_policy: policies.launch_policy.reference().clone(),
  };
  draft.permission_ceiling = FactoryPolicySelection::Project {
    project_policy: policies.access_profile.reference().clone(),
  };
  Ok(Some(policies))
}

pub(crate) fn prerequisite(missing: octacity_server_store::FactoryPolicyPrerequisite) -> ApplicationError {
  FactoryValidationDiagnostics::unavailable_with_code(missing.field(), missing.reason())
}

pub(crate) fn validate(
  configuration: FactoryConfiguration,
  policies: Option<&FactoryResolvedConfigurationPolicies>,
) -> Result<FactoryConfigurationValidation, ApplicationError> {
  if policies.is_none() && configuration.admission_policy().project_policy().is_some() {
    return Err(FactoryValidationDiagnostics::unavailable("/admission_policy"));
  }
  if let Some(policies) = policies {
    crate::factory::validation::factory_access_profile_compatibility::validate_configuration(
      &configuration,
      &policies.access_profile,
    )?;
  }
  let mut diagnostics = FactoryValidationDiagnostics::for_configuration(&configuration);
  if let Some(policies) = policies {
    for node in &mut diagnostics.effective_permissions {
      node.permissions = node
        .permissions
        .intersection(&policies.access_profile.definition().permissions);
      node.sources.push("project_policy");
      node.unresolved_sources.retain(|source| *source != "project_policy");
      for profile in &mut node.profiles {
        profile.permissions = profile.permissions.intersection(&node.permissions);
        profile.sources.push("project_policy");
      }
    }
  }
  Ok(FactoryConfigurationValidation {
    configuration,
    diagnostics,
  })
}

fn access_limit() -> ApplicationError {
  ApplicationError::FactoryValidation(Box::new(FactoryValidationDiagnostics::single_issue(
    "/permission_ceiling",
    "permission_exceeds_ceiling",
    Some("installed_runtime_policy"),
  )))
}
