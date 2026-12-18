//! Read-side lifecycle and verification for an enrolled Delivery PR.
use super::*;
use octacity_server_domain::{ImmutableRevision, Timestamp};
use octacity_server_factory::{FactoryRunId, FactoryRunState, FactorySafeText};
pub use octacity_server_store::MAX_RECENT_PR_REWORK_RUNS;
use octacity_server_store::{
  IssueCheckState, IssuePrMonitor, IssuePrPendingReason, IssuePrReworkReason, IssuePrRunStatus, PrMonitorStatus,
};
use std::collections::BTreeMap;

/// Retained continuation state, independent of the original Delivery Run.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePrContinuationState {
  /// No accepted monitor observation is available yet.
  WaitingObservation,
  /// Required external checks are incomplete.
  WaitingChecks,
  /// Human review remains open.
  WaitingReview,
  /// Required observations permit waiting for a human merge.
  WaitingMerge,
  /// Rework awaits admission or execution.
  Queued,
  /// A follow-up Run is executing.
  Active,
  /// An observed condition blocks continuation.
  Blocked,
  /// The PR was closed without a merge.
  Closed,
  /// The PR was merged externally.
  Merged,
  /// A legacy terminal monitor has no exact observation pointer.
  Finished,
}

/// Safe block independent of any free-text provider or execution output.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePrContinuationBlock {
  /// The last provider observation did not complete.
  ObservationUnavailable,
  /// Current authorization or policy prevents observation.
  ReadBlocked,
  /// The configured allowance has been consumed.
  RoundLimit,
  /// Current launch policy disallows automatic Work.
  LaunchPolicyDenied,
  /// The configured capture step cannot use the exact PR head.
  CheckoutMismatch,
  /// A required admission capability or configuration is unavailable.
  AdmissionUnavailable,
  /// Required CI reported an unavailable environment.
  ChecksUnavailable,
  /// Credential access failed before a task could run.
  CredentialsUnavailable,
  /// The Agent failed to prepare the execution environment.
  ExecutionEnvironmentUnavailable,
  /// The recorded execution did not start.
  ExecutionNotStarted,
  /// The attempt exceeded its execution deadline.
  ExecutionTimedOut,
  /// Profile selection exceeded its configured deadline.
  ProfileSelectionTimedOut,
  /// The retained execution trace failed verification.
  ExecutionTraceInvalid,
  /// The current checkpoint rejected or could not prepare required inputs.
  InputPreparationFailed,
  /// The verifier lost a required retained input.
  VerificationUnavailable,
  /// The retained verification disagrees with the frozen inputs.
  VerificationMismatch,
  /// The verifier result expired before it could authorize publication.
  VerificationExpired,
  /// A follow-up stopped before reaching a terminal state.
  RunStopped,
  /// A follow-up recorded a failure outcome.
  RunFailed,
}

/// Retained status of the summary on the PR, separate from the confirmed branch update.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePrSummaryState {
  /// Summary is present on the PR.
  Confirmed,
  /// The Server has not yet confirmed the summary.
  Pending,
  /// Summary delivery ended without confirmation.
  Failed,
}

impl IssuePrSummaryState {
  pub(crate) fn from_delivery(pending: bool, state: Option<octacity_server_store::FactoryOutboxState>) -> Self {
    use octacity_server_store::FactoryOutboxState;
    match (pending, state) {
      (false, _) | (true, Some(FactoryOutboxState::Delivered)) => Self::Confirmed,
      (true, Some(FactoryOutboxState::Failed)) => Self::Failed,
      (true, _) => Self::Pending,
    }
  }
}

/// Public verification from the exact selected verifier of an accepted publication.
#[derive(Clone, Debug, Serialize)]
pub struct IssuePrVerification {
  /// Whether the retained verifier reported protected checks.
  pub protected_checks_passed: bool,
  /// Passed repository targets allowed in public summaries, in plan order.
  pub passed_public_targets: Vec<String>,
}

/// Independently visible publication, even after its Run leaves the recent list.
#[derive(Clone, Debug, Serialize)]
pub struct IssuePrPublication {
  /// Follow-up Run that published the verified commit.
  pub run_id: FactoryRunId,
  /// Exact revision confirmed on the original PR.
  pub verified_commit: ImmutableRevision,
  /// Public proof sealed with the receipt. Legacy proof is available on exact Run reads.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub verification: Option<IssuePrVerification>,
  /// Status of the managed summary for this receipt.
  pub summary: IssuePrSummaryState,
}

impl From<&octacity_server_store::IssuePrPublishedRun> for IssuePrPublication {
  fn from(receipt: &octacity_server_store::IssuePrPublishedRun) -> Self {
    Self {
      run_id: receipt.association.run_id,
      verified_commit: receipt.commit.clone(),
      verification: receipt.verification.as_ref().map(|proof| IssuePrVerification {
        protected_checks_passed: proof.protected_checks_passed,
        passed_public_targets: proof.passed_public_targets.clone(),
      }),
      summary: IssuePrSummaryState::from_delivery(receipt.summary_pending, receipt.summary_delivery),
    }
  }
}

/// Independently visible follow-up and its own historical publication result.
#[derive(Clone, Debug, Serialize)]
pub struct IssuePrContinuationRun {
  /// Exact follow-up Run.
  pub run_id: FactoryRunId,
  /// Durable lifecycle of this Run.
  pub state: FactoryRunState,
  /// PR head on which this Work was based.
  pub head: ImmutableRevision,
  /// Safe categories of the feedback that admitted this Run.
  pub reasons: Vec<IssuePrReworkReason>,
  /// Exact candidate confirmed by the accepted publication record.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub verified_commit: Option<ImmutableRevision>,
  /// Public results for the same verified commit.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub verification: Option<IssuePrVerification>,
  /// The successful Run's retained result could not be read at the summary version.
  #[serde(skip_serializing_if = "std::ops::Not::not")]
  pub result_pending: bool,
  /// Closed reason from the retained publication result.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub publication_failure: Option<FactoryPublicationRejection>,
  /// Status of the exact accepted publication's summary.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub summary: Option<IssuePrSummaryState>,
  /// Safe technical or check failure when the retained Run identifies one.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub failure: Option<IssuePrContinuationBlock>,
  /// Logical alias from an authorized input failure, without the input value.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub failure_input: Option<octacity_server_factory::FactoryKey>,
}

impl IssuePrContinuationRun {
  pub(crate) fn new(
    run_id: FactoryRunId,
    state: FactoryRunState,
    head: ImmutableRevision,
    reasons: Vec<IssuePrReworkReason>,
  ) -> Self {
    Self {
      run_id,
      state,
      head,
      reasons,
      failure: None,
      failure_input: None,
      verified_commit: None,
      verification: None,
      result_pending: false,
      publication_failure: None,
      summary: None,
    }
  }
}

/// Scoped local projection. It performs no provider request or Factory mutation.
#[derive(Clone, Debug, Serialize)]
pub struct IssuePrContinuation {
  /// Current state of this enrolled PR.
  pub state: IssuePrContinuationState,
  /// Safe cause when blocked.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub reason: Option<IssuePrContinuationBlock>,
  /// Categories of unconsumed signals persisted by the monitor.
  pub reasons: Vec<IssuePrReworkReason>,
  /// Last accepted monitor observation, even if a subsequent poll failed.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub observed_at: Option<Timestamp>,
  /// Head of that observation.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub head: Option<ImmutableRevision>,
  /// Observed human review summary on that head.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub review: Option<FactorySafeText>,
  /// Required external check facts at the same head and time.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub checks: Option<IssueExternalChecks>,
  /// Original publication Run, when independently visible.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub origin_run_id: Option<FactoryRunId>,
  /// Newest independently visible confirmed publication, outside the recent Run limit.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub latest_publication: Option<IssuePrPublication>,
  /// Independently visible rework Runs, with the most recent active Run first.
  pub runs: Vec<IssuePrContinuationRun>,
}

pub(super) fn continuation_state(
  monitor: &IssuePrMonitor,
  latest: Option<&IssuePrContinuationRun>,
  availability: IssueCodeReviewAvailability,
) -> (IssuePrContinuationState, Option<IssuePrContinuationBlock>) {
  use IssuePrContinuationBlock as Block;
  use IssuePrContinuationState as State;
  let blocked = |reason| (State::Blocked, Some(reason));
  let observation = monitor.observation.as_ref();
  match observation.and_then(|row| row.state) {
    Some(IssueCodeReviewState::Merged) => return (State::Merged, None),
    Some(IssueCodeReviewState::Closed) => return (State::Closed, None),
    _ => {}
  }
  if availability == IssueCodeReviewAvailability::Blocked || monitor.status == PrMonitorStatus::Blocked {
    return blocked(Block::ReadBlocked);
  }
  if monitor.status == PrMonitorStatus::Finished {
    return (State::Finished, None);
  }
  if monitor.status == PrMonitorStatus::Unavailable {
    return blocked(Block::ObservationUnavailable);
  }
  if let Some(run) = latest {
    match run.state {
      FactoryRunState::Admitted => return (State::Queued, None),
      FactoryRunState::Running | FactoryRunState::Waiting => return (State::Active, None),
      FactoryRunState::Stopped => return blocked(run.failure.unwrap_or(Block::RunStopped)),
      _ => {}
    }
  }
  if let Some(pending) = &monitor.pending {
    use octacity_server_store::PrReworkAdmissionBlocker;
    if let Some(blocker) = pending.admission_blocker {
      return blocked(match blocker {
        PrReworkAdmissionBlocker::LaunchPolicyDenied => Block::LaunchPolicyDenied,
        PrReworkAdmissionBlocker::CheckoutMismatch => Block::CheckoutMismatch,
        PrReworkAdmissionBlocker::AdmissionUnavailable => Block::AdmissionUnavailable,
      });
    }
    return match pending.reason {
      IssuePrPendingReason::RoundLimit => blocked(Block::RoundLimit),
      IssuePrPendingReason::Ready | IssuePrPendingReason::ActiveRun => (State::Queued, None),
    };
  }
  if let Some(row) = observation {
    if let Some(reason) = latest
      .filter(|run| row.head.as_ref() == Some(&run.head))
      .and_then(|run| run.failure)
    {
      return blocked(reason);
    }
    if let Some(checks) = &row.check_details {
      let required = || checks.items.iter().filter(|check| check.required == Some(true));
      if required().any(|check| check.state == IssueCheckState::Unavailable) {
        return blocked(Block::ChecksUnavailable);
      }
      if checks.has_more || required().any(|check| check.state != IssueCheckState::Pass) {
        return (State::WaitingChecks, None);
      }
    }
    if row.draft == Some(false) && row.review.as_ref().is_some_and(|review| review.as_str() == "approved") {
      return (State::WaitingMerge, None);
    }
    return (State::WaitingReview, None);
  }
  (State::WaitingObservation, None)
}

pub(super) async fn project(
  reader: Option<&dyn IssueCodeReviewExecutionReader>,
  context: &ManagementRequestContext,
  row: &octacity_server_store::IssueCodeReviewRow,
  availability: IssueCodeReviewAvailability,
  selected_run: Option<FactoryRunId>,
  statuses: &BTreeMap<FactoryRunId, IssuePrRunStatus>,
) -> Option<IssuePrContinuation> {
  let monitor = row.monitor.as_ref()?;
  let mut origin_run_id = None;
  let mut runs = Vec::new();
  let mut other_current = None;
  let mut latest_publication = None;
  if let Some(reader) = reader {
    if let Some(origin) = &monitor.origin
      && origin.run_id == monitor.origin_run_id
      && reader.visible_run(context, origin.run_id).await
    {
      origin_run_id = Some(origin.run_id);
    }
    let historical = selected_run.filter(|id| *id != monitor.origin_run_id);
    let receipt = monitor.publication.as_ref();
    for run in &monitor.runs {
      let accepted = receipt.filter(|receipt| receipt.association == run.association);
      // Only a focused legacy Run may need its historical verifier proof resolved
      // from the journal. Ordinary collection reads stay on bounded projections.
      let exact_result = (historical == Some(run.association.run_id)
        && accepted.is_none_or(|receipt| receipt.verification.is_none()))
      .then_some(&row.association.selection);
      if let Some(status) = statuses.get(&run.association.run_id)
        && let Some(mut run) = reader.continuation_run(run, status, exact_result).await
      {
        if let Some(accepted) = accepted {
          let publication = IssuePrPublication::from(accepted);
          run.verified_commit = Some(publication.verified_commit);
          run.summary = run.summary.or(Some(publication.summary));
          run.verification = publication.verification.or(run.verification);
        }
        runs.push(run);
      }
    }
    if historical.is_none()
      && let Some(receipt) = receipt
    {
      latest_publication = Some(receipt.into());
    }
    if let Some(current) = &monitor.current_run
      && !monitor
        .runs
        .iter()
        .any(|run| run.association.run_id == current.association.run_id)
      && let Some(status) = statuses.get(&current.association.run_id)
    {
      other_current = reader.continuation_run(current, status, None).await;
    }
  }
  if selected_run.is_some_and(|id| Some(id) != origin_run_id && !runs.iter().any(|run| run.run_id == id)) {
    return None;
  }
  let current = monitor.current_run.as_ref().and_then(|current| {
    runs
      .iter()
      .find(|run| run.run_id == current.association.run_id)
      .or(other_current.as_ref())
  });
  let (state, reason) = continuation_state(monitor, current, availability);
  let observation = monitor.observation.as_ref();
  let checks = observation
    .and_then(|row| row.check_details.clone())
    .filter(|_| availability == IssueCodeReviewAvailability::Available)
    .map(|mut checks| {
      checks.items.retain(|check| check.required == Some(true));
      checks
    });
  Some(IssuePrContinuation {
    state,
    reason,
    reasons: monitor
      .pending
      .as_ref()
      .map(|pending| pending.reasons.clone())
      .unwrap_or_default(),
    observed_at: observation.map(|row| row.observed_at),
    head: observation.and_then(|row| row.head.clone()),
    review: observation.and_then(|row| row.review.clone()),
    checks,
    origin_run_id,
    latest_publication,
    runs,
  })
}
