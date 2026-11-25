//! Recovery must stop an old unsatisfiable operation before any executor side effect.
use super::*;

#[test]
fn reconciler_blocks_a_retained_access_conflict_and_projects_the_exact_policy_to_run_details() {
  run_to_completion(async {
    let fixture = octacity_server_store::testing::factory_access_conflict_journal_fixture();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        fixture.admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(91),
        octacity_server_store::testing::management_mutation_with_request((), "old-access").audit(),
      )
      .unwrap();
    let executor = Arc::new(RejectDispatch(AtomicUsize::new(0)));
    let worker = FactoryReconciler::with_clock(
      store.clone(),
      key("worker.access"),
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
    .unwrap();
    let shutdown = FactoryReconciliationShutdown::new();
    worker.run_once(time(10), time(20), &shutdown).await.unwrap();
    let before = store.factory_run_snapshot(fixture.admission.run.id()).await.unwrap();
    let result = worker.run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      result.failed, 0,
      "a known access conflict must be retained instead of retried as a worker error"
    );
    let stopped = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert_eq!(stopped.run.state(), octacity_server_factory::FactoryRunState::Stopped);
    assert_eq!(stopped.flow.attempts, before.flow.attempts);
    assert_eq!(stopped.flow.data.build_intents, before.flow.data.build_intents);
    assert!(stopped.flow.data.build_executions.is_empty());
    assert_eq!(executor.0.load(Ordering::SeqCst), 0);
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
    let wire = serde_json::json!(details.diagnostics);
    assert_eq!(wire["execution_failure"]["access_conflict"]["category"], "plugins");
    assert_eq!(
      wire["execution_failure"]["access_conflict"]["profile"],
      serde_json::json!(before.admitted_flow.access_profile().unwrap().reference())
    );
    worker.run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap(),
      stopped,
      "repeated observation must preserve the same stop receipt and frozen operation"
    );
  });
}

struct RejectDispatch(AtomicUsize);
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
#[async_trait]
impl crate::FactoryNodeExecutor for RejectDispatch {
  async fn cancel(
    &self,
    _: crate::FactoryNodeExecutionRequest<'_>,
    _: crate::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, crate::ApplicationError> {
    Err(crate::ApplicationError::invalid())
  }
  async fn observe(
    &self,
    _: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, crate::ApplicationError> {
    self.0.fetch_add(1, Ordering::SeqCst);
    Err(crate::ApplicationError::invalid())
  }
}
