//! Transport adapter for confirmed Project-owned Flow/Configuration deletion.
use super::*;
use octacity_server_application::{DeleteFactoryDefinitionCommand, FactoryDefinitionKind};

impl ManagementApplication {
  /// Installs ordinary authorized deletion without changing retained read endpoints.
  pub fn with_factory_definition_deletion<C>(mut self, commands: Arc<C>) -> Self
  where
    C: octacity_server_application::AuthorizedManagementCommandHandler<
        DeleteFactoryDefinitionCommand,
        Error = octacity_server_application::ApplicationError,
      > + 'static,
  {
    self.factory.delete_definition = Some(commands);
    self
  }
}

pub(super) async fn flow(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, resource)): Path<(String, String)>,
  headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
  delete(
    app,
    id,
    context,
    project,
    resource,
    headers,
    FactoryDefinitionKind::Flow,
  )
  .await
}
pub(super) async fn configuration(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, resource)): Path<(String, String)>,
  headers: HeaderMap,
) -> Result<impl IntoResponse, ApiError> {
  delete(
    app,
    id,
    context,
    project,
    resource,
    headers,
    FactoryDefinitionKind::Configuration,
  )
  .await
}
async fn delete(
  app: Arc<ManagementApplication>,
  id: RequestId,
  context: octacity_server_application::ManagementRequestContext,
  project: String,
  resource: String,
  headers: HeaderMap,
  kind: FactoryDefinitionKind,
) -> Result<impl IntoResponse, ApiError> {
  let key = idempotency_key(&headers, &id)?;
  let expected = precondition(&headers, &id)?;
  let command = app
    .inputs
    .delete_factory_definition(
      &project,
      kind,
      &resource,
      expected.version(),
      key.as_str(),
      now_unix_ms(&id)?,
    )
    .map_err(|error| invalid_input(error, &id))?;
  let handler = app
    .factory
    .delete_definition
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, &id))?;
  let outcome = handler
    .handle_authorized_command(&context, command)
    .await
    .map_err(|error| authorized_handler_error(error, &id))?;
  Ok(([("cache-control", "no-store")], Json(encode(outcome, &id)?)))
}
