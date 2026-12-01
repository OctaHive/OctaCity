pub(crate) mod factory_authoring_capabilities;
pub(crate) mod factory_configuration_choices;
pub(crate) mod factory_configuration_cqrs;
pub(crate) mod factory_configuration_policies;
pub(crate) mod factory_constraints;
pub(crate) mod factory_definition_deletion;
pub(crate) mod factory_discovery;
pub(crate) mod factory_flow_definition;
pub(crate) mod factory_presets;
pub(crate) mod factory_project_policies;
#[cfg(test)]
pub(crate) mod tests;

/// Resolves the visible Project baseline before validating the replacement document.
async fn publication_preview_baseline<V: Copy + PartialEq>(
  policy: &dyn crate::ManagementAuthorizationPolicy,
  context: &crate::ManagementRequestContext,
  kind: crate::ManagementResourceKind,
  id: impl ToString,
  expected: Option<V>,
  current: impl std::future::Future<Output = Result<Option<V>, octacity_server_store::StoreError>>,
) -> Result<Option<V>, crate::ApplicationError> {
  let actual = if factory_configuration_choices::require_visible_reference(policy, context, kind, id)
    .await
    .is_ok()
  {
    current.await?
  } else {
    None
  };
  if expected.is_some_and(|version| Some(version) != actual) {
    return Err(crate::ApplicationError::PreconditionFailed);
  }
  Ok(actual)
}
