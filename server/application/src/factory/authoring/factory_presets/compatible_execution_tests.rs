//! Example authoring uses the same current native contract as manual agent selection.
use super::*;

#[test]
fn example_resolution_does_not_reintroduce_a_retired_ai_compiler_from_an_existing_profile() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let mut selection = fixture.selection.clone();
    for profile in selection.profiles.values_mut() {
      profile.build = None;
    }
    let native = fixture.installed.build_pipeline_contract(&fixture.build).unwrap();
    let retired = fixture
      .installed
      .clone()
      .with_retained_execution_implementation(native.selection())
      .unwrap();
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy)
          .with_repositories(fixture.reader.clone())
          .with_flows(fixture.reader),
      ),
    );
    let before = fixture.store.mutation_evidence_counts().await;
    for history_only in [false, true] {
      if history_only {
        fixture.store.enable_project(fixture.project, retired.clone()).unwrap();
      }
      let result = resolver
        .handle_query(
          &fixture.context,
          ResolveFactoryPresetQuery {
            project_id: fixture.project,
            selection: selection.clone(),
          },
        )
        .await
        .unwrap();
      if history_only {
        assert!(
          result.flow.is_none(),
          "an example cannot fall back to a history-only AI compiler"
        );
        assert!(!result.diagnostics.is_empty());
      } else {
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        assert!(
          result.flow.is_some(),
          "the same existing profiles work before retirement"
        );
      }
    }
    assert_eq!(fixture.store.mutation_evidence_counts().await, before);
  });
}

#[test]
fn example_resolution_uses_current_worker_without_republishing_selected_agents() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let mut selection = fixture.selection.clone();
    for profile in selection.profiles.values_mut() {
      profile.build = None;
    }
    let current = BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      fixture.project,
      FactoryDigest::from_bytes([96; 32]),
    );
    let source = fixture.installed.role_profile_capabilities().values().next().unwrap();
    let logical = FactoryExecutionContract::new(
      key("example-runtime"),
      std::num::NonZeroU16::new(1).unwrap(),
      FactoryExecutionContractDefinition {
        input: FlowDataSchema::new(key("native-input"), key("v1"), FlowValueSchema::Boolean).unwrap(),
        outputs: vec![EvidenceRequirement::new(
          fixture.build.result_output.clone(),
          fixture.build.result_output_kind,
          fixture.build.model_or_tool.clone(),
          fixture.build.tool.clone(),
          fixture.build.plugin.clone(),
        )],
        permissions: source.ceiling.permissions.clone(),
        capabilities: vec![],
      },
    )
    .unwrap();
    let compiler = FactoryBuildPipelineContract {
      execution_contract: Some(logical.clone()),
      protected_tests: None,
      command: None,
      build_configuration: current.clone(),
      tool: fixture.build.tool.clone(),
      plugin: fixture.build.plugin.clone(),
      model_or_tool: fixture.build.model_or_tool.clone(),
      pipeline_node: PipelineNodeId::new("worker").unwrap(),
      compilation: Some(FactoryBuildCompilationContract {
        capture_commit_style: None,
        permissions: Some(source.ceiling.permissions.clone()),
        scoped_validation: false,
        role_profiles: true,
        requires_task_context: false,
        // The Delivery template explicitly writes specification files below openspec.
        capture_write_paths: Some(vec![FactoryRepositoryPath::new("openspec").unwrap()]),
        task_digest: FactoryDigest::from_bytes([97; 32]),
        result_output: fixture.build.result_output.clone(),
        result_output_kind: fixture.build.result_output_kind,
        mcp_result_tool: None,
        evidence: vec![],
      }),
    };
    let mut entries = fixture.installed.entries();
    entries
      .build_configurations
      .push((key("current-worker"), current.clone()));
    let mut choices = FactoryConfigurationChoices::try_new(entries.clone()).unwrap();
    for entry in entries.references {
      if let Some(metadata) = fixture.installed.choice_metadata(entry.kind, &entry.alias) {
        choices = choices
          .with_choice_metadata(entry.kind, entry.alias, metadata.clone())
          .unwrap();
      }
    }
    for (alias, capability) in fixture.installed.role_profile_capabilities() {
      let mut capability = capability.clone();
      capability.ceiling.build_configuration = current.clone();
      choices = choices.with_role_profile_capability(alias.clone(), capability).unwrap();
    }
    for native in fixture.installed.build_pipeline_contracts() {
      choices = choices.with_build_pipeline_contract(native.clone()).unwrap();
    }
    choices = choices.with_build_pipeline_contract(compiler).unwrap();
    for publication in fixture.installed.candidate_publications() {
      choices = choices.with_candidate_publication(publication.clone()).unwrap();
    }
    fixture.store.enable_project(fixture.project, choices).unwrap();
    let before = fixture.store.mutation_evidence_counts().await;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy)
          .with_repositories(fixture.reader.clone())
          .with_flows(fixture.reader),
      ),
    );
    let result = resolver
      .handle_query(
        &fixture.context,
        ResolveFactoryPresetQuery {
          project_id: fixture.project,
          selection,
        },
      )
      .await
      .unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let flow = result.flow.unwrap();
    let selected = flow
      .root
      .nodes
      .iter()
      .flat_map(|node| node.profile_selection().into_iter())
      .flat_map(|selection| selection.candidates.values())
      .collect::<Vec<_>>();
    assert!(!selected.is_empty());
    assert!(
      selected
        .iter()
        .all(|candidate| candidate.build.build_configuration == current
          && candidate.build.execution_contract.as_ref() == Some(logical.reference()))
    );
    assert_eq!(fixture.store.mutation_evidence_counts().await, before);
  });
}
