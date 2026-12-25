use super::*;

#[test]
fn every_profile_candidate_is_resolved_before_later_selection_without_republishing_its_settings() {
  assert_profile_resolution(false, false);
}

#[test]
fn compatible_profile_admission_preserves_narrowed_capture_paths_without_republishing() {
  assert_profile_resolution(true, false);
}

#[test]
fn compatible_profile_flow_is_published_in_configuration_and_admitted_without_rebinding() {
  assert_profile_resolution(false, true);
}

fn assert_profile_resolution(narrow_capture: bool, validate_publication: bool) {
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
          capture_commit_style: None,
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
      if validate_publication {
        entries
          .references
          .extend(choices.entries().references.into_iter().filter(|entry| {
            matches!(
              entry.kind,
              FactoryChoiceKind::AdmissionPolicy | FactoryChoiceKind::PermissionCeiling
            )
          }));
      }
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
      let mut expected_published_root = None;
      let mut admitted_configuration = configuration.reference().clone();
      if validate_publication {
        let published_flow_id = FlowDefinitionId::generate();
        let policy = Arc::new(crate::TrustedNetworkManagementPolicy);
        let publication_store = Arc::new(
          crate::factory_node_test_support::publication::PublicationChoices::for_validation(installed.clone()),
        );
        let queries = crate::AuthorizedQueryHandler::new(
          policy.clone(),
          Arc::new(crate::FactoryFlowDefinitionHandlers::new(publication_store, policy)),
        );
        let original = serde_json::to_value(configuration.flow()).unwrap();
        let mut root = serde_json::to_value(&configuration.flow().closure.definitions()[0]).unwrap();
        root.as_object_mut().unwrap().remove("reference");
        let draft: crate::FactoryFlowDefinitionDraft = serde_json::from_value(serde_json::json!({
          "root": root,
          "limits": configuration.flow().limits,
          "data_schemas": configuration.flow().data_schemas,
          "pools": configuration.flow().pools,
        }))
        .unwrap();
        let result = queries
          .handle_query(
            &context(),
            crate::ValidateFactoryFlowDefinitionQuery {
              expected_current_version: None,
              id: published_flow_id,
              project_id: project,
              draft: draft.clone(),
            },
          )
          .await;
        assert!(
          result.is_ok(),
          "compatible historical bindings must remain publishable: {result:?}"
        );
        assert_eq!(serde_json::to_value(configuration.flow()).unwrap(), original);
        let publication_store = Arc::new(
          crate::factory_node_test_support::publication::PublicationChoices::for_publication(installed.clone()),
        );
        let commands = crate::AuthorizedCommandHandler::new(
          Arc::new(crate::TrustedNetworkManagementPolicy),
          Arc::new(crate::FactoryFlowDefinitionHandlers::new(
            publication_store,
            Arc::new(crate::TrustedNetworkManagementPolicy),
          )),
        );
        let published = commands
          .handle_command(
            &context(),
            crate::CreateFactoryFlowDefinitionCommand {
              id: published_flow_id,
              project_id: project,
              draft,
              idempotency_key: IdempotencyKey::new("publish-compatible-profile-flow").unwrap(),
              published_at: time(2),
            },
          )
          .await
          .unwrap();
        expected_published_root = Some(published.publication.flow.closure.root());
        assert_eq!(
          published.publication.flow.closure.definitions()[0].nodes(),
          configuration.flow().closure.definitions()[0].nodes(),
          "publication must preserve original profile settings and logical bindings"
        );
        let policies = octacity_server_store::testing::factory_project_policies_with_access(
          project,
          true,
          true,
          published.publication.flow.limits.permissions().clone(),
        );
        let config_handlers = Arc::new(crate::FactoryConfigurationHandlers::new(store.clone()));
        let config_draft = FactoryConfigurationDraft {
          flow: Some(published.publication.flow),
          admission_policy: key("admission").into(),
          permission_ceiling: key("permissions").into(),
          hard_budget: configuration.hard_budget(),
          wip_limits: configuration.wip_limits(),
          enabled: true,
        };
        let queries =
          crate::AuthorizedQueryHandler::new(Arc::new(crate::TrustedNetworkManagementPolicy), config_handlers.clone());
        queries
          .handle_query(
            &context(),
            crate::ValidateFactoryConfigurationQuery {
              expected_current_version: None,
              id: configuration.reference().id(),
              project_id: project,
              definition_digest: digest(96),
              draft: config_draft.clone(),
            },
          )
          .await
          .expect("a published compatible Flow must remain selectable in Configuration");
        let published_configuration =
          crate::AuthorizedCommandHandler::new(Arc::new(crate::TrustedNetworkManagementPolicy), config_handlers)
            .handle_command(
              &context(),
              crate::ReplaceFactoryConfigurationCommand {
                id: configuration.reference().id(),
                expected_current_version: configuration.reference().version(),
                definition_digest: digest(96),
                draft: config_draft,
                idempotency_key: IdempotencyKey::new("publish-compatible-configuration").unwrap(),
                published_at: time(3),
              },
            )
            .await
            .expect("Configuration publication must retain the compatible Flow");
        admitted_configuration = published_configuration.configuration.configuration.reference().clone();
        // The memory admission fixture supplies the independent policy owner's
        // retained contents; the Configuration itself was published above.
        store
          .seed_factory_configuration_policies(&admitted_configuration, policies)
          .unwrap();
        request.admitted_at = time(4);
      }
      request.configuration_version = admitted_configuration.version();
      let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()))
        .with_execution_catalog(store.clone());
      let accepted = admit(&handlers, request.clone()).await.unwrap();
      let role = original_profiles[0].role().id;
      let snapshot = store.factory_run_snapshot(accepted.factory_run_id).await.unwrap();
      if let Some(root) = expected_published_root {
        assert_eq!(
          snapshot.admitted_flow.closure().root(),
          root,
          "Run must use the newly published Flow"
        );
        assert_eq!(snapshot.work.configuration(), &admitted_configuration);
        assert_readiness_for_admitted_build(
          store.clone(),
          &admitted_configuration,
          &snapshot.admitted_flow.execution_bindings()[0].binding,
          &native.pipeline_node,
        )
        .await;
        let replay = admit(&handlers, request.clone()).await.unwrap();
        assert_eq!(replay.disposition, MutationDisposition::Replayed);
        assert_eq!(replay.work_envelope_id, accepted.work_envelope_id);
        assert_eq!(replay.factory_run_id, accepted.factory_run_id);
      }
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

async fn assert_readiness_for_admitted_build(
  store: Arc<InMemoryFactoryConfigurationStore>,
  configuration: &FactoryConfigurationRef,
  binding: &FlowBuildBinding,
  pipeline_node: &octacity_server_domain::PipelineNodeId,
) {
  use crate::{
    AuthorizedQueryHandler, FactoryExecutionClock, FactoryReadinessHandlers, FactoryReadinessPlacement,
    FactoryReadinessSelection, FactoryReadinessState, GetFactoryReadinessQuery, TrustedNetworkManagementPolicy,
    factory::execution::factory_test_support::ReadinessExecutionFixture,
  };
  use std::time::Duration;

  struct Clock;
  impl FactoryExecutionClock for Clock {
    fn now(&self) -> Result<Timestamp, crate::ApplicationError> {
      Ok(time(1000))
    }
  }

  let project = configuration.project_id();
  let repo = crate::RepositoryProjection::from(repository(project, RepositoryId::generate(), None));
  let repository = WorkSourceRepositoryRef {
    project_id: project,
    id: repo.id,
    version: repo.version,
    definition_digest: repo.definition_digest().unwrap(),
  };
  let fixture = Arc::new(
    ReadinessExecutionFixture::new(project, serde_json::to_value(binding).unwrap(), repository.clone())
      .with_pipeline_nodes(&[pipeline_node.as_str()]),
  );
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let observe = async |fixture: Arc<ReadinessExecutionFixture>, environment: bool| {
    let agents = Arc::new(AuthorizedQueryHandler::new(policy.clone(), fixture.clone()));
    let placement = FactoryReadinessPlacement::new(fixture, agents.clone(), agents);
    let placement = if environment {
      placement.with_dependency_preparation(
        Arc::new(octacity_server_store::testing::InMemoryConfigurationStore::new()),
        None,
      )
    } else {
      placement
    };
    let handler =
      FactoryReadinessHandlers::new(store.clone(), policy.clone(), Arc::new(Clock), Duration::from_secs(30))
        .unwrap()
        .with_placement(placement);
    AuthorizedQueryHandler::new(policy.clone(), Arc::new(handler))
      .handle_query(
        &context(),
        GetFactoryReadinessQuery {
          id: configuration.id(),
          version: configuration.version(),
          selection: FactoryReadinessSelection {
            repository: repository.clone(),
            input: None,
          },
        },
      )
      .await
      .unwrap()
  };
  let report = observe(fixture, false).await;
  assert!(
    report.checks.iter().any(|check| {
      check.aspect == "agent" && check.state == FactoryReadinessState::Ready && check.reason == "compatible"
    }),
    "readiness must use the admitted Build after a compatible replacement: {report:?}"
  );
  let selection = serde_json::from_value(serde_json::json!({
    "project_policy_version":1,"nodes":{(pipeline_node.as_str()):"checks"},
  }))
  .unwrap();
  let fixture = ReadinessExecutionFixture::new(project, serde_json::to_value(binding).unwrap(), repository.clone())
    .with_pipeline_nodes(&[pipeline_node.as_str()])
    .with_environment_and_no_agents(selection);
  let report = observe(Arc::new(fixture), true).await;
  assert!(
    report.checks.iter().any(|check| {
      check.aspect == "environment"
        && check.state == FactoryReadinessState::Unknown
        && check.reason == "dependency_contract_unavailable"
        && check.remediation == "review_environment_binding"
        && check.subject.is_some()
    }),
    "readiness must diagnose the bound environment even without Agent capacity: {report:?}"
  );
  assert!(
    report
      .checks
      .iter()
      .any(|check| check.aspect == "agent" && check.reason == "capacity_absent")
  );
}
