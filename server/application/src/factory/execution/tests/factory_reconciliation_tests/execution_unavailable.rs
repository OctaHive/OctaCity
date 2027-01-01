//! Worker-to-discovery regression over the real execution and read owners.
use super::*;

#[test]
fn reconciler_retains_missing_execution_for_run_details_without_retrying_or_replacing_the_attempt() {
  run_to_completion(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        fixture.admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(41),
        octacity_server_store::testing::management_mutation_with_request((), "missing-execution").audit(),
      )
      .unwrap();
    let executor = Arc::new(MissingExecution(
      AtomicUsize::new(0),
      octacity_server_domain::BuildId::generate(),
      octacity_server_domain::AttemptId::generate(),
      octacity_server_domain::JobId::generate(),
    ));
    let make_worker = || {
      FactoryReconciler::with_clock(
        store.clone(),
        key("worker.execution"),
        1,
        1,
        Arc::new(FixedClock(time(11))),
        Arc::new(crate::FactoryFlowRunner::new(
          store.clone(),
          executor.clone(),
          Arc::new(FrozenInput(fixture.input.clone())),
          Arc::new(FixedClock(time(11))),
        )),
      )
      .unwrap()
    };
    let worker = make_worker();
    let shutdown = FactoryReconciliationShutdown::new();
    let started = worker.run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(started.failed, 0);
    let before = store.factory_run_snapshot(fixture.admission.run.id()).await.unwrap();
    assert_eq!(before.flow.attempts.len(), 1);
    let transient = worker.run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(transient.failed, 1);
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap(),
      before,
      "a storage outage is not proof that a retained implementation disappeared"
    );
    executor.0.store(1, Ordering::SeqCst);
    let blocked = worker.run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      blocked.failed, 0,
      "a known missing retained dependency is a persisted wait, not a lost worker error"
    );
    assert_eq!(blocked.waiting, 1);
    let retained = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert_eq!(
      retained.flow, before.flow,
      "waiting must retain the original attempt, input, pins and reservation"
    );
    assert_eq!(retained.run.state(), octacity_server_factory::FactoryRunState::Waiting);
    let queries = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store.clone())),
    );
    let details = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery {
          run_id: before.run.id(),
        },
      )
      .await
      .unwrap();
    let wire = serde_json::json!({"diagnostics": details.diagnostics});
    assert_eq!(
      wire["diagnostics"]["execution_unavailable"]["id"],
      serde_json::json!(before.flow.attempts[0].id())
    );
    assert_eq!(
      wire["diagnostics"]["execution_unavailable"]["node"],
      serde_json::json!(fixture.input.node())
    );
    let page = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::ListFactoryDiagnosticsQuery::try_new(
          before.run.id(),
          serde_json::from_str("\"node-attempts\"").unwrap(),
          None,
          10,
        )
        .unwrap(),
      )
      .await
      .unwrap();
    assert_eq!(
      serde_json::to_value(page).unwrap()["items"][0]["record"]["wait_reason"],
      "retained_execution_unavailable"
    );
    let repeated = make_worker().run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(repeated.waiting, 1);
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap(),
      retained,
      "restart and repeated reconciliation must not append identical diagnostics"
    );
    executor.0.store(2, Ordering::SeqCst);
    let _ = make_worker().run_once(time(10), time(20), &shutdown).await.unwrap();
    let restored = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery {
          run_id: before.run.id(),
        },
      )
      .await
      .unwrap();
    assert!(
      serde_json::to_value(restored.diagnostics)
        .unwrap()
        .get("execution_unavailable")
        .is_none(),
      "restoring the retained implementation clears the current wait without rewriting its history"
    );
    // Repeated recovery must clear the current blocker without rewriting history.
    for mode in [1, 2] {
      executor.0.store(mode, Ordering::SeqCst);
      assert_eq!(
        make_worker()
          .run_once(time(10), time(20), &shutdown)
          .await
          .unwrap()
          .failed,
        0
      );
    }
    let resumed = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery {
          run_id: before.run.id(),
        },
      )
      .await
      .unwrap();
    assert!(
      resumed.diagnostics.execution_unavailable.is_none(),
      "an earlier terminal-usage observation cannot keep a newer resolved availability wait alive"
    );
    executor.0.store(1, Ordering::SeqCst);
    assert_eq!(
      make_worker()
        .run_once(time(10), time(20), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    let blocked = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery {
          run_id: before.run.id(),
        },
      )
      .await
      .unwrap();
    let before_control = store.factory_run_snapshot(before.run.id()).await.unwrap();
    let control = crate::ManagementCommandUseCase::execute_management_command(
      &crate::FactoryControlHandlers::new(store.clone()),
      &crate::factory::admission::tests::factory_admission_tests::context(),
      &crate::ManagementAuthorizationGrant::new(crate::ManagementVisibility::all()),
      crate::CancelFactoryRunCommand {
        run_id: before.run.id(),
        expected_version: blocked.version,
        idempotency_key: octacity_server_store::IdempotencyKey::new("pending-cancel-keeps-execution-wait").unwrap(),
        requested_at: time(12),
      },
    )
    .await
    .unwrap();
    assert!(control.cancellation_requested);
    let pending = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery {
          run_id: before.run.id(),
        },
      )
      .await
      .unwrap();
    assert_eq!(pending.state, octacity_server_factory::FactoryRunState::Waiting);
    assert_eq!(
      pending.diagnostics.execution_unavailable, blocked.diagnostics.execution_unavailable,
      "accepting a control intent must not erase an unresolved implementation blocker"
    );
    assert_eq!(pending.diagnostics.budget, blocked.diagnostics.budget);
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap().flow,
      before_control.flow
    );
  });
}
struct FrozenInput(octacity_server_factory::FlowNodeInput);
#[async_trait]
impl crate::FactoryFlowInputPreparer for FrozenInput {
  async fn prepare(
    &self,
    _: &FactoryRunSnapshot,
    _: &crate::FactoryNodeTarget,
  ) -> Result<octacity_server_factory::FlowNodeInput, crate::ApplicationError> {
    Ok(self.0.clone())
  }
}
struct MissingExecution(
  AtomicUsize,
  octacity_server_domain::BuildId,
  octacity_server_domain::AttemptId,
  octacity_server_domain::JobId,
);
#[async_trait]
impl crate::FactoryNodeExecutor for MissingExecution {
  async fn observe(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, crate::ApplicationError> {
    match self.0.load(Ordering::SeqCst) {
      0 => Err(crate::ApplicationError::unavailable()),
      1 => Err(crate::factory::execution::factory_node_build::build_error(
        crate::OrdinaryBuildApplicationError::RetainedExecutionUnavailable,
      )),
      3 => Ok(crate::FactoryNodeExecutionStep::StoppedWithoutUsage {
        execution_timed_out: false,
        rejection: None,
        execution: Box::new(
          octacity_server_factory::FlowBuildExecution::new(request.build.unwrap(), self.1, self.2, vec![self.3])
            .unwrap(),
        ),
      }),
      _ => Ok(crate::FactoryNodeExecutionStep::Waiting { execution: None }),
    }
  }
  async fn cancel(
    &self,
    _: crate::FactoryNodeExecutionRequest<'_>,
    _: crate::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, crate::ApplicationError> {
    panic!("no cancellation requested")
  }
}

#[test]
fn cancellation_retains_its_first_missing_execution_reason_until_recovery_and_a_verified_stop() {
  run_to_completion(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        fixture.admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(41),
        octacity_server_store::testing::management_mutation_with_request((), "cancel-missing-execution").audit(),
      )
      .unwrap();
    let executor = Arc::new(CancellationAvailability {
      mode: AtomicUsize::new(0),
      ids: (
        octacity_server_domain::BuildId::generate(),
        octacity_server_domain::AttemptId::generate(),
        octacity_server_domain::JobId::generate(),
      ),
    });
    let make_worker = || {
      FactoryReconciler::with_clock(
        store.clone(),
        key("worker.cancel"),
        1,
        1,
        Arc::new(FixedClock(time(13))),
        Arc::new(crate::FactoryFlowRunner::new(
          store.clone(),
          executor.clone(),
          Arc::new(FrozenInput(fixture.input.clone())),
          Arc::new(FixedClock(time(13))),
        )),
      )
      .unwrap()
    };
    let shutdown = FactoryReconciliationShutdown::new();
    assert_eq!(
      make_worker()
        .run_once(time(10), time(50), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    let before = store.factory_run_snapshot(fixture.admission.run.id()).await.unwrap();
    assert_eq!(before.flow.attempts.len(), 1);
    crate::ManagementCommandUseCase::execute_management_command(
      &crate::FactoryControlHandlers::new(store.clone()),
      &crate::factory::admission::tests::factory_admission_tests::context(),
      &crate::ManagementAuthorizationGrant::new(crate::ManagementVisibility::all()),
      crate::CancelFactoryRunCommand {
        run_id: before.run.id(),
        expected_version: before.run.version(),
        idempotency_key: octacity_server_store::IdempotencyKey::new("first-missing-on-cancel").unwrap(),
        requested_at: time(13),
      },
    )
    .await
    .unwrap();
    let queries = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store.clone())),
    );
    let details = || async {
      queries
        .handle_query(
          &crate::factory::admission::tests::factory_admission_tests::context(),
          crate::GetFactoryRunQuery {
            run_id: before.run.id(),
          },
        )
        .await
        .unwrap()
    };
    let original_budget = details().await.diagnostics.budget;
    let blocked = make_worker().run_once(time(13), time(50), &shutdown).await.unwrap();
    assert_eq!(
      blocked.failed, 0,
      "an implementation first missing during cancel must become a durable wait"
    );
    assert_eq!(blocked.waiting, 1);
    let retained = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert_eq!(
      retained.flow, before.flow,
      "no stop receipt, new attempt or replacement may be invented"
    );
    let blocked_details = details().await;
    assert_eq!(blocked_details.state, octacity_server_factory::FactoryRunState::Waiting);
    assert_eq!(
      blocked_details.diagnostics.execution_unavailable.as_ref().unwrap().id,
      before.flow.attempts[0].id()
    );
    assert_eq!(blocked_details.diagnostics.budget, original_budget);
    assert_eq!(
      make_worker()
        .run_once(time(13), time(50), &shutdown)
        .await
        .unwrap()
        .waiting,
      1
    );
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap(),
      retained,
      "a restarted worker must preserve the reason without appending a duplicate wait"
    );

    executor.mode.store(1, Ordering::SeqCst);
    assert_eq!(
      make_worker()
        .run_once(time(13), time(50), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    let recovered = details().await;
    assert!(recovered.diagnostics.execution_unavailable.is_none());
    assert_eq!(recovered.diagnostics.budget, original_budget);
    let waiting = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert!(waiting.flow.data.stops.is_empty());
    assert_eq!(waiting.flow.data.build_executions.len(), 1);
    assert_eq!(waiting.flow.data.build_executions[0].build_id(), executor.ids.0);

    executor.mode.store(0, Ordering::SeqCst);
    assert_eq!(
      make_worker()
        .run_once(time(13), time(50), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    assert!(details().await.diagnostics.execution_unavailable.is_some());
    executor.mode.store(2, Ordering::SeqCst);
    assert_eq!(
      make_worker()
        .run_once(time(13), time(50), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    let stopped = details().await;
    assert!(stopped.diagnostics.execution_unavailable.is_none());
    assert_eq!(stopped.diagnostics.budget.usage.tokens, 7);
    assert_eq!(
      make_worker()
        .run_once(time(13), time(50), &shutdown)
        .await
        .unwrap()
        .failed,
      0
    );
    let cancelled = details().await;
    assert_eq!(cancelled.state, octacity_server_factory::FactoryRunState::Cancelled);
    assert_eq!(cancelled.diagnostics.budget.usage.tokens, 7);
    let terminal = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert_eq!(terminal.flow.data.stops.len(), 1);
    assert!(terminal.flow.completions.is_empty());
  });
}

struct CancellationAvailability {
  mode: AtomicUsize,
  ids: (
    octacity_server_domain::BuildId,
    octacity_server_domain::AttemptId,
    octacity_server_domain::JobId,
  ),
}
#[async_trait]
impl crate::FactoryNodeExecutor for CancellationAvailability {
  async fn observe(
    &self,
    _: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, crate::ApplicationError> {
    panic!("accepted cancellation must not dispatch or observe semantic results")
  }
  async fn cancel(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    requested_at: crate::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, crate::ApplicationError> {
    assert_eq!(requested_at, time(13));
    if self.mode.load(Ordering::SeqCst) == 0 {
      return Err(crate::factory::execution::factory_node_build::build_error(
        crate::OrdinaryBuildApplicationError::RetainedExecutionUnavailable,
      ));
    }
    let execution = Some(Box::new(
      octacity_server_factory::FlowBuildExecution::new(
        request.build.unwrap(),
        self.ids.0,
        self.ids.1,
        vec![self.ids.2],
      )
      .unwrap(),
    ));
    Ok(if self.mode.load(Ordering::SeqCst) == 1 {
      crate::FactoryNodeCancellationStep::Waiting { execution }
    } else {
      crate::FactoryNodeCancellationStep::Stopped {
        execution,
        usage: octacity_server_factory::BudgetUsage {
          tokens: 7,
          ..Default::default()
        },
      }
    })
  }
}
