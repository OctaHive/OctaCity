//! Public authoring queries over installed metadata and the ordinary role store.
use crate::*;
use octacity_server_domain::{ProjectId, Timestamp};
use octacity_server_factory::*;
use octacity_server_store::{
  IdempotencyKey,
  testing::{InMemoryFactoryConfigurationStore, MutationEvidenceProbe, role_profile_contract_intent},
};
use std::sync::Arc;

#[test]
fn one_reusable_profile_resolves_two_explicit_step_modes_without_changing_the_profile() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture_for_modes(true, false, false, None, true).await;
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let before = fixture.store.mutation_evidence_counts().await;
    let author = queries
      .handle_query(&context(), fixture.query.clone())
      .await
      .unwrap()
      .build
      .unwrap();
    let mut query = fixture.query;
    query.capability = "analyze-checks".parse().unwrap();
    let analysis = queries
      .handle_query(&context(), query)
      .await
      .unwrap()
      .build
      .expect("the same profile selects the other installed execution mode");
    assert_ne!(author.build_configuration, analysis.build_configuration);
    assert_ne!(author.task_digest, analysis.task_digest);
    assert_eq!(author.tool, analysis.tool);
    assert_eq!(author.model_or_tool, analysis.model_or_tool);
    assert_eq!(
      author
        .execution_permissions
        .as_ref()
        .unwrap()
        .tools()
        .cloned()
        .collect::<Vec<_>>(),
      vec![mode_tool("prepare-checks")]
    );
    assert_eq!(
      analysis
        .execution_permissions
        .as_ref()
        .unwrap()
        .tools()
        .cloned()
        .collect::<Vec<_>>(),
      vec![mode_tool("analyze-checks")]
    );
    assert_eq!(fixture.store.mutation_evidence_counts().await, before);
  });
}
fn mode_tool(name: &str) -> ImmutableReference {
  ImmutableReference::new(
    name.parse().unwrap(),
    "v1".parse().unwrap(),
    FactoryDigest::from_bytes([54; 32]),
  )
}

#[test]
fn a_static_build_compiler_is_not_a_role_profile_execution_choice() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let BindingFixture {
      store, handlers, query, ..
    } = fixture(false, false).await;
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let queries = AuthorizedQueryHandler::new(policy, handlers);
    let before = store.mutation_evidence_counts().await;
    let resolved = queries.handle_query(&context(), query).await.unwrap();
    assert!(
      resolved.build.is_none(),
      "a compiler that ignores Role/Profile instructions cannot execute the selected agent"
    );
    assert_eq!(
      resolved.incompatibility,
      Some(FactoryExecutionBindingProblem::BuildUnavailable)
    );
    assert_eq!(store.mutation_evidence_counts().await, before);
  });
}
#[test]
fn selecting_an_agent_with_mcp_keeps_the_manually_authored_result_contract() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture(true, true).await;
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let resolved = queries.handle_query(&context(), fixture.query).await.unwrap();
    let binding = resolved.build.expect("the MCP-enabled agent is selectable");
    assert_eq!(binding.result_tool(), &binding.tool);
  });
}

#[test]
fn selecting_a_test_author_keeps_its_installed_inventory_evidence() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture_with_evidence(true, false, true).await;
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let binding = queries
      .handle_query(&context(), fixture.query)
      .await
      .unwrap()
      .build
      .expect("the test author is selectable");
    assert_eq!(binding.evidence.len(), 1);
    assert_eq!(binding.evidence[0].kind().as_str(), "protected_inventory");
    assert_eq!(binding.evidence[0].tool(), &binding.tool);
  });
}

#[test]
fn selecting_a_coder_keeps_the_installed_capture_write_scope() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture_with_outputs(
      true,
      false,
      false,
      Some(vec![FactoryRepositoryPath::new("public").unwrap()]),
    )
    .await;
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let binding = queries
      .handle_query(&context(), fixture.query)
      .await
      .unwrap()
      .build
      .expect("the installed Coding profile is selectable");
    assert_eq!(
      binding.capture_write_paths,
      Some(vec![FactoryRepositoryPath::new("public").unwrap()])
    );
  });
}

#[test]
fn installed_logical_contract_is_preserved_by_public_agent_binding_discovery() {
  use octacity_server_store::FactoryConfigurationStore as _;
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture(true, false).await;
    let octacity_server_store::FactoryConfigurationAvailability::Available(choices) = fixture
      .store
      .factory_configuration_availability(fixture.query.project_id)
      .await
      .unwrap()
    else {
      panic!("installed")
    };
    let mut compiler = choices.build_pipeline_contracts()[0].clone();
    let native = compiler.compilation.as_mut().unwrap();
    native.permissions = Some(FactoryPermissionSet::deny_all());
    let logical = FactoryExecutionContract::new(
      "ordinary-agent".parse().unwrap(),
      std::num::NonZeroU16::new(1).unwrap(),
      FactoryExecutionContractDefinition {
        input: FlowDataSchema::new(
          "native-input".parse().unwrap(),
          "v1".parse().unwrap(),
          FlowValueSchema::Boolean,
        )
        .unwrap(),
        outputs: vec![EvidenceRequirement::new(
          native.result_output.clone(),
          native.result_output_kind,
          compiler.model_or_tool.clone(),
          compiler.tool.clone(),
          compiler.plugin.clone(),
        )],
        capabilities: vec![],
        permissions: FactoryPermissionSet::deny_all(),
      },
    )
    .unwrap();
    compiler.execution_contract = Some(logical.clone());
    fixture
      .store
      .enable_project(
        fixture.query.project_id,
        FactoryConfigurationChoices::try_new(choices.entries())
          .unwrap()
          .with_role_profile_capability(
            fixture.query.capability.clone(),
            choices.role_profile_capabilities()[&fixture.query.capability].clone(),
          )
          .unwrap()
          .with_build_pipeline_contract(compiler.clone())
          .unwrap(),
      )
      .unwrap();
    let before = fixture.store.mutation_evidence_counts().await;
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let binding = queries
      .handle_query(&context(), fixture.query.clone())
      .await
      .unwrap()
      .build
      .unwrap();
    assert_eq!(
      binding.execution_contract.as_ref(),
      Some(logical.reference()),
      "Console must publish the logical requirement instead of silently pinning the guest Build"
    );
    assert_eq!(fixture.store.mutation_evidence_counts().await, before);
    let original = binding;
    compiler.build_configuration = BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      fixture.query.project_id,
      FactoryDigest::from_bytes([92; 32]),
    );
    compiler.compilation.as_mut().unwrap().task_digest = FactoryDigest::from_bytes([93; 32]);
    let mut entries = choices.entries();
    entries.build_configurations.push((
      "compatible-worker".parse().unwrap(),
      compiler.build_configuration.clone(),
    ));
    let mut capability = choices.role_profile_capabilities()[&fixture.query.capability].clone();
    capability.ceiling.build_configuration = compiler.build_configuration.clone();
    fixture
      .store
      .enable_project(
        fixture.query.project_id,
        FactoryConfigurationChoices::try_new(entries)
          .unwrap()
          .with_role_profile_capability(fixture.query.capability.clone(), capability)
          .unwrap()
          .with_build_pipeline_contract(compiler.clone())
          .unwrap(),
      )
      .unwrap();
    let resolved = queries
      .handle_query(&context(), fixture.query.clone())
      .await
      .unwrap()
      .build
      .expect("an unchanged published agent must use the compatible installed worker");
    assert_eq!(resolved.execution_contract, original.execution_contract);
    assert_eq!(resolved.build_configuration, compiler.build_configuration);
    assert_ne!(resolved.task_digest, original.task_digest);
    let page = queries
      .handle_query(
        &context(),
        ListFactoryRoleProfileCapabilitiesQuery {
          page: CurrentDefinitionPageInput::try_new(compiler.build_configuration.project_id(), None, 10).unwrap(),
        },
      )
      .await
      .unwrap();
    assert_eq!(
      serde_json::to_value(page).unwrap()["items"][0]["execution_contract"],
      serde_json::to_value(logical.reference()).unwrap(),
      "public discovery must distinguish contract changes from image rebuilds"
    );
    let retained = queries
      .handle_query(
        &context(),
        GetFactoryRoleProfileQuery {
          project_id: fixture.query.project_id,
          id: fixture.query.profile.id,
          version: Some(fixture.query.profile.version),
        },
      )
      .await
      .unwrap();
    let reviewed = queries
      .handle_query(
        &context(),
        ValidateFactoryRoleProfileQuery {
          project_id: fixture.query.project_id,
          id: fixture.query.profile.id,
          role: retained.role().clone(),
          capability: fixture.query.capability,
          definition: retained.definition().clone(),
        },
      )
      .await
      .unwrap();
    assert_eq!(
      reviewed.incompatibility, None,
      "unchanged agent settings must validate against their current logical implementation"
    );
    assert_eq!(
      reviewed.profile.unwrap(),
      retained,
      "validation preserves the exact original Profile bytes"
    );

    assert_eq!(
      fixture.store.mutation_evidence_counts().await,
      before,
      "discovery never republishes the agent"
    );
  });
}

#[test]
fn public_agent_binding_chooses_the_current_executable_on_the_same_build_without_losing_retained_selection() {
  use octacity_server_store::FactoryConfigurationStore as _;
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture(true, false).await;
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let profile = queries
      .handle_query(
        &context(),
        GetFactoryRoleProfileQuery {
          project_id: fixture.query.project_id,
          id: fixture.query.profile.id,
          version: Some(fixture.query.profile.version),
        },
      )
      .await
      .unwrap();
    let original = queries
      .handle_query(&context(), fixture.query.clone())
      .await
      .unwrap()
      .build
      .unwrap();
    let octacity_server_store::FactoryConfigurationAvailability::Available(choices) = fixture
      .store
      .factory_configuration_availability(fixture.query.project_id)
      .await
      .unwrap()
    else {
      panic!("installed")
    };
    let retained = choices.build_pipeline_contracts()[0].clone();
    let mut current = retained.clone();
    current.tool = ImmutableReference::new(
      current.tool.identity().clone(),
      current.tool.version().clone(),
      FactoryDigest::from_bytes([98; 32]),
    );
    current.compilation.as_mut().unwrap().task_digest = FactoryDigest::from_bytes([99; 32]);
    current.compilation.as_mut().unwrap().permissions = Some(FactoryPermissionSet::deny_all());
    let native = current.compilation.as_ref().unwrap();
    let logical = FactoryExecutionContract::for_implementation(
      "ordinary-agent".parse().unwrap(),
      std::num::NonZeroU16::new(1).unwrap(),
      FactoryExecutionContractDefinition {
        input: FlowDataSchema::new(
          "native-input".parse().unwrap(),
          "v1".parse().unwrap(),
          FlowValueSchema::Boolean,
        )
        .unwrap(),
        outputs: vec![EvidenceRequirement::new(
          native.result_output.clone(),
          native.result_output_kind,
          current.model_or_tool.clone(),
          current.tool.clone(),
          current.plugin.clone(),
        )],
        capabilities: vec![],
        permissions: FactoryPermissionSet::deny_all(),
      },
      &current.tool,
    )
    .unwrap();
    current.execution_contract = Some(logical.clone());
    let mut entries = choices.entries();
    entries.references.push(FactoryReferenceChoice {
      kind: FactoryChoiceKind::NodeCapability,
      alias: "retained-executable".parse().unwrap(),
      reference: retained.tool.clone(),
    });
    entries
      .references
      .iter_mut()
      .filter(|entry| entry.alias == fixture.query.capability)
      .for_each(|entry| entry.reference = current.tool.clone());
    let mut capability = choices.role_profile_capabilities()[&fixture.query.capability].clone();
    capability.ceiling.toolchain.executable = current.tool.clone();
    let permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
      executables: vec![current.tool.clone()],
      commands: profile
        .definition()
        .permissions
        .commands()
        .map(|command| CommandPermission::try_new(current.tool.clone(), command.arguments().to_vec()).unwrap())
        .collect(),
      ..Default::default()
    })
    .unwrap();
    capability.ceiling.permissions = permissions.clone();
    capability.local_permissions = LocalPermissionCeiling::fully_enforced(permissions);
    assert_eq!(
      capability.validate_for_implementation(&profile, &current),
      Ok(()),
      "the retained Profile is compatible with the current native implementation"
    );
    let installed = FactoryConfigurationChoices::try_new(entries)
      .unwrap()
      .with_role_profile_capability(fixture.query.capability.clone(), capability)
      .unwrap()
      .with_build_pipeline_contract(retained.clone())
      .unwrap()
      .with_build_pipeline_contract(current.clone())
      .unwrap();
    assert!(
      installed.supports_build_binding(&original),
      "the original admitted selection remains available"
    );
    fixture
      .store
      .enable_project(fixture.query.project_id, installed)
      .unwrap();
    let before = fixture.store.mutation_evidence_counts().await;
    let result = queries.handle_query(&context(), fixture.query.clone()).await.unwrap();
    assert_eq!(
      result.incompatibility, None,
      "retention must not compete with the capability's current executable"
    );
    let binding = result.build.unwrap();
    assert_eq!(binding.build_configuration, original.build_configuration);
    assert_eq!(binding.tool, current.tool);
    assert_ne!(binding.tool, original.tool);
    assert_eq!(binding.execution_contract.as_ref(), Some(logical.reference()));
    let unchanged = queries
      .handle_query(
        &context(),
        GetFactoryRoleProfileQuery {
          project_id: fixture.query.project_id,
          id: fixture.query.profile.id,
          version: Some(fixture.query.profile.version),
        },
      )
      .await
      .unwrap();
    assert_eq!(unchanged, profile);
    assert_eq!(fixture.store.mutation_evidence_counts().await, before);
  });
}

#[test]
fn command_discovery_advertises_current_logical_execution_without_offering_retained_workers() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let project = ProjectId::generate();
    let base = crate::factory::execution::factory_test_support::installed_command_execution_choices(project);
    let mut previous = base.build_pipeline_contracts()[0].clone();
    previous.compilation.as_mut().unwrap().permissions = Some(FactoryPermissionSet::deny_all());
    let mut current = previous.clone();
    current.build_configuration = BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      project,
      FactoryDigest::from_bytes([94; 32]),
    );
    current.compilation.as_mut().unwrap().task_digest = FactoryDigest::from_bytes([95; 32]);
    let compiler = current.compilation.as_ref().unwrap();
    let logical = FactoryExecutionContract::new(
      "ordinary-command".parse().unwrap(),
      std::num::NonZeroU16::new(1).unwrap(),
      FactoryExecutionContractDefinition {
        input: FlowDataSchema::new(
          "command-input".parse().unwrap(),
          "v1".parse().unwrap(),
          FlowValueSchema::Boolean,
        )
        .unwrap(),
        outputs: vec![EvidenceRequirement::new(
          compiler.result_output.clone(),
          compiler.result_output_kind,
          current.model_or_tool.clone(),
          current.tool.clone(),
          current.plugin.clone(),
        )],
        capabilities: vec![],
        permissions: FactoryPermissionSet::deny_all(),
      },
    )
    .unwrap();
    current.execution_contract = Some(logical.clone());
    let mut entries = base.entries();
    entries
      .build_configurations
      .push(("current-worker".parse().unwrap(), current.build_configuration.clone()));
    let choices = FactoryConfigurationChoices::try_new(entries)
      .unwrap()
      .with_choice_metadata(
        FactoryChoiceKind::NodeCapability,
        "dependency-1".parse().unwrap(),
        FactoryChoiceMetadata {
          node_kinds: vec![FlowNodeKind::BuildCommand],
          ..Default::default()
        },
      )
      .unwrap()
      .with_build_pipeline_contract(previous.clone())
      .unwrap()
      .with_build_pipeline_contract(current)
      .unwrap()
      .with_retained_execution_implementation(previous.selection())
      .unwrap();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, choices).unwrap();
    let handlers = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryRoleProfileHandlers::new(store)),
    );
    let result = handlers
      .handle_query(&context(), GetFactoryAuthoringCapabilitiesQuery { project_id: project })
      .await
      .unwrap();
    let encoded = serde_json::to_value(result).unwrap();
    assert_eq!(
      encoded["commands"].as_array().unwrap().len(),
      1,
      "retention must not offer a stale worker to new drafts"
    );
    assert_eq!(
      encoded["commands"][0]["execution"]["execution_contract"],
      serde_json::to_value(logical.reference()).unwrap()
    );
  });
}

fn context() -> ManagementRequestContext {
  ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap())
}

struct BindingFixture {
  store: Arc<InMemoryFactoryConfigurationStore>,
  handlers: Arc<FactoryRoleProfileHandlers<InMemoryFactoryConfigurationStore>>,
  query: ResolveFactoryExecutionBindingQuery,
  role: FactoryRoleRef,
}
async fn fixture(role_compiler: bool, with_mcp: bool) -> BindingFixture {
  fixture_with_evidence(role_compiler, with_mcp, false).await
}

async fn fixture_with_evidence(role_compiler: bool, with_mcp: bool, with_evidence: bool) -> BindingFixture {
  fixture_with_outputs(role_compiler, with_mcp, with_evidence, None).await
}
async fn fixture_with_outputs(
  role_compiler: bool,
  with_mcp: bool,
  with_evidence: bool,
  capture_write_paths: Option<Vec<FactoryRepositoryPath>>,
) -> BindingFixture {
  fixture_for_modes(role_compiler, with_mcp, with_evidence, capture_write_paths, false).await
}
async fn fixture_for_modes(
  role_compiler: bool,
  with_mcp: bool,
  with_evidence: bool,
  capture_write_paths: Option<Vec<FactoryRepositoryPath>>,
  reusable: bool,
) -> BindingFixture {
  let project = ProjectId::generate();
  let store = Arc::new(InMemoryFactoryConfigurationStore::new());
  store.seed_project(project).unwrap();
  let (installed, mut definition) =
    crate::factory::execution::factory_test_support::installed_role_execution_choices(project);
  let mut compiler = installed.build_pipeline_contracts()[0].clone();
  compiler.compilation.as_mut().unwrap().role_profiles = role_compiler;
  compiler.compilation.as_mut().unwrap().capture_write_paths = capture_write_paths;
  if with_evidence {
    compiler
      .compilation
      .as_mut()
      .unwrap()
      .evidence
      .push(EvidenceRequirement::new(
        "protected_inventory".parse().unwrap(),
        EvidenceOutputKind::Artifact,
        compiler.tool.clone(),
        compiler.tool.clone(),
        compiler.plugin.clone(),
      ));
  }
  let alias = FactoryKey::new("dependency-1").unwrap();
  let mut entries = installed.entries();
  if reusable {
    definition.execution_binding = FactoryRoleExecutionBinding::Step;
    for name in ["prepare-checks", "analyze-checks"] {
      entries.references.push(FactoryReferenceChoice {
        kind: FactoryChoiceKind::NodeCapability,
        alias: format!("{name}-tool").parse().unwrap(),
        reference: mode_tool(name),
      });
    }
    definition.permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
      tools: vec![mode_tool("prepare-checks"), mode_tool("analyze-checks")],
      ..Default::default()
    })
    .unwrap();
    compiler.compilation.as_mut().unwrap().permissions = Some(
      FactoryPermissionSet::try_new(FactoryPermissionDraft {
        tools: vec![mode_tool("prepare-checks")],
        ..Default::default()
      })
      .unwrap(),
    );
  }
  if with_mcp {
    definition.execution.mcp_servers.insert(
      "issues".parse().unwrap(),
      FactoryRoleMcpBinding {
        configuration: definition.skills.values().next().unwrap().clone(),
        integration: None,
      },
    );
    let verifier = factory_mcp_evidence_verifier();
    entries.references.push(FactoryReferenceChoice {
      kind: FactoryChoiceKind::NodeCapability,
      alias: verifier.identity().clone(),
      reference: verifier.clone(),
    });
    compiler.compilation.as_mut().unwrap().mcp_result_tool = Some(verifier);
  }
  let mut capability = installed.role_profile_capabilities()[&alias].clone();
  capability.ceiling = definition.clone();
  if reusable {
    capability.local_permissions = LocalPermissionCeiling::fully_enforced(definition.permissions.clone());
  }
  let alternate = reusable.then(|| {
    let mut alternate = compiler.clone();
    alternate.build_configuration = BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      project,
      FactoryDigest::from_bytes([52; 32]),
    );
    alternate.compilation.as_mut().unwrap().task_digest = FactoryDigest::from_bytes([53; 32]);
    alternate.compilation.as_mut().unwrap().permissions = Some(
      FactoryPermissionSet::try_new(FactoryPermissionDraft {
        tools: vec![mode_tool("analyze-checks")],
        ..Default::default()
      })
      .unwrap(),
    );
    let alias: FactoryKey = "analyze-checks".parse().unwrap();
    entries
      .build_configurations
      .push((alias.clone(), alternate.build_configuration.clone()));
    entries.references.push(FactoryReferenceChoice {
      kind: FactoryChoiceKind::NodeCapability,
      alias: alias.clone(),
      reference: alternate.tool.clone(),
    });
    (alias, alternate)
  });
  let mut choices = FactoryConfigurationChoices::try_new(entries)
    .unwrap()
    .with_role_profile_capability(alias.clone(), capability.clone())
    .unwrap()
    .with_build_pipeline_contract(compiler)
    .unwrap();
  if let Some((alias, alternate)) = alternate {
    capability.ceiling.build_configuration = alternate.build_configuration.clone();
    capability.ceiling.credential_purpose = FactoryCredentialPurpose::Evaluator;
    choices = choices
      .with_role_profile_capability(alias, capability)
      .unwrap()
      .with_build_pipeline_contract(alternate)
      .unwrap();
  }
  if !role_compiler {
    choices = choices
      .with_choice_metadata(
        FactoryChoiceKind::NodeCapability,
        alias.clone(),
        FactoryChoiceMetadata {
          node_kinds: vec![FlowNodeKind::BuildCommand],
          ..Default::default()
        },
      )
      .unwrap();
  }
  store.enable_project(project, choices).unwrap();
  let handlers = Arc::new(FactoryRoleProfileHandlers::new(store.clone()));
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let commands = AuthorizedCommandHandler::new(policy.clone(), handlers.clone());
  let mut intent = role_profile_contract_intent(project);
  intent.profiles.truncate(1);
  intent.profiles[0].definition = definition;
  let publication = commands
    .handle_command(
      &context(),
      PublishFactoryRoleProfilesCommand {
        intent,
        idempotency_key: IdempotencyKey::new("first-agent").unwrap(),
        published_at: Timestamp::from_unix_millis(1).unwrap(),
      },
    )
    .await
    .unwrap();

  BindingFixture {
    store,
    handlers,
    role: publication.role.unwrap().reference().clone(),
    query: ResolveFactoryExecutionBindingQuery {
      project_id: project,
      profile: publication.profiles[0].reference().clone(),
      capability: alias,
      result_outcome: FactoryKey::new("observed").unwrap(),
    },
  }
}

#[test]
fn a_deleted_agent_cannot_supply_a_new_execution_binding_from_its_retained_profile() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let fixture = fixture(true, false).await;
    let commands = AuthorizedCommandHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers.clone());
    commands
      .handle_command(
        &context(),
        DeleteFactoryRoleCommand {
          request: octacity_server_store::DeleteFactoryRole {
            project_id: fixture.query.project_id,
            id: fixture.role.id,
            expected_current_version: fixture.role.version,
            idempotency_key: IdempotencyKey::new("delete-agent").unwrap(),
            deleted_at: Timestamp::from_unix_millis(2).unwrap(),
          },
        },
      )
      .await
      .unwrap();
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), fixture.handlers);
    let before = fixture.store.mutation_evidence_counts().await;
    let resolved = queries.handle_query(&context(), fixture.query).await.unwrap();
    assert!(
      resolved.build.is_none(),
      "retained historical content must not restore deleted agent eligibility"
    );
    assert_eq!(
      resolved.incompatibility,
      Some(FactoryExecutionBindingProblem::ProfileIncompatible)
    );
    assert_eq!(fixture.store.mutation_evidence_counts().await, before);
  });
}

#[test]
fn installed_command_authoring_exposes_exact_compiler_facts_without_a_saved_flow_or_agent_assignment() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let project = ProjectId::generate();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store
      .enable_project(
        project,
        crate::factory::execution::factory_test_support::installed_command_execution_choices(project),
      )
      .unwrap();
    let handlers = Arc::new(FactoryRoleProfileHandlers::new(store.clone()));
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), handlers);
    let before = store.mutation_evidence_counts().await;
    let result = queries
      .handle_query(&context(), GetFactoryAuthoringCapabilitiesQuery { project_id: project })
      .await
      .unwrap();
    let body = serde_json::to_value(result).unwrap();
    assert_eq!(
      body["commands"].as_array().map(Vec::len),
      Some(1),
      "a declared installed command must not depend on an existing Flow"
    );
    assert_eq!(body["commands"][0]["alias"], "build");
    assert_eq!(body["commands"][0]["execution"]["task_digest"], "49".repeat(32));
    assert_eq!(body["commands"][0]["execution"]["result_output"], "result");
    assert_eq!(body["commands"][0]["execution"]["result_output_kind"], "report");
    assert!(
      body["commands"][0]["execution"].get("result_outcome").is_none(),
      "routing remains an explicit Flow choice"
    );
    assert_eq!(store.mutation_evidence_counts().await, before);
  });
}

#[test]
fn installed_reasoning_command_is_discoverable_for_manual_authoring() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let project = ProjectId::generate();
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    let choices = crate::factory::execution::factory_test_support::installed_command_execution_choices(project)
      .with_choice_metadata(
        FactoryChoiceKind::NodeCapability,
        "dependency-1".parse().unwrap(),
        FactoryChoiceMetadata {
          node_kinds: vec![FlowNodeKind::Reasoning],
          ..Default::default()
        },
      )
      .unwrap();
    store.enable_project(project, choices).unwrap();
    let handlers = Arc::new(FactoryRoleProfileHandlers::new(store));
    let queries = AuthorizedQueryHandler::new(Arc::new(TrustedNetworkManagementPolicy), handlers);
    let result = queries
      .handle_query(&context(), GetFactoryAuthoringCapabilitiesQuery { project_id: project })
      .await
      .unwrap();
    let body = serde_json::to_value(result).unwrap();
    assert_eq!(body["commands"][0]["node_kind"], "reasoning");
  });
}

struct HiddenCommandChoices;
#[async_trait::async_trait]
impl ManagementAuthorizationPolicy for HiddenCommandChoices {
  async fn authorize(
    &self,
    _: &ManagementRequestContext,
    _: ManagementAction,
    resource: &ManagementResource,
  ) -> Result<ManagementAuthorizationGrant, ManagementAuthorizationDenial> {
    Ok(ManagementAuthorizationGrant::new(
      if resource.kind() == ManagementResourceKind::FactoryChoice {
        ManagementVisibility::none()
      } else {
        ManagementVisibility::all()
      },
    ))
  }
}

#[test]
fn command_discovery_keeps_builtin_gates_but_discloses_no_hidden_compiler_or_profile_commands() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for role_compiler in [false, true] {
      let fixture = fixture(role_compiler, false).await;
      let policy: Arc<dyn ManagementAuthorizationPolicy> = if role_compiler {
        Arc::new(TrustedNetworkManagementPolicy)
      } else {
        Arc::new(HiddenCommandChoices)
      };
      let handlers = Arc::new(FactoryRoleProfileHandlers::with_policy(
        fixture.store.clone(),
        policy.clone(),
      ));
      let queries = AuthorizedQueryHandler::new(policy, handlers);
      let before = fixture.store.mutation_evidence_counts().await;
      let result = queries
        .handle_query(
          &context(),
          GetFactoryAuthoringCapabilitiesQuery {
            project_id: fixture.query.project_id,
          },
        )
        .await
        .unwrap();
      let body = serde_json::to_value(result).unwrap();
      assert_eq!(body["commands"], serde_json::json!([]));
      assert_eq!(body["deterministic_gate"]["parameter_contract"], "declarative_gate_v1");
      assert!(!body.to_string().contains("--approved-private-argument"));
      assert_eq!(fixture.store.mutation_evidence_counts().await, before);
    }
  });
}

#[test]
fn retained_project_runtime_settings_survive_a_qualified_executable_rebuild_without_mutation() {
  let project = ProjectId::generate();
  let (base, definition) = crate::factory::execution::factory_test_support::installed_role_execution_choices(project);
  let alias: FactoryKey = "dependency-1".parse().unwrap();
  let settings = FactoryRuntimeSettings::new(
    project,
    alias.clone(),
    FactoryRuntimeSettingsVersion::INITIAL,
    FactoryRuntimeSettingsDefinition {
      toolchain: definition.toolchain.clone(),
      mcp_servers: Default::default(),
      integrations: Default::default(),
      permissions: definition.permissions.clone(),
    },
  )
  .unwrap();
  let before = serde_json::to_value(&settings).unwrap();
  let mut native = base.build_pipeline_contracts()[0].clone();
  native.tool = ImmutableReference::new(
    native.tool.identity().clone(),
    "v2".parse().unwrap(),
    FactoryDigest::from_bytes([98; 32]),
  );
  let permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    executables: vec![native.tool.clone()],
    commands: definition
      .permissions
      .commands()
      .map(|command| CommandPermission::try_new(native.tool.clone(), command.arguments().to_vec()).unwrap())
      .collect(),
    ..Default::default()
  })
  .unwrap();
  native.compilation.as_mut().unwrap().permissions = Some(permissions.clone());
  native.execution_contract = Some(
    FactoryExecutionContract::for_implementation(
      "project-runtime".parse().unwrap(),
      std::num::NonZeroU16::new(1).unwrap(),
      FactoryExecutionContractDefinition {
        input: FlowDataSchema::new(
          "native-parameters".parse().unwrap(),
          "v1".parse().unwrap(),
          FlowValueSchema::Boolean,
        )
        .unwrap(),
        outputs: vec![EvidenceRequirement::new(
          "result".parse().unwrap(),
          EvidenceOutputKind::Report,
          native.model_or_tool.clone(),
          native.tool.clone(),
          native.plugin.clone(),
        )],
        capabilities: vec![],
        permissions: permissions.clone(),
      },
      &native.tool,
    )
    .unwrap(),
  );
  let mut entries = base.entries();
  entries
    .references
    .iter_mut()
    .filter(|entry| entry.alias == alias)
    .for_each(|entry| entry.reference = native.tool.clone());
  let mut capability = base.role_profile_capabilities()[&alias].clone();
  capability.ceiling.toolchain.executable = native.tool.clone();
  capability.ceiling.permissions = permissions.clone();
  capability.local_permissions = LocalPermissionCeiling::fully_enforced(permissions.clone());
  let installed = FactoryConfigurationChoices::try_new(entries)
    .unwrap()
    .with_role_profile_capability(alias.clone(), capability)
    .unwrap()
    .with_build_pipeline_contract(native)
    .unwrap();
  let configured = installed.with_runtime_settings(&settings).unwrap();
  let current = configured
    .role_profile_capabilities()
    .get(&alias)
    .expect("Project settings must not hide the compatible current executable");
  assert_eq!(
    current.ceiling.permissions, permissions,
    "project only the already reviewed executable grant and argv"
  );
  assert_eq!(
    serde_json::to_value(settings).unwrap(),
    before,
    "never rewrite the retained Project settings version"
  );
}
