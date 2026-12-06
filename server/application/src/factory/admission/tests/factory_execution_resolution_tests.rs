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
  let original = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let flow = &original.admission.flow;
  let root = flow.closure().definition(flow.closure().root()).unwrap();
  let mut node = serde_json::to_value(&root.nodes()[0]).unwrap();
  node["kind"] = serde_json::to_value(kind).unwrap();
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
