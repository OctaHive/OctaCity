//! A pre-Build failure has no Job, but still needs durable operator diagnostics.
use super::*;
use crate::factory_node_test_support::{Builds, Outputs};
use octacity_server_factory::*;

struct InvalidInputs(Option<(FactoryKey, crate::ApplicationFailure)>);
#[async_trait]
impl crate::FactoryFlowInputPreparer for InvalidInputs {
  async fn prepare(
    &self,
    _: &FactoryRunSnapshot,
    _: &crate::FactoryNodeTarget,
  ) -> Result<FlowNodeInput, crate::ApplicationError> {
    Err(match &self.0 {
      Some((input, failure)) => crate::ApplicationError::ContextInputUnavailable {
        input: input.clone(),
        failure: *failure,
      },
      None => crate::ApplicationError::invalid(),
    })
  }
}

#[test]
fn invalid_flow_preparation_is_retained_as_blocked_in_run_details_without_an_attempt() {
  assert_invalid_flow_preparation(None);
}

#[test]
fn invalid_context_input_retains_its_safe_name_in_run_details_after_recovery() {
  assert_invalid_flow_preparation(Some((key("candidate_manifest"), crate::ApplicationFailure::Invalid)));
}

#[test]
fn missing_retained_delivery_manifest_stops_with_its_safe_context_name() {
  assert_invalid_flow_preparation(Some((
    key("retained_deliverable_manifest"),
    crate::ApplicationFailure::NotFound,
  )));
}

fn assert_invalid_flow_preparation(input: Option<(FactoryKey, crate::ApplicationFailure)>) {
  run_to_completion(async {
    let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
    let run = fixture.admission.run.id();
    let node = fixture.input.node().clone();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        fixture.admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(48),
        octacity_server_store::testing::management_mutation_with_request((), "invalid-flow-input").audit(),
      )
      .unwrap();
    let worker = |now| {
      FactoryReconciler::with_clock(
        store.clone(),
        key("worker.invalid-flow"),
        1,
        1,
        Arc::new(FixedClock(time(now))),
        Arc::new(crate::FactoryFlowRunner::new(
          store.clone(),
          Arc::new(crate::FactoryNodeBuildAdapter::new(
            Arc::new(Builds::new()),
            Arc::new(Outputs(None)),
          )),
          Arc::new(InvalidInputs(input.clone())),
          Arc::new(FixedClock(time(now))),
        )),
      )
      .unwrap()
    };
    let shutdown = FactoryReconciliationShutdown::new();
    let batch = worker(11).run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      batch.failed, 0,
      "permanent Invalid must not be retried until claim expiry"
    );
    let blocked = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(blocked.run.state(), FactoryRunState::Stopped);
    assert!(blocked.flow.attempts.is_empty());
    assert!(blocked.flow.data.build_intents.is_empty());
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
    let wire = serde_json::to_value(details.diagnostics).unwrap();
    assert_eq!(wire["flow_failure"]["node"], node.as_str());
    assert_eq!(wire["flow_failure"]["phase"], "input_preparation");
    if let Some((input, _)) = &input {
      assert_eq!(
        wire["flow_failure"]["reason"],
        serde_json::json!({
          "kind":"context_input_invalid", "input":input
        })
      );
    }
    assert_eq!(
      worker(22).run_once(time(21), time(31), &shutdown).await.unwrap().failed,
      0
    );
    let restored = store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(restored.run, blocked.run);
    assert_eq!(restored.flow, blocked.flow);
    assert_eq!(restored.lifecycle_checkpoints, blocked.lifecycle_checkpoints);
    assert_eq!(restored.budgets, blocked.budgets);
  });
}

#[test]
fn rejected_build_preparation_is_retained_as_blocked_in_run_details_without_a_build() {
  assert_preparation_recovery(false);
}

#[test]
fn build_limit_conflict_survives_reconciliation_and_recovery_in_run_details() {
  assert_preparation_recovery(true);
}

fn assert_preparation_recovery(limited: bool) {
  run_to_completion(async {
    let fixture = if limited {
      octacity_server_store::testing::factory_output_capacity_journal_fixture()
    } else {
      octacity_server_store::testing::factory_node_journal_contract_fixture()
    };
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store
      .seed_factory_admission(
        fixture.admission.clone(),
        octacity_server_store::FactoryWorkSourceScope {
          source: key("manual"),
          security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
        },
        digest(41),
        octacity_server_store::testing::management_mutation_with_request((), "rejected-build").audit(),
      )
      .unwrap();
    let builds = Arc::new(Builds::new());
    let configuration = fixture.admission.flow.closure().definitions()[0].nodes()[0]
      .build()
      .unwrap()
      .build_configuration
      .clone();
    *builds.admission_error.lock().unwrap() = Some(if limited {
      crate::OrdinaryBuildApplicationError::BuildLimitConflict(Box::new(FactoryBuildLimitConflict {
        configuration: configuration.clone(),
        name: FactoryText::new("Delivery Coder").unwrap(),
        resource: FactoryBuildOutputLimit::ArtifactCount,
        required: 5,
        available: 4,
      }))
    } else {
      crate::OrdinaryBuildApplicationError::Invalid
    });
    let worker = || {
      FactoryReconciler::with_clock(
        store.clone(),
        key("worker.preparation"),
        1,
        1,
        Arc::new(FixedClock(time(11))),
        Arc::new(crate::FactoryFlowRunner::new(
          store.clone(),
          Arc::new(crate::FactoryNodeBuildAdapter::new(
            builds.clone(),
            Arc::new(Outputs(None)),
          )),
          Arc::new(FrozenInput(fixture.input.clone())),
          Arc::new(FixedClock(time(11))),
        )),
      )
      .unwrap()
    };
    let shutdown = FactoryReconciliationShutdown::new();
    worker().run_once(time(10), time(20), &shutdown).await.unwrap();
    let before = store.factory_run_snapshot(fixture.admission.run.id()).await.unwrap();
    let blocked = worker().run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      blocked.failed, 0,
      "a definitive pre-Build refusal must not disappear into the retry loop"
    );
    let retained = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert_eq!(retained.run.state(), FactoryRunState::Stopped);
    assert_eq!(retained.flow.attempts, before.flow.attempts);
    assert!(retained.flow.data.build_executions.is_empty());
    assert!(builds.requests.lock().unwrap().is_empty());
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
    let wire = serde_json::to_value(&details.diagnostics).unwrap();
    assert_eq!(
      wire["execution_failure"]["preparation_failure"],
      if limited {
        "build_configuration_invalid"
      } else {
        "build_request_invalid"
      }
    );
    if limited {
      let limit = wire["failure_context"]["limits"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["resource"] == "artifact_count")
        .expect("the conflict must reach Run details");
      assert_eq!(limit["requested"], 5);
      assert_eq!(limit["effective"], 4);
      assert_eq!(
        limit["sources"],
        serde_json::json!([{
          "kind":"build_configuration", "name":"Delivery Coder", "reference":configuration,
        }])
      );
      let stop = &retained.flow.data.stops[0];
      assert_eq!(
        FlowNodeStop::restore(
          &serde_json::to_vec(stop).unwrap(),
          &retained.flow.attempts[0],
          None,
          stop.digest().unwrap(),
        )
        .unwrap(),
        *stop
      );
    }
    assert_eq!(wire["execution_failure"]["build_id"], serde_json::Value::Null);
    assert_eq!(wire["execution_failure"]["node"], fixture.input.node().as_str());
    worker().run_once(time(10), time(20), &shutdown).await.unwrap();
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap(),
      retained,
      "restart must retain the original reason and charge no duplicate usage"
    );
  });
}
#[test]
fn expired_pre_build_run_restores_its_timeout_reason_in_run_details_without_dispatch() {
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
        digest(42),
        octacity_server_store::testing::management_mutation_with_request((), "expired-pre-build").audit(),
      )
      .unwrap();
    let builds = Arc::new(Builds::new());
    let worker = |now| {
      FactoryReconciler::with_clock(
        store.clone(),
        key("worker.timeout"),
        1,
        1,
        Arc::new(FixedClock(time(now))),
        Arc::new(crate::FactoryFlowRunner::new(
          store.clone(),
          Arc::new(crate::FactoryNodeBuildAdapter::new(
            builds.clone(),
            Arc::new(Outputs(None)),
          )),
          Arc::new(FrozenInput(fixture.input.clone())),
          Arc::new(FixedClock(time(now))),
        )),
      )
      .unwrap()
    };
    let shutdown = FactoryReconciliationShutdown::new();
    worker(11).run_once(time(10), time(20), &shutdown).await.unwrap();
    let before = store.factory_run_snapshot(fixture.admission.run.id()).await.unwrap();
    let expired = before.flow.attempts[0].deadline().unix_millis() + 1;
    let outcome = worker(expired)
      .run_once(time(expired), time(expired + 100), &shutdown)
      .await
      .unwrap();
    assert_eq!(outcome.failed, 0);
    let stopped = store.factory_run_snapshot(before.run.id()).await.unwrap();
    assert_eq!(stopped.run.state(), FactoryRunState::Stopped);
    assert_eq!(stopped.flow.attempts, before.flow.attempts);
    assert!(stopped.flow.data.build_executions.is_empty());
    assert!(builds.requests.lock().unwrap().is_empty());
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
    let wire = serde_json::to_value(&details.diagnostics).unwrap();
    assert_eq!(
      wire["execution_failure"]["preparation_failure"],
      "dispatch_deadline_exceeded"
    );
    assert_eq!(
      wire["execution_failure"]["node_attempt_id"],
      serde_json::json!(before.flow.attempts[0].id())
    );
    assert_eq!(wire["execution_failure"]["build_id"], serde_json::Value::Null);
    assert_eq!(wire["budget"]["usage"]["attempts"], 1);
    assert_eq!(wire["budget"]["usage"]["elapsed_millis"], 0);
    // A new owner observes the same saved reason without retrying or renewing the deadline.
    worker(expired + 1)
      .run_once(time(expired + 1), time(expired + 101), &shutdown)
      .await
      .unwrap();
    let repeated = queries
      .handle_query(
        &crate::factory::admission::tests::factory_admission_tests::context(),
        crate::GetFactoryRunQuery {
          run_id: before.run.id(),
        },
      )
      .await
      .unwrap();
    assert_eq!(
      repeated.diagnostics.execution_failure,
      details.diagnostics.execution_failure
    );
    assert_eq!(repeated.diagnostics.budget, details.diagnostics.budget);
    assert_eq!(
      store.factory_run_snapshot(before.run.id()).await.unwrap().flow,
      stopped.flow
    );
  });
}

struct FrozenInput(FlowNodeInput);
#[async_trait]
impl crate::FactoryFlowInputPreparer for FrozenInput {
  async fn prepare(
    &self,
    _: &FactoryRunSnapshot,
    _: &crate::FactoryNodeTarget,
  ) -> Result<FlowNodeInput, crate::ApplicationError> {
    Ok(self.0.clone())
  }
}

#[test]
fn unexpected_flow_error_logs_its_safe_application_cause_instead_of_only_flow() {
  use std::sync::Mutex;
  use tracing::{Event, Subscriber, span};
  struct Capture(Arc<Mutex<Vec<String>>>);
  struct Cause<'a>(&'a Mutex<Vec<String>>);
  impl tracing::field::Visit for Cause<'_> {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
      if field.name() == "error.cause" {
        self.0.lock().unwrap().push(format!("{value:?}"));
      }
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
      if field.name() == "error.cause" {
        self.0.lock().unwrap().push(value.into());
      }
    }
  }
  impl Subscriber for Capture {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
      true
    }
    fn new_span(&self, _: &span::Attributes<'_>) -> span::Id {
      span::Id::from_u64(1)
    }
    fn record(&self, _: &span::Id, _: &span::Record<'_>) {}
    fn record_follows_from(&self, _: &span::Id, _: &span::Id) {}
    fn event(&self, event: &Event<'_>) {
      event.record(&mut Cause(&self.0));
    }
    fn enter(&self, _: &span::Id) {}
    fn exit(&self, _: &span::Id) {}
  }
  struct InvalidFlow;
  #[async_trait]
  impl crate::FactoryFlowCoordinator for InvalidFlow {
    async fn reconcile_flow(
      &self,
      _: FactoryRunId,
      _: FactoryDigest,
      _: crate::Timestamp,
    ) -> Result<crate::FactoryFlowStep, crate::ApplicationError> {
      Err(crate::ApplicationError::invalid())
    }
  }
  let causes = Arc::new(Mutex::new(vec![]));
  tracing::subscriber::with_default(Capture(causes.clone()), || {
    run_to_completion(async {
      let worker = FactoryReconciler::with_clock(
        seeded_store(1),
        key("worker.log"),
        1,
        1,
        Arc::new(FixedClock(time(11))),
        Arc::new(InvalidFlow),
      )
      .unwrap();
      assert_eq!(
        worker
          .run_once(time(10), time(20), &FactoryReconciliationShutdown::new())
          .await
          .unwrap()
          .failed,
        1
      );
    })
  });
  assert_eq!(*causes.lock().unwrap(), vec!["Invalid"]);
}
