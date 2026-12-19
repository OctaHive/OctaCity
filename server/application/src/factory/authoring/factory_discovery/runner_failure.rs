//! Safe diagnostics from the exact failed Job linked by a Run stop.

use octacity_server_store::{FactoryRunFailureSummary, FactoryRunSnapshot, FactoryRunnerFailureReadStore};

use super::super::factory_configuration_choices::require_visible_reference;
use crate::{
  ManagementAction, ManagementAuthorizationPolicy, ManagementRequestContext, ManagementResourceKind,
  ReadJobEventsQuery, management_security::owned_collection_resource,
};

pub(super) async fn enrich(
  events: &dyn FactoryRunnerFailureReadStore,
  policy: &dyn ManagementAuthorizationPolicy,
  context: &ManagementRequestContext,
  snapshot: &FactoryRunSnapshot,
  failure: &mut FactoryRunFailureSummary,
) {
  let environment_failure = failure.environment_failure.is_some();
  let runner_failure = failure.budget_exceeded.is_none()
    && !failure.execution_not_started
    && !failure.execution_timed_out
    && failure.rejection.is_none();
  if !(environment_failure || runner_failure) {
    return;
  }
  let Some((job, attempt, visibility)) = visible_job(policy, context, snapshot, failure).await else {
    return;
  };
  if environment_failure {
    failure.environment_image = events.read_job_image(job, attempt, visibility).await.ok().flatten();
  } else {
    failure.runner_failure = events
      .read_terminal_runner_failure(job, attempt, visibility)
      .await
      .ok()
      .flatten();
  }
}

async fn visible_job(
  policy: &dyn ManagementAuthorizationPolicy,
  context: &ManagementRequestContext,
  snapshot: &FactoryRunSnapshot,
  failure: &FactoryRunFailureSummary,
) -> Option<(
  octacity_server_domain::JobId,
  octacity_server_domain::AttemptId,
  octacity_server_store::JobEventReadVisibility,
)> {
  let stop = snapshot
    .flow
    .data
    .stops
    .iter()
    .find(|row| row.node_attempt_id() == failure.node_attempt_id)?;
  let digest = stop.execution()?;
  let execution = snapshot
    .flow
    .data
    .build_executions
    .iter()
    .filter(|row| row.node_attempt_id() == failure.node_attempt_id)
    .find(|row| row.digest().ok() == Some(digest))?;
  let &[job_id] = execution.jobs() else {
    return None;
  };
  require_visible_reference(policy, context, ManagementResourceKind::Build, execution.build_id())
    .await
    .ok()?;
  require_visible_reference(policy, context, ManagementResourceKind::Job, job_id)
    .await
    .ok()?;
  let resource =
    owned_collection_resource(ManagementResourceKind::JobEvent, ManagementResourceKind::Job, job_id).ok()?;
  let grant = policy
    .authorize(context, ManagementAction::View, &resource)
    .await
    .ok()?;
  let visibility = grant.visibility_for::<ReadJobEventsQuery>().ok()?;
  Some((job_id, execution.attempt_id(), visibility))
}
