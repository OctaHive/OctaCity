//! Operator-owned file profiles reach the same qualified native installers.
use crate::runtime::*;
use octacity_server_factory::{FactoryKey, FlowNodeKind, ImmutableReference, NodeExecutionIdentity};
use std::sync::Arc;

struct Ready;

#[test]
fn installed_choice_permissions_remain_available_to_ordinary_console_authoring() {
  use octacity_server_factory::{FactoryChoiceKind, FactoryPermissionSet};
  let project = octacity_server_domain::ProjectId::generate();
  let identity = crate::runtime::factory::factory_tests::managed::reference("reviewed-ceiling", "v1");
  let mut permissions = serde_json::to_value(FactoryPermissionSet::deny_all()).unwrap();
  permissions["network_hosts"] = serde_json::json!(["api.allowed.example"]);
  let document = serde_json::json!({"version":1,"codex":[],"projects":[{
    "project_id":project,"build_configurations":[],"references":[{
      "kind":"permission_ceiling","alias":"reviewed-ceiling","reference":identity,
      "metadata":{"node_kinds":[],"signal_purposes":[],"enforcement":[],"compatible_choices":[],
        "permission_declarations":permissions}
    }]
  }]});
  let catalog = FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap())
    .expect("trusted installation retains the existing typed choice metadata");
  let metadata = catalog.projects[0]
    .1
    .choice_metadata(
      FactoryChoiceKind::PermissionCeiling,
      &FactoryKey::new("reviewed-ceiling").unwrap(),
    )
    .unwrap();
  assert_eq!(
    serde_json::to_value(metadata).unwrap()["permission_declarations"]["network_hosts"],
    serde_json::json!(["api.allowed.example"])
  );
}

#[async_trait::async_trait]
impl FactoryRuntimeReadiness for Ready {
  async fn available(&self) -> bool {
    true
  }
}

#[tokio::test]
async fn file_issue_status_action_installs_only_its_explicit_identity_and_authority() {
  let identity = crate::runtime::factory::factory_tests::managed::reference("reviewed-issue-status", "v1");
  let project = octacity_server_domain::ProjectId::generate();
  let mut document = serde_json::json!({
    "version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[]}],"codex":[],
    "issue_status_actions":[{"identity":identity,"principal":"reviewed-operator"}]
  });
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("an operator can install the ordinary Issue action without a custom Server entry point");
  let installed = installer
    .install(crate::runtime::factory::factory_tests::resources())
    .await
    .unwrap();
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::TrustedAction);
  assert_eq!(installed.executors[0].1, NodeExecutionIdentity::External(identity));
  assert!(
    FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap()).is_err(),
    "metadata-only parsing cannot silently discard an action"
  );
  document["issue_status_actions"][0]["principal"] = serde_json::json!("");
  assert!(
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(&document).unwrap(),
      &[],
    )
    .is_err(),
    "an action cannot acquire an anonymous installation owner"
  );
}

#[tokio::test]
async fn file_issue_classification_installs_an_explicit_local_writer() {
  let identity = crate::runtime::factory::factory_tests::managed::reference("reviewed-classification", "v1");
  let project = octacity_server_domain::ProjectId::generate();
  let mut document = serde_json::json!({
    "version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[]}],"codex":[],
    "issue_classification_actions":[{"identity":identity,"principal":"reviewed-operator"}]
  });
  let parse = |document: &serde_json::Value| {
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(document).unwrap(),
      &[],
    )
  };
  assert!(
    parse(&document)
      .unwrap()
      .install(crate::runtime::factory::factory_tests::resources())
      .await
      .is_err(),
    "a writer principal in the Factory catalog cannot grant itself management access"
  );
  let installed = parse(&document)
    .unwrap()
    .with_management_principal(Some("reviewed-operator"))
    .install(crate::runtime::factory::factory_tests::resources())
    .await
    .unwrap();
  assert_eq!(
    installed.outbox_dispatchers.len(),
    1,
    "an installed writer must automatically resume accepted ordinary forms on the normal stand"
  );
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::TrustedAction);
  assert_eq!(
    installed.executors[0].1,
    NodeExecutionIdentity::External(identity.clone())
  );
  document["projects"][0]["references"] = serde_json::json!([{
    "kind":"node_capability","alias":"local-classification","reference":identity,
    "metadata":{
      "node_kinds":["trusted_action"],"signal_purposes":[],"enforcement":[],"compatible_choices":[],
      "issue_classification":{"policy":"triage","size_labels":{"small":"size_small"}}
    }
  }]);
  assert!(parse(&document).is_ok());
  let writer = document["issue_classification_actions"].take();
  document.as_object_mut().unwrap().remove("issue_classification_actions");
  assert!(
    parse(&document).is_err(),
    "a Project mapping must refer to an installed local classification writer"
  );
  document["issue_classification_actions"] = writer;
  document["issue_status_actions"] = document["issue_classification_actions"].clone();
  assert!(
    parse(&document).is_err(),
    "one exact executor identity cannot name two writers"
  );
}

#[tokio::test]
async fn file_review_planning_profile_installs_its_exact_native_executor_without_io() {
  let project = octacity_server_domain::ProjectId::generate();
  let profile = crate::runtime::factory::factory_tests::review_planning_profile(project);
  let identity = ImmutableReference::new(
    FactoryKey::new("installed-review-policy").unwrap(),
    FactoryKey::new("v1").unwrap(),
    profile.digest().unwrap(),
  );
  let document = serde_json::json!({
    "version": 1,
    "projects": [{"project_id":project,"references":[],"build_configurations":[]}],
    "codex": [],
    "review_planning": [{"identity":identity,"profile":profile}],
  });
  let catalog = FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap())
    .expect("an exact installed review policy is deployable through the native file profile");
  let installed = FactoryProfileRuntimeInstaller::new(catalog, Arc::new(Ready), vec![])
    .unwrap()
    .install(crate::runtime::factory::factory_tests::resources())
    .await
    .unwrap();
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::TrustedAction);
  assert_eq!(installed.executors[0].1, NodeExecutionIdentity::External(identity));
}

#[tokio::test]
async fn file_validation_evidence_profile_installs_original_input_verification_without_io() {
  use octacity_server_application::{FactoryProtectedTestPolicy, FactoryProtectedValidationEvidenceProfile};
  use octacity_server_factory::*;
  let key = |name: &str| FactoryKey::new(name).unwrap();
  let reference = |name: &str| ImmutableReference::new(key(name), key("v1"), FactoryDigest::from_bytes([17; 32]));
  let project = octacity_server_domain::ProjectId::generate();
  let profile = FactoryProtectedValidationEvidenceProfile {
    action: key("publish-evidence"),
    ready: FlowOutcomeDefinition::new(key("verified"), FlowOutcomeKind::Success, reference("manifest-schema")),
    report: EvidenceRequirement::new(
      key("check-report"),
      EvidenceOutputKind::Report,
      reference("report-schema"),
      reference("verifier-tool"),
      reference("verifier-plugin"),
    ),
    facts: EvidenceRequirement::new(
      key("check-facts"),
      EvidenceOutputKind::Report,
      reference("facts-schema"),
      reference("verifier-tool"),
      reference("verifier-plugin"),
    ),
  };
  let identity = ImmutableReference::new(key("installed-evidence-owner"), key("v1"), profile.digest().unwrap());
  let policy = FactoryProtectedTestPolicy::new(
    ProtectedTestCoverage::new(vec![key("contract")], 4, 9000, 4).unwrap(),
    900,
  )
  .unwrap();
  let inventory = EvidenceRequirement::new(
    key("private-inventory"),
    EvidenceOutputKind::Artifact,
    reference("inventory-schema"),
    reference("capture-tool"),
    reference("capture-plugin"),
  );
  let document = serde_json::json!({
    "version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[]}],"codex":[],
    "protected_validation_evidence":[{"identity":identity,"profile":profile,"author_profile":reference("test-author-policy"),"policy":policy,"inventory":inventory,"capture_tool":reference("source-capture")}],
  });
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("file deployment retains the concrete original-input verifier until resources are supplied");
  let installed = installer
    .install(crate::runtime::factory::factory_tests::resources())
    .await
    .unwrap();
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::TrustedAction);
  assert_eq!(installed.executors[0].1, NodeExecutionIdentity::External(identity));
}

#[tokio::test]
async fn file_command_profile_installs_its_exact_native_executor_without_io() {
  let project = octacity_server_domain::ProjectId::generate();
  let profile = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
  let entry = command_entry(&profile);
  let document = serde_json::json!({"version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[{"alias":"installed-command-build","reference":profile.build_configuration}]}],"codex":[],"commands":[entry]});
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("operator command survives native file deployment");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    profile.plugin.identity().to_string(),
    profile.plugin.digest().to_string(),
  );
  let installed = installer.install(resources).await.unwrap();
  assert_eq!(installed.executors.len(), 1);
  assert!(
    installed.output_finalizer.is_none(),
    "ordinary command installation keeps its original completion path"
  );
  assert_eq!(installed.executors[0].0, FlowNodeKind::BuildCommand);
  assert_eq!(
    installed.executors[0].1,
    NodeExecutionIdentity::External(profile.executor)
  );
  assert!(
    FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap()).is_err(),
    "metadata-only parser cannot silently drop native commands"
  );
}

pub(in crate::runtime) fn command_entry(
  profile: &octacity_server_application::FactoryCommandBuildProfile,
) -> serde_json::Value {
  use octacity_server_factory::PermissionCategory;
  serde_json::json!({
    "identity":profile.identity,"plugin":profile.plugin,"executor":profile.executor,
    "build_configuration":profile.build_configuration,"pipeline_node":profile.pipeline_node,
    "program":profile.program,"input_destination":profile.input_destination,
    "parameters":profile.parameters,"project_permissions":profile.project_permissions,
    "local_permissions":{"grants":profile.local_permissions.grants(),"enforceable":PermissionCategory::ALL},
    "outputs":profile.outputs,"candidate_capture_tool":profile.candidate_capture_tool,
    "observation_contract":profile.observation_contract,
  })
}

#[test]
fn file_command_refuses_a_build_configuration_outside_its_project_choices() {
  let project = octacity_server_domain::ProjectId::generate();
  let profile = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
  let document = serde_json::json!({"version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[]}],"codex":[],"commands":[command_entry(&profile)]});
  assert!(
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(&document).unwrap(),
      &[]
    )
    .is_err(),
    "a command cannot introduce an undeclared Build Configuration into a Project installation"
  );
}

#[tokio::test]
async fn file_promotion_profile_installs_the_same_exact_approved_command_plugin() {
  use octacity_server_factory::*;
  let project = octacity_server_domain::ProjectId::generate();
  let mut profile = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
  profile.executor = profile.plugin.clone();
  profile.candidate_capture_tool = Some(profile.identity.clone());
  let output = &profile.outputs[0];
  profile.outputs = vec![EvidenceRequirement::new(
    output.kind().clone(),
    output.output_kind(),
    output.schema().clone(),
    profile.executor.clone(),
    profile.plugin.clone(),
  )];
  let document = serde_json::json!({"version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[{"alias":"installed-command-build","reference":profile.build_configuration}]}],"codex":[],"promotions":[{"identity":profile.executor,"profiles":[command_entry(&profile)]}]});
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("promotion static command is installed explicitly");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    profile.plugin.identity().to_string(),
    profile.plugin.digest().to_string(),
  );
  let installed = installer.install(resources).await.unwrap();
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::TrustedAction);
  assert_eq!(
    installed.executors[0].1,
    NodeExecutionIdentity::External(profile.executor)
  );
}

#[tokio::test]
async fn file_protected_validation_installs_one_shared_original_input_contract() {
  use octacity_server_application::FactoryProtectedTestPolicy;
  use octacity_server_factory::*;
  let project = octacity_server_domain::ProjectId::generate();
  let mut profile = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
  let key = |value: &str| FactoryKey::new(value).unwrap();
  let reference = |value: &str| ImmutableReference::new(key(value), key("v1"), FactoryDigest::from_bytes([8; 32]));
  let report = profile.outputs[0].clone();
  let facts = EvidenceRequirement::new(
    key("qualification-facts"),
    EvidenceOutputKind::Report,
    reference("facts-schema"),
    profile.executor.clone(),
    profile.plugin.clone(),
  );
  profile.outputs.push(facts.clone());
  profile.candidate_capture_tool = Some(reference("source-capture"));
  let mut permissions = serde_json::to_value(&profile.project_permissions).unwrap();
  permissions["outputs"]["kinds"] = serde_json::json!([report.kind(), facts.kind()]);
  permissions["outputs"]["max_report_count"] = serde_json::json!(2);
  profile.project_permissions = serde_json::from_value(permissions).unwrap();
  profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
  let policy = FactoryProtectedTestPolicy::new(
    ProtectedTestCoverage::new(vec![key("contract")], 4, 9000, 8).unwrap(),
    900,
  )
  .unwrap();
  let inventory = EvidenceRequirement::new(
    key("private-inventory"),
    EvidenceOutputKind::Artifact,
    reference("inventory-schema"),
    reference("capture-tool"),
    reference("capture-plugin"),
  );
  let document = serde_json::json!({"version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[{"alias":"installed-command-build","reference":profile.build_configuration}]}],"codex":[],"protected_validation":[{"profiles":[command_entry(&profile)],"inputs":{"author_profile":reference("private-author"),"policy":policy,"inventory":inventory,"capture_tool":profile.candidate_capture_tool},"report":report,"facts":facts}]});
  let mut compact = document.clone();
  compact["protected_validation_programs"] = serde_json::json!([profile.program]);
  compact["protected_validation"][0]["profiles"][0]["program"] = serde_json::json!(0);
  let parse = |value: &serde_json::Value| {
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(value).unwrap(),
      &[],
    )
  };
  for value in [document, compact.clone()] {
    let installer = parse(&value).expect("inline and shared programs must preserve the installed verifier");
    let mut resources = crate::runtime::factory::factory_tests::resources();
    resources.toolchain.octa.plugin_digests.insert(
      profile.plugin.identity().to_string(),
      profile.plugin.digest().to_string(),
    );
    let installed = installer.install(resources).await.unwrap();
    assert_eq!(installed.executors.len(), 1);
    assert_eq!(installed.executors[0].0, FlowNodeKind::BuildCommand);
    assert_eq!(
      installed.executors[0].1,
      NodeExecutionIdentity::External(profile.executor.clone())
    );
  }
  compact["protected_validation"][0]["profiles"][0]["program"] = serde_json::json!(1);
  assert!(
    parse(&compact).is_err(),
    "a missing shared program cannot bind a verifier"
  );
}

#[tokio::test]
async fn file_author_policy_installs_its_exact_reasoning_binding_and_rejects_unpinned_changes() {
  let project = octacity_server_domain::ProjectId::generate();
  let profile = crate::runtime::factory::factory_command_runtime_tests::author_profile(project);
  let policy = octacity_server_application::FactoryProtectedTestAuthoringPolicy::new(
    profile.policy().clone(),
    profile.inventory().clone(),
    profile.files().to_vec(),
  )
  .unwrap();
  let mut document = serde_json::json!({"version":1,"projects":[{"project_id":project,"references":[],"build_configurations":[{"alias":"author-build","reference":profile.command().build_configuration}]}],"codex":[],"protected_test_authors":[{"command":command_entry(profile.command()),"policy":policy}]});
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("the exact installed author policy must survive file deployment");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    profile.command().plugin.identity().to_string(),
    profile.command().plugin.digest().to_string(),
  );
  let installed = installer.install(resources).await.unwrap();
  assert!(
    installed.output_finalizer.is_some(),
    "the native author must finalize actual file IDs before Job success"
  );
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::Reasoning);
  assert_eq!(
    installed.executors[0].1,
    NodeExecutionIdentity::External(profile.command().executor.clone())
  );
  assert!(
    FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap()).is_err(),
    "metadata-only installation must not discard required author actors"
  );
  document["protected_test_authors"][0]["policy"]["files"][0]["path"] = serde_json::json!("substituted.rs");
  assert!(
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(&document).unwrap(),
      &[]
    )
    .is_err(),
    "file policy changes require an independently repinned command identity"
  );
}

#[tokio::test]
async fn file_deployment_authority_recomputes_the_policy_pin_before_native_installation() {
  let project = octacity_server_domain::ProjectId::generate();
  let deployment = crate::runtime::factory::factory_command_runtime_tests::deployment_profile(project);
  let command = deployment.command();
  let authority = deployment.authority();
  let document = serde_json::json!({"version":1,
  "projects":[{"project_id":project,"references":[],"build_configurations":[{"alias":"bounded-deployment","reference":command.build_configuration}]}],"codex":[],
  "promotions":[{"identity":command.executor,"profiles":[command_entry(command)],"deployment_authority":{
    "identity":authority.reference().identity(),"version":authority.reference().version(),"environment":authority.environment(),
    "endpoint":authority.endpoint(),"credential_profile":authority.credential_profile()
  }}]});
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("the explicit deployment authority must install through the existing promotion entry");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    command.plugin.identity().to_string(),
    command.plugin.digest().to_string(),
  );
  let installed = installer.install(resources).await.unwrap();
  assert_eq!(installed.executors.len(), 1);
  assert_eq!(installed.executors[0].0, FlowNodeKind::TrustedAction);
  assert_eq!(
    installed.executors[0].1,
    NodeExecutionIdentity::External(command.executor.clone())
  );
  assert!(
    FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap()).is_err(),
    "a metadata catalog must not silently discard a required deployment adapter"
  );
  for (field, value) in [
    ("endpoint", serde_json::json!("http://substituted.example.test/deploy")),
    ("credential_profile", serde_json::json!("other-credential")),
    (
      "environment",
      serde_json::json!({"identity":"other.environment","version":"v1","digest":authority.environment().digest()}),
    ),
  ] {
    let mut substituted = document.clone();
    substituted["promotions"][0]["deployment_authority"][field] = value;
    assert!(
      crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
        &serde_json::to_vec(&substituted).unwrap(),
        &[]
      )
      .is_err(),
      "changing installed authority must require an explicit command identity/task repin"
    );
  }
}

#[test]
fn file_role_profile_declarations_extend_existing_project_choices_without_installing_an_executor() {
  use octacity_server_factory::*;
  let project = octacity_server_domain::ProjectId::generate();
  let definition = octacity_server_store::testing::role_profile_contract_definition(project);
  let alias = FactoryKey::new("runtime-profile").unwrap();
  let parameters = FlowDataSchema::new(
    FactoryKey::new("parameters").unwrap(),
    FactoryKey::new("v1").unwrap(),
    FlowValueSchema::Object {
      fields: Default::default(),
    },
  )
  .unwrap();
  let document = serde_json::json!({"version":1,"codex":[],"projects":[{
    "project_id":project,
    "references":[{"kind":"node_capability","alias":alias,"reference":definition.toolchain.executable}],
    "build_configurations":[{"alias":"build","reference":definition.build_configuration}],
    "role_profiles":{"runtime-profile":{"ceiling":definition,"parameters":parameters,"public_environment":{},"enforcement":PermissionCategory::ALL}}
  }]});
  let catalog = FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&document).unwrap()).unwrap();
  assert_eq!(catalog.projects[0].1.role_profile_capabilities().len(), 1);
  assert_eq!(
    catalog.projects[0].1.role_profile_capabilities()[&alias].ceiling,
    definition
  );
  assert!(catalog.codex.is_empty());
  assert!(catalog.executors.is_empty());
  let mut foreign = document.clone();
  foreign["projects"][0]["role_profiles"]["runtime-profile"]["ceiling"]["build_configuration"]["project_id"] =
    serde_json::to_value(octacity_server_domain::ProjectId::generate()).unwrap();
  assert!(FactoryRuntimeProfileCatalog::parse_json(&serde_json::to_vec(&foreign).unwrap()).is_err());
}

#[tokio::test]
async fn file_installs_a_protected_observation_on_the_work_base() {
  use octacity_server_factory::{EvidenceOutputKind, EvidenceRequirement, FlowDataSchema, FlowValueSchema};
  let reference = |name| crate::runtime::factory::factory_tests::managed::reference(name, "v1");
  let project = octacity_server_domain::ProjectId::generate();
  let mut profile = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
  let author = crate::runtime::factory::factory_command_runtime_tests::author_profile(project);
  let observation = octacity_server_application::FactoryCommandObservationContract {
    report_version: Default::default(),
    environment: reference("installed-baseline-environment"),
    criterion: reference("expected-baseline-failure"),
    observations: FlowDataSchema::new(
      FactoryKey::new("baseline-observations").unwrap(),
      FactoryKey::new("v1").unwrap(),
      FlowValueSchema::Boolean,
    )
    .unwrap(),
    completion: serde_json::from_value(serde_json::json!({"operation":"exists","operand":{"source":"path","path":""}}))
      .unwrap(),
    symptom: serde_json::from_value(serde_json::json!({
      "operation":"compare","left":{"source":"path","path":""},"comparison":"equal",
      "right":{"source":"literal","value":true}
    }))
    .unwrap(),
    requires_protected_tests: true,
    stop_on_indeterminate: false,
  };
  let schema = observation.report_schema().unwrap();
  let report = EvidenceRequirement::new(
    profile.outputs[0].kind().clone(),
    EvidenceOutputKind::Report,
    schema.reference().clone(),
    profile.executor.clone(),
    profile.plugin.clone(),
  );
  let ordinary = command_entry(&profile);
  profile.outputs = vec![report.clone()];
  profile.observation_contract = Some(observation);
  let mut document = serde_json::json!({
    "version":1,"projects":[{"project_id":project,"references":[],
      "build_configurations":[{"alias":"baseline-build","reference":profile.build_configuration}]}],
    "codex":[],"commands":[ordinary],"protected_validation":[{"profiles":[command_entry(&profile)],
      "inputs":{"author_profile":author.command().identity,"policy":author.policy(),"inventory":author.inventory()},
      "report":report}]
  });
  let parse = |value: &serde_json::Value| {
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(value).unwrap(),
      &[],
    )
  };
  assert!(parse(&document).is_err(), "baseline needs its installed author");
  document["projects"][0]["build_configurations"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!({
      "alias":"author-build","reference":author.command().build_configuration,
    }));
  let mut author_policy = serde_json::to_value(
    octacity_server_application::FactoryProtectedTestAuthoringPolicy::new(
      author.policy().clone(),
      author.inventory().clone(),
      author.files().to_vec(),
    )
    .unwrap(),
  )
  .unwrap();
  document["protected_test_authors"] = serde_json::json!([{
    "command":command_entry(author.command()),"policy":author_policy,
  }]);
  assert!(
    parse(&document).is_err(),
    "the baseline's exact author must retain a private transcript"
  );
  author_policy["transcript"] = serde_json::json!("private.transcript");
  let policy: octacity_server_application::FactoryProtectedTestAuthoringPolicy =
    serde_json::from_value(author_policy.clone()).unwrap();
  let mut author_command = author.command().clone();
  author_command.identity = ImmutableReference::new(
    author_command.identity.identity().clone(),
    author_command.identity.version().clone(),
    policy.digest().unwrap(),
  );
  let mut grants = serde_json::to_value(&author_command.project_permissions).unwrap();
  grants["outputs"]["kinds"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!("private.transcript"));
  grants["outputs"]["max_artifact_count"] = serde_json::json!(3);
  author_command.project_permissions = serde_json::from_value(grants).unwrap();
  author_command.local_permissions =
    octacity_server_factory::LocalPermissionCeiling::fully_enforced(author_command.project_permissions.clone());
  document["protected_test_authors"][0] = serde_json::json!({
    "command":command_entry(&author_command),"policy":author_policy,
  });
  document["protected_validation"][0]["inputs"]["author_profile"] = serde_json::json!(author_command.identity);
  let installer = parse(&document).expect("an exact protected observation is installable without a candidate");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    profile.plugin.identity().to_string(),
    profile.plugin.digest().to_string(),
  );
  let installed = installer.install(resources).await.unwrap();
  let commands = installed
    .executors
    .iter()
    .filter(|binding| binding.0 == FlowNodeKind::BuildCommand)
    .collect::<Vec<_>>();
  assert_eq!(commands.len(), 1, "one executor must serve both exact command profiles");
  assert_eq!(commands[0].1, NodeExecutionIdentity::External(profile.executor));
  let mut tester = crate::runtime::factory::factory_tests::qualified_codex_profile();
  tester.build_configuration = author_command.build_configuration.clone();
  let mut grants = serde_json::to_value(&tester.project_permissions).unwrap();
  grants["outputs"]["kinds"] = serde_json::json!([
    "codex-run-result",
    "codex-run-provenance",
    "codex-run-trace",
    "hidden.contract",
    "private.inventory",
    "protected_handoff"
  ]);
  grants["outputs"]["max_artifact_count"] = serde_json::json!(4);
  grants["outputs"]["max_report_count"] = serde_json::json!(2);
  tester.project_permissions = serde_json::from_value(grants).unwrap();
  tester.local_permissions =
    octacity_server_factory::LocalPermissionCeiling::fully_enforced(tester.project_permissions.clone());
  let mut codex = crate::runtime::factory::factory_tests::codex_catalog_document(&tester)["codex"].clone();
  author_policy["inventory"]["tool"] = serde_json::json!(tester.toolchain.executable);
  author_policy["inventory"]["plugin"] = serde_json::json!(tester.toolchain.plugin);
  author_policy["transcript"] = serde_json::json!("codex-run-trace");
  codex[0]["protected_tests"] = author_policy.clone();
  let mut generated = document.clone();
  generated["protected_test_authors"] = serde_json::json!([]);
  generated["codex"] = codex;
  generated["protected_validation"][0]["inputs"]["author_profile"] = serde_json::json!(tester.toolchain.model);
  generated["protected_validation"][0]["inputs"]["inventory"] = author_policy["inventory"].clone();
  let installer = parse(&generated).expect("a native Tester can author the exact inputs of the baseline");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  for pin in [&profile.plugin, &tester.toolchain.plugin] {
    resources
      .toolchain
      .octa
      .plugin_digests
      .insert(pin.identity().to_string(), pin.digest().to_string());
  }
  assert!(installer.install(resources).await.unwrap().output_finalizer.is_some());
  generated["codex"][0]["protected_tests"]["transcript"] = serde_json::Value::Null;
  assert!(
    parse(&generated).is_err(),
    "the baseline cannot select a Tester without its private transcript"
  );
  document["protected_validation"][0]["profiles"][0]
    .as_object_mut()
    .unwrap()
    .remove("observation_contract");
  assert!(
    parse(&document).is_err(),
    "an unqualified command must not obtain protected files"
  );
}

#[cfg(unix)]
#[tokio::test]
async fn repository_verifier_reinstallation_preserves_owners_and_resolves_authoring() {
  use octacity_server_application::{
    AuthorizedQueryHandler, FactoryRoleProfileHandlers, GetFactoryAuthoringCapabilitiesQuery, ManagementRequestContext,
    ManagementRequestId, TrustedNetworkManagementPolicy,
  };
  use octacity_server_store::{FactoryConfigurationAvailability, testing::InMemoryFactoryConfigurationStore};
  use std::{
    collections::BTreeMap,
    io::Write,
    process::{Command, Stdio},
  };
  let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools");
  let mut child = Command::new("python3")
    .arg("-B")
    .arg("-c")
    .arg(
      r#"
import json, sys
from pathlib import Path
from unittest.mock import patch

tools = Path(sys.argv[1])
sys.path[:0] = [str(tools), str(tools / "tests")]
from test_factory_delivery_setup import (
    FactoryDeliverySetupTests, add_second_repository_verifier, occupy_repository_verifier_alias,
    repository_verifier_installation, repository_verifier_with_prior_owner,
)
from factory_stand_policy import load_delivery_check_plan
import factory_delivery_setup as delivery

schemas = json.load(sys.stdin)
plan = load_delivery_check_plan()

def server_document(catalog, identity):
    profile, = catalog["protected_validation"][-1]["profiles"]
    plugins = profile["project_permissions"]["plugins"]
    catalog = delivery.current_runtime_catalog(catalog, plugins)
    declarations = {key: [{**row, "input": schemas["command_parameters"]} for row in catalog.get(key, [])
                         if row["identity"] == identity]
                    for key in ("execution_contracts", "retained_execution_contracts")}
    matching = declarations["execution_contracts"] + declarations["retained_execution_contracts"]
    tools = [row["tool"] for row in matching]
    commands = [profile for group in catalog["protected_validation"] for profile in group["profiles"]
                if profile["executor"] in tools]
    project, = catalog["projects"]
    required = plugins + [row[key] for row in matching for key in ("tool", "plugin", "model_or_tool")]
    references = [row for row in project["references"] if row["reference"] in required]
    for row in references:
        if (row.get("metadata") or {}).get("command_output"):
            row["metadata"]["command_output"] = schemas["repository_check_report"]
    project = {"project_id": project["project_id"], "references": references,
               "build_configurations": [{"alias": "verifier", "reference": profile["build_configuration"]}]}
    return {"version": 1, "projects": [project], "codex": [], "commands": commands, **declarations}

fixtures = FactoryDeliverySetupTests()
fixtures.setUp()
try:
    active, _, install, prior = repository_verifier_with_prior_owner(plan, historical=False)
    install(plan)
    runner = delivery._verification_runner_source() + "\n// Revised runner fixture"
    with patch.object(delivery, "_verification_runner_source", return_value=runner):
        install(plan)
    upgraded = server_document(active, prior["identity"])

    historical, _, install, prior = repository_verifier_with_prior_owner(plan, historical=True)
    install(plan)
    restored = server_document(historical, prior["identity"])

    competing, _, install = repository_verifier_installation()
    install(plan)
    _, other = add_second_repository_verifier(competing)
    ambiguous = server_document(competing, other["identity"])
    install(plan)
    reconciled = server_document(competing, other["identity"])

    documents = {"upgrade": upgraded, "history": restored, "ambiguous": ambiguous, "reconciled": reconciled}
    for location, historical in (("current", False), ("historical", True)):
        changed, _, install, prior = repository_verifier_with_prior_owner(plan, historical=historical, same_major=True)
        if not historical:
            documents["prior-policy"] = server_document(changed, prior["identity"])
        install(plan)
        documents[location + "-policy"] = server_document(changed, prior["identity"])

    manual, project, install = repository_verifier_installation()
    install(plan)
    prior, _ = occupy_repository_verifier_alias(manual, project, "tool")
    install(plan)
    documents["manual"] = server_document(manual, prior["identity"])
    json.dump(documents, sys.stdout)
finally:
    fixtures.doCleanups()
"#,
    )
    .arg(tools)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .spawn()
    .unwrap();
  let schemas = octacity_server_application::delivery_installation_schemas().unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(&serde_json::to_vec(&schemas).unwrap())
    .unwrap();
  let result = child.wait_with_output().unwrap();
  assert!(result.status.success());
  let documents: BTreeMap<String, serde_json::Value> = serde_json::from_slice(&result.stdout).unwrap();
  async fn load_choices(
    scenario: &str,
    document: &serde_json::Value,
  ) -> (
    octacity_server_domain::ProjectId,
    octacity_server_factory::FactoryConfigurationChoices,
  ) {
    let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(document).unwrap(),
      &[],
    )
    .unwrap_or_else(|error| panic!("{scenario}: Server rejected catalog: {error:?}"));
    let mut resources = crate::runtime::factory::factory_tests::resources();
    resources.toolchain.octa.plugin_digests = document["commands"][0]["project_permissions"]["plugins"]
      .as_array()
      .unwrap()
      .iter()
      .map(|plugin| {
        (
          plugin["identity"].as_str().unwrap().to_owned(),
          plugin["digest"].as_str().unwrap().to_owned(),
        )
      })
      .collect();
    let loaded = installer.install(resources).await.unwrap();
    let project = serde_json::from_value(document["projects"][0]["project_id"].clone()).unwrap();
    let FactoryConfigurationAvailability::Available(choices) = loaded.capabilities.availability(project).await.unwrap()
    else {
      panic!("{scenario}: missing installed Project choices");
    };
    (project, choices)
  }
  let (_, before) = load_choices("prior-policy", &documents["prior-policy"]).await;
  let original = &before.build_pipeline_contracts()[0];
  let prior_contract = original.execution_contract.as_ref().unwrap().reference();
  for (scenario, expected_current, expected_retained) in [
    ("upgrade", vec![1, 2], vec![None]),
    ("history", vec![1], vec![Some(2)]),
    ("ambiguous", vec![1, 1], vec![]),
    ("reconciled", vec![1], vec![Some(1)]),
    ("current-policy", vec![1], vec![Some(1)]),
    ("historical-policy", vec![1], vec![Some(1)]),
    ("manual", vec![1], vec![Some(1)]),
  ] {
    let (project, choices) = load_choices(scenario, &documents[scenario]).await;
    if matches!(scenario, "current-policy" | "historical-policy") {
      let restored = choices
        .execution_implementations(prior_contract)
        .next()
        .expect("Flow's exact logical pin");
      assert_eq!(restored.selection(), original.selection(), "{scenario}");
      assert!(choices.execution_is_retained(restored), "{scenario}");
    }
    let mut retained: Vec<_> = choices
      .build_pipeline_contracts()
      .iter()
      .filter(|native| choices.execution_is_retained(native))
      .map(|native| {
        native
          .execution_contract
          .as_ref()
          .map(|contract| contract.reference().major.get())
      })
      .collect();
    retained.sort_unstable();
    // A compatible rebuild can keep the same logical digest on its new command.
    // The old exact implementation then remains installed without another declaration.
    assert_eq!(retained, expected_retained, "{scenario}: retained contracts");
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, choices).unwrap();
    let policy = Arc::new(TrustedNetworkManagementPolicy);
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let capabilities = AuthorizedQueryHandler::new(
      policy.clone(),
      Arc::new(FactoryRoleProfileHandlers::with_policy(store, policy)),
    )
    .handle_query(&context, GetFactoryAuthoringCapabilitiesQuery { project_id: project })
    .await
    .unwrap();
    let mut current: Vec<_> = capabilities
      .commands
      .iter()
      .filter_map(|command| command.execution.execution_contract.as_ref())
      .map(|contract| contract.major.get())
      .collect();
    current.sort_unstable();
    assert_eq!(current, expected_current, "{scenario}: choices for publication");
  }
}

#[tokio::test]
async fn file_installation_advertises_one_current_contract_and_retains_both_native_builds() {
  use octacity_server_factory::*;
  use octacity_server_store::FactoryConfigurationAvailability;
  let project = octacity_server_domain::ProjectId::generate();
  let old = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
  let mut current = old.clone();
  current.build_configuration = BuildConfigurationRef::new(
    octacity_server_domain::BuildConfigurationId::generate(),
    octacity_server_domain::BuildConfigurationVersion::INITIAL,
    project,
    FactoryDigest::from_bytes([91; 32]),
  );
  current.executor = ImmutableReference::new(
    old.executor.identity().clone(),
    "v2".parse().unwrap(),
    FactoryDigest::from_bytes([92; 32]),
  );
  current.outputs = current
    .outputs
    .iter()
    .map(|output| {
      EvidenceRequirement::new(
        output.kind().clone(),
        output.output_kind(),
        output.schema().clone(),
        current.executor.clone(),
        output.plugin().clone(),
      )
    })
    .collect();
  let input = FlowDataSchema::new(
    "command-input".parse().unwrap(),
    "v1".parse().unwrap(),
    FlowValueSchema::Object {
      fields: Default::default(),
    },
  )
  .unwrap();
  let definition = FactoryExecutionContractDefinition {
    input,
    outputs: old.outputs.clone(),
    capabilities: vec![old.plugin.clone()],
    permissions: old.project_permissions.clone(),
  };
  let references = [&old.executor, &current.executor, &old.plugin, &old.identity].into_iter().enumerate()
    .map(|(i, reference)| serde_json::json!({"kind":"node_capability","alias":format!("native-{i}"),"reference":reference}))
    .collect::<Vec<_>>();
  let document = serde_json::json!({"version":1,"codex":[],"projects":[{"project_id":project,
    "references":references,"build_configurations":[{"alias":"old","reference":old.build_configuration},
      {"alias":"current","reference":current.build_configuration}]}],
    "commands":[command_entry(&old),command_entry(&current)],
    "execution_contracts":[{"identity":"installed-check","major":1,"input":definition.input,
      "capabilities":definition.capabilities,
      "build_configuration":current.build_configuration,"tool":current.executor,"plugin":current.plugin,"model_or_tool":current.identity}]});
  let mut initial = document.clone();
  initial["execution_contracts"][0]["build_configuration"] = serde_json::to_value(&old.build_configuration).unwrap();
  initial["execution_contracts"][0]["tool"] = serde_json::to_value(&old.executor).unwrap();
  let parse = |value: &serde_json::Value| {
    crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(value).unwrap(),
      &[],
    )
  };
  let mut first_resources = crate::runtime::factory::factory_tests::resources();
  first_resources
    .toolchain
    .octa
    .plugin_digests
    .insert(old.plugin.identity().to_string(), old.plugin.digest().to_string());
  let first = parse(&initial).unwrap().install(first_resources).await.unwrap();
  let FactoryConfigurationAvailability::Available(first_choices) =
    first.capabilities.availability(project).await.unwrap()
  else {
    panic!("initial installation")
  };
  let logical = first_choices
    .build_pipeline_contracts()
    .iter()
    .find_map(|native| native.execution_contract.as_ref())
    .unwrap();
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .expect("the existing installation owner accepts a logical declaration");
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    current.plugin.identity().to_string(),
    current.plugin.digest().to_string(),
  );
  let installed = installer.install(resources).await.unwrap();
  let FactoryConfigurationAvailability::Available(choices) =
    installed.capabilities.availability(project).await.unwrap()
  else {
    panic!("installed Project")
  };
  let implementations = choices
    .execution_implementations(logical.reference())
    .collect::<Vec<_>>();
  assert_eq!(
    implementations.len(),
    1,
    "retaining A must not make current resolution ambiguous"
  );
  assert_eq!(implementations[0].build_configuration, current.build_configuration);
  assert!(
    choices
      .build_pipeline_contracts()
      .iter()
      .any(|c| c.build_configuration == old.build_configuration),
    "the old native Build remains installed for already admitted Run pins"
  );
  assert_eq!(
    installed.executors.len(),
    2,
    "retain both physical executable revisions for old and new Runs"
  );
  let mut upgraded = document.clone();
  let prior = initial["execution_contracts"][0].clone();
  upgraded["retained_execution_contracts"] = serde_json::json!([prior.clone()]);
  upgraded["retained_execution_implementations"] = serde_json::json!([{
    "build_configuration": old.build_configuration, "tool": old.executor,
    "plugin": old.plugin, "model_or_tool": old.identity
  }]);
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    current.plugin.identity().to_string(),
    current.plugin.digest().to_string(),
  );
  // A compatible rebuild keeps one logical selection, even with old native history.
  let compatible = parse(&upgraded).unwrap().install(resources).await.unwrap();
  let FactoryConfigurationAvailability::Available(choices) =
    compatible.capabilities.availability(project).await.unwrap()
  else {
    panic!("installed compatible Project")
  };
  let available: Vec<_> = choices.execution_implementations(logical.reference()).collect();
  assert_eq!(available.len(), 1);
  assert_eq!(available[0].build_configuration, current.build_configuration);

  // An incompatible policy change must still resolve the published old digest.
  upgraded["execution_contracts"][0]["capabilities"] = serde_json::json!([current.executor]);
  let mut resources = crate::runtime::factory::factory_tests::resources();
  resources.toolchain.octa.plugin_digests.insert(
    current.plugin.identity().to_string(),
    current.plugin.digest().to_string(),
  );
  let installed = parse(&upgraded).unwrap().install(resources).await.unwrap();
  let FactoryConfigurationAvailability::Available(choices) =
    installed.capabilities.availability(project).await.unwrap()
  else {
    panic!("installed upgraded Project")
  };
  let available: Vec<_> = choices.execution_implementations(logical.reference()).collect();
  assert_eq!(available.len(), 1);
  assert_eq!(available[0].build_configuration, old.build_configuration);
  assert!(
    choices.execution_is_retained(available[0]),
    "historical bindings are not offered for new authoring"
  );
  let mut duplicate = document.clone();
  let current = duplicate["execution_contracts"][0].clone();
  duplicate["execution_contracts"].as_array_mut().unwrap().push(current);
  assert!(
    parse(&duplicate).is_err(),
    "offline installation preflight must reject ambiguous current declarations"
  );
}

#[tokio::test]
async fn standard_installer_timeout_update_hides_retained_commands_in_public_discovery() {
  use octacity_server_application::*;
  use octacity_server_factory::*;
  use octacity_server_store::testing::InMemoryFactoryConfigurationStore;
  let pin = crate::runtime::factory::factory_tests::managed::reference("observation", "v1");
  let mut contract: FactoryCommandObservationContract = serde_json::from_value(serde_json::json!({
    "environment":pin,"criterion":pin,"requires_protected_tests":true,
    "observations":FlowDataSchema::new("observation".parse().unwrap(),"v1".parse().unwrap(),
      FlowValueSchema::Object { fields: [("failed".parse().unwrap(),FlowFieldSchema::required(FlowValueSchema::Boolean))].into() }).unwrap(),
    "completion":{"operation":"exists","operand":{"source":"path","path":"/failed"}},
    "symptom":{"operation":"compare","left":{"source":"path","path":"/failed"},
      "comparison":"equal","right":{"source":"literal","value":true}}
  })).unwrap();
  // The packaged schema service is the external seam. Supply its actual Rust-derived pin.
  contract.report_version = FactoryCommandObservationReportVersion::V3;
  let plain = contract.report_schema().unwrap().reference().clone();
  contract.report_version = FactoryCommandObservationReportVersion::V4;
  let ui = contract.report_schema().unwrap().reference().clone();
  let schemas = serde_json::json!({"v3": plain, "v4": ui});
  let verifier_identities = [
    "delivery-baseline-isolated-v2-tester-assertions",
    "delivery-baseline-isolated-v2-ui-tester-assertions",
    "delivery-candidate-diagnostics-isolated-v2-tester-assertions",
    "delivery-candidate-diagnostics-isolated-v2-ui-tester-assertions",
    "delivery-candidate-isolated-v2-tester-assertions",
    "delivery-candidate-isolated-v2-ui-tester-assertions",
  ];
  for current_qualified in [true, false] {
    let program = format!(
      "current_qualified={}\n{}",
      if current_qualified { "True" } else { "False" },
      r#"
project=c['projects'][0]
worker=copy.deepcopy(c['codex'][0])
worker['build_configuration']=r['code']
author=next(row for row in c['codex'] if row.get('protected_tests'))
plugins=[worker['toolchain']['plugin'],_reference('shell')]
setup.resolve_observation_schemas=lambda contracts: [r['observation_schema'][contract['report_version']] for contract in contracts]
policy=json.loads(setup.POLICY.read_text())
for ui in (False,True):
    for elapsed in (100000,80000):
        worker['project_permissions']['resources']['elapsed_millis']=elapsed
        selected=plugins if current_qualified or elapsed==100000 else [plugins[0],_reference('shell','v2')]
        setup.install_test_commands(c,project,worker,selected,_reference('git'),None,author=author,ui_environment=ui,
            stand_policy={**policy,'ui_verification_timeout_millis':elapsed},precise_candidate=True)
# A separately installed exact Build sharing the old tool/policy is still an ordinary choice.
independent=copy.deepcopy(c['protected_validation'][0])
independent['profiles'][0]['build_configuration']=r['scoped']
c['protected_validation'].append(independent)
if not current_qualified:
    c=setup.current_runtime_catalog(c,plugins)
json.dump(c,sys.stdout)
"#
    );
    let (project, bytes) = standard_installer_catalog(&program, Some(schemas.clone()));
    let document: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
    let independent = &document["protected_validation"].as_array().unwrap().last().unwrap()["profiles"][0];
    let independent_build: BuildConfigurationRef =
      serde_json::from_value(independent["build_configuration"].clone()).unwrap();
    let independent_tool: ImmutableReference = serde_json::from_value(independent["executor"].clone()).unwrap();
    let installer =
      crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(&bytes, &[]).unwrap();
    let mut resources = crate::runtime::factory::factory_tests::resources();
    let shell: ImmutableReference = serde_json::from_value(independent["plugin"].clone()).unwrap();
    resources
      .toolchain
      .octa
      .plugin_digests
      .insert(shell.identity().to_string(), shell.digest().to_string());
    let installed = installer.install(resources).await.unwrap();
    let octacity_server_store::FactoryConfigurationAvailability::Available(choices) =
      installed.capabilities.availability(project).await.unwrap()
    else {
      panic!("installed Project")
    };
    assert_eq!(
      choices
        .build_pipeline_contracts()
        .iter()
        .filter(|native| native.command.is_some())
        .count(),
      if current_qualified { 13 } else { 7 },
      "retained commands and the independent exact Build remain installed"
    );
    let mut retained = choices
      .build_pipeline_contracts()
      .iter()
      .filter(|native| choices.execution_is_retained(native))
      .filter_map(|native| {
        native
          .execution_contract
          .as_ref()
          .map(FactoryExecutionContract::reference)
      })
      .collect::<Vec<_>>();
    retained.sort_unstable_by_key(|contract| contract.identity.as_str());
    assert_eq!(
      retained
        .iter()
        .map(|contract| contract.identity.as_str())
        .collect::<Vec<_>>(),
      verifier_identities,
      "old ordinary and UI verifier contracts remain available for previously published Flows"
    );
    for contract in retained {
      assert_eq!(choices.execution_implementations(contract).count(), 1);
    }
    let store = Arc::new(InMemoryFactoryConfigurationStore::new());
    store.seed_project(project).unwrap();
    store.enable_project(project, choices).unwrap();
    let queries = AuthorizedQueryHandler::new(
      Arc::new(TrustedNetworkManagementPolicy),
      Arc::new(FactoryRoleProfileHandlers::new(store)),
    );
    let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
    let result = queries
      .handle_query(&context, GetFactoryAuthoringCapabilitiesQuery { project_id: project })
      .await
      .unwrap();
    let mut logical = result
      .commands
      .iter()
      .filter_map(|command| {
        command
          .execution
          .execution_contract
          .as_ref()
          .map(|contract| contract.identity.as_str())
      })
      .collect::<Vec<_>>();
    logical.sort_unstable();
    assert_eq!(
      logical,
      if current_qualified {
        &verifier_identities[..]
      } else {
        &[]
      }
    );
    assert!(
      result
        .commands
        .iter()
        .any(|command| command.execution.build_configuration == independent_build
          && command.execution.tool == independent_tool
          && command.execution.execution_contract.is_none()),
      "an unrelated exact Build must not be hidden by a matching physical tool/policy"
    );
    assert_eq!(
      result.commands.len(),
      if current_qualified { 7 } else { 1 },
      "new drafts see qualified current verifiers and the independent exact Build"
    );
    assert_eq!(
      result.verification_runners.len(),
      if current_qualified { 7 } else { 1 },
      "retained-only validators must not leak into the runner picker"
    );
  }
}

#[tokio::test]
async fn standard_installer_instruction_update_excludes_historical_ai_capabilities_and_bindings() {
  use octacity_server_application::*;
  use octacity_server_domain::Timestamp;
  use octacity_server_factory::*;
  use octacity_server_store::{
    IdempotencyKey,
    testing::{InMemoryFactoryConfigurationStore, MutationEvidenceProbe, role_profile_contract_intent},
  };
  let (project, bytes) = standard_installer_catalog(
    r#"
from unittest.mock import patch
initial=copy.deepcopy(c)
with patch.dict(setup.RUNTIME_INSTRUCTIONS,{'delivery-coder':setup.CODER_INSTRUCTIONS+' New reviewed instruction.'}):
    updated=setup.delivery_models(c,c['projects'][0]['project_id'],_reference('git'),['public'],code_build=r['code'],scoped_build=r['scoped'])
# Retained role aliases share exact native pins; none may be discarded to fit a draft bound.
pin=copy.deepcopy(initial['projects'][0]['role_profiles']['delivery-coder']['ceiling']['toolchain']['executable'])
updated['projects'][0]['references'].extend({'kind':'node_capability','alias':f'history-{i:03}','reference':pin} for i in range(300))
json.dump({'initial':initial,'updated':updated},sys.stdout)
"#,
    None,
  );
  let documents: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
  let definition: FactoryRoleProfileDefinition =
    serde_json::from_value(documents["initial"]["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"].clone())
      .unwrap();
  let store = Arc::new(InMemoryFactoryConfigurationStore::new());
  store.seed_project(project).unwrap();
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let handlers = Arc::new(FactoryRoleProfileHandlers::new(store.clone()));
  let commands = AuthorizedCommandHandler::new(policy.clone(), handlers.clone());
  let queries = AuthorizedQueryHandler::new(policy, handlers);
  let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
  let mut profile = None;
  for phase in ["initial", "updated"] {
    let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(&documents[phase]).unwrap(),
      &[],
    )
    .expect(phase);
    let installed = installer
      .install(crate::runtime::factory::factory_tests::resources())
      .await
      .unwrap();
    let octacity_server_store::FactoryConfigurationAvailability::Available(choices) =
      installed.capabilities.availability(project).await.unwrap()
    else {
      panic!("installed Project")
    };
    if phase == "updated" {
      let old = choices
        .build_pipeline_contracts()
        .iter()
        .find(|native| native.model_or_tool == definition.toolchain.model)
        .unwrap();
      assert!(
        choices.execution_is_retained(old),
        "the real installer declares the previous native history-only"
      );
    }
    store.enable_project(project, choices).unwrap();
    if phase == "initial" {
      let mut intent = role_profile_contract_intent(project);
      intent.profiles.truncate(1);
      intent.profiles[0].definition = definition.clone();
      profile = Some(
        commands
          .handle_command(
            &context,
            PublishFactoryRoleProfilesCommand {
              intent,
              idempotency_key: IdempotencyKey::new("before-instruction-update").unwrap(),
              published_at: Timestamp::from_unix_millis(1).unwrap(),
            },
          )
          .await
          .unwrap()
          .profiles[0]
          .reference()
          .clone(),
      );
    }
    let reference = profile.as_ref().unwrap();
    let resolution = queries
      .handle_query(
        &context,
        ResolveFactoryExecutionBindingQuery {
          project_id: project,
          profile: reference.clone(),
          capability: "delivery-coder".parse().unwrap(),
          result_outcome: "observed".parse().unwrap(),
        },
      )
      .await;
    if phase == "initial" {
      assert!(
        resolution.unwrap().build.is_some(),
        "published Profile works before the incompatible update"
      );
      continue;
    }
    let before = store.mutation_evidence_counts().await;
    assert!(
      matches!(
        resolution,
        Err(ManagementHandlerError::Application(
          ApplicationError::CapabilityUnavailable
        ))
      ),
      "history-only AI capability cannot resolve a fresh exact binding: {resolution:?}"
    );
    let page = queries
      .handle_query(
        &context,
        ListFactoryRoleProfileCapabilitiesQuery {
          page: CurrentDefinitionPageInput::try_new(project, None, 100).unwrap(),
        },
      )
      .await
      .unwrap();
    assert!(
      !page
        .items
        .iter()
        .any(|capability| capability.alias.as_str() == "delivery-coder")
    );
    assert!(
      page
        .items
        .iter()
        .any(|capability| capability.alias.as_str().starts_with("delivery-coder-")
          && capability.execution_contract.is_some()),
      "the incompatible replacement remains discoverable"
    );
    let retained = queries
      .handle_query(
        &context,
        GetFactoryRoleProfileQuery {
          project_id: project,
          id: reference.id,
          version: Some(reference.version),
        },
      )
      .await
      .unwrap();
    assert_eq!(
      retained.definition(),
      &definition,
      "the accepted Profile remains readable unchanged"
    );
    assert_eq!(store.mutation_evidence_counts().await, before);
  }
}

#[tokio::test]
async fn standard_installer_model_declarations_qualify_against_native_compiler_facts() {
  let (project, bytes) = standard_installer_catalog("json.dump(c,sys.stdout)", None);
  let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(&bytes, &[])
    .expect("ordinary installer declarations must use the native protocol, evidence and authority facts");
  let installed = installer
    .install(crate::runtime::factory::factory_tests::resources())
    .await
    .unwrap();
  let octacity_server_store::FactoryConfigurationAvailability::Available(choices) =
    installed.capabilities.availability(project).await.unwrap()
  else {
    panic!("installed Project")
  };
  assert_eq!(
    choices
      .build_pipeline_contracts()
      .iter()
      .filter(|native| native.execution_contract.is_some())
      .count(),
    7
  );
}

/// The same published Profile must resolve today's compatible worker while
/// an admitted binding remains immutable. The worker owns the guest image.
#[tokio::test]
async fn compatible_guest_worker_update_reuses_the_published_delivery_profile() {
  use octacity_server_application::*;
  use octacity_server_factory::*;
  use octacity_server_store::{
    IdempotencyKey,
    testing::{InMemoryFactoryConfigurationStore, role_profile_contract_intent},
  };
  let (project, bytes) = standard_installer_catalog(
    r#"
initial=copy.deepcopy(c)
worker={**r['code'],'id':'1396e7a7-e526-41fa-bf3d-f0ad51c064af','definition_digest':'f'*64}
c['projects'][0]['build_configurations'].append({'alias':'current-code-worker','reference':worker})
updated=setup.delivery_models(c,c['projects'][0]['project_id'],_reference('git'),['public'],code_build=worker,scoped_build=r['scoped'])
json.dump({'initial':initial,'updated':updated,'worker':worker},sys.stdout)
"#,
    None,
  );
  let documents: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
  let definition: FactoryRoleProfileDefinition =
    serde_json::from_value(documents["initial"]["projects"][0]["role_profiles"]["delivery-coder"]["ceiling"].clone())
      .unwrap();
  let expected: BuildConfigurationRef = serde_json::from_value(documents["worker"].clone()).unwrap();
  let store = Arc::new(InMemoryFactoryConfigurationStore::new());
  store.seed_project(project).unwrap();
  let policy = Arc::new(TrustedNetworkManagementPolicy);
  let handlers = Arc::new(FactoryRoleProfileHandlers::new(store.clone()));
  let commands = AuthorizedCommandHandler::new(policy.clone(), handlers.clone());
  let queries = AuthorizedQueryHandler::new(policy, handlers);
  let context = ManagementRequestContext::trusted_network(ManagementRequestId::new(uuid::Uuid::new_v4()).unwrap());
  let mut published = None;
  let mut original_binding = None;
  for phase in ["initial", "updated"] {
    let installer = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
      &serde_json::to_vec(&documents[phase]).unwrap(),
      &[],
    )
    .unwrap();
    let installed = installer
      .install(crate::runtime::factory::factory_tests::resources())
      .await
      .unwrap();
    let octacity_server_store::FactoryConfigurationAvailability::Available(choices) =
      installed.capabilities.availability(project).await.unwrap()
    else {
      panic!("installed Project")
    };
    store.enable_project(project, choices).unwrap();
    if phase == "initial" {
      let mut intent = role_profile_contract_intent(project);
      intent.profiles.truncate(1);
      intent.profiles[0].definition = definition.clone();
      published = Some(
        commands
          .handle_command(
            &context,
            PublishFactoryRoleProfilesCommand {
              intent,
              idempotency_key: IdempotencyKey::new("saved-delivery-profile").unwrap(),
              published_at: octacity_server_domain::Timestamp::from_unix_millis(1).unwrap(),
            },
          )
          .await
          .unwrap()
          .profiles[0]
          .reference()
          .clone(),
      );
    }
    let profile = published.as_ref().unwrap();
    let resolved = queries
      .handle_query(
        &context,
        ResolveFactoryExecutionBindingQuery {
          project_id: project,
          profile: profile.clone(),
          capability: "delivery-coder".parse().unwrap(),
          result_outcome: "observed".parse().unwrap(),
        },
      )
      .await
      .unwrap()
      .build
      .expect("the saved Profile must remain runnable after a compatible guest worker update");
    if phase == "initial" {
      original_binding = Some(resolved);
      continue;
    }
    assert_eq!(resolved.build_configuration, expected);
    assert_ne!(
      resolved.build_configuration,
      original_binding.as_ref().unwrap().build_configuration
    );
    assert_eq!(
      resolved.execution_contract,
      original_binding.as_ref().unwrap().execution_contract
    );
    assert_eq!(resolved.model_or_tool, original_binding.as_ref().unwrap().model_or_tool);
    let retained = queries
      .handle_query(
        &context,
        GetFactoryRoleProfileQuery {
          project_id: project,
          id: profile.id,
          version: Some(profile.version),
        },
      )
      .await
      .unwrap();
    assert_eq!(
      retained.definition(),
      &definition,
      "environment updates must not republish user settings"
    );
  }
}

/// Use the real installer with a native source-free profile; no Docker/model/provider is needed.
fn standard_installer_catalog(
  program: &str,
  observation_schema: Option<serde_json::Value>,
) -> (octacity_server_domain::ProjectId, Vec<u8>) {
  use octacity_server_factory::*;
  use std::io::Write;
  use std::process::{Command, Stdio};
  let mut profile = crate::runtime::factory::factory_tests::qualified_codex_profile();
  let project = profile.build_configuration.project_id();
  let mut permissions = serde_json::to_value(&profile.project_permissions).unwrap();
  permissions["mounts"]
    .as_array_mut()
    .unwrap()
    .retain(|mount| mount["root"] != "/workspace/source");
  profile.project_permissions = serde_json::from_value(permissions).unwrap();
  profile.local_permissions = LocalPermissionCeiling::fully_enforced(profile.project_permissions.clone());
  let mut catalog = crate::runtime::factory::factory_tests::codex_catalog_document(&profile);
  let mut ceiling = octacity_server_store::testing::role_profile_contract_definition(project);
  ceiling.toolchain = profile.toolchain.clone();
  ceiling.build_configuration = profile.build_configuration.clone();
  ceiling.permissions = profile.project_permissions.clone();
  ceiling.skills.clear();
  ceiling.model_parameters.clear();
  ceiling.execution.integrations.clear();
  ceiling.execution.mcp_servers.clear();
  ceiling.execution.environment.clear();
  let input = FlowDataSchema::new(
    "model-parameters".parse().unwrap(),
    "v1".parse().unwrap(),
    FlowValueSchema::Object {
      fields: Default::default(),
    },
  )
  .unwrap();
  catalog["projects"][0]["role_profiles"] = serde_json::json!({"triage-runtime":{
    "ceiling":ceiling,"parameters":input,"public_environment":{},"enforcement":PermissionCategory::ALL}});
  catalog["projects"][0]["references"] = serde_json::json!([
    {"kind":"node_capability","alias":"triage-runtime","reference":profile.toolchain.executable},
    {"kind":"node_capability","alias":"plugin","reference":profile.toolchain.plugin},
    {"kind":"node_capability","alias":"model","reference":profile.toolchain.model}
  ]);
  let build = |value| {
    BuildConfigurationRef::new(
      octacity_server_domain::BuildConfigurationId::generate(),
      octacity_server_domain::BuildConfigurationVersion::INITIAL,
      project,
      FactoryDigest::from_bytes([value; 32]),
    )
  };
  let code = build(81);
  let scoped = build(82);
  catalog["projects"][0]["build_configurations"]
    .as_array_mut()
    .unwrap()
    .extend([
      serde_json::json!({"alias":"code","reference":code}),
      serde_json::json!({"alias":"scoped","reference":scoped}),
    ]);
  let request = serde_json::json!({
    "catalog":catalog,"code":code,"scoped":scoped,"observation_schema":observation_schema,
    "delivery_schemas":octacity_server_application::delivery_installation_schemas().unwrap()
  });
  let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" })
    .arg("-c")
    .arg(
      r#"
import sys, json, copy
sys.path.insert(0, sys.argv[1])
import factory_delivery_setup as setup
from factory_triage_setup import _reference
r = json.load(sys.stdin)
setup.resolve_delivery_schemas = lambda: r['delivery_schemas']
c = setup.delivery_models(r['catalog'], r['catalog']['projects'][0]['project_id'], _reference('git'),
                          ['public'], code_build=r['code'], scoped_build=r['scoped'])
exec(sys.argv[2])
"#,
    )
    .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools"))
    .arg(program)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(&serde_json::to_vec(&request).unwrap())
    .unwrap();
  let result = child.wait_with_output().unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  (project, result.stdout)
}

#[tokio::test]
async fn offline_factory_rejection_reports_the_native_collection_limit() {
  let profile = crate::runtime::factory::factory_tests::qualified_codex_profile();
  let mut document = crate::runtime::factory::factory_tests::codex_catalog_document(&profile);
  document["codex"] = serde_json::Value::Array(vec![document["codex"][0].clone(); 257]);
  let error = crate::runtime::factory::factory_profile_file::FileProfileInstaller::parse_json(
    &serde_json::to_vec(&document).unwrap(),
    &[],
  )
  .err()
  .unwrap();
  assert_eq!(
    serde_json::to_value(&error).unwrap(),
    serde_json::json!({
      "code":"catalog_limit","collection":"codex","actual":257,"limit":256
    })
  );
  assert_eq!(error.to_string(), "codex: 257 entries exceeds limit 256");
}
