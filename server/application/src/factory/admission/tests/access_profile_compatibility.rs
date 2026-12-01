//! Admission must explain an immutable access ceiling before accepting execution.
use super::*;
use octacity_server_factory::*;
use octacity_server_store::*;

#[test]
fn configuration_validation_explains_the_access_conflict_before_publication() {
  run_ready(async {
    let (configuration, access) = fixture();
    let project = configuration.reference().project_id();
    let flow = configuration.flow();
    let choices = configuration_choices(
      flow,
      configuration.admission_policy().legacy().unwrap().clone(),
      configuration.permission_ceiling().legacy().unwrap().clone(),
    );
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, choices).unwrap();
    store
      .seed_factory_configuration_version(PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      })
      .unwrap();
    let mut policies = launch_policies(project, true, true);
    policies.access_profile = access;
    let owner = Arc::new(ExactPolicies(policies.clone(), vec![]));
    store
      .seed_factory_configuration_policies(configuration.reference(), policies)
      .unwrap();
    let handlers = crate::FactoryConfigurationHandlers::new(store.clone()).with_project_policies(owner.clone());
    let before = store.mutation_evidence_counts().await;
    let result = crate::ManagementQueryUseCase::execute_management_query(
      &handlers,
      &context(),
      &ManagementAuthorizationGrant::new(ManagementVisibility::all()),
      crate::ValidateFactoryConfigurationQuery {
        expected_current_version: None,
        id: configuration.reference().id(),
        project_id: project,
        definition_digest: digest(21),
        draft: FactoryConfigurationDraft {
          flow: Some(flow.clone()),
          admission_policy: FactoryPolicySelection::Project {
            project_policy: owner.0.launch_policy.reference().clone(),
          },
          permission_ceiling: FactoryPolicySelection::Project {
            project_policy: owner.0.access_profile.reference().clone(),
          },
          wip_limits: configuration.wip_limits(),
          hard_budget: configuration.hard_budget(),
          enabled: true,
        },
      },
    )
    .await;
    let Err(crate::ApplicationError::FactoryValidation(report)) = result else {
      panic!("expected an actionable conflict: {result:?}");
    };
    assert_eq!(report.errors[0].code, "access_profile_conflict");
    assert_eq!(
      report.errors[0].access_conflict.as_ref().unwrap().category,
      FactoryExecutionPermissionCategory::Plugins
    );
    assert_eq!(store.mutation_evidence_counts().await, before);
  });
}

#[test]
fn configuration_size_is_checked_after_resolving_legacy_policy_mappings() {
  run_ready(async {
    let (base, _) = fixture();
    let project = base.reference().project_id();
    let id = base.reference().id();
    let reference = |character: &str, hash| {
      let long = key(&character.repeat(128));
      ImmutableReference::new(long.clone(), long, digest(hash))
    };
    let launch = reference("l", 21);
    let access = reference("a", 22);
    let choices = configuration_choices(base.flow(), launch.clone(), access.clone());
    let mut policies = launch_policies(project, true, true);
    policies.access_profile = FactoryAccessProfile::publish(
      FactoryAccessProfileId::generate(),
      project,
      FactoryAccessProfileDefinition {
        name: FactoryText::new("Delivery").unwrap(),
        permissions: base.flow().limits.permissions().clone(),
      },
    )
    .unwrap();
    let launch_pin = policies.launch_policy.reference().clone();
    let access_pin = policies.access_profile.reference().clone();
    let owner = Arc::new(ExactPolicies(
      policies,
      vec![
        FactoryLegacyPolicyMapping {
          project_id: project,
          legacy: FactoryLegacyPolicyReference::Launch(launch),
          target: FactoryProjectPolicyRef::Launch(launch_pin.clone()),
        },
        FactoryLegacyPolicyMapping {
          project_id: project,
          legacy: FactoryLegacyPolicyReference::Access(access),
          target: FactoryProjectPolicyRef::Access(access_pin.clone()),
        },
      ],
    ));
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, choices.clone()).unwrap();
    let handlers = crate::FactoryConfigurationHandlers::new(store).with_project_policies(owner);
    let schema = |index, bytes| {
      FlowDataSchema::new(
        key(&format!("zz-size-{index:02}")),
        key("v1"),
        FlowValueSchema::Enum {
          values: vec![serde_json::Value::String("x".repeat(bytes))],
        },
      )
      .unwrap()
    };
    let mut flow = base.flow().clone();
    flow.data_schemas.extend((0..17).map(|index| schema(index, 60_000)));
    flow.data_schemas.push(schema(17, 1));
    flow
      .data_schemas
      .sort_by(|left, right| left.reference().cmp(right.reference()));
    let mut draft = FactoryConfigurationDraft {
      flow: Some(flow),
      admission_policy: FactoryPolicySelection::Project {
        project_policy: launch_pin,
      },
      permission_ceiling: FactoryPolicySelection::Project {
        project_policy: access_pin,
      },
      wip_limits: base.wip_limits(),
      hard_budget: base.hard_budget(),
      enabled: true,
    };
    let publish = |draft| {
      FactoryConfiguration::publish(
        id,
        FactoryConfigurationVersion::INITIAL,
        project,
        digest(25),
        draft,
        &choices,
      )
      .unwrap()
    };
    let initial = serde_json::to_vec(&publish(draft.clone())).unwrap().len();
    *draft.flow.as_mut().unwrap().data_schemas.last_mut().unwrap() = schema(17, 1_048_500 - initial + 1);
    let expected = publish(draft.clone());
    assert_eq!(serde_json::to_vec(&expected).unwrap().len(), 1_048_500);
    draft.admission_policy = key("launch").into();
    draft.permission_ceiling = key("access").into();
    let validated = crate::ManagementQueryUseCase::execute_management_query(
      &handlers,
      &context(),
      &ManagementAuthorizationGrant::new(ManagementVisibility::all()),
      crate::ValidateFactoryConfigurationQuery {
        expected_current_version: None,
        id,
        project_id: project,
        definition_digest: digest(25),
        draft,
      },
    )
    .await
    .unwrap();
    assert_eq!(validated.configuration, expected);
  });
}

fn configuration_choices(
  flow: &FactoryFlowConfiguration,
  launch: ImmutableReference,
  access: ImmutableReference,
) -> FactoryConfigurationChoices {
  let binding = flow.closure.definitions()[0].nodes()[0].build().unwrap();
  FactoryConfigurationChoices::try_new(FactoryConfigurationChoiceEntries {
    references: vec![
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::AdmissionPolicy,
        alias: key("launch"),
        reference: launch,
      },
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::PermissionCeiling,
        alias: key("access"),
        reference: access,
      },
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::NodeCapability,
        alias: key("plugin"),
        reference: binding.plugin.clone(),
      },
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::NodeCapability,
        alias: key("tool"),
        reference: binding.tool.clone(),
      },
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::NodeCapability,
        alias: key("model"),
        reference: binding.model_or_tool.clone(),
      },
    ],
    build_configurations: vec![(key("build"), binding.build_configuration.clone())],
  })
  .unwrap()
  .with_choice_metadata(
    FactoryChoiceKind::PermissionCeiling,
    key("access"),
    FactoryChoiceMetadata {
      permission_declarations: Some(flow.limits.permissions().clone()),
      ..Default::default()
    },
  )
  .unwrap()
}

pub(crate) fn fixture() -> (FactoryConfiguration, FactoryAccessProfile) {
  let previous = octacity_server_store::testing::factory_node_journal_contract_fixture();
  let flow = &previous.admission.flow;
  let root = flow.closure().definition(flow.closure().root()).unwrap();
  let selected = root.nodes()[0].build().unwrap();
  let grants = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![selected.plugin.clone()],
    executables: vec![selected.tool.clone()],
    ..Default::default()
  })
  .unwrap();
  let mut node = serde_json::to_value(&root.nodes()[0]).unwrap();
  node["permissions"] = serde_json::to_value(&grants).unwrap();
  node["build"]["execution_contract"] = serde_json::Value::Null;
  let definition = FlowDefinition::new(FlowDefinitionInput {
    id: root.reference().id(),
    version: root.reference().version(),
    input_schema: root.input_schema().cloned(),
    entry: root.entry().clone(),
    nodes: vec![serde_json::from_value(node).unwrap()],
    transitions: root.transitions().to_vec(),
    terminals: root.terminals().to_vec(),
    context_projections: vec![],
    data_projections: vec![],
    execution: FlowExecutionPolicy::new(root.execution().budget(), grants.clone(), 1).unwrap(),
  })
  .unwrap();
  let configured = FactoryFlowConfiguration::new(
    PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
    FlowAdmissionLimits::product_defaults(4, flow.limits().budget(), grants.clone()).unwrap(),
    flow.data_schemas().to_vec(),
    Default::default(),
  )
  .unwrap();
  let project = previous.admission.work.subject().project_id();
  let configuration = configuration_with_flow(project, FactoryConfigurationId::generate(), Some(configured));
  let mut denied = serde_json::to_value(grants).unwrap();
  denied["plugins"] = serde_json::json!([]);
  let access = FactoryAccessProfile::publish(
    FactoryAccessProfileId::generate(),
    project,
    FactoryAccessProfileDefinition {
      name: FactoryText::new("Delivery").unwrap(),
      permissions: serde_json::from_value(denied).unwrap(),
    },
  )
  .unwrap();
  (configuration, access)
}

#[test]
fn admission_rejects_the_pinned_access_conflict_without_creating_a_run() {
  run_ready(async {
    let (configuration, access) = fixture();
    let project = configuration.reference().project_id();
    let repository = repository(
      project,
      RepositoryId::generate(),
      Some(SourceReference::new("refs/heads/main").unwrap()),
    );
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.seed_repository_version(repository.clone()).unwrap();
    store
      .seed_factory_configuration_version(PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      })
      .unwrap();
    let mut policies = launch_policies(project, true, true);
    policies.access_profile = access.clone();
    store
      .seed_factory_configuration_policies(configuration.reference(), policies)
      .unwrap();
    let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()));
    let before = store.mutation_evidence_counts().await;
    let error = admit(
      &handlers,
      command(project, configuration.reference().id(), repository.id),
    )
    .await
    .unwrap_err();
    let crate::ApplicationError::FactoryValidation(report) = error else {
      panic!("expected actionable access diagnostic: {error:?}")
    };
    let wire = serde_json::to_value(report).unwrap();
    assert_eq!(wire["errors"][0]["code"], "access_profile_conflict");
    assert_eq!(wire["errors"][0]["field"], "/permission_ceiling");
    assert_eq!(
      wire["errors"][0]["access_conflict"]["profile"],
      serde_json::to_value(access.reference()).unwrap()
    );
    assert_eq!(wire["errors"][0]["access_conflict"]["category"], "plugins");
    assert_eq!(store.mutation_evidence_counts().await, before);
  });
}

#[test]
fn admission_reports_one_actionable_conflict_for_profile_candidates() {
  run_ready(async {
    let (base, _) = fixture();
    let grants = base.flow().limits.permissions().clone();
    let (old, _, _) = octacity_server_store::testing::factory_profile_selection_permission_contract_fixture(
      grants.clone(),
      |profile| profile.permissions = grants.clone(),
    );
    let project = old.work.subject().project_id();
    let mut entries = octacity_server_store::testing::factory_profile_selection_capabilities(&old.flow).entries();
    entries.references.extend([
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::AdmissionPolicy,
        alias: key("launch"),
        reference: exact("launch", 21),
      },
      FactoryReferenceChoice {
        kind: FactoryChoiceKind::PermissionCeiling,
        alias: key("access"),
        reference: exact("access", 22),
      },
    ]);
    let capabilities = octacity_server_store::testing::factory_profile_selection_capabilities(&old.flow);
    let mut choices = FactoryConfigurationChoices::try_new(entries).unwrap();
    for (alias, cap) in capabilities.role_profile_capabilities() {
      choices = choices
        .with_role_profile_capability(alias.clone(), cap.clone())
        .unwrap();
    }
    let configuration = FactoryConfiguration::publish(
      FactoryConfigurationId::generate(),
      FactoryConfigurationVersion::INITIAL,
      project,
      digest(20),
      FactoryConfigurationDraft {
        flow: Some(
          FactoryFlowConfiguration::new(
            old.flow.closure().clone(),
            old.flow.limits().clone(),
            old.flow.data_schemas().to_vec(),
            Default::default(),
          )
          .unwrap(),
        ),
        admission_policy: key("launch").into(),
        permission_ceiling: key("access").into(),
        hard_budget: old.flow.limits().budget(),
        wip_limits: FactoryWipLimits::new(2, 4).unwrap(),
        enabled: true,
      },
      &choices,
    )
    .unwrap();
    let repo = repository(
      project,
      RepositoryId::generate(),
      Some(SourceReference::new("refs/heads/main").unwrap()),
    );
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.seed_repository_version(repo.clone()).unwrap();
    store
      .seed_factory_configuration_version(PublishedFactoryConfiguration {
        configuration: configuration.clone(),
        published_at: time(1),
      })
      .unwrap();
    store
      .seed_factory_configuration_policies(configuration.reference(), launch_policies(project, true, true))
      .unwrap();
    let before = store.mutation_evidence_counts().await;
    let handlers = FactoryAdmissionHandlers::new(store.clone(), Arc::new(RecordingResolver::default()));
    let error = admit(&handlers, command(project, configuration.reference().id(), repo.id))
      .await
      .unwrap_err();
    let crate::ApplicationError::FactoryValidation(report) = error else {
      panic!("expected a profile-bound conflict: {error:?}");
    };
    assert_eq!(
      report.errors.len(),
      1,
      "equivalent candidate failures must not duplicate the same policy repair"
    );
    assert_eq!(report.errors[0].code, "access_profile_conflict");
    assert_eq!(
      report.errors[0].node.as_ref(),
      Some(old.flow.closure().definitions()[0].nodes()[0].key())
    );
    assert_eq!(store.mutation_evidence_counts().await, before);
  });
}

// Read-only repository boundary: validation may resolve exact pins and must never mutate policy state.
struct ExactPolicies(FactoryResolvedConfigurationPolicies, Vec<FactoryLegacyPolicyMapping>);
#[async_trait]
#[allow(unused_variables)]
impl octacity_server_store::FactoryProjectPolicyStore for ExactPolicies {
  async fn factory_project_policy(
    &self,
    project: ProjectId,
    reference: &octacity_server_store::FactoryProjectPolicyRef,
  ) -> Result<Option<octacity_server_store::FactoryProjectPolicyRecord>, octacity_server_store::StoreError> {
    use octacity_server_store::FactoryProjectPolicyRecord;
    Ok(
      [
        FactoryProjectPolicyRecord::Launch(self.0.launch_policy.clone()),
        FactoryProjectPolicyRecord::Access(Box::new(self.0.access_profile.clone())),
      ]
      .into_iter()
      .find(|p| p.reference() == *reference && p.reference().project_id() == project),
    )
  }
  async fn replay_factory_project_policy(
    &self,
    request: ManagementMutation<ReplayFactoryProjectPolicy>,
  ) -> Result<Option<FactoryProjectPolicyOutcome>, StoreError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn validate_factory_project_policy(
    &self,
    intent: &FactoryProjectPolicyIntent,
  ) -> Result<(), FactoryProjectPolicyPublicationError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn factory_legacy_policy_mapping(
    &self,
    project: ProjectId,
    legacy: &octacity_server_store::FactoryLegacyPolicyReference,
  ) -> Result<Option<octacity_server_store::FactoryLegacyPolicyMapping>, StoreError> {
    Ok(
      self
        .1
        .iter()
        .find(|mapping| mapping.project_id == project && &mapping.legacy == legacy)
        .cloned(),
    )
  }
  async fn factory_project_policy_provisioning(
    &self,
    project: ProjectId,
  ) -> Result<Option<octacity_server_store::FactoryProjectPolicyProvisioning>, StoreError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn provision_factory_project_policies(
    &self,
    request: ManagementMutation<octacity_server_store::ProvisionFactoryProjectPolicies>,
  ) -> Result<octacity_server_store::ProvisionFactoryProjectPoliciesOutcome, StoreError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn list_factory_project_policies(
    &self,
    project: ProjectId,
    after: Option<&FactoryProjectPolicyRef>,
    limit: u16,
  ) -> Result<FactoryProjectPolicyPage, StoreError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn factory_project_policy_defaults(
    &self,
    project: ProjectId,
  ) -> Result<Option<FactoryProjectPolicyDefaults>, StoreError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn select_factory_project_policy_defaults(
    &self,
    request: ManagementMutation<SelectFactoryProjectPolicyDefaults>,
  ) -> Result<FactoryProjectPolicyDefaultsOutcome, FactoryProjectPolicyPublicationError> {
    panic!("configuration validation must only read exact policies")
  }
  async fn publish_factory_project_policy(
    &self,
    request: ManagementMutation<PublishFactoryProjectPolicy>,
  ) -> Result<FactoryProjectPolicyOutcome, FactoryProjectPolicyPublicationError> {
    panic!("configuration validation must only read exact policies")
  }
}
