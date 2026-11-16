//! Confirmed authoring deletion shares the ordinary Project management boundary.
use crate::*;
use octacity_server_store::{DeleteFactoryDefinition, DeleteFactoryDefinitionOutcome, FactoryDefinitionStore};
use std::sync::Arc;

/// Removes an authoring identity from future use without deleting immutable history.
#[derive(Clone, Debug)]
pub struct DeleteFactoryDefinitionCommand {
  /// Validated resource, baseline and replay identity.
  pub request: DeleteFactoryDefinition,
}
impl Command for DeleteFactoryDefinitionCommand {
  type Outcome = DeleteFactoryDefinitionOutcome;
}
impl ManagementAuthorizationTarget for DeleteFactoryDefinitionCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::Delete, ManagementResourceKind::Project);
  fn management_resource(&self) -> ManagementResourceResult {
    crate::management_security::instance_resource(ManagementResourceKind::Project, self.request.project_id)
  }
}
/// Performs only an audited lifecycle mutation; never resolves or executes a Flow.
pub struct FactoryDefinitionDeletionHandlers<S> {
  store: Arc<S>,
}
impl<S> FactoryDefinitionDeletionHandlers<S> {
  /// Reuses the composition root's existing durable store.
  pub fn new(store: Arc<S>) -> Self {
    Self { store }
  }
}
#[async_trait::async_trait]
impl<S: FactoryDefinitionStore> ManagementCommandUseCase<DeleteFactoryDefinitionCommand>
  for FactoryDefinitionDeletionHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_command(
    &self,
    context: &ManagementRequestContext,
    grant: &ManagementAuthorizationGrant,
    command: DeleteFactoryDefinitionCommand,
  ) -> Result<DeleteFactoryDefinitionOutcome, ApplicationError> {
    let visibility = grant
      .visibility_for::<ListProjectsQuery>()
      .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?;
    if !visibility.allows(&command.request.project_id) {
      return Err(
        octacity_server_store::StoreError::NotFound {
          entity: octacity_server_domain::EntityKind::Project,
        }
        .into(),
      );
    }
    Ok(
      self
        .store
        .delete_factory_definition(crate::management_security::audited_mutation(context, command.request)?)
        .await?,
    )
  }
}
