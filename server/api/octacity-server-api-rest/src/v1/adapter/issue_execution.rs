//! Execution HTTP translation over existing authorized Issue requests and shared publication.
use super::*;
use octacity_server_application::{
  ApplicationError, AuthorizedManagementCommandHandler, AuthorizedManagementQueryHandler, GetIssueExecutionQuery,
  GetIssueWorkExecutionQuery, IssueExecutionRequest, ListIssueExecutionsQuery, ListIssueLegacyWorkQuery,
  PublishIssueExecutionCommand, RequestIssueExecutionCommand,
};
#[path = "issue_execution_journal.rs"]
pub(super) mod journal;
use octacity_server_application::{
  GetIssueExecutionJournalEventQuery, ListIssueExecutionJournalQuery, ReadIssueExecutionJournalEventsQuery,
};

/// Optional execution composition; manual Issue management has no execution dependency.
struct Publication {
  request: Arc<dyn AuthorizedManagementCommandHandler<RequestIssueExecutionCommand, Error = ApplicationError>>,
  publish: Arc<dyn AuthorizedManagementCommandHandler<PublishIssueExecutionCommand, Error = ApplicationError>>,
  timeout: Duration,
  diagnostics: Arc<dyn octacity_server_application::IssueExecutionPreparationDiagnostics>,
}
/// Optional execution services independent of manual Issue management.
pub struct IssueExecutionManagementApplication {
  review: Option<
    Arc<
      dyn AuthorizedManagementQueryHandler<
          octacity_server_application::ReviewIssueExecutionQuery,
          Error = ApplicationError,
        >,
    >,
  >,
  snapshot: Option<
    Arc<
      dyn AuthorizedManagementQueryHandler<
          octacity_server_application::GetIssueExecutionSnapshotQuery,
          Error = ApplicationError,
        >,
    >,
  >,
  legacy: Option<Arc<dyn AuthorizedManagementQueryHandler<ListIssueLegacyWorkQuery, Error = ApplicationError>>>,
  work: Option<Arc<dyn AuthorizedManagementQueryHandler<GetIssueWorkExecutionQuery, Error = ApplicationError>>>,
  journal: Option<Arc<dyn AuthorizedManagementQueryHandler<ListIssueExecutionJournalQuery, Error = ApplicationError>>>,
  journal_events:
    Option<Arc<dyn AuthorizedManagementQueryHandler<ReadIssueExecutionJournalEventsQuery, Error = ApplicationError>>>,
  journal_detail:
    Option<Arc<dyn AuthorizedManagementQueryHandler<GetIssueExecutionJournalEventQuery, Error = ApplicationError>>>,
  publication: Option<Publication>,
  list: Arc<dyn AuthorizedManagementQueryHandler<ListIssueExecutionsQuery, Error = ApplicationError>>,
  get: Arc<dyn AuthorizedManagementQueryHandler<GetIssueExecutionQuery, Error = ApplicationError>>,
}
impl IssueExecutionManagementApplication {
  /// Installs already authorized exact request reads.
  pub fn new<Q>(queries: Arc<Q>) -> Self
  where
    Q: AuthorizedManagementQueryHandler<GetIssueExecutionQuery, Error = ApplicationError>
      + AuthorizedManagementQueryHandler<ListIssueExecutionsQuery, Error = ApplicationError>
      + 'static,
  {
    Self {
      review: None,
      snapshot: None,
      legacy: None,
      work: None,
      journal: None,
      journal_events: None,
      journal_detail: None,
      get: queries.clone(),
      list: queries,
      publication: None,
    }
  }
}
impl IssueExecutionManagementApplication {
  /// Installs read-only snapshot preview/detail using the existing Issue execution owner.
  pub fn with_snapshot_queries<Q>(mut self, queries: Arc<Q>) -> Self
  where
    Q: AuthorizedManagementQueryHandler<octacity_server_application::ReviewIssueExecutionQuery, Error = ApplicationError>
      + AuthorizedManagementQueryHandler<
        octacity_server_application::GetIssueExecutionSnapshotQuery,
        Error = ApplicationError,
      > + 'static,
  {
    self.review = Some(queries.clone());
    self.snapshot = Some(queries);
    self
  }
  /// Reuses the original Work reader and bounded association metadata without enabling admission.
  pub fn with_legacy_work<Q>(mut self, queries: Arc<Q>) -> Self
  where
    Q: AuthorizedManagementQueryHandler<ListIssueLegacyWorkQuery, Error = ApplicationError>
      + AuthorizedManagementQueryHandler<GetIssueWorkExecutionQuery, Error = ApplicationError>
      + 'static,
  {
    self.legacy = Some(queries.clone());
    self.work = Some(queries);
    self
  }
  /// Installs optional journal reads without enabling publication or requiring them for manual tasks.
  pub fn with_journal<Q, E>(mut self, queries: Arc<Q>, events: Arc<E>) -> Self
  where
    Q: AuthorizedManagementQueryHandler<ListIssueExecutionJournalQuery, Error = ApplicationError> + 'static,
    E: AuthorizedManagementQueryHandler<ReadIssueExecutionJournalEventsQuery, Error = ApplicationError>
      + AuthorizedManagementQueryHandler<GetIssueExecutionJournalEventQuery, Error = ApplicationError>
      + 'static,
  {
    self.journal = Some(queries);
    self.journal_events = Some(events.clone());
    self.journal_detail = Some(events);
    self
  }
  /// Installs reviewed reservation and the shared publisher with a bounded HTTP wait.
  pub fn with_publication<C, P>(
    mut self,
    requests: Arc<C>,
    publisher: Arc<P>,
    diagnostics: Arc<dyn octacity_server_application::IssueExecutionPreparationDiagnostics>,
    timeout: Duration,
  ) -> Self
  where
    C: AuthorizedManagementCommandHandler<RequestIssueExecutionCommand, Error = ApplicationError> + 'static,
    P: AuthorizedManagementCommandHandler<PublishIssueExecutionCommand, Error = ApplicationError> + 'static,
  {
    self.publication = Some(Publication {
      request: requests,
      publish: publisher,
      diagnostics,
      timeout,
    });
    self
  }
}
impl ManagementApplication {
  /// Enables execution receipts independently of manual task creation.
  pub fn with_issue_executions(mut self, executions: IssueExecutionManagementApplication) -> Self {
    self.issue_executions = Some(executions);
    self
  }
}
fn endpoints<'a>(
  app: &'a ManagementApplication,
  id: &RequestId,
) -> Result<&'a IssueExecutionManagementApplication, ApiError> {
  app
    .issue_executions
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, id))
}
fn representation(request: &IssueExecutionRequest, id: &RequestId) -> Result<Value, ApiError> {
  let mut value = encode(request, id)?;
  value["state"] = json!(if request.association.is_some() {
    "admitted"
  } else {
    "pending"
  });
  value["run_url"] = json!(
    request
      .association
      .as_ref()
      .map(|a| format!("/api/v1/factory-runs/{}", a.run_id))
  );
  Ok(value)
}
pub(super) async fn get(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue, request)): Path<(String, String, String)>,
) -> Result<axum::response::Response, ApiError> {
  let invalid = || application_error(ApplicationFailure::Invalid, &id);
  let request = endpoints(&app, &id)?
    .get
    .handle_authorized_query(
      &context,
      GetIssueExecutionQuery {
        project_id: project.parse().map_err(|_| invalid())?,
        issue_id: issue.parse().map_err(|_| invalid())?,
        request_id: request.parse().map_err(|_| invalid())?,
      },
    )
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  Ok(([("cache-control", "no-store")], Json(representation(&request, &id)?)).into_response())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct StartRequest {
  target: octacity_server_application::IssueExecutionTarget,
  #[serde(default)]
  classification: Option<Value>,
  #[serde(default)]
  expected_snapshot_digest: Option<octacity_server_application::FactoryDigest>,
}
pub(super) async fn review(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue)): Path<(String, String)>,
  headers: HeaderMap,
  payload: Result<Json<StartRequest>, JsonRejection>,
) -> Result<axum::response::Response, ApiError> {
  let expected = precondition(&headers, &id)?;
  let body = body(payload, &id)?;
  let intent = serde_json::from_value(
    json!({"project_id":project,"issue_id":issue,"expected_version":expected.version(),
    "target":body.target,"classification":body.classification,"expected_snapshot_digest":body.expected_snapshot_digest}),
  )
  .map_err(|_| application_error(ApplicationFailure::Invalid, &id))?;
  let result = endpoints(&app, &id)?
    .review
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, &id))?
    .handle_authorized_query(
      &context,
      octacity_server_application::ReviewIssueExecutionQuery { intent },
    )
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  Ok(
    (
      [
        ("cache-control", "no-store".to_owned()),
        ("etag", format!("\"{}\"", result.version.get())),
      ],
      Json(encode(result, &id)?),
    )
      .into_response(),
  )
}
pub(super) async fn snapshot(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue, request)): Path<(String, String, String)>,
) -> Result<axum::response::Response, ApiError> {
  let invalid = || application_error(ApplicationFailure::Invalid, &id);
  let result = endpoints(&app, &id)?
    .snapshot
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, &id))?
    .handle_authorized_query(
      &context,
      octacity_server_application::GetIssueExecutionSnapshotQuery {
        checked_at: octacity_server_application::Timestamp::from_unix_millis(now_unix_ms(&id)?)
          .map_err(|_| invalid())?,
        execution: GetIssueExecutionQuery {
          project_id: project.parse().map_err(|_| invalid())?,
          issue_id: issue.parse().map_err(|_| invalid())?,
          request_id: request.parse().map_err(|_| invalid())?,
        },
      },
    )
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  Ok(([("cache-control", "no-store")], Json(encode(result, &id)?)).into_response())
}
pub(super) async fn start(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue)): Path<(String, String)>,
  headers: HeaderMap,
  payload: Result<Json<StartRequest>, JsonRejection>,
) -> Result<axum::response::Response, ApiError> {
  let invalid = || application_error(ApplicationFailure::Invalid, &id);
  let expected = precondition(&headers, &id)?;
  let key = idempotency_key(&headers, &id)?;
  let body = body(payload, &id)?;
  let intent: octacity_server_application::RequestIssueExecutionIntent = serde_json::from_value(json!({
    "project_id":project,"issue_id":issue,"expected_version":expected.version(),
    "target":body.target,"classification":body.classification,"expected_snapshot_digest":body.expected_snapshot_digest
  }))
  .map_err(|_| invalid())?;
  let services = endpoints(&app, &id)?
    .publication
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, &id))?;
  let outcome = services
    .request
    .handle_authorized_command(
      &context,
      RequestIssueExecutionCommand {
        intent,
        idempotency_key: key.as_str().parse().map_err(|_| invalid())?,
        requested_at: octacity_server_application::Timestamp::from_unix_millis(now_unix_ms(&id)?)
          .map_err(|_| invalid())?,
      },
    )
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  let generation = services
    .diagnostics
    .observe_preparation(&context, &outcome.request)
    .await
    .map_err(|error| application_error(error.classification(), &id))?;
  let command = PublishIssueExecutionCommand::new(
    outcome.request.intent.project_id,
    outcome.request.intent.issue_id,
    outcome.request.id,
    outcome
      .request
      .effective_classification()
      .cloned()
      .ok_or_else(invalid)?,
  )
  .with_preparation_observation(generation);
  let publisher = services.publish.clone();
  let diagnostics = services.diagnostics.clone();
  let publication_context = context.clone();
  // The HTTP wait bounds acknowledgement, not the leased preparation. Dropping
  // this JoinHandle detaches a bounded task; replay still uses the same owner.
  let mut task = tokio::spawn(async move {
    let outcome = match tokio::time::timeout(
      octacity_server_application::ISSUE_EXECUTION_PUBLICATION_DEADLINE,
      publisher.handle_authorized_command(&publication_context, command.clone()),
    )
    .await
    {
      Ok(result) => result.map_err(octacity_server_application::IssueExecutionPublicationError::Failed),
      Err(_) => Err(octacity_server_application::IssueExecutionPublicationError::TimedOut),
    };
    octacity_server_application::observe_issue_execution_publication(
      outcome,
      diagnostics.as_ref(),
      &publication_context,
      command,
    )
    .await
  });
  let publication = tokio::time::timeout(services.timeout, &mut task)
    .await
    .ok()
    .and_then(Result::ok);
  let request = match publication {
    Some(Ok(request)) => request,
    Some(Err(error))
      if !error.application().is_some_and(|e| {
        matches!(
          e.classification(),
          ApplicationFailure::Unavailable | ApplicationFailure::Conflict
        )
      }) =>
    {
      return Err(authorized_handler_error(error, &id));
    }
    // Publication may already have linked before its acknowledgement was lost.
    // Read current authority rather than returning the original unassociated reservation snapshot.
    _ => endpoints(&app, &id)?
      .get
      .handle_authorized_query(
        &context,
        GetIssueExecutionQuery {
          project_id: outcome.request.intent.project_id,
          issue_id: outcome.request.intent.issue_id,
          request_id: outcome.request.id,
        },
      )
      .await
      .map_err(|e| authorized_handler_error(e, &id))?,
  };
  let status = if request.association.is_none() {
    StatusCode::ACCEPTED
  } else if outcome.disposition == octacity_server_application::StoreMutationDisposition::Applied {
    StatusCode::CREATED
  } else {
    StatusCode::OK
  };
  Ok(
    (
      status,
      [
        ("cache-control", "no-store".to_owned()),
        (
          "location",
          format!("/api/v1/projects/{project}/issues/{issue}/executions/{}", request.id),
        ),
      ],
      Json(json!({"disposition":encode(outcome.disposition,&id)?,"resource":representation(&request,&id)?})),
    )
      .into_response(),
  )
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct HistoryParameters {
  after: Option<String>,
  limit: Option<u16>,
}
pub(super) async fn list(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue)): Path<(String, String)>,
  parameters: Result<Query<HistoryParameters>, QueryRejection>,
) -> Result<axum::response::Response, ApiError> {
  let invalid = || application_error(ApplicationFailure::Invalid, &id);
  let Query(parameters) = parameters.map_err(|_| invalid())?;
  let query = ListIssueExecutionsQuery::try_new(
    project.parse().map_err(|_| invalid())?,
    issue.parse().map_err(|_| invalid())?,
    parameters.after,
    parameters.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
  )
  .map_err(|e| application_error(e.classification(), &id))?;
  let page = endpoints(&app, &id)?
    .list
    .handle_authorized_query(&context, query)
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  let items = page
    .items
    .iter()
    .map(|r| representation(r, &id))
    .collect::<Result<Vec<_>, _>>()?;
  Ok(
    (
      [("cache-control", "no-store")],
      Json(json!({"items":items,"next_cursor":page.next_cursor,
    "observation":page.observation,"watermark":page.watermark,"issue_version":page.issue_version})),
    )
      .into_response(),
  )
}

pub(super) async fn legacy_list(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue)): Path<(String, String)>,
  parameters: Result<Query<HistoryParameters>, QueryRejection>,
) -> Result<axum::response::Response, ApiError> {
  let invalid = || application_error(ApplicationFailure::Invalid, &id);
  let Query(parameters) = parameters.map_err(|_| invalid())?;
  let query = ListIssueLegacyWorkQuery::try_new(
    project.parse().map_err(|_| invalid())?,
    issue.parse().map_err(|_| invalid())?,
    parameters.after,
    parameters.limit.unwrap_or(DEFAULT_PAGE_LIMIT),
  )
  .map_err(|e| application_error(e.classification(), &id))?;
  let page = endpoints(&app, &id)?
    .legacy
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, &id))?
    .handle_authorized_query(&context, query)
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  Ok(([("cache-control", "no-store")], Json(encode(page, &id)?)).into_response())
}
pub(super) async fn work(
  State(app): State<Arc<ManagementApplication>>,
  Extension(crate::ManagementRequest(id, context)): Extension<crate::ManagementRequest>,
  Path((project, issue, work)): Path<(String, String, String)>,
) -> Result<axum::response::Response, ApiError> {
  let invalid = || application_error(ApplicationFailure::Invalid, &id);
  let query = GetIssueWorkExecutionQuery {
    project_id: project.parse().map_err(|_| invalid())?,
    issue_id: issue.parse().map_err(|_| invalid())?,
    work_id: work.parse().map_err(|_| invalid())?,
  };
  let projection = endpoints(&app, &id)?
    .work
    .as_ref()
    .ok_or_else(|| application_error(ApplicationFailure::Unavailable, &id))?
    .handle_authorized_query(&context, query)
    .await
    .map_err(|e| authorized_handler_error(e, &id))?;
  Ok(([("cache-control", "no-store")], Json(encode(projection, &id)?)).into_response())
}
