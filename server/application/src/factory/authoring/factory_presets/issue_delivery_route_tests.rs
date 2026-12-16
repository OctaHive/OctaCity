//! Released delivery routes consume the admitted Issue, even after its live fields change.
use super::*;
use crate::factory::admission::tests::factory_admission_tests::seed_permitted_configuration;
use octacity_server_store::testing;
use octacity_server_store::*;

#[path = "issue_delivery_requirements_routes.rs"]
mod requirements;

struct GateInputs;
#[async_trait::async_trait]
impl FactoryFlowInputPreparer for GateInputs {
  async fn prepare(
    &self,
    snapshot: &FactoryRunSnapshot,
    target: &FactoryNodeTarget,
  ) -> Result<FlowNodeInput, ApplicationError> {
    assert!(matches!(
      snapshot
        .admitted_flow
        .closure()
        .definition(snapshot.admitted_flow.closure().root())
        .unwrap()
        .node(&target.node)
        .unwrap()
        .kind(),
      FlowNodeKind::DeterministicGate | FlowNodeKind::HumanGate
    ));
    prepare_factory_flow_input(snapshot, target)
  }
}

fn progress(snapshot: &FactoryRunSnapshot) -> FlowProgress {
  let validated = snapshot.admitted_flow.validated().unwrap();
  FlowInterpreter::new(&validated)
    .progress(
      snapshot.admitted_flow.root_run(),
      snapshot.flow.cycles.last().unwrap(),
      snapshot.flow.runtime(),
    )
    .unwrap()
}
fn next_node(snapshot: &FactoryRunSnapshot) -> FactoryKey {
  match progress(snapshot) {
    FlowProgress::Node(node) => node,
    other => panic!("expected next node, got {other:?}"),
  }
}

async fn admitted_issue(
  kind: &str,
  size: String,
  component: &str,
  priority: &str,
  reproducibility: &str,
) -> (
  DeliveryFixture,
  Arc<testing::InMemoryProjectStore>,
  IssueRevision,
  IssueExecutionRequest,
) {
  admitted_issue_with_threshold(kind, size, component, priority, reproducibility, None).await
}

async fn admitted_issue_with_threshold(
  kind: &str,
  size: String,
  component: &str,
  priority: &str,
  reproducibility: &str,
  threshold: Option<&str>,
) -> (
  DeliveryFixture,
  Arc<testing::InMemoryProjectStore>,
  IssueRevision,
  IssueExecutionRequest,
) {
  admitted_issue_for_release("v4", kind, size, component, priority, reproducibility, threshold).await
}

async fn admitted_issue_for_release(
  release: &str,
  kind: &str,
  size: String,
  component: &str,
  priority: &str,
  reproducibility: &str,
  threshold: Option<&str>,
) -> (
  DeliveryFixture,
  Arc<testing::InMemoryProjectStore>,
  IssueRevision,
  IssueExecutionRequest,
) {
  let f = match release {
    "v10" | "v11" | "v12" => delivery_fixture_for(release::REPOSITORY_NEUTRAL_DELIVERY_GATE_BUDGET).await,
    _ => delivery_fixture().await,
  };
  let issues = properties(f.project).await;
  if threshold.is_some() {
    let mut definition = issues.issue_properties(f.project, None).await.unwrap().definition;
    definition.sizes.insert(
      0,
      IssuePropertyChoice {
        id: "xs".into(),
        name: "Extra small".into(),
        retired: false,
      },
    );
    definition.sizes.push(IssuePropertyChoice {
      id: "xl".into(),
      name: "Extra large".into(),
      retired: false,
    });
    issues
      .publish_issue_properties(testing::management_mutation(PublishIssueProperties {
        intent: PublishIssuePropertiesIntent {
          project_id: f.project,
          expected_version: 1,
          definition,
        },
        idempotency_key: "custom-delivery-sizes".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      }))
      .await
      .unwrap();
  }
  if reproducibility == "reproduced" {
    let current = issues.issue_properties(f.project, None).await.unwrap();
    let mut definition = current.definition;
    definition.classification = Default::default();
    let property = definition.properties.iter_mut().find(|p| p.id == "repro").unwrap();
    if let IssuePropertyKind::Choice { choices } = &mut property.kind {
      choices.push(IssuePropertyChoice {
        id: "reproduced".into(),
        name: "Reproduced".into(),
        retired: false,
      });
    }
    issues
      .publish_issue_properties(testing::management_mutation(PublishIssueProperties {
        intent: PublishIssuePropertiesIntent {
          project_id: f.project,
          expected_version: current.version,
          definition,
        },
        idempotency_key: "ordinary-reproduction-choice".parse().unwrap(),
        published_at: Timestamp::from_unix_millis(2).unwrap(),
      }))
      .await
      .unwrap();
  }
  let mut selection = issue_selection_version(&f, release).await;
  selection.issue_snapshot = Some(if let Some(threshold) = threshold {
    serde_json::from_value(
      serde_json::json!({"definition_version":2,"admission":issue_input().admission,
      "choice_thresholds":{"requirements_needed":threshold}}),
    )
    .expect("Delivery accepts an explicit Project size threshold")
  } else {
    issue_input()
  });
  selection.issue_snapshot.as_mut().unwrap().definition_version =
    issues.issue_properties(f.project, None).await.unwrap().version;
  let resolved = AuthorizedQueryHandler::new(
    f.policy.clone(),
    Arc::new(
      FactoryPresetHandlers::new(f.store.clone(), f.policy.clone())
        .with_repositories(f.reader.clone())
        .with_issue_properties(issues.clone()),
    ),
  )
  .handle_query(
    &f.context,
    ResolveFactoryPresetQuery {
      project_id: f.project,
      selection: selection.clone(),
    },
  )
  .await
  .unwrap();
  assert!(resolved.diagnostics.is_empty(), "{:?}", resolved.diagnostics);
  let flow = AuthorizedCommandHandler::new(
    f.policy.clone(),
    Arc::new(
      FactoryFlowDefinitionHandlers::new(
        Arc::new(PublicationChoices::for_publication(f.installed.clone())),
        f.policy.clone(),
      )
      .with_issue_properties(issues.clone()),
    ),
  )
  .handle_command(
    &f.context,
    CreateFactoryFlowDefinitionCommand {
      id: selection.flow_id.unwrap(),
      project_id: f.project,
      draft: resolved.flow.unwrap(),
      idempotency_key: "delivery-route-flow".parse().unwrap(),
      published_at: Timestamp::from_unix_millis(2).unwrap(),
    },
  )
  .await
  .unwrap()
  .publication
  .flow;
  let config_id = selection.configuration_id.unwrap();
  let mut configuration = resolved.configuration.unwrap();
  assert!(
    !configuration.enabled,
    "resolving a Delivery preset must never activate it"
  );
  configuration.enabled = true;
  configuration.flow = Some(flow);
  seed_permitted_configuration(
    &f.store,
    PublishedFactoryConfiguration {
      configuration: FactoryConfiguration::publish(
        config_id,
        FactoryConfigurationVersion::INITIAL,
        f.project,
        FactoryDigest::from_bytes([53; 32]),
        configuration,
        &f.installed,
      )
      .unwrap(),
      published_at: Timestamp::from_unix_millis(3).unwrap(),
    },
  )
  .unwrap();
  let repository = selection.repository.unwrap();
  f.store.seed_repository_version(f.repository.clone()).unwrap();
  let issue = AuthorizedCommandHandler::new(
    f.policy.clone(),
    Arc::new(IssueHandlers::new(issues.clone(), f.policy.clone())),
  )
  .handle_command(
    &f.context,
    CreateIssueCommand {
      intent: CreateIssueIntent {
        project_id: f.project,
        content: IssueContent {
          title: "Deliver a feature".into(),
          description: "Original task".into(),
          acceptance: Some("Feature meets its acceptance checks".into()),
          priority: Some(IssuePriority::Choice(priority.into())),
        },
        planning: IssuePlanning {
          definition_version: issues.issue_properties(f.project, None).await.unwrap().version,
          issue_type: Some(kind.into()),
          size: Some(size),
          component: Some(component.into()),
          values: [
            ("impact", "advisory"),
            ("risk", "low"),
            ("route", "requirements"),
            ("repro", reproducibility),
          ]
          .into_iter()
          .map(|(k, v)| (k.into(), IssuePropertyValue::Choice(v.into())))
          .collect(),
          ..Default::default()
        },
      },
      idempotency_key: "delivery-route-issue".parse().unwrap(),
      created_at: Timestamp::from_unix_millis(4).unwrap(),
    },
  )
  .await
  .unwrap()
  .issue;
  let request = AuthorizedCommandHandler::new(
    f.policy.clone(),
    Arc::new(IssueExecutionHandlers::new(
      issues.clone(),
      f.store.clone(),
      f.policy.clone(),
    )),
  )
  .handle_command(
    &f.context,
    RequestIssueExecutionCommand {
      intent: RequestIssueExecutionIntent {
        expected_snapshot_digest: None,
        project_id: f.project,
        issue_id: issue.id,
        expected_version: issue.version,
        target: IssueExecutionTarget {
          predecessor_run: None,
          configuration_id: config_id,
          configuration_version: FactoryConfigurationVersion::INITIAL,
          repository_id: repository.id,
          repository_version: repository.version,
          source: octacity_server_domain::RepositorySourceSelection::ExactRevision("0123456789abcdef".parse().unwrap()),
          mapping: IssueExecutionMapping::TitleDescriptionAcceptanceV1,
        },
        classification: None,
      },
      idempotency_key: "delivery-route-request".parse().unwrap(),
      requested_at: Timestamp::from_unix_millis(5).unwrap(),
    },
  )
  .await
  .unwrap()
  .request;
  let published = AuthorizedCommandHandler::new(
    f.policy.clone(),
    Arc::new(IssueExecutionPublisher::new(
      issues.clone(),
      f.store.clone(),
      Arc::new(crate::management::tests::project_text_intake_tests::DocumentBytes::default()),
      Arc::new(crate::factory::admission::tests::factory_admission_tests::RecordingResolver::default()),
      f.policy.clone(),
      crate::factory_node_test_support::clock(),
    )),
  )
  .handle_command(
    &f.context,
    PublishIssueExecutionCommand::new(
      f.project,
      issue.id,
      request.id,
      WorkClassification::new(WorkPriority::new(1).unwrap(), RiskClass::High, Default::default()),
    ),
  )
  .await
  .unwrap();
  (f, issues, issue, published)
}

#[test]
fn published_delivery_rework_enters_coder_and_requires_fresh_validation() {
  run_ready(async {
    let (f, _, _, published) = admitted_issue_for_release(
      "v12",
      "feature_request",
      "xs".into(),
      "compiler",
      "low",
      "not_applicable",
      Some("small"),
    )
    .await;
    let run = published.association.unwrap().run_id;
    let mut snapshot = f.store.factory_run_snapshot(run).await.unwrap();
    let rework_schema = snapshot
      .admitted_flow
      .data_schemas()
      .iter()
      .find(|schema| {
        schema.reference().identity() == &key(PR_REWORK_SOURCE) && schema.reference().version() == &key("v2")
      })
      .unwrap()
      .clone();
    let FlowValueSchema::Object { fields } = rework_schema.shape() else {
      panic!("expected an object for PR rework");
    };
    let FlowValueSchema::Object { fields } = fields[&key("material")].value() else {
      panic!("expected an object for retained verifier material");
    };
    let definition = snapshot
      .admitted_flow
      .closure()
      .definition(snapshot.admitted_flow.closure().root())
      .unwrap()
      .clone();
    let coder_schema = definition.node(&key("implementation")).unwrap().input_schema().unwrap();
    let FlowValueSchema::Object { fields: coder_fields } =
      snapshot.admitted_flow.data_schema(coder_schema).unwrap().shape()
    else {
      panic!("expected an object for Coder");
    };
    assert_eq!(
      fields[&key("accepted")].value(),
      coder_fields[&key("accepted")].value(),
      "rework must accept exactly the configured Issue summary",
    );
    let entry = definition.node(&key("pr_rework_entry")).unwrap();
    let gate = FlowGateProgram::from_node(entry).unwrap();
    let target = FactoryNodeTarget {
      flow_run_id: snapshot.admitted_flow.root_run().id(),
      cycle_id: snapshot.flow.cycles.last().unwrap().id(),
      node: entry.key().clone(),
    };
    let mut rework = serde_json::json!({
      "head": "0123456789abcdef",
      "branch": "refs/heads/factory/rework",
      "origin_run": run,
      "publication": FactoryDigest::from_bytes([61; 32]),
      "triggers": [FactoryDigest::from_bytes([62; 32])],
      "remediation": ["Keep the stable ordering."],
    });
    snapshot.flow.data.incoming = vec![
      FlowIncomingData::new(
        &snapshot.work,
        &snapshot.admitted_flow,
        FlowPayload::new(&rework_schema, rework.clone()).unwrap(),
      )
      .unwrap(),
    ];
    let input = prepare_factory_flow_input(&snapshot, &target).unwrap();
    assert_eq!(
      gate.select(input.payload()).unwrap(),
      key("pr_rework_inputs_unavailable")
    );
    let inventory = FactoryArtifactReference::new(
      octacity_server_domain::ArtifactId::generate(),
      FactoryDigest::from_bytes([64; 32]),
      100,
    )
    .unwrap();
    let retained_manifest = snapshot.work.artifacts().acceptance().clone();
    rework["material"] = serde_json::json!({
      "accepted": {
        "work_kind":"feature_request","size":"xs","risk":"low","recommended_route":"requirements",
        "component":"compiler","severity":"low","dependencies":[],"priority":"low","reproducibility":"not_applicable"
      },
      "inventory": inventory,
      "retained_manifest": retained_manifest,
      "classes": ["protected"],
      "accepted_contract": FactoryDigest::from_bytes([63;32]),
      "verification": FactoryDigest::from_bytes([65;32]),
    });
    let mut other_head = rework.clone();
    other_head["head"] = serde_json::json!("another-head");
    let prepare = |snapshot: &mut FactoryRunSnapshot, value| {
      snapshot.flow.data.incoming = vec![
        FlowIncomingData::new(
          &snapshot.work,
          &snapshot.admitted_flow,
          FlowPayload::new(&rework_schema, value).unwrap(),
        )
        .unwrap(),
      ];
      prepare_factory_flow_input(snapshot, &target).unwrap()
    };
    assert_eq!(
      gate.select(prepare(&mut snapshot, other_head).payload()).unwrap(),
      key("pr_rework_head_mismatch")
    );
    let input = prepare(&mut snapshot, rework);
    let claim =
      crate::factory::execution::tests::factory_requirements_tests::claim_run(f.store.as_ref(), run, 20).await;
    let ownership = FactoryClaimOwnership::new(claim.owner, claim.claim);
    let at = Timestamp::from_unix_millis(21).unwrap();
    let attempt = NodeAttempt::new(
      snapshot.admitted_flow.root_run(),
      snapshot.flow.cycles.last().unwrap(),
      &definition,
      NodeAttemptInput {
        id: NodeAttemptId::generate(),
        node_key: entry.key().clone(),
        node_kind: entry.kind(),
        number: NodeAttemptNumber::INITIAL,
        input_digest: input.digest().unwrap(),
        budget: entry.budget(),
        started_at: at,
        deadline: ownership.claim().expires_at(),
        execution: NodeExecutionIdentity::BuiltIn,
        ownership: ownership.clone(),
      },
    )
    .unwrap();
    let output_schema = snapshot
      .admitted_flow
      .data_schema(entry.outcome(&key("pr_rework")).unwrap().schema())
      .unwrap();
    let record = gate.record(&input, &attempt, &definition, output_schema, at).unwrap();
    snapshot.flow.completions.push(
      record
        .completion(&attempt, &definition, ownership, BudgetUsage::default(), at)
        .unwrap(),
    );
    snapshot.flow.attempts.push(attempt);
    snapshot.flow.data.inputs.push(input);
    snapshot.flow.data.records.push(record);
    let coder = prepare_factory_flow_input(
      &snapshot,
      &FactoryNodeTarget {
        node: key("implementation"),
        ..target
      },
    )
    .unwrap();
    assert_eq!(
      coder.subject().repository().unwrap().base_revision().as_str(),
      "0123456789abcdef"
    );
    assert_eq!(
      coder.payload().value()["remediation"],
      serde_json::json!(["Keep the stable ordering."])
    );
    assert!(coder.payload().value().get("parent").is_none());
    assert_eq!(
      coder.payload().value()["retained_deliverable_manifest"],
      serde_json::json!(retained_manifest),
    );
    assert!(
      !serde_json::to_string(&coder)
        .unwrap()
        .contains(&inventory.artifact_id().to_string())
    );

    let correction = definition.node(&key("implementation_rework_entry")).unwrap();
    let previous = serde_json::json!({
      "original": coder.payload().value(),
      "candidate": {
        "candidate_revision": "corrected-candidate",
        "candidate_digest": FactoryDigest::from_bytes([66; 32]),
      },
      "manifest": inventory,
      "bundle": inventory,
      "acceptance": snapshot.work.artifacts().acceptance(),
      "implementation_report": inventory,
      "failure": {"review": {"findings": ["Keep the error on the new path."]}},
    });
    let complete = |source| {
      correction
        .input_binding()
        .unwrap()
        .mapping()
        .project_raw(&source)
        .unwrap()
    };
    let ordinary_correction = complete(previous.clone());
    assert!(ordinary_correction.get("pr_remediation").is_none());
    let mut previous = previous;
    previous["pr_remediation"] = coder.payload().value()["remediation"].clone();
    let retry = complete(previous);
    assert_eq!(retry["parent"]["candidate_revision"], "corrected-candidate");
    assert_eq!(
      retry["retained_deliverable_manifest"],
      serde_json::json!(retained_manifest)
    );
    assert_eq!(
      retry["pr_remediation"],
      serde_json::json!(["Keep the stable ordering."])
    );
    assert_eq!(
      retry["remediation"],
      serde_json::json!(["Keep the error on the new path."])
    );
    let coder_schema = snapshot.admitted_flow.data_schema(coder_schema).unwrap();
    let binding = definition
      .node(&key("implementation"))
      .unwrap()
      .context_binding()
      .unwrap();
    assert!(binding.capture_on_work_base(&FlowPayload::new(coder_schema, retry).unwrap()));
    assert!(!binding.capture_on_work_base(&FlowPayload::new(coder_schema, ordinary_correction).unwrap()));

    let route = |node: &str, outcome: &str| {
      definition
        .transitions()
        .iter()
        .find(|edge| edge.predecessor() == &key(node) && edge.outcome() == &key(outcome))
        .unwrap()
        .target()
        .clone()
    };
    assert_eq!(
      route("pr_rework_entry", "pr_rework"),
      FlowTransitionTarget::Node(key("implementation"))
    );
    assert_eq!(
      route("implementation_result_gate", "continue"),
      FlowTransitionTarget::Node(key("review"))
    );
    assert_eq!(
      route("code_review_gate", "accepted"),
      FlowTransitionTarget::Node(key("protected_validation"))
    );
    assert_eq!(
      route("protected_validation_gate", "rework_verified"),
      FlowTransitionTarget::Terminal(key("pr_rework_verified"))
    );
  });
}

#[test]
fn published_delivery_rework_entry_preserves_ordinary_issue_routing() {
  run_ready(async {
    for (release, entry) in [("v10", "reproduction-needed"), ("v11", "pr_rework_entry")] {
      let (f, issues, issue, published) = admitted_issue_for_release(
        release,
        "feature_request",
        "small".into(),
        "compiler",
        "low",
        "not_applicable",
        None,
      )
      .await;
      let run = published.association.unwrap().run_id;
      let frozen = f.store.factory_run_snapshot(run).await.unwrap();
      assert_eq!(next_node(&frozen), key(entry));
      let rework_schema = PrReworkIntent::schema();
      assert_eq!(
        frozen
          .admitted_flow
          .closure()
          .accepts_incoming_schema(rework_schema.reference()),
        release == "v11"
      );
      if release == "v11" {
        let target = FactoryNodeTarget {
          flow_run_id: frozen.admitted_flow.root_run().id(),
          cycle_id: frozen.flow.cycles.last().unwrap().id(),
          node: key(entry),
        };
        let definition = frozen
          .admitted_flow
          .closure()
          .definition(frozen.admitted_flow.closure().root())
          .unwrap();
        let gate = FlowGateProgram::from_node(definition.node(&target.node).unwrap()).unwrap();
        let source = prepare_factory_flow_input(&frozen, &target).unwrap();
        assert_eq!(gate.select(source.payload()).unwrap(), key("initial_delivery"));
        let rework = serde_json::json!({
          "head": "0123456789abcdef",
          "branch": "factory/follow-up",
          "origin_run": run,
          "publication": FactoryDigest::from_bytes([61; 32]),
          "triggers": [FactoryDigest::from_bytes([62; 32])],
        });
        let mut rework_run = frozen.clone();
        rework_run.flow.data.incoming = vec![
          FlowIncomingData::new(
            &frozen.work,
            &frozen.admitted_flow,
            FlowPayload::new(&rework_schema, rework.clone()).unwrap(),
          )
          .unwrap(),
        ];
        let prepared = prepare_factory_flow_input(&rework_run, &target).unwrap();
        assert_eq!(prepared.payload().value()["rework"], rework);
        assert_eq!(
          gate.select(prepared.payload()).unwrap(),
          key("pr_rework_pending_execution")
        );
      }
      change_issue(issues.as_ref(), &issue).await;
      let after = advance_gates(&f, run, 40).await;
      assert_eq!(next_node(&after), key("protected_tests"));
      assert_eq!(after.flow.data.incoming, frozen.flow.data.incoming);
    }
  });
}

#[test]
fn issue_delivery_size_threshold_routes_the_frozen_project_order() {
  run_ready(async {
    for (size, threshold, expected) in [
      ("xs", "large", "protected_tests"),
      ("medium", "large", "protected_tests"),
      ("large", "large", "specification_author"),
      ("xl", "large", "specification_author"),
      ("small", "small", "specification_author"),
      ("large", "xl", "protected_tests"),
      ("xl", "xl", "specification_author"),
    ] {
      let (f, issues, issue, admitted) = admitted_issue_with_threshold(
        "feature_request",
        size.into(),
        "compiler",
        "low",
        "not_applicable",
        Some(threshold),
      )
      .await;
      let mut definition = issues.issue_properties(f.project, None).await.unwrap().definition;
      definition.sizes.reverse();
      issues
        .publish_issue_properties(testing::management_mutation(PublishIssueProperties {
          intent: PublishIssuePropertiesIntent {
            project_id: f.project,
            expected_version: 2,
            definition,
          },
          idempotency_key: "reordered-size-catalog".parse().unwrap(),
          published_at: Timestamp::from_unix_millis(30).unwrap(),
        }))
        .await
        .unwrap();
      let snapshot = advance_gates(&f, admitted.association.unwrap().run_id, 31).await;
      assert_eq!(
        next_node(&snapshot),
        key(expected),
        "{size} follows its published threshold after reordering"
      );
      assert_eq!(snapshot.flow.data.incoming[0].payload().value()["size"], size);
      assert_eq!(issue.planning.size.as_deref(), Some(size));
    }
  });
}

#[test]
fn issue_delivery_routes_the_original_small_feature_after_issue_edits() {
  run_ready(async {
    let (f, issues, issue, published) = admitted_issue(
      "feature_request",
      String::from("small"),
      "compiler",
      "low",
      "not_applicable",
    )
    .await;
    let run = published.association.unwrap().run_id;
    let frozen = f.store.factory_run_snapshot(run).await.unwrap();
    assert_eq!(frozen.flow.data.incoming[0].payload().value()["size"], "small");
    change_issue(issues.as_ref(), &issue).await;
    let after = advance_gates(&f, run, 40).await;
    let record = after
      .flow
      .data
      .records
      .iter()
      .find(|record| record.input().node() == &key("requirements_review_policy"))
      .expect("frozen small feature reaches requirements policy");
    assert_eq!(record.outcome(), &key("automatic"));
    assert_eq!(record.payload().value()["size"], "small");
    assert!(
      !after
        .flow
        .data
        .inputs
        .iter()
        .any(|input| input.node() == &key("specification_author"))
    );
    assert_eq!(next_node(&after), key("protected_tests"));
    assert_eq!(after.work, frozen.work);
    assert_eq!(after.flow.data.incoming, frozen.flow.data.incoming);
  });
}

// Stop at the ordinary external-execution boundary; these tests qualify routing,
// while the shared delivery owner tests qualify Build proofs and publication.
async fn advance_gates(f: &DeliveryFixture, run: FactoryRunId, started_at: i64) -> FactoryRunSnapshot {
  let claim =
    crate::factory::execution::tests::factory_requirements_tests::claim_run(f.store.as_ref(), run, started_at).await;
  let owner = FactoryFlowRunner::new(
    f.store.clone(),
    Arc::new(crate::factory_flow_tests::FakePending),
    Arc::new(GateInputs),
    crate::factory_node_test_support::clock(),
  );
  for tick in started_at + 1..started_at + 40 {
    let state = f.store.factory_run_snapshot(run).await.unwrap();
    let FlowProgress::Node(next) = progress(&state) else {
      return state;
    };
    if !matches!(
      state
        .admitted_flow
        .closure()
        .definition(state.admitted_flow.closure().root())
        .unwrap()
        .node(&next)
        .unwrap()
        .kind(),
      FlowNodeKind::DeterministicGate | FlowNodeKind::HumanGate
    ) {
      return state;
    }
    let step = crate::factory_node_test_support::reconcile_admission_then_observe(
      &owner,
      f.store.as_ref(),
      run,
      claim.id,
      Timestamp::from_unix_millis(tick).unwrap(),
    )
    .await
    .unwrap();
    if step == FactoryFlowStep::Waiting {
      return f.store.factory_run_snapshot(run).await.unwrap();
    }
  }
  panic!("delivery must reach an external stage or human gate");
}

#[test]
fn issue_delivery_routes_frozen_kind_size_component_and_priority() {
  run_ready(async {
    for (kind, size, component, priority, repro, target) in [
      (
        "feature_request",
        String::from("small"),
        "api",
        "high",
        "not_applicable",
        "protected_tests",
      ),
      (
        "feature_request",
        String::from("medium"),
        "compiler",
        "high",
        "not_applicable",
        "protected_tests",
      ),
      (
        "feature_request",
        String::from("medium"),
        "api",
        "low",
        "not_applicable",
        "protected_tests",
      ),
      (
        "feature_request",
        String::from("medium"),
        "api",
        "high",
        "not_applicable",
        "requirements_review",
      ),
      (
        "feature_request",
        String::from("medium"),
        "api",
        "blocker",
        "not_applicable",
        "requirements_review",
      ),
      (
        "feature_request",
        String::from("large"),
        "compiler",
        "low",
        "not_applicable",
        "specification_author",
      ),
      (
        "defect",
        String::from("small"),
        "compiler",
        "low",
        "unknown",
        "reproduction",
      ),
      (
        "defect",
        String::from("small"),
        "compiler",
        "low",
        "reproduced",
        "reproduction",
      ),
      (
        "defect",
        String::from("large"),
        "api",
        "high",
        "needs_input",
        "review-reproduction",
      ),
    ] {
      let (f, issues, issue, published) = admitted_issue(kind, size.clone(), component, priority, repro).await;
      let run = published.association.unwrap().run_id;
      let frozen = f.store.factory_run_snapshot(run).await.unwrap();
      change_issue(issues.as_ref(), &issue).await;
      let after = advance_gates(&f, run, 40).await;
      assert_eq!(
        next_node(&after),
        key(target),
        "{kind}/{size:?}/{component}/{priority}/{repro}"
      );
      assert_eq!(after.work, frozen.work);
      assert_eq!(after.flow.data.incoming, frozen.flow.data.incoming);
      assert!(
        after.flow.data.build_intents.is_empty(),
        "gates cannot start unselected stages"
      );
      if target == "protected_tests" || target == "requirements_review" {
        let policy = after
          .flow
          .data
          .records
          .iter()
          .find(|r| r.input().node() == &key("requirements_review_policy"))
          .unwrap();
        assert_eq!(
          policy.outcome(),
          &key(if target == "protected_tests" {
            "automatic"
          } else {
            "review"
          })
        );
        assert_eq!(policy.payload().value()["priority"], priority);
        assert_eq!(policy.payload().value()["component"], component);
        assert_eq!(policy.payload().value()["size"], serde_json::to_value(size).unwrap());
        assert!(
          !after
            .flow
            .data
            .inputs
            .iter()
            .any(|i| i.node() == &key("specification_author"))
        );
      }
    }
  });
}

#[test]
fn issue_delivery_human_acceptance_retains_the_reviewed_issue_after_edits() {
  run_ready(async {
    for disposition in [FlowHumanDisposition::Resume, FlowHumanDisposition::Abort] {
      let (f, issues, issue, published) = admitted_issue(
        "feature_request",
        String::from("medium"),
        "api",
        "high",
        "not_applicable",
      )
      .await;
      let run = published.association.unwrap().run_id;
      let initial = f.store.factory_run_snapshot(run).await.unwrap();
      issues
        .edit_issue(testing::management_mutation(EditIssue {
          intent: EditIssueIntent {
            project_id: f.project,
            id: issue.id,
            expected_version: issue.version,
            content: IssueContent {
              priority: Some(IssuePriority::Choice("low".into())),
              ..issue.content
            },
          },
          idempotency_key: "lower-live-priority".parse().unwrap(),
          edited_at: Timestamp::from_unix_millis(31).unwrap(),
        }))
        .await
        .unwrap();
      let selected = advance_gates(&f, run, 40).await;
      assert_eq!(next_node(&selected), key("requirements_review"));
      let owner = FactoryFlowRunner::new(
        f.store.clone(),
        Arc::new(crate::factory_flow_tests::FakePending),
        Arc::new(GateInputs),
        crate::factory_node_test_support::clock(),
      );
      let claim = selected.current_claim.unwrap().id;
      for tick in 81..85 {
        crate::factory_node_test_support::reconcile_admission_then_observe(
          &owner,
          f.store.as_ref(),
          run,
          claim,
          Timestamp::from_unix_millis(tick).unwrap(),
        )
        .await
        .unwrap();
      }
      let waiting = f.store.factory_run_snapshot(run).await.unwrap();
      let attempt = waiting
        .flow
        .attempts
        .iter()
        .find(|a| a.node_key() == &key("requirements_review"))
        .unwrap();
      let input = waiting
        .flow
        .data
        .inputs
        .iter()
        .find(|i| i.digest().unwrap() == attempt.input_digest())
        .unwrap();
      assert_eq!(input.payload().value()["priority"], "high");
      assert_eq!(input.payload().value()["size"], "medium");
      assert!(
        waiting.flow.data.build_intents.is_empty(),
        "pending approval cannot dispatch tests"
      );
      assert_eq!(
        owner
          .reconcile_flow(run, claim, Timestamp::from_unix_millis(90).unwrap())
          .await
          .unwrap(),
        FactoryFlowStep::Waiting
      );
      assert_eq!(f.store.factory_run_snapshot(run).await.unwrap(), waiting);
      review_requirements(f.store.clone(), &waiting, disposition, 110).await;
      let after = advance_gates(&f, run, 120).await;
      if disposition == FlowHumanDisposition::Resume {
        assert_eq!(next_node(&after), key("protected_tests"));
        let accepted = after
          .flow
          .data
          .records
          .iter()
          .find(|r| r.input().node() == &key("requirements_approved"))
          .unwrap();
        let contract = AcceptedWorkContract::freeze(
          &after.work,
          &after.admitted_flow,
          &after.flow.data,
          after.flow.runtime(),
          accepted.node_attempt_id(),
        )
        .unwrap();
        assert_eq!(contract.work(), &initial.work);
        assert_eq!(accepted.payload().value(), input.payload().value());
      } else {
        assert!(
          matches!(progress(&after),FlowProgress::Terminal {key:terminal,..} if terminal==key("needs_correction"))
        );
        assert!(
          !after
            .flow
            .data
            .records
            .iter()
            .any(|r| r.input().node() == &key("requirements_approved"))
        );
      }
      assert!(after.flow.data.build_intents.is_empty());
      assert_eq!(after.work, initial.work);
      assert_eq!(after.flow.data.incoming, initial.flow.data.incoming);
    }
  });
}

async fn change_issue(issues: &testing::InMemoryProjectStore, issue: &IssueRevision) {
  let kind = issue.planning.issue_type.as_deref().unwrap();
  let size = issue.planning.size.as_ref().unwrap();
  let component = issue.planning.component.as_deref().unwrap();
  let Some(IssuePriority::Choice(priority)) = &issue.content.priority else {
    panic!("Project priority")
  };
  let changed = issues
    .edit_issue(testing::management_mutation(EditIssue {
      intent: EditIssueIntent {
        project_id: issue.project_id,
        id: issue.id,
        expected_version: issue.version,
        content: IssueContent {
          priority: Some(IssuePriority::Choice(
            if priority == "low" { "high" } else { "low" }.into(),
          )),
          ..issue.content.clone()
        },
      },
      idempotency_key: "change-priority".parse().unwrap(),
      edited_at: Timestamp::from_unix_millis(31).unwrap(),
    }))
    .await
    .unwrap()
    .issue;
  let mut planning = changed.planning.clone();
  planning.size = Some(if size == "large" {
    String::from("small")
  } else {
    String::from("large")
  });
  planning.component = Some(if component == "api" { "compiler" } else { "api" }.into());
  planning.issue_type = Some(if kind == "defect" { "feature_request" } else { "defect" }.into());
  planning.values.insert(
    "repro".into(),
    IssuePropertyValue::Choice(if kind == "defect" { "not_applicable" } else { "unknown" }.into()),
  );
  issues
    .edit_issue_planning(testing::management_mutation(EditIssuePlanning {
      intent: EditIssuePlanningIntent {
        project_id: issue.project_id,
        id: issue.id,
        expected_version: changed.version,
        planning,
      },
      assignees: Default::default(),
      idempotency_key: "change-routing".parse().unwrap(),
      edited_at: Timestamp::from_unix_millis(32).unwrap(),
    }))
    .await
    .unwrap();
}

async fn review_requirements(
  store: Arc<testing::InMemoryFactoryConfigurationStore>,
  waiting: &FactoryRunSnapshot,
  disposition: FlowHumanDisposition,
  requested_at: i64,
) {
  let run = waiting.run.id();
  let attempt = waiting
    .flow
    .attempts
    .iter()
    .find(|a| a.node_key() == &key("requirements_review"))
    .unwrap();
  let operator = ManagementRequestContext::new(
    ManagementActor::authenticated("requirements-reviewer").unwrap(),
    crate::ManagementSecurityScope::new("review-tests").unwrap(),
    ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap(),
    ManagementRequestAttributes::new(ManagementIngress::VerifiedIdentity, None),
  )
  .unwrap();
  let controls = FactoryControlHandlers::new(store);
  let grant = ManagementAuthorizationGrant::new(ManagementVisibility::all());
  assert!(
    controls
      .execute_management_command(
        &operator,
        &grant,
        SubmitFactoryNodeResponseCommand {
          run_id: run,
          node_attempt_id: attempt.id(),
          outcome: key("approved"),
          value: serde_json::json!({"operation":"escalation","disposition":"resume","reason":"untyped bypass"}),
          expected_version: waiting.run.version(),
          idempotency_key: "generic-response".parse().unwrap(),
          requested_at: Timestamp::from_unix_millis(requested_at).unwrap()
        }
      )
      .await
      .is_err()
  );
  controls
    .execute_management_command(
      &operator,
      &grant,
      ConfirmFactoryNodeOperationCommand {
        run_id: run,
        node_attempt_id: attempt.id(),
        operation: FlowHumanOperation::Escalation,
        disposition,
        reason: FactoryText::new("Review the exact retained requirements").unwrap(),
        expected_version: waiting.run.version(),
        idempotency_key: "review-requirements".parse().unwrap(),
        requested_at: Timestamp::from_unix_millis(requested_at).unwrap(),
      },
    )
    .await
    .unwrap();
}

#[test]
fn issue_delivery_does_not_treat_unattributed_dependencies_as_an_empty_list() {
  run_ready(async {
    let (f, issues, issue, published) = admitted_issue(
      "feature_request",
      String::from("small"),
      "compiler",
      "low",
      "not_applicable",
    )
    .await;
    let original = f
      .store
      .factory_run_snapshot(published.association.unwrap().run_id)
      .await
      .unwrap();
    // Restore a legacy revision with dependency data but no assessment origin.
    // A real claim must still pass the ordinary classification applicability checks.
    let mut retained = issue.clone();
    retained.version = issue.version.next().unwrap();
    retained.updated_at = Timestamp::from_unix_millis(31).unwrap();
    retained
      .classification
      .dependencies
      .push(IssueClassificationDependencyReference {
        work_id: original.work.id(),
        run_id: original.run.id(),
        work_digest: phase_pool_work_digest(&original),
        terminal: key("done"),
      });
    issues.seed_retained_issue_revision(retained.clone()).unwrap();
    let before = f.store.mutation_evidence_counts().await;
    let error = AuthorizedCommandHandler::new(
      f.policy.clone(),
      Arc::new(IssueExecutionHandlers::new(
        issues.clone(),
        f.store.clone(),
        f.policy.clone(),
      )),
    )
    .handle_command(
      &f.context,
      RequestIssueExecutionCommand {
        intent: RequestIssueExecutionIntent {
          expected_snapshot_digest: None,
          project_id: f.project,
          issue_id: issue.id,
          expected_version: retained.version,
          target: published.intent.target,
          classification: None,
        },
        idempotency_key: "unattributed-dependencies".parse().unwrap(),
        requested_at: Timestamp::from_unix_millis(32).unwrap(),
      },
    )
    .await
    .expect_err("nonempty dependency claims cannot bypass their assessment");
    let Some(ApplicationError::FactoryValidation(report)) = error.application() else {
      panic!("expected snapshot diagnostics: {error:?}")
    };
    assert_eq!(report.errors[0].field, "/issue_snapshot/fields/dependencies");
    assert_eq!(report.errors[0].code, "issue_snapshot_inapplicable");
    assert_eq!(f.store.mutation_evidence_counts().await, before);
  });
}
