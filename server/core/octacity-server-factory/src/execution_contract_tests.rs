use crate::*;
use octacity_server_domain::{BuildConfigurationId, BuildConfigurationVersion, PipelineNodeId, ProjectId};
use std::num::NonZeroU16;

fn key(value: &str) -> FactoryKey {
  value.parse().unwrap()
}
fn reference(value: &str) -> ImmutableReference {
  ImmutableReference::new(key(value), key("v1"), FactoryDigest::from_bytes([7; 32]))
}
fn definition() -> FactoryExecutionContractDefinition {
  let schema = FlowDataSchema::new(key("observation"), key("v1"), FlowValueSchema::Boolean).unwrap();
  FactoryExecutionContractDefinition {
    input: schema.clone(),
    outputs: vec![EvidenceRequirement::new(
      key("report"),
      EvidenceOutputKind::Report,
      schema.reference().clone(),
      reference("verified-report"),
      reference("report-protocol"),
    )],
    capabilities: vec![reference("trusted-observation")],
    permissions: FactoryPermissionSet::deny_all(),
  }
}
fn logical(major: u16, definition: FactoryExecutionContractDefinition) -> FactoryExecutionContract {
  FactoryExecutionContract::new(key("installed-check"), NonZeroU16::new(major).unwrap(), definition).unwrap()
}
fn implementation(project: ProjectId, contract: FactoryExecutionContract, task: u8) -> FactoryBuildPipelineContract {
  FactoryBuildPipelineContract {
    execution_contract: Some(contract.clone()),
    build_configuration: BuildConfigurationRef::new(
      BuildConfigurationId::generate(),
      BuildConfigurationVersion::INITIAL,
      project,
      FactoryDigest::from_bytes([task; 32]),
    ),
    tool: reference("harness"),
    plugin: reference("runner"),
    model_or_tool: reference("check"),
    pipeline_node: PipelineNodeId::new("check").unwrap(),
    compilation: None,
    protected_tests: None,
    command: Some(FactoryBuildCommandContract {
      tasks: vec!["test".into()],
      requires_project_environment: false,
      project_verification: None,
      task_digest: FactoryDigest::from_bytes([task; 32]),
      outputs: contract.definition().outputs.clone(),
      observation_schema: None,
      permissions: contract.definition().permissions.clone(),
      local_elapsed_limit_millis: None,
    }),
  }
}
fn install(rows: &[FactoryBuildPipelineContract]) -> Result<FactoryConfigurationChoices, FactoryError> {
  let entries = FactoryConfigurationChoiceEntries {
    references: rows
      .iter()
      .enumerate()
      .flat_map(|(index, row)| {
        [&row.tool, &row.plugin, &row.model_or_tool]
          .into_iter()
          .enumerate()
          .map(move |(part, reference)| FactoryReferenceChoice {
            kind: FactoryChoiceKind::NodeCapability,
            alias: key(&format!("cap-{index}-{part}")),
            reference: reference.clone(),
          })
      })
      .collect(),
    build_configurations: rows
      .iter()
      .enumerate()
      .map(|(index, row)| (key(&format!("worker-{index}")), row.build_configuration.clone()))
      .collect(),
  };
  rows
    .iter()
    .try_fold(FactoryConfigurationChoices::try_new(entries)?, |choices, row| {
      choices.with_build_pipeline_contract(row.clone())
    })
}

#[test]
fn retaining_one_native_preserves_independent_plugins_and_static_tasks() {
  let project = ProjectId::generate();
  let mut retired = implementation(project, logical(1, definition()), 90);
  retired.execution_contract = None;
  let mut other_plugin = retired.clone();
  other_plugin.plugin = reference("independent-plugin");
  let mut other_task = retired.clone();
  other_task.command.as_mut().unwrap().task_digest = FactoryDigest::from_bytes([93; 32]);
  let choices = install(&[retired.clone(), other_plugin.clone(), other_task.clone()]).unwrap();
  assert_eq!(choices.unambiguous_build_pipeline_contracts().count(), 3);
  let choices = choices
    .with_retained_execution_implementation(retired.selection())
    .unwrap();
  assert!(choices.execution_is_retained(&retired));
  assert!(
    !choices.execution_is_retained(&other_plugin),
    "an independent plugin is not the retired implementation"
  );
  assert!(
    !choices.execution_is_retained(&other_task),
    "a different static task is not the retired implementation"
  );
}

#[test]
fn retained_execution_stays_hidden_when_native_metadata_becomes_available_again() {
  let project = ProjectId::generate();
  let mut native = implementation(project, logical(1, definition()), 92);
  native.execution_contract = None;
  let entries = install(std::slice::from_ref(&native)).unwrap().entries();
  let choices = FactoryConfigurationChoices::try_new(entries)
    .unwrap()
    .with_retained_execution_implementation(native.selection())
    .expect("retention must not require currently qualified native metadata");
  let choices = choices.with_build_pipeline_contract(native.clone()).unwrap();
  assert!(
    choices.execution_is_retained(&native),
    "requalification cannot revive a superseded authoring choice"
  );
}

#[test]
fn retained_execution_cannot_be_declared_current_in_either_installation_order() {
  let project = ProjectId::generate();
  let contract = logical(1, definition());
  let mut native = implementation(project, contract.clone(), 91);
  native.execution_contract = None;
  let choices = install(std::slice::from_ref(&native)).unwrap();
  let retained = choices
    .clone()
    .with_retained_execution_implementation(native.selection())
    .unwrap();
  let mut already_qualified = native.clone();
  already_qualified.execution_contract = Some(contract.clone());
  assert!(
    retained
      .clone()
      .with_build_pipeline_contract(already_qualified)
      .is_err(),
    "registering native metadata must not bypass the history-only qualification"
  );
  assert!(
    retained
      .with_current_execution_contract(&native.selection(), contract.clone())
      .is_err(),
    "current implementation cannot stay hidden as history-only"
  );
  let current = choices
    .with_current_execution_contract(&native.selection(), contract)
    .unwrap();
  assert!(
    current
      .with_retained_execution_implementation(native.selection())
      .is_err(),
    "installation ordering must not permit contradictory declarations"
  );
}

#[test]
fn an_explicit_major_or_changed_interface_never_matches_the_published_requirement() {
  let original = logical(1, definition());
  let mut schema = definition();
  schema.input = FlowDataSchema::new(
    key("input.changed"),
    key("v1"),
    FlowValueSchema::String {
      min_bytes: 0,
      max_bytes: 8,
    },
  )
  .unwrap();
  let mut evidence = definition();
  evidence.capabilities = vec![reference("different-criterion")];
  let mut authority = definition();
  let mut wire = serde_json::to_value(&authority.permissions).unwrap();
  wire["network_hosts"] = serde_json::json!(["additional.example"]);
  authority.permissions = serde_json::from_value(wire).unwrap();
  for different in [
    logical(2, definition()),
    logical(1, schema),
    logical(1, evidence),
    logical(1, authority),
  ] {
    let installed = install(&[implementation(ProjectId::generate(), different, 12)]).unwrap();
    assert_eq!(
      installed.execution_implementations(original.reference()).count(),
      0,
      "an unchanged name or compatibility-major label cannot override the actual selected contract"
    );
  }
}

#[test]
fn role_compilers_use_the_same_logical_interface_and_authority_boundary_as_commands() {
  let mut row = implementation(ProjectId::generate(), logical(1, definition()), 11);
  let command = row.command.take().unwrap();
  row.plugin = reference("report-protocol");
  row.compilation = Some(FactoryBuildCompilationContract {
    capture_commit_style: None,
    permissions: Some(command.permissions),
    scoped_validation: false,
    task_digest: command.task_digest,
    role_profiles: true,
    requires_task_context: true,
    result_output: key("report"),
    result_output_kind: EvidenceOutputKind::Report,
    mcp_result_tool: Some(reference("verified-report")),
    capture_write_paths: None,
    evidence: vec![],
  });
  assert!(install(&[row.clone()]).is_ok());
  row.compilation.as_mut().unwrap().result_output_kind = EvidenceOutputKind::Artifact;
  assert!(
    install(&[row]).is_err(),
    "the common installed boundary also validates a profile compiler's declared result contract"
  );
}

#[test]
fn compatible_environment_rebuilds_share_a_logical_contract_without_replacing_physical_bindings() {
  let project = ProjectId::generate();
  let initial = implementation(project, logical(1, definition()), 11);
  let published = initial.execution_contract.as_ref().unwrap().reference().clone();
  let repaired = implementation(project, logical(1, definition()), 12);
  assert_ne!(initial.build_configuration, repaired.build_configuration);
  assert_ne!(
    initial.command.as_ref().unwrap().task_digest,
    repaired.command.as_ref().unwrap().task_digest
  );
  let choices = install(&[initial.clone(), repaired.clone()]).unwrap();
  let offered: Vec<_> = choices.execution_implementations(&published).collect();
  assert_eq!(
    offered,
    vec![&initial, &repaired],
    "a CA/internal-tooling rebuild changes implementation facts, not the published requirement"
  );
  assert_eq!(initial.execution_contract.as_ref().unwrap().reference(), &published);
  assert_eq!(repaired.execution_contract.as_ref().unwrap().reference(), &published);
  let mut unqualified = repaired;
  unqualified.execution_contract = None;
  assert_eq!(
    install(&[unqualified])
      .unwrap()
      .execution_implementations(&published)
      .count(),
    0,
    "exact ordinary Build declarations must not become floating logical implementations"
  );
}

#[test]
fn installation_cannot_qualify_changed_native_outputs_or_wider_authority_as_the_old_contract() {
  let row = implementation(ProjectId::generate(), logical(1, definition()), 11);
  let mut wrong_schema = row.clone();
  wrong_schema.command.as_mut().unwrap().outputs[0] = EvidenceRequirement::new(
    key("report"),
    EvidenceOutputKind::Report,
    reference("different-schema"),
    reference("verified-report"),
    reference("report-protocol"),
  );
  let mut changed_observation = row.clone();
  changed_observation.command.as_mut().unwrap().observation_schema =
    Some(FlowDataSchema::new(key("different-observation"), key("v1"), FlowValueSchema::Boolean).unwrap());
  let mut wider = row.clone();
  let mut permissions = serde_json::to_value(&wider.command.as_ref().unwrap().permissions).unwrap();
  permissions["network_hosts"] = serde_json::json!(["additional.example"]);
  wider.command.as_mut().unwrap().permissions = serde_json::from_value(permissions).unwrap();
  let mut wider_resources = row;
  let mut permissions = serde_json::to_value(&wider_resources.command.as_ref().unwrap().permissions).unwrap();
  permissions["resources"]["cpu_millis"] = serde_json::json!(1000);
  wider_resources.command.as_mut().unwrap().permissions = serde_json::from_value(permissions).unwrap();
  for invalid in [wrong_schema, changed_observation, wider, wider_resources] {
    assert!(
      install(&[invalid]).is_err(),
      "a compatible declaration cannot override native output facts or the reviewed access/resource ceiling"
    );
  }
}

#[test]
fn an_exact_build_environment_survives_run_snapshot_serialization() {
  use crate::flow_test_support as fixture;
  let work = fixture::work();
  let binding = fixture::binding(work.subject().project_id());
  let (_, flow, _, input, _) =
    fixture::execution_fixture_with_retry_policy(FlowNodeKind::BuildCommand, work, binding.clone(), None, None, 2);
  let legacy = serde_json::to_value(&flow).unwrap();
  let mut snapshot = legacy.clone();
  let mut pin = serde_json::to_value(&flow.exact_command_requirements()[0]).unwrap();
  let environment = serde_json::json!({
    "project_policy_version": 3,
    "contracts_digest": FactoryDigest::from_bytes([82; 32]),
  });
  pin["environment"] = environment.clone();
  snapshot["execution_bindings"] = serde_json::json!([pin]);

  let restored: AdmittedFlow = serde_json::from_value(snapshot).unwrap();
  restored.clone().validated().unwrap();
  assert_eq!(
    restored
      .execution_binding(input.definition(), input.node(), None)
      .unwrap(),
    &binding
  );
  let restored = serde_json::to_value(restored).unwrap();
  assert_eq!(restored["execution_bindings"][0]["environment"], environment);
  let old: AdmittedFlow = serde_json::from_value(legacy.clone()).unwrap();
  old.clone().validated().unwrap();
  assert_eq!(serde_json::to_value(old).unwrap(), legacy);
}

#[test]
fn late_intents_and_technical_retries_use_the_retained_execution_not_the_publication_hint() {
  use crate::flow_test_support as fixture;
  let work = fixture::work();
  let mut binding = fixture::binding(work.subject().project_id());
  binding.execution_contract = Some(logical(1, definition()).reference().clone());
  let (_, flow, schema, input, attempt) =
    fixture::execution_fixture_with_retry_policy(FlowNodeKind::BuildCommand, work, binding, None, None, 2);
  let mut pins = flow.execution_requirements();
  let physical = BuildConfigurationRef::new(
    BuildConfigurationId::generate(),
    BuildConfigurationVersion::INITIAL,
    input.subject().project_id(),
    FactoryDigest::from_bytes([89; 32]),
  );
  pins[0].binding.build_configuration = physical.clone();
  pins[0].binding.task_digest = FactoryDigest::from_bytes([90; 32]);
  let executable = ImmutableReference::new(
    pins[0].binding.tool.identity().clone(),
    key("compatible"),
    FactoryDigest::from_bytes([91; 32]),
  );
  pins[0].binding.tool = executable.clone();
  let attempt = NodeAttempt::new(
    flow.root_run(),
    flow.initial_cycle(),
    flow.closure().definition(input.definition()).unwrap(),
    NodeAttemptInput {
      id: attempt.id(),
      node_key: input.node().clone(),
      node_kind: attempt.node_kind(),
      number: attempt.number(),
      input_digest: input.digest().unwrap(),
      budget: attempt.budget(),
      started_at: attempt.started_at(),
      deadline: attempt.deadline(),
      execution: NodeExecutionIdentity::External(executable.clone()),
      ownership: FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
    },
  )
  .unwrap();
  let frozen = flow.with_execution_bindings(pins).unwrap();
  let restored: AdmittedFlow = serde_json::from_slice(&serde_json::to_vec(&frozen).unwrap()).unwrap();
  restored.validated().unwrap();
  let intent = FlowBuildIntent::new(input.clone(), &restored, attempt.clone(), BudgetUsage::default(), 0).unwrap();
  assert_eq!(intent.profile().build_configuration, physical);
  assert_eq!(intent.profile().tool, executable);
  assert_eq!(intent.profile().task_digest, FactoryDigest::from_bytes([90; 32]));
  let definition = restored.closure().definition(input.definition()).unwrap();
  let payload = FlowPayload::new(&schema, serde_json::json!({"count":9})).unwrap();
  let record = FlowNodeRecord::new(
    &input,
    &attempt,
    definition,
    FlowRecordObservation {
      outcome: fixture::key("observed"),
      payload,
      producer: attempt.execution().clone(),
      observed_at: attempt.started_at(),
    },
  )
  .unwrap();
  let output = FlowVerifiedBuildOutput {
    name: intent.profile().result_output.clone(),
    output_kind: EvidenceOutputKind::Report,
    schema: schema.reference().clone(),
    artifact: FactoryArtifactReference::new(
      octacity_server_domain::ArtifactId::generate(),
      FactoryDigest::from_bytes([1; 32]),
      11,
    )
    .unwrap(),
    producer: EvidenceProducer::new(
      octacity_server_domain::BuildId::generate(),
      octacity_server_domain::AttemptId::generate(),
      octacity_server_domain::JobId::generate(),
      intent.profile().tool.clone(),
      intent.profile().plugin.clone(),
    ),
    verified_at: attempt.started_at(),
    fresh_until: attempt.deadline(),
    data: None,
  };
  let provenance = FlowBuildProvenance::new(intent.profile().clone(), vec![output.clone()]).unwrap();
  let verified = record.clone().with_build_provenance(provenance, &restored).unwrap();
  let mut substituted = intent.profile().clone();
  substituted.task_digest = FactoryDigest::from_bytes([99; 32]);
  assert!(
    record
      .with_build_provenance(FlowBuildProvenance::new(substituted, vec![output]).unwrap(), &restored)
      .is_err()
  );
  let completion = verified
    .completion(
      &attempt,
      definition,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      BudgetUsage::default(),
      attempt.started_at(),
    )
    .unwrap();
  assert_eq!(
    FlowNodeRecord::restore(
      &serde_json::to_vec(&verified).unwrap(),
      &input,
      &attempt,
      &restored,
      &schema,
      &completion
    )
    .unwrap(),
    verified
  );
  let retry_input = input.retry().unwrap();
  let mut retry = serde_json::to_value(&attempt).unwrap();
  retry["id"] = serde_json::to_value(NodeAttemptId::generate()).unwrap();
  retry["number"] = serde_json::json!(2);
  retry["input_digest"] = serde_json::to_value(retry_input.digest().unwrap()).unwrap();
  let retry: NodeAttempt = serde_json::from_value(retry).unwrap();
  let retry = retry.with_retry_of(&attempt).unwrap();
  let retried = intent
    .retry(retry_input, &restored, retry, BudgetUsage::default(), 0)
    .unwrap();
  assert_eq!(retried.profile(), intent.profile());
  assert_eq!(
    retried.admitted_binding(&restored).unwrap().build_configuration,
    physical
  );
}

#[test]
fn an_admitted_executable_projects_only_its_original_grant_within_a_shared_ceiling() {
  use crate::flow_test_support as fixture;
  let work = fixture::work();
  let mut binding = fixture::binding(work.subject().project_id());
  let original = binding.tool.clone();
  binding.execution_contract = Some(logical(1, definition()).reference().clone());
  let (_, flow, _, input, attempt) =
    fixture::execution_fixture_with_retry_policy(FlowNodeKind::BuildCommand, work, binding, None, None, 1);
  let installed = ImmutableReference::new(
    original.identity().clone(),
    key("installed"),
    FactoryDigest::from_bytes([93; 32]),
  );
  let other = ImmutableReference::new(
    original.identity().clone(),
    key("another-reviewed-version"),
    FactoryDigest::from_bytes([94; 32]),
  );
  let mut pins = flow.execution_requirements();
  pins[0].binding.tool = installed.clone();
  let flow = flow.with_execution_bindings(pins).unwrap();
  let node = NodeAttempt::new(
    flow.root_run(),
    flow.initial_cycle(),
    flow.closure().definition(input.definition()).unwrap(),
    NodeAttemptInput {
      id: attempt.id(),
      node_key: input.node().clone(),
      node_kind: attempt.node_kind(),
      number: attempt.number(),
      input_digest: input.digest().unwrap(),
      budget: attempt.budget(),
      started_at: attempt.started_at(),
      deadline: attempt.deadline(),
      execution: NodeExecutionIdentity::External(installed.clone()),
      ownership: FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
    },
  )
  .unwrap();
  let intent = FlowBuildIntent::new(input, &flow, node, Default::default(), 0).unwrap();
  let command = |tool, argument| {
    CommandPermission::try_new(
      tool,
      vec![CommandArgumentPattern::Exact(FactoryText::new(argument).unwrap())],
    )
    .unwrap()
  };
  let ceiling = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    executables: vec![original.clone(), other.clone()],
    commands: vec![
      command(original, "--selected"),
      command(other.clone(), "--another-step"),
    ],
    ..Default::default()
  })
  .unwrap();
  let expected = FactoryPermissionSet::try_new(FactoryPermissionDraft {
    executables: vec![installed.clone(), other.clone()],
    commands: vec![command(installed, "--selected"), command(other, "--another-step")],
    ..Default::default()
  })
  .unwrap();
  assert_eq!(intent.execution_ceiling(&ceiling).unwrap(), expected);
}

#[test]
fn native_profile_qualification_preserves_independent_verifiers_and_executor_owned_evidence() {
  let project = ProjectId::generate();
  let mut contract = definition();
  let tool = reference("harness");
  contract.outputs[0] = EvidenceRequirement::new(
    key("report"),
    EvidenceOutputKind::Report,
    contract.input.reference().clone(),
    reference("verified-report"),
    reference("runner"),
  );
  contract.outputs.push(EvidenceRequirement::new(
    key("inventory"),
    EvidenceOutputKind::Artifact,
    reference("inventory-schema"),
    tool.clone(),
    reference("runner"),
  ));
  let logical = FactoryExecutionContract::for_implementation(
    key("installed-check"),
    NonZeroU16::new(1).unwrap(),
    contract.clone(),
    &tool,
  )
  .unwrap();
  let mut row = implementation(project, logical, 11);
  row.command = None;
  row.compilation = Some(FactoryBuildCompilationContract {
    capture_commit_style: None,
    permissions: Some(contract.permissions),
    scoped_validation: false,
    role_profiles: true,
    requires_task_context: true,
    task_digest: FactoryDigest::from_bytes([11; 32]),
    capture_write_paths: None,
    result_output: key("report"),
    result_output_kind: EvidenceOutputKind::Report,
    mcp_result_tool: Some(reference("verified-report")),
    evidence: vec![contract.outputs[1].clone()],
  });
  assert!(
    install(&[row.clone()]).is_ok(),
    "logical executor normalization must not reject its native inventory"
  );
  let mut substituted = row;
  substituted.compilation.as_mut().unwrap().mcp_result_tool = Some(reference("unrelated-verifier"));
  assert!(
    install(&[substituted]).is_err(),
    "an independent verifier remains exact"
  );
}
