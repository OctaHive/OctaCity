//! Native command preparation keeps the original private inputs and invocation contract together.
use crate::*;
use async_trait::async_trait;
use octacity_artifact_store::{ArtifactBytePublisher, ArtifactObject, ArtifactStoreError};
use octacity_server_domain::*;
use octacity_server_factory::*;
use octacity_server_pipeline::*;
use octacity_server_store::*;
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::{Arc, Mutex},
};

use crate::factory::execution::factory_test_support::ordinary_context;

fn retained_command_fixture(logical: bool) -> (FlowBuildIntent, AdmittedFlow, FactoryCommandBuildProfile) {
  let (_, _, mut original) = super::factory_command_tests::command_fixture();
  let work = crate::factory_node_test_support::fixtures::work();
  original.build_configuration = BuildConfigurationRef::new(
    BuildConfigurationId::generate(),
    BuildConfigurationVersion::INITIAL,
    work.subject().project_id(),
    FactoryDigest::from_bytes([90; 32]),
  );
  let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
  binding.build_configuration = original.build_configuration.clone();
  binding.task_digest = original.task_digest();
  binding.execution_contract = logical.then_some(FactoryExecutionContractRef {
    identity: "installed.command".parse().unwrap(),
    major: std::num::NonZeroU16::new(1).unwrap(),
    digest: FactoryDigest::from_bytes([91; 32]),
  });
  let (_, flow, _, input, attempt) = crate::factory_node_test_support::fixtures::execution_fixture_with_permissions(
    FlowNodeKind::BuildCommand,
    work,
    binding,
    None,
    FactoryPermissionSet::deny_all(),
  );
  let pins = flow.execution_requirements();
  let admitted = flow.with_execution_bindings(pins).unwrap();
  let intent = FlowBuildIntent::new(input, &admitted, attempt, Default::default(), 0).unwrap();
  compile_factory_command_task(&intent, &admitted, &original).unwrap();
  (intent, admitted, original)
}

#[test]
fn project_baseline_dispatch_uses_the_retained_build_of_both_verifiers() {
  use super::super::factory_command_catalog::FactoryCommandCatalog;
  use crate::factory::execution::tests::factory_requirements_tests::ticket_delivery::project_delivery_template;
  use crate::factory_node_test_support::{fixtures, probe_observation_contract};

  let mut template = project_delivery_template();
  let mut observation = probe_observation_contract();
  observation.report_version = FactoryCommandObservationReportVersion::V4;
  observation.requires_protected_tests = true;
  let report = observation.report_schema().unwrap();
  template
    .schemas
    .get_mut(&fixtures::key("baseline_report"))
    .unwrap()
    .shape = report.shape().clone();
  template
    .nodes
    .iter_mut()
    .find(|node| node.key.as_str() == "protected_tests")
    .unwrap()
    .pool = None;
  let work = fixtures::work();
  let project = work.subject().project_id();
  let original = fixtures::binding(project).build_configuration;
  let installed = BuildConfigurationRef::new(
    original.id(),
    BuildConfigurationVersion::new(2).unwrap(),
    project,
    FactoryDigest::from_bytes([93; 32]),
  );
  let (previous, _, mut profile) = super::factory_command_tests::command_fixture();
  let (admission, _) = crate::factory_flow_tests::configured_fixture_with_profiles(template, work, |node, binding| {
    if matches!(node.key.as_str(), "tests_on_base" | "protected_validation") {
      binding.build_configuration = original.clone();
      binding.execution_contract = Some(FactoryExecutionContractRef {
        identity: node.key.clone(),
        major: std::num::NonZeroU16::new(1).unwrap(),
        digest: FactoryDigest::content_sha256(node.key.as_str().as_bytes()),
      });
    }
    if node.key.as_str() == "tests_on_base" {
      node.context_binding = None;
      profile.identity = binding.model_or_tool.clone();
      profile.plugin = binding.plugin.clone();
      profile.executor = binding.tool.clone();
      profile.build_configuration = installed.clone();
      profile.observation_contract = Some(observation.clone());
      profile.outputs = vec![EvidenceRequirement::new(
        binding.result_output.clone(),
        binding.result_output_kind,
        report.reference().clone(),
        binding.result_tool().clone(),
        binding.plugin.clone(),
      )];
      let policy = serde_json::json!({"isolate_checks":true,
        "project_checks":[{"class":"repository.required","argv":["cargo","test","--locked","--offline"]}]});
      let shell = format!(
        "/usr/local/bin/node --input-type=module - baseline '{policy}' {} {} {} <<'DELIVERY_COMMAND'\nreviewed runner\nDELIVERY_COMMAND",
        octacity_protocol::PROTECTED_INPUT_ROOT,
        octacity_protocol::FACTORY_SOURCE_ROOT,
        octacity_protocol::FACTORY_OUTPUT_ROOT,
      );
      profile.program.octafile =
        FactoryCommandOctafile::new(serde_json::json!({"tasks":{"observe":{"shell":shell}}}).to_string()).unwrap();
    }
  });
  let mut pins = admission.flow.execution_requirements();
  for pin in &mut pins {
    pin.binding = pin
      .binding
      .with_execution_implementation(installed.clone(), pin.binding.tool.clone())
      .unwrap();
    pin.environment = Some(FlowEnvironmentPin {
      project_policy_version: ProjectPolicyVersion::INITIAL,
      contracts_digest: FactoryDigest::from_bytes([94; 32]),
    });
    if pin.node.as_str() == "tests_on_base" {
      pin.binding.task_digest = profile.task_digest();
    }
  }
  let admitted = admission.flow.with_execution_bindings(pins).unwrap();
  let definition = admitted.closure().definition(admitted.closure().root()).unwrap();
  let baseline = definition.node(&fixtures::key("tests_on_base")).unwrap();
  let schema = admitted.data_schema(baseline.input_schema().unwrap()).unwrap();
  let inventory =
    FactoryArtifactReference::new(ArtifactId::generate(), FactoryDigest::from_bytes([95; 32]), 12).unwrap();
  let input = FlowNodeInput::new(
    &admission.work,
    &admitted,
    admitted.root_run(),
    admitted.initial_cycle(),
    baseline.key().clone(),
    FlowPayload::new(schema, serde_json::to_value(inventory).unwrap()).unwrap(),
  )
  .unwrap();
  let context = ContextManifest::new(
    ContextManifestId::generate(),
    input.task_subject().unwrap(),
    FactoryDigest::from_bytes([96; 32]),
    vec![],
  )
  .unwrap();
  let input = input.with_context(context, vec![]).unwrap();
  let previous = previous.node();
  let node = NodeAttempt::new(
    admitted.root_run(),
    admitted.initial_cycle(),
    definition,
    NodeAttemptInput {
      id: previous.id(),
      node_key: baseline.key().clone(),
      node_kind: baseline.kind(),
      number: previous.number(),
      input_digest: input.digest().unwrap(),
      budget: baseline.budget(),
      started_at: previous.started_at(),
      deadline: previous.deadline(),
      execution: NodeExecutionIdentity::External(profile.executor.clone()),
      ownership: FactoryClaimOwnership::new(previous.owner().clone(), previous.claim()),
    },
  )
  .unwrap();
  let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
  assert_eq!(intent.profile().build_configuration, installed);
  let compiled = FactoryCommandCatalog::builtin(vec![profile])
    .unwrap()
    .compile(&intent, &admitted)
    .expect("both verifiers are pinned to the same replacement Build");
  assert_eq!(compiled.documents().len(), 2);
}

#[test]
fn command_compilation_uses_the_admitted_rebuild_without_republishing_the_flow() {
  let (original_intent, original_flow, original_profile) = retained_command_fixture(true);
  let mut rebuilt = original_profile.clone();
  rebuilt.executor = ImmutableReference::new(
    original_profile.executor.identity().clone(),
    original_profile.executor.version().clone(),
    FactoryDigest::from_bytes([97; 32]),
  );
  rebuilt.outputs = rebuilt
    .outputs
    .iter()
    .map(|output| {
      EvidenceRequirement::new(
        output.kind().clone(),
        output.output_kind(),
        output.schema().clone(),
        rebuilt.executor.clone(),
        output.plugin().clone(),
      )
    })
    .collect();
  let mut pins = original_flow.execution_requirements();
  pins[0].binding = pins[0]
    .binding
    .with_execution_implementation(rebuilt.build_configuration.clone(), rebuilt.executor.clone())
    .unwrap();
  pins[0].binding.task_digest = rebuilt.task_digest();
  let repaired_flow = original_flow.clone().with_execution_bindings(pins).unwrap();
  assert_eq!(repaired_flow.closure(), original_flow.closure());
  let previous = original_intent.node();
  let node = NodeAttempt::new(
    repaired_flow.root_run(),
    repaired_flow.initial_cycle(),
    repaired_flow
      .closure()
      .definition(original_intent.input().definition())
      .unwrap(),
    NodeAttemptInput {
      id: previous.id(),
      node_key: previous.node_key().clone(),
      node_kind: previous.node_kind(),
      number: previous.number(),
      input_digest: previous.input_digest(),
      budget: previous.budget(),
      started_at: previous.started_at(),
      deadline: previous.deadline(),
      execution: NodeExecutionIdentity::External(rebuilt.executor.clone()),
      ownership: FactoryClaimOwnership::new(previous.owner().clone(), previous.claim()),
    },
  )
  .unwrap();
  let repaired_intent = FlowBuildIntent::new(
    original_intent.input().clone(),
    &repaired_flow,
    node,
    original_intent.usage_before(),
    original_intent.priority(),
  )
  .unwrap();
  assert_eq!(repaired_intent.profile().tool, rebuilt.executor);
  let compiled = compile_factory_command_task(&repaired_intent, &repaired_flow, &rebuilt)
    .expect("the admitted implementation owns command outputs, not the unchanged published binding");
  assert_eq!(compiled.documents().len(), 2);
  compile_factory_command_task(&original_intent, &original_flow, &original_profile)
    .expect("the original Run retains its original package");
}

#[test]
fn repository_verifier_qualification_accepts_insignificant_shell_spacing() {
  let (_, _, mut profile) = super::factory_command_tests::command_fixture();
  let runner = "console.log('verification fixture')";
  profile.program.octafile = FactoryCommandOctafile::new(
    serde_json::json!({"version":1,"tasks":{"check":{"shell":format!(
      "/usr/local/bin/node  --input-type=module -  candidate '{{\"isolate_checks\":true}}' /octacity/protected /workspace/source /workspace/output <<'DELIVERY_COMMAND'\n{runner}\nDELIVERY_COMMAND"
    )}}}).to_string()
  ).unwrap();
  profile.program.tasks = vec!["check".into()];
  let settings = profile.program.repository_verifier().expect("installed verifier");
  assert_eq!(settings.runner_digest, FactoryDigest::content_sha256(runner.as_bytes()));
  assert_eq!(settings.policy, serde_json::json!({"isolate_checks":true}));
}

#[test]
fn retained_repository_verifier_without_isolation_never_publishes_inputs() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = super::factory_command_tests::command_fixture();
    let work = crate::factory_node_test_support::fixtures::work();
    crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
    profile.program.octafile = FactoryCommandOctafile::new(
      serde_json::json!({"version":1,"tasks":{"check":{"shell":
        "/usr/local/bin/node --input-type=module - candidate '{\"isolate_checks\":false}' /octacity/protected /workspace/source /workspace/output <<'DELIVERY_COMMAND'\nprocess.exit(0)\nDELIVERY_COMMAND"
      }}}).to_string()
    ).unwrap();
    profile.program.tasks = vec!["check".into()];
    let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
    binding.build_configuration = profile.build_configuration.clone();
    binding.task_digest = profile.task_digest();
    let schema = FlowDataSchema::new(
      "factory.base.protected_validation_input".parse().unwrap(),
      "v3".parse().unwrap(),
      FlowValueSchema::Object {
        fields: BTreeMap::new(),
      },
    )
    .unwrap();
    let (_, admitted, _, input, attempt) = crate::factory_node_test_support::fixtures::command_fixture_with_input(
      work,
      binding,
      schema,
      serde_json::json!({}),
    );
    let intent = FlowBuildIntent::new(input, &admitted, attempt, Default::default(), 0).unwrap();
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context(&profile, &intent))),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![profile],
      Arc::new(Clock),
    )
    .unwrap();
    let error = compiler
      .materialize(
        &intent,
        &admitted,
        FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
        at(41),
      )
      .await
      .unwrap_err();
    let OrdinaryBuildApplicationError::PreparationRejected(reason) = error else {
      panic!("expected the verifier isolation diagnostic, got {error:?}");
    };
    assert_eq!(
      serde_json::to_value(reason).unwrap(),
      "repository_verifier_isolation_required"
    );
    assert!(inputs.0.lock().unwrap().is_empty());
  });
}

#[test]
fn missing_retained_command_implementation_has_a_bounded_blocker_and_never_publishes_inputs() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (intent, admitted, original) = retained_command_fixture(true);
    let mut replacement = original;
    replacement.build_configuration = BuildConfigurationRef::new(
      BuildConfigurationId::generate(),
      BuildConfigurationVersion::INITIAL,
      intent.input().subject().project_id(),
      FactoryDigest::from_bytes([92; 32]),
    );
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context(&replacement, &intent))),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![replacement],
      Arc::new(Clock),
    )
    .unwrap();
    let error = compiler
      .materialize(
        &intent,
        &admitted,
        FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
        at(41),
      )
      .await
      .unwrap_err();
    assert_eq!(error, OrdinaryBuildApplicationError::RetainedExecutionUnavailable);
    assert!(inputs.0.lock().unwrap().is_empty());
  });
}

#[test]
fn command_context_distinguishes_missing_retained_versions_from_transient_outages() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for (logical, missing_version, expected) in [
      (true, true, OrdinaryBuildApplicationError::RetainedExecutionUnavailable),
      (true, false, OrdinaryBuildApplicationError::Unavailable),
      (false, true, OrdinaryBuildApplicationError::Unavailable),
    ] {
      let (intent, admitted, profile) = retained_command_fixture(logical);
      let inputs = Arc::new(Inputs::default());
      let compiler = FactoryCommandBuildMaterializer::new(
        Arc::new(UnavailableContext { missing_version }),
        Arc::new(FactoryExecutionInputPublisher::new(
          inputs.clone(),
          Arc::new(Bytes),
          Arc::new(Clock),
        )),
        vec![profile],
        Arc::new(Clock),
      )
      .unwrap();
      let error = compiler
        .materialize(
          &intent,
          &admitted,
          FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
          at(41),
        )
        .await
        .unwrap_err();
      assert_eq!(error, expected, "logical={logical}, missing_version={missing_version}");
      assert!(inputs.0.lock().unwrap().is_empty());
    }
  });
}

struct UnavailableContext {
  missing_version: bool,
}
#[async_trait]
impl BuildExecutionContextSource for UnavailableContext {
  async fn load(
    &self,
    _: ProjectId,
    _: BuildConfigurationId,
    _: BuildConfigurationVersion,
  ) -> Result<BuildExecutionContext, BuildExecutionContextError> {
    Err(BuildExecutionContextError::Store(if self.missing_version {
      StoreError::NotFound {
        entity: EntityKind::Configuration,
      }
    } else {
      StoreError::Unavailable
    }))
  }
}

pub(crate) struct Context(pub(crate) BuildExecutionContext);
#[async_trait]
impl BuildExecutionContextSource for Context {
  async fn load(
    &self,
    project: ProjectId,
    id: BuildConfigurationId,
    version: BuildConfigurationVersion,
  ) -> Result<BuildExecutionContext, BuildExecutionContextError> {
    assert_eq!(
      (project, id, version),
      (
        self.0.configuration.project_id,
        self.0.configuration.id,
        self.0.configuration.version
      )
    );
    Ok(self.0.clone())
  }
}
#[derive(Default)]
pub(crate) struct Inputs(
  pub(crate) Mutex<Vec<PublishFactoryExecutionInputs>>,
  Mutex<BTreeMap<FactoryDigest, RetainedFactoryRoleInvocation>>,
);
#[async_trait]
impl octacity_server_store::FactoryRoleInvocationStore for Inputs {
  async fn factory_role_invocation(
    &self,
    operation: FactoryDigest,
  ) -> Result<Option<RetainedFactoryRoleInvocation>, StoreError> {
    Ok(self.1.lock().unwrap().get(&operation).cloned())
  }
  async fn retain_factory_role_invocation(
    &self,
    intent: &FlowBuildIntent,
    _: &FactoryClaimOwnership,
    invocation: RetainedFactoryRoleInvocation,
    _: Timestamp,
  ) -> Result<(), StoreError> {
    invocation.verify_intent(intent)?;
    let operation = intent.operation_id().unwrap();
    let mut retained = self.1.lock().unwrap();
    if retained.get(&operation).is_some_and(|previous| previous != &invocation) {
      return Err(StoreError::Unavailable);
    }
    retained.insert(operation, invocation);
    Ok(())
  }
}
#[async_trait]
impl FactoryExecutionInputStore for Inputs {
  async fn reserve_factory_execution_inputs(
    &self,
    request: PublishFactoryExecutionInputs,
  ) -> Result<FactoryExecutionInputDisposition, StoreError> {
    request.validate()?;
    Ok(FactoryExecutionInputDisposition::Pending)
  }
  async fn publish_factory_execution_inputs(&self, request: PublishFactoryExecutionInputs) -> Result<(), StoreError> {
    request.validate()?;
    self.0.lock().unwrap().push(request);
    Ok(())
  }
}
pub(crate) struct Bytes;
#[async_trait]
impl ArtifactBytePublisher for Bytes {
  async fn publish_compiler_input(&self, object: &ArtifactObject, bytes: Vec<u8>) -> Result<(), ArtifactStoreError> {
    self.publish_verified(object, bytes).await
  }

  async fn publish_verified(&self, _: &ArtifactObject, _: Vec<u8>) -> Result<(), ArtifactStoreError> {
    Ok(())
  }
}
struct Clock;
impl FactoryExecutionClock for Clock {
  fn now(&self) -> Result<Timestamp, ApplicationError> {
    Ok(at(41))
  }
}
fn at(n: i64) -> Timestamp {
  Timestamp::from_unix_millis(n).unwrap()
}

fn context(profile: &FactoryCommandBuildProfile, intent: &FlowBuildIntent) -> BuildExecutionContext {
  managed_context(
    &profile.build_configuration,
    &profile.pipeline_node,
    &profile.plugin,
    intent,
  )
}

#[test]
fn accepted_project_access_reaches_signed_jobs_and_current_revocation_has_no_fallback() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
    let work = crate::factory_node_test_support::fixtures::work();
    crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
    let mut permissions = serde_json::to_value(&profile.project_permissions).unwrap();
    permissions["resources"]["elapsed_millis"] = serde_json::json!(1000);
    let narrow: FactoryPermissionSet = serde_json::from_value(permissions.clone()).unwrap();
    permissions["network_hosts"] = serde_json::json!(["unused.example"]);
    permissions["secret_profiles"] = serde_json::json!(["unused-secret"]);
    permissions["tools"] = serde_json::json!([crate::factory_node_test_support::fixtures::reference("unused-tool")]);
    permissions["mounts"]
      .as_array_mut()
      .unwrap()
      .push(serde_json::json!({"root":"/private","mode":"read_write"}));
    let broader_request: FactoryPermissionSet = serde_json::from_value(permissions).unwrap();
    profile.project_permissions = narrow.clone();
    profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
    let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
    binding.build_configuration = profile.build_configuration.clone();
    binding.task_digest = profile.task_digest();
    let access = FactoryAccessProfile::publish(
      FactoryAccessProfileId::generate(),
      work.subject().project_id(),
      FactoryAccessProfileDefinition {
        name: FactoryText::new("Reviewed command").unwrap(),
        permissions: narrow.clone(),
      },
    )
    .unwrap();
    let (_, admitted, _, input, attempt) =
      crate::factory_node_test_support::fixtures::execution_fixture_with_code_scope(
        FlowNodeKind::BuildCommand,
        work,
        binding,
        broader_request,
        FlowCodeScope::Repository,
      );
    let mut retained = serde_json::to_value(admitted).unwrap();
    retained["access_profile"] = serde_json::to_value(&access).unwrap();
    let admitted: AdmittedFlow = serde_json::from_value(retained).unwrap();
    let intent = FlowBuildIntent::new(input, &admitted, attempt, Default::default(), 0).unwrap();
    let original_operation = intent.operation_id().unwrap();
    let owner = FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim());
    compile_factory_command_task(&intent, &admitted, &profile)
      .expect("the exact installed command must compile under the retained ceiling");
    profile
      .validate_installation(&context(&profile, &intent).job_spec_toolchain)
      .expect("the fixture uses a qualified command installation");
    let inputs = Arc::new(Inputs::default());
    let compiler = |profiles| {
      FactoryCommandBuildMaterializer::new(
        Arc::new(Context(context(&profile, &intent))),
        Arc::new(FactoryExecutionInputPublisher::new(
          inputs.clone(),
          Arc::new(Bytes),
          Arc::new(Clock),
        )),
        profiles,
        Arc::new(Clock),
      )
      .unwrap()
    };
    let accepted = compiler(vec![profile.clone()])
      .materialize(&intent, &admitted, owner.clone(), at(41))
      .await
      .unwrap();
    accepted.validate_fresh().unwrap();
    assert_eq!(
      accepted.jobs[0]
        .job_spec_template
        .managed_intent()
        .unwrap()
        .permissions(),
      &octacity_server_store::factory_job_permissions(&narrow).unwrap()
    );
    let publications = inputs.0.lock().unwrap().len();
    let mut revoked = profile.clone();
    revoked.local_permissions = LocalPermissionCeiling::fully_enforced(FactoryPermissionSet::deny_all());
    let mut newer = profile.clone();
    newer.identity = crate::factory_node_test_support::fixtures::reference("newer-command");
    assert!(
      compiler(vec![revoked, newer])
        .materialize(&intent, &admitted, owner, at(41))
        .await
        .is_err()
    );
    assert_eq!(
      inputs.0.lock().unwrap().len(),
      publications,
      "revocation blocks private input publication"
    );
    assert_eq!(intent.operation_id().unwrap(), original_operation);
    assert_eq!(admitted.access_profile(), Some(&access));
  });
}

#[test]
fn a_narrow_factory_node_does_not_inherit_unused_configuration_network_hosts() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
    let work = crate::factory_node_test_support::fixtures::work();
    crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
    let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
    grants["resources"]["elapsed_millis"] = serde_json::json!(1000);
    profile.project_permissions = serde_json::from_value(grants).unwrap();
    profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
    let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
    binding.build_configuration = profile.build_configuration.clone();
    binding.task_digest = profile.task_digest();
    let (_, admitted, _, input, node) = crate::factory_node_test_support::fixtures::execution_fixture_with_code_scope(
      FlowNodeKind::BuildCommand,
      work,
      binding,
      profile.project_permissions.clone(),
      FlowCodeScope::Repository,
    );
    let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
    assert_eq!(intent.permissions().network_hosts().count(), 0);
    let mut installed = context(&profile, &intent);
    installed.configuration.definition.runtime.network = ConfigurationNetworkPolicy::Restricted {
      allowed_hosts: BTreeSet::from([octacity_server_domain::NetworkHost::new("unused.example.test").unwrap()]),
    };
    let original = installed.clone();
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(installed)),
      Arc::new(FactoryExecutionInputPublisher::new(
        Arc::new(Inputs::default()),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![profile],
      Arc::new(Clock),
    )
    .unwrap();
    let accepted = compiler
      .materialize(
        &intent,
        &admitted,
        FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim()),
        at(41),
      )
      .await
      .expect("a runtime ceiling may contain hosts unused by this node");
    let policy = accepted.jobs[0].job_spec_template.placement_policy();
    let octacity_server_job::JobRuntimePolicy::Current(runtime) = policy.runtime else {
      panic!("managed runtime")
    };
    assert_eq!(runtime.network, octacity_protocol::NetworkPolicy::Disabled);
    assert_eq!(
      original
        .configuration
        .definition
        .runtime
        .network
        .allowed_hosts()
        .unwrap()
        .len(),
      1
    );
    accepted.validate_fresh().unwrap();
  });
}

#[test]
fn selected_repository_mismatch_is_rejected_before_publishing_private_command_inputs() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
    let work = crate::factory_node_test_support::fixtures::work();
    crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
    let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
    binding.build_configuration = profile.build_configuration.clone();
    binding.task_digest = profile.task_digest();
    let (_, admitted, _, input, node) = crate::factory_node_test_support::fixtures::execution_fixture_with_permissions(
      FlowNodeKind::BuildCommand,
      work,
      binding,
      None,
      profile.project_permissions.clone(),
    );
    let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
    let mut context = context(&profile, &intent);
    context.configuration.definition.repository_id = Some(RepositoryId::generate());
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context)),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![profile],
      Arc::new(Clock),
    )
    .unwrap();
    let owner = FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim());
    let result = compiler.materialize(&intent, &admitted, owner, at(41)).await;
    assert!(matches!(result, Err(OrdinaryBuildApplicationError::Invalid)));
    assert!(
      inputs.0.lock().unwrap().is_empty(),
      "reject an incompatible Build/source binding before publishing invocation documents"
    );
  });
}
#[test]
fn restores_a_legacy_static_command_intent_with_authored_execution_permissions() {
  let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
  let work = crate::factory_node_test_support::fixtures::work();
  crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
  let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
  grants["resources"]["elapsed_millis"] = serde_json::json!(900);
  let legacy_permissions: FactoryPermissionSet = serde_json::from_value(grants.clone()).unwrap();
  grants["resources"]["elapsed_millis"] = serde_json::json!(700);
  let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
  binding.build_configuration = profile.build_configuration.clone();
  binding.execution_permissions = Some(Box::new(serde_json::from_value(grants).unwrap()));
  binding.task_digest = profile.task_digest();
  let (_, admitted, _, input, node) = crate::factory_node_test_support::fixtures::execution_fixture_with_code_scope(
    FlowNodeKind::BuildCommand,
    work,
    binding,
    legacy_permissions.clone(),
    FlowCodeScope::Repository,
  );
  let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
  // The old wire format retained the authored permission and ignored the optional binding metadata.
  let mut bytes = serde_json::to_string(&intent).unwrap();
  let serialized = format!(
    "\"permissions\":{}",
    serde_json::to_string(intent.permissions()).unwrap()
  );
  let offset = bytes.rfind(&serialized).unwrap();
  bytes.replace_range(
    offset..offset + serialized.len(),
    &format!(
      "\"permissions\":{}",
      serde_json::to_string(&legacy_permissions).unwrap()
    ),
  );
  let digest = FactoryDigest::sha256("octacity.factory.flow-build-intent.v1", &[bytes.as_bytes()]);
  let restored = FlowBuildIntent::restore(bytes.as_bytes(), intent.input(), &admitted, intent.node(), digest).unwrap();
  assert_eq!(restored.permissions().resources().elapsed_millis(), 900);
}

#[test]
fn ordinary_command_signs_the_shortest_authored_or_installed_elapsed_limit() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    for (project, local, requested, expected) in [
      (700, 1600, 900, 700),
      (1600, 1600, 1300, 1000),
      (1600, 1600, 400, 400),
      (900, 400, 800, 400),
    ] {
      let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
      let work = crate::factory_node_test_support::fixtures::work();
      crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
      let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
      grants["resources"]["elapsed_millis"] = serde_json::json!(project);
      profile.project_permissions = serde_json::from_value(grants.clone()).unwrap();
      grants["resources"]["elapsed_millis"] = serde_json::json!(local);
      profile.local_permissions =
        LocalPermissionCeiling::fully_enforced(serde_json::from_value(grants.clone()).unwrap());
      let native = profile.pipeline_contract().command.unwrap();
      grants["resources"]["elapsed_millis"] = serde_json::json!(requested);
      let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
      binding.build_configuration = profile.build_configuration.clone();
      binding.execution_contract = Some(FactoryExecutionContractRef {
        identity: "installed.command".parse().unwrap(),
        major: std::num::NonZeroU16::new(1).unwrap(),
        digest: FactoryDigest::from_bytes([91; 32]),
      });
      binding.task_digest = profile.task_digest();
      let (_, admitted, _, input, node) = crate::factory_node_test_support::fixtures::execution_fixture_with_code_scope(
        FlowNodeKind::BuildCommand,
        work,
        binding,
        serde_json::from_value(grants).unwrap(),
        FlowCodeScope::Repository,
      );
      let mut pins = admitted.execution_requirements();
      pins[0].command_elapsed_limit_millis = Some(native.elapsed_limit_millis());
      let admitted = admitted.with_execution_bindings(pins).unwrap();
      let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
      assert_eq!(intent.budget().max_elapsed_millis(), 1000);
      assert_eq!(intent.permissions().resources().elapsed_millis(), expected);
      let compiler = FactoryCommandBuildMaterializer::new(
        Arc::new(Context(context(&profile, &intent))),
        Arc::new(FactoryExecutionInputPublisher::new(
          Arc::new(Inputs::default()),
          Arc::new(Bytes),
          Arc::new(Clock),
        )),
        vec![profile],
        Arc::new(Clock),
      )
      .unwrap();
      let owner = FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim());
      let accepted = compiler.materialize(&intent, &admitted, owner, at(41)).await.unwrap();
      accepted.validate_fresh().unwrap();
      let managed = accepted.jobs[0].job_spec_template.managed_intent().unwrap();
      assert_eq!(managed.permissions().resources.elapsed_millis, expected);
      let restored = FlowBuildIntent::restore(
        &serde_json::to_vec(&intent).unwrap(),
        intent.input(),
        &admitted,
        intent.node(),
        intent.operation_id().unwrap(),
      )
      .unwrap();
      assert_eq!(restored, intent);
    }
  });
}

#[test]
fn selected_code_scope_is_frozen_in_ordinary_signed_job_intent() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
    let work = crate::factory_node_test_support::fixtures::work();
    crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, &work);
    let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
    grants["resources"]["elapsed_millis"] = serde_json::json!(1000);
    profile.project_permissions = serde_json::from_value(grants).unwrap();
    profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
    let mut binding = crate::factory_node_test_support::fixtures::binding(work.subject().project_id());
    binding.build_configuration = profile.build_configuration.clone();
    binding.task_digest = profile.task_digest();
    let scope = serde_json::from_value(serde_json::json!({"kind":"selected","entries":[
      {"kind":"path","path":"docs/public"},
      {"kind":"range","path":"src/config.rs","lines":{"first_line":3,"last_line":4}}
    ]}))
    .unwrap();
    let (_, admitted, _, input, node) = crate::factory_node_test_support::fixtures::execution_fixture_with_code_scope(
      FlowNodeKind::BuildCommand,
      work,
      binding,
      profile.project_permissions.clone(),
      scope,
    );
    let intent = FlowBuildIntent::new(input, &admitted, node, Default::default(), 0).unwrap();
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context(&profile, &intent))),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![profile],
      Arc::new(Clock),
    )
    .unwrap();
    let owner = FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim());
    let accepted = compiler
      .materialize(&intent, &admitted, owner, at(41))
      .await
      .unwrap_or_else(|error| {
        panic!(
          "materialization failed: {error:?}; published {} input sets",
          inputs.0.lock().unwrap().len()
        )
      });
    accepted.validate_fresh().unwrap();
    let managed = accepted.jobs[0].job_spec_template.managed_intent().unwrap();
    let scope = managed
      .factory()
      .unwrap()
      .source_scope
      .as_ref()
      .expect("ordinary Job must carry selected visibility");
    assert_eq!(
      serde_json::to_value(&scope.selections).unwrap(),
      serde_json::json!([
        {"path":"docs/public"}, {"path":"src/config.rs","lines":{"first":3,"last":4}}
      ])
    );
    assert_eq!(
      scope.resource_digest,
      FactoryDigest::content_sha256(&serde_json::to_vec(&intent.input().task_subject().unwrap()).unwrap()).to_string()
    );
    assert!(
      accepted.jobs[0]
        .job_spec_template
        .required_factory_enforcement()
        .unwrap()
        .contains(&octacity_protocol::FactoryEnforcementCapabilityV3::SourceVisibilityV1)
    );
    for alteration in ["omitted", "broader", "foreign-resource"] {
      let mut forged = accepted.clone();
      let mut wire = serde_json::to_value(&forged.jobs[0].job_spec_template).unwrap();
      let managed = &mut wire["execution"];
      match alteration {
        "omitted" => {
          managed["factory"].as_object_mut().unwrap().remove("source_scope");
          managed["required_enforcement"].as_array_mut().unwrap().pop();
        }
        "broader" => managed["factory"]["source_scope"]["selections"] = serde_json::json!([{"path":"docs"}]),
        _ => managed["factory"]["source_scope"]["resource_digest"] = serde_json::json!("a".repeat(64)),
      }
      forged.jobs[0].job_spec_template = serde_json::from_value(wire).unwrap();
      assert!(
        forged.validate().is_err(),
        "atomic acceptance must reject {alteration} selected visibility"
      );
    }
  });
}

/// Reuses the same published ordinary configuration for independently installed adapters.
pub(crate) fn managed_context(
  configuration: &BuildConfigurationRef,
  pipeline_node: &PipelineNodeId,
  plugin: &ImmutableReference,
  intent: &FlowBuildIntent,
) -> BuildExecutionContext {
  let (mut context, _) = ordinary_context::context();
  let project = intent.input().subject().project_id();
  let repository = intent.input().exact_resource().unwrap().repository_id();
  context.repository.as_mut().unwrap().id = repository;
  context.repository.as_mut().unwrap().project_id = project;
  context.pipeline.project_id = project;
  let node = PipelineNode::new(
    pipeline_node.clone(),
    JobName::new("Independent validation").unwrap(),
    DependencyPolicy::AllSucceeded,
    vec![],
    serde_json::json!({}),
  )
  .unwrap();
  context.pipeline.dag = PublishablePipelineDag::new(vec![node], vec![], &CapabilityCatalog::new([]))
    .unwrap()
    .into_dag();
  context.configuration.id = configuration.id();
  context.configuration.version = configuration.version();
  context.configuration.project_id = project;
  let canonical = crate::factory::execution::tests::factory_job_test_support::canonical_v3_spec();
  let definition = &mut context.configuration.definition;
  definition.repository_id = Some(repository);
  definition.pipeline_id = context.pipeline.id;
  definition.pipeline_version = context.pipeline.version;
  definition.parameters = ParameterSchema {
    parameters: BTreeMap::new(),
    deny_unknown: true,
  };
  definition.secrets_profile = None;
  definition.runtime.class = RuntimeClass::Virtualization;
  definition.runtime.operating_system = canonical.runtime.target.target_platform.os;
  definition.runtime.architecture = canonical.runtime.target.target_platform.architecture;
  definition.runtime.host_platform = Some(canonical.runtime.target.host_platform);
  definition.runtime.required_guarantees = canonical.runtime.target.required_guarantees.iter().copied().collect();
  definition.runtime.immutable_image = canonical.runtime.target.immutable_image.clone();
  definition.runtime.memory_bytes = canonical.runtime.memory_bytes;
  definition.runtime.writable_disk_bytes = canonical.runtime.writable_disk_bytes;
  definition.runtime.timeout_seconds = 1;
  definition.runtime.network = ConfigurationNetworkPolicy::Disabled;
  definition.artifacts = ArtifactPolicy {
    artifact_count: 10,
    artifact_bytes: 1024,
    report_count: 10,
    report_bytes: 1024,
    single_output_bytes: 1024,
  };
  context.effective_policy.sources = vec![PolicySource {
    project_id: project,
    version: ProjectPolicyVersion::INITIAL,
  }];
  let policy = &mut context.effective_policy.policy;
  policy.repositories = BTreeSet::from([repository]);
  policy.secret_profiles.clear();
  policy.artifacts = definition.artifacts;
  policy.runtimes.insert(RuntimeClass::Virtualization);
  policy.execution_targets.insert(ProjectExecutionTarget {
    mode: octacity_protocol::ExecutionMode::Virtualization,
    host_platform: canonical.runtime.target.host_platform,
    target_platform: canonical.runtime.target.target_platform,
    required_guarantees: canonical.runtime.target.required_guarantees.into_iter().collect(),
  });
  context.job_spec_toolchain.octa = canonical.octa;
  context.job_spec_toolchain.octa.plugin_digests =
    BTreeMap::from([(plugin.identity().to_string(), plugin.digest().to_string())]);
  context
}

#[test]
fn validation_materializer_publishes_the_invocation_contract_and_signs_every_original_input_once() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
    let fixture =
      crate::factory::validation::tests::factory_protected_validation_input_source_tests::retained_validation_fixture(
        true,
        6,
        |work, binding, permissions| {
          profile.identity = binding.model_or_tool.clone();
          profile.plugin = binding.plugin.clone();
          profile.executor = binding.tool.clone();
          profile.candidate_capture_tool = Some(crate::factory_node_test_support::fixtures::reference("git.capture"));
          crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, work);
          let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
          grants["resources"]["elapsed_millis"] = serde_json::json!(1000);
          profile.project_permissions = serde_json::from_value(grants).unwrap();
          profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
          *permissions = profile.project_permissions.clone();
          binding.build_configuration = profile.build_configuration.clone();
          binding.task_digest = profile.task_digest();
        },
      )
      .await;
    let context = context(&profile, &fixture.intent);
    profile.validate_installation(&context.job_spec_toolchain).unwrap();
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context)),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![profile],
      Arc::new(Clock),
    )
    .unwrap()
    .with_candidate_context_source(fixture.candidate_source.clone())
    .with_protected_validation_input_source(fixture.source.clone());
    let owner = FactoryClaimOwnership::new(fixture.intent.node().owner().clone(), fixture.intent.node().claim());
    let before = fixture.capture_manifest_reads();
    let accepted = compiler
      .materialize(&fixture.intent, &fixture.admitted, owner, at(41))
      .await;
    let published = inputs.0.lock().unwrap();
    assert_eq!(
      published.len(),
      1,
      "one fenced publication must carry the whole command document set"
    );
    assert_eq!(
      published[0].inputs.len(),
      3,
      "the actual Job compiler must publish the independently derived invocation document"
    );
    let accepted = accepted.expect("the same complete command proof must survive ordinary Job signing");
    assert_eq!(
      fixture.capture_manifest_reads() - before,
      1,
      "the Job compiler must reuse the fenced candidate"
    );
    accepted.validate_fresh().unwrap();
    assert_eq!(accepted.jobs.len(), 1);
    let managed = accepted.jobs[0].job_spec_template.managed_intent().unwrap();
    assert_eq!(managed.protected_inputs().inputs.len(), 7);
    for original in fixture.materialized.wire_inputs(&[]).unwrap().1 {
      assert_eq!(
        managed
          .protected_inputs()
          .inputs
          .iter()
          .filter(|input| **input == original)
          .count(),
        1
      );
    }
    let test_files: Vec<_> = managed
      .protected_inputs()
      .inputs
      .iter()
      .filter(|input| input.destination.starts_with("/octacity/protected/tests/"))
      .collect();
    assert_eq!(test_files.len(), 1, "the trusted Job mounts the selected private test");
    assert!(
      fixture.intent.input().context().unwrap().entries().iter().all(|entry| {
        !matches!(entry.source(), FactoryContextReference::Artifact(artifact)
          if artifact.artifact_id().to_string() == test_files[0].artifact_id)
      }),
      "the private test file is a trusted Job input, not a Context selection"
    );
    assert!(managed.factory().unwrap().change_set_materialization.is_some());
    assert!(fixture.intent.profile().capture_deliverables.is_some());
    assert!(
      managed.factory().unwrap().change_set_capture.is_none(),
      "verification of required deliverables must not capture or modify the candidate"
    );
    assert!(managed.permissions().secret_profiles.is_empty());
  });
}

struct AdvancingClock(std::sync::atomic::AtomicI64);
impl FactoryExecutionClock for AdvancingClock {
  fn now(&self) -> Result<Timestamp, ApplicationError> {
    Ok(at(self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst)))
  }
}

#[test]
fn command_materialization_preserves_admission_time_while_rechecking_current_authority() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (_, _, mut profile) = crate::factory::commands::tests::factory_command_tests::command_fixture();
    let fixture =
      crate::factory::validation::tests::factory_protected_validation_input_source_tests::retained_validation_fixture(
        false,
        6,
        |work, binding, permissions| {
          profile.identity = binding.model_or_tool.clone();
          profile.plugin = binding.plugin.clone();
          profile.executor = binding.tool.clone();
          profile.candidate_capture_tool = Some(crate::factory_node_test_support::fixtures::reference("git.capture"));
          crate::factory::commands::tests::factory_command_output_source_tests::configure_profile(&mut profile, work);
          let mut grants = serde_json::to_value(&profile.project_permissions).unwrap();
          grants["resources"]["elapsed_millis"] = serde_json::json!(1000);
          profile.project_permissions = serde_json::from_value(grants).unwrap();
          profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
          *permissions = profile.project_permissions.clone();
          binding.build_configuration = profile.build_configuration.clone();
          binding.task_digest = profile.task_digest();
        },
      )
      .await;
    let context = context(&profile, &fixture.intent);
    let inputs = Arc::new(Inputs::default());
    let clock = Arc::new(AdvancingClock(std::sync::atomic::AtomicI64::new(42)));
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context)),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        clock.clone(),
      )),
      vec![profile],
      clock.clone(),
    )
    .unwrap()
    .with_candidate_context_source(fixture.candidate_source)
    .with_protected_validation_input_source(fixture.source);
    let owner = FactoryClaimOwnership::new(fixture.intent.node().owner().clone(), fixture.intent.node().claim());
    let prepared = compiler
      .materialize(&fixture.intent, &fixture.admitted, owner, at(41))
      .await
      .unwrap();
    assert_eq!(
      prepared.accepted_at,
      at(41),
      "ordinary admission compares the original preparation timestamp before its final fenced commit"
    );
    prepared.validate_fresh().unwrap();
    assert!(
      clock.0.load(std::sync::atomic::Ordering::SeqCst) > 43,
      "publication and final authority checks must observe the advancing clock"
    );
  });
}

#[test]
fn qualified_deployment_materializer_signs_the_exact_target_and_plan_without_builtin_authority() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let (command, candidate, approved, authority) =
      crate::factory::commands::tests::factory_deployment_command_tests::candidate_fixture("exact.environment", None)
        .await;
    let deployment = FactoryDeploymentCommandProfile::new(command.clone(), authority).unwrap();
    let context = deployment_context(&command, &candidate.intent, &approved);
    let at = candidate.intent.node().started_at();
    struct DeploymentClock(Timestamp);
    impl FactoryExecutionClock for DeploymentClock {
      fn now(&self) -> Result<Timestamp, ApplicationError> {
        Ok(self.0)
      }
    }
    let clock = Arc::new(DeploymentClock(at));
    let source = Arc::new(FactoryStoredCandidateContextSource::new(
      candidate.runs.clone(),
      candidate.source,
      command.candidate_capture_tool.clone().unwrap(),
      clock.clone(),
    ));
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::for_deployment(
      Arc::new(Context(context)),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        clock.clone(),
      )),
      vec![deployment],
      approved,
      clock,
    )
    .unwrap()
    .with_candidate_context_source(source);
    let action = compiler
      .action_input(&candidate.intent, &candidate.admitted)
      .unwrap()
      .unwrap();
    assert!(action.get("plan_digest").is_some());
    let accepted = compiler
      .materialize(
        &candidate.intent,
        &candidate.admitted,
        FactoryClaimOwnership::new(candidate.intent.node().owner().clone(), candidate.intent.node().claim()),
        at,
      )
      .await;
    let published = inputs.0.lock().unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(published[0].inputs.len(), 4);
    let accepted = accepted.expect("the qualified deployment must pass ordinary signing");
    accepted.validate_fresh().unwrap();
    let managed = accepted.jobs[0].job_spec_template.managed_intent().unwrap();
    assert_eq!(managed.protected_inputs().inputs.len(), 6);
    for path in [
      "/octacity/protected/deployment-target.json",
      "/octacity/protected/promotion-input.json",
    ] {
      assert_eq!(
        managed
          .protected_inputs()
          .inputs
          .iter()
          .filter(|input| input.destination == path)
          .count(),
        1
      );
    }
    assert_eq!(
      managed.execution().credential_profile.as_deref(),
      Some("staging-credential")
    );
    assert_eq!(managed.permissions().network_hosts, ["staging.example.test"]);
    assert!(managed.permissions().executables.is_empty());
    assert!(managed.permissions().tools.is_empty());
  });
}

/// The ordinary installed configuration used at both dispatch and retained read.
pub(crate) fn deployment_context(
  command: &FactoryCommandBuildProfile,
  intent: &FlowBuildIntent,
  approved: &JobSpecToolchainPolicy,
) -> BuildExecutionContext {
  let mut context = context(command, intent);
  context.job_spec_toolchain = approved.clone();
  context.configuration.definition.runtime.timeout_seconds =
    command.project_permissions.resources().elapsed_millis().div_ceil(1000);
  context.configuration.definition.runtime.network = ConfigurationNetworkPolicy::Restricted {
    allowed_hosts: BTreeSet::from([octacity_server_domain::NetworkHost::new("staging.example.test").unwrap()]),
  };
  context
    .effective_policy
    .policy
    .secret_profiles
    .insert(crate::SecretProfileName::new("staging-credential").unwrap());
  context
}

#[test]
fn protected_observation_cannot_dispatch_as_an_ordinary_command() {
  crate::factory::admission::tests::factory_admission_tests::run_ready(async {
    let mut wire = serde_json::to_value(crate::factory_node_test_support::probe_observation_contract()).unwrap();
    wire["requires_protected_tests"] = serde_json::json!(true);
    let contract = serde_json::from_value(wire).expect("the protected input requirement is part of the pinned command");
    let (intent, admitted, profile) =
      crate::factory::commands::tests::factory_command_tests::command_fixture_with_observation(Some(contract));
    let inputs = Arc::new(Inputs::default());
    let compiler = FactoryCommandBuildMaterializer::new(
      Arc::new(Context(context(&profile, &intent))),
      Arc::new(FactoryExecutionInputPublisher::new(
        inputs.clone(),
        Arc::new(Bytes),
        Arc::new(Clock),
      )),
      vec![profile],
      Arc::new(Clock),
    )
    .unwrap();
    let owner = FactoryClaimOwnership::new(intent.node().owner().clone(), intent.node().claim());
    assert!(
      compiler.materialize(&intent, &admitted, owner, at(41)).await.is_err(),
      "an ordinary compiler cannot dispatch the same command without the selected test set"
    );
    assert!(inputs.0.lock().unwrap().is_empty());
  });
}
