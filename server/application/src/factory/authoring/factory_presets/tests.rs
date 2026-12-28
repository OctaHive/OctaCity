//! Resolver conformance with independently installed capabilities and a published predecessor.
use super::*;
use crate::factory::admission::tests::factory_admission_tests::{repository, run_ready};
use crate::factory::authoring::tests::factory_configuration_cqrs_tests::PublicationChoices;
use crate::factory::execution::factory_test_support::installed_preset_choices;
use crate::factory_node_test_support::{fixtures::key, probe_observation_contract};
use octacity_server_domain::{PipelineNodeId, ProjectId, RepositoryId, Timestamp};
use octacity_server_store::{
  PublishedRepository,
  testing::{InMemoryFactoryConfigurationStore, MutationEvidenceProbe, role_profile_contract_intent},
};
use std::collections::BTreeMap;

#[path = "compatible_execution_tests.rs"]
mod compatible_execution;
#[path = "issue_delivery_tests.rs"]
mod issue_delivery;
#[path = "selected_field_tests.rs"]
mod selected_fields;

struct DeliveryFixture {
  project: ProjectId,
  store: Arc<InMemoryFactoryConfigurationStore>,
  policy: Arc<TrustedNetworkManagementPolicy>,
  context: ManagementRequestContext,
  reader: Arc<AuthorizedQueryHandler<Prerequisites>>,
  installed: FactoryConfigurationChoices,
  base_choices: FactoryConfigurationChoices,
  repository: PublishedRepository,
  predecessor: PublishedFactoryFlowDefinition,
  selection: FactoryPresetResolutionRequest,
  build: FlowBuildBinding,
}

async fn delivery_fixture() -> DeliveryFixture {
  delivery_fixture_for(release::TICKET_DELIVERY).await
}

async fn delivery_fixture_for(delivery: release::Release) -> DeliveryFixture {
  delivery_fixture_with_baseline_policy(delivery, serde_json::json!({})).await
}

async fn delivery_fixture_with_baseline_policy(
  delivery: release::Release,
  baseline_policy: serde_json::Value,
) -> DeliveryFixture {
  delivery_fixture_with_verifier_settings(
    delivery,
    baseline_policy,
    key("acceptance"),
    serde_json::json!({}),
    None,
  )
  .await
}

async fn delivery_fixture_with_verifier_settings(
  delivery: release::Release,
  baseline_policy: serde_json::Value,
  protected_class: FactoryKey,
  baseline_task: serde_json::Value,
  ui_report_version: Option<crate::FactoryCommandObservationReportVersion>,
) -> DeliveryFixture {
  let project = ProjectId::generate();
  let store = Arc::new(InMemoryFactoryConfigurationStore::new());
  store.seed_project(project).unwrap();
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
  let triage = release::TRIAGE;
  let (template, preset) = delivery.load().unwrap();
  let mut triage = triage.predecessor_fixture().unwrap();
  // Successful triage reaches this completion only after a bounded repeat.
  for outcome in triage.nodes.iter_mut().flat_map(|node| &mut node.outcomes) {
    outcome.issue_presentation = None;
  }
  let route = triage
    .transitions
    .iter_mut()
    .find(|route| route.outcome() == &key("requirements"))
    .unwrap();
  *route = FlowTransition::repeated(
    route.predecessor().clone(),
    route.outcome().clone(),
    FlowTransitionTarget::Node(route.predecessor().clone()),
    1,
    key("triaged"),
  )
  .unwrap();
  let (installed, definition) = installed_preset_choices(project);
  let reproduction_build = BuildConfigurationRef::new(
    octacity_server_domain::BuildConfigurationId::generate(),
    definition.build_configuration.version(),
    project,
    FactoryDigest::content_sha256(b"stand reproduction Build"),
  );
  let installed = if delivery.require_project_checks {
    let mut entries = installed.entries();
    entries
      .build_configurations
      .push((key("reproduction"), reproduction_build.clone()));
    installed.role_profile_capabilities().iter().fold(
      FactoryConfigurationChoices::try_new(entries).unwrap(),
      |choices, (alias, role)| {
        choices
          .with_role_profile_capability(alias.clone(), role.clone())
          .unwrap()
      },
    )
  } else {
    installed
  };
  let build = FlowBuildBinding {
    execution_contract: None,
    execution_permissions: None,
    tool: definition.toolchain.executable.clone(),
    plugin: definition.toolchain.plugin.clone(),
    model_or_tool: definition.toolchain.model.clone(),
    build_configuration: definition.build_configuration.clone(),
    task_digest: FactoryDigest::from_bytes([34; 32]),
    result_output: key("report"),
    result_output_kind: EvidenceOutputKind::Report,
    result_outcome: key("observed"),
    result_tool: None,
    capture_write_paths: None,
    capture_deliverables: None,
    evidence: vec![],
  };
  let predecessor = triage
    .instantiate(
      FlowDefinitionId::generate(),
      FlowDefinitionVersion::INITIAL,
      &[
        (key("eligibility"), build.clone()),
        (key("classification"), build.clone()),
      ]
      .into(),
    )
    .unwrap();
  let predecessor_ref = predecessor.definition.reference();
  let predecessor = FactoryFlowConfiguration::new(
    PinnedFlowDefinitionClosure::new(predecessor_ref, vec![predecessor.definition]).unwrap(),
    FlowAdmissionLimits::product_defaults(
      triage.execution.max_active_nodes(),
      triage.execution.budget(),
      triage.execution.permissions().clone(),
    )
    .unwrap(),
    predecessor.schemas,
    Default::default(),
  )
  .unwrap();
  let schemas = template.data_schemas().unwrap();
  let mut repository = repository(project, RepositoryId::generate(), None);
  for node in template
    .nodes
    .iter()
    .filter(|node| node.kind == FlowNodeKind::BuildCommand)
  {
    if let Some(locator) = crate::factory::execution::factory_code_sources::required_check_source(
      Some(&node.input_binding),
      schemas.get(&node.input_schema).map(FlowDataSchema::reference),
    )
    .unwrap()
    {
      repository.definition.repository_locator = locator.parse().unwrap();
    }
  }
  let repository_ref = crate::factory::execution::factory_code_sources::repository_reference(&repository).unwrap();
  let published_at = Timestamp::from_unix_millis(1).unwrap();
  let predecessor = PublishedFactoryFlowDefinition {
    project_id: project,
    flow: predecessor,
    published_at,
  };
  let reader = Arc::new(AuthorizedQueryHandler::new(
    policy.clone(),
    Arc::new(Prerequisites {
      repository: repository.clone(),
      flow: predecessor.clone(),
    }),
  ));
  let receipt_schema = schemas[&key("pull_request_receipt")].clone();
  let target = ImmutableReference::new(key("review"), key("v1"), FactoryDigest::from_bytes([44; 32]));
  let inventory = EvidenceRequirement::new(
    key("protected_inventory"),
    EvidenceOutputKind::Artifact,
    ImmutableReference::new(key("fixture.inventory"), key("v1"), FactoryDigest::from_bytes([45; 32])),
    build.tool.clone(),
    build.plugin.clone(),
  );
  let mut installed = installed
    .with_build_pipeline_contract(FactoryBuildPipelineContract {
      execution_contract: None,
      protected_tests: delivery
        .require_project_checks
        .then(|| FactoryProtectedTestBuildContract::Author {
          result_output: build.result_output.clone(),
          inventory: inventory.clone(),
          classes: vec![protected_class],
        }),
      command: None,
      build_configuration: build.build_configuration.clone(),
      tool: build.tool.clone(),
      plugin: build.plugin.clone(),
      model_or_tool: build.model_or_tool.clone(),
      pipeline_node: PipelineNodeId::new("step").unwrap(),
      compilation: Some(FactoryBuildCompilationContract {
        capture_commit_style: None,
        permissions: None,
        capture_write_paths: None,
        scoped_validation: false,
        evidence: vec![],
        task_digest: build.task_digest,
        role_profiles: true,
        requires_task_context: false,
        result_output: build.result_output.clone(),
        result_output_kind: build.result_output_kind,
        mcp_result_tool: None,
      }),
    })
    .unwrap();
  store.enable_project(project, installed.clone()).unwrap();
  let mut intent = role_profile_contract_intent(project);
  intent.profiles.truncate(1);
  intent.profiles[0].definition = definition.clone();
  let executor = AuthorizedCommandHandler::new(
    policy.clone(),
    Arc::new(FactoryRoleProfileHandlers::with_policy(store.clone(), policy.clone())),
  )
  .handle_command(
    &context,
    PublishFactoryRoleProfilesCommand {
      intent,
      published_at,
      idempotency_key: "delivery-profiles".parse().unwrap(),
    },
  )
  .await
  .unwrap();
  let mut profiles = BTreeMap::new();
  let mut commands = BTreeMap::new();
  for node in template.nodes.iter().filter(|node| node.build_profile.is_some()) {
    let alias = node.build_profile.clone().unwrap();
    if node.kind == FlowNodeKind::BuildCommand {
      let mut observation = probe_observation_contract();
      if node.key == key("tests_on_base")
        && let Some(version) = ui_report_version
      {
        observation.report_version = version;
      }
      let result = schemas
        .get(&node.outcomes[0].schema)
        .cloned()
        .unwrap_or_else(|| observation.report_schema().unwrap());
      let mut command = build.clone();
      let project_verifier =
        delivery.require_project_checks && matches!(node.key.as_str(), "tests_on_base" | "protected_validation");
      if project_verifier {
        command.task_digest = FactoryDigest::sha256("fixture verifier task", &[alias.as_str().as_bytes()]);
      }
      if delivery.require_project_checks && alias == key("reproduction") {
        command.build_configuration = reproduction_build.clone();
      }
      if node.key == key("protected_validation") {
        command.evidence.push(EvidenceRequirement::new(
          key("validation_facts"),
          EvidenceOutputKind::Report,
          schemas[&key("protected_validation_facts")].reference().clone(),
          command.tool.clone(),
          command.plugin.clone(),
        ));
      }
      command.model_or_tool = ImmutableReference::new(
        alias.clone(),
        key("v1"),
        FactoryDigest::content_sha256(alias.as_str().as_bytes()),
      );
      installed = installed
        .with_reference_choice(FactoryReferenceChoice {
          alias: alias.clone(),
          kind: FactoryChoiceKind::NodeCapability,
          reference: command.model_or_tool.clone(),
        })
        .unwrap()
        .with_build_pipeline_contract(FactoryBuildPipelineContract {
          execution_contract: None,
          protected_tests: project_verifier.then(|| FactoryProtectedTestBuildContract::Verifier {
            author_profile: build.model_or_tool.clone(), inventory: inventory.clone(), accepts_supplement: false,
          }),
          command: Some(FactoryBuildCommandContract {
            tasks: vec!["test".into()],
            // v16 also supports installed verifiers that do not use the OctaCity runner.
            requires_project_environment: project_verifier,
            project_verification: project_verifier.then(|| {
              use crate::factory::commands::factory_command::{FactoryCommandOctafile, FactoryCommandProgram};
              let baseline = node.key == key("tests_on_base");
              let mode = if baseline { "baseline" } else { "candidate" };
              let mut policy = serde_json::json!({
                "isolate_checks": true, "offline_rust": true,
                "project_checks": [{"class":"repository.fixture","argv":["make","check"]}],
              });
              if ui_report_version.is_some() {
                policy["ui_environment"] = "/opt/octacity/ui-verification".into();
              }
              if baseline {
                policy.as_object_mut().unwrap().extend(baseline_policy.as_object().unwrap().clone());
                policy["criterion"] = "baseline-only envelope field".into();
              } else {
                policy["precise_candidate_diagnostics"] = true.into();
              }
              let shell = format!(
                "/usr/local/bin/node --input-type=module - {mode} '{policy}' {} {} {} <<'DELIVERY_COMMAND'\nreviewed fixture verifier\nDELIVERY_COMMAND",
                octacity_protocol::PROTECTED_INPUT_ROOT, octacity_protocol::FACTORY_SOURCE_ROOT,
                octacity_protocol::FACTORY_OUTPUT_ROOT,
              );
              let mut task = if baseline { baseline_task.clone() } else { serde_json::json!({}) };
              task["shell"] = shell.into();
              FactoryCommandProgram {
                octafile: FactoryCommandOctafile::new(serde_json::json!({"tasks":{"test":task}}).to_string()).unwrap(),
                tasks: vec!["test".into()], workspace_root: None, credential_profile: None,
              }.project_verification(baseline.then_some(&observation))
            }).flatten(),
            task_digest: command.task_digest,
            outputs: std::iter::once(EvidenceRequirement::new(
              command.result_output.clone(),
              command.result_output_kind,
              result.reference().clone(),
              command.tool.clone(),
              command.plugin.clone(),
            ))
            .chain(command.evidence.iter().cloned())
            .collect(),
            observation_schema: Some(result.clone()),
            permissions: Default::default(),
            local_elapsed_limit_millis: None,
          }),
          build_configuration: command.build_configuration.clone(),
          tool: command.tool.clone(),
          plugin: command.plugin.clone(),
          model_or_tool: command.model_or_tool.clone(),
          pipeline_node: PipelineNodeId::new("step").unwrap(),
          compilation: None,
        })
        .unwrap();
      commands.insert(
        alias,
        FactoryPresetCommandSelection {
          build: command,
          result,
          permissions: Default::default(),
        },
      );
    } else {
      profiles.insert(
        alias,
        FactoryPresetProfileSelection {
          role: executor.role.as_ref().unwrap().reference().clone(),
          profile: executor.profiles[0].reference().clone(),
          build: Some(build.clone()),
        },
      );
    }
  }
  let base_choices = installed.clone();
  let installed = installed
    .with_candidate_publication(FactoryCandidatePublicationChoice {
      plugin: build.plugin.clone(),
      target: target.clone(),
      repository_id: repository_ref.id,
      outcome: FlowOutcomeDefinition::new(
        key("published"),
        FlowOutcomeKind::Success,
        receipt_schema.reference().clone(),
      ),
      receipt_schema: Some(receipt_schema),
      review_url: true,
      review_branch_update: true,
      permissions: Default::default(),
    })
    .unwrap();
  store.enable_project(project, installed.clone()).unwrap();
  let permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![build.plugin.clone()],
    executables: definition.permissions.executables().cloned().collect(),
    commands: definition.permissions.commands().cloned().collect(),
    ..Default::default()
  })
  .unwrap();
  let flow_id = FlowDefinitionId::generate();
  let selection = FactoryPresetResolutionRequest {
    issue_fields: Default::default(),
    issue_snapshot: None,
    preset,
    flow_only: false,
    flow_id: Some(flow_id),
    configuration_id: Some(FactoryConfigurationId::generate()),
    profiles,
    repository: Some(repository_ref),
    context: Default::default(),
    execution: Some(FlowExecutionPolicy::new(template.execution.budget(), permissions.clone(), 1).unwrap()),
    configuration: Some(FactoryPresetConfigurationParameters {
      admission_policy: key("admission"),
      permission_ceiling: key("permissions"),
      wip_limits: FactoryWipLimits::new(1, 1).unwrap(),
      hard_budget: template.execution.budget(),
    }),
    input: None,
    effects: Default::default(),
    commands,
    publication: Some(FactoryPresetPublicationSelection {
      plugin: build.plugin.clone(),
      target,
      permissions,
    }),
    accepted_predecessor: Some(FlowAcceptedPredecessor {
      definition: predecessor_ref,
      terminal: key("triaged"),
      outcomes: [key("requirements")].into(),
    }),
  };
  DeliveryFixture {
    project,
    store,
    policy,
    context,
    reader,
    installed,
    base_choices,
    repository,
    predecessor,
    selection,
    build,
  }
}

#[test]
fn octacity_delivery_rejects_an_unrelated_repository_before_resolving_the_graph() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let mut selection = fixture.selection;
    selection.preset = release::ISSUE_DELIVERY_CHECK_PLAN.load().unwrap().1;
    selection.accepted_predecessor = None;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(FactoryPresetHandlers::new(fixture.store, fixture.policy).with_repositories(fixture.reader)),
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
    assert!(result.flow.is_none());
    assert_eq!(result.diagnostics[0].path, "/repository");
  });
}

#[test]
fn resolved_delivery_is_an_editable_ordinary_flow_with_no_implicit_activation() {
  run_ready(async {
    let DeliveryFixture {
      project,
      store,
      policy,
      context,
      reader,
      installed,
      base_choices,
      predecessor,
      selection,
      build,
      repository: _,
    } = delivery_fixture().await;
    let flow_id = selection.flow_id.unwrap();
    let published_at = Timestamp::from_unix_millis(1).unwrap();
    let resolver = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(store.clone(), policy)
          .with_repositories(reader.clone())
          .with_flows(reader),
      ),
    );
    let before = store.mutation_evidence_counts().await;
    let mut role_only = selection.clone();
    role_only
      .commands
      .get_mut(&key("reproduction"))
      .unwrap()
      .build
      .model_or_tool = build.model_or_tool.clone();
    let rejected = resolver
      .handle_query(
        &context,
        ResolveFactoryPresetQuery {
          project_id: project,
          selection: role_only,
        },
      )
      .await
      .unwrap();
    assert!(rejected.flow.is_none());
    assert_eq!(rejected.diagnostics[0].path, "/commands/reproduction");
    let result = resolver
      .handle_query(
        &context,
        ResolveFactoryPresetQuery {
          project_id: project,
          selection: selection.clone(),
        },
      )
      .await
      .unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(store.mutation_evidence_counts().await, before);
    assert!(result.input.is_none());
    let draft = result.flow.unwrap();
    let flow_only = resolver
      .handle_query(
        &context,
        ResolveFactoryPresetQuery {
          project_id: project,
          selection: FactoryPresetResolutionRequest {
            flow_only: true,
            configuration_id: None,
            configuration: None,
            repository: None,
            ..selection.clone()
          },
        },
      )
      .await
      .unwrap();
    assert!(flow_only.diagnostics.is_empty(), "{:?}", flow_only.diagnostics);
    let mut editable = flow_only.flow.unwrap();
    assert_eq!(editable, draft);
    assert!(editable.root.code_sources.as_ref().is_some_and(BTreeMap::is_empty));
    assert!(
      editable
        .root
        .nodes
        .iter()
        .all(|node| node.code() == Some(&FlowCodeBinding::None))
    );
    assert!(flow_only.configuration.is_none() && flow_only.input.is_none());
    assert_eq!(store.mutation_evidence_counts().await, before);
    // Feature delivery needs only the Tester-authored baseline/candidate commands.
    // Missing reproduction must retain a stop route for unresolved defects.
    let mut without_reproduction = selection.clone();
    without_reproduction.commands.remove(&key("reproduction"));
    let feature_delivery = resolver
      .handle_query(
        &context,
        ResolveFactoryPresetQuery {
          project_id: project,
          selection: without_reproduction,
        },
      )
      .await
      .unwrap();
    assert!(
      feature_delivery.diagnostics.is_empty(),
      "{:?}",
      feature_delivery.diagnostics
    );
    let feature_delivery = feature_delivery.flow.unwrap();
    let entry = feature_delivery
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("reproduction-needed"))
      .unwrap();
    let schema = feature_delivery
      .data_schemas
      .iter()
      .find(|schema| Some(schema.reference()) == entry.input_schema())
      .unwrap();
    let gate = FlowGateProgram::from_node(entry).unwrap();
    for (kind, reproducibility, expected) in [
      ("feature_request", "not_applicable", "bypass"),
      ("defect", "unknown", "check"),
      ("defect", "needs_input", "needs_input"),
    ] {
      let payload = FlowPayload::new(
        schema,
        serde_json::json!({
          "work_kind": kind, "reproducibility": reproducibility, "triage_accepted": true,
        }),
      )
      .unwrap();
      assert_eq!(gate.select(&payload).unwrap(), key(expected));
    }
    assert!(
      !feature_delivery
        .root
        .nodes
        .iter()
        .any(|node| node.key() == &key("reproduction"))
    );
    assert!(
      feature_delivery
        .root
        .transitions
        .iter()
        .any(|route| route.predecessor() == &key("reproduction-needed")
          && route.outcome() == &key("check")
          && route.target() == &FlowTransitionTarget::Node(key("review-reproduction")))
    );
    assert!(
      feature_delivery
        .root
        .transitions
        .iter()
        .any(|route| route.predecessor() == &key("reproduction-needed")
          && route.outcome() == &key("bypass")
          && route.target() == &FlowTransitionTarget::Node(key("requirements_needed")))
    );
    assert_eq!(store.mutation_evidence_counts().await, before);
    assert!(
      draft
        .root
        .nodes
        .iter()
        .filter(|node| node.kind() == FlowNodeKind::Reasoning)
        .all(|node| node.task().is_some())
    );
    assert_eq!(
      draft.root.name.as_ref().map(FactoryText::as_str),
      Some("Ticket delivery")
    );
    let configuration = result.configuration.unwrap();
    assert!(!configuration.enabled);
    let pinned = configuration.flow.clone().unwrap();
    assert_eq!(pinned.closure.root().id(), flow_id);
    assert_eq!(draft.accepted_predecessor, pinned.accepted_predecessor);
    let root = pinned.closure.definition(pinned.closure.root()).unwrap();
    assert_eq!(draft.root.nodes, root.nodes());
    assert!(
      draft
        .root
        .nodes
        .iter()
        .any(|node| node.key().as_str() == "implementation"
          && node.build_bindings().all(|build| build.capture_deliverables.is_some()))
    );

    // An inline configuration can introduce a new definition without calling Flow publication first.
    let mut nodes = root.nodes().to_vec();
    let publisher = nodes
      .iter_mut()
      .find(|node| node.key() == &key("publish_pull_request"))
      .unwrap();
    let mut wire = serde_json::to_value(&*publisher).unwrap();
    let parameters = wire["action"]["parameters"].as_object_mut().unwrap();
    parameters.remove("valid_until");
    parameters.remove("review_valid_until");
    parameters.remove("review_record");
    *publisher = serde_json::from_value(wire).unwrap();
    let inline = FlowDefinition::new(FlowDefinitionInput {
      id: FlowDefinitionId::generate(),
      version: FlowDefinitionVersion::INITIAL,
      input_schema: root.input_schema().cloned(),
      entry: root.entry().clone(),
      nodes,
      transitions: root.transitions().to_vec(),
      terminals: root.terminals().to_vec(),
      context_projections: root.context_projections().to_vec(),
      data_projections: root.data_projections().to_vec(),
      execution: root.execution().clone(),
    })
    .unwrap();
    let mut inline_flow = pinned.clone();
    inline_flow.closure = PinnedFlowDefinitionClosure::new(inline.reference(), vec![inline]).unwrap();
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let configuration_validation = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryConfigurationHandlers::with_policy(store.clone(), policy)),
    );
    let mut inline_configuration = configuration;
    inline_configuration.flow = Some(inline_flow);
    let result = configuration_validation
      .handle_query(
        &context,
        ValidateFactoryConfigurationQuery {
          expected_current_version: None,
          id: FactoryConfigurationId::generate(),
          project_id: project,
          definition_digest: FactoryDigest::from_bytes([80; 32]),
          draft: inline_configuration,
        },
      )
      .await;
    let rejected_inline_expiry = matches!(
      result, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report)))
        if report.errors[0].field == "/action/parameters/valid_until"
    );

    // The same publication owner also serves a draft assembled in Add pipeline.
    editable.root.name = Some(FactoryText::new("Project delivery").unwrap());
    let validation = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(PublicationChoices::for_publication(installed.clone()).with_predecessor(predecessor.clone())),
        Arc::new(TrustedNetworkManagementPolicy),
      )),
    );
    let bad_receipt = FlowDataSchema::new(
      key("bad-publication-receipt"),
      key("v1"),
      FlowValueSchema::String {
        min_bytes: 1,
        max_bytes: 64,
      },
    )
    .unwrap();
    let mut target = installed.candidate_publications()[0].clone();
    target.target = ImmutableReference::new(key("wrong-receipt"), key("v1"), FactoryDigest::from_bytes([45; 32]));
    target.outcome = FlowOutcomeDefinition::new(
      key("published"),
      FlowOutcomeKind::Success,
      bad_receipt.reference().clone(),
    );
    target.receipt_schema = Some(bad_receipt.clone());
    let receipt_validation = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(
          PublicationChoices::for_publication(installed.clone().with_candidate_publication(target.clone()).unwrap())
            .with_predecessor(predecessor.clone()),
        ),
        Arc::new(TrustedNetworkManagementPolicy),
      )),
    );
    let mut rejected = Vec::new();
    if rejected_inline_expiry {
      rejected.push("inline-missing-expiry");
    }
    for (case, field) in [
      ("target", "/action/target"),
      ("context", "/context_binding"),
      ("candidate", "/context_binding"),
      ("card", "/outcomes/issue_presentation"),
      ("failure-format", "/outcomes"),
      ("expiry-path", "/action/parameters/valid_until"),
      ("expiry-out-of-range", "/action/parameters/valid_until"),
      ("expiry-literal", "/action/parameters/valid_until"),
      ("expiry-input-literal", "/action/parameters/valid_until"),
      ("expiry-gate-literal", "/action/parameters/review_record"),
      ("missing-validation-expiry", "/action/parameters/valid_until"),
      ("missing-review-proof", "/action/parameters/review_record"),
      ("review-proof-type", "/action/parameters/review_record"),
      ("review-record-literal", "/action/parameters/review_record"),
      ("review-record-implementation", "/action/parameters/review_record"),
      ("metadata-type", "/action/parameters/review_metadata"),
      ("receipt-format", "/outcomes"),
    ] {
      let mut draft = editable.clone();
      let edited = if case == "expiry-gate-literal" {
        "code_review_gate"
      } else {
        "publish_pull_request"
      };
      let node = draft
        .root
        .nodes
        .iter_mut()
        .find(|node| node.key() == &key(edited))
        .unwrap();
      let mut wire = serde_json::to_value(&*node).unwrap();
      match case {
        "target" => wire["action"]["parameters"]["target"]["identity"] = serde_json::json!("missing-target"),
        "context" => {
          wire.as_object_mut().unwrap().remove("context_binding");
        }
        "candidate" => wire["context_binding"]["candidate_revision"] = serde_json::Value::Null,
        "expiry-path" => {
          wire["action"]["parameters"]["valid_until"]["value"]["path"] = serde_json::json!("/valid_untill")
        }
        "expiry-out-of-range" => {
          wire["action"]["parameters"]["valid_until"] = serde_json::json!({"value":{"mapping":"constant","value":-1}})
        }
        "expiry-literal" => {
          wire["action"]["parameters"]["valid_until"] =
            serde_json::json!({"value":{"mapping":"constant","value":2000000000000_i64}})
        }
        "expiry-input-literal" => {
          wire["input_binding"]["mapping"]["value"]["fields"]["valid_until"] =
            serde_json::json!({"mapping":"constant","value":2000000000000_i64})
        }
        "expiry-gate-literal" => {
          wire["input_binding"]["mapping"]["value"] = serde_json::json!({"mapping":"object","fields":{
            "request":{"mapping":"pointer","path":"/observation/request"},
            "review":{"mapping":"pointer","path":"/observation/review"},
            "report":{"mapping":"pointer","path":"/observation/report"},
            "expected_input":{"mapping":"pointer","path":"/observation/expected_input"},
            "fresh_until":{"mapping":"constant","value":2000000000000_i64}
          }})
        }
        "missing-validation-expiry" | "missing-review-proof" => {
          wire["action"]["parameters"]
            .as_object_mut()
            .unwrap()
            .remove(if case == "missing-validation-expiry" {
              "valid_until"
            } else {
              "review_record"
            });
        }
        "review-record-literal" => {
          wire["action"]["parameters"]["review_record"] =
            serde_json::json!({"value":{"mapping":"constant","value":"a".repeat(64)}});
        }
        "review-record-implementation" => {
          wire["input_binding"]["sources"]["review_record"] = serde_json::json!({"source":"record","node":"implementation","outcome":"observed","view":"metadata","path":"/record_digest"});
        }
        "review-proof-type" => {
          wire["action"]["parameters"]["review_record"]["value"]["path"] = serde_json::json!("/metadata/title")
        }
        "metadata-type" => {
          wire["action"]["parameters"]["review_metadata"]["value"]["path"] = serde_json::json!("/valid_until")
        }
        "receipt-format" => {
          wire["action"]["parameters"]["target"] = serde_json::to_value(&target.target).unwrap();
          let published = wire["outcomes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|outcome| outcome["key"] == "published")
            .unwrap();
          *published = serde_json::to_value(&target.outcome).unwrap();
          let terminal = draft
            .root
            .terminals
            .iter_mut()
            .find(|terminal| terminal.key() == &key("delivered_for_review"))
            .unwrap();
          *terminal = FlowTerminalDefinition::new(terminal.key().clone(), bad_receipt.reference().clone());
          draft.data_schemas.push(bad_receipt.clone());
        }
        "failure-format" => {
          let text = FlowDataSchema::new(
            key("invalid-failure-format"),
            key("v1"),
            FlowValueSchema::String {
              min_bytes: 0,
              max_bytes: 128,
            },
          )
          .unwrap();
          for failure in wire["outcomes"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .filter(|outcome| outcome["kind"] == "failure")
          {
            failure["schema"] = serde_json::to_value(text.reference()).unwrap();
          }
          let terminal = draft
            .root
            .terminals
            .iter_mut()
            .find(|terminal| terminal.key() == &key("publication_blocked"))
            .unwrap();
          *terminal = FlowTerminalDefinition::new(terminal.key().clone(), text.reference().clone());
          draft.data_schemas.push(text);
        }
        _ => {
          let mut unrelated = serde_json::to_value(node.outcome(&key("published")).unwrap()).unwrap();
          unrelated["key"] = serde_json::json!("unrelated");
          unrelated["issue_presentation"] = serde_json::json!({"kind":"publication_v1"});
          wire["outcomes"].as_array_mut().unwrap().push(unrelated);
          let terminal = draft
            .root
            .transitions
            .iter()
            .find(|route| route.predecessor() == &key("publish_pull_request") && route.outcome() == &key("published"))
            .unwrap()
            .target()
            .clone();
          draft.root.transitions.push(FlowTransition::new(
            key("publish_pull_request"),
            key("unrelated"),
            terminal,
          ));
        }
      }
      *node = serde_json::from_value(wire).unwrap();
      let handler = if case == "receipt-format" {
        &receipt_validation
      } else {
        &validation
      };
      let result = handler
        .handle_query(
          &context,
          ValidateFactoryFlowDefinitionQuery {
            expected_current_version: None,
            id: flow_id,
            project_id: project,
            draft,
          },
        )
        .await;
      if matches!(result, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report))) if report.errors[0].field == field)
      {
        rejected.push(case);
      }
    }
    assert_eq!(
      rejected,
      [
        "inline-missing-expiry",
        "target",
        "context",
        "candidate",
        "card",
        "failure-format",
        "expiry-path",
        "expiry-out-of-range",
        "expiry-literal",
        "expiry-input-literal",
        "expiry-gate-literal",
        "missing-validation-expiry",
        "missing-review-proof",
        "review-proof-type",
        "review-record-literal",
        "review-record-implementation",
        "metadata-type",
        "receipt-format"
      ],
      "ordinary authoring must validate the installed publisher and its inputs"
    );
    let mut legacy_draft = editable.clone();
    let mut legacy = installed.candidate_publications()[0].clone();
    let FlowValueSchema::Object { mut fields } = legacy.receipt_schema.take().unwrap().shape().clone() else {
      unreachable!("the configured receipt is an object");
    };
    fields.insert(
      key("changeset_digest"),
      FlowFieldSchema::required(FlowValueSchema::Enum {
        values: vec![serde_json::json!(FactoryDigest::from_bytes([7; 32]))],
      }),
    );
    let legacy_receipt =
      FlowDataSchema::new(key("legacy-receipt"), key("v1"), FlowValueSchema::Object { fields }).unwrap();
    let node = legacy_draft
      .root
      .nodes
      .iter_mut()
      .find(|node| node.key() == &key("publish_pull_request"))
      .unwrap();
    let mut wire = serde_json::to_value(&*node).unwrap();
    let published = wire["outcomes"]
      .as_array_mut()
      .unwrap()
      .iter_mut()
      .find(|outcome| outcome["key"] == "published")
      .unwrap();
    published["schema"] = serde_json::json!(legacy_receipt.reference());
    legacy.outcome = serde_json::from_value(published.clone()).unwrap();
    *node = serde_json::from_value(wire.clone()).unwrap();
    let terminal = legacy_draft
      .root
      .terminals
      .iter_mut()
      .find(|terminal| terminal.key() == &key("delivered_for_review"))
      .unwrap();
    *terminal = FlowTerminalDefinition::new(terminal.key().clone(), legacy_receipt.reference().clone());
    legacy_draft.data_schemas.push(legacy_receipt);
    let legacy_validation = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(
          PublicationChoices::for_publication(base_choices.with_candidate_publication(legacy).unwrap())
            .with_predecessor(predecessor.clone()),
        ),
        Arc::new(TrustedNetworkManagementPolicy),
      )),
    );
    let validate_legacy = |draft| {
      legacy_validation.handle_query(
        &context,
        ValidateFactoryFlowDefinitionQuery {
          expected_current_version: None,
          id: flow_id,
          project_id: project,
          draft,
        },
      )
    };
    for include_checks in [false, true] {
      let mut draft = legacy_draft.clone();
      wire["action"]["parameters"]["include_verified_checks"] = serde_json::json!(include_checks);
      let publisher = draft
        .root
        .nodes
        .iter_mut()
        .find(|node| node.key() == &key("publish_pull_request"))
        .unwrap();
      *publisher = serde_json::from_value(wire.clone()).unwrap();
      validate_legacy(draft.clone())
        .await
        .expect("a legacy target can use a qualified verifier with either checkbox setting");
      let mut unqualified = wire.clone();
      unqualified["action"]["parameters"]["valid_until"] =
        serde_json::json!({"value":{"mapping":"constant","value":2000000000000_i64}});
      *draft
        .root
        .nodes
        .iter_mut()
        .find(|node| node.key() == &key("publish_pull_request"))
        .unwrap() = serde_json::from_value(unqualified).unwrap();
      let result = validate_legacy(draft).await;
      assert!(
        matches!(
          result, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report)))
            if report.errors[0].field == "/action/parameters/valid_until"
        ),
        "a literal deadline cannot qualify a verifier regardless of the checkbox"
      );
    }
    // A historical installation can retain a receipt pinned to one exact changeset.
    let parameters = wire["action"]["parameters"].as_object_mut().unwrap();
    parameters.remove("review_record");
    parameters.remove("include_verified_checks");
    let legacy_publisher = legacy_draft
      .root
      .nodes
      .iter()
      .position(|node| node.key() == &key("publish_pull_request"))
      .unwrap();
    legacy_draft.root.nodes[legacy_publisher] = serde_json::from_value(wire.clone()).unwrap();
    validate_legacy(legacy_draft.clone())
      .await
      .expect("legacy publication-only targets accept their exact receipt schema");
    wire["action"]["parameters"]["review_valid_until"] =
      serde_json::json!({"value":{"mapping":"constant","value":2000000000000_i64}});
    legacy_draft.root.nodes[legacy_publisher] = serde_json::from_value(wire).unwrap();
    assert!(
      matches!(
        validate_legacy(legacy_draft).await,
        Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report)))
          if report.errors[0].field == "/action/parameters/review_valid_until"
      ),
      "an explicit review deadline on a legacy target must come from an accepted review"
    );
    let gate_key = key("reproduction-needed");
    let gate = editable
      .root
      .nodes
      .iter_mut()
      .find(|node| node.key() == &gate_key)
      .unwrap();
    let mut gate_wire = serde_json::to_value(&*gate).unwrap();
    gate_wire["budget"]["max_elapsed_millis"] = serde_json::json!(37_000);
    *gate = serde_json::from_value(gate_wire).unwrap();
    let expected_nodes = editable.root.nodes.clone();
    let commands = AuthorizedCommandHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(PublicationChoices::for_publication(installed).with_predecessor(predecessor)),
        Arc::new(TrustedNetworkManagementPolicy),
      )),
    );
    let published = commands
      .handle_command(
        &context,
        CreateFactoryFlowDefinitionCommand {
          project_id: project,
          id: flow_id,
          draft: editable,
          idempotency_key: "edited-delivery".parse().unwrap(),
          published_at,
        },
      )
      .await
      .unwrap();
    let saved = &published.publication.flow;
    let saved_root = saved.closure.definition(saved.closure.root()).unwrap();
    assert_eq!(saved_root.name().map(FactoryText::as_str), Some("Project delivery"));
    assert_eq!(saved_root.nodes(), expected_nodes);
    assert_eq!(
      saved_root.node(&gate_key).unwrap().budget().max_elapsed_millis(),
      37_000
    );
    assert_eq!(root.node(&gate_key).unwrap().budget().max_elapsed_millis(), 1_000);
    assert_eq!(saved_root.transitions(), root.transitions());
    assert_eq!(saved.accepted_predecessor, pinned.accepted_predecessor);
    for published in [&pinned, saved] {
      assert_delivery_entry(published);
    }
  });
}

fn assert_delivery_entry(flow: &FactoryFlowConfiguration) {
  let fixture = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let run = FlowRun::root(&fixture.admission.run, flow.closure.root()).unwrap();
  let cycle = WorkflowCycle::initial(&run).unwrap();
  let admitted = AdmittedFlow::new(
    flow.closure.clone(),
    flow.limits.clone(),
    run.clone(),
    cycle.clone(),
    FactoryWipLimits::new(1, 1).unwrap(),
  )
  .unwrap()
  .with_data_schemas(flow.data_schemas.clone())
  .unwrap();
  let work = &fixture.admission.work;
  let root = flow.closure.definition(flow.closure.root()).unwrap();
  let entry = root.node(root.entry()).unwrap();
  let schema = admitted.data_schema(entry.input_schema().unwrap()).unwrap();
  let predecessor = admitted
    .data_schema(entry.input_binding().unwrap().incoming_schemas().next().unwrap())
    .unwrap();
  let triage = serde_json::json!({
    "assessment":{"priority_assessment":30,"work_kind":"feature_request","severity":"advisory",
      "size":"small","component":"server","risk":"low","dependencies":[],"recommended_route":"requirements",
      "reproducibility":"not_applicable"},
    "admission_priority":20,"admission_risk":"low","accepted":true,"evidence":"absent",
    "conclusion":"A small feature within Project scope.","decision":"eligible","duplicate_coverage":"complete",
  });
  let incoming = FlowIncomingData::new(work, &admitted, FlowPayload::new(predecessor, triage).unwrap()).unwrap();
  let input = FlowNodeInput::prepare(FlowInputPreparation {
    work,
    admitted: &admitted,
    flow: &run,
    cycle: &cycle,
    node: root.entry().clone(),
    schema,
    history: FlowRuntimeHistory {
      flow_runs: std::slice::from_ref(&run),
      cycles: std::slice::from_ref(&cycle),
      attempts: &[],
      completions: &[],
      stops: &[],
    },
    records: &[],
    inputs: &[],
    incoming: Some(&incoming),
  })
  .unwrap();
  assert_eq!(
    input.payload().value(),
    &serde_json::json!({
      "work_kind":"feature_request","reproducibility":"not_applicable","triage_accepted":true
    })
  );
  assert_eq!(
    FlowGateProgram::from_node(entry)
      .unwrap()
      .select_at(input.payload(), Timestamp::from_unix_millis(10).unwrap())
      .unwrap(),
    key("bypass"),
  );
}

struct Prerequisites {
  repository: PublishedRepository,
  flow: PublishedFactoryFlowDefinition,
}
#[async_trait::async_trait]
impl ManagementQueryUseCase<GetRepositoryQuery> for Prerequisites {
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    query: GetRepositoryQuery,
  ) -> Result<RepositoryProjection, ApplicationError> {
    assert_eq!(
      (query.repository_id, query.version),
      (self.repository.id, self.repository.version)
    );
    Ok(self.repository.clone().into())
  }
}
#[async_trait::async_trait]
impl ManagementQueryUseCase<GetFactoryFlowDefinitionQuery> for Prerequisites {
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _: &ManagementRequestContext,
    _: &ManagementAuthorizationGrant,
    query: GetFactoryFlowDefinitionQuery,
  ) -> Result<PublishedFactoryFlowDefinition, ApplicationError> {
    let reference = self.flow.flow.closure.root();
    assert_eq!((query.id, query.version), (reference.id(), Some(reference.version())));
    Ok(self.flow.clone())
  }
}

#[test]
fn native_observation_command_is_selectable_with_its_exact_report_and_evidence() {
  run_ready(async {
    use crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation;
    let contract = probe_observation_contract();
    let report = contract.report_schema().unwrap();
    let (_, admitted, mut command) = command_fixture_with_observation(Some(contract));
    let audit_schema = FlowDataSchema::new(key("test.audit"), key("v1"), FlowValueSchema::Boolean).unwrap();
    let audit = EvidenceRequirement::new(
      key("test.audit"),
      EvidenceOutputKind::Report,
      audit_schema.reference().clone(),
      command.executor.clone(),
      command.plugin.clone(),
    );
    command.outputs.push(audit.clone());
    let project = command.build_configuration.project_id();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let choices = FactoryConfigurationChoices::try_new(FactoryConfigurationChoiceEntries {
      references: [
        ("a-operator-label", command.executor.clone()),
        (command.executor.identity().as_str(), command.executor.clone()),
        ("plugin", command.plugin.clone()),
        ("command", command.identity.clone()),
      ]
      .into_iter()
      .map(|(alias, reference)| FactoryReferenceChoice {
        alias: key(alias),
        kind: FactoryChoiceKind::NodeCapability,
        reference,
      })
      .collect(),
      build_configurations: vec![(key("check"), command.build_configuration.clone())],
    })
    .unwrap()
    .with_choice_metadata(
      FactoryChoiceKind::NodeCapability,
      key("a-operator-label"),
      FactoryChoiceMetadata {
        node_kinds: vec![FlowNodeKind::BuildCommand],
        command_output: Some(audit_schema.clone()),
        ..Default::default()
      },
    )
    .unwrap()
    .with_choice_metadata(
      FactoryChoiceKind::NodeCapability,
      command.executor.identity().clone(),
      FactoryChoiceMetadata {
        node_kinds: vec![FlowNodeKind::BuildCommand],
        ..Default::default()
      },
    )
    .unwrap()
    .with_build_pipeline_contract(command.pipeline_contract())
    .unwrap();
    store.seed_project(project).unwrap();
    store.enable_project(project, choices.clone()).unwrap();
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let result = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryRoleProfileHandlers::with_policy(store, policy)),
    )
    .handle_query(&context, GetFactoryAuthoringCapabilitiesQuery { project_id: project })
    .await
    .unwrap();
    assert_eq!(result.commands.len(), 1, "selectable installed observation");
    let exposed = serde_json::to_value(&result.commands[0]).unwrap();
    assert_eq!(
      exposed["execution"]["task_digest"],
      serde_json::to_value(command.task_digest()).unwrap()
    );
    assert_eq!(exposed["output_definition"], serde_json::to_value(report).unwrap());
    assert_eq!(exposed["evidence"], serde_json::to_value([audit]).unwrap());
    assert!(!exposed.to_string().contains(&command.input_destination));

    let definition = admitted.closure().definition(admitted.closure().root()).unwrap();
    let mut root = serde_json::to_value(definition).unwrap();
    root.as_object_mut().unwrap().remove("reference");
    root["nodes"][0]["build"]["task_digest"] = exposed["execution"]["task_digest"].clone();
    root["nodes"][0]["build"]["evidence"] = exposed["evidence"].clone();
    let mut exact = FactoryFlowDefinitionDraft {
      execution_defaults: Default::default(),
      schema_slots: Default::default(),
      accepted_predecessor: None,
      issue_snapshot: None,
      root: serde_json::from_value(root.clone()).unwrap(),
      limits: admitted.limits().clone(),
      data_schemas: admitted.data_schemas().to_vec(),
      pools: Default::default(),
    };
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let queries = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(PublicationChoices::for_publication(choices.clone())),
        policy,
      )),
    );
    let validate = |draft| ValidateFactoryFlowDefinitionQuery {
      expected_current_version: None,
      id: FlowDefinitionId::generate(),
      project_id: project,
      draft,
    };
    let missing = queries.handle_query(&context, validate(exact.clone())).await;
    assert!(
      matches!(missing, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report))) if report.errors[0].field == "/data_schemas"),
      "a secondary report must have an exact schema before publishing the Flow"
    );
    exact.data_schemas.push(audit_schema);
    queries.handle_query(&context, validate(exact.clone())).await.unwrap();
    let mut swapped = root.clone();
    swapped["nodes"][0]["build"]["result_output"] = serde_json::json!("test.audit");
    swapped["nodes"][0]["build"]["result_output_kind"] = serde_json::json!("report");
    swapped["nodes"][0]["build"]["evidence"] = serde_json::to_value([&command.outputs[0]]).unwrap();
    let outcome = queries
      .handle_query(
        &context,
        validate(FactoryFlowDefinitionDraft {
          root: serde_json::from_value(swapped).unwrap(),
          ..exact.clone()
        }),
      )
      .await;
    assert!(
      matches!(outcome, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report))) if report.errors[0].field == "/build"),
      "the verified observation report must remain the primary result"
    );
    root["nodes"][0]["build"]["evidence"] = serde_json::json!([]);
    let incomplete = FactoryFlowDefinitionDraft {
      root: serde_json::from_value(root).unwrap(),
      ..exact.clone()
    };
    let outcome = queries.handle_query(&context, validate(incomplete)).await;
    assert!(
      matches!(outcome, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report))) if report.errors[0].field == "/build"),
      "a selected native command must keep all installed evidence outputs"
    );

    let mut competing = command.pipeline_contract();
    competing.command.as_mut().unwrap().task_digest = FactoryDigest::from_bytes([91; 32]);
    let both_commands = choices.clone().with_build_pipeline_contract(competing).unwrap();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, both_commands.clone()).unwrap();
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let options = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryRoleProfileHandlers::with_policy(store, policy.clone())),
    )
    .handle_query(&context, GetFactoryAuthoringCapabilitiesQuery { project_id: project })
    .await
    .unwrap();
    let outcome = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(PublicationChoices::for_publication(both_commands)),
        policy,
      )),
    )
    .handle_query(&context, validate(exact.clone()))
    .await;
    assert_eq!(
      (options.commands.len(), outcome.is_ok()),
      (2, true),
      "both installed commands must remain selectable and the exact task digest must validate"
    );

    let mut role_only = command.pipeline_contract();
    role_only.command = None;
    role_only.compilation = Some(FactoryBuildCompilationContract {
      capture_commit_style: None,
      permissions: None,
      capture_write_paths: None,
      scoped_validation: false,
      evidence: vec![],
      task_digest: command.task_digest(),
      role_profiles: true,
      requires_task_context: false,
      result_output: command.outputs[0].kind().clone(),
      result_output_kind: EvidenceOutputKind::Report,
      mcp_result_tool: None,
    });
    let role_only = FactoryConfigurationChoices::try_new(choices.entries())
      .unwrap()
      .with_build_pipeline_contract(role_only)
      .unwrap();
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let outcome = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryFlowDefinitionHandlers::new(
        Arc::new(PublicationChoices::for_publication(role_only)),
        policy,
      )),
    )
    .handle_query(&context, validate(exact))
    .await;
    assert!(
      matches!(outcome, Err(ManagementHandlerError::Application(ApplicationError::FactoryValidation(report))) if report.errors[0].field == "/build"),
      "a role-only Build must not be accepted as a command"
    );
  });
}
#[test]
fn authoring_exposes_only_installed_scoped_validation_profiles() {
  run_ready(async {
    let project = octacity_server_domain::ProjectId::from_uuid(uuid::Uuid::new_v4()).unwrap();
    let (installed, _) = crate::factory::execution::factory_test_support::installed_role_execution_choices(project);
    let mut contract = installed.build_pipeline_contracts()[0].clone();
    contract.compilation.as_mut().unwrap().scoped_validation = true;
    let expected = contract.model_or_tool.clone();
    let expected_build = contract.build_configuration.clone();
    let choices = FactoryConfigurationChoices::try_new(installed.entries())
      .unwrap()
      .with_build_pipeline_contract(contract)
      .unwrap();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, choices).unwrap();
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let result = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryRoleProfileHandlers::with_policy(store, policy)),
    )
    .handle_query(&context, GetFactoryAuthoringCapabilitiesQuery { project_id: project })
    .await
    .unwrap();
    let result = serde_json::to_value(result).unwrap();
    assert_eq!(result["scoped_validation_profiles"], serde_json::json!([expected]));
    assert_eq!(
      result["scoped_validation_executions"][0]["build_configuration"],
      serde_json::json!(expected_build)
    );
    assert_eq!(
      result["scoped_validation_executions"][0]["model_or_tool"],
      serde_json::json!(expected)
    );
  });
}

#[test]
fn delivery_discovery_offers_issue_snapshot_v2_without_a_required_producer() {
  run_ready(async {
    let project = ProjectId::generate();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let presets = AuthorizedQueryHandler::new(policy.clone(), Arc::new(FactoryPresetHandlers::new(store, policy)))
      .handle_query(
        &context,
        ListFactoryPresetsQuery {
          page: CurrentDefinitionPageInput::try_new(project, None, 100).unwrap(),
        },
      )
      .await
      .unwrap();
    let delivery = presets
      .items
      .iter()
      .find(|p| p.reference.identity() == &key("ticket-delivery") && p.reference.version() == &key("v2"))
      .unwrap();
    assert_eq!(
      delivery.reference.version(),
      &key("v2"),
      "discovery must include the Issue-based release"
    );
    let parameters = serde_json::to_value(&delivery.parameters).unwrap();
    assert!(
      parameters
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["path"] == "/issue_snapshot" && p["kind"] == "issue_snapshot" && p["required"] == true)
    );
    assert!(!delivery.parameters.iter().any(|p| p.path == "/accepted_predecessor"));
    let editor = serde_json::to_value(&delivery.editor).unwrap();
    assert_eq!(
      editor["issue_snapshot_fields"]["work_kind"],
      serde_json::json!({"kind":"type"})
    );
    assert_eq!(
      editor["issue_snapshot_fields"]["priority"],
      serde_json::json!({"kind":"priority"})
    );
    assert_eq!(
      editor["issue_snapshot_fields"]["risk"],
      serde_json::json!({"kind":"property","id":"risk"})
    );
  });
}

#[test]
fn preset_discovery_retains_versions_with_lossless_pagination() {
  run_ready(async {
    let project = ProjectId::generate();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let queries = AuthorizedQueryHandler::new(policy.clone(), Arc::new(FactoryPresetHandlers::new(store, policy)));
    let page = |after, limit| ListFactoryPresetsQuery {
      page: CurrentDefinitionPageInput::try_new(project, after, limit).unwrap(),
    };
    let expected = [
      ("ticket-delivery", "v1"),
      ("ticket-delivery", "v2"),
      ("ticket-delivery", "v3"),
      ("ticket-delivery", "v4"),
      ("ticket-delivery", "v5"),
      ("ticket-delivery", "v6"),
      ("ticket-delivery", "v7"),
      ("ticket-delivery", "v8"),
      ("ticket-delivery", "v9"),
      ("ticket-delivery", "v10"),
      ("ticket-delivery", "v11"),
      ("ticket-delivery", "v12"),
      ("ticket-delivery", "v13"),
      ("ticket-delivery", "v14"),
      ("ticket-delivery", "v15"),
      ("ticket-delivery", "v16"),
      ("ticket-delivery", "v17"),
      ("triage", "v4"),
      ("triage", "v5"),
    ];
    let all = queries.handle_query(&context, page(None, 100)).await.unwrap();
    let versions = all
      .items
      .iter()
      .map(|item| (item.reference.identity().as_str(), item.reference.version().as_str()))
      .collect::<Vec<_>>();
    assert_eq!(versions, expected);
    let mut after = None;
    for (position, (identity, version)) in expected.iter().enumerate() {
      let next = queries.handle_query(&context, page(after, 1)).await.unwrap();
      assert_eq!(next.items.len(), 1);
      let reference = &next.items[0].reference;
      assert_eq!(
        (reference.identity().as_str(), reference.version().as_str()),
        (*identity, *version)
      );
      after = next.next_cursor;
      assert_eq!(
        after.is_some(),
        position + 1 < expected.len(),
        "version cursors must progress"
      );
    }
    let legacy = queries
      .handle_query(&context, page(Some(key("ticket-delivery")), 100))
      .await
      .unwrap();
    assert_eq!(
      legacy
        .items
        .iter()
        .map(|item| (item.reference.identity().as_str(), item.reference.version().as_str()))
        .collect::<Vec<_>>(),
      [("triage", "v4"), ("triage", "v5")],
      "legacy identity cursors still advance beyond that identity and retain both versions"
    );
  });
}
