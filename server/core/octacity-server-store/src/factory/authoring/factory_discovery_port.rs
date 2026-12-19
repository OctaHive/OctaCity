use async_trait::async_trait;
use octacity_server_domain::{AttemptId, JobId, ProjectId};
use octacity_server_factory::FactoryRunId;

use crate::{
  CurrentFactoryConfigurationPage, FactoryRunListVisibility, FactoryRunPage, FactoryRunSummary, FactoryRunnerFailure,
  IssuePrRunStatus, JobEventReadVisibility, ListFactoryRuns, ListProjectFactoryConfigurations, StoreError,
};

/// Backend-neutral authorization-safe Factory management discovery.
#[async_trait]
pub trait FactoryDiscoveryStore: Send + Sync {
  /// Lists visible current unselected phase entries before deriving counts and cursors.
  async fn list_phase_ready_entries(
    &self,
    request: crate::ListPhaseReadyEntries,
  ) -> Result<crate::PhaseReadyPage, StoreError>;

  /// Lists current immutable Factory Configurations owned by one Project.
  async fn list_project_factory_configurations(
    &self,
    request: ListProjectFactoryConfigurations,
  ) -> Result<CurrentFactoryConfigurationPage, StoreError>;

  /// Lists Project-scoped or global current Factory Runs.
  async fn list_factory_runs(&self, request: ListFactoryRuns) -> Result<FactoryRunPage, StoreError>;

  /// Reads one visible current Factory Run summary.
  async fn factory_run_summary(
    &self,
    run_id: FactoryRunId,
    visibility: FactoryRunListVisibility,
  ) -> Result<FactoryRunSummary, StoreError>;

  /// Reads compact outcomes for the exact authorized IDs on one Issue page.
  async fn issue_pr_run_statuses(
    &self,
    project: ProjectId,
    runs: &[FactoryRunId],
  ) -> Result<Vec<IssuePrRunStatus>, StoreError> {
    let mut statuses = Vec::new();
    for &run in runs {
      let summary = match self.factory_run_summary(run, FactoryRunListVisibility::all()).await {
        Ok(summary) => summary,
        Err(StoreError::NotFound { .. }) => continue,
        Err(error) => return Err(error),
      };
      if summary.project_id == project && summary.id == run {
        statuses.push(IssuePrRunStatus {
          run_id: summary.id,
          work_id: summary.work_id,
          state: summary.state,
          version: summary.version,
          completion: summary.diagnostics.completion,
          failure: summary.diagnostics.execution_failure.map(Into::into),
          flow_failure: summary.diagnostics.flow_failure.and_then(|failure| failure.reason),
          input_rejected: summary.diagnostics.input_rejection.is_some(),
        });
      }
    }
    Ok(statuses)
  }
}

/// Safe Job diagnostics used by the Factory Run details projection.
#[async_trait]
pub trait FactoryRunnerFailureReadStore: Send + Sync {
  /// Returns a safe code tied to the exact terminal Job lease and failed step.
  async fn read_terminal_runner_failure(
    &self,
    job: JobId,
    attempt: AttemptId,
    visibility: JobEventReadVisibility,
  ) -> Result<Option<FactoryRunnerFailure>, StoreError>;

  /// Returns the image from the exact retained Job runtime, if still available.
  async fn read_job_image(
    &self,
    _job: JobId,
    _attempt: AttemptId,
    _visibility: JobEventReadVisibility,
  ) -> Result<Option<String>, StoreError> {
    Ok(None)
  }
}
