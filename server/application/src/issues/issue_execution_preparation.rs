//! Completion diagnostics for an already reserved Issue request, independent of HTTP acknowledgement.
use crate::*;
pub use octacity_server_store::{
  IssueExecutionPreparationBlocker, IssueExecutionPreparationFailure,
  ProjectTextPreparationFence as IssueExecutionPreparationFence,
};
use octacity_server_store::{IssueExecutionStore, RecordIssueExecutionBlocker};
use std::sync::Arc;

/// Internal completion port; it can only annotate an original scoped request.
#[async_trait::async_trait]
pub trait IssueExecutionPreparationDiagnostics: Send + Sync {
  /// Completes a scoped journal read before the task can return a pending acknowledgement.
  /// None is proven absence; a failed read must not start background publication.
  async fn observe_preparation(
    &self,
    context: &ManagementRequestContext,
    request: &IssueExecutionRequest,
  ) -> Result<Option<u64>, ApplicationError>;
  /// Retains a safe observation under the invocation's completed read or actual ownership.
  /// Replayed means an active/newer owner, later observation or admitted association won.
  async fn record_failure(
    &self,
    context: &ManagementRequestContext,
    command: &PublishIssueExecutionCommand,
    failure: IssueExecutionPreparationFailure,
  ) -> Result<IssueExecutionOutcome, ApplicationError>;
}
/// Writes diagnostics through the same request owner and trusted clock.
pub struct StoreIssueExecutionPreparationDiagnostics<S, F> {
  store: Arc<S>,
  factory: Arc<F>,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<S, F> StoreIssueExecutionPreparationDiagnostics<S, F> {
  /// Shares the scoped request owner and existing input journal; creates no execution or queue.
  pub fn new(store: Arc<S>, factory: Arc<F>, clock: Arc<dyn FactoryExecutionClock>) -> Self {
    Self { store, factory, clock }
  }
}
#[async_trait::async_trait]
impl<S: IssueExecutionStore, F: octacity_server_store::ProjectTextInputStore> IssueExecutionPreparationDiagnostics
  for StoreIssueExecutionPreparationDiagnostics<S, F>
{
  async fn observe_preparation(
    &self,
    context: &ManagementRequestContext,
    request: &IssueExecutionRequest,
  ) -> Result<Option<u64>, ApplicationError> {
    Ok(
      self
        .factory
        .project_text_preparation(
          request.intent.project_id,
          &context.security_scope().to_store(),
          &request.admission_key(),
        )
        .await?
        .map(|preparation| preparation.generation),
    )
  }
  async fn record_failure(
    &self,
    context: &ManagementRequestContext,
    command: &PublishIssueExecutionCommand,
    failure: IssueExecutionPreparationFailure,
  ) -> Result<IssueExecutionOutcome, ApplicationError> {
    Ok(
      self
        .store
        .record_issue_execution_blocker(crate::management_security::audited_mutation(
          context,
          RecordIssueExecutionBlocker {
            project_id: command.project_id,
            issue_id: command.issue_id,
            request_id: command.request_id,
            preparation_fence: command.preparation_fence()?,
            blocker: IssueExecutionPreparationBlocker::Failed {
              failure,
              observed_at: self.clock.now()?,
            },
          },
        )?)
        .await?,
    )
  }
}
/// Private execution outcome; the application records only its closed public classification.
#[derive(Debug)]
pub enum IssueExecutionPublicationError {
  /// Original authorized handler failure, never serialized into request metadata.
  Failed(ManagementHandlerError<ApplicationError>),
  /// The execution task reached its original time bound.
  TimedOut,
}
/// Observes completion inside the detached task so a late error is never just its discarded return value.
pub async fn observe_issue_execution_publication(
  outcome: Result<IssueExecutionRequest, IssueExecutionPublicationError>,
  diagnostics: &dyn IssueExecutionPreparationDiagnostics,
  context: &ManagementRequestContext,
  command: PublishIssueExecutionCommand,
) -> Result<IssueExecutionRequest, ManagementHandlerError<ApplicationError>> {
  let (error, failure) = match outcome {
    Ok(request) => return Ok(request),
    Err(IssueExecutionPublicationError::Failed(error)) => {
      let failure = match error.application().map(ApplicationError::classification) {
        None => IssueExecutionPreparationFailure::Forbidden,
        Some(ApplicationFailure::Invalid) => IssueExecutionPreparationFailure::InvalidRequest,
        Some(ApplicationFailure::NotFound) => IssueExecutionPreparationFailure::NotFound,
        Some(ApplicationFailure::Conflict | ApplicationFailure::PreconditionFailed) => {
          IssueExecutionPreparationFailure::Conflict
        }
        Some(ApplicationFailure::CapabilityUnavailable) => IssueExecutionPreparationFailure::CapabilityUnavailable,
        Some(ApplicationFailure::Unavailable) => IssueExecutionPreparationFailure::Unavailable,
        Some(ApplicationFailure::Internal) => IssueExecutionPreparationFailure::Internal,
      };
      (error, failure)
    }
    Err(IssueExecutionPublicationError::TimedOut) => (
      ManagementHandlerError::Application(ApplicationError::unavailable()),
      IssueExecutionPreparationFailure::TimedOut,
    ),
  };
  match diagnostics.record_failure(context, &command, failure).await {
    Ok(outcome)
      if outcome.disposition == StoreMutationDisposition::Replayed || outcome.request.association.is_some() =>
    {
      return Ok(outcome.request);
    }
    Err(_) => tracing::warn!(?failure, request_id = %command.request_id, "could not retain Issue preparation failure"),
    _ => {}
  }
  Err(error)
}
