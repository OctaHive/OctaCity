//! Terminal accounting for a refused assignment or Agent-confirmed startup refusal.
use crate::{
  FactoryNodeBuildOutputObservation, FactoryNodeBuildOutputSource, FactoryTerminalBuildUsage,
  OrdinaryBuildApplicationError,
};
use async_trait::async_trait;
use octacity_server_domain::{AttemptId, BuildId};
use octacity_server_factory::BudgetUsage;
use octacity_server_store::{
  BuildQueryStore, JobEventReadStore, JobEventReadVisibility, MAX_JOB_EVENT_READ_PAGE_SIZE, ReadJobEvents,
};
use std::sync::Arc;

/// Shares preparation accounting across installed model and command verifiers.
/// Missing runner reports alone never establish zero model consumption.
pub struct FactoryPreparationAwareBuildOutputs<B, O, E> {
  builds: Arc<B>,
  source: Arc<O>,
  events: Arc<E>,
}
impl<B, O, E> FactoryPreparationAwareBuildOutputs<B, O, E> {
  /// Uses the existing ordinary Build and durable Job-event journals.
  pub fn new(builds: Arc<B>, source: Arc<O>, events: Arc<E>) -> Self {
    Self { builds, source, events }
  }
}
#[async_trait]
impl<B: BuildQueryStore, O: FactoryNodeBuildOutputSource, E: JobEventReadStore> FactoryNodeBuildOutputSource
  for FactoryPreparationAwareBuildOutputs<B, O, E>
{
  async fn terminal_usage(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<BudgetUsage, OrdinaryBuildApplicationError> {
    self
      .terminal_consumption(build, attempt)
      .await
      .map(|consumption| consumption.usage)
  }
  async fn terminal_consumption(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<FactoryTerminalBuildUsage, OrdinaryBuildApplicationError> {
    match self.source.terminal_consumption(build, attempt).await {
      Err(OrdinaryBuildApplicationError::Unavailable) => self.preparation_usage(build, attempt).await,
      result => result,
    }
  }
  async fn published_outputs(
    &self,
    build: BuildId,
    attempt: AttemptId,
    maximum: u64,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    self.source.published_outputs(build, attempt, maximum).await
  }

  async fn published_outputs_with_validation(
    &self,
    build: BuildId,
    attempt: AttemptId,
    maximum: u64,
    validation: &crate::FactoryProtectedValidationMaterialization,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    self
      .source
      .published_outputs_with_validation(build, attempt, maximum, validation)
      .await
  }
}

impl<B: BuildQueryStore, O, E: JobEventReadStore> FactoryPreparationAwareBuildOutputs<B, O, E> {
  async fn preparation_usage(
    &self,
    build: BuildId,
    id: AttemptId,
  ) -> Result<FactoryTerminalBuildUsage, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, Unavailable};
    use octacity_protocol::{AgentLifecycleEvent, AttemptEventKind, JobLifecycleState};
    use octacity_server_job::{JobFailureClass, JobState};
    let attempt = self.builds.latest_attempt(build).await.map_err(|_| Unavailable)?;
    // A previous Attempt may have consumed model resources. Its missing reports
    // cannot be replaced by the latest Attempt's positive startup evidence.
    if attempt.id != id
      || attempt.build_id != build
      || attempt.retry_of_attempt_id.is_some()
      || attempt.number.get() != 1
      || attempt.jobs.len() != 1
    {
      return Err(Unavailable);
    }
    let job = &attempt.jobs[0];
    let terminal = job.terminal.as_ref().ok_or(Unavailable)?;
    let preparation_timeout = terminal.timed_out && terminal.failure_class == Some(JobFailureClass::Execution);
    let infrastructure_failure = !terminal.timed_out && terminal.failure_class == Some(JobFailureClass::Infrastructure);
    if job.attempt_id != id
      || job.state != JobState::Failed
      || terminal.state != job.state
      || !(infrastructure_failure || preparation_timeout)
      || job.assignment.is_none()
    {
      return Err(Unavailable);
    }
    // The coordinator commits this fact only while rejecting delivery, with
    // no acknowledged Agent events. It survives restart independently of logs.
    if terminal.assignment_not_delivered {
      return if infrastructure_failure && job.event_cursor == 0 {
        Ok(FactoryTerminalBuildUsage {
          usage: BudgetUsage::default(),
          execution_not_started: true,
          credential_check_failed: false,
          credential_check_failure: None,
          environment_failure: None,
        })
      } else {
        Err(Unavailable)
      };
    }
    if job.event_cursor == 0 || job.event_cursor > MAX_JOB_EVENT_READ_PAGE_SIZE as u64 {
      return Err(Unavailable);
    }
    let page = self
      .events
      .read_job_events(
        ReadJobEvents::new(
          job.id(),
          0,
          MAX_JOB_EVENT_READ_PAGE_SIZE as u16,
          JobEventReadVisibility::restricted([job.id()]).map_err(|_| Invalid)?,
        )
        .map_err(|_| Invalid)?,
      )
      .await
      .map_err(|_| Unavailable)?;
    if page.cursor != job.event_cursor || page.events.len() as u64 != job.event_cursor {
      return Err(Unavailable);
    }
    let mut elapsed = None;
    let mut credential_check_failed = false;
    let mut credential_check_failure = None;
    let mut environment_failure = None;
    let mut cleaning = false;
    for (index, event) in page.events.iter().enumerate() {
      if event.sequence().get() != index as u64 + 1
        || event.kind().as_str() != "agent"
        || event.occurred_at() < job.created_at
        || event.occurred_at() > terminal.completed_at
      {
        return Err(Unavailable);
      }
      match serde_json::from_value::<AttemptEventKind>(event.payload().clone()).map_err(|_| Unavailable)? {
        AttemptEventKind::Agent {
          event: AgentLifecycleEvent::StateChanged {
            state: JobLifecycleState::Preparing,
          },
        } if index == 0 => {}
        AttemptEventKind::Agent {
          event: AgentLifecycleEvent::ExecutionNotStarted { elapsed_millis, reason },
        } if index > 0 && elapsed.is_none() && !cleaning => {
          elapsed = Some(elapsed_millis);
          use octacity_protocol::ExecutionPreparationFailure as Wire;
          use octacity_server_factory::CredentialCheckFailure as Cause;
          use octacity_server_factory::EnvironmentPreparationFailure as Environment;
          environment_failure = match reason {
            Wire::ImageNotCached => Some(Environment::ImageNotCached),
            Wire::ImageRegistry => Some(Environment::ImageRegistry),
            Wire::ImageIntegrity => Some(Environment::ImageIntegrity),
            Wire::ImageCache => Some(Environment::ImageCache),
            Wire::ImagePreparation => Some(Environment::ImagePreparation),
            Wire::EnvironmentTimeout => Some(Environment::EnvironmentTimeout),
            _ => None,
          };
          credential_check_failure = match reason {
            Wire::CredentialRefresh => Some(Cause::Refresh),
            Wire::CredentialRateLimits => Some(Cause::RateLimits),
            Wire::CredentialModels => Some(Cause::Models),
            Wire::CredentialTimeout => Some(Cause::Timeout),
            Wire::CredentialClient => Some(Cause::Client),
            Wire::CredentialSession => Some(Cause::Session),
            Wire::CredentialSignIn => Some(Cause::SignIn),
            Wire::Environment
            | Wire::CredentialAccess
            | Wire::ImageNotCached
            | Wire::ImageRegistry
            | Wire::ImageIntegrity
            | Wire::ImageCache
            | Wire::ImagePreparation
            | Wire::EnvironmentTimeout => None,
          };
          credential_check_failed = credential_check_failure.is_some() || reason == Wire::CredentialAccess;
        }
        AttemptEventKind::Agent {
          event:
            AgentLifecycleEvent::StateChanged {
              state: JobLifecycleState::Cleaning | JobLifecycleState::Completing,
            },
        } if elapsed.is_some() => cleaning = true,
        _ => return Err(Unavailable),
      }
    }
    // The terminal timeout alone cannot establish no task consumption: require
    // the matching positive pre-Start diagnosis in the acknowledged Agent stream.
    if preparation_timeout
      && environment_failure != Some(octacity_server_factory::EnvironmentPreparationFailure::EnvironmentTimeout)
    {
      return Err(Unavailable);
    }
    let elapsed_millis = elapsed.ok_or(Unavailable)?;
    if elapsed_millis
      > terminal
        .completed_at
        .unix_millis()
        .saturating_sub(job.created_at.unix_millis()) as u64
    {
      return Err(Unavailable);
    }
    Ok(FactoryTerminalBuildUsage {
      usage: BudgetUsage {
        elapsed_millis,
        ..Default::default()
      },
      execution_not_started: true,
      credential_check_failed,
      credential_check_failure,
      environment_failure,
    })
  }
}
