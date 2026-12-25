use crate::*;
use async_trait::async_trait;
use octacity_server_factory::*;
use octacity_server_store::*;
use std::sync::Arc;

struct Pending;
#[async_trait]
impl FactoryNodeExecutor for Pending {
  async fn cancel(
    &self,
    _: FactoryNodeExecutionRequest<'_>,
    _: octacity_server_domain::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, ApplicationError> {
    panic!("this fixture has no cancellable external operation")
  }

  async fn observe(&self, _: FactoryNodeExecutionRequest<'_>) -> Result<FactoryNodeExecutionStep, ApplicationError> {
    Ok(FactoryNodeExecutionStep::Waiting { execution: None })
  }
}
#[test]
fn unknown_nodes_persist_their_full_intent_before_execution_and_resume_without_rebuilding_it() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let store = Arc::new(octacity_server_store::testing::InMemoryFactoryConfigurationStore::new());
    let audit = octacity_server_store::testing::management_mutation_with_request((), "node-owner")
      .audit()
      .clone();
    store
      .seed_factory_run(fixture.admission.clone(), FactoryDigest::from_bytes([1; 32]), &audit)
      .unwrap();
    let run = &fixture.admission.run;
    let claim = FactoryRunClaimRecord::new(run.id(), fixture.attempt.owner().clone(), fixture.attempt.claim());
    store
      .claim_factory_run(ClaimFactoryRun {
        run_id: run.id(),
        expected_version: run.version(),
        record: claim.clone(),
        audit: FactoryAuditFact::new(
          run.id(),
          AuditActorKind::Worker,
          None,
          FactoryKey::new("factory.claimed").unwrap(),
          FactoryDigest::from_bytes([1; 32]),
          FactoryKey::new("accepted").unwrap(),
          claim.claim.claimed_at(),
        ),
      })
      .await
      .unwrap();
    let target = FactoryNodeTarget {
      flow_run_id: fixture.input.flow_run_id(),
      cycle_id: fixture.input.cycle_id(),
      node: fixture.input.node().clone(),
    };
    let runner = FactoryNodeRunner::new(
      store.clone(),
      Arc::new(Pending),
      crate::factory_node_test_support::clock(),
    );
    assert_eq!(
      runner
        .run_once(run.id(), claim.id, target.clone(), Some(fixture.input.clone()), at(11))
        .await
        .unwrap(),
      FactoryNodeStep::Advanced
    );
    let frozen = store.factory_run_snapshot(run.id()).await.unwrap();
    assert_eq!(
      frozen.flow.attempts[0].deadline(),
      at(1011),
      "the configured 1000ms execution budget begins at 11ms and is independent of the worker claim ending at 100ms"
    );
    assert_eq!(frozen.flow.data.inputs, vec![fixture.input.clone()]);
    assert_eq!(frozen.flow.data.build_intents.len(), 1);
    assert_eq!(frozen.flow.data.build_intents[0].priority(), 1);
    let operation = frozen.flow.data.build_intents[0].operation_id().unwrap();
    let restarted = FactoryNodeRunner::new(
      store.clone(),
      Arc::new(Pending),
      crate::factory_node_test_support::clock(),
    );
    assert_eq!(
      restarted
        .run_once(run.id(), claim.id, target, None, at(12))
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    let restored = store.factory_run_snapshot(run.id()).await.unwrap();
    assert_eq!(restored.flow.data.build_intents[0].operation_id().unwrap(), operation);
    assert_eq!(restored.flow.attempts.len(), 1);
    let successor = FactoryRunClaimRecord::new(
      run.id(),
      fixture.attempt.owner().clone(),
      FactoryClaim::new(
        FactoryClaimFence::new(FactoryDigest::from_bytes([2; 32])),
        at(101),
        at(200),
      )
      .unwrap(),
    );
    store
      .claim_factory_run(ClaimFactoryRun {
        run_id: run.id(),
        expected_version: restored.run.version(),
        record: successor.clone(),
        audit: FactoryAuditFact::new(
          run.id(),
          AuditActorKind::Worker,
          None,
          FactoryKey::new("factory.claimed").unwrap(),
          FactoryDigest::from_bytes([2; 32]),
          FactoryKey::new("accepted").unwrap(),
          at(101),
        ),
      })
      .await
      .unwrap();
    let builds = Arc::new(crate::factory_node_test_support::Builds::new_at(at(150)));
    let resumed = FactoryNodeRunner::new(
      store.clone(),
      Arc::new(FactoryNodeBuildAdapter::new(
        builds.clone(),
        Arc::new(crate::factory_node_test_support::Outputs(None)),
      )),
      crate::factory_node_test_support::clock(),
    );
    assert_eq!(
      resumed
        .run_once(
          run.id(),
          successor.id,
          FactoryNodeTarget {
            flow_run_id: fixture.input.flow_run_id(),
            cycle_id: fixture.input.cycle_id(),
            node: fixture.input.node().clone(),
          },
          None,
          at(150)
        )
        .await
        .unwrap(),
      FactoryNodeStep::Waiting
    );
    let after = store.factory_run_snapshot(run.id()).await.unwrap();
    assert_eq!(
      after.flow.attempts, restored.flow.attempts,
      "a successor cannot renew the original execution window"
    );
    assert_eq!(after.flow.data.build_intents, restored.flow.data.build_intents);
    assert_eq!(after.flow.data.build_executions.len(), 1);
    assert_eq!(builds.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn the_common_owner_dispatches_an_ordinary_build_only_after_its_intent_is_durable() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let store = Arc::new(octacity_server_store::testing::InMemoryFactoryConfigurationStore::new());
    let audit = octacity_server_store::testing::management_mutation_with_request((), "build-owner")
      .audit()
      .clone();
    store
      .seed_factory_run(fixture.admission.clone(), FactoryDigest::from_bytes([1; 32]), &audit)
      .unwrap();
    let run = &fixture.admission.run;
    let claim = FactoryRunClaimRecord::new(run.id(), fixture.attempt.owner().clone(), fixture.attempt.claim());
    store
      .claim_factory_run(ClaimFactoryRun {
        run_id: run.id(),
        expected_version: run.version(),
        record: claim.clone(),
        audit: FactoryAuditFact::new(
          run.id(),
          AuditActorKind::Worker,
          None,
          FactoryKey::new("factory.claimed").unwrap(),
          FactoryDigest::from_bytes([1; 32]),
          FactoryKey::new("accepted").unwrap(),
          claim.claim.claimed_at(),
        ),
      })
      .await
      .unwrap();
    let builds = Arc::new(crate::factory_node_test_support::Builds::new());
    let adapter = Arc::new(FactoryNodeBuildAdapter::new(
      builds.clone(),
      Arc::new(crate::factory_node_test_support::Outputs(None)),
    ));
    let runner = FactoryNodeRunner::new(store.clone(), adapter, crate::factory_node_test_support::clock());
    let target = FactoryNodeTarget {
      flow_run_id: fixture.input.flow_run_id(),
      cycle_id: fixture.input.cycle_id(),
      node: fixture.input.node().clone(),
    };
    runner
      .run_once(run.id(), claim.id, target.clone(), Some(fixture.input), at(11))
      .await
      .unwrap();
    assert!(builds.requests.lock().unwrap().is_empty());
    assert_eq!(
      runner.run_once(run.id(), claim.id, target, None, at(31)).await.unwrap(),
      FactoryNodeStep::Waiting
    );
    let snapshot = store.factory_run_snapshot(run.id()).await.unwrap();
    assert_eq!(snapshot.run.state(), FactoryRunState::Running);
    assert_eq!(snapshot.flow.data.build_executions.len(), 1);
    assert_eq!(
      snapshot.flow.data.build_executions[0].operation_id(),
      snapshot.flow.data.build_intents[0].operation_id().unwrap()
    );
    assert_eq!(
      builds.requests.lock().unwrap()[0].operation_id,
      snapshot.flow.data.build_intents[0].operation_id().unwrap()
    );
  });
}
fn at(value: i64) -> octacity_server_domain::Timestamp {
  octacity_server_domain::Timestamp::from_unix_millis(value).unwrap()
}

struct MovingClock(std::sync::atomic::AtomicI64);
impl FactoryExecutionClock for MovingClock {
  fn now(&self) -> Result<octacity_server_domain::Timestamp, ApplicationError> {
    Ok(at(self.0.load(std::sync::atomic::Ordering::SeqCst)))
  }
}
struct ExpiringExecution(Arc<MovingClock>);
#[async_trait]
impl FactoryNodeExecutor for ExpiringExecution {
  async fn observe(&self, _: FactoryNodeExecutionRequest<'_>) -> Result<FactoryNodeExecutionStep, ApplicationError> {
    self.0.0.store(10_000, std::sync::atomic::Ordering::SeqCst);
    Ok(FactoryNodeExecutionStep::Waiting { execution: None })
  }
  async fn cancel(
    &self,
    _: FactoryNodeExecutionRequest<'_>,
    _: octacity_server_domain::Timestamp,
  ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
    panic!("this observation does not cancel")
  }
}

#[test]
fn an_async_executor_cannot_publish_or_acknowledge_progress_after_its_observer_claim_expires() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let store = Arc::new(octacity_server_store::testing::InMemoryFactoryConfigurationStore::new());
    let audit = octacity_server_store::testing::management_mutation_with_request((), "expired-observer")
      .audit()
      .clone();
    store
      .seed_factory_run(fixture.admission.clone(), FactoryDigest::from_bytes([1; 32]), &audit)
      .unwrap();
    let run = &fixture.admission.run;
    let claim = FactoryRunClaimRecord::new(run.id(), fixture.attempt.owner().clone(), fixture.attempt.claim());
    store
      .claim_factory_run(ClaimFactoryRun {
        run_id: run.id(),
        expected_version: run.version(),
        record: claim.clone(),
        audit: FactoryAuditFact::new(
          run.id(),
          AuditActorKind::Worker,
          None,
          FactoryKey::new("factory.claimed").unwrap(),
          FactoryDigest::from_bytes([1; 32]),
          FactoryKey::new("accepted").unwrap(),
          at(10),
        ),
      })
      .await
      .unwrap();
    let clock = Arc::new(MovingClock(11.into()));
    let runner = FactoryNodeRunner::new(store.clone(), Arc::new(ExpiringExecution(clock.clone())), clock);
    let target = FactoryNodeTarget {
      flow_run_id: fixture.input.flow_run_id(),
      cycle_id: fixture.input.cycle_id(),
      node: fixture.input.node().clone(),
    };
    runner
      .run_once(run.id(), claim.id, target.clone(), Some(fixture.input), at(11))
      .await
      .unwrap();
    let frozen = store.factory_run_snapshot(run.id()).await.unwrap();
    assert!(
      runner.run_once(run.id(), claim.id, target, None, at(12)).await.is_err(),
      "the caller's pre-await timestamp cannot keep an expired observer alive"
    );
    assert_eq!(store.factory_run_snapshot(run.id()).await.unwrap(), frozen);
  });
}

#[test]
fn dependency_timeout_is_retained_before_the_observer_claim_expires() {
  use crate::factory::execution::factory_environment_inputs::{
    FactoryEnvironmentInvocation, PrepareFactoryEnvironment, prepare_environment,
  };
  use octacity_server_domain::{ProjectPolicyVersion, Timestamp};
  use octacity_server_factory::{FlowEnvironmentPin, FlowPreparationFailure};
  use std::sync::atomic::Ordering;

  struct StalledPreparation(Arc<MovingClock>);
  #[async_trait]
  impl FactoryEnvironmentInputSource for StalledPreparation {
    async fn prepare(
      &self,
      request: PrepareFactoryEnvironment<'_>,
    ) -> Result<PreparedFactoryEnvironment, OrdinaryBuildApplicationError> {
      self.0.0.store(request.deadline.unix_millis(), Ordering::SeqCst);
      Err(OrdinaryBuildApplicationError::PreparationRejected(
        FlowPreparationFailure::DependencyPreparationTimeout,
      ))
    }
  }
  #[async_trait]
  impl FactoryNodeExecutor for StalledPreparation {
    async fn observe(
      &self,
      request: FactoryNodeExecutionRequest<'_>,
    ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
      let (mut context, _) = super::super::factory_test_support::ordinary_context::context();
      context.configuration.definition.environment = Some(
        serde_json::from_value(serde_json::json!({
          "project_policy_version": 1, "nodes": {"worker": "checks"}
        }))
        .unwrap(),
      );
      prepare_environment(
        Some(self),
        &context,
        request.build.unwrap(),
        request.admitted,
        FactoryEnvironmentInvocation {
          task_digest: FactoryDigest::from_bytes([26; 32]),
          tasks: &[],
          candidate: None,
          documents: &[],
          additional_inputs: &[],
          work_inputs: &[],
        },
        &request.ownership,
        self.0.as_ref(),
      )
      .await
      .map_err(super::super::factory_node_build::build_error)?;
      panic!("a stalled preparation must not accept a Build")
    }
    async fn cancel(
      &self,
      _: FactoryNodeExecutionRequest<'_>,
      _: Timestamp,
    ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
      panic!("this test observes preparation")
    }
  }

  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let mut pins = fixture.admission.flow.execution_slots();
    pins[0].environment = Some(FlowEnvironmentPin {
      project_policy_version: ProjectPolicyVersion::INITIAL,
      contracts_digest: FactoryDigest::from_bytes([26; 32]),
    });
    fixture.admission.flow = fixture.admission.flow.with_execution_bindings(pins).unwrap();
    let store = Arc::new(octacity_server_store::testing::InMemoryFactoryConfigurationStore::new());
    let audit = octacity_server_store::testing::management_mutation_with_request((), "dependency-timeout")
      .audit()
      .clone();
    store
      .seed_factory_run(fixture.admission.clone(), FactoryDigest::from_bytes([1; 32]), &audit)
      .unwrap();
    let run = &fixture.admission.run;
    let claim = FactoryRunClaimRecord::new(
      run.id(),
      fixture.attempt.owner().clone(),
      octacity_server_factory::FactoryClaim::new(fixture.attempt.claim().fence(), at(10), at(50)).unwrap(),
    );
    store
      .claim_factory_run(ClaimFactoryRun {
        run_id: run.id(),
        expected_version: run.version(),
        record: claim.clone(),
        audit: FactoryAuditFact::new(
          run.id(),
          AuditActorKind::Worker,
          None,
          "factory.claimed".parse().unwrap(),
          FactoryDigest::from_bytes([1; 32]),
          "accepted".parse().unwrap(),
          at(10),
        ),
      })
      .await
      .unwrap();
    let clock = Arc::new(MovingClock(11.into()));
    let runner = FactoryNodeRunner::new(
      store.clone(),
      Arc::new(StalledPreparation(clock.clone())),
      clock.clone(),
    );
    let target = FactoryNodeTarget {
      flow_run_id: fixture.input.flow_run_id(),
      cycle_id: fixture.input.cycle_id(),
      node: fixture.input.node().clone(),
    };
    assert_eq!(
      runner
        .run_once(run.id(), claim.id, target.clone(), Some(fixture.input), at(11))
        .await
        .unwrap(),
      FactoryNodeStep::Advanced
    );
    clock.0.store(12, Ordering::SeqCst);
    assert_eq!(
      runner.run_once(run.id(), claim.id, target, None, at(12)).await.unwrap(),
      FactoryNodeStep::ExecutionStopped
    );
    let stopped = store.factory_run_snapshot(run.id()).await.unwrap();
    assert!(stopped.flow.data.build_executions.is_empty());
    let summary =
      serde_json::to_value(octacity_server_store::FactoryRunSummaryDiagnostics::from_snapshot(&stopped).unwrap())
        .unwrap();
    assert_eq!(
      summary["execution_failure"]["preparation_failure"],
      "dependency_preparation_timeout"
    );
  });
}

pub(crate) mod profile_selection;

#[path = "factory_node_issue_fields_tests.rs"]
mod issue_fields;

#[test]
fn execution_trace_refusal_survives_owner_recovery_and_run_details() {
  struct FrozenTraceInput(FlowNodeInput);
  #[async_trait]
  impl FactoryFlowInputPreparer for FrozenTraceInput {
    async fn prepare(&self, _: &FactoryRunSnapshot, _: &FactoryNodeTarget) -> Result<FlowNodeInput, ApplicationError> {
      Ok(self.0.clone())
    }
  }
  struct RejectedTrace;
  #[async_trait]
  impl FactoryNodeExecutor for RejectedTrace {
    async fn observe(&self, _: FactoryNodeExecutionRequest<'_>) -> Result<FactoryNodeExecutionStep, ApplicationError> {
      Err(crate::factory::execution::factory_node_build::build_error(
        OrdinaryBuildApplicationError::ExecutionTraceInvalid(crate::FactoryExecutionTraceFailure::SensitiveMaterial),
      ))
    }
    async fn cancel(
      &self,
      _: FactoryNodeExecutionRequest<'_>,
      _: octacity_server_domain::Timestamp,
    ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
      panic!("reading a rejected journal cannot cancel execution")
    }
  }
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let run = fixture.admission.run.id();
    let (store, claim) = crate::factory::execution::factory_test_support::start_profile_run(
      fixture.admission,
      FactoryClaimOwnership::new(fixture.attempt.owner().clone(), fixture.attempt.claim()),
    )
    .await;
    let runner = || {
      FactoryFlowRunner::new(
        store.clone(),
        Arc::new(RejectedTrace),
        Arc::new(FrozenTraceInput(fixture.input.clone())),
        crate::factory_node_test_support::clock(),
      )
    };
    for now in [11, 12] {
      assert_eq!(
        runner().reconcile_flow(run, claim.id, at(now)).await.unwrap(),
        FactoryFlowStep::Advanced
      );
    }
    let stopped = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(stopped.run.state(), FactoryRunState::Stopped);
    assert_eq!(stopped.flow.data.build_intents.len(), 1);
    let failure = stopped
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == stopped.current.lifecycle_checkpoint_id)
      .unwrap()
      .flow_failure
      .as_ref()
      .unwrap();
    let bytes = serde_json::to_vec(failure).unwrap();
    let restored: FactoryFlowFailure = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(&restored, failure);
    assert_eq!(
      serde_json::to_value(&restored).unwrap()["reason"],
      serde_json::json!({"kind":"execution_trace_invalid","detail":"sensitive_material"})
    );
    let queries = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store.clone())),
    );
    let details = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery { run_id: run },
      )
      .await
      .unwrap();
    assert_eq!(
      serde_json::to_value(details.diagnostics).unwrap()["flow_failure"]["reason"],
      serde_json::json!({"kind":"execution_trace_invalid","detail":"sensitive_material"})
    );
    assert_eq!(
      runner().reconcile_flow(run, claim.id, at(13)).await.unwrap(),
      FactoryFlowStep::Waiting
    );
    assert_eq!(stopped, store.factory_run_snapshot(run).await.unwrap());
  });
}
