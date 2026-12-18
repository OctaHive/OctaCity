//! Reuses the existing exact Issue/Work/Run journal instead of accepting caller lineage claims.
use super::*;
use crate::{IssuePrContinuationBlock, IssuePrContinuationRun, IssuePrSummaryState, IssuePrVerification};
use octacity_server_domain::ImmutableRevision;
use octacity_server_factory::FactoryRunId;
use octacity_server_store::IssuePrRunStatus;
use std::collections::{BTreeMap, BTreeSet};
#[async_trait::async_trait]
impl<S: IssueExecutionStore + IssueStore, F: FactoryDiscoveryStore + octacity_server_store::FactoryRunStore + 'static>
  crate::IssueCodeReviewExecutionReader for IssueExecutionHandlers<S, F>
{
  async fn verify(
    &self,
    context: &ManagementRequestContext,
    binding: &crate::IssueCodeReviewBinding,
    selection: &crate::IssueCodeReviewSelection,
    delivery: bool,
  ) -> Result<Option<crate::IssueCodeReviewPublication>, ApplicationError> {
    let expected = &binding.association;
    let resource = crate::management_security::instance_resource(ManagementResourceKind::Issue, expected.issue_id)
      .map_err(|_| ApplicationError::invalid())?;
    let grant = self
      .policy
      .authorize(context, ManagementAction::View, &resource)
      .await
      .map_err(|_| ApplicationError::invalid())?;
    let association = self
      .visible_issue_work(
        &grant,
        &GetIssueWorkExecutionQuery {
          project_id: expected.project_id,
          issue_id: expected.issue_id,
          work_id: expected.work_id,
        },
      )
      .await?;
    if association != *expected {
      return Err(ApplicationError::invalid());
    }
    self.visible_execution_run(context, &association).await?;
    crate::factory::authoring::factory_configuration_choices::require_visible_reference(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::Repository,
      binding.candidate.exact().repository_id(),
    )
    .await?;
    let snapshot = self.factory.factory_run_snapshot(association.run_id).await?;
    let record = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|r| r.digest().ok() == Some(binding.record))
      .ok_or_else(ApplicationError::invalid)?;
    if record.input().subject() != snapshot.work.subject()
      || record.input().exact_resource().ok() != Some(binding.candidate.exact())
      || record.discovery().and_then(|d| d.published_candidate()) != Some(&binding.candidate)
    {
      return Err(ApplicationError::invalid());
    }
    if !delivery {
      return Ok(None);
    }
    verified_publication(&snapshot, record, &binding.candidate, selection.item.item.as_str()).map(Some)
  }

  async fn visible_run(&self, context: &ManagementRequestContext, run_id: FactoryRunId) -> bool {
    crate::factory::authoring::factory_configuration_choices::require_visible_reference(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::FactoryRun,
      run_id,
    )
    .await
    .is_ok()
  }

  async fn continuation_statuses(
    &self,
    project: ProjectId,
    runs: BTreeSet<FactoryRunId>,
  ) -> Result<BTreeMap<FactoryRunId, IssuePrRunStatus>, ApplicationError> {
    Ok(
      self
        .factory
        .issue_pr_run_statuses(project, &runs.into_iter().collect::<Vec<_>>())
        .await?
        .into_iter()
        .map(|status| (status.run_id, status))
        .collect(),
    )
  }

  async fn continuation_run(
    &self,
    retained: &octacity_server_store::IssuePrReworkRun,
    run: &IssuePrRunStatus,
    exact_result: Option<&crate::IssueCodeReviewSelection>,
  ) -> Option<IssuePrContinuationRun> {
    use octacity_server_factory::{FactoryRunState, FlowOutcomeKind};
    use octacity_server_store::{FactoryRunCommandStatus, PublicCheckBlockerReason};
    if run.run_id != retained.association.run_id || run.work_id != retained.association.work_id {
      return None;
    }
    let mut projected =
      IssuePrContinuationRun::new(run.run_id, run.state, retained.head.clone(), retained.reasons.clone());
    if let Some(completion) = &run.completion {
      projected.publication_failure = completion.publication_failure;
      if completion.kind == FlowOutcomeKind::Failure {
        projected.failure = Some(
          if completion
            .public_check_failures
            .iter()
            .any(|check| check.blocker_reason == Some(PublicCheckBlockerReason::EnvironmentFailure))
          {
            IssuePrContinuationBlock::ChecksUnavailable
          } else if completion.command_status == Some(FactoryRunCommandStatus::EnvironmentUnavailable) {
            IssuePrContinuationBlock::ExecutionEnvironmentUnavailable
          } else {
            IssuePrContinuationBlock::RunFailed
          },
        );
      } else if completion.kind == FlowOutcomeKind::Success
        && let Some(selection) = exact_result
      {
        match self.factory.factory_run_snapshot(run.run_id).await {
          Ok(snapshot) if snapshot.run.version() == run.version => {
            if let Some((commit, verification, summary)) =
              IssuePrContinuationRun::retained_publication(&snapshot, &retained.head, selection.item.item.as_str())
            {
              projected.verified_commit = Some(commit);
              projected.verification = verification;
              projected.summary = summary;
            }
          }
          _ => projected.result_pending = true,
        }
      }
    }
    if run.state == FactoryRunState::Stopped {
      use octacity_server_store::FactoryFlowFailureReason;
      let checkpoint_cause = match &run.flow_failure {
        Some(FactoryFlowFailureReason::ContextInputInvalid { input }) => {
          projected.failure_input = Some(input.clone());
          Some(IssuePrContinuationBlock::InputPreparationFailed)
        }
        Some(FactoryFlowFailureReason::NodeExecutionTimedOut { .. }) => {
          Some(IssuePrContinuationBlock::ExecutionTimedOut)
        }
        Some(FactoryFlowFailureReason::ProfileSelectionTimedOut) => {
          Some(IssuePrContinuationBlock::ProfileSelectionTimedOut)
        }
        Some(FactoryFlowFailureReason::ExecutionTraceInvalid { .. }) => {
          Some(IssuePrContinuationBlock::ExecutionTraceInvalid)
        }
        None if run.input_rejected => Some(IssuePrContinuationBlock::InputPreparationFailed),
        None => None,
      };
      projected.failure = Some(
        checkpoint_cause
          .or_else(|| run.failure.as_ref().and_then(stopped_cause))
          .or(projected.failure)
          .unwrap_or(IssuePrContinuationBlock::RunStopped),
      );
    }
    Some(projected)
  }
}

fn stopped_cause(failure: &octacity_server_store::IssuePrExecutionStop) -> Option<IssuePrContinuationBlock> {
  use IssuePrContinuationBlock as Block;
  use octacity_server_factory::{FlowPreparationFailure as Preparation, FlowResultRejection as Rejection};
  match (failure.preparation_failure, failure.rejection.as_ref()) {
    (Some(Preparation::PrReworkVerificationUnavailable), _)
    | (_, Some(Rejection::PrReworkVerificationUnavailable | Rejection::ValidationInputsUnavailable)) => {
      Some(Block::VerificationUnavailable)
    }
    (Some(Preparation::PrReworkVerificationMismatch), _) | (_, Some(Rejection::PrReworkVerificationMismatch)) => {
      Some(Block::VerificationMismatch)
    }
    (_, Some(Rejection::ValidationEvidenceExpired)) => Some(Block::VerificationExpired),
    (Some(Preparation::RepositoryVerifierIsolationRequired), _) => Some(Block::ChecksUnavailable),
    _ if failure.credential_check_failed => Some(Block::CredentialsUnavailable),
    _ if failure.environment_failure.is_some() => Some(Block::ExecutionEnvironmentUnavailable),
    _ if failure.execution_timed_out => Some(Block::ExecutionTimedOut),
    _ if failure.execution_not_started => Some(Block::ExecutionNotStarted),
    _ => None,
  }
}

impl IssuePrContinuationRun {
  /// Reuses the authorized Run's exact accepted update and bound verifier results.
  /// The caller must establish Run and PR visibility before projecting this retained snapshot.
  pub fn retained_publication(
    snapshot: &octacity_server_store::FactoryRunSnapshot,
    head: &ImmutableRevision,
    native_review: &str,
  ) -> Option<(
    ImmutableRevision,
    Option<IssuePrVerification>,
    Option<IssuePrSummaryState>,
  )> {
    use crate::factory::artifacts::factory_candidate_publication as publication;
    use octacity_server_factory::FlowOutcomeKind;
    let (_, record) = snapshot.resolved_terminal_result().ok()??;
    let node = snapshot
      .admitted_flow
      .closure()
      .definition(record.input().definition())?
      .node(record.input().node())?;
    let action = publication_action(node)?;
    if node.outcome(record.outcome())?.kind() != FlowOutcomeKind::Success
      || !publication::is_rework_result(action, record.outcome())
    {
      return None;
    }
    let candidate = record.discovery()?.published_candidate()?;
    if candidate.exact().base_revision() != head {
      return None;
    }
    verified_publication(snapshot, record, candidate, native_review).ok()?;
    let checks =
      publication::retained_verifier_checks(snapshot, record, action, candidate).map(|checks| IssuePrVerification {
        protected_checks_passed: checks.protected_checks_passed,
        passed_public_targets: checks.passed_public_targets,
      });
    Some((
      candidate.candidate_revision().clone(),
      checks,
      retained_review_summary(snapshot, record, action),
    ))
  }
}

fn retained_review_summary(
  snapshot: &octacity_server_store::FactoryRunSnapshot,
  record: &octacity_server_factory::FlowNodeRecord,
  action: &octacity_server_factory::FlowActionBinding,
) -> Option<IssuePrSummaryState> {
  if !record
    .payload()
    .value()
    .pointer("/external/summary_pending")?
    .as_bool()?
  {
    return Some(IssuePrSummaryState::Confirmed);
  }
  let kind =
    crate::factory::artifacts::factory_candidate_publication::review_summary_effect_kind(action.plugin()).ok()?;
  let input = record.digest().ok()?;
  let latest = snapshot
    .outbox
    .iter()
    .filter(|row| row.kind == kind && row.input_digest == input && row.subject.run_id() == Some(snapshot.run.id()))
    .max_by_key(|row| row.order_key());
  Some(IssuePrSummaryState::from_delivery(true, latest.map(|row| row.state)))
}

/// Authoritative provenance available to the read-only monitor after a successful Delivery terminal.
pub struct ConfirmedPrMonitorPublication {
  /// Exact original Issue, Work, Run, candidate and producing record.
  pub binding: IssueCodeReviewBinding,
  /// Confirmed receipt and immutable destination policy.
  pub publication: IssueCodeReviewPublication,
  /// Native review identity under the frozen destination.
  pub review_id: octacity_server_factory::ExternalWorkIdentity,
  /// Published head branch, retained across later observed heads.
  pub branch: octacity_server_factory::FactorySafeText,
  /// Optional trusted navigation from the publication receipt.
  pub url: Option<octacity_server_factory::FactorySafeText>,
  /// Time recorded by the producing node.
  pub observed_at: octacity_server_domain::Timestamp,
}

/// Resolves a monitor candidate using the enabled Configuration and Flow pins.
/// The caller separately verifies the installed read grant and native destination.
pub fn confirmed_pr_monitor_publication(
  snapshot: &octacity_server_store::FactoryRunSnapshot,
  issue: &octacity_server_store::IssueWorkAssociation,
  configuration: &octacity_server_factory::FactoryConfigurationRef,
  flow: octacity_server_factory::FlowDefinitionRef,
) -> Result<Option<ConfirmedPrMonitorPublication>, ApplicationError> {
  if snapshot.run.configuration() != configuration
    || snapshot.admitted_flow.root_run().definition() != flow
    || snapshot.work.id() != issue.work_id
    || snapshot.run.id() != issue.run_id
    || configuration.project_id() != issue.project_id
  {
    return Ok(None);
  }
  let Some((_, record)) = snapshot.resolved_terminal_result()? else {
    return Ok(None);
  };
  let Some(node) = snapshot
    .admitted_flow
    .closure()
    .definition(record.input().definition())
    .and_then(|definition| definition.node(record.input().node()))
  else {
    return Err(ApplicationError::invalid());
  };
  if node
    .outcome(record.outcome())
    .is_none_or(|outcome| outcome.kind() != octacity_server_factory::FlowOutcomeKind::Success)
    || publication_action(node).is_none_or(|action| {
      crate::factory::artifacts::factory_candidate_publication::is_rework_result(action, record.outcome())
    })
  {
    return Ok(None);
  }
  let external = record
    .payload()
    .value()
    .get("external")
    .ok_or_else(ApplicationError::invalid)?;
  if external.get("review_state").and_then(serde_json::Value::as_str) != Some("open") {
    return Ok(None);
  }
  let review_id: octacity_server_factory::ExternalWorkIdentity = external
    .get("review_identity")
    .and_then(serde_json::Value::as_str)
    .ok_or_else(ApplicationError::invalid)?
    .parse()
    .map_err(|_| ApplicationError::invalid())?;
  let candidate = record
    .discovery()
    .and_then(|facts| facts.published_candidate())
    .ok_or_else(ApplicationError::invalid)?;
  let publication = verified_publication(snapshot, record, candidate, review_id.as_str())?;
  let branch = external
    .get("branch_reference")
    .and_then(serde_json::Value::as_str)
    .ok_or_else(ApplicationError::invalid)?
    .parse()
    .map_err(|_| ApplicationError::invalid())?;
  let url = external
    .get("review_url")
    .and_then(serde_json::Value::as_str)
    .and_then(|url| url.parse().ok());
  Ok(Some(ConfirmedPrMonitorPublication {
    binding: IssueCodeReviewBinding {
      association: issue.clone(),
      record: record.digest().map_err(|_| ApplicationError::invalid())?,
      candidate: candidate.clone(),
    },
    publication,
    review_id,
    branch,
    url,
    observed_at: record.observed_at(),
  }))
}

fn publication_action(
  node: &octacity_server_factory::FlowNodeDefinition,
) -> Option<&octacity_server_factory::FlowActionBinding> {
  node.action().filter(|action| {
    node.kind() == octacity_server_factory::FlowNodeKind::TrustedAction
      && action.action().as_str() == crate::factory::artifacts::factory_candidate_publication::PUBLISH_CANDIDATE_ACTION
  })
}

fn verified_publication(
  snapshot: &octacity_server_store::FactoryRunSnapshot,
  record: &octacity_server_factory::FlowNodeRecord,
  candidate: &octacity_server_factory::CandidateSubject,
  review_id: &str,
) -> Result<IssueCodeReviewPublication, ApplicationError> {
  let node = snapshot
    .admitted_flow
    .closure()
    .definition(record.input().definition())
    .and_then(|definition| definition.node(record.input().node()))
    .ok_or_else(ApplicationError::invalid)?;
  let action = publication_action(node).ok_or_else(ApplicationError::invalid)?;
  let target = crate::factory::artifacts::factory_candidate_publication::publication_target(action)?;
  let payload = record.payload().value();
  if record.input().subject() != snapshot.work.subject()
    || record.input().exact_resource().ok() != Some(candidate.exact())
    || payload.get("candidate_revision") != Some(&serde_json::json!(candidate.candidate_revision()))
    || payload.get("changeset_digest") != Some(&serde_json::json!(candidate.changeset_digest()))
    || payload.pointer("/external/remote_head") != Some(&serde_json::json!(candidate.candidate_revision()))
    || payload
      .pointer("/external/review_identity")
      .and_then(serde_json::Value::as_str)
      != Some(review_id)
  {
    return Err(ApplicationError::invalid());
  }
  let receipt = payload
    .get("receipt")
    .and_then(serde_json::Value::as_str)
    .ok_or_else(ApplicationError::invalid)?
    .parse()
    .map_err(|_| ApplicationError::invalid())?;
  Ok(IssueCodeReviewPublication { receipt, target })
}
