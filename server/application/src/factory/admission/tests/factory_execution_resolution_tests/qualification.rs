use super::*;

async fn admit_installed(
  configuration: FactoryConfiguration,
  choices: FactoryConfigurationChoices,
) -> Result<octacity_server_store::FactoryRunSnapshot, crate::ApplicationError> {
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
  store.enable_project(project, choices).unwrap();
  let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
    .with_execution_catalog(store.clone());
  let mut request = command(project, configuration.reference().id(), repository.id);
  request.configuration_version = configuration.reference().version();
  let outcome = admit(&handlers, request).await?;
  Ok(store.factory_run_snapshot(outcome.factory_run_id).await?)
}

#[test]
fn missing_result_verifier_blocks_fresh_admission() {
  run_ready(async {
    let (old, mut implementation) = fixture();
    let flow = old.flow();
    let root = flow.closure.definition(flow.closure.root()).unwrap();
    let node = &root.nodes()[0];
    let mut binding = node.build().unwrap().clone();
    let verifier = exact("independent-verifier", 98);
    binding.result_tool = Some(verifier.clone());
    let original = implementation.execution_contract.as_ref().unwrap();
    let mut contract = original.definition().clone();
    let old_output = &contract.outputs[0];
    contract.outputs[0] = EvidenceRequirement::new(
      old_output.kind().clone(),
      old_output.output_kind(),
      old_output.schema().clone(),
      verifier,
      old_output.plugin().clone(),
    );
    let logical = FactoryExecutionContract::new(
      original.reference().identity.clone(),
      original.reference().major,
      contract,
    )
    .unwrap();
    binding.execution_contract = Some(logical.reference().clone());
    implementation.command.as_mut().unwrap().outputs = logical.definition().outputs.clone();
    implementation.execution_contract = Some(logical);
    let definition = FlowDefinition::new(FlowDefinitionInput {
      id: root.reference().id(),
      version: root.reference().version(),
      input_schema: root.input_schema().cloned(),
      entry: root.entry().clone(),
      nodes: vec![node.clone().with_build(binding.clone()).unwrap()],
      transitions: root.transitions().to_vec(),
      terminals: root.terminals().to_vec(),
      context_projections: vec![],
      data_projections: vec![],
      execution: root.execution().clone(),
    })
    .unwrap();
    let configuration = configuration_with_flow(
      old.reference().project_id(),
      FactoryConfigurationId::generate(),
      Some(
        FactoryFlowConfiguration::new(
          PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
          flow.limits.clone(),
          flow.data_schemas.clone(),
          Default::default(),
        )
        .unwrap(),
      ),
    );
    let choices = catalog(&[implementation]);
    assert!(
      !choices.supports_build_binding(&binding),
      "fixture must lack its independent verifier"
    );
    assert!(
      admit_installed(configuration, choices).await.is_err(),
      "fresh Run admitted with unavailable verifier"
    );
  });
}
#[test]
fn unchanged_static_compiler_can_be_admitted() {
  run_ready(async {
    let (configuration, mut implementation) = fixture();
    let command = implementation.command.take().unwrap();
    let output = &command.outputs[0];
    implementation.compilation = Some(FactoryBuildCompilationContract {
      capture_commit_style: None,
      permissions: Some(command.permissions.clone()),
      scoped_validation: false,
      task_digest: command.task_digest,
      role_profiles: false,
      requires_task_context: false,
      result_output: output.kind().clone(),
      result_output_kind: output.output_kind(),
      mcp_result_tool: None,
      capture_write_paths: None,
      evidence: vec![],
    });
    let choices = catalog(&[implementation]);
    assert!(
      admit_installed(configuration, choices).await.is_ok(),
      "unchanged static compiler was rejected"
    );
  });
}

#[test]
fn compatible_physical_executable_repair_can_be_admitted() {
  run_ready(async {
    let (configuration, mut implementation) = fixture();
    let old_tool = implementation.tool.clone();
    implementation.tool = ImmutableReference::new(old_tool.identity().clone(), old_tool.version().clone(), digest(99));
    let mut entries = catalog(std::slice::from_ref(&implementation)).entries();
    entries.references.push(FactoryReferenceChoice {
      kind: FactoryChoiceKind::NodeCapability,
      alias: key("retained-verifier"),
      reference: old_tool,
    });
    let expected = implementation.tool.clone();
    let choices = FactoryConfigurationChoices::try_new(entries)
      .unwrap()
      .with_build_pipeline_contract(implementation)
      .unwrap();
    let snapshot = admit_installed(configuration.clone(), choices)
      .await
      .expect("compatible executable repair");
    assert_eq!(snapshot.admitted_flow.execution_bindings()[0].binding.tool, expected);
    assert_eq!(snapshot.admitted_flow.closure(), &configuration.flow().closure);
    snapshot.admitted_flow.validated().unwrap();
  });
}
