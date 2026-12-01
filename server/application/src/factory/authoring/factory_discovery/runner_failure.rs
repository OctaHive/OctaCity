//! Safe classifications from the exact failed Job linked by a Run stop.

use octacity_server_store::{
  FactoryRunFailureSummary, FactoryRunSnapshot, FactoryRunnerFailure, FactoryRunnerFailureReadStore,
};

use super::super::factory_configuration_choices::require_visible_reference;
use crate::{
  ManagementAction, ManagementAuthorizationPolicy, ManagementRequestContext, ManagementResourceKind,
  ReadJobEventsQuery, management_security::owned_collection_resource,
};

pub(super) async fn read(
  events: &dyn FactoryRunnerFailureReadStore,
  policy: &dyn ManagementAuthorizationPolicy,
  context: &ManagementRequestContext,
  snapshot: &FactoryRunSnapshot,
  failure: &FactoryRunFailureSummary,
) -> Option<FactoryRunnerFailure> {
  if failure.budget_exceeded.is_some()
    || failure.execution_not_started
    || failure.execution_timed_out
    || failure.rejection.is_some()
  {
    return None;
  }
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
  events
    .read_terminal_runner_failure(job_id, execution.attempt_id(), visibility)
    .await
    .ok()?
}
