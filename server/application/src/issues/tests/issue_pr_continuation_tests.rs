use super::continuation::continuation_state;
use super::*;
use octacity_server_factory::{FactoryRunId, FactoryRunState};
use octacity_server_store::{
  IssueCheckState, IssuePrMonitor, IssuePrPendingReason, IssuePrPendingRework, PrMonitorStatus,
};

#[test]
fn stopped_rework_keeps_the_saved_profile_and_trace_causes() {
  use octacity_server_store::testing::{InMemoryFactoryConfigurationStore, InMemoryProjectStore};
  use octacity_server_store::{FactoryFlowFailureReason, IssuePrReworkRun, IssuePrRunStatus, IssueWorkAssociation};
  use serde_json::json;

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let reader = IssueExecutionHandlers::new(
      Arc::new(InMemoryProjectStore::new()),
      Arc::new(InMemoryFactoryConfigurationStore::new()),
      Arc::new(TrustedNetworkManagementPolicy),
    );
    let association = IssueWorkAssociation {
      project_id: ProjectId::generate(),
      issue_id: IssueId::generate(),
      request_id: None,
      requirements_version: None,
      work_id: octacity_server_factory::WorkEnvelopeId::generate(),
      run_id: FactoryRunId::generate(),
    };
    let retained = IssuePrReworkRun {
      association,
      head: "original-head".parse().unwrap(),
      reasons: vec![],
    };
    for (saved, expected) in [
      (
        json!({"kind": "profile_selection_timed_out"}),
        "profile_selection_timed_out",
      ),
      (
        json!({"kind": "execution_trace_invalid", "detail": "invalid_format"}),
        "execution_trace_invalid",
      ),
      (json!({"kind": "execution_trace_invalid"}), "execution_trace_invalid"),
      (serde_json::Value::Null, "run_stopped"),
    ] {
      let flow_failure: Option<FactoryFlowFailureReason> = serde_json::from_value(saved).unwrap();
      let status = IssuePrRunStatus {
        run_id: retained.association.run_id,
        work_id: retained.association.work_id,
        state: FactoryRunState::Stopped,
        version: octacity_server_factory::FactoryRunVersion::new(2).unwrap(),
        completion: None,
        failure: None,
        flow_failure,
        input_rejected: false,
      };
      let projection = reader.continuation_run(&retained, &status, None).await.unwrap();
      assert_eq!(serde_json::to_value(projection).unwrap()["failure"], expected);
    }
  });
}

#[test]
fn monitor_state_keeps_waiting_active_and_terminal_facts_distinct() {
  use IssuePrContinuationState::*;
  let head = "current-head".parse().unwrap();
  let mut monitor = IssuePrMonitor {
    publication: None,
    status: PrMonitorStatus::Waiting,
    origin_run_id: FactoryRunId::generate(),
    observation: Some(IssueCodeReviewObservation {
      selection: serde_json::from_value(serde_json::json!({
        "source": {"installation":pin("forge"),"capability":pin("reviews"),"configuration":pin("config"),"resource":pin("repo")},
        "item":{"resource":"native","item":"42"}
      })).unwrap(),
      observed_at: octacity_server_domain::Timestamp::from_unix_millis(42).unwrap(),
      title: None, number: None, url: None, author: None, state: Some(IssueCodeReviewState::Open),
      draft: Some(false), head: Some(head), base: None, changed_files: None, additions: None, deletions: None,
      review: Some("approved".parse().unwrap()), checks: None, check_details: None,
    }),
    origin: None,
    pending: None,
    current_run: None,
    runs: vec![],
  };
  let state = |monitor: &IssuePrMonitor, run: Option<&IssuePrContinuationRun>| {
    continuation_state(monitor, run, IssueCodeReviewAvailability::Available)
  };
  let observation = monitor.observation.as_mut().unwrap();
  observation.check_details = Some(IssueExternalChecks {
    source: IssueExternalCheckSource::ExternalCi,
    head: observation.head.clone().unwrap(),
    observed_at: observation.observed_at,
    has_more: false,
    items: vec![IssueExternalCheck {
      id: "check".parse().unwrap(),
      name: "test".parse().unwrap(),
      producer: None,
      required: Some(true),
      state: IssueCheckState::Pending,
    }],
  });
  assert_eq!(state(&monitor, None).0, WaitingChecks);
  monitor
    .observation
    .as_mut()
    .unwrap()
    .check_details
    .as_mut()
    .unwrap()
    .items[0]
    .state = IssueCheckState::Unavailable;
  assert_eq!(
    state(&monitor, None),
    (Blocked, Some(IssuePrContinuationBlock::ChecksUnavailable))
  );
  monitor
    .observation
    .as_mut()
    .unwrap()
    .check_details
    .as_mut()
    .unwrap()
    .items[0]
    .state = IssueCheckState::Pass;
  assert_eq!(state(&monitor, None).0, WaitingMerge);
  monitor.observation.as_mut().unwrap().review = Some("awaiting_review".parse().unwrap());
  assert_eq!(state(&monitor, None).0, WaitingReview);

  monitor.pending = Some(IssuePrPendingRework {
    reason: IssuePrPendingReason::Ready,
    reasons: vec![],
    admission_blocker: None,
  });
  assert_eq!(state(&monitor, None).0, Queued);
  let mut run = IssuePrContinuationRun::new(
    FactoryRunId::generate(),
    FactoryRunState::Admitted,
    monitor.observation.as_ref().unwrap().head.clone().unwrap(),
    vec![],
  );
  assert_eq!(state(&monitor, Some(&run)).0, Queued);
  run.state = FactoryRunState::Running;
  assert_eq!(state(&monitor, Some(&run)).0, Active);
  run.state = FactoryRunState::Stopped;
  assert_eq!(
    state(&monitor, Some(&run)),
    (Blocked, Some(IssuePrContinuationBlock::RunStopped))
  );
  monitor.pending.as_mut().unwrap().reason = IssuePrPendingReason::RoundLimit;
  assert_eq!(
    state(&monitor, None),
    (Blocked, Some(IssuePrContinuationBlock::RoundLimit))
  );
  monitor.pending = None;
  monitor.status = PrMonitorStatus::Unavailable;
  assert_eq!(
    state(&monitor, None),
    (Blocked, Some(IssuePrContinuationBlock::ObservationUnavailable))
  );

  monitor.status = PrMonitorStatus::Finished;
  monitor.observation.as_mut().unwrap().state = Some(IssueCodeReviewState::Closed);
  assert_eq!(state(&monitor, Some(&run)).0, Closed);
  monitor.observation.as_mut().unwrap().state = Some(IssueCodeReviewState::Merged);
  assert_eq!(state(&monitor, Some(&run)).0, Merged);
  monitor.observation = None;
  assert_eq!(state(&monitor, None).0, Finished);
  monitor.status = PrMonitorStatus::Waiting;
  assert_eq!(state(&monitor, None).0, WaitingObservation);
}

fn pin(identity: &str) -> serde_json::Value {
  serde_json::json!({"identity":identity,"version":"v1","digest":"01".repeat(32)})
}
