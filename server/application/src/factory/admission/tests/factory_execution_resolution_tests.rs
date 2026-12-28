//! Admission is the owner of installed dependency resolution, not node dispatch.
use super::*;
use octacity_server_factory::*;

pub(crate) fn fixture() -> (FactoryConfiguration, FactoryBuildPipelineContract) {
  fixture_with_evidence(false, None)
}
pub(crate) fn fixture_with_evidence(
  inventory: bool,
  project: Option<ProjectId>,
) -> (FactoryConfiguration, FactoryBuildPipelineContract) {
  fixture_with_kind(inventory, project, FlowNodeKind::Reasoning, true)
}
fn fixture_with_kind(
  inventory: bool,
  project: Option<ProjectId>,
  kind: FlowNodeKind,
  logical: bool,
) -> (FactoryConfiguration, FactoryBuildPipelineContract) {
  fixture_with_node(inventory, project, logical, |node| {
    node["kind"] = serde_json::to_value(kind).unwrap();
  })
}

fn fixture_with_node(
  inventory: bool,
  project: Option<ProjectId>,
  logical: bool,
  configure: impl FnOnce(&mut serde_json::Value),
) -> (FactoryConfiguration, FactoryBuildPipelineContract) {
  let original = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let flow = &original.admission.flow;
  let root = flow.closure().definition(flow.closure().root()).unwrap();
  let mut node = serde_json::to_value(&root.nodes()[0]).unwrap();
  configure(&mut node);
  let node: FlowNodeDefinition = serde_json::from_value(node).unwrap();
  let project = project.unwrap_or(original.admission.work.subject().project_id());
  let mut binding = node.build().unwrap().clone();
  binding.build_configuration = BuildConfigurationRef::new(
    binding.build_configuration.id(),
    binding.build_configuration.version(),
    project,
    binding.build_configuration.definition_digest(),
  );
  if inventory {
    binding.evidence.push(EvidenceRequirement::new(
      key("inventory"),
      EvidenceOutputKind::Artifact,
      binding.model_or_tool.clone(),
      binding.tool.clone(),
      binding.plugin.clone(),
    ));
  }
  let output = node.outcome(&binding.result_outcome).unwrap().schema();
  let contract = FactoryExecutionContract::new(
    key("installed.audit"),
    std::num::NonZeroU16::new(1).unwrap(),
    FactoryExecutionContractDefinition {
      input: flow.data_schema(node.input_schema().unwrap()).unwrap().clone(),
      outputs: vec![EvidenceRequirement::new(
        binding.result_output.clone(),
        binding.result_output_kind,
        output.clone(),
        binding.result_tool().clone(),
        binding.plugin.clone(),
      )]
      .into_iter()
      .chain(binding.evidence.iter().cloned())
      .collect(),
      capabilities: vec![],
      permissions: node.permissions().clone(),
    },
  )
  .unwrap();
  let mut encoded = serde_json::to_value(&binding).unwrap();
  encoded["result_tool"] = if inventory {
    serde_json::Value::Null
  } else {
    serde_json::to_value(binding.result_tool()).unwrap()
  };
  encoded["execution_contract"] = serde_json::to_value(logical.then(|| contract.reference())).unwrap();
  let selected: FlowBuildBinding = serde_json::from_value(encoded).unwrap();
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: vec![node.clone().with_build(selected).unwrap()],
    transitions: root.transitions().to_vec(),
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
        flow.limits().clone(),
        flow.data_schemas().to_vec(),
        Default::default(),
      )
      .unwrap(),
    ),
  );
  let installed = FactoryBuildPipelineContract {
    execution_contract: logical.then_some(contract),
    build_configuration: binding.build_configuration.clone(),
    tool: binding.tool.clone(),
    plugin: binding.plugin.clone(),
    model_or_tool: binding.model_or_tool.clone(),
    pipeline_node: octacity_server_domain::PipelineNodeId::new("audit").unwrap(),
    compilation: None,
    protected_tests: None,
    command: Some(FactoryBuildCommandContract {
      tasks: vec!["test".into()],
      requires_project_environment: false,
      project_verification: None,
      task_digest: binding.task_digest,
      outputs: vec![EvidenceRequirement::new(
        binding.result_output.clone(),
        binding.result_output_kind,
        output.clone(),
        binding.result_tool().clone(),
        binding.plugin.clone(),
      )]
      .into_iter()
      .chain(binding.evidence.iter().cloned())
      .collect(),
      observation_schema: None,
      permissions: node.permissions().clone(),
      local_elapsed_limit_millis: None,
    }),
  };
  (configuration, installed)
}
fn catalog(implementations: &[FactoryBuildPipelineContract]) -> FactoryConfigurationChoices {
  let choices = FactoryConfigurationChoices::try_new(FactoryConfigurationChoiceEntries {
    references: implementations
      .iter()
      .enumerate()
      .flat_map(|(index, implementation)| {
        [
          &implementation.tool,
          &implementation.plugin,
          &implementation.model_or_tool,
        ]
        .into_iter()
        .enumerate()
        .map(move |(part, reference)| FactoryReferenceChoice {
          kind: FactoryChoiceKind::NodeCapability,
          alias: key(&format!("installed-{index}-{part}")),
          reference: reference.clone(),
        })
      })
      .collect(),
    build_configurations: implementations
      .iter()
      .enumerate()
      .map(|(index, implementation)| {
        (
          key(&format!("installed-{index}")),
          implementation.build_configuration.clone(),
        )
      })
      .collect(),
  })
  .unwrap();
  implementations.iter().fold(choices, |choices, implementation| {
    choices.with_build_pipeline_contract(implementation.clone()).unwrap()
  })
}
pub(crate) fn install(
  store: &InMemoryFactoryConfigurationStore,
  project: ProjectId,
  implementation: FactoryBuildPipelineContract,
) {
  store.enable_project(project, catalog(&[implementation])).unwrap();
}

#[test]
fn readiness_qualifies_offline_static_command_tasks_from_the_project_policy() {
  let (configuration, native) = fixture_with_kind(false, None, FlowNodeKind::BuildCommand, false);
  run_ready(assert_offline_verifier_readiness(configuration, native, true));
}

#[test]
fn readiness_observes_a_conditional_v16_verifier_without_its_pinned_policy() {
  let (configuration, native) = fixture_with_node(false, None, false, |node| {
    node["kind"] = serde_json::json!("build_command");
    node["required"] = serde_json::json!(false);
    node["requires_project_environment"] = serde_json::json!(true);
  });
  run_ready(assert_offline_verifier_readiness(configuration, native, false));
}

#[test]
fn readiness_qualifies_a_conditional_v16_verifier_from_its_installed_command() {
  for logical in [false, true] {
    let (configuration, mut native) = fixture_with_node(false, None, logical, |node| {
      node["kind"] = serde_json::json!("build_command");
      node["required"] = serde_json::json!(false);
    });
    native.command.as_mut().unwrap().requires_project_environment = true;
    for policy_available in [false, true] {
      run_ready(assert_offline_verifier_readiness(
        configuration.clone(),
        native.clone(),
        policy_available,
      ));
    }
  }
}

async fn assert_offline_verifier_readiness(
  configuration: FactoryConfiguration,
  native: FactoryBuildPipelineContract,
  policy_available: bool,
) {
  use crate::{
    AuthorizedQueryHandler, FactoryExecutionClock, FactoryReadinessHandlers, FactoryReadinessPlacement,
    FactoryReadinessSelection, FactoryReadinessState, GetFactoryReadinessQuery, TrustedNetworkManagementPolicy,
    factory::execution::factory_test_support::ReadinessExecutionFixture,
  };
  use octacity_server_store::testing::InMemoryConfigurationStore;

  struct Clock;
  impl FactoryExecutionClock for Clock {
    fn now(&self) -> Result<Timestamp, crate::ApplicationError> {
      Ok(time(1000))
    }
  }
  let flow = configuration.flow();
  let binding = flow.closure.definition(flow.closure.root()).unwrap().nodes()[0]
    .build()
    .unwrap();
  let project = configuration.reference().project_id();
  let published_repository = repository(project, RepositoryId::generate(), None);
  let repo = crate::RepositoryProjection::from(published_repository.clone());
  let repository = WorkSourceRepositoryRef {
    project_id: project,
    id: repo.id,
    version: repo.version,
    definition_digest: repo.definition_digest().unwrap(),
  };
  let image = format!("fixture/image@sha256:{}", "a".repeat(64));
  let fixture = Arc::new(
    ReadinessExecutionFixture::new(project, serde_json::to_value(binding).unwrap(), repository.clone())
      .with_offline_verification(native.pipeline_node.as_str(), image.clone())
      .with_environment_and_no_agents(
        serde_json::from_value(serde_json::json!({
          "project_policy_version": 1, "nodes": {(native.pipeline_node.as_str()):"checks"},
        }))
        .unwrap(),
      ),
  );
  let configurations = Arc::new(InMemoryConfigurationStore::new());
  if policy_available {
    configurations
      .seed_project_environment_bindings(
        project,
        octacity_server_domain::ProjectPolicyVersion::INITIAL,
        serde_json::from_value(serde_json::json!({"checks": {
          "version": "v1", "execution": {"commands": ["test"], "failfast": false},
          "base_image": image, "platform": {"os": "linux", "architecture": "amd64"},
          "dependency_inputs": [], "allowed_sources": [],
          "limits": {"cpu_millis": 1000, "memory_bytes": 1024, "disk_bytes": 2048, "elapsed_millis": 60000}
        }}))
        .unwrap(),
      )
      .unwrap();
  }
  let store = Arc::new(InMemoryFactoryConfigurationStore::new());
  store.seed_project(project).unwrap();
  store.seed_repository_version(published_repository).unwrap();
  seed_permitted_configuration(
    &store,
    PublishedFactoryConfiguration {
      configuration: configuration.clone(),
      published_at: time(1),
    },
  )
  .unwrap();
  install(&store, project, native);
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let agents = Arc::new(AuthorizedQueryHandler::new(policy.clone(), fixture.clone()));
  let placement =
    FactoryReadinessPlacement::new(fixture, agents.clone(), agents).with_dependency_preparation(configurations, None);
  let handler = FactoryReadinessHandlers::new(
    store,
    policy.clone(),
    Arc::new(Clock),
    std::time::Duration::from_secs(30),
  )
  .unwrap()
  .with_placement(placement);
  let result = AuthorizedQueryHandler::new(policy, Arc::new(handler))
    .handle_query(
      &context(),
      GetFactoryReadinessQuery {
        id: configuration.reference().id(),
        version: configuration.reference().version(),
        selection: FactoryReadinessSelection {
          repository,
          input: None,
        },
      },
    )
    .await
    .unwrap();
  let check = result
    .checks
    .iter()
    .find(|check| check.aspect == "environment")
    .expect("required command environment");
  if policy_available {
    assert_eq!(check.state, FactoryReadinessState::Ready, "{check:?}");
  } else {
    assert_eq!(check.state, FactoryReadinessState::Unknown, "{check:?}");
    assert_eq!(check.reason, "dependency_contract_unavailable");
  }
}

#[test]
fn unchanged_publication_admits_new_implementation_and_replay_keeps_the_original_package() {
  run_ready(async {
    for output_mode in [0, 1, 2] {
      let inventory = output_mode != 0;
      let (configuration, first) = fixture_with_evidence(inventory, None);
      let project = configuration.reference().project_id();
      let repository = repository(
        project,
        RepositoryId::generate(),
        Some(SourceReference::new("refs/heads/main").unwrap()),
      );
      let store = Arc::new(InMemoryFactoryConfigurationStore::new());
      store.seed_project(project).unwrap();
      store.seed_repository_version(repository.clone()).unwrap();
      seed_permitted_configuration(
        &store,
        PublishedFactoryConfiguration {
          configuration: configuration.clone(),
          published_at: time(1),
        },
      )
      .unwrap();
      install(&store, project, first.clone());
      let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
        .with_execution_catalog(store.clone());
      let mut request = command(project, configuration.reference().id(), repository.id);
      request.configuration_version = configuration.reference().version();
      let a = admit(&handlers, request.clone()).await.unwrap();
      let a_snapshot = store.factory_run_snapshot(a.factory_run_id).await.unwrap();
      assert_eq!(
        a_snapshot.admitted_flow.execution_bindings()[0]
          .binding
          .build_configuration,
        first.build_configuration
      );
      let mut second = first;
      second.build_configuration = BuildConfigurationRef::new(
        BuildConfigurationId::generate(),
        BuildConfigurationVersion::INITIAL,
        project,
        digest(88),
      );
      second.command.as_mut().unwrap().task_digest = digest(89);
      if inventory {
        second.tool = ImmutableReference::new(second.tool.identity().clone(), key("v2"), digest(90));
        for output in &mut second.command.as_mut().unwrap().outputs {
          if output_mode == 2 && output.kind() == &key("inventory") {
            continue;
          }
          *output = EvidenceRequirement::new(
            output.kind().clone(),
            output.output_kind(),
            output.schema().clone(),
            second.tool.clone(),
            output.plugin().clone(),
          );
        }
      }

      if output_mode == 2 {
        let independent = configuration
          .flow()
          .closure
          .definition(configuration.flow().closure.root())
          .unwrap()
          .nodes()[0]
          .build()
          .unwrap()
          .tool
          .clone();
        store
          .enable_project(
            project,
            catalog(&[second.clone()])
              .with_reference_choice(FactoryReferenceChoice {
                kind: FactoryChoiceKind::NodeCapability,
                alias: key("retained-independent-output"),
                reference: independent,
              })
              .unwrap(),
          )
          .unwrap();
      } else {
        install(&store, project, second.clone());
      }
      assert_eq!(
        admit(&handlers, request.clone()).await.unwrap().factory_run_id,
        a.factory_run_id
      );
      assert_eq!(store.factory_run_snapshot(a.factory_run_id).await.unwrap(), a_snapshot);
      request.external_identity = ExternalWorkIdentity::new("manual/work-43").unwrap();
      request.idempotency_key = IdempotencyKey::new("admit-work-43").unwrap();
      let b = admit(&handlers, request).await.unwrap();
      let b_snapshot = store.factory_run_snapshot(b.factory_run_id).await.unwrap();
      assert_eq!(a_snapshot.admitted_flow.closure(), b_snapshot.admitted_flow.closure());
      assert_eq!(a_snapshot.run.configuration(), b_snapshot.run.configuration());
      assert_eq!(
        b_snapshot.admitted_flow.execution_bindings()[0]
          .binding
          .build_configuration,
        second.build_configuration
      );
      assert_eq!(
        b_snapshot.admitted_flow.execution_bindings()[0].binding.task_digest,
        second.command.unwrap().task_digest
      );
    }
  });
}

#[test]
fn published_configuration_admits_the_retained_command_and_freezes_its_installed_elapsed_limit() {
  run_ready(async {
    let (configuration, mut previous) = fixture_with_kind(false, None, FlowNodeKind::BuildCommand, true);
    let project = configuration.reference().project_id();
    let exact = previous.execution_contract.take().unwrap();
    let limit = previous
      .command
      .as_ref()
      .unwrap()
      .permissions
      .resources()
      .elapsed_millis();
    let mut latest = previous.clone();
    latest.build_configuration = BuildConfigurationRef::new(
      BuildConfigurationId::generate(),
      BuildConfigurationVersion::INITIAL,
      project,
      digest(88),
    );
    let mut definition = exact.definition().clone();
    definition.capabilities.push(latest.plugin.clone());
    latest.execution_contract = Some(
      FactoryExecutionContract::new(exact.reference().identity.clone(), exact.reference().major, definition).unwrap(),
    );
    let installed = catalog(&[previous.clone(), latest])
      .with_retained_execution_contract(&previous.selection(), exact)
      .unwrap();
    let repository = repository(
      project,
      RepositoryId::generate(),
      Some(SourceReference::new("refs/heads/main").unwrap()),
    );
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.seed_repository_version(repository.clone()).unwrap();
    seed_permitted_configuration(
      &store,
      PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      },
    )
    .unwrap();
    store.enable_project(project, installed).unwrap();
    let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
      .with_execution_catalog(store.clone());
    let mut request = command(project, configuration.reference().id(), repository.id);
    request.configuration_version = configuration.reference().version();
    let accepted = admit(&handlers, request).await.unwrap();
    let run = store.factory_run_snapshot(accepted.factory_run_id).await.unwrap();
    assert_eq!(run.run.configuration(), configuration.reference());
    let pin = &run.admitted_flow.execution_bindings()[0];
    assert_eq!(pin.binding.build_configuration, previous.build_configuration);
    assert!(pin.binding.execution_permissions.is_none());
    assert_eq!(
      serde_json::to_value(pin).unwrap()["command_elapsed_limit_millis"],
      limit
    );
  });
}

#[test]
fn admission_freezes_the_installed_elapsed_ceiling_for_an_exact_command() {
  run_ready(async {
    let (configuration, mut installed) = fixture_with_kind(false, None, FlowNodeKind::BuildCommand, false);
    let project = configuration.reference().project_id();
    let command_contract = installed.command.as_mut().unwrap();
    let mut grants = serde_json::to_value(&command_contract.permissions).unwrap();
    grants["resources"]["elapsed_millis"] = serde_json::json!(700);
    command_contract.permissions = serde_json::from_value(grants).unwrap();
    command_contract.local_elapsed_limit_millis = Some(400);
    let repository = repository(
      project,
      RepositoryId::generate(),
      Some(SourceReference::new("refs/heads/main").unwrap()),
    );
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.seed_repository_version(repository.clone()).unwrap();
    seed_permitted_configuration(
      &store,
      PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      },
    )
    .unwrap();
    install(&store, project, installed.clone());
    let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
      .with_execution_catalog(store.clone());
    let mut request = command(project, configuration.reference().id(), repository.id);
    request.configuration_version = configuration.reference().version();
    let accepted = admit(&handlers, request).await.unwrap();
    let run = store.factory_run_snapshot(accepted.factory_run_id).await.unwrap();
    let pins = run.admitted_flow.execution_bindings();
    assert_eq!(pins.len(), 1);
    assert_eq!(pins[0].binding.build_configuration, installed.build_configuration);
    assert!(pins[0].binding.execution_contract.is_none());
    assert_eq!(pins[0].command_elapsed_limit_millis, Some(400));
  });
}

#[test]
fn admission_requires_one_pipeline_node_for_a_project_verifier_without_a_check_plan() {
  use crate::factory::execution::tests::factory_requirements_tests::ticket_delivery::project_verifier_environment_fixture;
  run_ready(async {
    let (configuration, mut installed) = fixture_with_kind(false, None, FlowNodeKind::BuildCommand, false);
    installed.command.as_mut().unwrap().requires_project_environment = true;
    let project = configuration.reference().project_id();
    let repository = repository(
      project,
      RepositoryId::generate(),
      Some(SourceReference::new("refs/heads/main").unwrap()),
    );
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.seed_repository_version(repository.clone()).unwrap();
    seed_permitted_configuration(
      &store,
      PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      },
    )
    .unwrap();
    let environment = project_verifier_environment_fixture(installed.pipeline_node.as_str(), None);
    let mut invalid = environment.clone();
    invalid
      .pipeline
      .as_mut()
      .unwrap()
      .nodes
      .push("package".parse().unwrap());
    store
      .seed_factory_build_environment_contracts(&installed.build_configuration, invalid)
      .unwrap();
    install(&store, project, installed.clone());
    let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
      .with_execution_catalog(store.clone());
    let mut request = command(project, configuration.reference().id(), repository.id);
    request.configuration_version = configuration.reference().version();
    let rejected = admit(&handlers, request.clone()).await;
    assert!(
      matches!(rejected, Err(crate::ApplicationError::FactoryValidation(ref diagnostics))
      if diagnostics.errors[0].field == "/build/environment"),
      "{rejected:?}"
    );
    store
      .seed_factory_build_environment_contracts(&installed.build_configuration, environment.clone())
      .unwrap();
    let accepted = admit(&handlers, request).await.unwrap();
    let run = store.factory_run_snapshot(accepted.factory_run_id).await.unwrap();
    assert_eq!(
      run.admitted_flow.execution_bindings()[0].environment.as_ref(),
      Some(&environment.pin)
    );
  });
}

#[test]
fn exact_admission_uses_installed_command_when_runtime_settings_are_unavailable() {
  use crate::ApplicationError;
  use crate::factory_node_test_support::publication::PublicationChoices;
  use octacity_server_store::StoreError;
  run_ready(async {
    for logical in [false, true] {
      let (configuration, mut installed) = fixture_with_kind(false, None, FlowNodeKind::BuildCommand, logical);
      let project = configuration.reference().project_id();
      if !logical {
        let command = installed.command.as_mut().unwrap();
        let mut grants = serde_json::to_value(&command.permissions).unwrap();
        grants["resources"]["elapsed_millis"] = serde_json::json!(700);
        command.permissions = serde_json::from_value(grants).unwrap();
        command.local_elapsed_limit_millis = Some(400);
      }
      let repository = repository(
        project,
        RepositoryId::generate(),
        Some(SourceReference::new("refs/heads/main").unwrap()),
      );
      let store = Arc::new(InMemoryFactoryConfigurationStore::new());
      store.seed_project(project).unwrap();
      store.seed_repository_version(repository.clone()).unwrap();
      seed_permitted_configuration(
        &store,
        PublishedFactoryConfiguration {
          configuration: configuration.clone(),
          published_at: time(1),
        },
      )
      .unwrap();
      let mut choices = PublicationChoices::for_validation(catalog(&[installed.clone()]));
      choices.runtime_settings_available = false;
      let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
        .with_execution_catalog(Arc::new(choices));
      let mut request = command(project, configuration.reference().id(), repository.id);
      request.configuration_version = configuration.reference().version();
      let result = admit(&handlers, request).await;
      if logical {
        assert!(matches!(result, Err(ApplicationError::Store(StoreError::Unavailable))));
      } else {
        let accepted = result.unwrap();
        let run = store.factory_run_snapshot(accepted.factory_run_id).await.unwrap();
        let [pin] = run.admitted_flow.execution_bindings() else {
          panic!("one exact command binding is frozen at admission");
        };
        assert_eq!(pin.binding.build_configuration, installed.build_configuration);
        assert_eq!(pin.command_elapsed_limit_millis, Some(400));
      }
    }
  });
}

#[test]
fn incompatible_or_ambiguous_installations_block_one_exact_step_without_partial_admission() {
  use octacity_server_store::FactoryAdmissionStore as _;
  run_ready(async {
    for case in ["missing", "major", "schema", "authority", "ambiguous"] {
      let (configuration, original) = fixture();
      let project = configuration.reference().project_id();
      let repository = repository(
        project,
        RepositoryId::generate(),
        Some(SourceReference::new("refs/heads/main").unwrap()),
      );
      let store = Arc::new(InMemoryFactoryConfigurationStore::new());
      store.seed_project(project).unwrap();
      store.seed_repository_version(repository.clone()).unwrap();
      seed_permitted_configuration(
        &store,
        PublishedFactoryConfiguration {
          configuration: configuration.clone(),
          published_at: time(1),
        },
      )
      .unwrap();
      let mut changed = original.clone();
      let logical = original.execution_contract.as_ref().unwrap();
      let mut definition = logical.definition().clone();
      if case == "schema" {
        definition.input = FlowDataSchema::new(key("incompatible.input"), key("v1"), FlowValueSchema::Boolean).unwrap();
      }
      if case == "authority" {
        definition.permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
          network_hosts: vec![NetworkHost::new("new-access.example").unwrap()],
          ..Default::default()
        })
        .unwrap();
      }
      changed.execution_contract = Some(
        FactoryExecutionContract::new(
          logical.reference().identity.clone(),
          std::num::NonZeroU16::new(if case == "major" { 2 } else { 1 }).unwrap(),
          definition,
        )
        .unwrap(),
      );
      let implementations = match case {
        "missing" => vec![],
        "ambiguous" => {
          changed.build_configuration = BuildConfigurationRef::new(
            BuildConfigurationId::generate(),
            BuildConfigurationVersion::INITIAL,
            project,
            digest(77),
          );
          vec![original, changed]
        }
        _ => vec![changed],
      };
      store.enable_project(project, catalog(&implementations)).unwrap();
      let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
        .with_execution_catalog(store.clone());
      let request = command(project, configuration.reference().id(), repository.id);
      let error = admit(&handlers, request.clone()).await.unwrap_err();
      let crate::ApplicationError::FactoryValidation(diagnostics) = error else {
        panic!("expected a bounded contract blocker for {case}")
      };
      assert_eq!(diagnostics.errors.len(), 1);
      assert_eq!(diagnostics.errors[0].code, "execution_contract_unavailable");
      let root = configuration
        .flow()
        .closure
        .definition(configuration.flow().closure.root())
        .unwrap();
      assert_eq!(diagnostics.errors[0].definition, Some(root.reference()), "{case}");
      assert_eq!(diagnostics.errors[0].node.as_ref(), Some(root.entry()), "{case}");
      assert_eq!(diagnostics.errors[0].field, "/build/execution_contract");
      assert!(
        store
          .recover_factory_admission(&octacity_server_store::FactoryAdmissionIdentity {
            source_scope: octacity_server_store::FactoryWorkSourceScope {
              source: key("manual"),
              security_scope: octacity_server_store::ManagementSecurityScope::trusted_network()
            },
            external_identity: request.external_identity,
          })
          .await
          .unwrap()
          .is_none(),
        "a prerequisite failure must not create a Work/Run receipt"
      );
    }
  });
}

#[path = "factory_execution_resolution_tests/profiles.rs"]
mod profiles;

#[path = "factory_execution_resolution_tests/consistency.rs"]
mod consistency;

#[path = "factory_execution_resolution_tests/publication.rs"]
mod publication;
#[path = "factory_execution_resolution_tests/qualification.rs"]
mod qualification;

#[test]
fn project_delivery_readiness_requires_the_reviewed_build_environment() {
  use crate::factory::execution::tests::factory_requirements_tests::ticket_delivery::{
    configure_delivery_development, delivery_admission_choices, project_delivery_template,
    project_verifier_environment_fixture,
  };
  use crate::{
    AuthorizedQueryHandler, FactoryExecutionClock, FactoryReadinessHandlers, FactoryReadinessPlacement,
    FactoryReadinessSelection, FactoryReadinessState, GetFactoryReadinessQuery, TrustedNetworkManagementPolicy,
    factory::execution::factory_test_support::ReadinessExecutionFixture,
  };
  use octacity_server_store::{BuildEnvironmentSelection, testing::InMemoryConfigurationStore};
  use std::sync::atomic::{AtomicUsize, Ordering};
  struct PackageAuthority(AtomicUsize);
  #[async_trait::async_trait]
  impl crate::FactoryDependencyFetcher for PackageAuthority {
    fn allows(&self, host: &octacity_server_domain::NetworkHost) -> bool {
      assert_eq!(host.as_str(), "packages.example");
      self.0.fetch_add(1, Ordering::SeqCst);
      true
    }

    async fn fetch(
      &self,
      _: &url::Url,
      _: usize,
      _: std::time::Duration,
    ) -> Result<Vec<u8>, crate::DependencyFetchError> {
      panic!("readiness must not download packages")
    }
  }
  struct Clock;
  impl FactoryExecutionClock for Clock {
    fn now(&self) -> Result<Timestamp, crate::ApplicationError> {
      Ok(time(1000))
    }
  }
  run_ready(async {
    let work = octacity_server_store::testing::factory_node_journal_contract_fixture()
      .admission
      .work;
    let (admission, _) = configure_delivery_development(project_delivery_template(), "small", work, false);
    let project = admission.work.subject().project_id();
    let choices = delivery_admission_choices(&admission, FactoryConfigurationChoiceEntries::default());
    let configuration = FactoryConfiguration::publish(
      FactoryConfigurationId::generate(),
      FactoryConfigurationVersion::INITIAL,
      project,
      digest(20),
      FactoryConfigurationDraft {
        flow: Some(
          FactoryFlowConfiguration::new(
            admission.flow.closure().clone(),
            admission.flow.limits().clone(),
            admission.flow.data_schemas().to_vec(),
            Default::default(),
          )
          .unwrap(),
        ),
        admission_policy: key("manual-launch").into(),
        permission_ceiling: key("delivery-access").into(),
        wip_limits: admission.flow.wip_limits(),
        hard_budget: admission.flow.limits().budget(),
        enabled: true,
      },
      &choices,
    )
    .unwrap();
    let published_repository = repository(project, RepositoryId::generate(), None);
    let repo = crate::RepositoryProjection::from(published_repository.clone());
    let repository = WorkSourceRepositoryRef {
      project_id: project,
      id: repo.id,
      version: repo.version,
      definition_digest: repo.definition_digest().unwrap(),
    };
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.seed_repository_version(published_repository).unwrap();
    seed_permitted_configuration(
      &store,
      PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      },
    )
    .unwrap();
    store.enable_project(project, choices).unwrap();
    let definition = admission
      .flow
      .closure()
      .definition(admission.flow.closure().root())
      .unwrap();
    let binding = definition.node(&key("tests_on_base")).unwrap().build().unwrap();
    let policy_version = octacity_server_domain::ProjectPolicyVersion::INITIAL;
    let configurations = Arc::new(InMemoryConfigurationStore::new());
    let mut environment = project_verifier_environment_fixture("test", None)
      .contracts
      .into_values()
      .next()
      .unwrap();
    environment.limits.memory_bytes = 1024;
    environment.limits.disk_bytes = 2048;
    environment.limits.elapsed_millis = 60_000;
    let image = environment.base_image.clone();
    let mut environment = serde_json::to_value(environment).unwrap();
    environment["adapter"] = serde_json::to_value(crate::https_dependency_adapter()).unwrap();
    environment["allowed_sources"] = serde_json::json!(["packages.example"]);
    environment["dependency_inputs"] = serde_json::json!([{"path":"packages.lock.json","source":"packages.example"}]);
    configurations
      .seed_project_environment_bindings(
        project,
        policy_version,
        serde_json::from_value(serde_json::json!({"checks": environment})).unwrap(),
      )
      .unwrap();
    for (node, hidden, expected) in [
      (Some("test"), false, Some(FactoryReadinessState::Ready)),
      (None, false, Some(FactoryReadinessState::Blocked)),
      (Some("other-node"), false, Some(FactoryReadinessState::Blocked)),
      (Some("test"), true, None),
    ] {
      let policy: Arc<dyn crate::ManagementAuthorizationPolicy> = if hidden {
        Arc::new(HideSelectedDependency(
          crate::management_security::instance_resource(
            crate::ManagementResourceKind::BuildConfiguration,
            binding.build_configuration.id(),
          )
          .unwrap(),
        ))
      } else {
        Arc::new(TrustedNetworkManagementPolicy)
      };
      let mut fixture =
        ReadinessExecutionFixture::new(project, serde_json::to_value(binding).unwrap(), repository.clone())
          .with_offline_verification("test", image.clone());
      if let Some(node) = node {
        fixture = fixture.with_environment(BuildEnvironmentSelection {
          project_policy_version: policy_version,
          nodes: [(node.parse().unwrap(), key("checks"))].into(),
        });
      }
      let fixture = Arc::new(fixture);
      let agents = Arc::new(AuthorizedQueryHandler::new(policy.clone(), fixture.clone()));
      let authority = Arc::new(PackageAuthority(AtomicUsize::new(0)));
      let placement = FactoryReadinessPlacement::new(fixture, agents.clone(), agents)
        .with_dependency_preparation(configurations.clone(), Some(authority.clone()));
      let handler = FactoryReadinessHandlers::new(
        store.clone(),
        policy.clone(),
        Arc::new(Clock),
        std::time::Duration::from_secs(30),
      )
      .unwrap()
      .with_placement(placement);
      let report = AuthorizedQueryHandler::new(policy, Arc::new(handler))
        .handle_query(
          &context(),
          GetFactoryReadinessQuery {
            id: configuration.reference().id(),
            version: configuration.reference().version(),
            selection: FactoryReadinessSelection {
              repository: repository.clone(),
              input: None,
            },
          },
        )
        .await
        .unwrap();
      let installation = report
        .checks
        .iter()
        .find(|check| check.aspect == "installation")
        .unwrap();
      assert_eq!(installation.state, FactoryReadinessState::Ready, "{installation:?}");
      for node in [key("tests_on_base"), key("protected_validation")] {
        let fact = report.checks.iter().find(|check| {
          check.aspect == "environment" && check.subject.as_ref().is_some_and(|subject| subject.node == node)
        });
        assert_eq!(fact.map(|fact| fact.state), expected, "{node}: {fact:?}");
      }
      assert_eq!(
        authority.0.load(Ordering::SeqCst),
        usize::from(expected == Some(FactoryReadinessState::Ready)),
        "readiness qualifies shared source authority once per visible Build",
      );
    }
  });
}

#[test]
fn fresh_project_delivery_admission_requires_a_reviewed_build_environment() {
  use crate::factory::execution::tests::factory_requirements_tests::ticket_delivery::{
    configure_delivery_development, delivery_admission_choices, project_delivery_template,
    project_verifier_environment_fixture,
  };
  run_ready(async {
    let work = octacity_server_store::testing::factory_node_journal_contract_fixture()
      .admission
      .work;
    let (admission, _) = configure_delivery_development(project_delivery_template(), "small", work, false);
    let store = InMemoryFactoryConfigurationStore::new();
    let project = admission.work.subject().project_id();
    store.seed_project(project).unwrap();
    store
      .enable_project(
        project,
        delivery_admission_choices(&admission, FactoryConfigurationChoiceEntries::default()),
      )
      .unwrap();
    let admitted =
      crate::factory::admission::resolve_execution_dependencies(admission.flow.clone(), Some(&store), project).await;
    assert!(
      matches!(admitted, Err(crate::ApplicationError::FactoryValidation(ref diagnostics))
      if diagnostics.errors[0].field == "/build/environment")
    );

    let definition = admission
      .flow
      .closure()
      .definition(admission.flow.closure().root())
      .unwrap();
    let baseline = definition.node(&key("tests_on_base")).unwrap().build().unwrap();
    let environment = project_verifier_environment_fixture("test", None);
    let mut multiple_nodes = environment.clone();
    multiple_nodes
      .pipeline
      .as_mut()
      .unwrap()
      .nodes
      .push("package".parse().unwrap());
    store
      .seed_factory_build_environment(&baseline.build_configuration, environment.pin.clone())
      .unwrap();
    let admitted =
      crate::factory::admission::resolve_execution_dependencies(admission.flow.clone(), Some(&store), project).await;
    assert!(
      matches!(admitted, Err(crate::ApplicationError::FactoryValidation(ref diagnostics))
      if diagnostics.errors[0].field == "/build/environment"),
      "a Build pin alone does not qualify either verifier command"
    );
    for (invalid, node) in [
      (multiple_nodes, "tests_on_base"),
      (
        project_verifier_environment_fixture("other-node", None),
        "tests_on_base",
      ),
      (
        project_verifier_environment_fixture("test", Some(baseline.task_digest)),
        "protected_validation",
      ),
    ] {
      store
        .seed_factory_build_environment_contracts(&baseline.build_configuration, invalid)
        .unwrap();
      let admitted =
        crate::factory::admission::resolve_execution_dependencies(admission.flow.clone(), Some(&store), project).await;
      assert!(
        matches!(admitted, Err(crate::ApplicationError::FactoryValidation(ref diagnostics))
        if diagnostics.errors[0].field == "/build/environment" && diagnostics.errors[0].node.as_ref() == Some(&key(node)))
      );
    }
    store
      .seed_factory_build_environment_contracts(&baseline.build_configuration, environment.clone())
      .unwrap();
    let admitted = crate::factory::admission::resolve_execution_dependencies(admission.flow, Some(&store), project)
      .await
      .unwrap();
    for node in ["tests_on_base", "protected_validation"] {
      let pin = admitted
        .execution_bindings()
        .iter()
        .find(|pin| pin.node == key(node))
        .unwrap();
      assert_eq!(pin.environment.as_ref(), Some(&environment.pin));
    }
  });
}
