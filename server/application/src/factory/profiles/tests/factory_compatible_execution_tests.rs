use super::*;

#[test]
fn selected_role_materializes_its_admitted_executable_without_republishing_profile_or_widening_access() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let work = fixtures::work();
    let (old_intent, old_flow, mut installed, content, bytes) =
      fixture_for_work_mode(work.clone(), |_| {}, BTreeMap::new(), factory_role_task_digest, true);
    let node = old_flow
      .closure()
      .definition(old_intent.input().definition())
      .unwrap()
      .node(old_intent.input().node())
      .unwrap();
    let mut candidate = node
      .profile_selection()
      .unwrap()
      .candidates
      .values()
      .next()
      .unwrap()
      .clone();
    let old_tool = candidate.build.tool.clone();
    let new_tool = ImmutableReference::new(
      old_tool.identity().clone(),
      key("v2-compatible"),
      FactoryDigest::from_bytes([98; 32]),
    );
    let logical = FactoryExecutionContract::new(
      key("installed.reasoning"),
      std::num::NonZeroU16::new(1).unwrap(),
      FactoryExecutionContractDefinition {
        input: old_flow.data_schema(node.input_schema().unwrap()).unwrap().clone(),
        outputs: vec![EvidenceRequirement::new(
          candidate.build.result_output.clone(),
          candidate.build.result_output_kind,
          node.outcome(&candidate.build.result_outcome).unwrap().schema().clone(),
          candidate.build.result_tool().clone(),
          candidate.build.plugin.clone(),
        )],
        capabilities: vec![],
        permissions: node.permissions().clone(),
      },
    )
    .unwrap();
    candidate.build.execution_contract = Some(logical.reference().clone());
    let (flow, input) = fixtures::with_selected_profile(&work, &old_flow, old_intent.input(), candidate);
    let mut pins = flow.execution_requirements();
    installed.build_configuration = BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      work.subject().project_id(),
      FactoryDigest::from_bytes([97; 32]),
    );
    installed.toolchain.executable = new_tool.clone();
    // The installed environment changes only the executable references, keeping
    // every previously reviewed command argument and other permission unchanged.
    let mut expected = serde_json::to_value(&installed.project_permissions).unwrap();
    expected["executables"] = json!([new_tool]);
    for command in expected["commands"].as_array_mut().unwrap() {
      command["executable"] = json!(new_tool);
    }
    let expected: FactoryPermissionSet = serde_json::from_value(expected).unwrap();
    installed.project_permissions = expected.clone();
    installed.local_permissions = LocalPermissionCeiling::fully_enforced(expected.clone());
    pins[0].binding.build_configuration = installed.build_configuration.clone();
    pins[0].binding.task_digest = factory_role_task_digest(installed.task_digest(), &content.inputs().profile);
    pins[0].binding.tool = new_tool.clone();
    let admitted = flow.with_execution_bindings(pins).unwrap();
    let definition = admitted.closure().definition(input.definition()).unwrap();
    let previous = old_intent.node();
    let attempt = NodeAttempt::new(
      admitted.root_run(),
      admitted.initial_cycle(),
      definition,
      NodeAttemptInput {
        id: NodeAttemptId::generate(),
        node_key: input.node().clone(),
        node_kind: FlowNodeKind::Reasoning,
        number: NodeAttemptNumber::INITIAL,
        input_digest: input.digest().unwrap(),
        budget: previous.budget(),
        started_at: previous.started_at(),
        deadline: previous.deadline(),
        execution: NodeExecutionIdentity::External(new_tool.clone()),
        ownership: FactoryClaimOwnership::new(previous.owner().clone(), previous.claim()),
      },
    )
    .unwrap();
    let selection =
      FlowProfileSelectionRecord::select(&input, &admitted, Timestamp::from_unix_millis(0).unwrap()).unwrap();
    let intent = FlowBuildIntent::selected(input, &admitted, attempt, Default::default(), 0, &selection).unwrap();
    assert_eq!(
      intent.permissions(),
      &expected,
      "only the admitted executable references may change"
    );
    let store = publish_package_roles(&content).await;
    let source = FactoryStoredCodexRoleInvocationSource::new(
      store.clone(),
      Arc::new(crate::factory::profiles::tests::factory_skill_import_tests::Bytes::default()),
      Arc::new(ContextBytes(bytes.clone())),
      vec![installed.clone()],
    );
    // A different current installation must never substitute the retained implementation.
    let mut replacement = installed.clone();
    replacement.build_configuration = BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      work.subject().project_id(),
      FactoryDigest::from_bytes([96; 32]),
    );
    let missing_source = FactoryStoredCodexRoleInvocationSource::new(
      store,
      Arc::new(crate::factory::profiles::tests::factory_skill_import_tests::Bytes::default()),
      Arc::new(ContextBytes(bytes.clone())),
      vec![replacement.clone()],
    );
    let (missing, _) = materializer_fixture(&intent, &installed, bytes.clone());
    let missing = missing.with_role_invocation_source(Arc::new(missing_source));
    let result = missing
      .materialize(
        &intent,
        &admitted,
        FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
        Timestamp::from_unix_millis(41).unwrap(),
      )
      .await;
    let Err(error) = result else {
      panic!("missing retained native implementation must not materialize")
    };
    assert_eq!(error, OrdinaryBuildApplicationError::RetainedExecutionUnavailable);
    for missing in [false, true] {
      let materializer = FactoryCodexBuildMaterializer::new(
        Arc::new(MissingBuildContext(missing)),
        Arc::new(FactoryExecutionInputPublisher::new(
          Arc::new(Inputs::default()),
          Arc::new(Bytes),
          Arc::new(Clock),
        )),
        vec![installed.clone()],
        Arc::new(ContextBytes(bytes.clone())),
        Arc::new(Clock),
      )
      .unwrap();
      let result = materializer
        .materialize(
          &intent,
          &admitted,
          FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
          Timestamp::from_unix_millis(41).unwrap(),
        )
        .await;
      let Err(error) = result else {
        panic!("unavailable Build context must not materialize")
      };
      assert_eq!(
        error,
        if missing {
          OrdinaryBuildApplicationError::RetainedExecutionUnavailable
        } else {
          OrdinaryBuildApplicationError::Unavailable
        },
        "a missing immutable version differs from a storage outage"
      );
    }
    let role = source
      .invocation(
        &intent,
        Timestamp::from_unix_millis(41).unwrap(),
        intent.node().deadline(),
      )
      .await
      .unwrap()
      .unwrap();
    assert_eq!(role.package().inputs().profile, content.inputs().profile);
    assert_eq!(role.package().inputs().task.executable(), &new_tool);
    role.verify_intent(&intent).unwrap();
    for replacement in [
      serde_json::Value::Null,
      json!({"identity":"other.contract","major":2,"digest":"aa".repeat(32)}),
    ] {
      let mut forged = serde_json::to_value(role.package()).unwrap();
      forged["execution_contract"] = replacement;
      let forged: Result<FactoryRoleExecutionPackage, _> = serde_json::from_value(forged);
      assert!(
        forged.is_err() || forged.unwrap().verify_intent(&intent).is_err(),
        "a package cannot remove or substitute admission qualification"
      );
    }
    let restored = FactoryRoleInvocation::new(
      serde_json::from_value(serde_json::to_value(role.package()).unwrap()).unwrap(),
      None,
      BTreeMap::new(),
    )
    .unwrap();
    restored.verify_intent(&intent).unwrap();
    let (materializer, inputs) = materializer_fixture(&intent, &installed, bytes.clone());
    let materializer = materializer.with_role_invocation_source(Arc::new(RoleSource(restored)));
    let ownership = FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim());
    let first = materializer
      .materialize(
        &intent,
        &admitted,
        ownership.clone(),
        Timestamp::from_unix_millis(41).unwrap(),
      )
      .await
      .unwrap();
    let restarted = materializer_with_inputs(&intent, &installed, bytes, inputs);
    let replay = restarted
      .materialize(&intent, &admitted, ownership, Timestamp::from_unix_millis(42).unwrap())
      .await
      .unwrap();
    assert_eq!(first.jobs, replay.jobs);
    assert_eq!(first.build.id, replay.build.id);
  });
}

struct MissingBuildContext(bool);
#[async_trait::async_trait]
impl crate::BuildExecutionContextSource for MissingBuildContext {
  async fn load(
    &self,
    _: octacity_server_domain::ProjectId,
    _: octacity_server_domain::BuildConfigurationId,
    _: octacity_server_domain::BuildConfigurationVersion,
  ) -> Result<crate::BuildExecutionContext, crate::BuildExecutionContextError> {
    Err(crate::BuildExecutionContextError::Store(if self.0 {
      octacity_server_store::StoreError::NotFound {
        entity: octacity_server_domain::EntityKind::Configuration,
      }
    } else {
      octacity_server_store::StoreError::Unavailable
    }))
  }
}
