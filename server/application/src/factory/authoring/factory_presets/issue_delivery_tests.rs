//! Issue-based release resolution and ordinary publication, without producer reads.
use super::*;

#[path = "issue_delivery_route_tests.rs"]
mod routes;

async fn issue_selection(fixture: &DeliveryFixture) -> FactoryPresetResolutionRequest {
  issue_selection_version(fixture, "v4").await
}

async fn issue_selection_version(fixture: &DeliveryFixture, version: &str) -> FactoryPresetResolutionRequest {
  let page = AuthorizedQueryHandler::new(
    fixture.policy.clone(),
    Arc::new(FactoryPresetHandlers::new(
      fixture.store.clone(),
      fixture.policy.clone(),
    )),
  )
  .handle_query(
    &fixture.context,
    ListFactoryPresetsQuery {
      page: CurrentDefinitionPageInput::try_new(fixture.project, None, 100).unwrap(),
    },
  )
  .await
  .unwrap();
  FactoryPresetResolutionRequest {
    preset: page
      .items
      .into_iter()
      .find(|item| item.reference.identity() == &key("ticket-delivery") && item.reference.version() == &key(version))
      .unwrap()
      .reference,
    accepted_predecessor: None,
    ..fixture.selection.clone()
  }
}

#[test]
fn delivery_v7_resolves_the_same_github_repository_in_clone_form() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let mut selection = issue_selection(&fixture).await;
    selection.preset = release::ISSUE_DELIVERY_CHECK_PLAN.load().unwrap().1;
    for (locator, expected) in [
      ("https://github.com/octahive/octacity.git", "/issue_snapshot"),
      ("https://github.com/octahive/other.git", "/repository"),
    ] {
      let mut repository = fixture.repository.clone();
      repository.definition.repository_locator = locator.parse().unwrap();
      selection.repository =
        Some(crate::factory::execution::factory_code_sources::repository_reference(&repository).unwrap());
      let resolver = AuthorizedQueryHandler::new(
        fixture.policy.clone(),
        Arc::new(
          FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone()).with_repositories(Arc::new(
            AuthorizedQueryHandler::new(
              fixture.policy.clone(),
              Arc::new(Prerequisites {
                repository,
                flow: fixture.predecessor.clone(),
              }),
            ),
          )),
        ),
      );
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
      assert_eq!(
        result.diagnostics.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(),
        [expected]
      );
    }
  });
}

#[test]
fn issue_delivery_requires_project_input_contract_instead_of_a_producer() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let selection = issue_selection(&fixture).await;
    // No producing-Flow reader is installed at this public boundary.
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone()),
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
    assert!(result.flow.is_none());
    assert_eq!(
      result.diagnostics.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(),
      ["/issue_snapshot"]
    );
  });
}

pub(super) async fn properties(project: ProjectId) -> Arc<octacity_server_store::testing::InMemoryProjectStore> {
  use octacity_server_store::testing::{InMemoryProjectStore, management_mutation};
  use octacity_server_store::*;
  let store = Arc::new(InMemoryProjectStore::new());
  store
    .create_project(management_mutation(CreateProject {
      id: project,
      parent_id: None,
      name: "Issue delivery".parse().unwrap(),
      idempotency_key: "project".parse().unwrap(),
      created_at: Timestamp::from_unix_millis(0).unwrap(),
    }))
    .await
    .unwrap();
  let property = |id: &str, values: &[&str]| serde_json::json!({"id":id,"name":id,"retired":false,"kind":{"type":"choice","choices":values.iter().map(|value|serde_json::json!({"id":value,"name":value,"retired":false})).collect::<Vec<_>>()}});
  let mut definition:IssuePropertyDefinitionSet=serde_json::from_value(serde_json::json!({
    "labels":[],"components":[{"id":"compiler","name":"Compiler","retired":false},{"id":"api","name":"API","retired":false}],
    "properties":[property("impact",&["advisory","low","high"]),property("risk",&["low","high"]),property("route",&["requirements","research"]),property("repro",&["unknown","needs_input","not_applicable"])],
    "classification":{"severity":"impact","risk":"risk","recommended_route":"route","reproducibility":"repro"}
  })).unwrap();
  definition.types.push(IssuePropertyChoice {
    id: "maintenance".into(),
    name: "Maintenance".into(),
    retired: false,
  });
  definition.priorities.push(IssuePropertyChoice {
    id: "urgent_local".into(),
    name: "Urgent locally".into(),
    retired: false,
  });
  store
    .publish_issue_properties(management_mutation(PublishIssueProperties {
      intent: PublishIssuePropertiesIntent {
        project_id: project,
        expected_version: 0,
        definition,
      },
      idempotency_key: "definitions".parse().unwrap(),
      published_at: Timestamp::from_unix_millis(1).unwrap(),
    }))
    .await
    .unwrap();
  store
}

fn issue_input() -> FactoryPresetIssueSnapshotSelection {
  FactoryPresetIssueSnapshotSelection {
    definition_version: 1,
    fields: Default::default(),
    choice_thresholds: [(key("requirements_needed"), "large".into())].into(),
    admission: Some(
      serde_json::from_value(serde_json::json!({
        "priority":{"field":"priority","values":{"blocker":100,"high":80,"medium":50,"low":20,"urgent_local":100}},
        "risk":{"field":"risk","values":{"low":"low","high":"high"}},
        "allowed":{"work_kind":["defect","feature_request"]}
      }))
      .unwrap(),
    ),
  }
}

#[test]
fn template_discovery_and_resolution_require_the_configured_choice_threshold() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties(fixture.project).await),
      ),
    );
    let page = resolver
      .handle_query(
        &fixture.context,
        ListFactoryPresetsQuery {
          page: CurrentDefinitionPageInput::try_new(fixture.project, None, 100).unwrap(),
        },
      )
      .await
      .unwrap();
    let metadata = serde_json::to_value(
      page
        .items
        .iter()
        .find(|item| item.reference.identity() == &key("ticket-delivery") && item.reference.version() == &key("v4"))
        .unwrap(),
    )
    .unwrap();
    assert!(
      metadata["parameters"]
        .as_array()
        .unwrap()
        .iter()
        .any(|p| p["kind"] == "choice_threshold"
          && p["path"] == "/issue_snapshot/choice_thresholds/requirements_needed"
          && p["required"] == true)
    );
    assert_eq!(
      metadata["editor"]["choice_thresholds"]["requirements_needed"],
      serde_json::json!("size")
    );
    let mut selection = issue_selection(&fixture).await;
    selection.issue_snapshot = Some(
      serde_json::from_value(serde_json::json!({
        "definition_version":1,"admission":issue_input().admission,"choice_thresholds":{}
      }))
      .unwrap(),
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
    assert_eq!(
      result.diagnostics[0].path,
      "/issue_snapshot/choice_thresholds/requirements_needed"
    );
  });
}

#[test]
fn delivery_template_reads_configured_property_ids_without_classification_roles() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let properties = properties(fixture.project).await;
    let mut definition = properties
      .issue_properties(fixture.project, None)
      .await
      .unwrap()
      .definition;
    definition.classification = Default::default();
    properties
      .publish_issue_properties(octacity_server_store::testing::management_mutation(
        octacity_server_store::PublishIssueProperties {
          intent: octacity_server_store::PublishIssuePropertiesIntent {
            project_id: fixture.project,
            expected_version: 1,
            definition,
          },
          idempotency_key: "direct-delivery-fields".parse().unwrap(),
          published_at: Timestamp::from_unix_millis(2).unwrap(),
        },
      ))
      .await
      .unwrap();
    let mut selection = issue_selection(&fixture).await;
    let mut input = issue_input();
    input.definition_version = 2;
    selection.issue_snapshot = Some(input);
    let result = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties.clone()),
      ),
    )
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
    let input = result.flow.unwrap().issue_snapshot.unwrap();
    assert_eq!(
      input.fields[&key("severity")].source,
      FlowIssueFieldSource::Property { id: "impact".into() }
    );
    assert_eq!(
      input.fields[&key("risk")].source,
      FlowIssueFieldSource::Property { id: "risk".into() }
    );
    assert!(!result.configuration.unwrap().enabled);
    assert!(result.input.is_none());
  });
}

#[test]
fn issue_delivery_custom_sizes_require_an_active_explicit_threshold() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let issues = properties(fixture.project).await;
    let mut definition = issues.issue_properties(fixture.project, None).await.unwrap().definition;
    definition.sizes[0].retired = true;
    definition.sizes.push(octacity_server_store::IssuePropertyChoice {
      id: "xl".into(),
      name: "Extra large".into(),
      retired: false,
    });
    issues
      .publish_issue_properties(octacity_server_store::testing::management_mutation(
        octacity_server_store::PublishIssueProperties {
          intent: octacity_server_store::PublishIssuePropertiesIntent {
            project_id: fixture.project,
            expected_version: 1,
            definition,
          },
          idempotency_key: "size-threshold-errors".parse().unwrap(),
          published_at: Timestamp::from_unix_millis(2).unwrap(),
        },
      ))
      .await
      .unwrap();
    let before = issues.mutation_evidence_counts().await;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(issues.clone()),
      ),
    );
    for threshold in [None, Some("foreign_size"), Some("small")] {
      let mut selection = issue_selection(&fixture).await;
      let mut input = issue_input();
      input.definition_version = 2;
      input.choice_thresholds = threshold
        .map(|threshold| [(key("requirements_needed"), threshold.to_owned())].into())
        .unwrap_or_default();
      selection.issue_snapshot = Some(input);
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
      assert_eq!(
        result.diagnostics.iter().map(|d| d.path.as_str()).collect::<Vec<_>>(),
        ["/issue_snapshot/choice_thresholds/requirements_needed"]
      );
    }
    assert_eq!(issues.mutation_evidence_counts().await, before);
  });
}

#[test]
fn issue_delivery_command_budget_covers_its_selected_execution_request() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let mut selection = issue_selection(&fixture).await;
    selection.issue_snapshot = Some(issue_input());
    let execution = selection.execution.as_ref().unwrap();
    let mut permissions = serde_json::to_value(execution.permissions()).unwrap();
    permissions["resources"]["elapsed_millis"] = serde_json::json!(45_000);
    permissions["outputs"] = serde_json::json!({
      "kinds":["report"], "max_artifact_count":1,"max_artifact_bytes":4_194_304,
      "max_report_count":1,"max_report_bytes":1_048_576
    });
    let permissions: FactoryPermissionSet = serde_json::from_value(permissions).unwrap();
    selection.execution =
      Some(FlowExecutionPolicy::new(execution.budget(), permissions.clone(), execution.max_active_nodes()).unwrap());
    selection.commands.get_mut(&key("tests_on_base")).unwrap().permissions = permissions;
    let result = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties(fixture.project).await),
      ),
    )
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
    let draft = result.flow.unwrap();
    let command = draft
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("tests_on_base"))
      .unwrap();
    assert_eq!(command.budget().max_elapsed_millis(), 45_000);
    assert_eq!(
      command.budget().max_output_bytes(),
      5_242_880,
      "ordinary Build admission reserves artifact and report ceilings together"
    );
    assert_eq!(command.budget().max_attempts(), 1);
    assert_eq!(command.budget().max_tokens(), 0);
  });
}

#[test]
fn issue_delivery_uses_selected_step_permissions_with_a_reusable_profile() {
  run_ready(async {
    use octacity_server_store::FactoryRoleProfileStore;
    let fixture = delivery_fixture().await;
    let mut selection = issue_selection(&fixture).await;
    selection.issue_snapshot = Some(issue_input());
    let selected = selection.profiles.get_mut(&key("protected_tests")).unwrap();
    let old = fixture
      .store
      .factory_role_profile(fixture.project, selected.profile.id, None)
      .await
      .unwrap();
    let mut intent = role_profile_contract_intent(fixture.project);
    intent.profiles.truncate(1);
    let mut definition = old.definition().clone();
    definition.execution_binding = FactoryRoleExecutionBinding::Step;
    let mode_permissions = definition.permissions.clone();
    let mut ceiling = serde_json::to_value(&definition.permissions).unwrap();
    ceiling["network_hosts"] = serde_json::json!(["other-mode.example"]);
    definition.permissions = serde_json::from_value(ceiling).unwrap();
    intent.profiles[0].definition = definition.clone();
    let published = AuthorizedCommandHandler::new(
      fixture.policy.clone(),
      Arc::new(FactoryRoleProfileHandlers::with_policy(
        fixture.store.clone(),
        fixture.policy.clone(),
      )),
    )
    .handle_command(
      &fixture.context,
      PublishFactoryRoleProfilesCommand {
        intent,
        published_at: Timestamp::from_unix_millis(2).unwrap(),
        idempotency_key: "reusable-delivery-profile".parse().unwrap(),
      },
    )
    .await
    .unwrap();
    selected.role = published.role.unwrap().reference().clone();
    selected.profile = published.profiles[0].reference().clone();
    selected.build.as_mut().unwrap().execution_permissions = Some(Box::new(mode_permissions.clone()));
    let mut choices = FactoryConfigurationChoices::try_new(fixture.installed.entries()).unwrap();
    for contract in fixture.installed.build_pipeline_contracts() {
      let mut contract = contract.clone();
      if let Some(compiler) = &mut contract.compilation {
        compiler.permissions = Some(mode_permissions.clone());
      }
      choices = choices.with_build_pipeline_contract(contract).unwrap();
    }
    for target in fixture.installed.candidate_publications() {
      choices = choices.with_candidate_publication(target.clone()).unwrap();
    }
    for (alias, capability) in fixture.installed.role_profile_capabilities() {
      choices = choices
        .with_role_profile_capability(alias.clone(), capability.clone())
        .unwrap();
    }
    let mut capability = fixture
      .installed
      .role_profile_capabilities()
      .values()
      .next()
      .unwrap()
      .clone();
    capability.local_permissions = LocalPermissionCeiling::fully_enforced(definition.permissions.clone());
    capability.ceiling = definition;
    choices = choices
      .with_reference_choice(FactoryReferenceChoice {
        alias: key("reusable-delivery"),
        kind: FactoryChoiceKind::NodeCapability,
        reference: capability.ceiling.toolchain.executable.clone(),
      })
      .unwrap()
      .with_role_profile_capability(key("reusable-delivery"), capability)
      .unwrap();
    fixture.store.enable_project(fixture.project, choices).unwrap();
    let result = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties(fixture.project).await),
      ),
    )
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
    let draft = result
      .flow
      .expect("a qualified execution mode must open an editable draft");
    let node = draft
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("protected_tests"))
      .unwrap();
    assert_eq!(
      node.permissions(),
      &mode_permissions,
      "other execution modes grant no step authority"
    );
  });
}

#[test]
fn issue_delivery_resolves_with_a_larger_project_choice_catalog() {
  resolve_larger_project_choice_catalog(40, 12);
  resolve_larger_project_choice_catalog(64, 64);
}

fn resolve_larger_project_choice_catalog(count: usize, length: usize) {
  use octacity_server_store::testing::management_mutation;
  use octacity_server_store::{
    IssuePropertyChoice, IssuePropertyKind, PublishIssueProperties, PublishIssuePropertiesIntent,
  };
  run_ready(async {
    let fixture = delivery_fixture().await;
    let issues = properties(fixture.project).await;
    let mut definition = issues.issue_properties(fixture.project, None).await.unwrap().definition;
    let extend = |choices: &mut Vec<IssuePropertyChoice>| {
      choices.extend((choices.len()..count).map(|id| {
        let value = format!("custom_{id:02}_{}", "x".repeat(length - 10));
        IssuePropertyChoice {
          id: value,
          name: format!("Choice {id}"),
          retired: false,
        }
      }));
    };
    for choices in [
      &mut definition.priorities,
      &mut definition.components,
      &mut definition.sizes,
    ] {
      extend(choices);
    }
    for property in &mut definition.properties {
      if let IssuePropertyKind::Choice { choices } = &mut property.kind {
        extend(choices);
      }
    }
    issues
      .publish_issue_properties(management_mutation(PublishIssueProperties {
        intent: PublishIssuePropertiesIntent {
          project_id: fixture.project,
          expected_version: 1,
          definition,
        },
        idempotency_key: "more-issue-choices".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      }))
      .await
      .unwrap();
    let mut selection = issue_selection(&fixture).await;
    let mut issue = issue_input();
    issue.definition_version = 2;
    selection.issue_snapshot = Some(issue);
    let configuration_id = selection.configuration_id.unwrap();
    let resolved = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(issues.clone()),
      ),
    )
    .handle_query(
      &fixture.context,
      ResolveFactoryPresetQuery {
        project_id: fixture.project,
        selection,
      },
    )
    .await
    .unwrap();
    assert!(resolved.diagnostics.is_empty(), "{:?}", resolved.diagnostics);
    assert!(resolved.flow.is_some());
    let draft = resolved.configuration.expect("Delivery also prepares a Configuration");
    let saved = AuthorizedCommandHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryConfigurationHandlers::with_policy(fixture.store.clone(), fixture.policy.clone())
          .with_issue_properties(issues),
      ),
    )
    .handle_command(
      &fixture.context,
      CreateFactoryConfigurationCommand {
        id: configuration_id,
        project_id: fixture.project,
        definition_digest: FactoryDigest::content_sha256(&serde_json::to_vec(&draft).unwrap()),
        draft,
        idempotency_key: "large-catalogue-configuration".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(3).unwrap(),
      },
    )
    .await
    .unwrap();
    assert!(!saved.configuration.configuration.is_enabled());
  });
}

#[test]
fn delivery_project_environments_are_required_without_changing_the_previous_release() {
  run_ready(async {
    let previous = release::RELEASES
      .iter()
      .find(|release| release.cursor() == key("ticket-delivery.v14"))
      .unwrap();
    let fixture = delivery_fixture_for(*previous).await;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties(fixture.project).await),
      ),
    );
    for (version, expected) in [
      ("v14", None),
      ("v16", Some("/commands/protected.validation/environment")),
    ] {
      let mut selection = issue_selection_version(&fixture, version).await;
      selection.issue_snapshot = Some(issue_input());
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
      assert_eq!(
        result.flow.is_some(),
        expected.is_none(),
        "{version}: {:?}",
        result.diagnostics
      );
      assert_eq!(
        result.diagnostics.first().map(|problem| problem.path.as_str()),
        expected
      );
    }
  });
}

#[test]
fn delivery_project_environment_qualifies_the_exact_verifier_and_keeps_manual_limits() {
  use octacity_server_store::{BuildEnvironmentSelection, FactoryBuildEnvironmentPipeline, ProjectEnvironmentBindings};
  use serde_json::json;

  run_ready(async {
    let release = release::RELEASES
      .iter()
      .find(|release| release.cursor() == key("ticket-delivery.v16"))
      .unwrap();
    let fixture = delivery_fixture_for(*release).await;
    let build = &fixture.build.build_configuration;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties(fixture.project).await),
      ),
    );
    let mut selection = issue_selection_version(&fixture, "v16").await;
    selection.issue_snapshot = Some(issue_input());
    let execution = selection.execution.as_ref().unwrap();
    let mut permissions = serde_json::to_value(execution.permissions()).unwrap();
    permissions["resources"]["elapsed_millis"] = json!(45_000);
    permissions["resources"]["disk_bytes"] = json!(128 * 1024 * 1024);
    let permissions: FactoryPermissionSet = serde_json::from_value(permissions).unwrap();
    selection.execution =
      Some(FlowExecutionPolicy::new(execution.budget(), permissions.clone(), execution.max_active_nodes()).unwrap());
    selection.commands.get_mut(&key("tests_on_base")).unwrap().permissions = permissions;
    for (index, node, task, extra_node, compatible) in [
      (1, "other", "test", None, false),
      (2, "step", "build", None, false),
      (3, "step", "test", Some("package"), false),
      (4, "step", "test", None, true),
    ] {
      let policy = octacity_server_domain::ProjectPolicyVersion::new(index).unwrap();
      let environment = BuildEnvironmentSelection {
        project_policy_version: policy,
        nodes: [(PipelineNodeId::new(node).unwrap(), key("offline-checks"))].into(),
      };
      let bindings: ProjectEnvironmentBindings = serde_json::from_value(json!({
        "offline-checks": {
          "version": "v1", "execution": {"commands": [task], "failfast": true},
          "base_image": format!("fixture/image@sha256:{}", "a".repeat(64)),
          "platform": {"os": "linux", "architecture": "amd64"},
          "dependency_inputs": [], "allowed_sources": [],
          "limits": {"cpu_millis": 2000, "memory_bytes": 1073741824, "disk_bytes": 1073741824, "elapsed_millis": 90000}
        }
      }))
      .unwrap();
      let mut resolved = bindings.resolve_builds([&environment]).unwrap().pop().unwrap();
      resolved.pipeline = Some(FactoryBuildEnvironmentPipeline {
        id: octacity_server_domain::PipelineId::generate(),
        nodes: std::iter::once("step")
          .chain(extra_node)
          .map(|name| name.parse().unwrap())
          .collect(),
      });
      fixture
        .store
        .seed_factory_build_environment_contracts(build, resolved.clone())
        .unwrap();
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
      if compatible {
        assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
        let draft: FactoryFlowDefinitionDraft =
          serde_json::from_value(serde_json::to_value(result.flow.unwrap()).unwrap()).unwrap();
        let baseline = draft
          .root
          .nodes
          .iter()
          .find(|node| node.key() == &key("tests_on_base"))
          .unwrap();
        assert_eq!(&baseline.build().unwrap().build_configuration, build);
        assert!(baseline.build().unwrap().execution_contract.is_none());
        assert_eq!(baseline.budget().max_elapsed_millis(), 45_000);
        assert_eq!(baseline.permissions().resources().disk_bytes(), 128 * 1024 * 1024);
        let mut multiple = resolved.clone();
        multiple
          .pipeline
          .as_mut()
          .unwrap()
          .nodes
          .push("package".parse().unwrap());
        for (environment, compatible) in [(multiple.clone(), false), (resolved.clone(), true)] {
          let store = PublicationChoices::for_publication(fixture.installed.clone())
            .with_build_environment(build.clone(), environment);
          let published = AuthorizedCommandHandler::new(
            fixture.policy.clone(),
            Arc::new(
              FactoryFlowDefinitionHandlers::new(Arc::new(store), fixture.policy.clone())
                .with_issue_properties(properties(fixture.project).await),
            ),
          )
          .handle_command(
            &fixture.context,
            CreateFactoryFlowDefinitionCommand {
              id: fixture.selection.flow_id.unwrap(),
              project_id: fixture.project,
              draft: draft.clone(),
              idempotency_key: "publish-v16-exact-pipeline".parse().unwrap(),
              published_at: Timestamp::from_unix_millis(2).unwrap(),
            },
          )
          .await;
          if compatible {
            let flow = published.unwrap().publication.flow;
            let root = flow.closure.definition(flow.closure.root()).unwrap();
            for name in ["tests_on_base", "protected_validation"] {
              assert!(root.node(&key(name)).unwrap().requires_project_environment());
            }
            let work = octacity_server_store::testing::factory_node_journal_contract_fixture()
              .admission
              .work;
            let run =
              octacity_server_factory::FactoryRun::admitted(octacity_server_factory::FactoryRunId::generate(), &work);
            let root_run = octacity_server_factory::FlowRun::root(&run, flow.closure.root()).unwrap();
            let cycle = octacity_server_factory::WorkflowCycle::initial(&root_run).unwrap();
            let wip = octacity_server_factory::FactoryWipLimits::new(1, u32::from(root.execution().max_active_nodes()))
              .unwrap();
            let admitted = octacity_server_factory::AdmittedFlow::new(flow.closure, flow.limits, root_run, cycle, wip)
              .unwrap()
              .with_data_schemas(flow.data_schemas)
              .unwrap();
            fixture
              .store
              .seed_factory_build_environment_contracts(build, multiple.clone())
              .unwrap();
            let rejected = crate::factory::admission::resolve_execution_dependencies(
              admitted.clone(),
              Some(fixture.store.as_ref()),
              fixture.project,
            )
            .await;
            assert!(
              matches!(rejected, Err(ApplicationError::FactoryValidation(ref diagnostics))
              if diagnostics.errors[0].field == "/build/environment")
            );
            fixture
              .store
              .seed_factory_build_environment_contracts(build, resolved.clone())
              .unwrap();
            let accepted = crate::factory::admission::resolve_execution_dependencies(
              admitted,
              Some(fixture.store.as_ref()),
              fixture.project,
            )
            .await
            .unwrap();
            assert!(accepted.execution_bindings().iter().any(|binding| {
              binding.node == key("tests_on_base") && binding.environment.as_ref() == Some(&resolved.pin)
            }));
          } else {
            assert!(
              matches!(published, Err(crate::ManagementHandlerError::Application(ApplicationError::FactoryValidation(ref diagnostics)))
              if diagnostics.errors[0].field == "/build/environment"),
              "incompatible environment was published or rejected for the wrong reason"
            );
          }
        }
        let mut planned = selection.clone();
        planned.preset = issue_selection_version(&fixture, "v17").await.preset;
        let result = resolver
          .handle_query(
            &fixture.context,
            ResolveFactoryPresetQuery {
              project_id: fixture.project,
              selection: planned,
            },
          )
          .await
          .unwrap();
        assert!(result.flow.is_none());
        assert_eq!(result.diagnostics[0].path, "/commands/protected.validation/checks");
      } else {
        assert!(result.flow.is_none());
        assert_eq!(result.diagnostics[0].path, "/commands/protected.validation/environment");
      }
    }
  });
}

#[test]
fn v17_resolves_the_selected_project_checks_without_a_repository_name_prerequisite() {
  use crate::factory::execution::factory_code_sources::frozen_repository_checks;
  use serde_json::json;

  run_ready(async {
    let fixture = delivery_fixture_for(release::PROJECT_CHECK_DELIVERY).await;
    let reference = fixture.build.build_configuration.clone();
    let result = resolve_project_checks(&fixture).await;
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let flow = result.flow.unwrap();
    let node = |name| flow.root.nodes.iter().find(|node| node.key() == &key(name)).unwrap();
    let verifier = node("protected_validation");
    let baseline = node("tests_on_base");
    assert_eq!(
      verifier.input_binding().and_then(frozen_repository_checks),
      Some(&json!([{"class":"repository.fixture","argv":["make","check"]}]))
    );
    for build in [verifier.build().unwrap(), baseline.build().unwrap()] {
      assert_eq!(build.build_configuration, reference);
      assert!(build.execution_contract.is_none());
    }
  });
}

#[test]
fn v17_refuses_a_baseline_with_different_verifier_execution_settings() {
  run_ready(async {
    let fixture = delivery_fixture_with_baseline_policy(
      release::PROJECT_CHECK_DELIVERY,
      serde_json::json!({"offline_rust": false}),
    )
    .await;
    let result = resolve_project_checks(&fixture).await;
    assert!(
      result.flow.is_none(),
      "a differing baseline toolchain must refuse the preset"
    );
    assert_eq!(result.diagnostics[0].path, "/commands/tests_on_base/checks");
  });
}

#[test]
fn v17_refuses_a_baseline_with_a_different_octafile_timeout() {
  run_ready(async {
    let fixture = delivery_fixture_with_verifier_settings(
      release::PROJECT_CHECK_DELIVERY,
      serde_json::json!({}),
      key("acceptance"),
      serde_json::json!({"timeout": "1ms"}),
      None,
    )
    .await;
    let result = resolve_project_checks(&fixture).await;
    assert!(
      result.flow.is_none(),
      "a differing Octafile timeout must refuse the pair"
    );
    assert_eq!(result.diagnostics[0].path, "/commands/tests_on_base/checks");
  });
}

#[test]
fn v17_requires_source_rejection_diagnostics_for_an_offline_ui_baseline() {
  use crate::FactoryCommandObservationReportVersion::{V4, V5};
  run_ready(async {
    for (version, available) in [(V4, false), (V5, true)] {
      let fixture = delivery_fixture_with_verifier_settings(
        release::PROJECT_CHECK_DELIVERY,
        serde_json::json!({}),
        key("acceptance"),
        serde_json::json!({}),
        Some(version),
      )
      .await;
      let result = resolve_project_checks(&fixture).await;
      assert_eq!(
        result.flow.is_some(),
        available,
        "{version:?}: {:?}",
        result.diagnostics
      );
      if !available {
        assert!(result.diagnostics[0].path.starts_with("/commands/tests_on_base/"));
      }
    }
  });
}

#[test]
fn edited_v17_draft_cannot_publish_with_a_different_baseline_verifier() {
  run_ready(async {
    let fixture = delivery_fixture_for(release::PROJECT_CHECK_DELIVERY).await;
    let mut draft = resolve_project_checks(&fixture).await.flow.unwrap();
    let baseline = draft
      .root
      .nodes
      .iter_mut()
      .find(|node| node.key() == &key("tests_on_base"))
      .unwrap();
    let mut binding = baseline.build().unwrap().clone();
    let mut installed = fixture.installed.build_pipeline_contract(&binding).unwrap().clone();
    let alternative = key("alternate-baseline");
    binding.model_or_tool = ImmutableReference::new(
      alternative.clone(),
      key("v1"),
      FactoryDigest::content_sha256(b"alternate baseline"),
    );
    binding.task_digest = FactoryDigest::content_sha256(b"alternate baseline task");
    installed.model_or_tool = binding.model_or_tool.clone();
    let command = installed.command.as_mut().unwrap();
    command.task_digest = binding.task_digest;
    command.project_verification.as_mut().unwrap().execution =
      FactoryDigest::content_sha256(b"different offline policy");
    let choices = fixture
      .installed
      .clone()
      .with_reference_choice(FactoryReferenceChoice {
        alias: alternative,
        kind: FactoryChoiceKind::NodeCapability,
        reference: binding.model_or_tool.clone(),
      })
      .unwrap()
      .with_build_pipeline_contract(installed)
      .unwrap();
    *baseline = baseline.clone().with_build(binding).unwrap();
    let failure = AuthorizedCommandHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryFlowDefinitionHandlers::new(
          Arc::new(PublicationChoices::for_publication(choices)),
          fixture.policy.clone(),
        )
        .with_issue_properties(properties(fixture.project).await),
      ),
    )
    .handle_command(
      &fixture.context,
      CreateFactoryFlowDefinitionCommand {
        id: fixture.selection.flow_id.unwrap(),
        project_id: fixture.project,
        draft,
        idempotency_key: "edited-v17-verifier".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      },
    )
    .await
    .expect_err("an independently installed command cannot replace one half of the plan");
    let crate::ManagementHandlerError::Application(ApplicationError::FactoryValidation(diagnostics)) = failure else {
      panic!("expected a verifier binding diagnostic: {failure:?}");
    };
    assert_eq!(diagnostics.errors[0].node.as_ref(), Some(&key("tests_on_base")));
  });
}

async fn resolve_project_checks(fixture: &DeliveryFixture) -> FactoryPresetResolution {
  resolve_project_checks_with_pack(fixture, false).await.unwrap()
}

#[test]
fn edited_v17_draft_requires_an_environment_for_both_verifier_commands() {
  use crate::factory::execution::tests::factory_requirements_tests::ticket_delivery::project_verifier_environment_fixture;

  run_ready(async {
    let fixture = delivery_fixture_for(release::PROJECT_CHECK_DELIVERY).await;
    let draft = resolve_project_checks(&fixture).await.flow.unwrap();
    let baseline = draft
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("tests_on_base"))
      .unwrap()
      .build()
      .unwrap();
    let one_command = project_verifier_environment_fixture("step", Some(baseline.task_digest));
    for (environment, expected) in [(None, "tests_on_base"), (Some(one_command), "protected_validation")] {
      let mut publication = PublicationChoices::for_publication(fixture.installed.clone());
      if let Some(environment) = environment {
        publication = publication.with_build_environment(baseline.build_configuration.clone(), environment);
      }
      let Err(failure) = AuthorizedCommandHandler::new(
        fixture.policy.clone(),
        Arc::new(
          FactoryFlowDefinitionHandlers::new(Arc::new(publication), fixture.policy.clone())
            .with_issue_properties(properties(fixture.project).await),
        ),
      )
      .handle_command(
        &fixture.context,
        CreateFactoryFlowDefinitionCommand {
          id: fixture.selection.flow_id.unwrap(),
          project_id: fixture.project,
          draft: draft.clone(),
          idempotency_key: "edited-v17-without-environment".parse().unwrap(),
          published_at: Timestamp::from_unix_millis(2).unwrap(),
        },
      )
      .await
      else {
        panic!("the environment must qualify both commands");
      };
      let crate::ManagementHandlerError::Application(ApplicationError::FactoryValidation(diagnostics)) = failure else {
        panic!("expected an environment binding diagnostic: {failure:?}");
      };
      assert_eq!(diagnostics.errors[0].node.as_ref(), Some(&key(expected)));
      assert_eq!(diagnostics.errors[0].field, "/build/environment");
    }
  });
}

#[test]
fn v17_resolves_with_a_retained_reproduction_pack_without_a_project_environment() {
  run_ready(async {
    let fixture = delivery_fixture_for(release::PROJECT_CHECK_DELIVERY).await;
    let pack = &fixture.selection.commands[&key("reproduction")]
      .build
      .build_configuration;
    assert_ne!(pack, &fixture.build.build_configuration);
    let result = resolve_project_checks_with_pack(&fixture, true).await.unwrap();
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    let draft = result.flow.unwrap();
    let reproduction = draft
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("reproduction"))
      .unwrap();
    assert_eq!(&reproduction.build().unwrap().build_configuration, pack);
  });
}

#[test]
fn v17_refuses_a_project_class_that_is_already_owned_by_its_protected_author() {
  run_ready(async {
    let fixture = delivery_fixture_with_verifier_settings(
      release::PROJECT_CHECK_DELIVERY,
      serde_json::json!({}),
      key("repository.fixture"),
      serde_json::json!({}),
      None,
    )
    .await;
    let failure = resolve_project_checks_with_pack(&fixture, false).await;
    let Err(crate::ManagementHandlerError::Application(ApplicationError::FactoryValidation(diagnostics))) = failure
    else {
      panic!("the Project and protected checks must have disjoint classes");
    };
    assert_eq!(diagnostics.errors[0].node.as_ref(), Some(&key("protected_validation")));
    assert_eq!(diagnostics.errors[0].field, "/build/project_checks/classes");
  });
}

async fn resolve_project_checks_with_pack(
  fixture: &DeliveryFixture,
  keep_pack: bool,
) -> Result<FactoryPresetResolution, crate::ManagementHandlerError<ApplicationError>> {
  use crate::factory::execution::tests::factory_requirements_tests::ticket_delivery::project_verifier_environment_fixture;

  let mut selection = issue_selection_version(fixture, "v17").await;
  selection.issue_snapshot = Some(issue_input());
  if !keep_pack {
    selection.commands.remove(&key("reproduction"));
  }
  fixture
    .store
    .seed_factory_build_environment_contracts(
      &fixture.build.build_configuration,
      project_verifier_environment_fixture("step", None),
    )
    .unwrap();
  AuthorizedQueryHandler::new(
    fixture.policy.clone(),
    Arc::new(
      FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
        .with_repositories(fixture.reader.clone())
        .with_issue_properties(properties(fixture.project).await),
    ),
  )
  .handle_query(
    &fixture.context,
    ResolveFactoryPresetQuery {
      project_id: fixture.project,
      selection,
    },
  )
  .await
}

#[test]
fn v15_resolves_an_issue_flow_with_the_installed_reproduction_command() {
  run_ready(async {
    let fixture = delivery_fixture_for(release::OCTACITY_DELIVERY_REWORK_PUBLICATION).await;
    let mut selection = fixture.selection.clone();
    selection.accepted_predecessor = None;
    selection.issue_snapshot = Some(issue_input());
    let reproduction = selection.commands[&key("reproduction")].result.reference().clone();
    let baseline = selection.commands[&key("tests_on_base")].result.reference().clone();
    let result = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader)
          .with_issue_properties(properties(fixture.project).await),
      ),
    )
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
    let draft = result.flow.unwrap();
    for (node, schema) in [("reproduction", reproduction), ("tests_on_base", baseline)] {
      let step = draft.root.nodes.iter().find(|step| step.key() == &key(node)).unwrap();
      assert_eq!(step.outcomes()[0].schema(), &schema);
      assert!(draft.data_schemas.iter().any(|entry| entry.reference() == &schema));
    }
    assert!(draft.issue_snapshot.is_some());
    assert!(
      draft
        .root
        .terminals
        .iter()
        .any(|terminal| terminal.key() == &key("pull_request_updated"))
    );
  });
}

#[test]
fn issue_delivery_resolves_and_publishes_project_contract_without_any_producer() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let properties = properties(fixture.project).await;
    let mut selection = issue_selection(&fixture).await;
    selection.issue_snapshot = Some(issue_input());
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties.clone()),
      ),
    );
    let before = fixture.store.mutation_evidence_counts().await;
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
    assert!(result.diagnostics.is_empty(), "{:?}", result.diagnostics);
    assert_eq!(
      fixture.store.mutation_evidence_counts().await,
      before,
      "resolution is read-only"
    );
    let draft = result
      .flow
      .expect("an Issue-based draft is executable without producer metadata");
    assert!(draft.accepted_predecessor.is_none());
    let flow_only = resolver
      .handle_query(
        &fixture.context,
        ResolveFactoryPresetQuery {
          project_id: fixture.project,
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
    assert!(flow_only.diagnostics.is_empty());
    assert_eq!(flow_only.flow.as_ref(), Some(&draft));
    assert!(flow_only.configuration.is_none() && flow_only.input.is_none());
    let input = draft
      .issue_snapshot
      .as_ref()
      .expect("delivery must retain its canonical Issue input contract");
    assert_eq!(input.definition_version, 1);
    assert!(input.materials.is_empty());
    assert_eq!(input.fields[&key("priority")].source, FlowIssueFieldSource::Priority);
    assert_eq!(input.fields[&key("component")].source, FlowIssueFieldSource::Component);
    assert_eq!(input.fields[&key("work_kind")].source, FlowIssueFieldSource::Type);
    assert_eq!(input.fields[&key("size")].source, FlowIssueFieldSource::Size);
    let schema = draft
      .data_schemas
      .iter()
      .find(|schema| schema.reference() == &input.schema)
      .unwrap();
    let shape = serde_json::to_value(schema.shape()).unwrap();
    assert_eq!(
      shape["fields"]["priority"]["value"]["values"],
      serde_json::json!(["blocker", "high", "medium", "low", "urgent_local"])
    );
    assert_eq!(
      shape["fields"]["component"]["value"]["values"],
      serde_json::json!(["compiler", "api"])
    );
    let implementation = draft
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("implementation"))
      .unwrap();
    let implementation_report = draft
      .data_schemas
      .iter()
      .find(|schema| schema.reference() == implementation.outcomes()[0].schema())
      .unwrap();
    let FlowValueSchema::Object { fields } = implementation_report.shape() else {
      panic!("expected Coder report object");
    };
    assert_eq!(
      fields[&key("priority")].value(),
      &FlowValueSchema::Enum {
        values: ["blocker", "high", "medium", "low", "urgent_local"]
          .into_iter()
          .map(serde_json::Value::from)
          .collect()
      }
    );
    assert!(matches!(
      fields[&key("public_checks")].value(),
      FlowValueSchema::Array { .. }
    ));
    assert!(
      draft
        .root
        .nodes
        .iter()
        .flat_map(|node| node.input_binding().into_iter().flat_map(|b| b.incoming_schemas()))
        .all(|schema| schema == &input.schema)
    );
    let policy = fixture.policy.clone();
    let published = AuthorizedCommandHandler::new(
      policy.clone(),
      Arc::new(
        FactoryFlowDefinitionHandlers::new(
          Arc::new(PublicationChoices::for_publication(fixture.installed.clone())),
          policy,
        )
        .with_issue_properties(properties.clone()),
      ),
    )
    .handle_command(
      &fixture.context,
      CreateFactoryFlowDefinitionCommand {
        id: selection.flow_id.unwrap(),
        project_id: fixture.project,
        draft: draft.clone(),
        idempotency_key: "issue-delivery-flow".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      },
    )
    .await
    .unwrap();
    assert!(published.publication.flow.accepted_predecessor.is_none());
    assert_eq!(published.publication.flow.issue_snapshot, draft.issue_snapshot);
    let configuration = result.configuration.unwrap();
    assert!(!configuration.enabled);
    assert!(result.input.is_none());
    let saved = AuthorizedCommandHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryConfigurationHandlers::with_policy(fixture.store.clone(), fixture.policy.clone())
          .with_issue_properties(properties),
      ),
    )
    .handle_command(
      &fixture.context,
      CreateFactoryConfigurationCommand {
        id: selection.configuration_id.unwrap(),
        project_id: fixture.project,
        definition_digest: FactoryDigest::content_sha256(&serde_json::to_vec(&configuration).unwrap()),
        draft: configuration,
        idempotency_key: "issue-delivery-configuration".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(3).unwrap(),
      },
    )
    .await
    .unwrap();
    assert!(!saved.configuration.configuration.is_enabled());
  });
}

#[test]
fn issue_delivery_requires_reviewed_admission_and_supported_kind_allowlist() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let properties = properties(fixture.project).await;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties),
      ),
    );
    for case in ["mapping", "kinds", "unsupported_kind"] {
      let mut selection = issue_selection(&fixture).await;
      let mut input = issue_input();
      match case {
        "mapping" => input.admission = None,
        "kinds" => input.admission.as_mut().unwrap().allowed.clear(),
        "unsupported_kind" => {
          input
            .admission
            .as_mut()
            .unwrap()
            .allowed
            .insert(key("work_kind"), ["maintenance".to_owned()].into());
        }
        _ => unreachable!(),
      }
      selection.issue_snapshot = Some(input);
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
      assert!(
        result.flow.is_none(),
        "{case}: an Issue choice must not infer admission or a delivery route"
      );
      assert_eq!(result.diagnostics[0].path, "/issue_snapshot/admission");
    }
  });
}

#[test]
fn issue_delivery_preserves_installed_executor_publication_and_access_checks() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let properties = properties(fixture.project).await;
    let resolver = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties),
      ),
    );
    let mut selected = issue_selection(&fixture).await;
    selected.issue_snapshot = Some(issue_input());
    let profile = selected.profiles.keys().next().unwrap().clone();
    for (case, path) in [
      ("profile", format!("/profiles/{profile}")),
      ("command", "/commands/protected.validation".into()),
      ("role_only_command", "/commands/reproduction".into()),
      ("publication", "/publication".into()),
      ("target", "/publication/target".into()),
      ("definitions", "/issue_snapshot/definition_version".into()),
    ] {
      let mut selection = selected.clone();
      match case {
        "profile" => {
          selection.profiles.remove(&profile);
        }
        "command" => {
          selection
            .commands
            .remove(&key("protected.validation"))
            .expect("installed protected-validation command");
        }
        "role_only_command" => {
          selection
            .commands
            .get_mut(&key("reproduction"))
            .unwrap()
            .build
            .model_or_tool = fixture.build.model_or_tool.clone()
        }
        "publication" => selection.publication = None,
        "target" => {
          selection.publication.as_mut().unwrap().target =
            ImmutableReference::new(key("uninstalled"), key("v1"), FactoryDigest::from_bytes([92; 32]))
        }
        "definitions" => selection.issue_snapshot.as_mut().unwrap().definition_version = 999,
        _ => unreachable!(),
      }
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
      assert!(result.flow.is_none(), "{case}");
      assert_eq!(result.diagnostics[0].path, path, "{case}");
    }
    let mut conflicting = selected.clone();
    conflicting.accepted_predecessor = fixture.selection.accepted_predecessor.clone();
    assert!(
      resolver
        .handle_query(
          &fixture.context,
          ResolveFactoryPresetQuery {
            project_id: fixture.project,
            selection: conflicting
          }
        )
        .await
        .is_err(),
      "competing Issue and producer inputs are forbidden"
    );
    let mut no_access = selected;
    let execution = no_access.execution.as_ref().unwrap();
    no_access.execution = Some(
      FlowExecutionPolicy::new(
        execution.budget(),
        FactoryPermissionSet::deny_all(),
        execution.max_active_nodes(),
      )
      .unwrap(),
    );
    assert!(
      resolver
        .handle_query(
          &fixture.context,
          ResolveFactoryPresetQuery {
            project_id: fixture.project,
            selection: no_access
          }
        )
        .await
        .is_err(),
      "the new input cannot increase the Flow access ceiling"
    );
  });
}

#[test]
fn issue_delivery_reports_the_configured_project_property_that_is_unavailable() {
  run_ready(async {
    use octacity_server_store::testing::management_mutation;
    use octacity_server_store::{IssuePropertyStore, PublishIssueProperties, PublishIssuePropertiesIntent};
    let fixture = delivery_fixture().await;
    let properties = properties(fixture.project).await;
    let mut definition = properties
      .issue_properties(fixture.project, None)
      .await
      .unwrap()
      .definition;
    definition.classification = Default::default();
    definition
      .properties
      .iter_mut()
      .find(|property| property.id == "repro")
      .unwrap()
      .retired = true;
    properties
      .publish_issue_properties(management_mutation(PublishIssueProperties {
        intent: PublishIssuePropertiesIntent {
          project_id: fixture.project,
          expected_version: 1,
          definition,
        },
        idempotency_key: "unbind-reproduction".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      }))
      .await
      .unwrap();
    let mut selection = issue_selection(&fixture).await;
    let mut input = issue_input();
    input.definition_version = 2;
    selection.issue_snapshot = Some(input);
    let result = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(properties),
      ),
    )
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
    assert_eq!(result.diagnostics[0].path, "/issue_snapshot/fields/reproducibility");
  });
}

#[test]
fn delivery_template_uses_selected_direct_fields_and_their_choice_order_for_conditions() {
  run_ready(async {
    let fixture = delivery_fixture().await;
    let store = properties(fixture.project).await;
    let mut definition = store.issue_properties(fixture.project, None).await.unwrap().definition;
    definition.classification = Default::default();
    for size in &mut definition.sizes {
      size.retired = true;
    }
    definition
      .sizes
      .push(serde_json::from_value(serde_json::json!({"id":"size_xl","name":"Extra large","retired":false})).unwrap());
    for (id, choices) in [
      ("effort_band", vec!["small", "medium", "large"]),
      ("risk_band", vec!["low", "high"]),
    ] {
      definition.properties.push(serde_json::from_value(serde_json::json!({"id":id,"name":id,"retired":false,"kind":{"type":"choice","choices":choices.into_iter().map(|id|serde_json::json!({"id":id,"name":id,"retired":false})).collect::<Vec<_>>()}})).unwrap());
    }
    store
      .publish_issue_properties(octacity_server_store::testing::management_mutation(
        octacity_server_store::PublishIssueProperties {
          intent: octacity_server_store::PublishIssuePropertiesIntent {
            project_id: fixture.project,
            expected_version: 1,
            definition,
          },
          idempotency_key: "chosen-consumer-fields".parse().unwrap(),
          published_at: Timestamp::from_unix_millis(2).unwrap(),
        },
      ))
      .await
      .unwrap();
    let input:FactoryPresetIssueSnapshotSelection=serde_json::from_value(serde_json::json!({
      "definition_version":2,"admission":issue_input().admission,
      "fields":{"size":{"source":{"kind":"property","id":"effort_band"},"required":true},"risk":{"source":{"kind":"property","id":"risk_band"},"required":true}},
      "choice_thresholds":{"requirements_needed":"medium"}
    })).expect("ordinary consumer field selections are part of the request contract");
    let mut selection = issue_selection(&fixture).await;
    selection.issue_snapshot = Some(input);
    let result = AuthorizedQueryHandler::new(
      fixture.policy.clone(),
      Arc::new(
        FactoryPresetHandlers::new(fixture.store.clone(), fixture.policy.clone())
          .with_repositories(fixture.reader.clone())
          .with_issue_properties(store),
      ),
    )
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
    let draft = result.flow.unwrap();
    let snapshot = draft.issue_snapshot.unwrap();
    assert_eq!(
      snapshot.fields[&key("size")].source,
      FlowIssueFieldSource::Property {
        id: "effort_band".into()
      }
    );
    assert_eq!(
      snapshot.fields[&key("risk")].source,
      FlowIssueFieldSource::Property { id: "risk_band".into() }
    );
    let condition = draft
      .root
      .nodes
      .iter()
      .find(|node| node.key() == &key("requirements_needed"))
      .unwrap();
    let program: FlowGateProgram = serde_json::from_value(condition.gate().unwrap().parameters().clone()).unwrap();
    let json = serde_json::to_value(program).unwrap();
    assert_eq!(
      json["rules"],
      serde_json::json!([{"when":{
        "operation":"for_each","quantifier":"any",
        "collection":{"source":"literal","value":["medium","large"]},
        "predicate":{"operation":"compare","left":{"source":"path","path":"/size"},"comparison":"equal","right":{"source":"item","path":""}}
      },"outcome":"specification"}])
    );
  });
}
