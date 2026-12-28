//! Cross-step checks must see the same implementation as ordinary publication checks.
use super::*;

#[test]
fn publication_qualifies_protected_author_without_historical_metadata() {
  use octacity_server_store::{
    FactoryInputObject, FactoryInputRole, PROJECT_PROTECTED_VERIFICATION_MAPPING, ProjectInputQueryStore,
    PublishedProjectInput, StoreError,
  };
  struct Inputs(PublishedProjectInput);
  #[async_trait::async_trait]
  impl ProjectInputQueryStore for Inputs {
    async fn project_input_artifact(
      &self,
      project: ProjectId,
      artifact: octacity_server_domain::ArtifactId,
    ) -> Result<Option<PublishedProjectInput>, StoreError> {
      Ok((project == self.0.project_id && artifact == self.0.object.artifact.artifact_id()).then(|| self.0.clone()))
    }
  }
  run_ready(async {
    let (base, mut native) = fixture_with_evidence(true, None);
    let flow = base.flow();
    let root = &flow.closure.definitions()[0];
    let binding = root.nodes()[0].build().unwrap().clone();
    let artifact =
      FactoryArtifactReference::new(octacity_server_domain::ArtifactId::generate(), digest(88), 100).unwrap();
    let mut request = crate::ValidateFactoryFlowDefinitionQuery {
      expected_current_version: None,
      id: root.reference().id(),
      project_id: base.reference().project_id(),
      draft: draft(&base),
    };
    request.draft.root.nodes[0] = root.nodes()[0]
      .clone()
      .with_protected_verification(artifact.clone())
      .unwrap();
    native.protected_tests = Some(FactoryProtectedTestBuildContract::Author {
      result_output: binding.result_output.clone(),
      inventory: binding.evidence[0].clone(),
      classes: vec![key("acceptance")],
    });
    let now = crate::FactoryExecutionClock::now(&crate::SystemFactoryExecutionClock).unwrap();
    let input = Arc::new(Inputs(PublishedProjectInput {
      project_id: request.project_id,
      preparation_id: digest(88),
      mapping: key(PROJECT_PROTECTED_VERIFICATION_MAPPING),
      object: FactoryInputObject {
        artifact,
        role: FactoryInputRole::Document,
        upload_id: octacity_server_domain::ArtifactUploadId::generate(),
        media_type: octacity_server_artifacts::ArtifactMediaType::new("application/json").unwrap(),
      },
      published_at: now,
      expires_at: time(now.unix_millis() + 60_000),
    }));
    for replaced in [false, true] {
      if replaced {
        native.build_configuration = BuildConfigurationRef::new(
          BuildConfigurationId::generate(),
          BuildConfigurationVersion::INITIAL,
          request.project_id,
          digest(89),
        );
      }
      let installed = catalog(std::slice::from_ref(&native));
      if replaced {
        assert!(installed.build_pipeline_contract(&binding).is_none());
      }
      let policy = Arc::new(crate::TrustedNetworkManagementPolicy);
      let handlers = crate::AuthorizedQueryHandler::new(
        policy.clone(),
        Arc::new(
          crate::FactoryFlowDefinitionHandlers::new(
            Arc::new(crate::factory_node_test_support::publication::PublicationChoices::for_validation(installed)),
            policy,
          )
          .with_verification_inputs(input.clone()),
        ),
      );
      let published = handlers
        .handle_query(&context(), request.clone())
        .await
        .expect("a protected author must qualify without the old implementation metadata");
      assert_eq!(published.closure.definitions()[0].nodes()[0].build(), Some(&binding));
    }
  });
}

#[test]
fn publication_qualifies_scoped_caller_and_verifier_without_historical_metadata() {
  run_ready(async {
    let (base, mut verifier_native) = fixture();
    let flow = base.flow();
    let root = &flow.closure.definitions()[0];
    let original = &root.nodes()[0];
    let verifier = original.build().unwrap().clone();
    let mut caller = verifier.clone();
    caller.model_or_tool = ImmutableReference::new(key("scoped-tester"), key("v1"), digest(77));
    let mut caller_native = verifier_native.clone();
    let contract = caller_native.execution_contract.take().unwrap();
    // The caller and verifier have independent logical slots.
    let contract = FactoryExecutionContract::new(
      key("installed.scoped-reader"),
      std::num::NonZeroU16::new(1).unwrap(),
      contract.definition().clone(),
    )
    .unwrap();
    caller.execution_contract = Some(contract.reference().clone());
    caller_native.execution_contract = Some(contract);
    caller_native.model_or_tool = caller.model_or_tool.clone();
    let command = caller_native.command.take().unwrap();
    caller_native.compilation = Some(FactoryBuildCompilationContract {
      capture_commit_style: None,
      permissions: Some(command.permissions),
      capture_write_paths: None,
      scoped_validation: true,
      evidence: vec![],
      task_digest: command.task_digest,
      role_profiles: false,
      requires_task_context: false,
      result_output: caller.result_output.clone(),
      result_output_kind: caller.result_output_kind,
      mcp_result_tool: None,
    });
    verifier_native.protected_tests = Some(FactoryProtectedTestBuildContract::Verifier {
      author_profile: caller.model_or_tool.clone(),
      accepts_supplement: true,
      inventory: EvidenceRequirement::new(
        key("inventory"),
        EvidenceOutputKind::Artifact,
        original.input_schema().unwrap().clone(),
        caller.tool.clone(),
        caller.plugin.clone(),
      ),
    });
    let node = |name, kind| {
      FlowNodeDefinition::new(FlowNodeDefinitionInput {
        key: key(name),
        kind,
        input_schema: original.input_schema().cloned(),
        outcomes: original.outcomes().to_vec(),
        budget: original.budget(),
        permissions: original.permissions().clone(),
        required: true,
        subflow: None,
      })
      .unwrap()
      .with_input_binding(
        FlowInputBinding::new(
          Default::default(),
          FlowDataMapping::new(FlowValueMapping::Constant {
            value: serde_json::json!({"count": 0}),
          })
          .unwrap(),
        )
        .unwrap(),
      )
      .unwrap()
    };
    let edge = |from, target| FlowTransition::new(key(from), verifier.result_outcome.clone(), target);
    let terminal = root.terminals()[0].clone();
    let definition = FlowDefinition::new(FlowDefinitionInput {
      id: root.reference().id(),
      version: root.reference().version(),
      input_schema: root.input_schema().cloned(),
      entry: key("split"),
      nodes: vec![
        node("split", FlowNodeKind::FanOut),
        node("tester", FlowNodeKind::Reasoning)
          .with_build(caller.clone())
          .unwrap()
          .with_scoped_validation_runner(key("checks"))
          .unwrap(),
        node("checks", FlowNodeKind::BuildCommand)
          .with_build(verifier.clone())
          .unwrap(),
      ],
      transitions: vec![
        edge("split", FlowTransitionTarget::Node(key("tester"))),
        edge("split", FlowTransitionTarget::Node(key("checks"))),
        edge("tester", FlowTransitionTarget::Terminal(terminal.key().clone())),
        edge("checks", FlowTransitionTarget::Terminal(terminal.key().clone())),
      ],
      terminals: vec![terminal],
      context_projections: vec![],
      data_projections: vec![],
      execution: FlowExecutionPolicy::new(root.execution().budget(), root.execution().permissions().clone(), 2)
        .unwrap(),
    })
    .unwrap();
    let configuration = configuration_with_flow(
      base.reference().project_id(),
      base.reference().id(),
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
    validate(
      &configuration,
      catalog(&[caller_native.clone(), verifier_native.clone()]),
    )
    .await
    .expect("the scoped pair validates before installation changes");
    for replace_caller in [false, true] {
      let mut installed = vec![caller_native.clone(), verifier_native.clone()];
      for (index, native) in installed.iter_mut().enumerate() {
        if index == 1 || replace_caller {
          native.build_configuration = BuildConfigurationRef::new(
            BuildConfigurationId::generate(),
            BuildConfigurationVersion::INITIAL,
            base.reference().project_id(),
            digest(90 + index as u8),
          );
        }
      }
      let choices = catalog(&installed);
      assert!(choices.build_pipeline_contract(&verifier).is_none());
      if replace_caller {
        assert!(choices.build_pipeline_contract(&caller).is_none());
      }
      let published = validate(&configuration, choices)
        .await
        .expect("scoped checks must use current qualified bindings, including verifier-only replacement");
      assert_eq!(
        published.closure,
        configuration.flow().closure,
        "qualification must preserve the saved graph and its exact bindings"
      );
    }
  });
}
