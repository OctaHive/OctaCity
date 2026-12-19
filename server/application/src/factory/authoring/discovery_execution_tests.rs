//! Detail reads enrich legacy list projections from the same retained Run journal.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::*;
use std::sync::atomic::{AtomicUsize, Ordering};

struct LegacyDiscovery {
  summary: FactoryRunSummary,
  snapshot: FactoryRunSnapshot,
  reads: AtomicUsize,
  journal_unavailable: bool,
}

/// Exercises the detail query against the same bounded shape PostgreSQL returns for a waiting Run.
pub async fn waiting_run_from_bounded_summary(
  mut summary: FactoryRunSummary,
  snapshot: FactoryRunSnapshot,
  projection: Arc<octacity_server_store::testing::InMemoryFactoryConfigurationStore>,
) -> FactoryRunSummary {
  struct Clock(octacity_server_domain::Timestamp);
  impl crate::FactoryExecutionClock for Clock {
    fn now(&self) -> Result<octacity_server_domain::Timestamp, ApplicationError> {
      Ok(self.0)
    }
  }
  let at = snapshot
    .lifecycle_checkpoints
    .iter()
    .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)
    .unwrap()
    .recorded_at;
  summary.diagnostics.human_actions.clear();
  let run_id = summary.id;
  let store = Arc::new(LegacyDiscovery {
    summary,
    snapshot,
    reads: AtomicUsize::new(0),
    journal_unavailable: false,
  });
  let handler = crate::AuthorizedQueryHandler::new(
    Arc::new(crate::TrustedNetworkManagementPolicy),
    Arc::new(
      FactoryDiscoveryHandlers::new(store.clone()).with_action_projection(projection.clone(), Arc::new(Clock(at))),
    ),
  );
  let context =
    crate::ManagementRequestContext::trusted_network(crate::ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
  let incomplete = handler
    .handle_query(&context, GetFactoryRunQuery { run_id })
    .await
    .unwrap();
  assert!(incomplete.diagnostics.human_actions.is_empty());
  projection
    .refresh_factory_action_projection(
      FactoryActionProjectionWork {
        run_id,
        source_version: incomplete.version,
      },
      at,
    )
    .await
    .unwrap();
  let result = handler
    .handle_query(&context, GetFactoryRunQuery { run_id })
    .await
    .unwrap();
  assert_eq!(
    store.reads.load(Ordering::SeqCst),
    0,
    "waiting detail must use the bounded action projection"
  );
  result
}
#[async_trait]
impl FactoryDiscoveryStore for LegacyDiscovery {
  async fn factory_run_summary(
    &self,
    _: FactoryRunId,
    _: FactoryRunListVisibility,
  ) -> Result<FactoryRunSummary, StoreError> {
    Ok(self.summary.clone())
  }
  async fn list_factory_runs(&self, _: ListFactoryRuns) -> Result<FactoryRunPage, StoreError> {
    unreachable!()
  }
  async fn list_project_factory_configurations(
    &self,
    _: ListProjectFactoryConfigurations,
  ) -> Result<CurrentFactoryConfigurationPage, StoreError> {
    unreachable!()
  }
  async fn list_phase_ready_entries(&self, _: ListPhaseReadyEntries) -> Result<PhaseReadyPage, StoreError> {
    unreachable!()
  }
}
#[async_trait]
impl FactoryRunStore for LegacyDiscovery {
  async fn factory_run_snapshot(&self, _: FactoryRunId) -> Result<FactoryRunSnapshot, StoreError> {
    self.reads.fetch_add(1, Ordering::SeqCst);
    if self.journal_unavailable {
      return Err(StoreError::Unavailable);
    }
    Ok(self.snapshot.clone())
  }
  async fn list_factory_run_diagnostics(
    &self,
    _: ListFactoryRunDiagnostics,
  ) -> Result<FactoryRunDiagnosticPage, StoreError> {
    unreachable!()
  }
  async fn claim_factory_run(&self, _: ClaimFactoryRun) -> Result<ClaimFactoryRunOutcome, StoreError> {
    unreachable!("read must not mutate")
  }
  async fn claim_factory_runs(&self, _: ClaimFactoryRuns) -> Result<Vec<ClaimedFactoryRun>, StoreError> {
    unreachable!("read must not mutate")
  }
  async fn commit_factory_run_transition(
    &self,
    _: CommitFactoryRunTransition,
  ) -> Result<CommitFactoryRunTransitionOutcome, StoreError> {
    unreachable!("read must not mutate")
  }
  async fn claim_factory_outbox(&self, _: ClaimFactoryOutbox) -> Result<Vec<ClaimedFactoryOutbox>, StoreError> {
    unreachable!("read must not mutate")
  }
  async fn settle_factory_outbox(&self, _: SettleFactoryOutbox) -> Result<FactoryOutboxRecord, StoreError> {
    unreachable!("read must not mutate")
  }
}

#[cfg(test)]
#[async_trait]
impl FactoryRunControlStore for LegacyDiscovery {
  async fn apply_factory_run_control(
    &self,
    request: ManagementMutation<ApplyFactoryRunControl>,
  ) -> Result<FactoryRunControlOutcome, StoreError> {
    assert_eq!(request.mutation().run_id, self.summary.id);
    assert_eq!(request.mutation().intent, FactoryRunControlIntent::Cancel);
    Ok(FactoryRunControlOutcome {
      disposition: MutationDisposition::Applied,
      run_id: self.summary.id,
      version: self.summary.version,
      state: self.summary.state,
      cancellation_requested: true,
    })
  }
}

#[cfg(test)]
struct RetainedRunnerFailure {
  job: octacity_server_domain::JobId,
  attempt: octacity_server_domain::AttemptId,
  cause: FactoryRunnerFailure,
}

#[cfg(test)]
const RETAINED_IMAGE: &str =
  "local.octacity/factory-delivery@sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[cfg(test)]
#[async_trait]
impl FactoryRunnerFailureReadStore for RetainedRunnerFailure {
  async fn read_terminal_runner_failure(
    &self,
    job: octacity_server_domain::JobId,
    attempt: octacity_server_domain::AttemptId,
    visibility: JobEventReadVisibility,
  ) -> Result<Option<FactoryRunnerFailure>, StoreError> {
    assert_eq!(job, self.job);
    assert_eq!(attempt, self.attempt);
    assert!(visibility.allows(&job));
    Ok(Some(self.cause))
  }

  async fn read_job_image(
    &self,
    job: octacity_server_domain::JobId,
    attempt: octacity_server_domain::AttemptId,
    visibility: JobEventReadVisibility,
  ) -> Result<Option<String>, StoreError> {
    assert_eq!(job, self.job);
    assert_eq!(attempt, self.attempt);
    assert!(visibility.allows(&job));
    Ok(Some(RETAINED_IMAGE.to_owned()))
  }
}

#[test]
fn stopped_rework_exposes_the_retained_verifier_refusal_to_the_pr_projection() {
  assert_pr_run_projection(
    Some((
      serde_json::json!({"node":"protected_tests","rejection":{"kind":"pr_rework_verification_unavailable"}}),
      "verification_unavailable",
    )),
    false,
    false,
  );
}

#[test]
fn recent_pr_run_projection_uses_the_summary_without_reading_the_execution_journal() {
  assert_pr_run_projection(None, false, false);
}

#[test]
fn stopped_rework_distinguishes_coder_credentials_from_failed_checks() {
  assert_pr_run_projection(
    Some((
      serde_json::json!({"node":"implementation","credential_check_failed":true,"execution_not_started":true}),
      "credentials_unavailable",
    )),
    false,
    false,
  );
}

#[test]
fn rework_publication_projection_marks_a_temporarily_unavailable_journal() {
  assert_pr_run_projection(None, true, false);
}

#[test]
fn completed_rework_distinguishes_reviewer_environment_from_failed_checks() {
  assert_pr_run_projection(None, false, true);
}

#[cfg(test)]
fn assert_pr_run_projection(stopped: Option<(serde_json::Value, &str)>, published: bool, review_environment: bool) {
  crate::factory::execution::tests::factory_reconciliation_tests::run_to_completion(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let memory = octacity_server_store::testing::InMemoryFactoryConfigurationStore::new();
    memory
      .seed_factory_admission(
        fixture.admission.clone(),
        FactoryWorkSourceScope {
          source: "delivery-pr-rework".parse().unwrap(),
          security_scope: ManagementSecurityScope::trusted_network(),
        },
        FactoryDigest::from_bytes([1; 32]),
        octacity_server_store::testing::management_mutation(()).audit(),
      )
      .unwrap();
    let mut summary = memory
      .factory_run_summary(fixture.admission.run.id(), FactoryRunListVisibility::all())
      .await
      .unwrap();
    let snapshot = memory.factory_run_snapshot(summary.id).await.unwrap();
    if let Some((mut failure, _)) = stopped.clone() {
      summary.state = FactoryRunState::Stopped;
      failure["node_attempt_id"] = serde_json::json!(fixture.attempt.id());
      summary.diagnostics.execution_failure = Some(serde_json::from_value(failure).unwrap());
    } else {
      summary.state = FactoryRunState::Completed;
      summary.diagnostics.completion = Some(
        serde_json::from_value(serde_json::json!({
          "terminal":"pull_request_updated","node_attempt_id":fixture.attempt.id(),
          "node":if review_environment {"review_environment_gate"} else {"publish_pull_request"},
          "outcome":if review_environment {"blocked"} else {"reworked"},
          "kind":if review_environment {"failure"} else {"success"},
          "command_status":if review_environment {Some("environment_unavailable")} else {None},
        }))
        .unwrap(),
      );
    }
    let association = octacity_server_store::IssueWorkAssociation {
      project_id: summary.project_id,
      issue_id: octacity_server_domain::IssueId::generate(),
      work_id: summary.work_id,
      run_id: summary.id,
      request_id: None,
      requirements_version: None,
    };
    let issues = crate::issue_test_support::manual_issue_store(summary.project_id).await;
    let store = Arc::new(LegacyDiscovery {
      summary,
      snapshot,
      reads: AtomicUsize::new(0),
      journal_unavailable: true,
    });
    let reader =
      crate::IssueExecutionHandlers::new(issues, store.clone(), Arc::new(crate::TrustedNetworkManagementPolicy));
    let selection = serde_json::from_value(serde_json::json!({
      "source": {"installation":pin("forge"),"capability":pin("reviews"),"configuration":pin("config"),"resource":pin("repo")},
      "item":{"resource":"native","item":"42"}
    })).unwrap();
    use crate::IssueCodeReviewExecutionReader as _;
    let retained = octacity_server_store::IssuePrReworkRun {
      association,
      head: "old-head".parse().unwrap(),
      reasons: vec![],
    };
    let statuses = reader
      .continuation_statuses(retained.association.project_id, [retained.association.run_id].into())
      .await
      .unwrap();
    let status = &statuses[&retained.association.run_id];
    let result = reader.continuation_run(&retained, status, None).await.unwrap();
    assert_eq!(store.reads.load(Ordering::SeqCst), 0);
    if let Some((_, expected)) = stopped {
      assert_eq!(serde_json::to_value(result).unwrap()["failure"], expected);
    } else if review_environment {
      assert_eq!(
        serde_json::to_value(result).unwrap()["failure"],
        "execution_environment_unavailable"
      );
    } else {
      assert_eq!(result.state, FactoryRunState::Completed);
      let exact = reader
        .continuation_run(&retained, status, Some(&selection))
        .await
        .unwrap();
      assert_eq!(store.reads.load(Ordering::SeqCst), 1);
      if published {
        assert_eq!(serde_json::to_value(exact).unwrap()["result_pending"], true);
      }
    }
  });
}

#[cfg(test)]
fn pin(key: &str) -> serde_json::Value {
  serde_json::json!({"identity":key,"version":"v1","digest":"01".repeat(32)})
}

#[test]
fn run_details_recover_stopped_execution_evidence_from_the_journal_behind_a_legacy_summary() {
  crate::factory::execution::tests::factory_reconciliation_tests::run_to_completion(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let memory = octacity_server_store::testing::InMemoryFactoryConfigurationStore::new();
    memory
      .seed_factory_admission(
        fixture.admission.clone(),
        FactoryWorkSourceScope {
          source: FactoryKey::new("manual").unwrap(),
          security_scope: ManagementSecurityScope::trusted_network(),
        },
        FactoryDigest::from_bytes([1; 32]),
        octacity_server_store::testing::management_mutation_with_request((), "detail-diagnosis").audit(),
      )
      .unwrap();
    let mut summary = memory
      .factory_run_summary(fixture.admission.run.id(), FactoryRunListVisibility::all())
      .await
      .unwrap();
    let mut snapshot = memory.factory_run_snapshot(summary.id).await.unwrap();
    snapshot.run = FactoryRun::restore(
      summary.id,
      fixture.admission.run.configuration().clone(),
      &snapshot.work,
      fixture.admission.run.subject().clone(),
      FactoryRunState::Stopped,
      FactoryRunVersion::new(2).unwrap(),
    )
    .unwrap();
    let ownership = FactoryClaimOwnership::new(fixture.attempt.owner().clone(), fixture.attempt.claim());
    snapshot.flow.data.stops.push(
      FlowNodeStop::new(
        &fixture.attempt,
        ownership,
        FlowNodeStopReason::ExecutionFailed,
        fixture.attempt.started_at(),
        BudgetUsage::default(),
        Some(&fixture.execution),
      )
      .unwrap(),
    );
    snapshot.flow.attempts.push(fixture.attempt.clone());
    snapshot.flow.data.inputs.push(fixture.input.clone());
    snapshot.flow.data.build_executions.push(fixture.execution.clone());
    summary.state = FactoryRunState::Stopped;
    summary.version = snapshot.run.version();
    use octacity_server_factory::EnvironmentPreparationFailure as Environment;
    for (unavailable, environment_failure, cause, expected) in [
      (
        false,
        None,
        FactoryRunnerFailure::CodexOutputInvalid,
        "codex_output_invalid",
      ),
      (
        false,
        None,
        FactoryRunnerFailure::CodexOutputMissingTerminal,
        "codex_output_missing_terminal",
      ),
      (
        false,
        None,
        FactoryRunnerFailure::CodexOutputMalformedJson,
        "codex_output_malformed_json",
      ),
      (true, None, FactoryRunnerFailure::CodexOutputInvalid, ""),
      (
        false,
        Some(Environment::ImageNotCached),
        FactoryRunnerFailure::CodexOutputInvalid,
        "",
      ),
      (
        false,
        Some(Environment::EnvironmentTimeout),
        FactoryRunnerFailure::CodexOutputInvalid,
        "",
      ),
    ] {
      let mut snapshot = snapshot.clone();
      if let Some(environment_failure) = environment_failure {
        let stop = snapshot
          .flow
          .data
          .stops
          .pop()
          .unwrap()
          .with_execution_not_started(true)
          .unwrap()
          .with_environment_failure(Some(environment_failure))
          .unwrap();
        snapshot.flow.data.stops.push(stop);
      }
      let events = Arc::new(RetainedRunnerFailure {
        job: fixture.execution.jobs()[0],
        attempt: fixture.execution.attempt_id(),
        cause,
      });
      let store = Arc::new(LegacyDiscovery {
        summary: summary.clone(),
        snapshot,
        reads: AtomicUsize::new(0),
        journal_unavailable: unavailable,
      });
      let query = crate::AuthorizedQueryHandler::new(
        Arc::new(crate::TrustedNetworkManagementPolicy),
        Arc::new(FactoryDiscoveryHandlers::new(store.clone()).with_runner_diagnostics(events)),
      );
      let details = query
        .handle_query(
          &crate::factory::admission::tests::factory_admission_tests::context(),
          GetFactoryRunQuery {
            run_id: fixture.admission.run.id(),
          },
        )
        .await
        .expect("optional missing historical diagnostics must not hide an authorized Run summary");
      let wire = serde_json::to_value(details.diagnostics).unwrap();
      if unavailable {
        assert!(wire.get("failure_context").is_none());
        assert_eq!(details.state, FactoryRunState::Stopped);
      } else {
        if environment_failure.is_some() {
          assert_eq!(wire["execution_failure"]["environment_image"], RETAINED_IMAGE);
          assert!(wire["execution_failure"].get("runner_failure").is_none());
        } else {
          assert_eq!(wire["execution_failure"]["runner_failure"], expected);
          assert!(wire["execution_failure"].get("environment_image").is_none());
        }
        assert_eq!(
          wire["execution_failure"]["node_attempt_id"],
          serde_json::json!(fixture.attempt.id())
        );
        assert_eq!(
          wire["failure_context"]["node"],
          serde_json::json!(fixture.attempt.node_key())
        );
      }
      assert_eq!(store.reads.load(Ordering::SeqCst), 1);
      store.reads.store(0, Ordering::SeqCst);
      let commands = crate::AuthorizedCommandHandler::new(
        Arc::new(crate::TrustedNetworkManagementPolicy),
        Arc::new(crate::FactoryOperatorHandlers::new(
          store.clone(),
          Arc::new(crate::TrustedNetworkManagementPolicy),
        )),
      );
      let outcome = commands
        .handle_command(
          &crate::factory::admission::tests::factory_admission_tests::context(),
          crate::CancelFactoryRunCommand {
            run_id: summary.id,
            expected_version: summary.version,
            idempotency_key: IdempotencyKey::new("cancel-without-diagnostic-history").unwrap(),
            requested_at: fixture.attempt.started_at(),
          },
        )
        .await
        .unwrap();
      assert!(outcome.cancellation_requested);
      assert_eq!(
        store.reads.load(Ordering::SeqCst),
        0,
        "authorization must not restore the diagnostic journal"
      );
    }
  });
}
