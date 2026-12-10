use octacity_server_application::{
  CheckFailureMeaning, PrCheckConclusion, PrCheckIdentity, PrCheckObservation, PrCheckObservedState, PrCheckReview,
  PrCheckRun, PrCheckStatus, PrCheckWorkflow, ReconciledPrCheck, assess_pr_checks,
};
use std::num::{NonZeroU32, NonZeroU64};

fn check(id: &str, state: PrCheckObservedState, run: u64, attempt: u32) -> PrCheckObservation<'_> {
  PrCheckObservation {
    id,
    name: "test",
    producer_id: Some("17"),
    workflow: Some(PrCheckWorkflow {
      run: PrCheckRun {
        workflow_id: "72",
        event: "pull_request",
        review: PrCheckReview::Current,
        number: NonZeroU64::new(run).unwrap(),
      },
      run_attempt: NonZeroU32::new(attempt),
    }),
    state,
  }
}

fn assess<'a>(
  checks: impl IntoIterator<Item = PrCheckObservation<'a>>,
  meaning: CheckFailureMeaning,
) -> ReconciledPrCheck {
  let identity = PrCheckIdentity {
    name: "test".parse().unwrap(),
    producer_id: "17".parse().unwrap(),
    workflow_id: "72".parse().unwrap(),
    event: "pull_request".parse().unwrap(),
  };
  let checks: Vec<_> = checks.into_iter().collect();
  let runs: Vec<_> = checks
    .iter()
    .filter_map(|check| check.workflow.map(|workflow| workflow.run))
    .collect();
  let assessments = assess_pr_checks(runs, checks, &[(identity.clone(), meaning)].into());
  assert_eq!(assessments.len(), 1);
  assessments[&identity].clone()
}

#[test]
fn the_latest_provider_run_and_attempt_win_in_either_order() {
  use PrCheckConclusion::{Failed, Passed};
  use PrCheckObservedState::Completed;
  for (old_run, old_attempt, run, attempt) in [(7, 3, 8, 1), (8, 1, 8, 2)] {
    for reversed in [false, true] {
      let mut checks = [
        check("90", Completed(Some(Failed)), old_run, old_attempt),
        check("3", Completed(Some(Passed)), run, attempt),
      ];
      if reversed {
        checks.reverse();
      }
      let result = assess(checks, CheckFailureMeaning::TestDefect);
      assert_eq!(result.status, PrCheckStatus::Passed);
      assert_eq!(result.attempt_id.as_ref().unwrap().as_str(), "3");
    }
  }
}

#[test]
fn a_newer_pending_attempt_supersedes_a_test_failure() {
  let checks = [
    check(
      "90",
      PrCheckObservedState::Completed(Some(PrCheckConclusion::Failed)),
      8,
      1,
    ),
    check("3", PrCheckObservedState::Pending, 8, 2),
  ];
  let result = assess(checks, CheckFailureMeaning::TestDefect);
  assert_eq!(result.status, PrCheckStatus::Pending);
  assert_eq!(result.attempt_id.as_ref().unwrap().as_str(), "3");
}

#[test]
fn an_ambiguous_generation_or_unverified_origin_cannot_replace_the_result() {
  use PrCheckConclusion::{Failed, Passed};
  use PrCheckObservedState::Completed;
  let mut no_producer = check("3", Completed(Some(Passed)), 8, 2);
  no_producer.producer_id = None;
  let mut no_job = check("3", Completed(Some(Passed)), 8, 2);
  no_job.workflow = None;
  let mut unknown_review = check("3", Completed(Some(Passed)), 8, 2);
  unknown_review.workflow.as_mut().unwrap().run.review = PrCheckReview::Unknown;
  for other in [
    check("3", Completed(Some(Passed)), 8, 1),
    no_producer,
    no_job,
    unknown_review,
  ] {
    let result = assess(
      [check("90", Completed(Some(Failed)), 8, 1), other],
      CheckFailureMeaning::TestDefect,
    );
    assert_eq!(result.status, PrCheckStatus::Indeterminate);
    assert!(result.attempt_id.is_none());
  }
}

#[test]
fn optional_checks_and_known_mismatches_cannot_replace_a_required_check() {
  use PrCheckConclusion::{Failed, Passed};
  use PrCheckObservedState::Completed;
  let different = || check("3", Completed(Some(Failed)), 8, 2);
  let mut optional = different();
  optional.name = "lint";
  let mut producer = different();
  producer.producer_id = Some("18");
  let mut workflow = different();
  workflow.workflow.as_mut().unwrap().run.workflow_id = "83";
  let mut event = different();
  event.workflow.as_mut().unwrap().run.event = "workflow_dispatch";
  let mut review = different();
  review.workflow.as_mut().unwrap().run.review = PrCheckReview::Other;
  for other in [optional, producer, workflow, event, review] {
    let missing = assess([PrCheckObservation { ..other }], CheckFailureMeaning::TestDefect);
    assert_eq!(missing.status, PrCheckStatus::Missing);
    assert!(missing.attempt_id.is_none());
    let result = assess(
      [check("90", Completed(Some(Passed)), 8, 1), other],
      CheckFailureMeaning::TestDefect,
    );
    assert_eq!(result.status, PrCheckStatus::Passed);
    assert_eq!(result.attempt_id.as_ref().unwrap().as_str(), "90");
  }
}

#[test]
fn the_failure_policy_and_normalized_conclusions_determine_the_verdict() {
  use CheckFailureMeaning::{Infrastructure, TestDefect, Unclassified};
  use PrCheckConclusion::{Cancelled, Failed, Skipped, TimedOut};
  use PrCheckObservedState::{Completed, Pending, Running, Unknown};
  for (meaning, state, expected) in [
    (TestDefect, Completed(Some(Failed)), PrCheckStatus::TestDefect),
    (
      Infrastructure,
      Completed(Some(Failed)),
      PrCheckStatus::InfrastructureFailure,
    ),
    (Unclassified, Completed(Some(Failed)), PrCheckStatus::Indeterminate),
    (
      TestDefect,
      Completed(Some(TimedOut)),
      PrCheckStatus::InfrastructureFailure,
    ),
    (TestDefect, Completed(Some(Skipped)), PrCheckStatus::Skipped),
    (TestDefect, Completed(Some(Cancelled)), PrCheckStatus::Cancelled),
    (TestDefect, Completed(None), PrCheckStatus::Indeterminate),
    (TestDefect, Pending, PrCheckStatus::Pending),
    (TestDefect, Running, PrCheckStatus::Running),
    (TestDefect, Unknown, PrCheckStatus::Indeterminate),
  ] {
    let result = assess([check("80", state, 8, 1)], meaning);
    assert_eq!(result.status, expected);
    assert_eq!(result.attempt_id.as_ref().unwrap().as_str(), "80");
  }
}

#[test]
fn only_the_latest_workflow_run_can_supply_the_required_job() {
  use PrCheckConclusion::{Failed, Passed};
  use PrCheckObservedState::Completed;
  let older = || check("90", Completed(Some(Failed)), 10, 1);
  let other_job = |run| PrCheckObservation {
    name: "lint",
    ..check("30", Completed(Some(Passed)), run, 2)
  };
  let result = assess([older(), other_job(11)], CheckFailureMeaning::TestDefect);
  assert_eq!(result.status, PrCheckStatus::Missing);
  assert!(result.attempt_id.is_none());

  let result = assess([older(), other_job(10)], CheckFailureMeaning::TestDefect);
  assert_eq!(result.status, PrCheckStatus::TestDefect);
  assert_eq!(result.attempt_id.as_ref().unwrap().as_str(), "90");
}
