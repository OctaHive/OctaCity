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
    for (unavailable, cause, expected) in [
      (false, FactoryRunnerFailure::CodexOutputInvalid, "codex_output_invalid"),
      (
        false,
        FactoryRunnerFailure::CodexOutputMissingTerminal,
        "codex_output_missing_terminal",
      ),
      (
        false,
        FactoryRunnerFailure::CodexOutputMalformedJson,
        "codex_output_malformed_json",
      ),
      (true, FactoryRunnerFailure::CodexOutputInvalid, ""),
    ] {
      let events = Arc::new(RetainedRunnerFailure {
        job: fixture.execution.jobs()[0],
        attempt: fixture.execution.attempt_id(),
        cause,
      });
      let store = Arc::new(LegacyDiscovery {
        summary: summary.clone(),
        snapshot: snapshot.clone(),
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
        assert_eq!(wire["execution_failure"]["runner_failure"], expected);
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
