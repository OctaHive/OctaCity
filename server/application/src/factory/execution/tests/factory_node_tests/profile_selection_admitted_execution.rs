use super::*;

#[test]
fn deferred_profile_selection_uses_its_admitted_candidates_when_the_catalog_is_unavailable() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for (reserve, nested) in [(false, false), (true, false), (false, true), (true, true)] {
      let (mut admission, previous, ownership) = if reserve {
        testing::factory_profile_selection_failure_contract_fixture(
          FlowProfileSelectionPolicy::Rules {
            rules: vec![],
            otherwise: None,
          },
          FlowProfileSelectionFailure::ReserveProfile {
            candidate: key("advanced"),
          },
        )
      } else {
        fixture(Some("specialized"))
      };
      let original = &admission.flow;
      let root = original.closure().definition(original.closure().root()).unwrap();
      let mut node = serde_json::to_value(&root.nodes()[0]).unwrap();
      if nested {
        node["input_binding"] = serde_json::json!({"sources":{},"mapping":{"value":{"mapping":"constant","value":previous.payload().value()}}});
      }
      for candidate in node["profile_selection"]["candidates"]
        .as_object_mut()
        .unwrap()
        .values_mut()
      {
        candidate["build"]["execution_contract"] = serde_json::json!({"identity":"installed.reasoning","major":1,
          "digest":FactoryDigest::from_bytes([81;32])});
      }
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
        execution: root.execution().clone(),
      })
      .unwrap();
      let mut definitions = vec![definition.clone()];
      let mut entry = definition.reference();
      let budget = BudgetLimit::new(64, 100_000, 10_000, 100_000, 1_000_000).unwrap();
      let limits = if nested {
        FlowAdmissionLimits::product_defaults(4, budget, FactoryPermissionSet::deny_all()).unwrap()
      } else {
        original.limits().clone()
      };
      if nested {
        let returned = definition.terminals()[0].key().clone();
        let schema = definition.terminals()[0].schema().clone();
        let call = FlowNodeDefinition::new(FlowNodeDefinitionInput {
          key: key("deferred_call"),
          kind: FlowNodeKind::SubflowCall,
          input_schema: definition.input_schema().cloned(),
          outcomes: vec![FlowOutcomeDefinition::new(
            returned.clone(),
            FlowOutcomeKind::Success,
            schema.clone(),
          )],
          budget,
          permissions: FactoryPermissionSet::deny_all(),
          required: true,
          subflow: Some(definition.reference()),
        })
        .unwrap();
        let parent = FlowDefinition::new(FlowDefinitionInput {
          id: FlowDefinitionId::generate(),
          version: FlowDefinitionVersion::INITIAL,
          input_schema: definition.input_schema().cloned(),
          entry: key("deferred_call"),
          nodes: vec![call],
          transitions: vec![FlowTransition::new(
            key("deferred_call"),
            returned,
            FlowTransitionTarget::Terminal(key("done")),
          )],
          terminals: vec![FlowTerminalDefinition::new(key("done"), schema)],
          context_projections: vec![],
          data_projections: vec![],
          execution: FlowExecutionPolicy::new(budget, FactoryPermissionSet::deny_all(), 1).unwrap(),
        })
        .unwrap();
        entry = parent.reference();
        definitions.push(parent);
      }
      let root_run = FlowRun::root(&admission.run, entry).unwrap();
      let cycle = WorkflowCycle::initial(&root_run).unwrap();
      let flow = AdmittedFlow::new(
        PinnedFlowDefinitionClosure::new(entry, definitions).unwrap(),
        limits,
        root_run,
        cycle,
        original.wip_limits(),
      )
      .unwrap()
      .with_data_schemas(original.data_schemas().to_vec())
      .unwrap();
      let mut pins = flow.execution_requirements();
      let implementation = octacity_server_factory::BuildConfigurationRef::new(
        octacity_server_domain::BuildConfigurationId::generate(),
        octacity_server_domain::BuildConfigurationVersion::INITIAL,
        admission.work.subject().project_id(),
        FactoryDigest::from_bytes([82; 32]),
      );
      for pin in &mut pins {
        pin.binding.build_configuration = implementation.clone();
        pin.binding.task_digest = FactoryDigest::from_bytes([83; 32]);
      }
      admission.flow = flow.with_execution_bindings(pins).unwrap();
      let mut input = FlowNodeInput::new(
        &admission.work,
        &admission.flow,
        admission.flow.root_run(),
        admission.flow.initial_cycle(),
        if nested {
          key("deferred_call")
        } else {
          previous.node().clone()
        },
        previous.payload().clone(),
      )
      .unwrap()
      .with_context(previous.context().unwrap().clone(), vec![])
      .unwrap();
      let mut target = FactoryNodeTarget {
        flow_run_id: input.flow_run_id(),
        cycle_id: input.cycle_id(),
        node: input.node().clone(),
      };
      let run = admission.run.id();
      let (store, claim) = start(admission.clone(), ownership).await;
      store.seed_project(admission.work.subject().project_id()).unwrap();
      let runner = FactoryNodeRunner::new(
        store.clone(),
        Arc::new(NoExecution),
        crate::factory_node_test_support::clock(),
      )
      .with_profile_catalog(store.clone());
      if nested {
        assert_eq!(
          runner
            .run_once(run, claim.id, target.clone(), Some(input.clone()), at(10))
            .await
            .unwrap(),
          FactoryNodeStep::Advanced
        );
        let snapshot = store.factory_run_snapshot(run).await.unwrap();
        let child = snapshot.flow.runs.iter().find(|run| run.parent().is_some()).unwrap();
        let cycle = snapshot
          .flow
          .cycles
          .iter()
          .find(|cycle| cycle.flow_run_id() == child.id())
          .unwrap();
        input = FlowNodeInput::new(
          &snapshot.work,
          &snapshot.admitted_flow,
          child,
          cycle,
          previous.node().clone(),
          previous.payload().clone(),
        )
        .unwrap()
        .with_context(previous.context().unwrap().clone(), vec![])
        .unwrap();
        target = FactoryNodeTarget {
          flow_run_id: child.id(),
          cycle_id: cycle.id(),
          node: input.node().clone(),
        };
      }
      assert_eq!(
        runner
          .run_once(run, claim.id, target.clone(), Some(input.clone()), at(11))
          .await
          .unwrap(),
        FactoryNodeStep::Advanced
      );
      assert_eq!(
        runner
          .run_once(run, claim.id, target, Some(input), at(12))
          .await
          .unwrap(),
        FactoryNodeStep::Advanced
      );
      let snapshot = store.factory_run_snapshot(run).await.unwrap();
      let intent = &snapshot.flow.data.build_intents[0];
      assert_eq!(intent.profile().build_configuration, implementation);
      assert_eq!(intent.profile().task_digest, FactoryDigest::from_bytes([83; 32]));
      assert_eq!(
        snapshot.flow.data.profile_selections.last().unwrap().candidate(),
        Some(&key(if reserve { "advanced" } else { "specialized" }))
      );
      assert_eq!(snapshot.admitted_flow, admission.flow);
    }
  });
}

#[test]
fn phase_pool_uses_each_runs_resolved_static_or_selected_executor_without_relaxing_other_capabilities() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for selected_profile in [false, true] {
      for updated in [true, false] {
        let (mut admission, old_input, ownership) = pooled_fixture();
        let root = admission.flow.closure().definitions()[0].clone();
        let mut node = serde_json::to_value(&root.nodes()[0]).unwrap();
        for (name, candidate) in node["profile_selection"]["candidates"].as_object_mut().unwrap() {
          candidate["build"]["execution_contract"] = serde_json::json!({"identity":name,"major":1,
        "digest":FactoryDigest::from_bytes([81;32])});
        }
        if !selected_profile {
          node["build"] = node["profile_selection"]["candidates"]["specialized"]["build"].clone();
          node["profile_selection"] = serde_json::Value::Null;
        }
        let definition = FlowDefinition::new(FlowDefinitionInput {
          id: root.reference().id(),
          version: root.reference().version(),
          input_schema: root.input_schema().cloned(),
          entry: root.entry().clone(),
          nodes: vec![serde_json::from_value(node).unwrap()],
          transitions: root.transitions().to_vec(),
          terminals: root.terminals().to_vec(),
          context_projections: root.context_projections().to_vec(),
          data_projections: root.data_projections().to_vec(),
          execution: root.execution().clone(),
        })
        .unwrap();
        let flow_run = FlowRun::root(&admission.run, definition.reference()).unwrap();
        let cycle = WorkflowCycle::initial(&flow_run).unwrap();
        let mut settings = admission.flow.pool_settings().clone();
        let a = if selected_profile {
          definition.nodes()[0].profile_selection().unwrap().candidates[&key("specialized")]
            .build
            .tool
            .clone()
        } else {
          definition.nodes()[0].build().unwrap().tool.clone()
        };
        let other = ImmutableReference::new(
          a.identity().clone(),
          key("independent-capability"),
          FactoryDigest::from_bytes([84; 32]),
        );
        settings.get_mut(&key("shared.ready")).unwrap().capabilities = [a.clone(), other.clone()].into();
        let flow = AdmittedFlow::new(
          PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
          admission.flow.limits().clone(),
          flow_run,
          cycle,
          admission.flow.wip_limits(),
        )
        .unwrap()
        .with_data_schemas(admission.flow.data_schemas().to_vec())
        .unwrap()
        .with_pool_settings(settings)
        .unwrap();
        let mut pins = flow.execution_requirements();
        for pin in &mut pins {
          if updated {
            pin.binding.tool = ImmutableReference::new(
              pin.binding.tool.identity().clone(),
              key("physical-b"),
              FactoryDigest::from_bytes([82; 32]),
            );
          }
        }
        let resolved = pins
          .iter()
          .find(|pin| {
            if selected_profile {
              pin.candidate.as_ref() == Some(&key("specialized"))
            } else {
              pin.candidate.is_none()
            }
          })
          .unwrap()
          .binding
          .tool
          .clone();
        admission.flow = flow.with_execution_bindings(pins).unwrap();
        let input = FlowNodeInput::new(
          &admission.work,
          &admission.flow,
          admission.flow.root_run(),
          admission.flow.initial_cycle(),
          old_input.node().clone(),
          old_input.payload().clone(),
        )
        .unwrap()
        .with_context(old_input.context().unwrap().clone(), vec![])
        .unwrap();
        let policy = admission.flow.pool_settings()[&key("shared.ready")].policy.clone();
        let run = admission.run.id();
        let retained = admission.flow.clone();
        let (store, claim) = start(admission, ownership).await;
        let owner = FactoryFlowRunner::new(
          store.clone(),
          Arc::new(NoExecution),
          Arc::new(FrozenInput {
            input,
            calls: std::sync::atomic::AtomicUsize::new(0),
          }),
          crate::factory_node_test_support::clock(),
        );
        assert_eq!(
          owner.reconcile_flow(run, claim.id, at(11)).await.unwrap(),
          FactoryFlowStep::Advanced
        );
        let FactoryFlowStep::Ready(ready) = owner.reconcile_flow(run, claim.id, at(12)).await.unwrap() else {
          panic!("pool must be ready")
        };
        let request = |capabilities, request_id| SelectPhasePool {
          policy_digest: policy.digest(),
          request_id,
          owner: key("pool.owner"),
          observed_at: at(101),
          expires_at: at(200),
          capabilities,
          limit: 1,
        };
        let without_other = store
          .select_phase_ready(request([resolved.clone()].into(), FactoryDigest::from_bytes([3; 32])))
          .await
          .unwrap();
        let wrong = if updated {
          a
        } else {
          ImmutableReference::new(
            resolved.identity().clone(),
            key("physical-b"),
            FactoryDigest::from_bytes([82; 32]),
          )
        };
        let wrong_version = store
          .select_phase_ready(request(
            [wrong, other.clone()].into(),
            FactoryDigest::from_bytes([4; 32]),
          ))
          .await
          .unwrap();
        let selected = store
          .select_phase_ready(request(
            [resolved.clone(), other.clone()].into(),
            FactoryDigest::from_bytes([5; 32]),
          ))
          .await
          .unwrap();
        assert_eq!(
          (without_other.len(), wrong_version.len(), selected.len()),
          (0, 0, 1),
          "profile={selected_profile}, updated={updated}: pool must use the Run's exact implementation plus the independent capability"
        );
        assert_eq!(ready.input.capabilities, [resolved, other].into());
        assert_eq!(store.factory_run_snapshot(run).await.unwrap().admitted_flow, retained);
      }
    }
  });
}

#[test]
fn manual_discovery_keeps_admitted_candidates_independent_of_current_catalog_and_tracks_accepted_control() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (mut admission, previous, original_owner) = fixture(None);
    let root = admission.flow.closure().definitions()[0].clone();
    let mut node = serde_json::to_value(&root.nodes()[0]).unwrap();
    for candidate in node["profile_selection"]["candidates"]
      .as_object_mut()
      .unwrap()
      .values_mut()
    {
      candidate["build"]["execution_contract"] =
        serde_json::json!({"identity":"installed.reasoning","major":1,"digest":FactoryDigest::from_bytes([81;32])});
    }
    let definition = FlowDefinition::new(FlowDefinitionInput {
      id: root.reference().id(),
      version: root.reference().version(),
      input_schema: root.input_schema().cloned(),
      entry: root.entry().clone(),
      nodes: vec![serde_json::from_value(node).unwrap()],
      transitions: root.transitions().to_vec(),
      terminals: root.terminals().to_vec(),
      context_projections: root.context_projections().to_vec(),
      data_projections: root.data_projections().to_vec(),
      execution: root.execution().clone(),
    })
    .unwrap();
    let flow_run = FlowRun::root(&admission.run, definition.reference()).unwrap();
    let cycle = WorkflowCycle::initial(&flow_run).unwrap();
    let flow = AdmittedFlow::new(
      PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap(),
      admission.flow.limits().clone(),
      flow_run,
      cycle,
      admission.flow.wip_limits(),
    )
    .unwrap()
    .with_data_schemas(admission.flow.data_schemas().to_vec())
    .unwrap();
    let mut pins = flow.execution_requirements();
    for pin in &mut pins {
      pin.binding.build_configuration = octacity_server_factory::BuildConfigurationRef::new(
        octacity_server_domain::BuildConfigurationId::generate(),
        octacity_server_domain::BuildConfigurationVersion::INITIAL,
        admission.work.subject().project_id(),
        FactoryDigest::from_bytes([82; 32]),
      );
    }
    admission.flow = flow.with_execution_bindings(pins).unwrap();
    let input = FlowNodeInput::new(
      &admission.work,
      &admission.flow,
      admission.flow.root_run(),
      admission.flow.initial_cycle(),
      previous.node().clone(),
      previous.payload().clone(),
    )
    .unwrap()
    .with_context(previous.context().unwrap().clone(), vec![])
    .unwrap();
    let clock = Arc::new(SystemFactoryExecutionClock);
    let now = clock.now().unwrap();
    let ownership = FactoryClaimOwnership::new(
      original_owner.owner().clone(),
      FactoryClaim::new(
        original_owner.claim().fence(),
        now,
        Timestamp::from_unix_millis(now.unix_millis() + 60_000).unwrap(),
      )
      .unwrap(),
    );
    let project = admission.work.subject().project_id();
    let run = admission.run.id();
    let (store, claim) = start(admission, ownership).await;
    store.seed_project(project).unwrap();
    store
      .enable_project(
        project,
        FactoryConfigurationChoices::try_new(Default::default()).unwrap(),
      )
      .unwrap();
    let target = FactoryNodeTarget {
      flow_run_id: input.flow_run_id(),
      cycle_id: input.cycle_id(),
      node: input.node().clone(),
    };
    let runner = FactoryNodeRunner::new(store.clone(), Arc::new(NoExecution), clock.clone());
    runner
      .run_once(run, claim.id, target.clone(), Some(input.clone()), clock.now().unwrap())
      .await
      .unwrap();
    let pending = store.factory_run_snapshot(run).await.unwrap();
    let history =
      crate::factory::profiles::tests::factory_profile_diagnostics_tests::safe_history(store.clone(), run).await;
    let candidates = history["items"][0]["record"]["eligible_candidates"]
      .as_array()
      .unwrap()
      .len();
    let profile = pending.admitted_flow.closure().definitions()[0].nodes()[0]
      .profile_selection()
      .unwrap()
      .candidates[&key("specialized")]
      .profile
      .reference()
      .clone();
    crate::ManagementCommandUseCase::execute_management_command(
      &FactoryControlHandlers::new(store.clone()),
      &crate::factory::admission::tests::factory_admission_tests::context(),
      &ManagementAuthorizationGrant::new(ManagementVisibility::all()),
      SelectFactoryProfileCommand {
        run_id: run,
        input_digest: input.digest().unwrap(),
        profile: profile.clone(),
        expected_version: pending.run.version(),
        idempotency_key: "manual-discovery-qualification".parse().unwrap(),
        requested_at: clock.now().unwrap(),
      },
    )
    .await
    .unwrap();
    let accepted =
      crate::factory::profiles::tests::factory_profile_diagnostics_tests::safe_history(store.clone(), run).await;
    assert_eq!(
      accepted["items"][0]["record"]["pending_control"]["profile"],
      serde_json::json!(profile)
    );
    assert_eq!(
      candidates, 3,
      "the same retained choices accepted by the backend must remain available to UI discovery"
    );
  });
}
