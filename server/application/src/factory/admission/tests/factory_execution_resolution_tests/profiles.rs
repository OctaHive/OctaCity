use super::*;

#[test]
fn every_profile_candidate_is_resolved_before_later_selection_without_republishing_its_settings() {
  assert_profile_resolution(false);
}

#[test]
fn compatible_profile_admission_preserves_narrowed_capture_paths_without_republishing() {
  assert_profile_resolution(true);
}

fn assert_profile_resolution(narrow_capture: bool) {
  run_ready(async {
    let capture_paths = narrow_capture.then(|| {
      ["openspec/changes", "openspec/specs"]
        .map(|path| FactoryRepositoryPath::new(path).unwrap())
        .to_vec()
    });
    for native_mcp in [false, true] {
      let (store, old, mut request) = super::super::profile_overrides::fixture();
      let project = old.reference().project_id();
      let root = old.flow().closure.definition(old.flow().closure.root()).unwrap();
      let node = &root.nodes()[0];
      let mut selection = node.profile_selection().unwrap().clone();
      let primary = &selection.candidates.values().next().unwrap().build;
      let output = node.outcome(&primary.result_outcome).unwrap().schema();
      let logical = FactoryExecutionContract::new(
        key("installed.reasoning"),
        std::num::NonZeroU16::new(1).unwrap(),
        FactoryExecutionContractDefinition {
          input: old
            .flow()
            .data_schemas
            .iter()
            .find(|schema| Some(schema.reference()) == node.input_schema())
            .unwrap()
            .clone(),
          outputs: vec![EvidenceRequirement::new(
            primary.result_output.clone(),
            primary.result_output_kind,
            output.clone(),
            if native_mcp {
              crate::factory_mcp_evidence_verifier()
            } else {
              primary.result_tool().clone()
            },
            primary.plugin.clone(),
          )],
          capabilities: vec![],
          permissions: node.permissions().clone(),
        },
      )
      .unwrap();
      let native = FactoryBuildPipelineContract {
        execution_contract: Some(logical.clone()),
        build_configuration: BuildConfigurationRef::new(
          BuildConfigurationId::generate(),
          BuildConfigurationVersion::INITIAL,
          project,
          digest(92),
        ),
        tool: ImmutableReference::new(primary.tool.identity().clone(), key("compatible-worker"), digest(95)),
        plugin: primary.plugin.clone(),
        model_or_tool: primary.model_or_tool.clone(),
        pipeline_node: octacity_server_domain::PipelineNodeId::new("reasoning").unwrap(),
        command: None,
        protected_tests: None,
        compilation: Some(FactoryBuildCompilationContract {
          permissions: Some(node.permissions().clone()),
          scoped_validation: false,
          task_digest: digest(93),
          role_profiles: true,
          requires_task_context: false,
          result_output: primary.result_output.clone(),
          result_output_kind: primary.result_output_kind,
          mcp_result_tool: native_mcp.then(crate::factory_mcp_evidence_verifier),
          capture_write_paths: narrow_capture.then(|| {
            ["docs", "openspec", "ui"]
              .map(|path| FactoryRepositoryPath::new(path).unwrap())
              .to_vec()
          }),
          evidence: vec![],
        }),
      };
      let original_profiles: Vec<_> = selection
        .candidates
        .values()
        .map(|candidate| candidate.profile.clone())
        .collect();
      for candidate in selection.candidates.values_mut() {
        candidate.build.execution_contract = Some(logical.reference().clone());
        candidate.build.capture_write_paths = capture_paths.clone();
        candidate.build.task_digest = crate::factory_role_task_digest(digest(91), &candidate.profile);
      }
      let mut wire = serde_json::to_value(node).unwrap();
      wire["profile_selection"] = serde_json::to_value(selection).unwrap();
      let definition = FlowDefinition::new(FlowDefinitionInput {
        id: root.reference().id(),
        version: FlowDefinitionVersion::new(2).unwrap(),
        input_schema: root.input_schema().cloned(),
        entry: root.entry().clone(),
        nodes: vec![serde_json::from_value(wire).unwrap()],
        transitions: root.transitions().to_vec(),
        terminals: root.terminals().to_vec(),
        context_projections: vec![],
        data_projections: vec![],
        execution: root.execution().clone(),
      })
      .unwrap();
      let work = WorkEnvelope::new(
        WorkEnvelopeId::generate(),
        old.reference().clone(),
        request.external_identity.clone(),
        WorkSubject::project_input(project, &request.artifacts).unwrap(),
        request.artifacts.clone(),
        request.classification.clone(),
      )
      .unwrap();
      let retained =
        AdmittedFlow::from_configuration(&old, &FactoryRun::admitted(FactoryRunId::generate(), &work)).unwrap();
      let capabilities = octacity_server_store::testing::factory_profile_selection_capabilities(&retained);
      let mut entries = capabilities.entries();
      entries.references.extend([
        FactoryReferenceChoice {
          kind: FactoryChoiceKind::AdmissionPolicy,
          alias: key("admission"),
          reference: exact("admission", 1),
        },
        FactoryReferenceChoice {
          kind: FactoryChoiceKind::PermissionCeiling,
          alias: key("permissions"),
          reference: exact("permissions", 2),
        },
      ]);
      let mut choices = FactoryConfigurationChoices::try_new(entries).unwrap();
      for (alias, capability) in capabilities.role_profile_capabilities() {
        choices = choices
          .with_role_profile_capability(alias.clone(), capability.clone())
          .unwrap();
      }
      let configuration = old
        .replace(
          FactoryConfigurationVersion::new(2).unwrap(),
          digest(94),
          FactoryConfigurationDraft {
            flow: Some(
              FactoryFlowConfiguration::new(
                PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
                old.flow().limits.clone(),
                old.flow().data_schemas.clone(),
                Default::default(),
              )
              .unwrap(),
            ),
            admission_policy: key("admission").into(),
            permission_ceiling: key("permissions").into(),
            hard_budget: old.hard_budget(),
            wip_limits: old.wip_limits(),
            enabled: true,
          },
          &choices,
        )
        .unwrap();
      seed_permitted_configuration(
        &store,
        PublishedFactoryConfiguration {
          configuration: configuration.clone(),
          published_at: time(1),
        },
      )
      .unwrap();
      let mut entries = catalog(std::slice::from_ref(&native)).entries();
      for alias in capabilities.role_profile_capabilities().keys() {
        entries.references.push(FactoryReferenceChoice {
          kind: FactoryChoiceKind::NodeCapability,
          alias: alias.clone(),
          reference: native.tool.clone(),
        });
      }
      let mut installed = FactoryConfigurationChoices::try_new(entries)
        .unwrap()
        .with_build_pipeline_contract(native.clone())
        .unwrap();
      for (alias, capability) in capabilities.role_profile_capabilities() {
        let mut current = capability.clone();
        current.ceiling.build_configuration = native.build_configuration.clone();
        current.ceiling.toolchain.executable = native.tool.clone();
        installed = installed.with_role_profile_capability(alias.clone(), current).unwrap();
      }
      store.enable_project(project, installed.clone()).unwrap();
      request.configuration_version = configuration.reference().version();
      let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
        .with_execution_catalog(store.clone());
      let accepted = admit(&handlers, request.clone()).await.unwrap();
      let role = original_profiles[0].role().id;
      let snapshot = store.factory_run_snapshot(accepted.factory_run_id).await.unwrap();
      assert_eq!(snapshot.admitted_flow.execution_bindings().len(), 3);
      for (pin, profile) in snapshot
        .admitted_flow
        .execution_bindings()
        .iter()
        .zip(original_profiles)
      {
        assert_eq!(pin.binding.build_configuration, native.build_configuration);
        assert_eq!(pin.binding.tool, native.tool);
        assert_eq!(pin.binding.capture_write_paths, capture_paths);
        assert_eq!(pin.binding.result_tool(), &native.tool);
        assert_eq!(
          pin.binding.task_digest,
          crate::factory_role_task_digest(digest(93), &profile)
        );
        assert_eq!(
          snapshot
            .admitted_flow
            .closure()
            .definition(pin.definition)
            .unwrap()
            .node(&pin.node)
            .unwrap()
            .profile_selection()
            .unwrap()
            .candidates[pin.candidate.as_ref().unwrap()]
          .profile,
          profile
        );
      }
      if narrow_capture {
        // An installation that cannot cover both selected roots must not admit
        // the Run, even when its logical declaration has not been withdrawn.
        for (case, roots) in [
          ("capture-removed", None),
          ("missing-selected-root", Some(vec!["openspec/changes"])),
          (
            "component-prefix-lookalike",
            Some(vec!["openspec/change", "openspec/spec"]),
          ),
        ] {
          let mut restricted = native.clone();
          restricted.compilation.as_mut().unwrap().capture_write_paths = roots.map(|roots| {
            roots
              .into_iter()
              .map(|path| FactoryRepositoryPath::new(path).unwrap())
              .collect()
          });
          let mut unavailable = FactoryConfigurationChoices::try_new(installed.entries())
            .unwrap()
            .with_build_pipeline_contract(restricted)
            .unwrap();
          for (alias, capability) in installed.role_profile_capabilities() {
            unavailable = unavailable
              .with_role_profile_capability(alias.clone(), capability.clone())
              .unwrap();
          }
          store.enable_project(project, unavailable).unwrap();
          let mut fresh = request.clone();
          fresh.external_identity = ExternalWorkIdentity::new(case).unwrap();
          fresh.idempotency_key = IdempotencyKey::new(case).unwrap();
          let error = admit(&handlers, fresh).await.expect_err(case);
          let crate::ApplicationError::FactoryValidation(report) = error else {
            panic!("unsupported capture scope must block admission");
          };
          assert_eq!(report.errors[0].code, "execution_contract_unavailable");
          assert_eq!(
            store.factory_run_snapshot(accepted.factory_run_id).await.unwrap(),
            snapshot
          );
        }
      }

      // An installation cannot add an unsatisfied native input prerequisite
      // behind the same logical declaration.
      assert!(!node.context_binding().is_some_and(|binding| binding.guarantees_task()));
      let mut stricter = native.clone();
      stricter.compilation.as_mut().unwrap().requires_task_context = true;
      let mut unavailable = FactoryConfigurationChoices::try_new(installed.entries())
        .unwrap()
        .with_build_pipeline_contract(stricter)
        .unwrap();
      for (alias, capability) in installed.role_profile_capabilities() {
        unavailable = unavailable
          .with_role_profile_capability(alias.clone(), capability.clone())
          .unwrap();
      }
      store.enable_project(project, unavailable).unwrap();
      let mut fresh = request.clone();
      fresh.external_identity = ExternalWorkIdentity::new("new-context-prerequisite").unwrap();
      fresh.idempotency_key = IdempotencyKey::new("new-context-prerequisite").unwrap();
      let error = admit(&handlers, fresh)
        .await
        .expect_err("a new mandatory Task Context must block admission");
      assert!(matches!(error, crate::ApplicationError::FactoryValidation(_)));
      assert_eq!(
        store.factory_run_snapshot(accepted.factory_run_id).await.unwrap(),
        snapshot
      );

      // Freezing the implementation must not remove fresh admission's current
      // profile qualification or agent-deletion boundary.
      for missing in [true, false] {
        let mut withdrawn = if missing {
          catalog(std::slice::from_ref(&native))
        } else {
          installed.clone()
        };
        if !missing {
          withdrawn.exclude_role(role);
        }
        store.enable_project(project, withdrawn).unwrap();
        request.external_identity = ExternalWorkIdentity::new(format!("new-after-withdrawal-{missing}")).unwrap();
        request.idempotency_key = IdempotencyKey::new(format!("new-after-withdrawal-{missing}")).unwrap();
        let error = admit(&handlers, request.clone()).await.unwrap_err();
        let crate::ApplicationError::FactoryValidation(report) = error else {
          panic!("fresh admission must explain unavailable profile qualification")
        };
        assert_eq!(report.errors[0].code, "execution_contract_unavailable");
        assert_eq!(
          store.factory_run_snapshot(accepted.factory_run_id).await.unwrap(),
          snapshot
        );
      }
    }
  });
}
