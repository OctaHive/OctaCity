use super::*;
use octacity_server_application::{
  GetProjectEnvironmentBindingsQuery, GetProjectPolicyQuery, ProjectPolicyLayer, ProjectPolicySnapshot,
};

#[async_trait]
impl ManagementQueryUseCase<GetProjectPolicyQuery> for RecordingApplication {
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    query: GetProjectPolicyQuery,
  ) -> Result<ProjectPolicySnapshot, Self::Error> {
    self.record("get_project_policy");
    if !self.successful_workflow {
      return Err(ApplicationError::unavailable());
    }
    let mut definition = request_examples()
      .into_iter()
      .find(|(name, _)| *name == "PublishProjectPolicyRequest")
      .unwrap()
      .1["policy"]
      .clone();
    definition["execution_targets"] = serde_json::json!({"mode":"replace","value":[]});
    let layer = ProjectPolicyLayer {
      project_id: query.project_id,
      parent_id: None,
      version: serde_json::from_value(serde_json::json!(3)).unwrap(),
      definition: serde_json::from_value(definition).unwrap(),
    };
    Ok(ProjectPolicySnapshot {
      project_id: query.project_id,
      version: layer.version,
      definition: layer.definition.clone(),
      effective: octacity_server_application::resolve_project_policy(&[layer]).unwrap(),
    })
  }
}

#[tokio::test]
async fn current_project_policy_is_returned_without_caching_through_its_authorized_route() {
  let application = Arc::new(RecordingApplication::successful_workflow());
  let routes = management_router_with_application(
    || true,
    recording_management_application(application.clone(), application.clone()),
  );
  let response = routes
    .oneshot(empty_request(
      "GET",
      "/api/v1/projects/11111111-1111-4111-8111-111111111111/policy",
      None,
    ))
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
  assert_eq!(response.headers()["cache-control"], "no-store");
  let body: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
  assert_eq!(body["version"], 3);
  assert_eq!(body["effective"]["sources"][0]["version"], 3);
  assert_eq!(
    body["definition"]["artifacts"]["value"],
    body["effective"]["policy"]["artifacts"]
  );
  assert_json_matches_component(&openapi_document(), "ProjectPolicySnapshot", &body);
  assert_eq!(*application.calls.lock().unwrap(), ["get_project_policy"]);
}

#[tokio::test]
async fn project_environment_bindings_are_read_from_the_requested_policy_version() {
  let application = Arc::new(RecordingApplication::successful_workflow());
  let routes = management_router_with_application(
    || true,
    recording_management_application(application.clone(), application.clone()),
  );
  let response = routes
    .oneshot(empty_request(
      "GET",
      "/api/v1/projects/11111111-1111-4111-8111-111111111111/policy-versions/2/environment-bindings",
      None,
    ))
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::OK);
  assert_eq!(response.headers()["cache-control"], "no-store");
  let body: serde_json::Value = serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
  assert_eq!(body["reviewed"]["execution"]["commands"], serde_json::json!(["test"]));
  assert_json_matches_component(&openapi_document(), "ProjectEnvironmentBindings", &body);
  assert_eq!(*application.calls.lock().unwrap(), ["get_project_environment_bindings"]);
}

#[async_trait]
impl ManagementQueryUseCase<GetProjectEnvironmentBindingsQuery> for RecordingApplication {
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    query: GetProjectEnvironmentBindingsQuery,
  ) -> Result<<GetProjectEnvironmentBindingsQuery as Query>::Outcome, Self::Error> {
    self.record("get_project_environment_bindings");
    if !self.successful_workflow {
      return Err(ApplicationError::unavailable());
    }
    let task = if query.version.get() == 2 { "test" } else { "package" };
    Ok(
      serde_json::from_value(serde_json::json!({
        "reviewed": {
          "version": "v1", "execution": {"commands": [task]},
          "base_image": format!("fixture/image@sha256:{}", "a".repeat(64)),
          "platform": {"os": "linux", "architecture": "amd64"},
          "dependency_inputs": [], "allowed_sources": [],
          "limits": {"cpu_millis": 2000, "memory_bytes": 1073741824, "disk_bytes": 1073741824, "elapsed_millis": 90000}
        }
      }))
      .unwrap(),
    )
  }
}
