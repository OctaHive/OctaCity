//! Shared terminal-Attempt fencing for installed ordinary output verifiers.
use crate::{
  ApplicationError, ApplicationFailure, FactoryNodeBuildOutputObservation, FactoryNodeBuildOutputSource,
  OrdinaryBuildApplicationError,
};
use async_trait::async_trait;
use octacity_server_domain::{AttemptId, BuildId};
use octacity_server_factory::{BudgetUsage, FlowBuildExecution, FlowBuildIntent, FlowResultRejection};
use octacity_server_orchestrator::AttemptState;
use octacity_server_store::{BuildQueryStore, StoreError};

pub(crate) struct VerifiedNodeBuildOutputs<'a, B, O, F> {
  pub builds: &'a B,
  pub source: &'a O,
  pub intent: &'a FlowBuildIntent,
  pub validation: Option<&'a crate::FactoryProtectedValidationMaterialization>,
  /// Qualifies the source observation after the Attempt is authenticated.
  /// Trusted owners can project qualified data while retaining the original Artifact bytes.
  /// A returned rejection may stop a verified result or refine an existing stop.
  pub qualify: F,
}
#[async_trait]
impl<B, O, F> FactoryNodeBuildOutputSource for VerifiedNodeBuildOutputs<'_, B, O, F>
where
  B: BuildQueryStore,
  O: FactoryNodeBuildOutputSource,
  F: Fn(
      &FlowBuildExecution,
      &mut FactoryNodeBuildOutputObservation,
    ) -> Result<Option<FlowResultRejection>, ApplicationError>
    + Send
    + Sync,
{
  async fn terminal_usage(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<BudgetUsage, OrdinaryBuildApplicationError> {
    self.source.terminal_usage(build, attempt).await
  }
  async fn published_outputs(
    &self,
    build: BuildId,
    attempt_id: AttemptId,
    max_bytes: u64,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    let mut outputs = if let Some(validation) = self.validation {
      self
        .source
        .published_outputs_with_validation(build, attempt_id, max_bytes, validation)
        .await?
    } else {
      self.source.published_outputs(build, attempt_id, max_bytes).await?
    };
    let attempt = self.builds.attempt(attempt_id).await.map_err(|error| match error {
      StoreError::Unavailable => OrdinaryBuildApplicationError::Unavailable,
      _ => OrdinaryBuildApplicationError::Invalid,
    })?;
    if attempt.id != attempt_id || attempt.build_id != build || attempt.state != AttemptState::Succeeded {
      return Err(OrdinaryBuildApplicationError::Invalid);
    }
    let execution = FlowBuildExecution::new(
      self.intent,
      build,
      attempt_id,
      attempt.jobs.iter().map(|job| job.id()).collect(),
    )
    .map_err(|_| OrdinaryBuildApplicationError::Invalid)?;
    let Some(rejection) = (self.qualify)(&execution, &mut outputs).map_err(|error| match error.classification() {
      ApplicationFailure::Unavailable => OrdinaryBuildApplicationError::Unavailable,
      _ => OrdinaryBuildApplicationError::Invalid,
    })?
    else {
      return Ok(outputs);
    };
    let usage = match outputs {
      // The attempt was charged at admission, even though its result was rejected.
      FactoryNodeBuildOutputObservation::Verified(verified) => Some(BudgetUsage {
        attempts: 0,
        ..verified.usage
      }),
      FactoryNodeBuildOutputObservation::ExecutionStopped { usage, .. } => usage,
    };
    Ok(FactoryNodeBuildOutputObservation::ExecutionStopped {
      usage,
      rejection: Some(rejection),
    })
  }
}
