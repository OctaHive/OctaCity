use super::*;
use octacity_server_application::{
  IssueExecutionPreparationBlocker, IssueExecutionPreparationDiagnostics, IssueExecutionPreparationFailure,
};

struct DelayedFailure {
  request: Mutex<IssueExecutionRequest>,
  release: tokio::sync::Notify,
}
#[async_trait]
impl ManagementCommandUseCase<PublishIssueExecutionCommand> for DelayedFailure {
  type Error = ApplicationError;
  async fn execute_management_command(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    _: PublishIssueExecutionCommand,
  ) -> Result<IssueExecutionRequest, ApplicationError> {
    self.release.notified().await;
    Err(ApplicationError::invalid())
  }
}
#[async_trait]
impl ManagementQueryUseCase<GetIssueExecutionQuery> for DelayedFailure {
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    _: GetIssueExecutionQuery,
  ) -> Result<IssueExecutionRequest, ApplicationError> {
    Ok(self.request.lock().unwrap().clone())
  }
}
#[async_trait]
impl ManagementQueryUseCase<ListIssueExecutionsQuery> for DelayedFailure {
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    _: ListIssueExecutionsQuery,
  ) -> Result<IssueExecutionHistoryPage, ApplicationError> {
    Ok(IssueExecutionHistoryPage {
      items: vec![self.request.lock().unwrap().clone()],
      next_cursor: None,
      observation: "request-watermark-v1",
      watermark: 1,
      issue_version: execution().intent.expected_version,
    })
  }
}
#[async_trait]
impl IssueExecutionPreparationDiagnostics for DelayedFailure {
  async fn observe_preparation(
    &self,
    _: &ManagementRequestContext,
    _: &IssueExecutionRequest,
  ) -> Result<Option<u64>, ApplicationError> {
    Ok(None)
  }
  async fn record_failure(
    &self,
    _: &ManagementRequestContext,
    command: &PublishIssueExecutionCommand,
    failure: IssueExecutionPreparationFailure,
  ) -> Result<IssueExecutionOutcome, ApplicationError> {
    assert_eq!(command.request_id.to_string(), EXECUTION);
    let mut request = self.request.lock().unwrap();
    let disposition = request.record_preparation_blocker(
      IssueExecutionPreparationBlocker::Failed {
        failure,
        observed_at: octacity_server_application::Timestamp::from_unix_millis(11).unwrap(),
      },
      octacity_server_application::IssueExecutionPreparationFence::Absent,
      None,
    )?;
    Ok(IssueExecutionOutcome {
      disposition,
      request: request.clone(),
    })
  }
}
fn delayed_routes(publication: Arc<DelayedFailure>) -> axum::Router {
  let policy = Arc::new(TrustedNetworkManagementPolicy);

  execution_routes(
    IssueExecutionManagementApplication::new(Arc::new(AuthorizedQueryHandler::new(
      policy.clone(),
      publication.clone(),
    )))
    .with_publication(
      Arc::new(AuthorizedCommandHandler::new(policy.clone(), Arc::new(ExecutionStart))),
      Arc::new(AuthorizedCommandHandler::new(policy, publication.clone())),
      publication.clone(),
      std::time::Duration::from_millis(5),
    ),
  )
}
fn delayed_publication() -> Arc<DelayedFailure> {
  Arc::new(DelayedFailure {
    request: Mutex::new(execution()),
    release: tokio::sync::Notify::new(),
  })
}
async fn retained_blocker(routes: axum::Router) -> serde_json::Value {
  tokio::time::timeout(std::time::Duration::from_secs(1), async {
    loop {
      let response = routes
        .clone()
        .oneshot(empty_request(
          "GET",
          &format!("{}/{ISSUE}/executions/{EXECUTION}", root()),
          None,
        ))
        .await
        .unwrap();
      assert_eq!(response.status(), StatusCode::OK);
      let resource = document(response).await;
      if resource.get("preparation_blocker").is_some() {
        break resource;
      }
      tokio::time::sleep(std::time::Duration::from_millis(1)).await;
    }
  })
  .await
  .expect("a late failure must be retained after the HTTP wait ends")
}
#[tokio::test]
async fn delayed_publication_error_after_202_is_retained_on_the_issue_request() {
  let publication = delayed_publication();
  let routes = delayed_routes(publication.clone());
  let response = routes
    .clone()
    .oneshot(json_request(
      "POST",
      &format!("{}/{ISSUE}/executions", root()),
      "start-reviewed",
      Some("\"2\""),
      &execution_body(),
    ))
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::ACCEPTED);
  assert_eq!(document(response).await["resource"]["state"], "pending");
  publication.release.notify_one();
  let resource = retained_blocker(routes).await;
  assert_eq!(resource["preparation_blocker"]["kind"], "failed");
  assert_eq!(resource["preparation_blocker"]["failure"], "invalid_request");
  assert!(resource["association"].is_null());
  assert_json_matches_component(&openapi_document(), "IssueExecutionResource", &resource);
}

#[tokio::test(start_paused = true)]
async fn publication_deadline_after_202_is_retained_on_the_issue_request() {
  let publication = delayed_publication();
  let routes = delayed_routes(publication);
  let response = routes
    .clone()
    .oneshot(json_request(
      "POST",
      &format!("{}/{ISSUE}/executions", root()),
      "start-reviewed",
      Some("\"2\""),
      &execution_body(),
    ))
    .await
    .unwrap();
  assert_eq!(response.status(), StatusCode::ACCEPTED);
  tokio::time::advance(octacity_server_application::ISSUE_EXECUTION_PUBLICATION_DEADLINE).await;
  let resource = retained_blocker(routes).await;
  assert_eq!(resource["preparation_blocker"]["kind"], "failed");
  assert_eq!(resource["preparation_blocker"]["failure"], "timed_out");
  assert!(resource["association"].is_null());
  assert_json_matches_component(&openapi_document(), "IssueExecutionResource", &resource);
}
