//! Required-check policy for one verified PR head after the caller establishes complete coverage.
use octacity_server_factory::{ExternalWorkIdentity, FactorySafeText};
use std::{
  collections::BTreeMap,
  num::{NonZeroU32, NonZeroU64},
};

/// Exact required check within a repository-scoped workflow and producer.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct PrCheckIdentity {
  /// Configured name, compared verbatim.
  pub name: FactorySafeText,
  /// Stable provider identity of the authorized producer.
  pub producer_id: ExternalWorkIdentity,
  /// Stable workflow identity within this repository.
  pub workflow_id: ExternalWorkIdentity,
  /// Exact event on which the workflow is required for this review.
  pub event: FactorySafeText,
}

/// Local interpretation of the ordinary failure conclusion for a required check.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckFailureMeaning {
  /// The configured check reserves its failure conclusion for test defects.
  TestDefect,
  /// Failure of this check indicates an infrastructure problem.
  Infrastructure,
  /// Its failure alone cannot distinguish a code defect from an environment failure.
  Unclassified,
}

/// Required checks within the reader's installed provider scope.
pub type RequiredPrChecks = BTreeMap<PrCheckIdentity, CheckFailureMeaning>;

/// Assessment of one configured required check.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PrCheckStatus {
  /// The latest unambiguous attempt succeeded.
  Passed,
  /// A completed test failure under the configured policy.
  TestDefect,
  /// The attempt failed in infrastructure or timed out.
  InfrastructureFailure,
  /// The required check is queued.
  Pending,
  /// The required check is running.
  Running,
  /// The selected attempt was skipped.
  Skipped,
  /// The selected attempt was cancelled.
  Cancelled,
  /// The complete read contains no attempt matching the configured identity.
  Missing,
  /// The evidence cannot establish an outcome.
  Indeterminate,
}

/// One assessment and its selected provider attempt, when established.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReconciledPrCheck {
  /// Stable native check run identity.
  pub attempt_id: Option<ExternalWorkIdentity>,
  /// Assessment of this required check.
  pub status: PrCheckStatus,
}

/// Normalized facts from one attempt, independent of the installed reader protocol.
pub struct PrCheckObservation<'a> {
  /// Native attempt identity.
  pub id: &'a str,
  /// Exact observed job name.
  pub name: &'a str,
  /// Stable producer identity, if established.
  pub producer_id: Option<&'a str>,
  /// Verified workflow origin, if established.
  pub workflow: Option<PrCheckWorkflow<'a>>,
  /// Observed attempt lifecycle and outcome.
  pub state: PrCheckObservedState,
}

/// Confirmed workflow run on the verified head, independently of any matching job.
#[derive(Clone, Copy)]
pub struct PrCheckRun<'a> {
  /// Stable native workflow identity.
  pub workflow_id: &'a str,
  /// Native workflow event.
  pub event: &'a str,
  /// Provider association with the requested PR.
  pub review: PrCheckReview,
  /// Provider-assigned run number within the workflow.
  pub number: NonZeroU64,
}

/// Origin and order of a job on the verified head.
#[derive(Clone, Copy)]
pub struct PrCheckWorkflow<'a> {
  /// Verified run containing this job.
  pub run: PrCheckRun<'a>,
  /// Provider-assigned attempt number of the exact job, when available.
  pub run_attempt: Option<NonZeroU32>,
}

/// Workflow association relative to the current PR.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PrCheckReview {
  /// The workflow belongs to the current PR.
  Current,
  /// The workflow belongs to other PRs.
  Other,
  /// Its PR association could not be established.
  Unknown,
}

/// Normalized lifecycle, independent of a provider's states.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PrCheckObservedState {
  /// Waiting to run.
  Pending,
  /// Running.
  Running,
  /// Completed with a known or unavailable conclusion.
  Completed(Option<PrCheckConclusion>),
  /// Lifecycle could not be established.
  Unknown,
}

/// Conclusions the required-check policy can interpret.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum PrCheckConclusion {
  /// Successful attempt.
  Passed,
  /// Ordinary failure.
  Failed,
  /// Attempt timed out.
  TimedOut,
  /// Attempt skipped.
  Skipped,
  /// Attempt cancelled.
  Cancelled,
}

/// Assesses only configured checks, using one complete observation of the exact PR head.
pub fn assess_pr_checks<'a>(
  runs: impl IntoIterator<Item = PrCheckRun<'a>>,
  observations: impl IntoIterator<Item = PrCheckObservation<'a>>,
  policy: &RequiredPrChecks,
) -> BTreeMap<PrCheckIdentity, ReconciledPrCheck> {
  let mut latest_runs = BTreeMap::new();
  for run in runs.into_iter().filter(|run| run.review == PrCheckReview::Current) {
    latest_runs
      .entry((run.workflow_id, run.event))
      .and_modify(|number: &mut NonZeroU64| *number = (*number).max(run.number))
      .or_insert(run.number);
  }
  let mut by_name: BTreeMap<&str, Vec<PrCheckObservation<'_>>> = BTreeMap::new();
  for check in observations {
    by_name.entry(check.name).or_default().push(check);
  }
  policy
    .iter()
    .map(|(identity, meaning)| {
      let checks = by_name.get(identity.name.as_str()).map_or(&[][..], Vec::as_slice);
      let current = latest_runs.get(&(identity.workflow_id.as_str(), identity.event.as_str()));
      (identity.clone(), assess(checks, identity, *meaning, current.copied()))
    })
    .collect()
}

fn assess(
  checks: &[PrCheckObservation<'_>],
  identity: &PrCheckIdentity,
  meaning: CheckFailureMeaning,
  current_run: Option<NonZeroU64>,
) -> ReconciledPrCheck {
  use PrCheckObservedState::{Completed, Pending, Running, Unknown};
  use PrCheckStatus::{Indeterminate, Missing, Passed, TestDefect};
  let no_attempt = |status| ReconciledPrCheck {
    attempt_id: None,
    status,
  };
  let mut matching = Vec::new();
  for check in checks {
    if check.producer_id.is_some_and(|id| id != identity.producer_id.as_str())
      || check.workflow.is_some_and(|workflow| {
        workflow.run.workflow_id != identity.workflow_id.as_str()
          || workflow.run.event != identity.event.as_str()
          || workflow.run.review == PrCheckReview::Other
      })
    {
      continue;
    }
    // A job with no check verdict can still participate in ordering its workflow attempts.
    let Some(workflow) = check
      .workflow
      .filter(|workflow| workflow.run.review == PrCheckReview::Current)
    else {
      return no_attempt(Indeterminate);
    };
    if Some(workflow.run.number) == current_run {
      matching.push(check);
    }
  }
  if matching.is_empty() {
    return no_attempt(Missing);
  }
  let Some(check) = latest(&matching) else {
    return no_attempt(Indeterminate);
  };
  if check.producer_id.is_none() {
    return no_attempt(Indeterminate);
  }
  let Ok(attempt_id) = check.id.parse() else {
    return no_attempt(Indeterminate);
  };
  let status = match check.state {
    Pending => PrCheckStatus::Pending,
    Running => PrCheckStatus::Running,
    Completed(Some(PrCheckConclusion::Passed)) => Passed,
    Completed(Some(PrCheckConclusion::Failed)) => match meaning {
      CheckFailureMeaning::TestDefect => TestDefect,
      CheckFailureMeaning::Infrastructure => PrCheckStatus::InfrastructureFailure,
      CheckFailureMeaning::Unclassified => Indeterminate,
    },
    Completed(Some(PrCheckConclusion::TimedOut)) => PrCheckStatus::InfrastructureFailure,
    Completed(Some(PrCheckConclusion::Skipped)) => PrCheckStatus::Skipped,
    Completed(Some(PrCheckConclusion::Cancelled)) => PrCheckStatus::Cancelled,
    Completed(None) | Unknown => Indeterminate,
  };
  ReconciledPrCheck {
    attempt_id: Some(attempt_id),
    status,
  }
}

fn latest<'a, 'b>(checks: &[&'a PrCheckObservation<'b>]) -> Option<&'a PrCheckObservation<'b>> {
  let order = |check: &PrCheckObservation<'_>| check.workflow.and_then(|workflow| workflow.run_attempt);
  if checks.iter().any(|check| order(check).is_none()) {
    return None;
  }
  let latest = checks.iter().copied().max_by_key(|check| order(check))?;
  let generation = order(latest)?;
  // Two checks of the same required identity within one attempt are ambiguous.
  (checks
    .iter()
    .filter(|check| order(check) == Some(generation))
    .take(2)
    .count()
    == 1)
    .then_some(latest)
}
