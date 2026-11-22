//! Cancellation must drain existing Builds while retaining an unrelated input blocker.
use super::*;
use octacity_server_store::testing;

fn parallel_admission() -> (octacity_server_store::PublishedFactoryAdmission, ContextManifest) {
  let fixture = testing::factory_node_journal_contract_fixture();
  let original = &fixture.admission.flow;
  let root = original.closure().definition(original.closure().root()).unwrap();
  let binding = |value| {
    serde_json::from_value(serde_json::json!({
      "sources":{}, "mapping":{"value":{"mapping":"constant","value":value}}
    }))
    .unwrap()
  };
  let active = root.nodes()[0]
    .clone()
    .with_input_binding(binding(serde_json::json!({"count":1})))
    .unwrap();
  let mut wire = serde_json::to_value(&active).unwrap();
  wire["key"] = serde_json::json!("rejected-input");
  wire["input_binding"] = serde_json::to_value(binding(serde_json::json!({"count":"invalid"}))).unwrap();
  let rejected: FlowNodeDefinition = serde_json::from_value(wire).unwrap();
  let outcome = active.outcomes()[0].clone();
  let split = FlowNodeDefinition::new(FlowNodeDefinitionInput {
    key: key("split"),
    kind: FlowNodeKind::FanOut,
    input_schema: active.input_schema().cloned(),
    outcomes: vec![outcome.clone()],
    budget: active.budget(),
    permissions: FactoryPermissionSet::deny_all(),
    required: true,
    subflow: None,
  })
  .unwrap()
  .with_input_binding(binding(serde_json::json!({"count":1})))
  .unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: split.key().clone(),
    nodes: vec![split.clone(), active.clone(), rejected.clone()],
    transitions: vec![
      FlowTransition::new(
        split.key().clone(),
        outcome.key().clone(),
        FlowTransitionTarget::Node(active.key().clone()),
      ),
      FlowTransition::new(
        split.key().clone(),
        outcome.key().clone(),
        FlowTransitionTarget::Node(rejected.key().clone()),
      ),
      FlowTransition::new(
        active.key().clone(),
        outcome.key().clone(),
        FlowTransitionTarget::Terminal(key("done")),
      ),
      FlowTransition::new(
        rejected.key().clone(),
        outcome.key().clone(),
        FlowTransitionTarget::Terminal(key("done")),
      ),
    ],
    terminals: root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(root.execution().budget(), root.execution().permissions().clone(), 2).unwrap(),
  })
  .unwrap();
  let run = FlowRun::root(&fixture.admission.run, definition.reference()).unwrap();
  let cycle = WorkflowCycle::initial(&run).unwrap();
  let flow = AdmittedFlow::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    original.limits().clone(),
    run,
    cycle,
    original.wip_limits(),
  )
  .unwrap()
  .with_data_schemas(original.data_schemas().to_vec())
  .unwrap();
  (
    octacity_server_store::PublishedFactoryAdmission {
      flow,
      ..fixture.admission
    },
    fixture.input.context().unwrap().clone(),
  )
}

struct Inputs(ContextManifest);
#[async_trait]
impl crate::FactoryFlowInputPreparer for Inputs {
  async fn prepare(
    &self,
    snapshot: &FactoryRunSnapshot,
    target: &crate::FactoryNodeTarget,
  ) -> Result<FlowNodeInput, crate::ApplicationError> {
    crate::prepare_factory_flow_input(snapshot, target)?
      .with_context(self.0.clone(), vec![])
      .map_err(|_| crate::ApplicationError::invalid())
  }
}
struct ActiveBuild {
  stopped: AtomicBool,
  unavailable: AtomicBool,
  ids: (
    octacity_server_domain::BuildId,
    octacity_server_domain::AttemptId,
    octacity_server_domain::JobId,
  ),
}
impl ActiveBuild {
  fn execution(&self, request: &crate::FactoryNodeExecutionRequest<'_>) -> Box<FlowBuildExecution> {
    Box::new(FlowBuildExecution::new(request.build.unwrap(), self.ids.0, self.ids.1, vec![self.ids.2]).unwrap())
  }
}
#[async_trait]
impl crate::FactoryNodeExecutor for ActiveBuild {
  async fn observe(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, crate::ApplicationError> {
    Ok(crate::FactoryNodeExecutionStep::Waiting {
      execution: Some(self.execution(&request)),
    })
  }
  async fn cancel(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    _: crate::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, crate::ApplicationError> {
    if self.unavailable.load(Ordering::SeqCst) {
      return Err(crate::ApplicationError::RetainedExecutionUnavailable);
    }
    let execution = Some(self.execution(&request));
    Ok(if self.stopped.load(Ordering::SeqCst) {
      crate::FactoryNodeCancellationStep::Stopped {
        execution,
        usage: BudgetUsage {
          tokens: 7,
          ..Default::default()
        },
      }
    } else {
      crate::FactoryNodeCancellationStep::Waiting { execution }
    })
  }
}

#[test]
fn blocked_run_cancellation_drains_an_active_build_before_clearing_the_reason() {
  cancellation_journey(false);
}
#[test]
fn blocked_run_cancellation_recovers_an_unavailable_executor_without_losing_either_reason() {
  cancellation_journey(true);
}
fn cancellation_journey(unavailable: bool) {
  run_to_completion(async {
    let (admission, context) = parallel_admission();
    let run = admission.run.id();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(42),
        testing::management_mutation_with_request((), "blocked-active-build").audit(),
      )
      .unwrap();
    let executor = Arc::new(ActiveBuild {
      stopped: AtomicBool::new(false),
      unavailable: AtomicBool::new(false),
      ids: (
        octacity_server_domain::BuildId::generate(),
        octacity_server_domain::AttemptId::generate(),
        octacity_server_domain::JobId::generate(),
      ),
    });
    let worker = |at| {
      crate::FactoryReconciler::with_clock(
        store.clone(),
        key("worker.cancel"),
        1,
        1,
        Arc::new(FixedClock(time(at))),
        Arc::new(crate::FactoryFlowRunner::new(
          store.clone(),
          executor.clone(),
          Arc::new(Inputs(context.clone())),
          Arc::new(FixedClock(time(at))),
        )),
      )
      .unwrap()
    };
    let shutdown = FactoryReconciliationShutdown::new();
    // Complete the split, start the real effectful sibling, and retain its execution.
    for pass in 0..4 {
      assert_eq!(
        worker(11).run_once(time(10), time(50), &shutdown).await.unwrap().failed,
        0,
        "fixture pass {pass}"
      );
    }
    let before = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(before.flow.data.build_executions.len(), 1);
    assert_eq!(before.flow.runtime().active_nodes().count(), 1);
    let mut blocked = testing::factory_flow_contract_transition(&before, before.current_claim.as_ref().unwrap(), 11);
    blocked.next_run = FactoryRun::restore(
      run,
      before.run.configuration().clone(),
      &before.work,
      before.run.subject().clone(),
      FactoryRunState::Stopped,
      blocked.next_run.version(),
    )
    .unwrap();
    let reason = octacity_server_store::FactoryFlowInputRejection {
      flow_run_id: before.flow.runs[0].id(),
      cycle_id: before.flow.cycles[0].id(),
      node: key("rejected-input"),
      schema: admission.flow.closure().definitions()[0]
        .node(&key("rejected-input"))
        .unwrap()
        .input_schema()
        .unwrap()
        .clone(),
    };
    blocked.lifecycle_checkpoint.input_rejection = Some(reason.clone());
    store.commit_factory_run_transition(blocked).await.unwrap();
    let blocked = store.factory_run_snapshot(run).await.unwrap();
    crate::ManagementCommandUseCase::execute_management_command(
      &crate::FactoryControlHandlers::new(store.clone()),
      &crate::factory::admission::tests::factory_admission_tests::context(),
      &crate::ManagementAuthorizationGrant::new(crate::ManagementVisibility::all()),
      crate::CancelFactoryRunCommand {
        run_id: run,
        expected_version: blocked.run.version(),
        idempotency_key: IdempotencyKey::new("cancel-active-blocked").unwrap(),
        requested_at: time(12),
      },
    )
    .await
    .unwrap();
    let queries = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store.clone())),
    );
    if unavailable {
      executor.unavailable.store(true, Ordering::SeqCst);
      assert_eq!(
        worker(13).run_once(time(12), time(50), &shutdown).await.unwrap().failed,
        0
      );
      let details = queries
        .handle_query(
          &crate::factory::admission::tests::factory_admission_tests::context(),
          crate::GetFactoryRunQuery { run_id: run },
        )
        .await
        .unwrap();
      assert_eq!(details.state, FactoryRunState::Stopped);
      assert_eq!(details.diagnostics.input_rejection, Some(reason.clone()));
      let waiting = details.diagnostics.execution_unavailable.unwrap();
      assert_eq!(waiting.id, before.flow.data.build_executions[0].node_attempt_id());
      let retained = store.factory_run_snapshot(run).await.unwrap();
      assert_eq!(retained.flow, before.flow);
      assert_eq!(
        worker(13).run_once(time(12), time(50), &shutdown).await.unwrap().failed,
        0
      );
      assert_eq!(
        store.factory_run_snapshot(run).await.unwrap(),
        retained,
        "repeated missing-executor observations must not append duplicates"
      );
      executor.unavailable.store(false, Ordering::SeqCst);
    }
    assert_eq!(
      worker(13).run_once(time(12), time(50), &shutdown).await.unwrap().failed,
      0
    );
    let recovered = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery { run_id: run },
      )
      .await
      .unwrap();
    assert_eq!(recovered.state, FactoryRunState::Stopped);
    assert_eq!(recovered.diagnostics.input_rejection, Some(reason.clone()));
    assert!(recovered.diagnostics.execution_unavailable.is_none());
    executor.stopped.store(true, Ordering::SeqCst);
    assert_eq!(
      worker(13).run_once(time(12), time(50), &shutdown).await.unwrap().failed,
      0,
      "the verified stop and its usage must commit while the input reason remains retained"
    );
    let stopping = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(stopping.flow.data.stops.len(), 1);
    assert_eq!(
      stopping
        .budgets
        .iter()
        .find(|row| row.id == stopping.current.budget_id)
        .unwrap()
        .usage
        .tokens,
      7
    );
    assert_eq!(
      stopping
        .lifecycle_checkpoints
        .iter()
        .find(|row| row.id == stopping.current.lifecycle_checkpoint_id)
        .unwrap()
        .input_rejection,
      Some(reason)
    );
    assert_eq!(
      worker(13).run_once(time(12), time(50), &shutdown).await.unwrap().failed,
      0
    );
    let cancelled = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(cancelled.run.state(), FactoryRunState::Cancelled);
    assert!(
      cancelled
        .lifecycle_checkpoints
        .iter()
        .find(|row| row.id == cancelled.current.lifecycle_checkpoint_id)
        .unwrap()
        .input_rejection
        .is_none()
    );
    assert_eq!(cancelled.flow.attempts, before.flow.attempts);
    assert_eq!(cancelled.flow.data.build_executions, before.flow.data.build_executions);
    assert_eq!(cancelled.flow.data.stops.len(), 1);
    let details = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery { run_id: run },
      )
      .await
      .unwrap();
    assert_eq!(details.state, FactoryRunState::Cancelled);
    assert!(details.diagnostics.input_rejection.is_none());
    assert!(details.diagnostics.execution_unavailable.is_none());
  });
}
