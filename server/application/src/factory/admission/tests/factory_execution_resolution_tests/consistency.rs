//! Deterministic installation update at the snapshot/commit boundary; no timing sleeps.
use super::*;

struct UpdatingInventory {
  first: Mutex<Option<FactoryConfigurationChoices>>,
  current: FactoryConfigurationChoices,
}
#[async_trait]
impl octacity_server_store::FactoryCapabilitySource for UpdatingInventory {
  async fn availability(
    &self,
    _: ProjectId,
  ) -> Result<octacity_server_store::FactoryConfigurationAvailability, octacity_server_store::StoreError> {
    // Returning A's owned view makes B visible before admission can commit A.
    let snapshot = self
      .first
      .lock()
      .unwrap()
      .take()
      .unwrap_or_else(|| self.current.clone());
    Ok(octacity_server_store::FactoryConfigurationAvailability::Available(
      snapshot,
    ))
  }
}

#[test]
fn an_installation_update_during_admission_never_mixes_deferred_bindings_or_changes_replay() {
  run_ready(async {
    let (old, first) = fixture();
    let project = old.reference().project_id();
    let root = old.flow().closure.definition(old.flow().closure.root()).unwrap();
    let mut later = serde_json::to_value(&root.nodes()[0]).unwrap();
    later["key"] = serde_json::json!("later");
    later["input_binding"] = serde_json::json!({"sources":{"previous":{"source":"predecessor","view":"payload","path":""}},
      "mapping":{"value":{"mapping":"pointer","path":"/previous"}}});
    let definition = FlowDefinition::new(FlowDefinitionInput {
      id: root.reference().id(),
      version: root.reference().version(),
      input_schema: root.input_schema().cloned(),
      entry: root.entry().clone(),
      nodes: vec![root.nodes()[0].clone(), serde_json::from_value(later).unwrap()],
      transitions: vec![
        FlowTransition::new(
          root.entry().clone(),
          key("observed"),
          FlowTransitionTarget::Node(key("later")),
        ),
        FlowTransition::new(key("later"), key("observed"), root.transitions()[0].target().clone()),
      ],
      terminals: root.terminals().to_vec(),
      context_projections: vec![],
      data_projections: vec![],
      execution: root.execution().clone(),
    })
    .unwrap();
    let configuration = configuration_with_flow(
      project,
      FactoryConfigurationId::generate(),
      Some(
        FactoryFlowConfiguration::new(
          PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
          old.flow().limits.clone(),
          old.flow().data_schemas.clone(),
          Default::default(),
        )
        .unwrap(),
      ),
    );
    let mut second = first.clone();
    second.build_configuration = BuildConfigurationRef::new(
      BuildConfigurationId::generate(),
      BuildConfigurationVersion::INITIAL,
      project,
      digest(96),
    );
    second.command.as_mut().unwrap().task_digest = digest(97);
    let inventory = Arc::new(UpdatingInventory {
      first: Mutex::new(Some(catalog(std::slice::from_ref(&first)))),
      current: catalog(std::slice::from_ref(&second)),
    });
    let store = Arc::new(InMemoryFactoryConfigurationStore::new().with_factory_capabilities(inventory));
    let repository = repository(
      project,
      RepositoryId::generate(),
      Some(SourceReference::new("refs/heads/main").unwrap()),
    );
    store.seed_project(project).unwrap();
    let first_environment = octacity_server_factory::FlowEnvironmentPin {
      project_policy_version: octacity_server_domain::ProjectPolicyVersion::new(3).unwrap(),
      contracts_digest: digest(85),
    };
    let second_environment = octacity_server_factory::FlowEnvironmentPin {
      project_policy_version: octacity_server_domain::ProjectPolicyVersion::new(4).unwrap(),
      contracts_digest: digest(86),
    };
    store
      .seed_factory_build_environment(&first.build_configuration, first_environment.clone())
      .unwrap();
    store
      .seed_factory_build_environment(&second.build_configuration, second_environment.clone())
      .unwrap();
    store.seed_repository_version(repository.clone()).unwrap();
    seed_permitted_configuration(
      &store,
      PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      },
    )
    .unwrap();
    let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
      .with_execution_catalog(store.clone());
    let mut request = command(project, configuration.reference().id(), repository.id);
    let a = admit(&handlers, request.clone()).await.unwrap();
    let snapshot = store.factory_run_snapshot(a.factory_run_id).await.unwrap();
    assert_eq!(snapshot.admitted_flow.execution_bindings().len(), 2);
    for pin in snapshot.admitted_flow.execution_bindings() {
      assert_eq!(pin.binding.build_configuration, first.build_configuration);
      assert_eq!(pin.binding.task_digest, first.command.as_ref().unwrap().task_digest);
      assert_eq!(pin.environment.as_ref(), Some(&first_environment));
    }
    assert_eq!(store.factory_build_environment_read_count().unwrap(), 1);
    assert_eq!(
      admit(&handlers, request.clone()).await.unwrap().factory_run_id,
      a.factory_run_id
    );
    assert_eq!(store.factory_run_snapshot(a.factory_run_id).await.unwrap(), snapshot);
    assert_eq!(
      store.factory_build_environment_read_count().unwrap(),
      1,
      "replay reuses the saved pins"
    );
    request.external_identity = ExternalWorkIdentity::new("new-deliberate-request").unwrap();
    request.idempotency_key = IdempotencyKey::new("new-deliberate-request").unwrap();
    let b = admit(&handlers, request).await.unwrap();
    let snapshot = store.factory_run_snapshot(b.factory_run_id).await.unwrap();
    for pin in snapshot.admitted_flow.execution_bindings() {
      assert_eq!(pin.binding.build_configuration, second.build_configuration);
      assert_eq!(pin.binding.task_digest, second.command.as_ref().unwrap().task_digest);
      assert_eq!(pin.environment.as_ref(), Some(&second_environment));
    }
    assert_eq!(store.factory_build_environment_read_count().unwrap(), 2);
  });
}
