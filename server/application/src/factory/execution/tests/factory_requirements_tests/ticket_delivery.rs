//! Ticket-delivery qualification against the common Factory owner.
use super::*;
use crate::{FactoryFlowActionPlugin, FactoryNodeExecutor as _};

fn delivery_context() -> ManagementRequestContext {
  ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap())
}

fn delivery_requirements_template(extra_parts: &[&str]) -> FlowDefinitionTemplate {
  requirements_template(extra_parts, false)
}

fn requirements_template(extra_parts: &[&str], issue_input: bool) -> FlowDefinitionTemplate {
  let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../config/factory");
  let manifest = std::fs::read(root.join("presets/ticket-delivery/requirements-v1.json"))
    .expect("ticket delivery provides a configurable requirements Flow");
  let mut manifest: Value = serde_json::from_slice(&manifest).unwrap();
  let diagnostics = issue_input || extra_parts.contains(&"presets/ticket-delivery/implementation-capture-gate-v2.json");
  if diagnostics {
    let parts = manifest["parts"].as_array_mut().unwrap();
    parts.push(json!("flows/base-flow/schemas/public_check_results.json"));
    let summary = parts
      .iter_mut()
      .find(|part| *part == "flows/base-flow/schemas/summary.json")
      .unwrap();
    *summary = json!("flows/base-flow/schemas/summary_public_checks.json");
  }
  if issue_input {
    manifest["parts"]
      .as_array_mut()
      .unwrap()
      .push(json!("presets/ticket-delivery/specification-accepted-v4.json"));
    for part in manifest["parts"].as_array_mut().unwrap() {
      *part = match part.as_str().unwrap() {
        "flows/base-flow/schemas/summary_public_checks.json" => json!("presets/ticket-delivery/issue-summary-v4.json"),
        "presets/ticket-delivery/requirements-branch-v1.json" => {
          json!("presets/ticket-delivery/requirements-branch-v2.json")
        }
        "presets/ticket-delivery/requirements-approval-v1.json" => {
          json!("presets/ticket-delivery/requirements-approval-v2.json")
        }
        _ => part.clone(),
      };
    }
  }
  manifest["parts"]
    .as_array_mut()
    .unwrap()
    .extend(extra_parts.iter().map(|part| json!(part)));
  // Composed fixture slices can share the same schema part. Import each file
  // once while retaining manifest rejection of conflicting declarations.
  let mut imported = std::collections::BTreeSet::new();
  manifest["parts"]
    .as_array_mut()
    .unwrap()
    .retain(|part| imported.insert(part.as_str().unwrap().to_owned()));
  FlowDefinitionTemplate::from_manifest(&serde_json::to_vec(&manifest).unwrap(), |part| {
    std::fs::read(root.join(part.as_str())).map_err(|_| FactoryError::InvalidConfiguration {
      field: "requirements Flow part",
    })
  })
  .unwrap()
}

fn delivery_requirements_fixture(
  template: FlowDefinitionTemplate,
  triage: Value,
) -> (
  PublishedFactoryAdmission,
  Arc<Execution>,
  Arc<FactoryNodeExecutorRegistry>,
) {
  delivery_fixture_with_profiles(template, triage, |_, _| {})
}

fn delivery_fixture_with_profiles(
  template: FlowDefinitionTemplate,
  triage: Value,
  configure: impl FnMut(&mut FlowTemplateNode, &mut FlowBuildBinding),
) -> (
  PublishedFactoryAdmission,
  Arc<Execution>,
  Arc<FactoryNodeExecutorRegistry>,
) {
  let work = testing::factory_node_journal_contract_fixture().admission.work;
  requirements_fixture_with_work(template, triage, work, configure)
}

/// Qualifies v2 specification capture and human review with an already frozen Issue payload.
/// Admission and edits are exercised by the caller through the ordinary Issue owner.
pub(crate) fn issue_requirements_fixture(
  snapshot: &FactoryRunSnapshot,
) -> (
  PublishedFactoryAdmission,
  Arc<Execution>,
  Arc<FactoryNodeExecutorRegistry>,
) {
  requirements_fixture_with_work(
    requirements_template(&[], true),
    snapshot.flow.data.incoming[0].payload().value().clone(),
    snapshot.work.clone(),
    |_, _| {},
  )
}

fn requirements_fixture_with_work(
  mut template: FlowDefinitionTemplate,
  input: Value,
  work: WorkEnvelope,
  configure: impl FnMut(&mut FlowTemplateNode, &mut FlowBuildBinding),
) -> (
  PublishedFactoryAdmission,
  Arc<Execution>,
  Arc<FactoryNodeExecutorRegistry>,
) {
  // Supply reviewed Issue data at the ordinary entry, keeping the PR router
  // when the same released Flow also supports follow-up Work.
  let issue_entry = ordinary_delivery_entry(&template);
  template
    .nodes
    .iter_mut()
    .find(|node| node.key == issue_entry)
    .unwrap()
    .input_binding = FlowInputBinding::new(
    BTreeMap::new(),
    FlowDataMapping::new(FlowValueMapping::Constant { value: input }).unwrap(),
  )
  .unwrap();
  let (admission, execution) = crate::factory_flow_tests::configured_fixture_with_profiles(template, work, configure);
  let mut execution = Arc::try_unwrap(execution).ok().unwrap();
  execution.output_builder = Some(Arc::new(QualifiedOutputs {
    feedback: None,
    validation: None,
  }));
  let execution = Arc::new(execution);
  let registry = FactoryNodeExecutorRegistry::new(vec![(
    FlowNodeKind::Reasoning,
    NodeExecutionIdentity::External(fixtures_build_tool(&admission)),
    Arc::new(FactoryNodeBuildAdapter::new(execution.clone(), execution.clone())),
  )])
  .unwrap();
  (admission, execution, Arc::new(registry))
}

fn ordinary_delivery_entry(template: &FlowDefinitionTemplate) -> FactoryKey {
  template
    .transitions
    .iter()
    .find_map(|route| {
      if route.predecessor() == &template.entry
        && route.outcome() == &key("initial_delivery")
        && let FlowTransitionTarget::Node(node) = route.target()
      {
        return Some(node.clone());
      }
      None
    })
    .unwrap_or_else(|| template.entry.clone())
}

#[test]
fn ticket_delivery_freezes_requirements_from_the_accepted_triage_size() {
  crate::factory_flow_tests::run_ready(async {
    let template = delivery_requirements_template(&[]);
    for (kind, size) in [
      ("feature_request", "small"),
      ("defect", "medium"),
      ("feature_request", "large"),
      ("defect", "large"),
    ] {
      let summary = json!({
        "work_kind": kind, "size": size, "risk": "high", "admission_risk": "high",
        "recommended_route": "requirements", "research_required": false, "research_accepted": false,
        "component": "api", "severity": "high", "dependencies": [],
      });
      let (admission, execution, registry) = delivery_fixture_with_profiles(
        template.clone(),
        json!({"summary": summary, "priority_assessment": 69}),
        |node, build| {
          if kind == "feature_request" && node.key == key("specification_author") {
            pin_delivery_profile(node, build);
          }
        },
      );
      let store = Arc::new(testing::InMemoryFactoryConfigurationStore::new());
      let audit = testing::management_mutation_with_request((), "delivery-requirements")
        .audit()
        .clone();
      store
        .seed_factory_run(admission.clone(), FactoryDigest::from_bytes([1; 32]), &audit)
        .unwrap();
      let project = admission.work.subject().project_id();
      store.seed_project(project).unwrap();
      store
        .enable_project(
          project,
          testing::factory_profile_selection_capabilities(&admission.flow),
        )
        .unwrap();
      let run = admission.run.id();
      let claim = claim_run(store.as_ref(), run, 10).await;
      let owner = FactoryFlowRunner::new(
        store.clone(),
        registry,
        Arc::new(Inputs),
        crate::factory_node_test_support::clock(),
      )
      .with_profile_catalog(store.clone());
      let mut terminal = None;
      for tick in 31..70 {
        execution.clock.store(tick, Ordering::SeqCst);
        if let FactoryFlowStep::Resolved(outcome) = crate::factory_node_test_support::reconcile_admission_then_observe(
          &owner,
          store.as_ref(),
          run,
          claim.id,
          at(tick),
        )
        .await
        .unwrap()
        {
          terminal = Some(outcome);
          break;
        }
      }
      assert_eq!(terminal, Some(key("ready")), "{kind}/{size}");
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      let record = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|record| record.outcome() == &key("automatic"))
        .unwrap();
      let contract = AcceptedWorkContract::freeze(
        &snapshot.work,
        &snapshot.admitted_flow,
        &snapshot.flow.data,
        snapshot.flow.runtime(),
        record.node_attempt_id(),
      )
      .unwrap();
      assert_eq!(
        contract.work().artifacts().acceptance(),
        admission.work.artifacts().acceptance()
      );
      assert_eq!(
        snapshot.flow.data.build_intents.len(),
        usize::from(size == "large"),
        "{kind}/{size}"
      );
      let result = record.payload().value();
      assert_eq!(result["size"], summary["size"]);
      if size == "large" {
        let specification = &result["specification"];
        let paths = specification["manifest"]["changed_paths"].as_array().unwrap();
        for path in [
          "openspec/changes/api/proposal.md",
          "openspec/changes/api/design.md",
          "openspec/changes/api/tasks.md",
          "openspec/changes/api/specs/api/spec.md",
        ] {
          assert!(paths.iter().any(|item| item["path"] == path), "missing retained {path}");
        }
        let author = snapshot
          .flow
          .data
          .records
          .iter()
          .find(|record| record.input().node() == &key("specification_author"))
          .unwrap();
        let accepted = snapshot
          .flow
          .data
          .records
          .iter()
          .find(|record| record.input().node() == &key("specification_accepted"))
          .unwrap();
        assert_delivery_card(
          &snapshot,
          accepted,
          "Specifications",
          &[
            author.metadata().unwrap()["build"]["outputs"]["change-set-manifest.json"]["artifact"].clone(),
            author.metadata().unwrap()["build"]["outputs"]["change-set.bundle"]["artifact"].clone(),
          ],
        );
        for (field, output) in [
          ("manifest", "change-set-manifest.json"),
          ("bundle", "change-set.bundle"),
        ] {
          assert_eq!(
            specification["artifacts"][field],
            author.metadata().unwrap()["build"]["outputs"][output]["artifact"]
          );
        }
      } else {
        assert!(result.get("specification").is_none());
      }
    }
  });
}

#[test]
fn ticket_delivery_requirements_approval_pins_the_review_before_protected_tests() {
  crate::factory_flow_tests::run_ready(async {
    // Qualify the reusable branch in the same graph as the ordinary Tester.
    let mut template = delivery_requirements_template(&[
      "flows/base-flow/schemas/test_correction_input.json",
      "flows/base-flow/schemas/protected_author_input.json",
      "flows/base-flow/schemas/protected_test_handoff.json",
      "flows/base-flow/nodes/protected_tests.json",
    ]);
    assert!(
      template.nodes.iter().any(|node| node.key == key("requirements_review")),
      "the editable requirements Flow must include the pinned human acceptance step"
    );
    template
      .nodes
      .iter_mut()
      .find(|node| node.key == key("protected_tests"))
      .unwrap()
      .pool = None;
    for transition in &mut template.transitions {
      if transition.target() == &FlowTransitionTarget::Terminal(key("ready")) {
        *transition = FlowTransition::new(
          transition.predecessor().clone(),
          transition.outcome().clone(),
          FlowTransitionTarget::Node(key("protected_tests")),
        );
      }
    }
    template.terminals.remove(&key("ready"));
    template.terminals.insert(key("tested"), key("protected_test_handoff"));
    template.transitions.push(FlowTransition::new(
      key("protected_tests"),
      key("observed"),
      FlowTransitionTarget::Terminal(key("tested")),
    ));
    for (component, size, priority, decisions) in [
      (
        "api",
        "large",
        80,
        [Some(FlowHumanDisposition::Resume), Some(FlowHumanDisposition::Abort)],
      ),
      ("api", "medium", 70, [Some(FlowHumanDisposition::Resume), None]),
      ("api", "medium", 70, [Some(FlowHumanDisposition::Abort), None]),
      ("web", "large", 80, [None, None]),
      ("api", "small", 80, [None, None]),
      ("api", "large", 69, [None, None]),
    ] {
      let mut selected = template.clone();
      let correction = decisions[1].is_some();
      if correction {
        // Exercise a declared return to requirements with a new candidate in the same Run.
        *selected.transitions.last_mut().unwrap() = serde_json::from_value(json!({
          "predecessor": "protected_tests", "outcome": "observed",
          "target": {"kind":"node","key":"requirements_needed"},
          "max_repeats": 1, "exhausted_terminal": "tested", "starts_cycle": true
        }))
        .unwrap();
      }
      let summary = json!({
        "work_kind": "feature_request", "size": size, "risk": "high", "admission_risk": "high",
        "recommended_route": "requirements", "research_required": false, "research_accepted": false,
        "component": component, "severity": "high", "dependencies": [],
      });
      let (admission, execution, registry) =
        delivery_requirements_fixture(selected, json!({"summary": summary, "priority_assessment": priority}));
      let store = Arc::new(testing::InMemoryFactoryConfigurationStore::new());
      store.seed_project(admission.run.configuration().project_id()).unwrap();
      let audit = testing::management_mutation_with_request((), "delivery-requirements-approval")
        .audit()
        .clone();
      store
        .seed_factory_admission(
          admission.clone(),
          octacity_server_store::FactoryWorkSourceScope {
            source: key("manual"),
            security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
          },
          FactoryDigest::from_bytes([1; 32]),
          &audit,
        )
        .unwrap();
      let run = admission.run.id();
      let mut claim = claim_run(store.as_ref(), run, 10).await;
      let make_owner = || {
        FactoryFlowRunner::new(
          store.clone(),
          registry.clone(),
          Arc::new(Inputs),
          crate::factory_node_test_support::clock(),
        )
      };
      let mut owner = make_owner();
      let mut reviews = Vec::new();
      let mut dispatched_tester = false;
      let mut rejected = false;
      for tick in 31..100 {
        execution.clock.store(tick, Ordering::SeqCst);
        let step = crate::factory_node_test_support::reconcile_admission_then_observe(
          &owner,
          store.as_ref(),
          run,
          claim.id,
          at(tick),
        )
        .await
        .unwrap();
        let snapshot = store.factory_run_snapshot(run).await.unwrap();
        if step == FactoryFlowStep::Waiting
          && let Some(attempt) = snapshot.flow.attempts.iter().find(|attempt| {
            attempt.node_key() == &key("requirements_review") && !reviews.iter().any(|(id, _, _)| *id == attempt.id())
          })
        {
          assert!(
            attempt.deadline() >= at(tick + 5 * 60 * 1000),
            "the preset must leave time for an operator to inspect the requirements"
          );
          let disposition = decisions[reviews.len()].expect("an unmatched ticket must not wait for review");
          assert_eq!(
            snapshot
              .flow
              .data
              .build_intents
              .iter()
              .filter(|intent| intent.input().node() == &key("protected_tests"))
              .count(),
            usize::from(dispatched_tester),
          );
          let input = snapshot
            .flow
            .data
            .inputs
            .iter()
            .find(|input| input.digest().unwrap() == attempt.input_digest())
            .unwrap();
          assert_eq!(input.payload().value()["size"], size);
          assert_eq!(input.payload().value()["component"], component);
          assert_eq!(input.payload().value().get("specification").is_some(), size == "large");
          let page = crate::AuthorizedQueryHandler::new(
            Arc::new(crate::TrustedNetworkManagementPolicy),
            Arc::new(crate::FactoryDiscoveryHandlers::new(store.clone())),
          )
          .handle_query(
            &delivery_context(),
            crate::ListFactoryDiagnosticsQuery::try_new(
              run,
              crate::FactoryDiagnosticCollection::NodeAttempts,
              None,
              crate::MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE,
            )
            .unwrap(),
          )
          .await
          .unwrap();
          let wire = serde_json::to_value(page).unwrap();
          let gate = wire["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["record"]["id"] == json!(attempt.id()))
            .unwrap();
          let sources = gate["record"]["input_summary"]["accepted_results"]
            .as_array()
            .expect("pending requirements approval exposes a safe summary of its frozen input");
          assert_eq!(sources.len(), 1);
          assert_eq!(sources[0]["node"], "requirements_review_policy");
          assert_eq!(sources[0]["digest"], json!(input.sources()[0].digest()));
          assert!(sources[0].get("payload").is_none());
          owner = make_owner();
          assert_eq!(
            owner.reconcile_flow(run, claim.id, at(tick)).await.unwrap(),
            FactoryFlowStep::Waiting
          );
          assert_eq!(store.factory_run_snapshot(run).await.unwrap(), snapshot);
          let controls = FactoryControlHandlers::new(store.clone());
          let context = ManagementRequestContext::new(
            crate::ManagementActor::authenticated("requirements-reviewer").unwrap(),
            crate::ManagementSecurityScope::new("requirements-test").unwrap(),
            ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap(),
            crate::ManagementRequestAttributes::new(crate::ManagementIngress::VerifiedIdentity, None),
          )
          .unwrap();
          let grant = ManagementAuthorizationGrant::new(ManagementVisibility::all());
          let command = crate::ConfirmFactoryNodeOperationCommand {
            run_id: run,
            node_attempt_id: attempt.id(),
            operation: FlowHumanOperation::Escalation,
            disposition,
            reason: FactoryText::new("review the retained requirements").unwrap(),
            expected_version: snapshot.run.version(),
            idempotency_key: IdempotencyKey::new(format!("requirements-review-{}", attempt.id())).unwrap(),
            requested_at: at(tick),
          };
          let revision = &input.payload().value()["specification"]["manifest"]["candidate_revision"];
          if let Some((previous, digest, approved_revision)) = reviews.first() {
            assert_ne!(attempt.input_digest(), *digest);
            assert_ne!(revision, approved_revision);
            let mut stale = command.clone();
            stale.node_attempt_id = *previous;
            stale.disposition = FlowHumanDisposition::Resume;
            assert!(
              controls
                .execute_management_command(&context, &grant, stale)
                .await
                .is_err()
            );
            assert_eq!(store.factory_run_snapshot(run).await.unwrap(), snapshot);
          }
          assert!(
            controls
              .execute_management_command(
                &context,
                &grant,
                crate::SubmitFactoryNodeResponseCommand {
                  run_id: run,
                  node_attempt_id: attempt.id(),
                  outcome: key("approved"),
                  value: json!({"operation":"escalation","disposition":"resume","reason":"bypass"}),
                  expected_version: snapshot.run.version(),
                  idempotency_key: IdempotencyKey::new("generic-response").unwrap(),
                  requested_at: at(tick),
                }
              )
              .await
              .is_err()
          );
          controls
            .execute_management_command(&context, &grant, command)
            .await
            .unwrap();
          let audit = store
            .list_factory_run_diagnostics(
              ListFactoryRunDiagnostics::new(run, FactoryRunDiagnosticKind::Audit, None, 100).unwrap(),
            )
            .await
            .unwrap();
          assert!(audit.items.iter().any(|row| matches!(
            row,
            FactoryRunDiagnosticRecord::Audit(fact)
                if fact.actor_kind == AuditActorKind::AuthenticatedManagement
                  && fact.actor_identity_digest.is_some()
                  && fact.operation == key("resolve-factory-node")
          )));
          reviews.push((attempt.id(), attempt.input_digest(), revision.clone()));
          claim = claim_run(store.as_ref(), run, tick).await;
        }
        if !dispatched_tester
          && let Some(tester) = snapshot
            .flow
            .data
            .build_intents
            .iter()
            .find(|intent| intent.input().node() == &key("protected_tests"))
        {
          let accepted = tester.input().sources().first().unwrap().node_attempt_id();
          let contract = AcceptedWorkContract::freeze(
            &snapshot.work,
            &snapshot.admitted_flow,
            &snapshot.flow.data,
            snapshot.flow.runtime(),
            accepted,
          )
          .unwrap();
          assert_eq!(contract.work(), &snapshot.work);
          if let Some((review, _, _)) = reviews.first() {
            let receipt = contract
              .records()
              .iter()
              .find(|record| record.node_attempt_id() == *review)
              .unwrap();
            assert_eq!(receipt.outcome(), &key("approved"));
            assert_eq!(
              &tester.input().payload().value()["accepted"],
              receipt.input().payload().value()
            );
          }
          assert_eq!(tester.input().payload().value()["accepted"]["size"], size);
          dispatched_tester = true;
          if !correction {
            break;
          }
        }
        if let FactoryFlowStep::Resolved(outcome) = step {
          assert_eq!(outcome, key("needs_correction"));
          assert_eq!(snapshot.flow.cycles.len(), 1 + usize::from(correction));
          assert_eq!(
            snapshot
              .flow
              .data
              .build_intents
              .iter()
              .filter(|intent| intent.input().node() == &key("protected_tests"))
              .count(),
            usize::from(correction),
          );
          rejected = true;
          break;
        }
      }
      assert_eq!(
        reviews.len(),
        decisions.iter().flatten().count(),
        "{component}/{size}/{priority}"
      );
      assert_eq!(
        dispatched_tester,
        decisions[0] != Some(FlowHumanDisposition::Abort),
        "{component}/{size}/{priority}"
      );
      assert_eq!(
        rejected,
        decisions.contains(&Some(FlowHumanDisposition::Abort)),
        "{component}/{size}/{priority}"
      );
    }
  });
}

fn delivery_preparation_template(extra_parts: &[&str]) -> FlowDefinitionTemplate {
  preparation_template(extra_parts, false)
}

fn preparation_template(extra_parts: &[&str], issue_input: bool) -> FlowDefinitionTemplate {
  let mut template = requirements_template(
    &[
      "flows/base-flow/schemas/test_correction_input.json",
      "flows/base-flow/schemas/protected_author_input.json",
      "flows/base-flow/schemas/protected_test_handoff.json",
      "flows/base-flow/schemas/implementation_entry_input.json",
      "flows/base-flow/schemas/implementation_input.json",
      "flows/base-flow/schemas/assertion_failure.json",
      "flows/base-flow/schemas/validation_class_result.json",
      "flows/base-flow/schemas/validation_feedback.json",
      "flows/base-flow/schemas/execution_facts.json",
      "flows/base-flow/schemas/candidate_capture_facts.json",
      "flows/base-flow/policies/public-deliverables.json",
      "flows/base-flow/nodes/protected_tests.json",
      "flows/base-flow/nodes/implementation_entry.json",
      "flows/base-flow/nodes/implementation.json",
      "presets/ticket-delivery/protected-preparation-v1.json",
    ]
    .into_iter()
    .chain(extra_parts.iter().copied())
    .collect::<Vec<_>>(),
    issue_input,
  );
  for edge in &mut template.transitions {
    if edge.target() == &FlowTransitionTarget::Terminal(key("ready")) {
      *edge = FlowTransition::new(
        edge.predecessor().clone(),
        edge.outcome().clone(),
        FlowTransitionTarget::Node(key("protected_tests")),
      );
    }
  }
  template.terminals.remove(&key("ready"));
  bind_baseline_observation_schema(&mut template);
  template
}

pub(crate) fn bind_baseline_observation_schema(template: &mut FlowDefinitionTemplate) {
  let mut observation = crate::factory_node_test_support::probe_observation_contract();
  observation.report_version = crate::FactoryCommandObservationReportVersion::V4;
  let schema = observation.report_schema().unwrap();
  template.schemas.insert(
    key("baseline_report"),
    FlowTemplateSchema {
      identity: schema.reference().identity().clone(),
      version: schema.reference().version().clone(),
      shape: schema.shape().clone(),
    },
  );
}

// Execution cases here exercise the standalone variant without a queue scheduler.
fn without_protected_test_pool(mut template: FlowDefinitionTemplate) -> FlowDefinitionTemplate {
  template
    .nodes
    .iter_mut()
    .find(|node| node.key == key("protected_tests"))
    .unwrap()
    .pool = None;
  template
}

#[test]
fn ticket_delivery_protected_preparation_admission_requires_the_configured_pool() {
  let mut template = delivery_preparation_template(&[]);
  template.terminals.insert(key("implemented"), key("summary"));
  template.transitions.push(FlowTransition::new(
    key("implementation"),
    key("observed"),
    FlowTransitionTarget::Terminal(key("implemented")),
  ));
  let (admission, _, _) = delivery_requirements_fixture(template, json!({}));
  assert!(matches!(
    admission.flow.clone().with_pool_settings(BTreeMap::new()),
    Err(FactoryError::InvalidConfiguration {
      field: "configured Flow pools"
    })
  ));
  admission
    .flow
    .clone()
    .with_pool_settings(admission.flow.pool_settings().clone())
    .unwrap();
}

#[test]
fn ticket_delivery_protected_preparation_requires_observed_behavioral_failure() {
  crate::factory_flow_tests::run_ready(async {
    let mut template = without_protected_test_pool(delivery_preparation_template(&[]));
    template.terminals.insert(key("implemented"), key("summary"));
    template.transitions.push(FlowTransition::new(
      key("implementation"),
      key("observed"),
      FlowTransitionTarget::Terminal(key("implemented")),
    ));
    for (status, finding, terminal, reason) in [
      ("completed", "matched", None, None),
      ("completed", "not_matched", Some("already_satisfied"), None),
      (
        "environment_unavailable",
        "indeterminate",
        Some("test_preparation_blocked"),
        Some("octa_source_unavailable"),
      ),
      (
        "environment_unavailable",
        "indeterminate",
        Some("test_preparation_blocked"),
        Some("api_export_failed"),
      ),
    ] {
      let summary = json!({"work_kind":"defect","size":"small","risk":"low","admission_risk":"low",
        "recommended_route":"requirements","research_required":false,"research_accepted":false,
        "component":"api","severity":"low","dependencies":[]});
      let (admission, execution, _) =
        delivery_requirements_fixture(template.clone(), json!({"summary": summary, "priority_assessment": 50}));
      let mut execution = Arc::try_unwrap(execution).ok().unwrap();
      let exact = admission.work.subject().repository().unwrap();
      let mut report = baseline_report(exact, status, finding);
      if let Some(reason) = reason {
        report["preparation_failure"] = json!(reason);
      }
      execution.reports.insert(key("tests_on_base"), report);
      let execution = Arc::new(execution);
      let registry = delivery_execution_registry(&admission, &execution, false);
      let store = Arc::new(testing::InMemoryFactoryConfigurationStore::new());
      let audit = testing::management_mutation_with_request((), "ticket-delivery-baseline")
        .audit()
        .clone();
      store
        .seed_factory_run(admission.clone(), FactoryDigest::from_bytes([1; 32]), &audit)
        .unwrap();
      let run = admission.run.id();
      let claim = claim_run(store.as_ref(), run, 10).await;
      let owner = FactoryFlowRunner::new(
        store.clone(),
        registry,
        Arc::new(Inputs),
        crate::factory_node_test_support::clock(),
      );
      for tick in 31..90 {
        execution.clock.store(tick, Ordering::SeqCst);
        let step = crate::factory_node_test_support::reconcile_admission_then_observe(
          &owner,
          store.as_ref(),
          run,
          claim.id,
          at(tick),
        )
        .await
        .unwrap();
        let snapshot = store.factory_run_snapshot(run).await.unwrap();
        let intents = &snapshot.flow.data.build_intents;
        if let Some(coder) = intents
          .iter()
          .find(|intent| intent.input().node() == &key("implementation"))
        {
          assert!(
            terminal.is_none(),
            "an inconclusive or passing baseline must never dispatch implementation"
          );
          let author = intents
            .iter()
            .find(|intent| intent.input().node() == &key("protected_tests"))
            .unwrap();
          let baseline = intents
            .iter()
            .find(|intent| intent.input().node() == &key("tests_on_base"))
            .unwrap();
          assert_ne!(author.node().id(), coder.node().id());
          assert_ne!(author.node().id(), baseline.node().id());
          assert_eq!(coder.input().payload().value()["test_scope"], json!(["project.custom"]));
          assert_eq!(coder.input().payload().value()["accepted"], summary);
          assert_eq!(coder.input().context().unwrap().entries().len(), 2);
          assert_eq!(
            baseline.input().exact_resource().unwrap().base_revision(),
            exact.base_revision()
          );
          assert!(
            baseline
              .input()
              .context()
              .unwrap()
              .entries()
              .iter()
              .any(|entry| { entry.logical_identity() == &key("protected_inventory") })
          );
          break;
        }
        if let FactoryFlowStep::Resolved(outcome) = step {
          assert_eq!(Some(outcome.as_str()), terminal);
          let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
          let completion = serde_json::to_value(summary.completion.unwrap()).unwrap();
          assert_eq!(completion["preparation_failure"].as_str(), reason);
          assert_eq!(
            intents.len(),
            2,
            "a stop after baseline dispatches no implementation or publication"
          );
          break;
        }
        assert!(
          tick < 89,
          "baseline did not select a visible route for {status}/{finding}"
        );
      }
    }
  });
}

fn delivery_development_template() -> FlowDefinitionTemplate {
  delivery_development_template_with(&[])
}

fn delivery_development_template_with(extra_parts: &[&str]) -> FlowDefinitionTemplate {
  development_template(extra_parts, false)
}

fn development_template(extra_parts: &[&str], issue_input: bool) -> FlowDefinitionTemplate {
  development_template_with_capture_gate(
    extra_parts,
    issue_input,
    "presets/ticket-delivery/implementation-capture-gate-v2.json",
  )
}

fn development_template_with_capture_gate(
  extra_parts: &[&str],
  issue_input: bool,
  capture_gate: &str,
) -> FlowDefinitionTemplate {
  let parts = [
    "flows/base-flow/schemas/candidate_subject.json",
    "flows/base-flow/schemas/review_preparation_failure.json",
    "flows/base-flow/schemas/code_review_diagnostics.json",
    "flows/base-flow/schemas/code_review_input.json",
    "flows/base-flow/schemas/spec_review_facts.json",
    "flows/base-flow/schemas/execution_gate_input.json",
    "flows/base-flow/schemas/protected_validation_input.json",
    "flows/base-flow/schemas/assertion_failure.json",
    "flows/base-flow/schemas/validation_class_result.json",
    "flows/base-flow/schemas/validation_class_results.json",
    "flows/base-flow/schemas/validation_feedback.json",
    "flows/base-flow/schemas/protected_validation_report.json",
    "flows/base-flow/schemas/protected_validation_facts.json",
    "flows/base-flow/schemas/protected_validation_gate_input.json",
    "flows/base-flow/schemas/validation_diagnostic_input.json",
    "flows/base-flow/schemas/validation_classification.json",
    "flows/base-flow/schemas/validation_classification_input.json",
    capture_gate,
    "flows/base-flow/nodes/implementation_rework_entry.json",
    "flows/base-flow/nodes/review.json",
    "flows/base-flow/nodes/protected_validation.json",
    "flows/base-flow/nodes/protected_validation_gate.json",
    "flows/base-flow/nodes/validation_classification.json",
    "flows/base-flow/gate-programs.json",
    "presets/ticket-delivery/agent-result-gates-v2.json",
    "presets/ticket-delivery/development-v1.json",
  ];
  let mut template = preparation_template(&[parts.as_slice(), extra_parts].concat(), issue_input);
  // The development fixture uses the released full-Flow budget, not the smaller
  // requirements-only prefix used to compose its schemas and preparation nodes.
  let release: Value = serde_json::from_slice(include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../config/factory/presets/ticket-delivery/v3.json"
  )))
  .unwrap();
  template.execution = serde_json::from_value(release["execution"].clone()).unwrap();
  template
}

#[test]
fn ticket_delivery_capture_gate_requires_fresh_pinned_evidence() {
  let template = delivery_development_template();
  let schema = &template.data_schemas().unwrap()[&key("implementation_capture_gate_input")];
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key == key("implementation_result_gate"))
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  let accepted = json!({"work_kind":"defect","size":"small","risk":"low","admission_risk":"low",
    "recommended_route":"requirements","research_required":false,"research_accepted":false,
    "component":"api","severity":"low","dependencies":[]});
  let input = json!({
    "result":{"requirements_defect":false, "public_checks":[{"command":"project test","exit_code":0}]},
    "accepted": accepted, "primary_output":"codex-run-result", "primary_fresh_until": 100,
    "expected_input":"a".repeat(64),
    "capture":{"candidate_revision":"new-revision", "candidate_digest":"b".repeat(64), "input_digest":"a".repeat(64), "fresh_until": 100}
  });
  let select = |input| {
    gate
      .select_at(&FlowPayload::new(schema, input).unwrap(), at(50))
      .unwrap()
  };
  assert_eq!(select(input.clone()), key("continue"));
  for (path, value) in [
    ("/primary_output", json!("observations")),
    ("/primary_fresh_until", json!(50)),
    ("/capture/input_digest", json!("c".repeat(64))),
    ("/capture/fresh_until", json!(49)),
  ] {
    let mut forged = input.clone();
    *forged.pointer_mut(path).unwrap() = value;
    assert_eq!(select(forged), key("invalid"), "{path}");
  }
  let mut correction = input;
  correction["result"]["requirements_defect"] = json!(true);
  assert_eq!(select(correction), key("requirements_defect"));
}

#[test]
fn ticket_delivery_requires_successful_public_checks_before_review() {
  let template = delivery_development_template();
  let schema = &template.data_schemas().unwrap()[&key("implementation_capture_gate_input")];
  let gate = template
    .nodes
    .iter()
    .find(|node| node.key == key("implementation_result_gate"))
    .unwrap()
    .gate
    .as_ref()
    .unwrap();
  let accepted = json!({"work_kind":"defect","size":"small","risk":"low","admission_risk":"low",
    "recommended_route":"requirements","research_required":false,"research_accepted":false,
    "component":"api","severity":"low","dependencies":[]});
  let input = json!({"result":{"requirements_defect":false,"public_checks":[]},"accepted":accepted,"primary_output":"codex-run-result","primary_fresh_until":100,
    "expected_input":"a".repeat(64),"capture":{"candidate_revision":"new-revision","candidate_digest":"b".repeat(64),"input_digest":"a".repeat(64),"fresh_until":100}});
  let select = |value| {
    gate
      .select_at(&FlowPayload::new(schema, value).unwrap(), at(50))
      .unwrap()
  };
  assert_eq!(
    select(input.clone()),
    key("blocked"),
    "a finished model turn is not a successful check"
  );
  for (codes, expected) in [
    (vec![0], "continue"),
    (vec![1], "changes_required"),
    (vec![-1], "blocked"),
    (vec![0, 1], "changes_required"),
    (vec![0, -1], "blocked"),
    (vec![], "blocked"),
  ] {
    let mut checked = input.clone();
    checked["result"]["public_checks"] = json!(
      codes
        .iter()
        .map(|code| json!({"command":"project test","exit_code":code}))
        .collect::<Vec<_>>()
    );
    assert_eq!(select(checked), key(expected), "{codes:?}");
  }
}

#[test]
fn ticket_delivery_unavailable_public_check_is_blocked_before_candidate_review() {
  crate::factory_flow_tests::run_ready(async {
    let checks = TicketDeliveryChecks {
      review: ["implementation_unavailable", "satisfied"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) =
      ticket_delivery_development_snapshot(delivery_development_template(), checks, None).await;
    assert_eq!(terminal, key("implementation_checks_unavailable"));
    assert!(
      !snapshot
        .flow
        .attempts
        .iter()
        .any(|attempt| attempt.node_key() == &key("review"))
    );
    let report = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|record| record.input().node() == &key("implementation"))
      .unwrap();
    assert_eq!(
      report.payload().value()["public_checks"],
      json!([{
        "command":"project test", "exit_code":-1, "diagnostic":"tool launcher refused the command: EACCES"
      }])
    );
    let completion = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot)
      .unwrap()
      .completion
      .unwrap();
    assert_eq!(
      serde_json::to_value(&completion).unwrap()["public_check_failures"][0]["command"],
      "project test"
    );
    assert_eq!(
      serde_json::to_value(&completion).unwrap()["public_check_failures"][0]["exit_code"],
      -1
    );
    assert_eq!(
      serde_json::to_value(&completion).unwrap()["public_check_failures"][0]["diagnostic"],
      "tool launcher refused the command: EACCES"
    );
    assert_eq!(
      completion.command_status,
      Some(FactoryRunCommandStatus::EnvironmentUnavailable)
    );
    assert_eq!(
      completion.preparation_failure,
      Some(CommandPreparationFailure::CheckExecutionFailed)
    );
  });
}

#[test]
fn ticket_delivery_coder_task_requires_public_checks_for_any_installed_profile() {
  let template = delivery_development_template_with(&["presets/ticket-delivery/assignments-v1.json"]);
  let implementation = template
    .nodes
    .iter()
    .find(|node| node.key == key("implementation"))
    .unwrap();
  let task = serde_json::to_string(implementation.task.as_ref().unwrap()).unwrap();
  assert!(task.contains("existing tests"));
  assert!(task.contains("public_checks"));
  assert!(task.contains("exit_code"));
  assert!(task.contains("public_feedback"));
}

#[test]
fn ticket_delivery_pins_public_deliverables_for_capture_and_validation() {
  let template = delivery_development_template();
  let implementation = template
    .nodes
    .iter()
    .find(|node| node.key == key("implementation"))
    .unwrap();
  let validation = template
    .nodes
    .iter()
    .find(|node| node.key == key("protected_validation"))
    .unwrap();
  let capture = implementation
    .capture_deliverables
    .as_ref()
    .expect("implementation must enforce public deliverables");
  let verify = validation
    .capture_deliverables
    .as_ref()
    .expect("validation must verify public deliverables");
  assert_eq!(
    serde_json::to_value(capture).unwrap(),
    serde_json::to_value(verify).unwrap()
  );
  assert!(template.deliverable_policies.contains_key(&key("public_changes")));
}

#[test]
fn ticket_delivery_human_review_continues_validation_or_returns_safe_feedback_but_never_masks_environment_failure() {
  crate::factory_flow_tests::run_ready(async {
    for (choice, expected) in [
      ("approved", "verified_candidate"),
      ("changes_requested", "verified_candidate"),
      ("closed", "human_review_closed"),
    ] {
      let outputs = TicketDeliveryChecks {
        review: ["indeterminate", "satisfied"],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_with_response(delivery_development_template(), outputs, None, Some(choice)).await;
      assert_eq!(terminal, key(expected), "{choice}");
      let reviews = snapshot
        .flow
        .attempts
        .iter()
        .filter(|a| a.node_key() == &key("review"))
        .count();
      assert_eq!(reviews, if choice == "changes_requested" { 2 } else { 1 });
      let validations = snapshot
        .flow
        .attempts
        .iter()
        .filter(|a| a.node_key() == &key("protected_validation"))
        .count();
      assert_eq!(
        validations,
        usize::from(choice != "closed"),
        "human approval must still run protected validation"
      );
      if choice == "changes_requested" {
        let replacement = snapshot
          .flow
          .data
          .build_intents
          .iter()
          .filter(|row| row.input().node() == &key("implementation"))
          .max_by_key(|row| row.node().started_at())
          .unwrap();
        assert_eq!(
          replacement.input().payload().value()["remediation"],
          json!(["Handle the empty response safely"])
        );
        let wire = serde_json::to_string(replacement.input()).unwrap();
        assert!(!wire.contains("protected_inventory"));
      }
    }
    let outputs = TicketDeliveryChecks {
      review: ["environment_unavailable", "satisfied"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) =
      ticket_delivery_development_snapshot(delivery_development_template(), outputs, None).await;
    assert_eq!(terminal, key("review_environment_unavailable"));
    assert!(
      !snapshot
        .flow
        .attempts
        .iter()
        .any(|a| a.node_kind() == FlowNodeKind::HumanGate)
    );
    let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
    assert_eq!(
      summary.completion.unwrap().command_status,
      Some(FactoryRunCommandStatus::EnvironmentUnavailable)
    );
  });
}

#[test]
fn ticket_delivery_profiled_implementation_reworks_review_feedback_in_a_new_generation() {
  crate::factory_flow_tests::run_ready(async {
    let outputs = TicketDeliveryChecks {
      review: ["violated", "satisfied"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) =
      ticket_delivery_development_snapshot(delivery_development_template(), outputs, None).await;
    assert_eq!(terminal, key("verified_candidate"));
    let mut inputs = snapshot
      .flow
      .data
      .build_intents
      .iter()
      .filter(|intent| intent.input().node() == &key("implementation"))
      .map(|intent| intent.input())
      .collect::<Vec<_>>();
    inputs.sort_by_key(|input| input.generation());
    assert_eq!(inputs.len(), 2);
    assert_eq!(inputs[0].generation(), 0);
    assert_eq!(inputs[1].generation(), 1);
    assert_eq!(
      inputs[1].payload().value()["remediation"],
      json!(["Preserve the response status", "Handle the empty response body"])
    );
    let reports = inputs[1].payload().value()["public_feedback"].as_array().unwrap();
    assert_eq!(reports.len(), 2);
    let review = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|record| {
        record.input().node() == &key("review")
          && record.payload().value()["candidate_revision"]
            == inputs[1].payload().value()["parent"]["candidate_revision"]
      })
      .unwrap();
    let provenance = review.build_provenance().unwrap();
    let output = provenance
      .outputs()
      .iter()
      .find(|output| output.name == provenance.profile().result_output)
      .unwrap();
    assert_eq!(reports[0], serde_json::to_value(&output.artifact).unwrap());
    assert_ne!(inputs[0].digest().unwrap(), inputs[1].digest().unwrap());
    assert!(
      !serde_json::to_string(inputs[1])
        .unwrap()
        .contains("protected_inventory")
    );
  });
}

#[test]
fn ticket_delivery_retains_the_review_environment_cause_until_run_details() {
  crate::factory_flow_tests::run_ready(async {
    for (state, expected_reason) in [
      ("missing_public_dependency", "check_dependency_unavailable"),
      ("subprocess_denied", "check_process_denied"),
    ] {
      let checks = TicketDeliveryChecks {
        review: [state, "satisfied"],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_snapshot(delivery_development_template(), checks, None).await;
      assert_eq!(terminal, key("review_environment_unavailable"));
      assert!(
        !snapshot
          .flow
          .attempts
          .iter()
          .any(|a| a.node_kind() == FlowNodeKind::HumanGate)
      );
      assert_eq!(
        snapshot
          .flow
          .data
          .build_intents
          .iter()
          .filter(|i| i.input().node() == &key("implementation"))
          .count(),
        1
      );
      let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
      let completion = summary.completion.unwrap();
      assert_eq!(
        completion.command_status,
        Some(FactoryRunCommandStatus::EnvironmentUnavailable)
      );
      assert_eq!(
        serde_json::to_value(&completion).unwrap()["preparation_failure"].as_str(),
        Some(expected_reason)
      );
      let expected_message = if state == "subprocess_denied" {
        "spawnSync python3 EPERM"
      } else {
        "python3 executable is unavailable"
      };
      assert_eq!(
        serde_json::to_value(&completion).unwrap()["public_check_failures"][0]["command"],
        "python3 -m unittest"
      );
      assert_eq!(
        serde_json::to_value(&completion).unwrap()["public_check_failures"][0]["diagnostic"],
        expected_message
      );
      let wire = serde_json::to_string(&completion).unwrap();
      let restored: octacity_server_store::FactoryRunCompletionSummary = serde_json::from_str(&wire).unwrap();
      assert_eq!(
        serde_json::to_value(restored).unwrap()["public_check_failures"][0]["diagnostic"],
        expected_message
      );
      assert!(!wire.contains("private-environment-canary"));
    }
  });
}

#[test]
fn ticket_delivery_rework_retains_public_check_error_without_review_findings() {
  crate::factory_flow_tests::run_ready(async {
    for state in [
      "public_checks_failed",
      "ambiguous_public_failure",
      "false_public_success",
    ] {
      let checks = TicketDeliveryChecks {
        review: [state, "satisfied"],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_snapshot(delivery_development_template(), checks, None).await;
      assert_eq!(terminal, key("verified_candidate"));
      let review = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|record| {
          record.input().node() == &key("review")
            && record.payload().value()["public_check_failures"][0]["exit_code"] == 2
        })
        .unwrap();
      assert_eq!(review.payload().value()["findings"], json!([]));
      assert_eq!(
        review.payload().value()["public_check_failures"],
        json!([{
          "command":"node_modules/.bin/tsc --noEmit", "exit_code":2,
          "diagnostic":"src/public.ts:12: TS7053: index expression has type string"
        }])
      );
      let report = review
        .build_provenance()
        .unwrap()
        .outputs()
        .iter()
        .find(|output| output.name == key("codex-run-result"))
        .unwrap();
      let replacement = snapshot
        .flow
        .data
        .build_intents
        .iter()
        .find(|intent| intent.input().node() == &key("implementation") && intent.input().generation() == 1)
        .unwrap();
      assert_eq!(
        replacement.input().payload().value()["public_feedback"][0],
        json!(report.artifact)
      );
      assert!(
        replacement
          .input()
          .context()
          .unwrap()
          .entries()
          .iter()
          .any(|entry| entry.source() == &FactoryContextReference::Artifact(report.artifact.clone()))
      );
      assert!(
        !serde_json::to_string(replacement.input())
          .unwrap()
          .contains("protected_inventory")
      );
    }
  });
}

#[test]
fn ticket_delivery_default_budget_can_reach_five_complete_validation_attempts() {
  let template = delivery_development_template();
  // Seven preparation steps plus five eleven-step failed validation/rework
  // rounds and the exhaustion gate need at least 63 admitted node attempts.
  assert!(template.execution.budget().max_attempts() >= 63);
}

#[test]
fn ticket_delivery_allows_five_implementation_attempts_before_requesting_closure() {
  crate::factory_flow_tests::run_ready(async {
    let checks = TicketDeliveryChecks {
      review: ["public_checks_failed", "ambiguous_public_failure"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) =
      ticket_delivery_development_snapshot(delivery_development_template(), checks, None).await;
    assert_eq!(terminal, key("implementation_rework_exhausted"));
    for node in ["implementation", "review"] {
      assert_eq!(
        snapshot
          .flow
          .data
          .build_intents
          .iter()
          .filter(|intent| intent.input().node() == &key(node))
          .count(),
        5,
        "{node}"
      );
    }
    assert_eq!(snapshot.run.state(), FactoryRunState::Waiting);
    let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
    let action = summary
      .human_actions
      .iter()
      .find(|action| action.node_key == key("implementation_rework_exhausted"))
      .unwrap();
    assert_eq!(action.candidate, summary.candidate);
    let wire = serde_json::to_value(action).unwrap();
    assert_eq!(
      wire["context"]["public_check_failures"],
      json!([{
        "command":"node_modules/.bin/tsc --noEmit", "exit_code":2,
        "diagnostic":"src/public.ts:12: TS7053: index expression has type string"
      }])
    );
  });
}

#[test]
fn ticket_delivery_protected_validation_wait_shows_retained_preparation_failure() {
  crate::factory_flow_tests::run_ready(async {
    let mut template = delivery_development_template();
    let schema = serde_json::from_slice::<Value>(include_bytes!(concat!(
      env!("CARGO_MANIFEST_DIR"),
      "/../../config/factory/flows/base-flow/schemas/validation_class_result_v2.json"
    )))
    .unwrap();
    template.schemas.insert(
      key("validation_class_result"),
      serde_json::from_value(schema["schemas"]["validation_class_result"].clone()).unwrap(),
    );
    let checks = TicketDeliveryChecks {
      review: ["satisfied"; 2],
      repository: ["octa_source_unavailable", "passed"],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, store) = ticket_delivery_development_snapshot(template, checks, None).await;
    assert_eq!(terminal, key("validation_needs_human_input"));
    assert_eq!(snapshot.run.state(), FactoryRunState::Waiting);
    let bounded = store
      .factory_run_summary(snapshot.run.id(), FactoryRunListVisibility::all())
      .await
      .unwrap();
    let summary = crate::waiting_run_from_bounded_summary(bounded, snapshot, store)
      .await
      .diagnostics;
    let candidate = summary
      .candidate
      .as_ref()
      .expect("protected validation has a pinned candidate");
    let action = summary
      .human_actions
      .iter()
      .find(|action| action.node_key == key("validation_needs_human_input"))
      .unwrap();
    let wire = serde_json::to_value(action).unwrap();
    assert_eq!(wire["context"]["preparation_failure"], "octa_source_unavailable");
    assert!(wire["context"].get("classes").is_none());
    assert_eq!(action.candidate.as_ref(), Some(candidate));
  });
}

#[test]
fn ticket_delivery_retains_the_exact_coder_blocker_in_run_details() {
  use crate::{
    AuthorizedQueryHandler, FactoryDiagnosticCollection, FactoryDiagnosticRecord, FactoryDiscoveryHandlers,
    GetFactoryRunQuery, ListFactoryDiagnosticsQuery, TrustedNetworkManagementPolicy,
  };

  crate::factory_flow_tests::run_ready(async {
    let baseline = json!({"command":"project test", "exit_code":1, "blocker_reason":"baseline_failure"});
    let environment = json!({"command":"project test", "exit_code":127, "blocker_reason":"environment_failure"});
    let not_started = json!({"command":"project lint", "exit_code":-1, "blocker_reason":"environment_failure"});
    let unnamed_baseline = json!({"command":"—", "exit_code":1, "blocker_reason":"baseline_failure"});
    let unnamed_environment = json!({"command":"—", "exit_code":127, "blocker_reason":"environment_failure"});
    for (state, expected_failures, environment_unavailable) in [
      ("implementation_baseline_failure", json!([baseline]), false),
      ("implementation_environment_failure", json!([environment]), true),
      ("implementation_mixed_failure", json!([baseline, not_started]), true),
      (
        "implementation_unnamed_baseline_failure",
        json!([unnamed_baseline]),
        false,
      ),
      (
        "implementation_unnamed_environment_failure",
        json!([baseline, unnamed_environment]),
        true,
      ),
    ] {
      let (snapshot, terminal, store) = classified_coder_blocked_run(state).await;
      assert_eq!(terminal, key("implementation_checks_unavailable"));
      assert!(
        !snapshot
          .flow
          .attempts
          .iter()
          .any(|attempt| attempt.node_key() == &key("review"))
      );
      let run_id = snapshot.run.id();
      let read = AuthorizedQueryHandler::new(
        Arc::new(TrustedNetworkManagementPolicy),
        Arc::new(FactoryDiscoveryHandlers::new(store)),
      );
      let context = delivery_context();
      let summary = read
        .handle_query(&context, GetFactoryRunQuery { run_id })
        .await
        .unwrap();
      let completion = summary.diagnostics.completion.unwrap();
      let page = read
        .handle_query(
          &context,
          ListFactoryDiagnosticsQuery::try_new(run_id, FactoryDiagnosticCollection::NodeCompletions, None, 100)
            .unwrap(),
        )
        .await
        .unwrap();
      let step = page
        .items
        .iter()
        .find_map(|row| match row {
          FactoryDiagnosticRecord::NodeCompletion(row) if row.node_attempt_id == completion.node_attempt_id => {
            Some(row)
          }
          _ => None,
        })
        .expect("the terminal gate has a completion");
      let record = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|record| record.node_attempt_id() == step.node_attempt_id)
        .unwrap();
      let public_result = step
        .public_result
        .as_ref()
        .expect("the terminal gate has a public result");
      let schema = snapshot.admitted_flow.data_schema(&step.output_schema).unwrap();
      assert!(
        schema.shape().accepts_value(public_result),
        "{state}: the public result must fit its declared schema"
      );
      assert_eq!(public_result, record.payload().value(), "{state}");
      assert_eq!(step.output_digest, record.digest().unwrap(), "{state}");
      let wire = serde_json::to_value(step).unwrap();
      let check_diagnostics = wire
        .get("check_diagnostics")
        .expect("classified checks have typed diagnostics");
      let completion = serde_json::to_value(completion).unwrap();
      assert_eq!(completion["outcome"], "blocked");
      assert_eq!(completion["public_check_failures"], expected_failures, "{state}");
      assert_eq!(check_diagnostics["public_check_failures"], expected_failures, "{state}");
      assert_eq!(
        check_diagnostics["command_status"], completion["command_status"],
        "{state}"
      );
      assert_eq!(
        check_diagnostics.get("preparation_failure"),
        completion.get("preparation_failure"),
        "{state}"
      );
      if environment_unavailable {
        assert_eq!(completion["command_status"], "environment_unavailable", "{state}");
        assert_eq!(completion["preparation_failure"], "check_execution_failed", "{state}");
      } else {
        assert_eq!(completion["command_status"], Value::Null, "{state}");
        assert!(completion.get("preparation_failure").is_none(), "{state}");
      }
    }
  });
}

#[test]
fn ticket_delivery_retains_the_original_coder_build_after_a_baseline_blocker() {
  use crate::{AuthorizedQueryHandler, FactoryDiscoveryHandlers, GetFactoryRunQuery, TrustedNetworkManagementPolicy};

  crate::factory_flow_tests::run_ready(async {
    let (snapshot, _, store) = classified_coder_blocked_run("implementation_baseline_failure").await;
    let coder_attempt = snapshot
      .flow
      .attempts
      .iter()
      .find(|attempt| attempt.node_key() == &key("implementation"))
      .unwrap();
    let build = snapshot
      .flow
      .data
      .build_executions
      .iter()
      .find(|build| build.node_attempt_id() == coder_attempt.id())
      .unwrap();
    let read = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryDiscoveryHandlers::new(store)),
    );
    let details = read
      .handle_query(
        &delivery_context(),
        GetFactoryRunQuery {
          run_id: snapshot.run.id(),
        },
      )
      .await
      .unwrap();
    let context = details.diagnostics.failure_context.unwrap();
    assert_eq!(context.node, key("implementation"));
    assert_eq!(context.node_attempt_id, coder_attempt.id());
    assert_eq!(context.build_id, Some(build.build_id()));
    assert!(!context.limits.is_empty());
  });
}

async fn classified_coder_blocked_run(
  state: &'static str,
) -> (
  FactoryRunSnapshot,
  FactoryKey,
  Arc<testing::InMemoryFactoryConfigurationStore>,
) {
  let template = development_template_with_capture_gate(
    &["presets/ticket-delivery/issue-summary-check-blocker.json"],
    true,
    "presets/ticket-delivery/implementation-capture-gate-v3.json",
  );
  let checks = TicketDeliveryChecks {
    review: [state; 2],
    repository: ["passed"; 2],
    candidates: Mutex::default(),
    review_ttl_millis: None,
    validation_ttl_millis: None,
  };
  run_development(
    template,
    checks,
    None,
    None,
    0,
    DevelopmentInput::IssueSize("small"),
    true,
  )
  .await
}

#[test]
fn ticket_delivery_issue_snapshot_retains_coder_failure_in_blocked_and_exhausted_runs() {
  crate::factory_flow_tests::run_ready(async {
    for (state, terminal, code, reason) in [
      (
        "implementation_unavailable",
        "implementation_checks_unavailable",
        -1,
        "tool launcher refused the command: EACCES",
      ),
      (
        "implementation_failed",
        "implementation_rework_exhausted",
        1,
        "public regression failed",
      ),
    ] {
      let mut template = development_template(&[], true);
      // The public report's enclosing Issue summary is specialized when the
      // Project catalog replaces generic field shapes with finite choices.
      let FlowValueSchema::Object { fields } = &mut template.schemas.get_mut(&key("summary")).unwrap().shape else {
        panic!("expected Issue summary");
      };
      fields.insert(
        key("priority"),
        FlowFieldSchema::required(FlowValueSchema::Enum {
          values: vec![json!("low"), json!("high")],
        }),
      );
      let edge = template
        .transitions
        .iter_mut()
        .find(|edge| edge.predecessor() == &key("implementation_rework_entry"))
        .unwrap();
      let mut configured = serde_json::to_value(&*edge).unwrap();
      configured["max_repeats"] = json!(1);
      *edge = serde_json::from_value(configured).unwrap();
      let checks = TicketDeliveryChecks {
        review: [state; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, step, _) = run_development(
        template,
        checks,
        None,
        None,
        0,
        DevelopmentInput::IssueSize("small"),
        true,
      )
      .await;
      assert_eq!(step, key(terminal));
      let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
      let wire = serde_json::to_value(summary).unwrap();
      let diagnostics = if code == -1 {
        &wire["completion"]
      } else {
        &wire["human_actions"][0]["context"]
      };
      assert_eq!(
        diagnostics["public_check_failures"],
        json!([{
          "command":"project test", "exit_code":code, "diagnostic":reason
        }])
      );
    }
  });
}

#[test]
fn ticket_delivery_retains_public_checks_from_specialized_v2_reports() {
  crate::factory_flow_tests::run_ready(async {
    assert_eq!(
      exhausted_issue_coder_checks(true, true).await,
      json!([{"command":"project test", "exit_code":1}])
    );
  });
}

#[test]
fn ticket_delivery_hides_specialized_checks_without_verified_capture() {
  crate::factory_flow_tests::run_ready(async {
    assert!(exhausted_issue_coder_checks(false, false).await.is_null());
  });
}

async fn exhausted_issue_coder_checks(legacy: bool, verified_capture: bool) -> Value {
  let mut template = development_template(&[], true);
  if legacy {
    let release: Value = serde_json::from_str(include_str!(concat!(
      env!("CARGO_MANIFEST_DIR"),
      "/../../config/factory/presets/ticket-delivery/issue-summary-v2.json"
    )))
    .unwrap();
    template.schemas.insert(
      key("summary"),
      serde_json::from_value(release["schemas"]["summary"].clone()).unwrap(),
    );
  }
  let FlowValueSchema::Object { fields } = &mut template.schemas.get_mut(&key("summary")).unwrap().shape else {
    panic!("expected Issue summary");
  };
  fields.insert(
    key("priority"),
    FlowFieldSchema::required(FlowValueSchema::Enum {
      values: vec![json!("low"), json!("high")],
    }),
  );
  let edge = template
    .transitions
    .iter_mut()
    .find(|edge| edge.predecessor() == &key("implementation_rework_entry"))
    .unwrap();
  let mut configured = serde_json::to_value(&*edge).unwrap();
  configured["max_repeats"] = json!(1);
  *edge = serde_json::from_value(configured).unwrap();
  let checks = TicketDeliveryChecks {
    review: [if legacy {
      "legacy_implementation_failed"
    } else {
      "implementation_failed"
    }; 2],
    repository: ["passed"; 2],
    candidates: Mutex::default(),
    review_ttl_millis: None,
    validation_ttl_millis: None,
  };
  let (snapshot, step, _) = run_development(
    template,
    checks,
    None,
    None,
    0,
    DevelopmentInput::IssueSize("small"),
    verified_capture,
  )
  .await;
  assert_eq!(step, key("implementation_rework_exhausted"));
  let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
  serde_json::to_value(summary).unwrap()["human_actions"][0]["context"]["public_check_failures"].clone()
}

#[test]
fn ticket_delivery_human_review_keeps_specification_references_out_of_the_run_description() {
  crate::factory_flow_tests::run_ready(async {
    let checks = TicketDeliveryChecks {
      review: ["indeterminate", "satisfied"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, step, store) = run_development(
      development_template(&[], true),
      checks,
      None,
      None,
      0,
      DevelopmentInput::IssueSize("large"),
      false,
    )
    .await;
    assert_eq!(step, key("code_review_needs_human_input"));
    let approved = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|record| record.input().node() == &key("specification_accepted"))
      .unwrap();
    let references = approved.payload().value();
    let details = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store)),
    )
    .handle_query(
      &delivery_context(),
      crate::GetFactoryRunQuery {
        run_id: snapshot.run.id(),
      },
    )
    .await
    .unwrap();
    let action = &details.diagnostics.human_actions[0];
    assert_eq!(action.node_key, key("code_review_needs_human_input"));
    let wire = serde_json::to_string(action).unwrap();
    for field in ["manifest", "bundle"] {
      let artifact = serde_json::from_value(references[field].clone()).unwrap();
      crate::assert_retained_specification_approval(&snapshot, &artifact, approved.digest().unwrap());
      assert!(
        !wire.contains(references[field]["artifact_id"].as_str().unwrap()),
        "Run details must not disclose artifact references"
      );
    }
  });
}

#[test]
fn ticket_delivery_reviews_each_candidate_before_protected_validation() {
  crate::factory_flow_tests::run_ready(async {
    let mut template = delivery_development_template();
    // Exercise an operator's smaller Flow limit independently of the preset's
    // five-pass default, covered by the dedicated exhaustion contract above.
    let edge = template
      .transitions
      .iter_mut()
      .find(|edge| edge.predecessor() == &key("implementation_rework_entry"))
      .unwrap();
    let mut configured = serde_json::to_value(&*edge).unwrap();
    configured["max_repeats"] = json!(1);
    *edge = serde_json::from_value(configured).unwrap();
    for (review, repository, expected, order) in [
      (["satisfied"; 2], ["passed"; 2], "verified_candidate", "IRV"),
      (
        ["violated", "satisfied"],
        ["passed", "failed"],
        "implementation_rework_exhausted",
        "IRIRV",
      ),
      (["satisfied"; 2], ["failed", "passed"], "verified_candidate", "IRVIRV"),
      (
        ["satisfied"; 2],
        ["indeterminate", "passed"],
        "validation_needs_human_input",
        "IRV",
      ),
      (
        ["indeterminate", "satisfied"],
        ["passed"; 2],
        "code_review_needs_human_input",
        "IR",
      ),
    ] {
      let outputs = TicketDeliveryChecks {
        review,
        repository,
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) = ticket_delivery_development_snapshot(template.clone(), outputs, None).await;
      assert_eq!(terminal, key(expected), "{review:?}/{repository:?}");
      if expected == "verified_candidate" {
        assert_eq!(snapshot.run.state(), FactoryRunState::Completed);
      } else {
        assert_eq!(
          snapshot.run.state(),
          FactoryRunState::Waiting,
          "{expected} must hold the Run for an operator"
        );
        let gate = snapshot
          .flow
          .attempts
          .iter()
          .find(|attempt| attempt.node_key() == &key(expected))
          .unwrap();
        let input = snapshot
          .flow
          .data
          .inputs
          .iter()
          .find(|input| input.digest().unwrap() == gate.input_digest())
          .unwrap();
        let data = input.payload().value();
        match expected {
          "code_review_needs_human_input" => assert_eq!(
            data["findings"],
            json!(["Could not verify response status for a missing fixture"])
          ),
          "validation_needs_human_input" => assert_eq!(data["classes"][1]["outcome"], "indeterminate"),
          "implementation_rework_exhausted" => assert_eq!(data["remediation"], json!(["Preserve the public contract"])),
          _ => unreachable!(),
        }
      }
      for accepted in snapshot
        .flow
        .data
        .records
        .iter()
        .filter(|record| record.input().node() == &key("code_review_gate") && record.outcome() == &key("accepted"))
      {
        let review = snapshot
          .flow
          .data
          .records
          .iter()
          .find(|record| {
            record.input().node() == &key("review")
              && record.payload().value()["candidate_revision"]
                == accepted.input().payload().value()["review"]["candidate_revision"]
          })
          .unwrap();
        let build = review.build_provenance().unwrap();
        assert_eq!(
          review.metadata().unwrap()["build"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
          ["outputs", "primary_fresh_until", "profile"],
          "the entire Build metadata is a supported input projection for existing Runs"
        );
        let output = build
          .outputs()
          .iter()
          .find(|output| output.name == build.profile().result_output)
          .unwrap();
        assert_delivery_card(&snapshot, accepted, "Code review", &[json!(output.artifact)]);
      }
      let attempts = &snapshot.flow.data.build_intents;
      let stages = |name| {
        let mut selected = attempts
          .iter()
          .filter(|row| row.input().node() == &key(name))
          .collect::<Vec<_>>();
        selected.sort_unstable_by_key(|intent| intent.node().number());
        selected
      };
      let authors = stages("protected_tests");
      assert_eq!(authors.len(), 1, "rework must keep the original test bundle");
      let author = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.node_attempt_id() == authors[0].node().id())
        .unwrap();
      let inventory = &author
        .build_provenance()
        .unwrap()
        .outputs()
        .iter()
        .find(|output| output.name == key("protected_inventory"))
        .unwrap()
        .artifact;

      let mut observed = attempts
        .iter()
        .filter_map(|intent| {
          let stage = match intent.input().node().as_str() {
            "implementation" => 'I',
            "review" => 'R',
            "protected_validation" => 'V',
            _ => return None,
          };
          Some((intent.node().started_at(), stage))
        })
        .collect::<Vec<_>>();
      observed.sort_unstable();
      assert_eq!(observed.into_iter().map(|(_, stage)| stage).collect::<String>(), order);

      let implementations = stages("implementation");
      let reviews = stages("review");
      assert_ne!(
        implementations[0].profile().task_digest,
        reviews[0].profile().task_digest
      );
      let acceptance = snapshot.work.artifacts().acceptance();
      assert_eq!(
        serde_json::to_value(authors[0].input()).unwrap()["work_acceptance"],
        json!(acceptance)
      );
      for intent in authors.iter().chain(&implementations).chain(&reviews) {
        assert!(
          intent.input().context().unwrap().entries().iter().any(|entry| {
            matches!(
              entry.source_kind(),
              ContextSourceKind::Task | ContextSourceKind::Specification
            ) && entry.source() == &FactoryContextReference::Artifact(acceptance.clone())
          }),
          "the configured stage {} must receive the exact Work acceptance",
          intent.input().node()
        );
        let wire = serde_json::to_string(intent.input()).unwrap();
        assert!(!wire.contains("protected_inventory"));
        assert!(!wire.contains(&inventory.artifact_id().to_string()));
      }
      let public_contract = implementations[0].profile().capture_deliverables.as_ref().unwrap();
      for validation in stages("protected_validation") {
        assert_eq!(
          validation.profile().capture_deliverables.as_ref(),
          Some(public_contract)
        );
        let review = reviews
          .iter()
          .find(|review| {
            review.input().context().unwrap().subject() == validation.input().context().unwrap().subject()
              && review.node().started_at() < validation.node().started_at()
          })
          .expect("validation must follow review of its exact candidate");
        let payload = validation.input().payload().value();
        let reviewed = review.input().payload().value();
        assert_eq!(payload["candidate_manifest"], reviewed["manifest"]);
        assert_eq!(payload["candidate_bundle"], reviewed["bundle"]);
        assert_eq!(payload["protected_inventory"], json!(inventory));
        assert_eq!(payload["classes"], json!(["project.custom", "repository.checks"]));
      }
      if let [initial, replacement] = implementations.as_slice() {
        let (initial, replacement) = (initial.input().payload().value(), replacement.input().payload().value());
        let first = reviews[0].input().payload().value();
        let second = reviews[1].input().payload().value();
        assert_ne!(first["candidate_revision"], second["candidate_revision"]);
        assert_eq!(replacement["parent"]["candidate_revision"], first["candidate_revision"]);
        assert_eq!(replacement["accepted_contract"], initial["accepted_contract"]);
        assert_eq!(replacement["test_scope"], initial["test_scope"]);
        let findings = if review[0] == "violated" {
          json!(["Preserve the response status", "Handle the empty response body"])
        } else {
          json!(["Preserve the public contract"])
        };
        assert_eq!(replacement["remediation"], findings);
      }
      if repository[0] == "indeterminate" {
        assert!(stages("validation_classification").is_empty());
      }
    }
  });
}

#[test]
fn ticket_delivery_v7_reports_a_baseline_failure_without_reworking_the_candidate() {
  use crate::{AuthorizedQueryHandler, FactoryDiscoveryHandlers, GetFactoryRunQuery, TrustedNetworkManagementPolicy};

  crate::factory_flow_tests::run_ready(async {
    let (mut template, _, _) = publication_permissions(crate::delivery_v7_template_fixture());
    bind_baseline_observation_schema(&mut template);
    let checks = TicketDeliveryChecks {
      review: ["implementation_public_module_baseline_failure"; 2],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, store) = run_development(
      template,
      checks,
      None,
      None,
      0,
      DevelopmentInput::IssueSize("small"),
      true,
    )
    .await;
    assert_eq!(terminal, key("implementation_checks_unavailable"));
    let attempts = &snapshot.flow.attempts;
    assert_eq!(
      attempts
        .iter()
        .filter(|attempt| attempt.node_key() == &key("implementation"))
        .count(),
      1
    );
    for node in [
      "implementation_rework_entry",
      "review",
      "protected_validation",
      "publish_pull_request",
    ] {
      assert!(
        !attempts.iter().any(|attempt| attempt.node_key() == &key(node)),
        "unexpected {node}"
      );
    }
    let read = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryDiscoveryHandlers::new(store)),
    );
    let run_id = snapshot.run.id();
    let summary = read
      .handle_query(&delivery_context(), GetFactoryRunQuery { run_id })
      .await
      .unwrap();
    let completion = serde_json::to_value(summary.diagnostics.completion.unwrap()).unwrap();
    assert_eq!(completion["outcome"], "blocked");
    assert_eq!(completion["command_status"], Value::Null);
    assert_eq!(completion.get("preparation_failure"), None);
    assert_eq!(
      completion["public_check_failures"],
      json!([{
        "command": "python3 -m unittest tools.tests.test_factory_model_session",
        "exit_code": 1,
        "blocker_reason": "baseline_failure",
        "diagnostic": "The login fixture failed on both revisions in the same environment."
      }])
    );
  });
}

pub(crate) fn project_delivery_template() -> FlowDefinitionTemplate {
  project_delivery_template_with_checks(
    json!([{"class":"repository.required","argv":["cargo","test","--locked","--offline"]}]),
  )
}

fn project_delivery_template_with_checks(checks: Value) -> FlowDefinitionTemplate {
  let (mut template, _, _) = publication_permissions(crate::delivery_v17_template_fixture());
  let verifier = verifier_fixture_node(&mut template.nodes, "protected_validation");
  edit_verifier_fixture_binding(verifier, |_, fields| {
    fields.insert(key("repository_checks"), FlowValueMapping::Constant { value: checks });
  });
  bind_baseline_observation_schema(&mut template);
  template
}

fn project_delivery_publisher() -> Arc<Publisher> {
  Arc::new(Publisher {
    behavior: PublicationCase::Normal,
    lost: AtomicBool::new(false),
    lose_first_recovery_probe: AtomicBool::new(false),
    writes: Mutex::default(),
    requests: Mutex::default(),
  })
}

pub(crate) fn project_verifier_environment_fixture(
  node: &str,
  managed_task_digest: Option<FactoryDigest>,
) -> octacity_server_store::FactoryBuildEnvironment {
  let mut contract = json!({
    "version": "v1", "execution": {"commands":["test"]},
    "base_image": format!("fixture/image@sha256:{}", "a".repeat(64)),
    "platform": {"os":"linux","architecture":"amd64"},
    "dependency_inputs": [], "allowed_sources": [],
    "limits": {"cpu_millis":1000,"memory_bytes":1073741824,"disk_bytes":1073741824,"elapsed_millis":90000}
  });
  if let Some(task) = managed_task_digest {
    contract["managed_task_digest"] = json!(task);
  }
  let bindings: octacity_server_store::ProjectEnvironmentBindings =
    serde_json::from_value(json!({"checks":contract})).unwrap();
  let selection = octacity_server_store::BuildEnvironmentSelection {
    project_policy_version: octacity_server_domain::ProjectPolicyVersion::INITIAL,
    nodes: [(node.parse().unwrap(), key("checks"))].into(),
  };
  let mut environment = bindings.resolve_builds([&selection]).unwrap().pop().unwrap();
  environment.pipeline = Some(octacity_server_store::FactoryBuildEnvironmentPipeline {
    id: octacity_server_domain::PipelineId::generate(),
    nodes: vec![node.parse().unwrap()],
  });
  environment
}

#[test]
fn published_project_delivery_uses_the_selected_plan_for_each_stack() {
  crate::factory_flow_tests::run_ready(async {
    let installed: Value = serde_json::from_str(include_str!(
      "../../../../../../../deployment/local-stand/factory-delivery.json"
    ))
    .unwrap();
    for (checks, expected) in [
      (
        installed["octacity_verification_checks"].clone(),
        vec!["repository.rust", "repository.ui"],
      ),
      (
        json!([{"class":"repository.node","argv":["node","--test","./contract.test.mjs"]}]),
        vec!["repository.node"],
      ),
    ] {
      let publisher = project_delivery_publisher();
      let (snapshot, terminal, _) = run_development(
        project_delivery_template_with_checks(checks.clone()),
        TicketDeliveryChecks::passing(),
        Some(publisher.clone()),
        None,
        0,
        DevelopmentInput::ProjectCheckIssue,
        true,
      )
      .await;
      assert_eq!(terminal, key("delivered_for_review"));
      let requests = publisher.requests.lock().unwrap();
      let [publication] = requests.as_slice() else {
        panic!("expected one publication for the selected plan");
      };
      let (_, report) = octacity_server_store::PrReworkMaterial::from_publication(&snapshot, publication.operation_id)
        .unwrap()
        .expect("the published candidate retains its selected verifier record");
      assert_eq!(report.input().payload().value()["repository_checks"], checks);
      let classes = report.payload().value()["classes"].as_array().unwrap();
      let project_classes: Vec<_> = classes
        .iter()
        .filter_map(|row| row["class"].as_str())
        .filter(|class| expected.contains(class))
        .collect();
      assert_eq!(project_classes, expected);
      assert!(classes.iter().all(|row| row["outcome"] == "passed"));
    }
  });
}

#[test]
fn project_delivery_classifies_confirmed_source_failure_with_unexecuted_protected_checks() {
  crate::factory_flow_tests::run_ready(async {
    let publisher = project_delivery_publisher();
    let (snapshot, terminal, _) = run_development(
      project_delivery_template(),
      TicketDeliveryChecks {
        repository: ["source_rejected", "passed"],
        ..TicketDeliveryChecks::passing()
      },
      Some(publisher.clone()),
      None,
      0,
      DevelopmentInput::ProjectCheckIssue,
      true,
    )
    .await;
    assert_eq!(terminal, key("delivered_for_review"));
    let classification = snapshot
      .flow
      .data
      .inputs
      .iter()
      .find(|input| input.node() == &key("validation_classification"))
      .unwrap();
    let classes = classification.payload().value()["request"]["classes"]
      .as_array()
      .unwrap();
    assert!(classes.iter().all(|row| row["outcome"] == "indeterminate"
      && row["preparation_failure"] == "source_preparation_rejected"
      && row.get("repository_failure").is_none()));
    assert_eq!(publisher.requests.lock().unwrap().len(), 1);
  });
}

#[test]
fn project_delivery_blocks_publication_without_the_admitted_verification_environment() {
  crate::factory_flow_tests::run_ready(async {
    let publisher = project_delivery_publisher();
    let (snapshot, terminal, _) = run_development(
      project_delivery_template(),
      TicketDeliveryChecks {
        review: ["satisfied"; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      },
      Some(publisher.clone()),
      None,
      0,
      DevelopmentInput::IssueSize("small"),
      true,
    )
    .await;
    assert!(
      snapshot
        .flow
        .data
        .records
        .iter()
        .any(|record| record.input().node() == &key("publish_pull_request"))
    );
    assert_eq!(terminal, key("publication_blocked"));
    assert!(publisher.writes.lock().unwrap().is_empty());
  });
}

#[test]
fn project_delivery_rework_updates_the_pr_only_after_its_own_required_checks() {
  crate::factory_flow_tests::run_ready(async {
    let (origin, terminal, store) = run_development(
      project_delivery_template(),
      TicketDeliveryChecks::passing(),
      Some(project_delivery_publisher()),
      None,
      0,
      DevelopmentInput::ProjectCheckIssue,
      true,
    )
    .await;
    assert_eq!(terminal, key("delivered_for_review"));
    let (_, original) = origin.resolved_terminal_result().unwrap().unwrap();
    let receipt: FactoryDigest = serde_json::from_value(original.payload().value()["receipt"].clone()).unwrap();
    let (material, _) = octacity_server_store::PrReworkMaterial::from_publication(&origin, receipt)
      .unwrap()
      .unwrap();
    let original_candidate = original.discovery().unwrap().published_candidate().unwrap();
    let exact = original_candidate.exact();
    let head = original_candidate.candidate_revision();
    let branch = &original.payload().value()["external"]["branch_reference"];
    let payload = json!({
      "branch":branch, "native_repository":"417", "origin_run":origin.run.id(), "publication":receipt,
      "triggers":[FactoryDigest::from_bytes([99;32])], "remediation":["Address the authorized findings."],
      "material":material,
    });
    for (outcome, terminal, identity) in [
      ("check_timed_out", "validation_needs_human_input", "blocked-rework"),
      ("passed", "pull_request_updated", "approved-rework"),
    ] {
      let work = WorkEnvelope::new(
        WorkEnvelopeId::generate(),
        origin.work.configuration().clone(),
        identity.parse().unwrap(),
        ExactSubject::new(exact.project_id(), exact.repository_id(), head.clone()),
        origin.work.artifacts().clone(),
        WorkClassification::new(
          origin.work.priority(),
          origin.work.risk(),
          origin.work.metadata().clone(),
        ),
      )
      .unwrap();
      let publisher = project_delivery_publisher();
      let (rework, settled, _) = run_development(
        project_delivery_template(),
        TicketDeliveryChecks {
          repository: [outcome; 2],
          ..TicketDeliveryChecks::passing()
        },
        Some(publisher.clone()),
        None,
        0,
        DevelopmentInput::AdmittedPullRequest {
          payload: payload.clone(),
          work: Box::new(work),
          store: store.clone(),
          project_environments: true,
        },
        true,
      )
      .await;
      assert_eq!(settled, key(terminal));
      let validation = rework
        .flow
        .data
        .build_intents
        .iter()
        .find(|row| row.input().node() == &key("protected_validation"))
        .unwrap();
      assert_eq!(
        validation.input().payload().value()["repository_checks"][0]["class"],
        "repository.required"
      );
      assert_eq!(validation.input().exact_resource().unwrap().base_revision(), head);
      let requests = publisher.requests.lock().unwrap();
      if outcome == "passed" {
        let [update] = requests.as_slice() else {
          panic!("exactly one PR update")
        };
        assert_eq!(update.rework.as_ref().unwrap().head, *head);
        assert_ne!(update.candidate.candidate_revision(), head);
      } else {
        assert!(requests.is_empty());
        assert!(publisher.writes.lock().unwrap().is_empty());
      }
    }
  });
}

#[test]
fn ticket_delivery_v7_publishes_only_the_verified_candidate() {
  crate::factory_flow_tests::run_ready(assert_v7_repository_check_journey(
    ["passed"; 2],
    "delivered_for_review",
    &["passed"],
    false,
  ));
}

#[test]
fn ticket_delivery_v7_publishes_verified_checks_for_the_replacement_candidate() {
  crate::factory_flow_tests::run_ready(assert_v7_repository_check_journey(
    ["failed", "passed"],
    "delivered_for_review",
    &["failed", "passed"],
    true,
  ));
}

#[test]
fn ticket_delivery_v7_uses_the_selected_verifier_for_publication_and_display() {
  crate::factory_flow_tests::run_ready(async {
    for (include_checks, selection) in [
      (false, VerifierSelection::Current),
      (true, VerifierSelection::Current),
      (true, VerifierSelection::PriorAtAction),
      (true, VerifierSelection::PriorAtGate),
    ] {
      assert_v7_selected_verifier(include_checks, selection).await;
    }
  });
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum VerifierSelection {
  Current,
  PriorAtAction,
  PriorAtGate,
}

fn edit_verifier_fixture_binding(
  node: &mut FlowTemplateNode,
  edit: impl FnOnce(&mut BTreeMap<FactoryKey, FlowInputSource>, &mut BTreeMap<FactoryKey, FlowValueMapping>),
) {
  // Read the preset's private source catalogue once. All edits below use typed projections.
  let mut wire = serde_json::to_value(&node.input_binding).unwrap();
  let mut sources = serde_json::from_value(wire["sources"].take()).unwrap();
  let FlowValueMapping::Object { mut fields } = node.input_binding.mapping().value().clone() else {
    panic!("expected a preset input object");
  };
  edit(&mut sources, &mut fields);
  node.input_binding = FlowInputBinding::new(
    sources,
    FlowDataMapping::new(FlowValueMapping::Object { fields }).unwrap(),
  )
  .unwrap();
}

fn verifier_fixture_node<'nodes>(nodes: &'nodes mut [FlowTemplateNode], name: &str) -> &'nodes mut FlowTemplateNode {
  nodes.iter_mut().find(|node| node.key.as_str() == name).unwrap()
}

fn verifier_selection_template(include_checks: bool, selection: VerifierSelection) -> FlowDefinitionTemplate {
  let (mut template, _, _) = publication_permissions(crate::delivery_v7_template_fixture());
  bind_baseline_observation_schema(&mut template);
  let pointer = |path: &str| FlowValueMapping::Pointer { path: path.into() };
  let record = |node: &str, outcome: &str, view: FlowRecordView, path: &str| FlowInputSource::Record {
    node: key(node),
    outcome: key(outcome),
    view,
    path: path.into(),
  };
  let choose_expiry = |current| FlowValueMapping::IfPresent {
    path: "/select_prior".into(),
    then: Box::new(pointer("/prior_until")),
    otherwise: Box::new(pointer(current)),
  };

  let verifier = verifier_fixture_node(&mut template.nodes, "protected_validation");
  let mut prior = verifier.clone();
  prior.key = key("previous_verifier");
  edit_verifier_fixture_binding(&mut prior, |_, fields| {
    fields.insert(
      key("repository_checks"),
      FlowValueMapping::Constant {
        value: json!([
          {"class":"repository.previous", "argv":["python3","-m","unittest","tools.tests.test_previous_verifier"]}
        ]),
      },
    );
  });
  edit_verifier_fixture_binding(verifier, |sources, _| {
    sources.insert(
      key("review_decision"),
      record(
        "previous_verifier",
        "observed",
        FlowRecordView::InputPayload,
        "/review_record",
      ),
    );
  });
  template.nodes.push(prior);
  for edge in &mut template.transitions {
    if matches!(edge.target(), FlowTransitionTarget::Node(node) if node == &key("protected_validation")) {
      assert_eq!(edge.max_repeats(), 0);
      *edge = FlowTransition::new(
        edge.predecessor().clone(),
        edge.outcome().clone(),
        FlowTransitionTarget::Node(key("previous_verifier")),
      );
    }
  }
  template.transitions.push(FlowTransition::new(
    key("previous_verifier"),
    key("observed"),
    FlowTransitionTarget::Node(key("protected_validation")),
  ));

  let FlowValueSchema::Object { fields } = &template.schemas[&key("pull_request_publication")].shape else {
    panic!("expected publication input object");
  };
  let expiry = fields[&key("valid_until")].clone();
  for (name, select_prior) in [
    ("protected_validation_gate", selection == VerifierSelection::PriorAtGate),
    ("publish_pull_request", selection == VerifierSelection::PriorAtAction),
  ] {
    let node = verifier_fixture_node(&mut template.nodes, name);
    let FlowValueSchema::Object { fields } = &mut template.schemas.get_mut(&node.input_schema).unwrap().shape else {
      panic!("expected a verifier selection input object");
    };
    fields.insert(key("prior_until"), expiry.clone());
    fields.insert(key("select_prior"), FlowFieldSchema::optional(FlowValueSchema::Boolean));
    edit_verifier_fixture_binding(node, |sources, fields| {
      sources.insert(
        key("previous"),
        record(
          "previous_verifier",
          "observed",
          FlowRecordView::Metadata,
          "/build/outputs/validation_facts/data/payload/value/fresh_until",
        ),
      );
      fields.insert(key("prior_until"), pointer("/previous"));
      if select_prior {
        fields.insert(key("select_prior"), FlowValueMapping::Constant { value: json!(true) });
      }
      if name == "publish_pull_request" {
        sources.insert(
          key("selected"),
          record(
            "protected_validation_gate",
            "passed",
            FlowRecordView::Payload,
            "/valid_until",
          ),
        );
        fields.insert(key("valid_until"), pointer("/selected"));
      }
    });
  }

  let selection_schema = key("selected_verification");
  template.schemas.insert(
    selection_schema.clone(),
    FlowTemplateSchema {
      identity: key("test.selected-verification"),
      version: key("v1"),
      shape: FlowValueSchema::Object {
        fields: BTreeMap::from([
          (
            key("summary"),
            FlowFieldSchema::required(FlowValueSchema::Reference { schema: key("summary") }),
          ),
          (key("valid_until"), expiry),
        ]),
      },
    },
  );
  let gate = verifier_fixture_node(&mut template.nodes, "protected_validation_gate");
  gate
    .outcomes
    .iter_mut()
    .find(|outcome| outcome.key == key("passed"))
    .unwrap()
    .schema = selection_schema;
  let gate_output = FlowDataMapping::new(FlowValueMapping::Object {
    fields: BTreeMap::from([
      (key("summary"), pointer("/summary")),
      (key("valid_until"), choose_expiry("/facts/fresh_until")),
    ]),
  })
  .unwrap();
  gate.gate = Some(
    gate
      .gate
      .take()
      .unwrap()
      .with_output_mapping(key("passed"), gate_output)
      .unwrap(),
  );
  let prepare = verifier_fixture_node(&mut template.nodes, "prepare_pull_request");
  edit_verifier_fixture_binding(prepare, |sources, _| {
    sources.insert(
      key("accepted"),
      FlowInputSource::Predecessor {
        view: FlowRecordView::Payload,
        path: "/summary".into(),
      },
    );
  });
  let publish = verifier_fixture_node(&mut template.nodes, "publish_pull_request");
  let action = publish.action.take().unwrap();
  let mut parameters = action.parameters().clone();
  parameters["valid_until"] = json!(FlowDataMapping::new(choose_expiry("/valid_until")).unwrap());
  parameters["include_verified_checks"] = json!(include_checks);
  publish.action = Some(FlowActionBinding::new(action.plugin().clone(), action.action().clone(), parameters).unwrap());
  template
}

async fn assert_v7_selected_verifier(include_checks: bool, selection: VerifierSelection) {
  let publisher = Arc::new(Publisher {
    behavior: PublicationCase::Normal,
    lost: AtomicBool::new(false),
    lose_first_recovery_probe: AtomicBool::new(false),
    writes: Mutex::default(),
    requests: Mutex::default(),
  });
  let (snapshot, terminal, _) = run_development(
    verifier_selection_template(include_checks, selection),
    TicketDeliveryChecks {
      review: ["satisfied"; 2],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    },
    Some(publisher.clone()),
    None,
    0,
    DevelopmentInput::IssueSize("small"),
    true,
  )
  .await;
  let issue = octacity_server_store::IssueWorkAssociation {
    project_id: snapshot.run.subject().project_id(),
    issue_id: octacity_server_domain::IssueId::generate(),
    request_id: None,
    requirements_version: None,
    work_id: snapshot.work.id(),
    run_id: snapshot.run.id(),
  };
  let configuration = snapshot.run.configuration();
  let flow = snapshot.admitted_flow.root_run().definition();
  let monitor = crate::confirmed_pr_monitor_publication(&snapshot, &issue, configuration, flow).unwrap();
  for (verifier, expected) in [("previous_verifier", "failed"), ("protected_validation", "passed")] {
    assert!(snapshot.flow.data.records.iter().any(|row| {
      row.input().node() == &key(verifier)
        && row.payload().value()["classes"]
          .as_array()
          .unwrap()
          .iter()
          .any(|class| class["outcome"] == expected)
    }));
  }
  if selection != VerifierSelection::Current {
    assert!(monitor.is_none(), "a stopped publication supplies no monitor receipt");
    assert_eq!(terminal, key("publication_blocked"), "{selection:?}");
    let publication = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|row| row.input().node() == &key("publish_pull_request"))
      .unwrap();
    assert_eq!(
      publication.payload().value(),
      &json!({"reason":"candidate_proof_mismatch"})
    );
    assert!(publisher.requests.lock().unwrap().is_empty());
    return;
  }
  assert_eq!(terminal, key("delivered_for_review"));
  let requests = publisher.requests.lock().unwrap();
  let [request] = requests.as_slice() else {
    panic!("expected one publication")
  };
  let monitor = monitor.expect("the completed Delivery terminal supplies a monitor receipt");
  assert_eq!(monitor.review_id.as_str(), "23");
  assert_eq!(monitor.branch.as_str(), "refs/heads/reviewed-candidate");
  assert_eq!(monitor.binding.candidate, request.candidate);
  assert_eq!(monitor.publication.receipt, request.operation_id);
  let (_, selected_verification) =
    octacity_server_store::PrReworkMaterial::from_publication(&snapshot, request.operation_id)
      .unwrap()
      .expect("restore the verifier selected by this publication even with earlier observations");
  assert_eq!(selected_verification.input().node(), &key("protected_validation"));
  let other_configuration = FactoryConfigurationRef::new(
    configuration.id(),
    configuration.version(),
    configuration.project_id(),
    FactoryDigest::from_bytes([250; 32]),
  );
  assert!(
    crate::confirmed_pr_monitor_publication(&snapshot, &issue, &other_configuration, flow)
      .unwrap()
      .is_none()
  );
  let summary = request
    .review_metadata
    .as_ref()
    .unwrap()
    .summary_with_verification(4096);
  if include_checks {
    let summary = summary.unwrap();
    assert!(summary.contains("tools.tests.test_factory_model_session"), "{summary}");
    assert!(!summary.contains("tools.tests.test_previous_verifier"), "{summary}");
  } else {
    assert!(summary.is_none());
  }
}

#[test]
fn ticket_delivery_v7_holds_publication_when_a_required_check_is_unavailable() {
  crate::factory_flow_tests::run_ready(assert_v7_repository_check_journey(
    ["check_timed_out"; 2],
    "validation_needs_human_input",
    &["indeterminate"],
    false,
  ));
}

#[test]
fn ticket_delivery_v7_exposes_an_installed_plan_mismatch_on_the_waiting_run() {
  crate::factory_flow_tests::run_ready(assert_v7_repository_check_journey(
    ["repository_check_plan_mismatch"; 2],
    "validation_needs_human_input",
    &["indeterminate"],
    false,
  ));
}

async fn assert_v7_repository_check_journey(
  repository: [&'static str; 2],
  expected: &str,
  expected_checks: &[&str],
  extra_suite: bool,
) {
  let (mut template, _, _) = publication_permissions(crate::delivery_v7_template_fixture());
  let mut declared = vec![json!({
    "class":"repository.octacity",
    "argv":["python3","-m","unittest","tools.tests.test_factory_model_session","tools.tests.test_factory_stand_flow"]
  })];
  if extra_suite {
    declared.push(json!({"class":"repository.smoke", "argv":["python3","-m","unittest","tools.tests.test_smoke"]}));
    let node = template
      .nodes
      .iter_mut()
      .find(|node| node.key == key("protected_validation"))
      .unwrap();
    let mut binding = serde_json::to_value(&node.input_binding).unwrap();
    binding["mapping"]["value"]["fields"]["repository_checks"]["value"] = json!(declared);
    node.input_binding = serde_json::from_value(binding).unwrap();
    let node = template
      .nodes
      .iter_mut()
      .find(|node| node.key == key("publish_pull_request"))
      .unwrap();
    let mut action = serde_json::to_value(&node.action).unwrap();
    action["parameters"]["include_verified_checks"] = json!(true);
    node.action = serde_json::from_value(action).unwrap();
  }
  bind_baseline_observation_schema(&mut template);
  let checks = TicketDeliveryChecks {
    review: ["satisfied"; 2],
    repository,
    candidates: Mutex::default(),
    review_ttl_millis: None,
    validation_ttl_millis: None,
  };
  let publisher = Arc::new(Publisher {
    behavior: PublicationCase::Normal,
    lost: AtomicBool::new(false),
    lose_first_recovery_probe: AtomicBool::new(false),
    writes: Mutex::default(),
    requests: Mutex::default(),
  });
  let (snapshot, terminal, _) = run_development(
    template,
    checks,
    Some(publisher.clone()),
    None,
    0,
    DevelopmentInput::IssueSize("small"),
    true,
  )
  .await;
  assert_eq!(terminal, key(expected));
  let intents = |stage: &str| {
    let mut selected: Vec<_> = snapshot
      .flow
      .data
      .build_intents
      .iter()
      .filter(|row| row.input().node() == &key(stage))
      .collect();
    selected.sort_by_key(|row| row.node().number());
    selected
  };
  let [base] = intents("tests_on_base").try_into().unwrap();
  let baseline = base.input().payload().value();
  let inventory = baseline["artifact_id"].as_str().unwrap();
  let prepared = snapshot
    .flow
    .data
    .records
    .iter()
    .find(|row| row.input().node() == &key("protected_tests"))
    .unwrap();

  let coders = intents("implementation");
  let reviews = intents("review");
  let validations = intents("protected_validation");
  assert_eq!(coders.len(), expected_checks.len());
  assert_eq!(reviews.len(), expected_checks.len());
  assert_eq!(validations.len(), expected_checks.len());
  for (((coder, review), validation), &outcome) in
    coders.into_iter().zip(reviews).zip(&validations).zip(expected_checks)
  {
    assert!(base.node().number() < coder.node().number());
    assert!(coder.node().number() < review.node().number());
    assert!(review.node().number() < validation.node().number());
    let candidate = validation.input().payload().value();
    let reviewed = review.input().payload().value();
    assert_eq!(candidate["candidate_revision"], reviewed["candidate_revision"]);
    assert_eq!(candidate["candidate_digest"], reviewed["candidate_digest"]);
    assert_eq!(candidate["candidate_bundle"], reviewed["bundle"]);
    assert_eq!(candidate["protected_inventory"], *baseline);
    assert_eq!(
      candidate["accepted_contract"],
      prepared.payload().value()["accepted_contract"]
    );
    assert_eq!(candidate["repository_checks"], json!(declared));
    let record = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|row| row.node_attempt_id() == validation.node().id())
      .unwrap();
    let repository_result = record.payload().value()["classes"]
      .as_array()
      .unwrap()
      .iter()
      .find(|row| row["class"] == declared.last().unwrap()["class"])
      .unwrap();
    assert_eq!(repository_result["outcome"], outcome);
    if repository[0] == "check_timed_out" {
      assert_eq!(
        repository_result["repository_targets"],
        json!([
          {"target":"tools.tests.test_factory_model_session","outcome":"failed","failure":"tests_failed"},
          {"target":"tools.tests.test_factory_stand_flow","outcome":"indeterminate","preparation_failure":"check_timed_out"}
        ])
      );
    }
    for input in [coder.input(), review.input()] {
      assert!(!serde_json::to_string(input).unwrap().contains(inventory));
    }
  }
  if extra_suite {
    let feedback = &intents("implementation")[1].input().payload().value()["validation_feedback"];
    assert_eq!(
      feedback[3],
      json!({
        "class":"repository.smoke", "outcome":"failed",
        "repository_failure":{"reason":"tests_failed", "argv":["python3","-m","unittest","tools.tests.test_smoke"]},
        "repository_targets":[{"target":"tools.tests.test_smoke","outcome":"failed","failure":"tests_failed"}]
      })
    );
  }

  let write_count = publisher.writes.lock().unwrap().len();
  let requests = publisher.requests.lock().unwrap().clone();
  if expected == "delivered_for_review" {
    assert_eq!(write_count, 1);
    let [request] = requests.as_slice() else {
      panic!("expected one publication request")
    };
    let checked = validations.last().unwrap().input().payload().value();
    assert_eq!(
      request.candidate.candidate_revision().as_str(),
      checked["candidate_revision"]
    );
    assert_eq!(
      request.candidate.changeset_digest().to_string(),
      checked["candidate_digest"]
    );
    let metadata = request.review_metadata.as_ref().unwrap();
    let summary = metadata.summary_with_verification(4096);
    if extra_suite {
      let (_, publication) = snapshot.resolved_terminal_result().unwrap().unwrap();
      let receipt = publication.payload().value()["receipt"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
      let (material, verification) = octacity_server_store::PrReworkMaterial::from_publication(&snapshot, receipt)
        .unwrap()
        .expect("retain the published candidate's validated protected inventory");
      assert_eq!(material.inventory.artifact_id().to_string(), inventory);
      assert_eq!(verification.node_attempt_id(), validations.last().unwrap().node().id());
      assert_eq!(material.retained_manifest.as_ref(), Some(&request.manifest));
      assert_rework_delivery_journey(&snapshot, receipt, &material).await;
      assert!(
        octacity_server_store::PrReworkMaterial::from_publication(&snapshot, FactoryDigest::from_bytes([99; 32]))
          .unwrap()
          .is_none()
      );
      let mut missing = snapshot.clone();
      missing
        .flow
        .data
        .records
        .retain(|record| record.node_attempt_id() != verification.node_attempt_id());
      assert!(
        octacity_server_store::PrReworkMaterial::from_publication(&missing, receipt)
          .unwrap()
          .is_none()
      );
      let original_gate = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.input().node() == &key("protected_validation_gate") && row.outcome() == &key("passed"))
        .unwrap();
      assert_rework_verification_gate(original_gate.input().payload().value().clone());
      let summary = summary.unwrap();
      assert!(summary.contains("### Verified checks"), "{summary}");
      assert!(
        summary.contains(request.candidate.candidate_revision().as_str()),
        "{summary}"
      );
      assert!(
        summary.contains(concat!(
          "- `tools.tests.test_factory_model_session` passed\n",
          "- `tools.tests.test_factory_stand_flow` passed\n",
          "- `tools.tests.test_smoke` passed\n"
        )),
        "{summary}"
      );
      assert!(!summary.contains("python3 -m unittest"), "{summary}");
      assert!(summary.contains("Protected checks passed"), "{summary}");
      assert!(!summary.contains(inventory), "{summary}");
      assert!(!summary.contains("project.custom"), "{summary}");
      let previous = validations[0].input().payload().value()["candidate_revision"]
        .as_str()
        .unwrap();
      assert!(!summary.contains(previous), "{summary}");
      let bounded = metadata.summary_with_verification(176).unwrap();
      assert!(bounded.contains("3 additional verified targets"), "{bounded}");
      assert!(bounded.len() <= 176);
    } else {
      assert!(summary.is_none());
    }
  } else {
    assert_eq!(write_count, 0);
    assert!(requests.is_empty());
    let gate = snapshot
      .flow
      .attempts
      .iter()
      .find(|attempt| attempt.node_key() == &terminal)
      .unwrap();
    let action = octacity_server_store::FactoryNodeActionDescription::from_snapshot(&snapshot, gate.id(), at(200))
      .unwrap()
      .context
      .unwrap();
    assert_eq!(
      action.preparation_failure,
      Some(serde_json::from_value(json!(repository[0])).unwrap())
    );
  }
}

async fn assert_rework_delivery_journey(
  origin: &FactoryRunSnapshot,
  receipt: FactoryDigest,
  material: &octacity_server_store::PrReworkMaterial,
) {
  let notes = ["Preserve the accepted response shape."];
  let payload = json!({
    "branch":"refs/heads/factory/rework", "origin_run":origin.run.id(),
    "publication":receipt, "triggers":[FactoryDigest::from_bytes([99;32])],
    "remediation":notes, "material":material,
  });
  let checks = TicketDeliveryChecks {
    review: ["violated", "satisfied"],
    repository: ["passed"; 2],
    candidates: Mutex::default(),
    review_ttl_millis: None,
    validation_ttl_millis: None,
  };
  let mut template = crate::delivery_v13_template_fixture();
  bind_baseline_observation_schema(&mut template);
  let coder = template
    .nodes
    .iter_mut()
    .find(|node| node.key == key("implementation"))
    .unwrap();
  let mut context = serde_json::to_value(coder.context_binding.as_ref().unwrap()).unwrap();
  assert!(
    context
      .as_object_mut()
      .unwrap()
      .remove("capture_on_work_base_when_present")
      .is_some()
  );
  coder.context_binding = Some(serde_json::from_value(context).unwrap());
  let (snapshot, terminal, _) = run_development(
    template,
    checks,
    None,
    None,
    0,
    DevelopmentInput::PullRequest(payload),
    true,
  )
  .await;
  assert_eq!(terminal, key("pr_rework_verified"));
  let input = |name| {
    snapshot
      .flow
      .data
      .inputs
      .iter()
      .filter(|row| row.node() == &key(name))
      .min_by_key(|row| row.generation())
      .unwrap()
  };
  let coder = input("implementation");
  assert_eq!(coder.payload().value()["remediation"], json!(notes));
  let work_head = snapshot.work.subject().repository().unwrap().base_revision();
  assert_eq!(coder.context().unwrap().checkout_revision(), Some(work_head));
  let correction = snapshot
    .flow
    .data
    .inputs
    .iter()
    .find(|input| input.node() == &key("implementation") && input.generation() == 1)
    .unwrap();
  let context = correction.context().unwrap();
  let previous = context
    .subject()
    .candidate()
    .expect("restore the first review candidate");
  assert_ne!(previous.candidate_revision(), work_head);
  assert_eq!(
    context.checkout_revision(),
    Some(work_head),
    "the previous tree must be captured on the PR head"
  );
  let review = snapshot
    .flow
    .data
    .inputs
    .iter()
    .filter(|row| row.node() == &key("review"))
    .max_by_key(|row| row.generation())
    .unwrap();
  let validation = input("protected_validation");
  let candidate = review.context().unwrap().subject().candidate().unwrap();
  assert_ne!(candidate.candidate_revision(), previous.candidate_revision());
  assert_ne!(candidate.candidate_revision(), work_head);
  assert_eq!(validation.context().unwrap().subject().candidate(), Some(candidate));
  assert_eq!(
    validation.payload().value()["protected_inventory"],
    json!(material.inventory)
  );
  assert!(
    validation.payload().value()["repository_checks"]
      .as_array()
      .is_some_and(|rows| !rows.is_empty())
  );
  assert!(snapshot.flow.data.inputs.iter().all(|row| !matches!(
    row.node().as_str(),
    "protected_tests" | "tests_on_base" | "publish_pull_request"
  )));
}

fn assert_rework_verification_gate(mut input: Value) {
  let template = crate::delivery_v13_template_fixture();
  let node = template
    .nodes
    .iter()
    .find(|node| node.key == key("protected_validation_gate"))
    .unwrap();
  let schemas = template.data_schemas().unwrap();
  let select = |value| {
    let payload = FlowPayload::new(&schemas[&node.input_schema], value).unwrap();
    node.gate.as_ref().unwrap().select_at(&payload, at(200)).unwrap()
  };
  assert_eq!(select(input.clone()), key("passed"));
  input["pr_head"] = json!("reviewed-head");
  assert_eq!(select(input.clone()), key("rework_verified"));
  let mut other_candidate = input.clone();
  other_candidate["facts"]["candidate_revision"] = json!("first-candidate");
  assert_eq!(select(other_candidate), key("invalid"));
  let mut stale = input.clone();
  stale["facts"]["fresh_until"] = json!(200);
  assert_eq!(select(stale), key("invalid"));
  let mut inconclusive = input;
  inconclusive["report"]["classes"][0]["outcome"] = json!("indeterminate");
  assert_eq!(select(inconclusive), key("failed"));
}

#[test]
fn ticket_delivery_rejects_stale_review_before_routing_environment_failure() {
  crate::factory_flow_tests::run_ready(async {
    let checks = TicketDeliveryChecks {
      review: ["environment_unavailable"; 2],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: Some(2),
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) =
      ticket_delivery_development_snapshot(delivery_development_template(), checks, None).await;
    assert_eq!(terminal, key("code_review_invalid"));
    assert!(
      !snapshot
        .flow
        .attempts
        .iter()
        .any(|attempt| attempt.node_kind() == FlowNodeKind::HumanGate)
    );
  });
}

pub(crate) struct TicketDeliveryChecks {
  review: [&'static str; 2],
  repository: [&'static str; 2],
  candidates: Mutex<Vec<Value>>,
  review_ttl_millis: Option<i64>,
  validation_ttl_millis: Option<i64>,
}

impl TicketDeliveryChecks {
  pub(crate) fn passing() -> Self {
    Self {
      review: ["satisfied"; 2],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    }
  }
}

impl FactoryTestOutputBuilder for TicketDeliveryChecks {
  fn outputs(
    &self,
    request: &CreateFactoryBuild,
    builds: &Builds,
    schema: &ImmutableReference,
    requirements: &[EvidenceRequirement],
  ) -> Option<FactoryNodeBuildOutputs> {
    let c = request.causality.as_ref();
    let wire: Value = serde_json::from_slice(&c.input).unwrap();
    let input = &wire["payload"]["value"];
    let report = match schema.identity().as_str() {
      "factory.base.summary" | "factory.ticket-delivery.issue-summary" if c.profile.node == key("implementation") => {
        let mut result = input["accepted"].clone();
        result["public_checks"] = match self.review[0] {
          "implementation_baseline_failure" => json!([{"command":"project test", "exit_code":1,
            "blocker_reason":"baseline_failure"}]),
          "implementation_public_module_baseline_failure" => json!([
            {"command":"python3 -m unittest tools.tests.test_factory_model_session", "exit_code":1,
              "blocker_reason":"baseline_failure",
              "diagnostic":"The login fixture failed on both revisions in the same environment."},
            {"command":"python3 -m unittest tools.tests.test_factory_stand_flow", "exit_code":0}
          ]),
          "implementation_environment_failure" => json!([{"command":"project test", "exit_code":127,
            "blocker_reason":"environment_failure"}]),
          "implementation_mixed_failure" => json!([
            {"command":"project test", "exit_code":1, "blocker_reason":"baseline_failure"},
            {"command":"project lint", "exit_code":-1, "blocker_reason":"baseline_failure"}
          ]),
          "implementation_unnamed_baseline_failure" => json!([{
            "command":" ", "exit_code":1, "blocker_reason":"baseline_failure"
          }]),
          "implementation_unnamed_environment_failure" => json!([
            {"command":"project test", "exit_code":1, "blocker_reason":"baseline_failure"},
            {"command":" ", "exit_code":127, "blocker_reason":"environment_failure"}
          ]),
          "implementation_unavailable" => json!([{"command":"project test","exit_code":-1,
            "diagnostic":"tool launcher refused the command: EACCES"}]),
          "implementation_failed" => json!([{"command":"project test","exit_code":1,
            "diagnostic":"public regression failed"}]),
          "legacy_implementation_failed" => json!([{"command":"project test","exit_code":1}]),
          _ => json!([{"command":"project test","exit_code":0}]),
        };
        Some(result)
      }
      "factory.base.protected_test_handoff" => Some(json!({
        "accepted_contract":c.input_digest,"classes":["project.custom","repository.checks"]
      })),
      "factory.base.code_review" => {
        let mut candidates = self.candidates.lock().unwrap();
        let revision = &input["candidate_revision"];
        let index = candidates
          .iter()
          .position(|candidate| candidate == revision)
          .unwrap_or_else(|| {
            candidates.push(revision.clone());
            candidates.len() - 1
          });
        let state = self.review[index.min(self.review.len() - 1)];
        let correctness = if matches!(
          state,
          "environment_unavailable"
            | "subprocess_denied"
            | "missing_public_dependency"
            | "public_checks_failed"
            | "ambiguous_public_failure"
            | "false_public_success"
            | "false_public_environment"
        ) {
          "satisfied"
        } else {
          state
        };
        let public_tests = if matches!(
          state,
          "environment_unavailable" | "subprocess_denied" | "missing_public_dependency" | "ambiguous_public_failure"
        ) {
          "indeterminate"
        } else if state == "public_checks_failed" {
          "violated"
        } else {
          "satisfied"
        };
        let mut report = json!({"candidate_revision":revision,"candidate_digest":input["candidate_digest"],"input_digest":c.input_digest,
        "quality":{"correctness":correctness,"maintainability":"satisfied","public_tests":public_tests,"security":"satisfied"},
        "findings":match correctness {
          "violated" => vec!["Preserve the response status", "Handle the empty response body"],
          "indeterminate" => vec!["Could not verify response status for a missing fixture"],
          _ => vec![],
        }});
        if matches!(
          state,
          "subprocess_denied" | "missing_public_dependency" | "false_public_environment"
        ) {
          report["preparation_failure"] = json!(if state == "subprocess_denied" {
            "check_process_denied"
          } else {
            "check_dependency_unavailable"
          });
          report["findings"] = json!(["private-environment-canary"]);
          report["public_check_failures"] = json!([{
            "command":"python3 -m unittest", "exit_code":-1,
            "diagnostic":if state == "subprocess_denied" {"spawnSync python3 EPERM"} else {"python3 executable is unavailable"}
          }]);
        }
        if matches!(
          state,
          "public_checks_failed" | "ambiguous_public_failure" | "false_public_success"
        ) {
          report["public_check_failures"] = json!([{
            "command":"node_modules/.bin/tsc --noEmit", "exit_code":2,
            "diagnostic":if state == "public_checks_failed" && self.review[1] == "ambiguous_public_failure" {
              "first candidate: obsolete type failure"
            } else { "src/public.ts:12: TS7053: index expression has type string" }
          }]);
        }
        Some(report)
      }
      "factory.base.protected_validation_report" => {
        let candidates = self.candidates.lock().unwrap();
        let index = candidates
          .iter()
          .position(|candidate| candidate == &input["candidate_revision"])
          .expect("a candidate must be reviewed before validation");
        let status = if c.profile.node == key("previous_verifier") {
          "failed"
        } else {
          self.repository[index.min(self.repository.len() - 1)]
        };
        let repository = match status {
          reason @ ("octa_source_unavailable" | "repository_check_plan_mismatch" | "check_timed_out") => {
            json!({"class":"repository.checks","outcome":"indeterminate","preparation_failure":reason})
          }
          "source_rejected" => {
            json!({"class":"repository.checks","outcome":"indeterminate","preparation_failure":"source_preparation_rejected"})
          }
          "failed" => {
            json!({"class":"repository.checks","outcome":"failed","assertions":[{"acceptance_line":2,"comparison":"equal","expected":1,"actual":0}]})
          }
          outcome => json!({"class":"repository.checks","outcome":outcome}),
        };
        let classes = if let Some(checks) = input["repository_checks"].as_array() {
          let mut classes = vec![
            json!({"class":"project.custom","outcome":"passed"}),
            json!({"class":"repository.checks","outcome":"passed"}),
          ];
          for (index, check) in checks.iter().enumerate() {
            let mut required = json!({"class":check["class"],"outcome":"passed"});
            if index + 1 == checks.len() {
              required["outcome"] = repository["outcome"].clone();
              if required["outcome"] == "failed" {
                required["repository_failure"] = json!({"reason":"tests_failed", "argv":check["argv"]});
              }
              if let Some(cause) = repository.get("preparation_failure") {
                required["preparation_failure"] = cause.clone();
              }
            }
            if schema.version().as_str() == "v3" {
              let targets = check["argv"].as_array().unwrap();
              required["repository_targets"] = json!(
                targets[3..]
                  .iter()
                  .enumerate()
                  .map(|(index, target)| {
                    if required["preparation_failure"] == "check_timed_out" && index == 0 {
                      return json!({"target":target,"outcome":"failed","failure":"tests_failed"});
                    }
                    let mut row = json!({"target":target,"outcome":required["outcome"]});
                    if let Some(cause) = required.get("preparation_failure") {
                      row["preparation_failure"] = cause.clone();
                    } else if required["outcome"] == "failed" {
                      row["failure"] = json!("tests_failed");
                    }
                    row
                  })
                  .collect::<Vec<_>>()
              );
            }
            classes.push(required);
          }
          if status == "source_rejected" {
            for class in &mut classes {
              *class = json!({"class":class["class"],"outcome":"indeterminate",
                "preparation_failure":"source_preparation_rejected"});
            }
          }
          json!(classes)
        } else {
          json!([{"class":"project.custom","outcome":"passed"}, repository])
        };
        Some(
          json!({"changeset_id":ChangeSetId::generate(),"candidate":c.context.subject().candidate().unwrap(),
          "tests":input["protected_inventory"],"input_digest":c.input_digest,"classes":classes}),
        )
      }
      "factory.base.validation_classification" => Some(json!({
        "candidate_revision":input["request"]["candidate_revision"], "candidate_digest":input["request"]["candidate_digest"],
        "validation_digest":input["request"]["validation_digest"], "input_digest":c.input_digest,
        "classification":"implementation_defect", "remediation":"Preserve the public contract"
      })),
      "factory.ticket-delivery.pull-request-metadata" => Some(json!({
        "title":"Fix the public API", "summary":"Reviewed and verified the candidate."
      })),
      _ => None,
    };
    let mut outputs = QualifiedOutputs {
      feedback: None,
      validation: None,
    }
    .outputs_with_report(
      request,
      builds,
      schema,
      requirements,
      report,
      self
        .validation_ttl_millis
        .map(|ttl| at(builds.created_at.unix_millis() + ttl))
        .or_else(|| Some(builds.artifact_retained_until())),
    )?;
    outputs.fresh_until = outputs.fresh_until.max(at(builds.created_at.unix_millis() + 1000));
    // The stand retains these public capture outputs; report freshness is separate.
    for document in &mut outputs.documents {
      let mut identity = document.record.identity().clone();
      identity.retention = octacity_server_artifacts::ArtifactRetentionPolicy::Keep;
      let record = octacity_server_artifacts::ArtifactRecord::pending(identity.clone(), builds.created_at).unwrap();
      let published = document.record.published_at().unwrap();
      let record = record
        .transition(
          &identity,
          record.version(),
          octacity_server_artifacts::ArtifactEvent::BeginVerification,
          published,
        )
        .unwrap();
      document.record = record
        .transition(
          &identity,
          record.version(),
          octacity_server_artifacts::ArtifactEvent::Publish,
          published,
        )
        .unwrap();
    }
    if schema.identity().as_str() == "factory.base.code_review"
      && let Some(ttl) = self.review_ttl_millis
    {
      outputs.fresh_until = at(builds.created_at.unix_millis() + ttl);
    }
    Some(outputs)
  }
}

async fn ticket_delivery_development_snapshot(
  template: FlowDefinitionTemplate,
  outputs: impl FactoryTestOutputBuilder + 'static,
  publisher: Option<Arc<Publisher>>,
) -> (
  FactoryRunSnapshot,
  FactoryKey,
  Arc<testing::InMemoryFactoryConfigurationStore>,
) {
  ticket_delivery_development_with_response(template, outputs, publisher, None).await
}
async fn ticket_delivery_development_with_response(
  template: FlowDefinitionTemplate,
  outputs: impl FactoryTestOutputBuilder + 'static,
  publisher: Option<Arc<Publisher>>,
  human_response: Option<&str>,
) -> (
  FactoryRunSnapshot,
  FactoryKey,
  Arc<testing::InMemoryFactoryConfigurationStore>,
) {
  ticket_delivery_development_after_wait(template, outputs, publisher, human_response, 0).await
}
async fn ticket_delivery_development_after_wait(
  template: FlowDefinitionTemplate,
  outputs: impl FactoryTestOutputBuilder + 'static,
  publisher: Option<Arc<Publisher>>,
  human_response: Option<&str>,
  wait_millis: i64,
) -> (
  FactoryRunSnapshot,
  FactoryKey,
  Arc<testing::InMemoryFactoryConfigurationStore>,
) {
  run_development(
    template,
    outputs,
    publisher,
    human_response,
    wait_millis,
    DevelopmentInput::IssueSize("small"),
    false,
  )
  .await
}

enum DevelopmentInput<'a> {
  IssueSize(&'a str),
  ProjectCheckIssue,
  PullRequest(Value),
  AdmittedPullRequest {
    payload: Value,
    work: Box<WorkEnvelope>,
    store: Arc<testing::InMemoryFactoryConfigurationStore>,
    project_environments: bool,
  },
}

pub(crate) fn configure_delivery_development(
  mut template: FlowDefinitionTemplate,
  size: &str,
  work: WorkEnvelope,
  rework: bool,
) -> (PublishedFactoryAdmission, Arc<Execution>) {
  let mut summary = json!({"work_kind":"defect","size":size,"risk":"low",
    "recommended_route":"requirements","component":"api","severity":"low","dependencies":[]});
  let input = if ordinary_delivery_entry(&template) == key("reproduction-needed") {
    summary["work_kind"] = json!("feature_request");
    summary["priority"] = json!("low");
    summary["reproducibility"] = json!("unknown");
    // The test Work fixture supplies the reviewed Issue snapshot directly.
    template
      .nodes
      .iter_mut()
      .find(|node| node.key == key("requirements_needed"))
      .unwrap()
      .input_binding = FlowInputBinding::new(
      BTreeMap::new(),
      FlowDataMapping::new(FlowValueMapping::Constant { value: summary }).unwrap(),
    )
    .unwrap();
    json!({"work_kind":"feature_request","reproducibility":"unknown"})
  } else if template.schemas[&key("summary")].identity == key("factory.ticket-delivery.issue-summary") {
    summary["priority"] = json!("low");
    summary["reproducibility"] = json!("unknown");
    summary
  } else {
    summary["admission_risk"] = json!("low");
    summary["research_required"] = json!(false);
    summary["research_accepted"] = json!(false);
    json!({"summary":summary,"priority_assessment":50})
  };
  let project_verifier_build = template
    .schemas
    .get(&key("protected_validation_input"))
    .filter(|schema| schema.version == key("v4"))
    .map(|_| crate::factory_node_test_support::fixtures::binding(work.subject().project_id()).build_configuration);
  let configure = |node: &mut FlowTemplateNode, profile: &mut FlowBuildBinding| {
    if let Some(build) = &project_verifier_build
      && matches!(node.key.as_str(), "tests_on_base" | "protected_validation")
    {
      profile.build_configuration = build.clone();
    }
    if node.key == key("replacement") {
      let schemas = crate::factory_node_test_support::fixtures::supplied_base_flow_template()
        .data_schemas()
        .unwrap();
      for name in ["change-set.bundle", "change-set-manifest.json", "candidate_facts"] {
        let (kind, schema) = if name == "candidate_facts" {
          (
            EvidenceOutputKind::Report,
            schemas[&key("candidate_capture_facts")].reference().clone(),
          )
        } else {
          (EvidenceOutputKind::Artifact, reference("capture.artifacts"))
        };
        profile.evidence.push(EvidenceRequirement::new(
          key(name),
          kind,
          schema,
          reference("git.capture"),
          profile.plugin.clone(),
        ));
      }
    }
    if matches!(node.key.as_str(), "implementation" | "replacement") {
      profile.result_output = key("codex-run-result");
      profile
        .evidence
        .retain(|evidence| evidence.kind() != &key("execution_facts"));
    }
    if matches!(
      node.outcomes[0].schema.as_str(),
      "code_review" | "validation_classification"
    ) {
      profile.result_output = key("codex-run-result");
      profile.evidence.clear();
    }
    if matches!(node.key.as_str(), "prepare_pull_request" | "implementation") {
      pin_delivery_profile(node, profile);
    }
  };
  let template = without_protected_test_pool(template);
  if rework {
    crate::factory_flow_tests::configured_fixture_with_profiles(template, work, configure)
  } else {
    let (admission, execution, _) = requirements_fixture_with_work(template, input, work, configure);
    (admission, execution)
  }
}

pub(crate) fn delivery_publication_registry<P: FactoryCandidatePublisher + 'static>(
  admission: &PublishedFactoryAdmission,
  execution: &Arc<Execution>,
  publisher: Arc<P>,
  store: Arc<dyn FactoryRunStore>,
  verified_capture: bool,
) -> Arc<FactoryNodeExecutorRegistry> {
  delivery_publication_registry_with(admission, execution, publisher, store, verified_capture, |plugin| {
    plugin
  })
}

pub(crate) fn delivery_publication_registry_with<P: FactoryCandidatePublisher + 'static>(
  admission: &PublishedFactoryAdmission,
  execution: &Arc<Execution>,
  publisher: Arc<P>,
  store: Arc<dyn FactoryRunStore>,
  verified_capture: bool,
  wrap_publication: impl FnOnce(Arc<dyn FactoryFlowActionPlugin>) -> Arc<dyn FactoryFlowActionPlugin>,
) -> Arc<FactoryNodeExecutorRegistry> {
  let definition = admission
    .flow
    .closure()
    .definition(admission.flow.root_run().definition())
    .unwrap();
  let node = definition.node(&key("publish_pull_request")).unwrap();
  let identity = node.action().unwrap().plugin().clone();
  let publication = FactoryFlowActionAdapter::new(wrap_publication(Arc::new(
    FactoryCandidatePublicationAction::new(
      identity.clone(),
      publisher,
      node.outcome(&key("published")).unwrap().clone(),
    )
    .with_run_store(store),
  )));
  let adapter = Arc::new(FactoryNodeBuildAdapter::new(execution.clone(), execution.clone()));
  let reasoning: Arc<dyn crate::FactoryNodeExecutor> = if verified_capture {
    Arc::new(CaptureObservationFixture(adapter.clone()))
  } else {
    adapter.clone()
  };
  let tool = NodeExecutionIdentity::External(fixtures_build_tool(admission));
  Arc::new(
    FactoryNodeExecutorRegistry::new(vec![
      (FlowNodeKind::Reasoning, tool.clone(), reasoning),
      (FlowNodeKind::BuildCommand, tool, adapter),
      (
        FlowNodeKind::TrustedAction,
        NodeExecutionIdentity::External(identity),
        Arc::new(publication),
      ),
    ])
    .unwrap(),
  )
}

async fn run_development(
  template: FlowDefinitionTemplate,
  outputs: impl FactoryTestOutputBuilder + 'static,
  publisher: Option<Arc<Publisher>>,
  mut human_response: Option<&str>,
  wait_millis: i64,
  input: DevelopmentInput<'_>,
  verified_capture: bool,
) -> (
  FactoryRunSnapshot,
  FactoryKey,
  Arc<testing::InMemoryFactoryConfigurationStore>,
) {
  let (size, rework, rework_work, existing_store, project_environments) = match input {
    DevelopmentInput::IssueSize(size) => (size, None, None, None, false),
    DevelopmentInput::ProjectCheckIssue => ("small", None, None, None, true),
    DevelopmentInput::PullRequest(payload) => ("small", Some(payload), None, None, false),
    DevelopmentInput::AdmittedPullRequest {
      payload,
      work,
      store,
      project_environments,
    } => ("small", Some(payload), Some(*work), Some(store), project_environments),
  };
  let work = rework_work.unwrap_or_else(|| testing::factory_node_journal_contract_fixture().admission.work);
  let (mut admission, execution) = configure_delivery_development(template, size, work, rework.is_some());
  if project_environments {
    let mut bindings = admission.flow.execution_bindings().to_vec();
    for mut pin in admission
      .flow
      .execution_slots()
      .into_iter()
      .filter(|pin| matches!(pin.node.as_str(), "tests_on_base" | "protected_validation"))
    {
      pin.environment = Some(project_verifier_environment_fixture("test", None).pin);
      bindings.push(pin);
    }
    admission.flow = admission.flow.with_execution_bindings(bindings).unwrap();
  }
  let mut execution = Arc::try_unwrap(execution).ok().unwrap();
  execution.output_builder = Some(Arc::new(outputs));
  let exact = admission.work.subject().repository().unwrap();
  let qualifies_publication = publisher.is_some();
  execution
    .reports
    .insert(key("tests_on_base"), baseline_report(exact, "completed", "matched"));
  let execution = Arc::new(execution);
  let mut restart_after_write = publisher
    .as_ref()
    .filter(|publisher| publisher.behavior == PublicationCase::LostResponse)
    .cloned();
  let expects_delayed_observation = restart_after_write
    .as_ref()
    .is_some_and(|publisher| publisher.lose_first_recovery_probe.load(Ordering::SeqCst));
  let existing = existing_store.is_some();
  let store = existing_store.unwrap_or_else(|| Arc::new(testing::InMemoryFactoryConfigurationStore::new()));
  let registry = if let Some(publisher) = publisher {
    delivery_publication_registry(&admission, &execution, publisher, store.clone(), verified_capture)
  } else {
    delivery_execution_registry(&admission, &execution, verified_capture)
  };
  let project = admission.work.subject().project_id();
  store.seed_project(project).unwrap();
  if qualifies_publication && !existing {
    publish_manual_delivery_configuration(&admission, &store).await;
  } else {
    store
      .enable_project(
        project,
        testing::factory_profile_selection_capabilities(&admission.flow),
      )
      .unwrap();
  }
  let audit = testing::management_mutation_with_request((), "ticket-delivery-development")
    .audit()
    .clone();
  let origin_to_hide = rework.as_ref().and_then(|payload| {
    expects_delayed_observation.then(|| serde_json::from_value::<FactoryRunId>(payload["origin_run"].clone()).unwrap())
  });
  let incoming = rework.map(|mut payload| {
    payload["head"] = json!(exact.base_revision());
    let schema = octacity_server_store::PrReworkIntent::execution_input(&admission.flow).unwrap();
    FlowIncomingData::new(
      &admission.work,
      &admission.flow,
      FlowPayload::new(schema, payload).unwrap(),
    )
    .unwrap()
  });
  store
    .seed_factory_admission_with_incoming(
      admission.clone(),
      octacity_server_store::FactoryWorkSourceScope {
        source: key("manual"),
        security_scope: octacity_server_store::ManagementSecurityScope::trusted_network(),
      },
      FactoryDigest::from_bytes([1; 32]),
      &audit,
      incoming,
    )
    .unwrap();
  let run = admission.run.id();
  let mut claim = claim_run(store.as_ref(), run, 10).await;
  let make_owner = || {
    FactoryFlowRunner::new(
      store.clone(),
      registry.clone(),
      Arc::new(Inputs),
      crate::factory_node_test_support::clock(),
    )
    .with_profile_catalog(store.clone())
  };
  let mut owner = make_owner();
  let mut time_offset = 0;
  for step in 31..150 {
    let tick = step + time_offset;
    execution.clock.store(tick, Ordering::SeqCst);
    if restart_after_write
      .as_ref()
      .is_some_and(|publisher| publisher.lost.load(Ordering::SeqCst))
    {
      if let Some(origin) = origin_to_hide {
        store.forget_factory_run_fixture(origin).unwrap();
      }
      claim = claim_run(store.as_ref(), run, tick).await;
      owner = make_owner();
      restart_after_write = None;
    }
    let step = crate::factory_node_test_support::reconcile_admission_then_observe(
      &owner,
      store.as_ref(),
      run,
      claim.id,
      at(tick),
    )
    .await;
    if expects_delayed_observation
      && matches!(&step, Ok(FactoryFlowStep::Waiting))
      && restart_after_write
        .as_ref()
        .is_some_and(|publisher| publisher.lost.load(Ordering::SeqCst))
    {
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      let publication = snapshot
        .flow
        .attempts
        .iter()
        .find(|row| row.node_key() == &key("publish_pull_request"))
        .unwrap();
      assert_eq!(
        snapshot.recovering_action(publication.id()),
        Some(&FlowResultRejection::PublicationUnconfirmed)
      );
      assert!(snapshot.current_claim.is_none());
      assert!(
        snapshot
          .flow
          .data
          .records
          .iter()
          .all(|record| record.input().node() != &key("publish_pull_request"))
      );
      continue;
    }
    if let Err(error) = &step {
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      panic!(
        "delivery progress at {tick}: {error:?}; attempts: {:?}; inputs: {:?}",
        snapshot
          .flow
          .attempts
          .iter()
          .map(NodeAttempt::node_key)
          .collect::<Vec<_>>(),
        snapshot
          .flow
          .data
          .inputs
          .iter()
          .map(FlowNodeInput::node)
          .collect::<Vec<_>>()
      );
    }
    match step.unwrap() {
      FactoryFlowStep::Advanced => {}
      FactoryFlowStep::Resolved(outcome) => return (store.factory_run_snapshot(run).await.unwrap(), outcome, store),
      FactoryFlowStep::Waiting => {
        let snapshot = store.factory_run_snapshot(run).await.unwrap();
        let diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
        assert!(
          diagnostics.flow_failure.is_none(),
          "unexpected blocked development: {diagnostics:?}"
        );
        if snapshot.run.state() != FactoryRunState::Waiting {
          assert!(
            diagnostics.budget.usage.attempts < diagnostics.budget.limit.max_attempts(),
            "development exhausted its attempt budget: {diagnostics:?}"
          );
        }
        if let Some(choice) = human_response.take() {
          time_offset += wait_millis;
          let respond_at = tick + wait_millis;
          let attempt = snapshot
            .flow
            .attempts
            .iter()
            .find(|a| a.node_key() == &key("code_review_needs_human_input"))
            .expect("uncertainty must request review of the exact candidate");
          FactoryControlHandlers::new(store.clone())
            .execute_management_command(
              &delivery_context(),
              &ManagementAuthorizationGrant::new(ManagementVisibility::all()),
              crate::SubmitFactoryNodeResponseCommand {
                run_id: run,
                node_attempt_id: attempt.id(),
                outcome: key(choice),
                value: json!({"reason":"Handle the empty response safely"}),
                expected_version: snapshot.run.version(),
                idempotency_key: IdempotencyKey::new("human-code-review").unwrap(),
                requested_at: at(respond_at),
              },
            )
            .await
            .unwrap();
          claim = claim_run(store.as_ref(), run, respond_at).await;
          continue;
        }
        if snapshot.run.state() == FactoryRunState::Waiting {
          let gate = snapshot
            .flow
            .attempts
            .iter()
            .rev()
            .find(|attempt| attempt.node_kind() == FlowNodeKind::HumanGate)
            .unwrap();
          let gate = gate.node_key().clone();
          return (snapshot, gate, store);
        }
      }
      other => panic!("unexpected delivery development progress {other:?}"),
    }
  }
  panic!(
    "ticket delivery development did not resolve: {:?}",
    FactoryRunSummaryDiagnostics::from_snapshot(&store.factory_run_snapshot(run).await.unwrap()).unwrap()
  );
}

fn pin_delivery_profile(node: &mut FlowTemplateNode, build: &FlowBuildBinding) {
  let project = build.build_configuration.project_id();
  let role = FactoryRole::publish(
    FactoryRoleId::generate(),
    project,
    FactoryRoleDefinition {
      name: FactoryText::new("DevOps").unwrap(),
      instructions: "Prepare public review notes.".into(),
      template: None,
      skills: Default::default(),
      icon: None,
      avatar: None,
      description: String::new(),
      concurrency_limit: None,
    },
  )
  .unwrap();
  let profile = FactoryRoleProfile::publish(
    FactoryRoleProfileId::generate(),
    project,
    &role,
    FactoryRoleProfileDefinition {
      execution_binding: Default::default(),
      template: None,
      name: FactoryText::new("PR preparation").unwrap(),
      instructions: "Use only the accepted evidence.".into(),
      toolchain: FactoryTaskToolchain {
        executable: build.tool.clone(),
        plugin: build.plugin.clone(),
        model: build.model_or_tool.clone(),
      },
      model_identifier: None,
      execution: Default::default(),
      model_parameters: Default::default(),
      thinking_parameter: None,
      skills: Default::default(),
      context_requirements: Default::default(),
      build_configuration: build.build_configuration.clone(),
      credential_purpose: FactoryCredentialPurpose::Model,
      permissions: node.permissions.clone(),
      budget: node.budget,
    },
  )
  .unwrap();
  let candidate = key("devops");
  node.build_profile = None;
  node.profile_selection = Some(FlowProfileSelectionBinding {
    role: role.reference().clone(),
    candidates: BTreeMap::from([(
      candidate.clone(),
      FlowProfileCandidate {
        profile,
        build: build.clone(),
      },
    )]),
    policy: FlowProfileSelectionPolicy::Manual {
      candidate: Some(candidate),
    },
    failure: FlowProfileSelectionFailure::ManualSelection,
    selection_budget: BudgetUsage::default(),
  });
}

#[test]
fn ticket_delivery_publication_uses_only_the_selected_review_branch() {
  struct Reviews {
    previous: TicketDeliveryChecks,
    current: TicketDeliveryChecks,
  }
  impl FactoryTestOutputBuilder for Reviews {
    fn outputs(
      &self,
      request: &CreateFactoryBuild,
      builds: &Builds,
      schema: &ImmutableReference,
      requirements: &[EvidenceRequirement],
    ) -> Option<FactoryNodeBuildOutputs> {
      let checks = if request.causality.profile.node == key("previous_review") {
        &self.previous
      } else {
        &self.current
      };
      checks.outputs(request, builds, schema, requirements)
    }
  }
  crate::factory_flow_tests::run_ready(async {
    for (select_previous, previous_failed, legacy_expiry) in [
      (false, false, false),
      (true, false, false),
      (false, true, false),
      (true, true, false),
      (false, true, true),
      (true, true, true),
    ] {
      let (mut template, _, _) = pull_request_template();
      let mut old = template
        .nodes
        .iter()
        .find(|node| node.key == key("review"))
        .unwrap()
        .clone();
      old.key = key("previous_review");
      for edge in &mut template.transitions {
        if matches!(edge.target(), FlowTransitionTarget::Node(node) if node == &key("review")) {
          let mut wire = serde_json::to_value(&*edge).unwrap();
          wire["target"]["key"] = json!("previous_review");
          *edge = serde_json::from_value(wire).unwrap();
        }
      }
      template.transitions.push(
        serde_json::from_value(json!({
          "predecessor":"previous_review", "outcome":"observed", "target":{"kind":"node","key":"review"},
          "max_repeats":0, "exhausted_terminal":null
        }))
        .unwrap(),
      );
      template.nodes.push(old);
      let review = template
        .nodes
        .iter_mut()
        .find(|node| node.key == key("review"))
        .unwrap();
      let mut binding = serde_json::to_value(&review.input_binding).unwrap();
      binding["sources"]["summary"] = json!({"source":"record", "node":"previous_review", "outcome":"observed", "view":"input_payload", "path":"/summary"});
      review.input_binding = serde_json::from_value(binding).unwrap();
      let gate = template
        .nodes
        .iter_mut()
        .find(|node| node.key == key("review_environment_gate"))
        .unwrap();
      let mut binding = serde_json::to_value(&gate.input_binding).unwrap();
      binding["sources"]["old"] =
        json!({"source":"record", "node":"previous_review", "outcome":"observed", "view":"metadata", "path":""});
      binding["mapping"]["value"]["fields"]["fresh_until"] = json!({
        "mapping":"if_present", "path":"/metadata/input_digest",
        "then":{"mapping":"pointer", "path":"/metadata/build/primary_fresh_until"},
        "otherwise":{"mapping":"pointer", "path":"/old/build/primary_fresh_until"}
      });
      gate.input_binding = serde_json::from_value(binding).unwrap();
      let publication = template
        .nodes
        .iter_mut()
        .find(|node| node.key == key("publish_pull_request"))
        .unwrap();
      let mut binding = serde_json::to_value(&publication.input_binding).unwrap();
      let mut current = "/review_record";
      if legacy_expiry {
        let schema = template.schemas.get_mut(&publication.input_schema).unwrap();
        let FlowValueSchema::Object { fields } = &mut schema.shape else {
          panic!("expected publication input object");
        };
        fields.insert(key("review_valid_until"), fields[&key("valid_until")].clone());
        binding["sources"]["current_review"] = json!({
          "source":"record","node":"review","outcome":"observed","view":"metadata","path":"/build/primary_fresh_until"
        });
        current = "/current_review";
        let action = publication.action.take().unwrap();
        let mut parameters = action.parameters().clone();
        parameters.as_object_mut().unwrap().remove("review_record");
        parameters["review_valid_until"] = json!({"value":{"mapping":"pointer","path":"/review_valid_until"}});
        publication.action =
          Some(FlowActionBinding::new(action.plugin().clone(), action.action().clone(), parameters).unwrap());
      }
      binding["sources"]["old"] = json!({"source":"record", "node":"previous_review", "outcome":"observed", "view":"metadata",
        "path": if legacy_expiry {"/build/primary_fresh_until"} else {"/record_digest"}});
      let selection = json!({
        "mapping":"if_present", "path":if select_previous {"/absent"} else {current},
        "then":{"mapping":"pointer", "path":current},
        "otherwise":{"mapping":"pointer", "path":"/old"}
      });
      binding["mapping"]["value"]["fields"][if legacy_expiry {
        "review_valid_until"
      } else {
        "review_record"
      }] = selection;
      publication.input_binding = serde_json::from_value(binding).unwrap();
      let publisher = Arc::new(Publisher {
        behavior: PublicationCase::Normal,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(false),
        writes: Mutex::default(),
        requests: Mutex::default(),
      });
      let checks = |state, ttl| TicketDeliveryChecks {
        review: [state; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: Some(ttl),
        validation_ttl_millis: None,
      };
      let checks = Reviews {
        previous: if previous_failed {
          checks("violated", 100)
        } else {
          checks("satisfied", 2)
        },
        current: checks("satisfied", 100),
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
      assert_eq!(
        terminal,
        key(if select_previous {
          "publication_blocked"
        } else {
          "delivered_for_review"
        }),
        "previous selected {select_previous}, failed {previous_failed}, review_valid_until {legacy_expiry}"
      );
      let old = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.input().node() == &key("previous_review"))
        .unwrap();
      let publication = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.input().node() == &key("publish_pull_request"))
        .unwrap();
      if previous_failed {
        assert_eq!(old.payload().value()["quality"]["correctness"], "violated");
        assert!(old.primary_build_output().unwrap().fresh_until > publication.observed_at());
      } else {
        assert!(old.primary_build_output().unwrap().fresh_until < publication.observed_at());
      }
      assert_eq!(publisher.writes.lock().unwrap().len(), usize::from(!select_previous));
      if select_previous {
        assert_eq!(
          publication.payload().value()["reason"],
          if previous_failed {
            "candidate_proof_mismatch"
          } else {
            "validation_expired"
          }
        );
      } else {
        let review = snapshot
          .flow
          .data
          .records
          .iter()
          .find(|row| row.input().node() == &key("review"))
          .unwrap();
        assert_eq!(
          publisher.requests.lock().unwrap()[0].publish_until,
          Some(review.primary_build_output().unwrap().fresh_until)
        );
      }
    }
  });
}

#[test]
fn ticket_delivery_publication_keeps_the_configured_review_provenance_and_deadline() {
  crate::factory_flow_tests::run_ready(async {
    for renamed in [false, true] {
      let (mut template, _, _) = pull_request_template();
      if renamed {
        let mut schema = template.schemas[&key("delivery_code_review_gate_input")].clone();
        schema.identity = key("custom.code-review-gate-input");
        let FlowValueSchema::Object { fields } = &mut schema.shape else {
          panic!("review input is an object")
        };
        let review = fields.remove(&key("review")).unwrap();
        fields.insert(key("assessment"), review);
        template.schemas.insert(key("custom_review_gate_input"), schema);
        let gate = template
          .nodes
          .iter_mut()
          .find(|node| node.key == key("code_review_gate"))
          .unwrap();
        gate.input_schema = key("custom_review_gate_input");
        gate.input_binding = serde_json::from_value(json!({
          "sources": {"observation": {"source":"predecessor", "view":"payload", "path":""}},
          "mapping": {"value": {"mapping":"object", "fields": {
            "request": {"mapping":"pointer", "path":"/observation/request"},
            "assessment": {"mapping":"pointer", "path":"/observation/review"},
            "report": {"mapping":"pointer", "path":"/observation/report"},
            "expected_input": {"mapping":"pointer", "path":"/observation/expected_input"},
            "fresh_until": {"mapping":"pointer", "path":"/observation/fresh_until"}
          }}}
        }))
        .unwrap();
        gate.gate = Some(
          serde_json::from_str(
            &serde_json::to_string(gate.gate.as_ref().unwrap())
              .unwrap()
              .replace("\"/review/", "\"/assessment/"),
          )
          .unwrap(),
        );
        let human = template
          .nodes
          .iter_mut()
          .find(|node| node.key == key("code_review_needs_human_input"))
          .unwrap();
        human.input_binding = serde_json::from_value(json!({
          "sources": {"evidence": {"source":"predecessor", "view":"input_payload", "path":"/assessment"}},
          "mapping": {"value": {"mapping":"pointer", "path":"/evidence"}}
        }))
        .unwrap();
      }
      let publisher = Arc::new(Publisher {
        behavior: PublicationCase::Normal,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(false),
        writes: Mutex::default(),
        requests: Mutex::default(),
      });
      let checks = TicketDeliveryChecks {
        review: ["satisfied"; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: Some(100),
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
      assert_eq!(terminal, key("delivered_for_review"));
      assert_eq!(publisher.writes.lock().unwrap().len(), 1);
      let review = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.input().node() == &key("review"))
        .unwrap();
      assert_eq!(
        publisher.requests.lock().unwrap()[0].publish_until,
        Some(review.primary_build_output().unwrap().fresh_until),
        "a delayed connector must receive the review cutoff, not only the later validation cutoff"
      );

      let publication = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.input().node() == &key("publish_pull_request"))
        .unwrap();
      let attempt = snapshot
        .flow
        .attempts
        .iter()
        .find(|attempt| attempt.id() == publication.node_attempt_id())
        .unwrap();
      let node = snapshot
        .admitted_flow
        .closure()
        .definition(publication.input().definition())
        .unwrap()
        .node(attempt.node_key())
        .unwrap();
      let adapter = FactoryFlowActionAdapter::new(Arc::new(FactoryCandidatePublicationAction::new(
        node.action().unwrap().plugin().clone(),
        publisher.clone(),
        node.outcome(&key("published")).unwrap().clone(),
      )));
      let observer = |observed_at: octacity_server_domain::Timestamp| crate::FactoryNodeExecutionRequest {
        run_id: snapshot.run.id(),
        admitted: &snapshot.admitted_flow,
        work: &snapshot.work,
        input: publication.input(),
        attempt,
        build: None,
        ownership: octacity_server_factory::FactoryClaimOwnership::new(
          key("replacement"),
          FactoryClaim::new(
            FactoryClaimFence::new(FactoryDigest::from_bytes([49; 32])),
            observed_at,
            at(observed_at.unix_millis() + 1_000),
          )
          .unwrap(),
        ),
        observed_at,
      };
      let proof = crate::FactoryActionSnapshot::fixture(&snapshot);
      let step = adapter
        .observe_in_snapshot(observer(publication.observed_at()), None, proof)
        .await
        .expect("observation can use the review proof without reading the Run again");
      let crate::FactoryNodeExecutionStep::Completed { record, .. } = step else {
        panic!("observation must recover the original publication");
      };
      assert_eq!(record.payload(), publication.payload());
      let step = adapter
        .observe_in_snapshot(observer(attempt.deadline()), None, proof)
        .await
        .expect("settlement has the frozen review proof even when the publication store cannot read the Run");
      assert!(matches!(step, crate::FactoryNodeExecutionStep::ExecutionStopped { .. }));
      assert_eq!(publisher.requests.lock().unwrap().len(), 1);
    }
  });
}

#[test]
fn ticket_delivery_pending_human_review_is_visible_in_run_details() {
  crate::factory_flow_tests::run_ready(async {
    let checks = TicketDeliveryChecks {
      review: ["indeterminate", "satisfied"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, step, _) = ticket_delivery_development_snapshot(delivery_development_template(), checks, None).await;
    assert_eq!(step, key("code_review_needs_human_input"));
    let summary = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
    assert_eq!(
      summary.human_actions.len(),
      1,
      "Run details must describe the active human gate"
    );
    let action = &summary.human_actions[0];
    assert_eq!(action.node_key, key("code_review_needs_human_input"));
    assert_eq!(action.candidate, summary.candidate);
    assert_eq!(
      serde_json::to_value(action.context.as_ref().unwrap()).unwrap()["review_checks"]["correctness"],
      "indeterminate"
    );
    assert!(!action.context.as_ref().unwrap().sources.is_empty());
  });
}

#[test]
fn ticket_delivery_human_approval_reaches_protected_validation_and_pull_request() {
  crate::factory_flow_tests::run_ready(async {
    for wait_millis in [0, 7_200_000] {
      let (template, _, _) = pull_request_template();
      let publisher = Arc::new(Publisher {
        behavior: PublicationCase::Normal,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(false),
        writes: Mutex::default(),
        requests: Mutex::default(),
      });
      let checks = TicketDeliveryChecks {
        review: ["indeterminate", "satisfied"],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) = ticket_delivery_development_after_wait(
        template,
        checks,
        Some(publisher.clone()),
        Some("approved"),
        wait_millis,
      )
      .await;
      assert_eq!(terminal, key("delivered_for_review"));
      assert_eq!(publisher.writes.lock().unwrap().len(), 1);
      let decision = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|record| record.input().node() == &key("code_review_needs_human_input"))
        .unwrap();
      let review = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|record| record.input().node() == &key("review"))
        .unwrap();
      if wait_millis > 0 {
        assert!(
          decision.observed_at() > review.primary_build_output().unwrap().fresh_until,
          "a human approval must survive expiration of the automatic report"
        );
      }
      assert!(
        snapshot.flow.data.records.iter().any(
          |record| record.input().node() == &key("protected_validation_gate") && record.outcome() == &key("passed")
        )
      );
    }
  });
}

fn pull_request_template() -> (FlowDefinitionTemplate, FactoryKey, octacity_server_factory::NetworkHost) {
  let mut template = delivery_development_template_with(&["presets/ticket-delivery/pull-request-v1.json"]);
  template.transitions.retain(
    |edge| !matches!(edge.target(), FlowTransitionTarget::Terminal(terminal) if terminal == &key("verified_candidate")),
  );
  template.terminals.remove(&key("verified_candidate"));
  publication_permissions(template)
}

pub(crate) fn publication_permissions(
  mut template: FlowDefinitionTemplate,
) -> (FlowDefinitionTemplate, FactoryKey, octacity_server_factory::NetworkHost) {
  let publication = template
    .nodes
    .iter_mut()
    .find(|node| node.key == key("publish_pull_request"))
    .unwrap();
  let writer = key("delivery-writer");
  let host = octacity_server_factory::NetworkHost::new("forge.example").unwrap();
  publication.permissions = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    plugins: vec![publication.action.as_ref().unwrap().plugin().clone()],
    secret_profiles: vec![writer.clone()],
    network_hosts: vec![host.clone()],
    ..Default::default()
  })
  .unwrap();
  template.execution = FlowExecutionPolicy::new(
    template.execution.budget(),
    publication.permissions.clone(),
    template.execution.max_active_nodes(),
  )
  .unwrap();
  (template, writer, host)
}

pub(crate) fn delivery_admission_choices(
  admission: &PublishedFactoryAdmission,
  entries: FactoryConfigurationChoiceEntries,
) -> FactoryConfigurationChoices {
  delivery_admission_choices_with_report(admission, entries, true)
}

pub(crate) fn delivery_admission_choices_with_report(
  admission: &PublishedFactoryAdmission,
  mut entries: FactoryConfigurationChoiceEntries,
  current_baseline_report: bool,
) -> FactoryConfigurationChoices {
  let admitted = &admission.flow;
  let root = admitted.closure().definition(admitted.closure().root()).unwrap();
  let original = testing::factory_profile_selection_capabilities(admitted);
  entries.references.extend(original.entries().references);
  let mut register = |kind, reference: &ImmutableReference| {
    if !entries
      .references
      .iter()
      .any(|entry| entry.kind == kind && &entry.reference == reference)
    {
      entries.references.push(FactoryReferenceChoice {
        kind,
        alias: key(&format!("installed.{}", entries.references.len())),
        reference: reference.clone(),
      });
    }
  };
  let installed = FactoryChoiceKind::NodeCapability;
  for node in root.nodes() {
    for build in node.build_bindings() {
      for reference in [&build.tool, &build.plugin, &build.model_or_tool, build.result_tool()] {
        register(installed, reference);
      }
      for evidence in &build.evidence {
        register(installed, evidence.tool());
        register(installed, evidence.plugin());
      }
      if !entries
        .build_configurations
        .iter()
        .any(|(_, reference)| reference == &build.build_configuration)
      {
        entries.build_configurations.push((
          key(&format!("installed.build.{}", entries.build_configurations.len())),
          build.build_configuration.clone(),
        ));
      }
    }
    if let Some(action) = node.action() {
      register(installed, action.plugin());
    }
  }
  for name in root.execution().permissions().secret_profiles() {
    entries.references.push(FactoryReferenceChoice {
      kind: FactoryChoiceKind::SecretProfile,
      alias: name.clone(),
      reference: reference(name.as_str()),
    });
  }
  if !entries
    .references
    .iter()
    .any(|entry| entry.kind == FactoryChoiceKind::AdmissionPolicy)
  {
    for (kind, name) in [
      (FactoryChoiceKind::AdmissionPolicy, "manual-launch"),
      (FactoryChoiceKind::PermissionCeiling, "delivery-access"),
    ] {
      entries.references.push(FactoryReferenceChoice {
        kind,
        alias: key(name),
        reference: reference(name),
      });
    }
  }
  let publisher = root.node(&key("publish_pull_request")).unwrap();
  let action = publisher.action().unwrap();
  let outcome = publisher.outcome(&key("published")).unwrap().clone();
  let mut choices = FactoryConfigurationChoices::try_new(entries)
    .unwrap()
    .with_candidate_publication(FactoryCandidatePublicationChoice {
      plugin: action.plugin().clone(),
      target: ImmutableReference::new(
        key("production.review"),
        key("v1"),
        FactoryDigest::from_bytes([0xaa; 32]),
      ),
      receipt_schema: Some(admitted.data_schema(outcome.schema()).unwrap().clone()),
      repository_id: admission.work.subject().repository().unwrap().repository_id(),
      outcome,
      review_url: true,
      review_branch_update: true,
      permissions: Default::default(),
    })
    .unwrap();
  for (alias, capability) in original.role_profile_capabilities() {
    choices = choices
      .with_role_profile_capability(alias.clone(), capability.clone())
      .unwrap();
  }
  let verifier = root.node(&key("protected_validation")).unwrap();
  if verifier.input_schema().is_some_and(|schema| {
    schema.identity().as_str() == "factory.base.protected_validation_input" && schema.version().as_str() == "v4"
  }) {
    let FlowValueMapping::Object { fields } = verifier.input_binding().unwrap().mapping().value() else {
      panic!("Project verifier input has an installed plan");
    };
    let FlowValueMapping::Constant { value: checks } = &fields[&key("repository_checks")] else {
      panic!("the installed Project plan is a constant");
    };
    for (node, baseline) in [(root.node(&key("tests_on_base")).unwrap(), true), (verifier, false)] {
      let binding = node.build().unwrap();
      let output = node.outcome(&binding.result_outcome).unwrap().schema();
      choices = choices
        .with_build_pipeline_contract(FactoryBuildPipelineContract {
          execution_contract: None,
          build_configuration: binding.build_configuration.clone(),
          tool: binding.tool.clone(),
          plugin: binding.plugin.clone(),
          model_or_tool: binding.model_or_tool.clone(),
          pipeline_node: "test".parse().unwrap(),
          compilation: None,
          command: Some(FactoryBuildCommandContract {
            task_digest: binding.task_digest,
            tasks: vec!["test".into()],
            requires_project_environment: true,
            project_verification: Some(FactoryProjectVerification {
              baseline,
              execution: FactoryDigest::content_sha256(b"reviewed offline fixture"),
              checks: checks.clone(),
              supports_current_report: !baseline || current_baseline_report,
            }),
            outputs: std::iter::once(EvidenceRequirement::new(
              binding.result_output.clone(),
              binding.result_output_kind,
              output.clone(),
              binding.result_tool().clone(),
              binding.plugin.clone(),
            ))
            .chain(binding.evidence.iter().cloned())
            .collect(),
            observation_schema: None,
            permissions: root.execution().permissions().clone(),
            local_elapsed_limit_millis: None,
          }),
          protected_tests: None,
        })
        .unwrap();
    }
  }
  choices
}

async fn publish_manual_delivery_configuration(
  admission: &PublishedFactoryAdmission,
  store: &Arc<testing::InMemoryFactoryConfigurationStore>,
) {
  use crate::factory_node_test_support::publication::PublicationChoices;
  use crate::{
    AuthorizedCommandHandler, CreateFactoryConfigurationCommand, CreateFactoryFlowDefinitionCommand,
    FactoryConfigurationHandlers, FactoryFlowDefinitionDraft, FactoryFlowDefinitionHandlers,
    TrustedNetworkManagementPolicy,
  };
  let admitted = &admission.flow;
  let configuration = admission.work.configuration();
  let project = configuration.project_id();
  let root = admitted.closure().definition(admitted.closure().root()).unwrap();
  let choices = delivery_admission_choices(admission, FactoryConfigurationChoiceEntries::default());
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let repository_store = Arc::new(testing::InMemoryConfigurationStore::new());
  if let Some(repository) =
    crate::factory_flow_tests::check_repository_fixture(root, admission.work.subject().repository().unwrap())
  {
    repository_store.seed_project(project).unwrap();
    repository_store
      .create_repository(testing::management_mutation_with_request(
        CreateRepository {
          id: repository.id,
          project_id: project,
          name: repository.name,
          definition: repository.definition,
          idempotency_key: "delivery-check-repository".parse().unwrap(),
          published_at: at(1),
        },
        "delivery-check-repository",
      ))
      .await
      .unwrap();
  }
  let mut publication = PublicationChoices::for_publication(choices.clone());
  if let Some(baseline) = root.node(&key("tests_on_base"))
    && baseline
      .input_schema()
      .is_some_and(|schema| schema.identity().as_str() == "factory.ticket-delivery.project-baseline")
  {
    let build = &baseline.build().unwrap().build_configuration;
    let environment = project_verifier_environment_fixture("test", None);
    store
      .seed_factory_build_environment_contracts(build, environment.clone())
      .unwrap();
    publication = publication.with_build_environment(build.clone(), environment);
  }
  let authoring = AuthorizedCommandHandler::new(
    policy.clone(),
    Arc::new(
      FactoryFlowDefinitionHandlers::new(Arc::new(publication), policy.clone())
        .with_repositories(repository_store.clone()),
    ),
  );
  let mut wire = serde_json::to_value(root).unwrap();
  wire.as_object_mut().unwrap().remove("reference");
  let context = delivery_context();
  let published = authoring
    .handle_command(
      &context,
      CreateFactoryFlowDefinitionCommand {
        id: root.reference().id(),
        project_id: project,
        draft: FactoryFlowDefinitionDraft {
          execution_defaults: Default::default(),
          schema_slots: Default::default(),
          accepted_predecessor: None,
          issue_snapshot: None,
          root: serde_json::from_value(wire).unwrap(),
          limits: admitted.limits().clone(),
          data_schemas: admitted.data_schemas().to_vec(),
          pools: admitted.pool_settings().clone(),
        },
        idempotency_key: "manual-delivery-flow".parse().unwrap(),
        published_at: at(1),
      },
    )
    .await
    .unwrap();
  assert_eq!(&published.publication.flow.closure, admitted.closure());
  store.enable_project(project, choices).unwrap();
  let configurations = AuthorizedCommandHandler::new(
    policy.clone(),
    Arc::new(
      FactoryConfigurationHandlers::with_policy(store.clone(), policy.clone()).with_repositories(repository_store),
    ),
  );
  let saved = configurations
    .handle_command(
      &context,
      CreateFactoryConfigurationCommand {
        id: configuration.id(),
        project_id: project,
        definition_digest: configuration.definition_digest(),
        draft: FactoryConfigurationDraft {
          admission_policy: key("manual-launch").into(),
          permission_ceiling: key("delivery-access").into(),
          flow: Some(published.publication.flow),
          wip_limits: admitted.wip_limits(),
          hard_budget: admitted.limits().budget(),
          enabled: true,
        },
        idempotency_key: "manual-delivery-configuration".parse().unwrap(),
        published_at: at(1),
      },
    )
    .await
    .unwrap();
  let saved = saved.configuration.configuration;
  assert_eq!(saved.reference(), configuration);
  assert_eq!(&saved.flow().closure, admitted.closure());
  let readiness = crate::AuthorizedQueryHandler::new(
    policy.clone(),
    Arc::new(
      crate::FactoryReadinessHandlers::new(
        store.clone(),
        policy,
        crate::factory_node_test_support::clock(),
        std::time::Duration::from_secs(30),
      )
      .unwrap(),
    ),
  );
  let candidate_repository = admission.work.subject().repository().unwrap().repository_id();
  // With explicit code, publication uses the pinned source independently of the Issue's Work repository.
  let different_repository = if root.code_sources().is_some() {
    crate::FactoryReadinessState::Ready
  } else {
    crate::FactoryReadinessState::Blocked
  };
  for (id, expected) in [
    (candidate_repository, crate::FactoryReadinessState::Ready),
    (octacity_server_domain::RepositoryId::generate(), different_repository),
  ] {
    let report = readiness
      .handle_query(
        &context,
        crate::GetFactoryReadinessQuery {
          id: configuration.id(),
          version: configuration.version(),
          selection: crate::FactoryReadinessSelection {
            repository: WorkSourceRepositoryRef {
              project_id: project,
              id,
              version: octacity_server_domain::RepositoryVersion::INITIAL,
              definition_digest: FactoryDigest::from_bytes([9; 32]),
            },
            input: None,
          },
        },
      )
      .await
      .unwrap();
    assert!(
      report
        .checks
        .iter()
        .any(|check| check.aspect == "publication_target" && check.state == expected),
      "readiness must evaluate the installed target against the selected repository"
    );
  }
}

#[test]
fn ticket_delivery_retains_publication_conflict_without_success() {
  crate::factory_flow_tests::run_ready(async {
    let (template, _, _) = pull_request_template();
    let publisher = Arc::new(Publisher {
      behavior: PublicationCase::ChangedAncestry,
      lost: AtomicBool::new(false),
      lose_first_recovery_probe: AtomicBool::new(false),
      writes: Mutex::default(),
      requests: Mutex::default(),
    });
    let checks = TicketDeliveryChecks {
      review: ["satisfied"; 2],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) = ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
    assert_eq!(terminal, key("publication_blocked"));
    let publication = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|row| row.input().node() == &key("publish_pull_request"))
      .unwrap();
    assert_eq!(publication.outcome(), &key("conflict"));
    assert_eq!(publication.payload().value(), &json!({"reason":"publication_conflict"}));
    assert!(
      snapshot
        .outbox
        .iter()
        .all(|row| row.kind.as_str() != "work.status.projection")
    );
    assert!(publisher.writes.lock().unwrap().is_empty());
    assert!(publisher.requests.lock().unwrap().is_empty());
  });
}

#[test]
fn ticket_delivery_retains_final_rejections_without_a_forge_write() {
  crate::factory_flow_tests::run_ready(async {
    for (behavior, reason) in [
      (PublicationCase::ProviderRejected, "provider_rejected"),
      (PublicationCase::Normal, "validation_expired"),
    ] {
      let (template, _, _) = pull_request_template();
      let publisher = Arc::new(Publisher {
        behavior,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(false),
        writes: Mutex::default(),
        requests: Mutex::default(),
      });
      let checks = TicketDeliveryChecks {
        review: ["satisfied"; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: (behavior == PublicationCase::Normal).then_some(4),
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
      assert_eq!(terminal, key("publication_blocked"));
      assert!(snapshot.flow.data.records.iter().any(|record| {
        record.input().node() == &key("protected_validation_gate") && record.outcome() == &key("passed")
      }));
      let publication = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|row| row.input().node() == &key("publish_pull_request"))
        .unwrap();
      assert_eq!(publication.payload().value(), &json!({"reason":reason}));
      let diagnostics = FactoryRunSummaryDiagnostics::from_snapshot(&snapshot).unwrap();
      let completion = serde_json::to_value(diagnostics.completion.unwrap()).unwrap();
      assert_eq!(completion["publication_failure"], reason);
      assert!(
        publication
          .discovery()
          .and_then(FlowDiscoveryFacts::confirmed_candidate_review)
          .is_none()
      );
      assert!(publisher.requests.lock().unwrap().is_empty());
    }
  });
}

#[test]
fn ticket_delivery_blocks_new_pr_when_review_expires_after_its_gate() {
  crate::factory_flow_tests::run_ready(async {
    let (template, _, _) = pull_request_template();
    let publisher = Arc::new(Publisher {
      behavior: PublicationCase::Normal,
      lost: AtomicBool::new(false),
      lose_first_recovery_probe: AtomicBool::new(false),
      writes: Mutex::default(),
      requests: Mutex::default(),
    });
    let checks = TicketDeliveryChecks {
      review: ["satisfied"; 2],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: Some(8),
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, _) = ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
    assert!(snapshot.flow.data.records.iter().any(|record| {
      record.input().node() == &key("protected_validation_gate") && record.outcome() == &key("passed")
    }));
    assert_eq!(terminal, key("publication_blocked"));
    assert!(publisher.writes.lock().unwrap().is_empty());
  });
}

#[test]
fn ticket_delivery_recovers_the_original_pr_after_the_publish_response_is_lost() {
  crate::factory_flow_tests::run_ready(async {
    for delay_observation in [false, true] {
      let (template, _, _) = pull_request_template();
      let publisher = Arc::new(Publisher {
        behavior: PublicationCase::LostResponse,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(delay_observation),
        writes: Mutex::default(),
        requests: Mutex::default(),
      });
      let checks = TicketDeliveryChecks {
        review: ["satisfied"; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      };
      let (snapshot, terminal, _) =
        ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
      assert!(publisher.lost.load(Ordering::SeqCst));
      assert_eq!(terminal, key("delivered_for_review"));
      let attempts = snapshot
        .flow
        .attempts
        .iter()
        .filter(|attempt| attempt.node_key() == &key("publish_pull_request"))
        .collect::<Vec<_>>();
      assert_eq!(attempts.len(), 1);
      assert_ne!(
        snapshot.current_claim.as_ref().unwrap().claim.fence(),
        attempts[0].claim().fence()
      );
      let receipts = snapshot
        .flow
        .data
        .records
        .iter()
        .filter(|record| record.node_attempt_id() == attempts[0].id())
        .collect::<Vec<_>>();
      assert_eq!(receipts.len(), 1);
      let original = {
        let requests = publisher.requests.lock().unwrap();
        assert_eq!(requests.len(), 1);
        requests[0].clone()
      };
      assert_eq!(publisher.writes.lock().unwrap().len(), 1);
      let retained = receipts[0].payload().value();
      let verified_facts = serde_json::to_value(receipts[0].discovery()).unwrap();
      assert_eq!(
        verified_facts["review_url"], "https://forge.example/team/repository/pull/23",
        "Issue links need trusted facts independent of the outcome payload"
      );
      assert_eq!(retained["receipt"], json!(original.operation_id));
      assert_eq!(retained["external"]["review_identity"], "23");
      assert_eq!(retained["external"]["review_state"], "open");
      assert_eq!(
        retained["external"]["review_url"],
        "https://forge.example/team/repository/pull/23"
      );
      assert_eq!(
        retained["external"]["remote_head"],
        json!(original.candidate.candidate_revision())
      );
      // Re-read the same PR with the exact frozen review and verifier records.
      // This action has no Run store of its own to load those records again.
      let definition = snapshot
        .admitted_flow
        .closure()
        .definition(receipts[0].input().definition())
        .unwrap();
      let node = definition.node(receipts[0].input().node()).unwrap();
      let binding = node.action().unwrap();
      let recovery = octacity_server_store::FactoryActionRecovery {
        accepted_write: Some(octacity_server_store::FactoryPublicationWrite {
          review_identity: Some(FactorySafeText::new("23").unwrap()),
        }),
        ..FlowResultRejection::PublicationUnconfirmed.into()
      };
      let confirmed = FactoryCandidatePublicationAction::new(
        binding.plugin().clone(),
        publisher.clone(),
        node.outcome(&key("published")).unwrap().clone(),
      )
      .execute_in_snapshot(
        crate::FactoryFlowActionRequest {
          operation_id: original.operation_id,
          work_id: snapshot.work.id(),
          node_attempt_id: attempts[0].id(),
          external_identity: snapshot.work.external_identity(),
          subject: snapshot.work.subject(),
          binding,
          input: receipts[0].input(),
          schemas: snapshot.admitted_flow.data_schemas(),
          outcomes: node.outcomes(),
          permissions: original.permissions,
          budget: original.budget,
          deadline: original.deadline,
          started_at: original.started_at,
          authority_expires_at: original.authority_expires_at,
          claim_fence: snapshot.current_claim.as_ref().unwrap().claim.fence(),
          observed_at: original.started_at,
          recovery: Some(&recovery),
        },
        crate::FactoryActionSnapshot::fixture(&snapshot),
      )
      .await
      .unwrap();
      assert_eq!(confirmed.payload.value(), retained);
      assert_eq!(publisher.requests.lock().unwrap().len(), 1);
    }
  });
}

#[test]
fn ticket_delivery_blocks_a_replacement_candidate_without_its_own_checks() {
  crate::factory_flow_tests::run_ready(async {
    let (mut template, _, _) = pull_request_template();
    let mut replacement = template
      .nodes
      .iter()
      .find(|node| node.key == key("implementation"))
      .unwrap()
      .clone();
    replacement.key = key("replacement");
    replacement.build_profile = Some(key("replacement"));
    replacement.input_binding = serde_json::from_value(json!({
      "sources": {"original": {"source":"record", "node":"implementation", "outcome":"observed", "view":"input_payload", "path":""}},
      "mapping": {"value": {"mapping":"pointer", "path":"/original"}}
    })).unwrap();
    template.nodes.push(replacement);
    template.transitions.retain(
      |edge| !matches!(edge.target(), FlowTransitionTarget::Node(node) if node == &key("publish_pull_request")),
    );
    for (from, to) in [
      ("prepare_pull_request", "replacement"),
      ("replacement", "publish_pull_request"),
    ] {
      template.transitions.push(FlowTransition::new(
        key(from),
        key("observed"),
        FlowTransitionTarget::Node(key(to)),
      ));
    }
    let publisher_node = template
      .nodes
      .iter_mut()
      .find(|node| node.key == key("publish_pull_request"))
      .unwrap();
    let mut binding = serde_json::to_value(&publisher_node.input_binding).unwrap();
    binding["sources"]["metadata"] =
      json!({"source":"record", "node":"prepare_pull_request", "outcome":"observed", "view":"payload", "path":""});
    for alias in ["bundle", "manifest"] {
      binding["sources"][alias]["node"] = json!("replacement");
    }
    binding["sources"]["replacement"] = json!({"source":"record", "node":"replacement", "outcome":"observed", "view":"metadata", "path":"/build/outputs/candidate_facts/data/payload/value"});
    for field in ["candidate_revision", "candidate_digest"] {
      binding["mapping"]["value"]["fields"][field] =
        json!({"mapping":"pointer", "path":format!("/replacement/{field}")});
    }
    publisher_node.input_binding = serde_json::from_value(binding).unwrap();
    let publisher = Arc::new(Publisher {
      behavior: PublicationCase::Normal,
      lost: AtomicBool::new(false),
      lose_first_recovery_probe: AtomicBool::new(false),
      writes: Mutex::default(),
      requests: Mutex::default(),
    });
    let (snapshot, terminal, _) = ticket_delivery_development_snapshot(
      template,
      TicketDeliveryChecks {
        review: ["satisfied"; 2],
        repository: ["passed"; 2],
        candidates: Mutex::default(),
        review_ttl_millis: None,
        validation_ttl_millis: None,
      },
      Some(publisher.clone()),
    )
    .await;
    let records = &snapshot.flow.data.records;
    let reviewed = records
      .iter()
      .find(|record| record.input().node() == &key("review"))
      .unwrap();
    let attempted = records
      .iter()
      .find(|record| record.input().node() == &key("publish_pull_request"))
      .unwrap();
    assert_ne!(
      reviewed.payload().value()["candidate_revision"],
      attempted.input().payload().value()["candidate_revision"]
    );
    assert_eq!(terminal, key("publication_blocked"));
    assert!(publisher.writes.lock().unwrap().is_empty());
  });
}

#[test]
fn ticket_delivery_blocks_publication_with_a_negative_review_or_validation_report() {
  crate::factory_flow_tests::run_ready(async {
    for (review, validation) in [
      ("violated", "passed"),
      ("satisfied", "failed"),
      ("false_public_success", "passed"),
      ("false_public_environment", "passed"),
    ] {
      let (mut template, _, _) = pull_request_template();
      // Publication checks the original review even when an operator's graph bypasses the gate.
      let environment = template
        .nodes
        .iter_mut()
        .find(|n| n.key == key("review_environment_gate"))
        .unwrap();
      let mut gate = serde_json::to_value(environment.gate.as_ref().unwrap()).unwrap();
      let rules = gate["rules"].as_array_mut().unwrap();
      let ready = rules.iter().position(|r| r["outcome"] == "ready").unwrap();
      let ready = rules.remove(ready);
      rules.insert(0, ready);
      environment.gate = Some(serde_json::from_value(gate).unwrap());
      // A hand-authored gate can route a completed report regardless of its verdict.
      for (node, outcome) in [
        ("code_review_gate", "accepted"),
        ("protected_validation_gate", "passed"),
      ] {
        let gate = template
          .nodes
          .iter_mut()
          .find(|step| step.key == key(node))
          .unwrap()
          .gate
          .as_mut()
          .unwrap();
        let mut program = serde_json::to_value(&*gate).unwrap();
        let rule = program["rules"]
          .as_array_mut()
          .unwrap()
          .iter_mut()
          .find(|rule| rule["outcome"] == outcome)
          .unwrap();
        rule["when"] = json!({
          "operation": "compare",
          "left": {"source": "literal", "value": true},
          "comparison": "equal",
          "right": {"source": "literal", "value": true}
        });
        *gate = serde_json::from_value(program).unwrap();
      }
      let publisher = Arc::new(Publisher {
        behavior: PublicationCase::Normal,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(false),
        writes: Mutex::default(),
        requests: Mutex::default(),
      });
      let (_, terminal, _) = ticket_delivery_development_snapshot(
        template,
        TicketDeliveryChecks {
          review: [review; 2],
          repository: [validation; 2],
          candidates: Mutex::default(),
          review_ttl_millis: None,
          validation_ttl_millis: None,
        },
        Some(publisher.clone()),
      )
      .await;
      assert_eq!(
        terminal,
        key("publication_blocked"),
        "review {review}, validation {validation}"
      );
      assert!(publisher.writes.lock().unwrap().is_empty());
    }
  });
}

#[test]
fn devops_prepares_an_exact_candidate_for_trusted_production_pr_publication() {
  crate::factory_flow_tests::run_ready(async {
    let (template, writer, host) = pull_request_template();
    let publisher = Arc::new(Publisher {
      behavior: PublicationCase::Normal,
      lost: AtomicBool::new(false),
      lose_first_recovery_probe: AtomicBool::new(false),
      writes: Mutex::new(BTreeMap::new()),
      requests: Mutex::new(Vec::new()),
    });
    let checks = TicketDeliveryChecks {
      review: ["violated", "satisfied"],
      repository: ["passed"; 2],
      candidates: Mutex::default(),
      review_ttl_millis: None,
      validation_ttl_millis: None,
    };
    let (snapshot, terminal, store) =
      ticket_delivery_development_snapshot(template, checks, Some(publisher.clone())).await;
    assert_eq!(terminal, key("delivered_for_review"));
    let attempts = &snapshot.flow.data.build_intents;
    let devops = attempts
      .iter()
      .find(|intent| intent.input().node() == &key("prepare_pull_request"))
      .unwrap();
    let implementation = attempts
      .iter()
      .find(|intent| intent.input().node() == &key("implementation"))
      .unwrap();
    assert_ne!(devops.node().id(), implementation.node().id());
    let definition = snapshot
      .admitted_flow
      .closure()
      .definition(devops.input().definition())
      .unwrap();
    let preparation = definition.node(devops.input().node()).unwrap();
    let selected = devops.selected_profile().unwrap();
    let profile = &preparation.profile_selection().unwrap().candidates[&key("devops")].profile;
    assert_eq!(selected, profile.reference());
    assert_eq!(profile.definition().credential_purpose, FactoryCredentialPurpose::Model);
    assert_eq!(devops.permissions().secret_profiles().count(), 0);
    assert_eq!(devops.permissions().tools().count(), 0);
    assert_eq!(devops.permissions().network_hosts().count(), 0);
    assert_eq!(devops.permissions().commands().count(), 0);
    assert!(devops.step_task().is_some());
    assert!(
      snapshot
        .flow
        .attempts
        .iter()
        .all(|attempt| attempt.node_kind() != FlowNodeKind::HumanGate)
    );

    let request = {
      let requests = publisher.requests.lock().unwrap();
      assert_eq!(requests.len(), 1);
      requests[0].clone()
    };
    assert_eq!(request.target.identity(), &key("production.review"));
    assert_eq!(request.permissions.secret_profiles().collect::<Vec<_>>(), [&writer]);
    assert_eq!(request.permissions.network_hosts().collect::<Vec<_>>(), [&host]);
    let review = request.review_metadata.as_ref().unwrap();
    assert_eq!(review.title(), "Fix the public API");
    assert_eq!(review.summary(), "Reviewed and verified the candidate.");
    let record = |name: &str| {
      snapshot
        .flow
        .data
        .records
        .iter()
        .filter(|row| row.input().node() == &key(name))
        .max_by_key(|row| row.observed_at())
        .unwrap()
    };
    let validated = record("protected_validation_gate");
    assert_eq!(validated.outcome(), &key("passed"));
    assert_eq!(
      validated.input().payload().value()["candidate_revision"],
      json!(request.candidate.candidate_revision())
    );
    assert_eq!(
      record("review").payload().value()["candidate_revision"],
      json!(request.candidate.candidate_revision())
    );
    assert_eq!(
      validated.input().payload().value()["candidate_digest"],
      json!(request.candidate.changeset_digest())
    );
    let superseded = snapshot
      .flow
      .data
      .records
      .iter()
      .filter(|row| row.input().node() == &key("review"))
      .min_by_key(|row| row.observed_at())
      .unwrap();
    assert_ne!(
      superseded.payload().value()["candidate_revision"],
      json!(request.candidate.candidate_revision())
    );
    let captured = record("implementation").build_provenance().unwrap();
    for (name, expected) in [
      ("change-set.bundle", &request.bundle),
      ("change-set-manifest.json", &request.manifest),
    ] {
      assert_eq!(
        &captured
          .outputs()
          .iter()
          .find(|output| output.name == key(name))
          .unwrap()
          .artifact,
        expected
      );
    }
    let publication = definition.node(&key("publish_pull_request")).unwrap();
    assert_eq!(publication.action().unwrap().action(), &key("publish_candidate"));
    let retained = snapshot
      .accepted_terminal_result(
        devops.input().definition(),
        &key("delivered_for_review"),
        &std::collections::BTreeSet::from([key("published")]),
      )
      .unwrap()
      .unwrap()
      .payload()
      .value();
    assert_eq!(retained["external"]["review_state"], "open");
    assert_eq!(
      retained["external"]["review_url"],
      "https://forge.example/team/repository/pull/23"
    );
    assert_eq!(
      retained["external"]["remote_head"],
      json!(request.candidate.candidate_revision())
    );
    assert_eq!(retained["receipt"], json!(request.operation_id));
    assert!(
      snapshot
        .outbox
        .iter()
        .all(|row| row.kind.as_str() != "work.status.projection")
    );
    let queries = crate::AuthorizedQueryHandler::new(
      Arc::new(crate::TrustedNetworkManagementPolicy),
      Arc::new(crate::FactoryDiscoveryHandlers::new(store)),
    );
    let page = queries
      .handle_query(
        &delivery_context(),
        crate::ListFactoryDiagnosticsQuery::try_new(
          snapshot.run.id(),
          crate::FactoryDiagnosticCollection::NodeCompletions,
          None,
          crate::MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE,
        )
        .unwrap(),
      )
      .await
      .unwrap();
    let wire = serde_json::to_value(page).unwrap();
    for name in ["review", "protected_validation"] {
      let row = record(name);
      let result = wire["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["record"]["node_attempt_id"] == json!(row.node_attempt_id()))
        .unwrap();
      let build = row.build_provenance().unwrap();
      let report = build
        .outputs()
        .iter()
        .find(|output| output.name == build.profile().result_output)
        .unwrap();
      assert_eq!(
        result["record"]["verified_report"],
        json!({
          "content_digest": report.artifact.content_digest(),
          "verified_at": report.verified_at,
          "fresh_until": report.fresh_until,
        })
      );
      assert!(result["record"].get("public_result").is_none());
    }
    assert_eq!(snapshot.run.state(), FactoryRunState::Completed);
  });
}

pub(crate) fn baseline_report(exact: &ExactSubject, status: &str, finding: &str) -> Value {
  let observation = crate::factory_node_test_support::probe_observation_contract();
  let mut report = json!({
    "input_digest": FactoryDigest::from_bytes([1; 32]),
    "subject": {"project_id": exact.project_id(), "repository_id": exact.repository_id(), "base_revision": exact.base_revision()},
    "command": reference("baseline"),
    "criterion": observation.criterion,
    "environment": observation.environment,
    "status": status,
    "finding": finding
  });
  if status == "completed" {
    report["observations"] =
      json!({"probe": "GET /health", "requests": 1, "unexpected_statuses": u8::from(finding == "matched")});
  }
  report
}

fn delivery_execution_registry(
  admission: &PublishedFactoryAdmission,
  execution: &Arc<Execution>,
  verified_capture: bool,
) -> Arc<FactoryNodeExecutorRegistry> {
  let adapter = Arc::new(FactoryNodeBuildAdapter::new(execution.clone(), execution.clone()));
  let reasoning: Arc<dyn crate::FactoryNodeExecutor> = if verified_capture {
    Arc::new(CaptureObservationFixture(adapter.clone()))
  } else {
    adapter.clone()
  };
  let tool = NodeExecutionIdentity::External(fixtures_build_tool(admission));
  Arc::new(
    FactoryNodeExecutorRegistry::new(vec![
      (FlowNodeKind::Reasoning, tool.clone(), reasoning),
      (FlowNodeKind::BuildCommand, tool, adapter),
    ])
    .unwrap(),
  )
}

// The common execution fixture substitutes the capture adapter's owner
// observation. Its real bundle and manifest validation has separate tests.
struct CaptureObservationFixture(Arc<FactoryNodeBuildAdapter<Execution, Execution>>);

#[async_trait::async_trait]
impl crate::FactoryNodeExecutor for CaptureObservationFixture {
  async fn cancel(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    requested_at: octacity_server_domain::Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, ApplicationError> {
    crate::FactoryNodeExecutor::cancel(self.0.as_ref(), request, requested_at).await
  }

  async fn observe(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, ApplicationError> {
    let repository =
      (request.input.node() == &key("implementation")).then(|| request.work.subject().repository().unwrap().clone());
    let mut observation = self.0.observe(request).await?;
    if let Some(repository) = repository
      && let crate::FactoryNodeExecutionStep::Completed { record, .. } = &mut observation
    {
      let metadata = record.metadata().unwrap();
      let captured = &metadata["build"]["outputs"]["candidate_facts"]["data"]["payload"]["value"];
      let subject = CandidateSubject::new(
        repository,
        serde_json::from_value(captured["candidate_revision"].clone()).unwrap(),
        serde_json::from_value(captured["candidate_digest"].clone()).unwrap(),
      );
      **record = (**record)
        .clone()
        .with_discovery(FlowDiscoveryFacts::candidate(subject))
        .unwrap();
    }
    Ok(observation)
  }
}

fn assert_delivery_card(snapshot: &FactoryRunSnapshot, record: &FlowNodeRecord, title: &str, artifacts: &[Value]) {
  let definition = snapshot
    .admitted_flow
    .closure()
    .definition(snapshot.admitted_flow.root_run().definition())
    .unwrap();
  let presentation = definition
    .node(record.input().node())
    .unwrap()
    .outcome(record.outcome())
    .unwrap()
    .issue_presentation()
    .expect("the accepted result must offer a card on its Issue");
  let value = record.payload().value();
  let references = octacity_server_store::IssueOutcomeReference::from_accepted(presentation, value);
  let expected: Vec<_> = artifacts
    .iter()
    .map(|value| octacity_server_store::IssueOutcomeReference::Artifact(serde_json::from_value(value.clone()).unwrap()))
    .collect();
  assert_eq!(references, expected);
  let (conclusion, content) = octacity_server_store::IssueOutcomeContent::project(
    presentation.clone(),
    value,
    octacity_server_store::IssueOutcomeClassification::Recommended,
  )
  .unwrap();
  assert!(!conclusion.is_empty());
  assert!(
    matches!(content, octacity_server_store::IssueOutcomeContent::Custom { title: name } if name.as_str() == title)
  );
}

struct SummaryRecoveryClock {
  time: std::sync::atomic::AtomicI64,
  claim_wait: std::sync::atomic::AtomicI64,
}
impl crate::FactoryExecutionClock for SummaryRecoveryClock {
  fn now(&self) -> Result<octacity_server_domain::Timestamp, ApplicationError> {
    let wait = self.claim_wait.swap(0, Ordering::SeqCst);
    Ok(at(self.time.fetch_add(wait, Ordering::SeqCst)))
  }
}

struct SummaryRecoveryPublisher {
  accepted: FactoryCandidatePublication,
  retry_delay_millis: std::sync::atomic::AtomicI64,
  comment_visible: AtomicBool,
  posts: std::sync::atomic::AtomicUsize,
}
#[async_trait]
impl FactoryCandidatePublisher for SummaryRecoveryPublisher {
  async fn observe(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    let delay = self.retry_delay_millis.swap(0, Ordering::SeqCst);
    if delay > 0 {
      return Err(ApplicationError::PublicationDeferred(at(
        request.started_at.unix_millis() + delay,
      )));
    }
    let mut observation = self.accepted.clone();
    observation.operation_id = request.operation_id;
    observation.facts = observation
      .facts
      .with_summary_observation(if self.comment_visible.load(Ordering::SeqCst) {
        crate::FactoryReviewSummaryObservation::Confirmed
      } else {
        crate::FactoryReviewSummaryObservation::Missing
      });
    Ok(Some(observation))
  }
  async fn publish(
    &self,
    _: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    panic!("a summary worker must never push a branch")
  }
  async fn reconcile_summary(
    &self,
    _: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    self.posts.fetch_add(1, Ordering::SeqCst);
    Err(ApplicationError::unavailable())
  }
  async fn cancel(
    &self,
    _: &FactoryCandidatePublicationRequest,
    _: octacity_server_domain::Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    panic!("a summary worker must never cancel the accepted branch operation")
  }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SummaryRecoveryCase {
  LostPushResponse,
  Closed,
  SnapshotUnavailable,
  RetryAfterExpiry,
  AttemptLookupUnavailable,
  OutboxRemoved,
}

#[test]
fn ticket_delivery_v15_recovers_one_pr_update_after_the_write_response_is_lost() {
  assert_v15_summary_recovery(SummaryRecoveryCase::LostPushResponse);
}

#[test]
fn ticket_delivery_v15_recovers_a_pending_summary_on_a_closed_pr() {
  assert_v15_summary_recovery(SummaryRecoveryCase::Closed);
}

#[test]
fn ticket_delivery_v15_summary_expires_when_its_run_snapshot_is_unavailable() {
  assert_v15_summary_recovery(SummaryRecoveryCase::SnapshotUnavailable);
}

#[test]
fn ticket_delivery_v15_summary_expires_when_provider_backoff_exceeds_its_window() {
  assert_v15_summary_recovery(SummaryRecoveryCase::RetryAfterExpiry);
}

#[test]
fn ticket_delivery_v15_summary_recovers_the_rest_of_a_batch_after_a_lookup_failure() {
  assert_v15_summary_recovery(SummaryRecoveryCase::AttemptLookupUnavailable);
}

#[test]
fn ticket_delivery_v15_summary_recovers_the_rest_of_a_batch_after_retention_removes_an_effect() {
  assert_v15_summary_recovery(SummaryRecoveryCase::OutboxRemoved);
}

fn assert_v15_summary_recovery(scenario: SummaryRecoveryCase) {
  let behavior = if scenario == SummaryRecoveryCase::LostPushResponse {
    PublicationCase::LostResponse
  } else {
    PublicationCase::ClosedAfterWrite
  };
  crate::factory_flow_tests::run_ready(async {
    let checked = TicketDeliveryChecks::passing;
    let publisher = |behavior| {
      Arc::new(Publisher {
        behavior,
        lost: AtomicBool::new(false),
        lose_first_recovery_probe: AtomicBool::new(behavior == PublicationCase::LostResponse),
        writes: Mutex::default(),
        requests: Mutex::default(),
      })
    };
    let template = || {
      let (mut template, _, _) = publication_permissions(crate::delivery_v15_template_fixture());
      bind_baseline_observation_schema(&mut template);
      template
    };
    let (origin, terminal, store) = run_development(
      template(),
      checked(),
      Some(publisher(PublicationCase::Normal)),
      None,
      0,
      DevelopmentInput::IssueSize("small"),
      true,
    )
    .await;
    assert_eq!(terminal, key("delivered_for_review"));
    let (_, original) = origin.resolved_terminal_result().unwrap().unwrap();
    let receipt: FactoryDigest = serde_json::from_value(original.payload().value()["receipt"].clone()).unwrap();
    let (material, _) = octacity_server_store::PrReworkMaterial::from_publication(&origin, receipt)
      .unwrap()
      .unwrap();
    let candidate = original.discovery().unwrap().published_candidate().unwrap();
    let exact = candidate.exact();
    let head = candidate.candidate_revision();
    let branch = &original.payload().value()["external"]["branch_reference"];
    let work = WorkEnvelope::new(
      WorkEnvelopeId::generate(),
      origin.work.configuration().clone(),
      "rework-follow-up".parse().unwrap(),
      ExactSubject::new(exact.project_id(), exact.repository_id(), head.clone()),
      origin.work.artifacts().clone(),
      WorkClassification::new(
        origin.work.priority(),
        origin.work.risk(),
        origin.work.metadata().clone(),
      ),
    )
    .unwrap();
    let payload = json!({
      "branch":branch, "native_repository":"417", "origin_run":origin.run.id(), "publication":receipt,
      "triggers":[FactoryDigest::from_bytes([99;32])], "remediation":["Address the authorized findings."],
      "material":material,
    });
    let publisher = publisher(behavior);
    let (rework, terminal, store) = run_development(
      template(),
      checked(),
      Some(publisher.clone()),
      None,
      0,
      DevelopmentInput::AdmittedPullRequest {
        payload,
        work: Box::new(work),
        store,
        project_environments: false,
      },
      true,
    )
    .await;
    assert_eq!(terminal, key("pull_request_updated"));
    let (_, result) = rework.resolved_terminal_result().unwrap().unwrap();
    let external = &result.payload().value()["external"];
    assert_eq!(external["review_identity"], "23");
    assert_eq!(external["branch_reference"], *branch);
    assert_eq!(external["summary_pending"], true);
    assert_eq!(external["remote_head"], result.payload().value()["candidate_revision"]);
    let published = crate::IssuePrContinuationRun::retained_publication(&rework, head, "23").unwrap();
    assert_eq!(serde_json::json!(published.0), external["remote_head"]);
    assert_eq!(published.2, Some(crate::IssuePrSummaryState::Pending));
    assert!(published.1.unwrap().protected_checks_passed);
    assert!(crate::IssuePrContinuationRun::retained_publication(&rework, head, "24").is_none());
    let update = {
      let requests = publisher.requests.lock().unwrap();
      assert_eq!(
        requests.len(),
        1,
        "recovering an applied push must only observe the branch"
      );
      requests[0].rework.clone().unwrap()
    };
    assert_eq!(update.head, *head);
    assert_eq!(update.publication, receipt);
    assert_ne!(update.update_id, receipt);
    assert_eq!(update.repository.as_str(), "417");
    let queued: Vec<_> = rework
      .outbox
      .iter()
      .filter(|row| row.kind.as_str().starts_with("delivery.review-summary."))
      .collect();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0].operation_id, update.update_id);
    assert_eq!(queued[0].state, octacity_server_store::FactoryOutboxState::Pending);
    assert_eq!(queued[0].input_digest, result.digest().unwrap());

    use crate::{FactoryOutboxDispatcher, FactoryReporterWorkerSettings, FactoryReviewSummaryWorker};
    let definition = rework
      .admitted_flow
      .closure()
      .definition(result.input().definition())
      .unwrap();
    let node = definition.node(result.input().node()).unwrap();
    let accepted = publisher.writes.lock().unwrap().values().next().unwrap().clone();
    let remote = Arc::new(SummaryRecoveryPublisher {
      accepted,
      retry_delay_millis: if scenario == SummaryRecoveryCase::RetryAfterExpiry {
        1_000_000.into()
      } else {
        7.into()
      },
      comment_visible: AtomicBool::new(false),
      posts: Default::default(),
    });
    let started = queued[0].available_at;
    let clock = Arc::new(SummaryRecoveryClock {
      time: started.unix_millis().into(),
      claim_wait: 2.into(),
    });
    let make_worker = |owner: &str| {
      FactoryReviewSummaryWorker::new(
        Arc::new(
          FactoryCandidatePublicationAction::new(
            node.action().unwrap().plugin().clone(),
            remote.clone(),
            node.outcome(&key("published")).unwrap().clone(),
          )
          .with_run_store(store.clone()),
        ),
        FactoryReporterWorkerSettings::new(
          key(owner),
          100,
          if matches!(
            scenario,
            SummaryRecoveryCase::AttemptLookupUnavailable | SummaryRecoveryCase::OutboxRemoved
          ) {
            2
          } else {
            1
          },
        )
        .unwrap(),
        clock.clone(),
      )
    };
    if behavior == PublicationCase::ClosedAfterWrite {
      store.forget_factory_run_fixture(origin.run.id()).unwrap();
    }

    let expected_posts = usize::from(behavior == PublicationCase::LostResponse);
    let attempt = rework
      .flow
      .attempts
      .iter()
      .find(|attempt| attempt.id() == result.node_attempt_id())
      .unwrap();
    let worker = make_worker("summary-first");
    let expired = at(attempt.deadline().unix_millis() + attempt.budget().max_elapsed_millis() as i64);
    if matches!(
      scenario,
      SummaryRecoveryCase::AttemptLookupUnavailable | SummaryRecoveryCase::OutboxRemoved
    ) {
      let earlier = at(started.unix_millis() - 1);
      let interrupted = FactoryDigest::from_bytes([82; 32]);
      store
        .seed_outbox_with_unavailable_attempt_fixture(octacity_server_store::FactoryOutboxRecord::pending(
          interrupted,
          rework.run.id(),
          queued[0].kind.clone(),
          FactoryDigest::from_bytes([83; 32]),
          earlier,
          earlier,
        ))
        .unwrap();
      if scenario == SummaryRecoveryCase::OutboxRemoved {
        store.remove_outbox_on_settlement_fixture(interrupted).unwrap();
      }
      remote.retry_delay_millis.store(0, Ordering::SeqCst);
      remote.comment_visible.store(true, Ordering::SeqCst);
      let progress = worker.dispatch_once(started).await.unwrap();
      assert_eq!(
        (progress.claimed, progress.delivered, progress.retrying, progress.failed),
        (
          2,
          1,
          u16::from(scenario == SummaryRecoveryCase::AttemptLookupUnavailable),
          0
        )
      );
      assert_eq!(remote.posts.load(Ordering::SeqCst), 0);
      return;
    }
    if matches!(
      scenario,
      SummaryRecoveryCase::SnapshotUnavailable | SummaryRecoveryCase::RetryAfterExpiry
    ) {
      let when = if scenario == SummaryRecoveryCase::SnapshotUnavailable {
        store
          .set_factory_snapshot_unavailable_fixture(rework.run.id(), true)
          .unwrap();
        expired
      } else {
        started
      };
      let settled = worker.dispatch_once(when).await.unwrap();
      assert_eq!((settled.failed, settled.retrying), (1, 0));
      store
        .set_factory_snapshot_unavailable_fixture(rework.run.id(), false)
        .unwrap();
      assert_eq!(remote.posts.load(Ordering::SeqCst), 0);
      assert_eq!(worker.dispatch_once(expired).await.unwrap().claimed, 0);
      let completed = store.factory_run_snapshot(rework.run.id()).await.unwrap();
      assert_eq!(
        crate::IssuePrContinuationRun::retained_publication(&completed, head, "23")
          .unwrap()
          .2,
        Some(crate::IssuePrSummaryState::Failed),
      );
      assert_eq!(
        completed
          .outbox
          .iter()
          .filter(|row| row.operation_id == update.update_id)
          .max_by_key(|row| row.order_key())
          .unwrap()
          .failure,
        Some(octacity_server_store::FactoryOutboxFailure::Exhausted),
      );
      return;
    }

    let unavailable = worker.dispatch_once(started).await.unwrap();
    assert_eq!((unavailable.claimed, unavailable.retrying), (1, 1));
    assert_eq!(remote.posts.load(Ordering::SeqCst), 0);
    let just_before_retry = at(started.unix_millis() + 8);
    assert_eq!(worker.dispatch_once(just_before_retry).await.unwrap().claimed, 0);
    let unknown_post = worker.dispatch_once(at(started.unix_millis() + 9)).await.unwrap();
    assert_eq!(unknown_post.retrying, 1);
    assert_eq!(remote.posts.load(Ordering::SeqCst), expected_posts);

    let restarted = make_worker("summary-restarted");
    let still_missing = restarted.dispatch_once(at(started.unix_millis() + 10)).await.unwrap();
    assert_eq!(still_missing.retrying, 1);
    assert_eq!(remote.posts.load(Ordering::SeqCst), expected_posts);
    remote.comment_visible.store(true, Ordering::SeqCst);
    let after_write_deadline = at(attempt.deadline().unix_millis() + 1);
    clock.time.store(after_write_deadline.unix_millis(), Ordering::SeqCst);
    let recovered = restarted.dispatch_once(after_write_deadline).await.unwrap();
    assert_eq!(recovered.delivered, 1);
    assert_eq!(remote.posts.load(Ordering::SeqCst), expected_posts);
    let completed = store.factory_run_snapshot(rework.run.id()).await.unwrap();
    let (commit, _, summary) = crate::IssuePrContinuationRun::retained_publication(&completed, head, "23").unwrap();
    assert_eq!(serde_json::json!(commit), external["remote_head"]);
    assert_eq!(summary, Some(crate::IssuePrSummaryState::Confirmed));
    assert_eq!(
      completed
        .resolved_terminal_result()
        .unwrap()
        .unwrap()
        .1
        .digest()
        .unwrap(),
      result.digest().unwrap()
    );
    assert_eq!(
      completed
        .outbox
        .iter()
        .filter(|row| row.operation_id == update.update_id)
        .max_by_key(|row| row.order_key())
        .unwrap()
        .state,
      octacity_server_store::FactoryOutboxState::Delivered
    );
  });
}
