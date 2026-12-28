//! Strict deployment data, separate from provider transports and Flow definitions.
use super::factory_command_runtime::FileCommandExecutors;
use super::factory_execution_contract_file::ExecutionContractEntry;
use crate::runtime::factory::factory_profiles::FactoryRuntimeProfileCatalog;
use crate::runtime::{FactoryRuntimeInstallationError, FactoryRuntimeSignalConnector};
use octacity_server_application::{
  FactoryCodexBuildProfile, FactoryCodexCapturePolicy, FactoryCodexUsagePolicy, FactoryCommandProgram,
  FactoryDecisionSignalNodeBinding, FactoryDecisionSignalNodeOutput, FactoryDecisionSignalRequestPlan,
  FactoryProtectedTestPolicy, FactoryProtectedValidationEvidenceProfile, FactoryReviewPlanningProfile,
  FactoryToolRiskBinding, FactoryToolRiskNodeProfile, MAX_FACTORY_EXECUTOR_BINDINGS,
};
use octacity_server_domain::{PipelineNodeId, ProjectId};
use octacity_server_factory::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const MAX_PROFILE_BYTES: usize = 4 * 1024 * 1024;
const MAX_SHARED_PROGRAM_BYTES: usize = 3 * MAX_PROFILE_BYTES;

pub(in crate::runtime) struct FileProfileInstaller {
  catalog: FactoryRuntimeProfileCatalog,
  providers: Vec<FactoryRuntimeSignalConnector>,
  bindings: FileBindings,
  management_principal: Option<String>,
}
struct FileBindings {
  issue_status_actions: Vec<IssueActionEntry>,
  issue_classification_actions: Vec<IssueActionEntry>,
  model_discovery: Vec<(ProjectId, FactoryKey, ModelDiscoveryDeclaration)>,
  protected_validation: Vec<ValidationCommandBinding>,
  promotions: Vec<PromotionCommandBinding>,
  commands: Vec<octacity_server_application::FactoryCommandBuildProfile>,
  authors: Vec<octacity_server_application::FactoryProtectedTestAuthoringProfile>,
  delivery: Vec<crate::runtime::delivery::factory_delivery_file::FactoryFileDeliveryProfile>,
  protected_validation_evidence: Vec<ValidationEvidenceEntry>,
  evaluation_decisions: Vec<(
    ImmutableReference,
    octacity_server_application::FactoryEvaluationDecisionProfile,
  )>,
}
enum PromotionCommandBinding {
  Builtin {
    identity: ImmutableReference,
    profiles: Vec<octacity_server_application::FactoryCommandBuildProfile>,
  },
  Deployment {
    identity: ImmutableReference,
    profiles: Vec<octacity_server_application::FactoryDeploymentCommandProfile>,
  },
}
impl FileProfileInstaller {
  /// Uses the host's existing verified management authority for local classification.
  pub(in crate::runtime) fn with_management_principal(mut self, principal: Option<&str>) -> Self {
    self.management_principal = principal.map(str::to_owned);
    self
  }

  pub(in crate::runtime) async fn load(
    path: &std::path::Path,
    providers: &[FactoryRuntimeSignalConnector],
  ) -> Result<Self, FactoryRuntimeInstallationError> {
    let bytes = crate::runtime::assembly::read_private_bytes("Factory profiles", path, MAX_PROFILE_BYTES as u64)
      .await
      .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    let installer = Self::parse_json(&bytes, providers)?;
    // Verify native program identities offline; discovery remains lazy and
    // must never invoke the model client during installation preflight.
    installer.model_discovery()?;
    Ok(installer)
  }
  pub(in crate::runtime) fn parse_json(
    bytes: &[u8],
    providers: &[FactoryRuntimeSignalConnector],
  ) -> Result<Self, FactoryRuntimeInstallationError> {
    let (catalog, bindings) = FactoryRuntimeProfileCatalog::parse_file_json(bytes, providers)?;
    Ok(Self {
      catalog,
      providers: providers.to_vec(),
      bindings,
      management_principal: None,
    })
  }
}

struct NativeProfileReadiness {
  store: std::sync::Arc<octacity_server_store_postgres::PostgresStore>,
  objects: std::sync::Arc<octacity_artifact_s3::S3ArtifactStore>,
  projects: Vec<ProjectId>,
}
#[async_trait::async_trait]
impl crate::runtime::FactoryRuntimeReadiness for NativeProfileReadiness {
  async fn available(&self) -> bool {
    use octacity_server_store::ProjectStore as _;
    for project in &self.projects {
      if self.store.project(*project).await.is_err() {
        return false;
      }
    }
    self.objects.compiler_input_health().await.is_ok()
  }
}

#[cfg(test)]
#[path = "factory_profile_readiness_tests.rs"]
mod readiness_tests;

#[async_trait::async_trait]
impl crate::runtime::FactoryRuntimeInstaller for FileProfileInstaller {
  async fn install(
    &self,
    resources: crate::runtime::FactoryRuntimeResources,
  ) -> Result<crate::runtime::FactoryRuntimeInstallation, FactoryRuntimeInstallationError> {
    let dependencies = std::sync::Arc::new(NativeProfileReadiness {
      store: resources.runs.clone(),
      objects: resources.objects.clone(),
      projects: self.catalog.projects.iter().map(|(project, _)| *project).collect(),
    });
    let readiness = std::sync::Arc::new(crate::runtime::FactoryRuntimeSignalReadiness::new(
      dependencies,
      self.providers.clone(),
    ));
    let mut catalog = self.catalog.clone();
    for action in &self.bindings.issue_status_actions {
      catalog.executors.push(resources.issue_status_executor(
        action.identity.clone(),
        crate::runtime::integrations::integration_management::request_context(&action.principal),
        crate::runtime::integrations::integration_management::management_policy(Some(&action.principal)),
        std::sync::Arc::new(octacity_server_application::SystemFactoryExecutionClock),
      ));
    }
    let mut issue_writers = vec![];
    for action in &self.bindings.issue_classification_actions {
      let principal = self
        .management_principal
        .as_deref()
        .filter(|principal| *principal == action.principal)
        .ok_or(FactoryRuntimeInstallationError::Invalid)?;
      let writer = resources.issue_classification_action(
        action.identity.clone(),
        crate::runtime::integrations::integration_management::request_context(principal),
        crate::runtime::integrations::integration_management::management_policy(self.management_principal.as_deref()),
        std::sync::Arc::new(octacity_server_application::SystemFactoryExecutionClock),
      );
      catalog.executors.push((
        FlowNodeKind::TrustedAction,
        NodeExecutionIdentity::External(action.identity.clone()),
        std::sync::Arc::new(octacity_server_application::FactoryFlowActionAdapter::new(
          writer.clone(),
        )),
      ));
      issue_writers.push(writer);
    }
    for binding in &self.bindings.protected_validation_evidence {
      catalog.executors.push(resources.protected_validation_evidence_executor(
        binding.identity.clone(),
        binding.profile.native(),
        binding.author_profile.clone(),
        binding.policy.clone(),
        binding.inventory.clone(),
        binding.capture_tool.clone(),
      )?);
    }
    for (identity, profile) in &self.bindings.evaluation_decisions {
      catalog
        .executors
        .push(resources.evaluation_decision_executor(identity.clone(), profile.clone())?);
    }
    let mut commands = BTreeMap::<ImmutableReference, Vec<_>>::new();
    for profile in &self.bindings.commands {
      commands
        .entry(profile.executor.clone())
        .or_default()
        .push(profile.clone());
    }
    let mut command_executors = FileCommandExecutors::default();
    for profiles in commands.into_values() {
      command_executors.add(&profiles, resources.command_executor(profiles.clone())?)?;
    }
    for binding in &self.bindings.promotions {
      let installed = match binding {
        PromotionCommandBinding::Builtin { identity, profiles } => {
          resources.promotion_command_executor(identity.clone(), profiles.clone())?
        }
        PromotionCommandBinding::Deployment { identity, profiles } => {
          resources.deployment_command_executor(identity.clone(), profiles.clone())?
        }
      };
      catalog.executors.push(installed);
    }
    let mut authors = BTreeMap::<ImmutableReference, Vec<_>>::new();
    for profile in &self.bindings.authors {
      authors
        .entry(profile.command().executor.clone())
        .or_default()
        .push(profile.clone());
    }
    for profiles in authors.into_values() {
      catalog
        .executors
        .push(resources.protected_test_authoring_command_executor(profiles)?);
    }
    let codex_authors = catalog
      .codex
      .iter()
      .filter(|profile| profile.protected_tests.is_some())
      .cloned()
      .collect::<Vec<_>>();
    let output_finalizer = if self.bindings.authors.is_empty() && codex_authors.is_empty() {
      None
    } else {
      Some(resources.protected_test_output_finalizer(self.bindings.authors.clone(), codex_authors)?)
    };
    for binding in &self.bindings.protected_validation {
      let executor = match &binding.mode {
        ProtectedValidationMode::Candidate { capture_tool, facts } => resources.protected_validation_command_executor(
          binding.profiles.clone(),
          crate::runtime::FactoryRuntimeProtectedValidationProfile {
            author_profile: binding.author_profile.clone(),
            policy: binding.policy.clone(),
            inventory: binding.inventory.clone(),
            accepts_supplement: binding.accepts_supplement,
            capture_tool: capture_tool.clone(),
          },
          binding.report.clone(),
          facts.as_ref().clone(),
        )?,
        ProtectedValidationMode::BaseObservation => resources.protected_test_observation_executor(
          binding.profiles.clone(),
          binding.author_profile.clone(),
          binding.policy.clone(),
          binding.inventory.clone(),
          binding.accepts_supplement,
        )?,
      };
      command_executors.add(&binding.profiles, executor)?;
    }
    catalog.executors.extend(command_executors.bindings());
    let mut outbox_dispatchers = Vec::new();
    for binding in &self.bindings.delivery {
      let delivery = binding.install(&resources)?;
      for (project, choice) in delivery.choices {
        let project_choices = catalog.projects.iter_mut().find(|(owner, _)| *owner == project);
        // Publication-only profiles did not require a Console catalog entry.
        // Register their target for validation whenever the plugin is selectable.
        if choice.receipt_schema.is_none()
          && project_choices.as_ref().is_none_or(|(_, choices)| {
            !choices
              .entries()
              .references
              .iter()
              .any(|entry| entry.kind == FactoryChoiceKind::NodeCapability && entry.reference == choice.plugin)
          })
        {
          continue;
        }
        let (_, catalog_choices) = project_choices.ok_or(FactoryRuntimeInstallationError::Invalid)?;
        *catalog_choices = catalog_choices
          .clone()
          .with_candidate_publication(choice)
          .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
      }
      catalog.executors.push(delivery.executor);
      outbox_dispatchers.extend(delivery.summary_worker);
    }
    let issues = resources.runs.clone();
    let settings = resources.local_effects.clone();
    let mut installed = crate::runtime::FactoryProfileRuntimeInstaller::new(catalog, readiness, outbox_dispatchers)?
      .with_model_discovery(self.model_discovery()?)
      .install(resources)
      .await?;
    for writer in issue_writers {
      let automatic = std::sync::Arc::new(octacity_server_application::FactoryIssueFieldWrites::new(
        writer,
        issues.clone(),
        settings.clone(),
      ));
      installed.outbox_dispatchers.push(automatic);
    }
    installed.output_finalizer = output_finalizer;
    Ok(installed)
  }
}

impl FileProfileInstaller {
  fn model_discovery(
    &self,
  ) -> Result<
    BTreeMap<(ProjectId, FactoryKey), crate::runtime::factory::factory_model_catalog::PluginModelDiscovery>,
    FactoryRuntimeInstallationError,
  > {
    let mut model_discovery = BTreeMap::new();
    for (project, alias, declaration) in &self.bindings.model_discovery {
      let plugin = &self
        .catalog
        .projects
        .iter()
        .find(|(id, _)| id == project)
        .ok_or(FactoryRuntimeInstallationError::Invalid)?
        .1
        .role_profile_capabilities()
        .get(alias)
        .ok_or(FactoryRuntimeInstallationError::Invalid)?
        .ceiling
        .toolchain
        .plugin;
      let source = crate::runtime::factory::factory_model_catalog::PluginModelDiscovery::load(
        &declaration.executable,
        plugin,
        &declaration.executable_sha256,
        declaration.environment.clone(),
      )
      .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
      model_discovery.insert((*project, alias.clone()), source);
    }
    Ok(model_discovery)
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CatalogFile {
  version: u16,
  #[serde(default)]
  execution_contracts: Vec<ExecutionContractEntry>,
  #[serde(default)]
  retained_execution_contracts: Vec<ExecutionContractEntry>,
  #[serde(default)]
  retained_execution_implementations: Vec<FactoryBuildPipelineSelection>,
  #[serde(default)]
  issue_status_actions: Vec<IssueActionEntry>,
  #[serde(default)]
  issue_classification_actions: Vec<IssueActionEntry>,
  #[serde(default)]
  commands: Vec<CommandProfile>,
  #[serde(default)]
  protected_test_authors: Vec<AuthorEntry>,
  #[serde(default)]
  promotions: Vec<PromotionEntry>,
  #[serde(default)]
  protected_validation: Vec<ValidationCommandEntry>,
  #[serde(default)]
  protected_validation_programs: Vec<FactoryCommandProgram>,
  projects: Vec<ProjectChoices>,
  codex: Vec<CodexProfile>,
  #[serde(default)]
  signals: Vec<RoutingProfile>,
  #[serde(default)]
  profile_selectors: Vec<ProfileSelector>,
  #[serde(default)]
  tool_risk: Vec<ToolRiskProfile>,
  #[serde(default)]
  review_planning: Vec<ReviewPlanningEntry>,
  #[serde(default)]
  evaluation_decisions: Vec<EvaluationDecisionEntry>,
  #[serde(default)]
  protected_validation_evidence: Vec<ValidationEvidenceEntry>,
  #[serde(default)]
  delivery: Vec<crate::runtime::delivery::factory_delivery_file::FactoryFileDeliveryProfile>,
}

/// Operator-owned attribution for a local action, never selected by Flow or model input.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct IssueActionEntry {
  identity: ImmutableReference,
  principal: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AuthorEntry {
  command: CommandProfile,
  policy: octacity_server_application::FactoryProtectedTestAuthoringPolicy,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PromotionEntry {
  identity: ImmutableReference,
  profiles: Vec<CommandProfile>,
  #[serde(default)]
  deployment_authority: Option<DeploymentAuthorityEntry>,
}
/// One operator-installed target, distinct from a Flow-selected environment.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeploymentAuthorityEntry {
  identity: FactoryKey,
  version: FactoryKey,
  environment: ImmutableReference,
  endpoint: String,
  #[serde(default)]
  credential_profile: Option<FactoryKey>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValidationCommandEntry {
  profiles: Vec<CommandProfile>,
  inputs: ValidationCommandInputs,
  report: EvidenceRequirement,
  facts: Option<EvidenceRequirement>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValidationCommandInputs {
  author_profile: ImmutableReference,
  policy: FactoryProtectedTestPolicy,
  inventory: EvidenceRequirement,
  #[serde(default)]
  accepts_supplement: bool,
  capture_tool: Option<ImmutableReference>,
}
struct ValidationCommandBinding {
  profiles: Vec<octacity_server_application::FactoryCommandBuildProfile>,
  author_profile: ImmutableReference,
  policy: FactoryProtectedTestPolicy,
  inventory: EvidenceRequirement,
  report: EvidenceRequirement,
  accepts_supplement: bool,
  mode: ProtectedValidationMode,
}
enum ProtectedValidationMode {
  Candidate {
    capture_tool: ImmutableReference,
    facts: Box<EvidenceRequirement>,
  },
  BaseObservation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CommandProfile {
  identity: ImmutableReference,
  plugin: ImmutableReference,
  executor: ImmutableReference,
  build_configuration: BuildConfigurationRef,
  pipeline_node: PipelineNodeId,
  program: CommandProgram,
  input_destination: String,
  parameters: BTreeMap<String, serde_json::Value>,
  project_permissions: FactoryPermissionSet,
  local_permissions: LocalPermissions,
  outputs: Vec<EvidenceRequirement>,
  #[serde(default)]
  candidate_capture_tool: Option<ImmutableReference>,
  #[serde(default)]
  observation_contract: Option<octacity_server_application::FactoryCommandObservationContract>,
}
#[derive(Deserialize)]
#[serde(untagged)]
enum CommandProgram {
  Inline(FactoryCommandProgram),
  Shared(usize),
}

impl CommandProfile {
  fn native(self) -> Result<octacity_server_application::FactoryCommandBuildProfile, FactoryRuntimeInstallationError> {
    self.native_with_programs(&[], &mut 0)
  }

  fn native_with_programs(
    self,
    programs: &[(FactoryCommandProgram, usize)],
    remaining: &mut usize,
  ) -> Result<octacity_server_application::FactoryCommandBuildProfile, FactoryRuntimeInstallationError> {
    use FactoryRuntimeInstallationError::Invalid;
    let program = match self.program {
      CommandProgram::Inline(program) => program,
      CommandProgram::Shared(index) => {
        let (program, bytes) = programs.get(index).ok_or(Invalid)?;
        *remaining = remaining.checked_sub(*bytes).ok_or(Invalid)?;
        program.clone()
      }
    };
    let profile = octacity_server_application::FactoryCommandBuildProfile {
      identity: self.identity,
      plugin: self.plugin,
      executor: self.executor,
      build_configuration: self.build_configuration,
      pipeline_node: self.pipeline_node,
      program,
      input_destination: self.input_destination,
      parameters: self.parameters,
      project_permissions: self.project_permissions,
      local_permissions: LocalPermissionCeiling::try_new(
        self.local_permissions.grants,
        self.local_permissions.enforceable,
      )
      .map_err(|_| FactoryRuntimeInstallationError::Invalid)?,
      outputs: self.outputs,
      observation_contract: self.observation_contract,
      candidate_capture_tool: self.candidate_capture_tool,
    };
    profile
      .observation_bindings()
      .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    Ok(profile)
  }
}

#[cfg(test)]
mod observation_contract_tests {
  use super::*;

  #[test]
  fn command_file_freezes_optional_observation_criteria_with_the_native_task() {
    let project = ProjectId::generate();
    let mut profile = crate::runtime::factory::factory_command_runtime_tests::command_profile(project);
    let legacy = profile.task_digest();
    let predicate: FlowPredicate = serde_json::from_value(serde_json::json!({
      "operation":"compare","left":{"source":"path","path":""},"comparison":"equal",
      "right":{"source":"literal","value":1}
    }))
    .unwrap();
    profile.observation_contract = Some(octacity_server_application::FactoryCommandObservationContract {
      report_version: Default::default(),
      requires_protected_tests: false,
      stop_on_indeterminate: false,
      environment: profile.identity.clone(),
      criterion: profile.identity.clone(),
      observations: FlowDataSchema::new(
        FactoryKey::new("probe-observation").unwrap(),
        FactoryKey::new("v1").unwrap(),
        FlowValueSchema::Integer { minimum: 0, maximum: 1 },
      )
      .unwrap(),
      completion: predicate.clone(),
      symptom: predicate,
    });
    let schema = profile.observation_contract.as_ref().unwrap().report_schema().unwrap();
    let output = &profile.outputs[0];
    profile.outputs[0] = EvidenceRequirement::new(
      output.kind().clone(),
      output.output_kind(),
      schema.reference().clone(),
      output.tool().clone(),
      output.plugin().clone(),
    );
    let mut entry = crate::runtime::factory::factory_profile_file_tests::command_entry(&profile);
    entry["observation_contract"] = serde_json::json!(profile.observation_contract);
    let decoded: CommandProfile = serde_json::from_value(entry.clone())
      .expect("the native command file must support an explicitly reviewed observation contract");
    let installed = decoded.native().unwrap();
    assert_eq!(
      installed.task_digest(),
      profile.task_digest(),
      "file conversion must retain the criteria"
    );
    assert_ne!(installed.task_digest(), legacy);

    // Management files may use decimal strings for integer bounds. They decode
    // to the same typed schema and must not retire an otherwise current compiler.
    entry["observation_contract"]["observations"]["shape"]["minimum"] = serde_json::json!("0");
    entry["observation_contract"]["observations"]["shape"]["maximum"] = serde_json::json!("1");

    // A retained pre-diagnostic schema must be retired before the strict loader
    // sees the updated installation; current commands keep their exact pins.
    let mut old_shape = serde_json::to_value(schema.shape()).unwrap();
    old_shape["fields"]
      .as_object_mut()
      .unwrap()
      .remove("preparation_failure");
    let old_schema = FlowDataSchema::new(
      schema.reference().identity().clone(),
      schema.reference().version().clone(),
      serde_json::from_value(old_shape).unwrap(),
    )
    .unwrap();
    let mut stale = entry.clone();
    stale["identity"] = serde_json::json!(ImmutableReference::new(
      FactoryKey::new("retired-observer").unwrap(),
      FactoryKey::new("v1").unwrap(),
      FactoryDigest::from_bytes([41; 32])
    ));
    stale["outputs"][0]["schema"] = serde_json::json!(old_schema.reference());
    let document = serde_json::json!({"version":1,"codex":[],"projects":[{"project_id":project,
      "references":[],"build_configurations":[{"alias":"command-build","reference":profile.build_configuration}]}],
      "commands":[stale,entry.clone()]});
    assert!(FileProfileInstaller::parse_json(&serde_json::to_vec(&document).unwrap(), &[]).is_err());
    let mut child = std::process::Command::new(if cfg!(windows) { "python" } else { "python3" })
      .arg("-c")
      .arg(
        r#"
import json, sys
from unittest.mock import patch
sys.path.insert(0, sys.argv[1])
import factory_delivery_setup as delivery

document, schemas, plugins = json.load(sys.stdin)
with patch.object(delivery, 'resolve_observation_schemas', return_value=schemas):
    json.dump(delivery.current_runtime_catalog(document, plugins), sys.stdout)
"#,
      )
      .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools"))
      .stdin(std::process::Stdio::piped())
      .stdout(std::process::Stdio::piped())
      .spawn()
      .unwrap();
    std::io::Write::write_all(
      child.stdin.take().as_mut().unwrap(),
      &serde_json::to_vec(&serde_json::json!([
        document,
        [schema.reference(), schema.reference()],
        entry["project_permissions"]["plugins"]
      ]))
      .unwrap(),
    )
    .unwrap();
    let migrated = child.wait_with_output().unwrap();
    assert!(migrated.status.success());
    let current: serde_json::Value = serde_json::from_slice(&migrated.stdout).unwrap();
    assert_eq!(current["commands"], serde_json::json!([entry.clone()]));
    FileProfileInstaller::parse_json(&migrated.stdout, &[])
      .expect("retired catalogue loads without weakening schema checks");

    let mut wrong_schema = entry.clone();
    wrong_schema["outputs"][0]["schema"] = serde_json::json!(profile.identity);
    let invalid: CommandProfile = serde_json::from_value(wrong_schema).unwrap();
    assert!(
      invalid.native().is_err(),
      "installation must reject an incompatible observation output"
    );
    entry["observation_contract"]["completion"] = serde_json::json!({"operation":"any",
      "predicates":vec![entry["observation_contract"]["symptom"].clone();128]});
    let invalid: CommandProfile = serde_json::from_value(entry).unwrap();
    assert!(
      invalid.native().is_err(),
      "invalid criteria cannot enter the native installation"
    );
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValidationEvidenceEntry {
  identity: ImmutableReference,
  profile: ValidationEvidencePolicy,
  author_profile: ImmutableReference,
  policy: FactoryProtectedTestPolicy,
  inventory: EvidenceRequirement,
  capture_tool: ImmutableReference,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ValidationEvidencePolicy {
  action: FactoryKey,
  ready: FlowOutcomeDefinition,
  report: EvidenceRequirement,
  facts: EvidenceRequirement,
}
impl ValidationEvidencePolicy {
  fn native(&self) -> FactoryProtectedValidationEvidenceProfile {
    FactoryProtectedValidationEvidenceProfile {
      action: self.action.clone(),
      ready: self.ready.clone(),
      report: self.report.clone(),
      facts: self.facts.clone(),
    }
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewPlanningEntry {
  identity: ImmutableReference,
  profile: ReviewPlanningPolicy,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewPlanningPolicy {
  action: FactoryKey,
  ready: FlowOutcomeDefinition,
  escalation: FlowOutcomeDefinition,
  purpose: ReviewPurpose,
  criterion_packs: Vec<CriterionPack>,
  branches: Vec<ReviewBranch>,
  policy: EvaluationPolicy,
  data_handling: ImmutableReference,
  capabilities: Vec<ReviewEvaluatorCapability>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluationDecisionEntry {
  identity: ImmutableReference,
  profile: EvaluationDecisionProfile,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluationDecisionProfile {
  action: FactoryKey,
  policy: EvaluationDecisionPolicy,
  outcomes: Vec<EvaluationDecisionOutcome>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluationDecisionOutcome {
  disposition: DecisionOutcome,
  outcome: FlowOutcomeDefinition,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvaluationDecisionPolicy {
  version: DecisionPolicyVersion,
  required_evidence: Vec<FactoryKey>,
  required_evaluators: Vec<FactoryKey>,
  quorum: u16,
  severity_threshold: FindingSeverity,
  indeterminate_policy: IndeterminatePolicy,
  failure_outcome: DecisionOutcome,
}
impl EvaluationDecisionEntry {
  fn native(
    self,
  ) -> Result<
    (
      ImmutableReference,
      octacity_server_application::FactoryEvaluationDecisionProfile,
    ),
    FactoryRuntimeInstallationError,
  > {
    use FactoryRuntimeInstallationError::Invalid;
    let rules = self.profile.policy;
    let profile = octacity_server_application::FactoryEvaluationDecisionProfile {
      action: self.profile.action,
      policy: DecisionPolicy::try_new(
        rules.version,
        DecisionPolicyDefinition {
          required_evidence: rules.required_evidence,
          required_evaluators: rules.required_evaluators,
          quorum: rules.quorum,
          severity_threshold: rules.severity_threshold,
          indeterminate_policy: rules.indeterminate_policy,
          failure_outcome: rules.failure_outcome,
        },
      )
      .map_err(|_| Invalid)?,
      outcomes: self
        .profile
        .outcomes
        .into_iter()
        .map(|entry| (entry.disposition, entry.outcome))
        .collect(),
    };
    if self.identity.digest() != profile.digest().map_err(|_| Invalid)? {
      return Err(Invalid);
    }
    Ok((self.identity, profile))
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ToolRiskProfile {
  project_id: ProjectId,
  plan: FactoryDecisionSignalRequestPlan,
  mapping: ToolRiskChoiceMapping,
  max_calls: u16,
  credential_profile: FactoryKey,
  network_host: String,
  project_permissions: FactoryPermissionSet,
  local_permissions: LocalPermissions,
  base_task_digest: FactoryDigest,
  build_configuration: BuildConfigurationRef,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutingProfile {
  action: FlowActionBinding,
  project_id: ProjectId,
  input_schema: FlowDataSchema,
  plan: FactoryDecisionSignalRequestPlan,
  baseline_route: FactoryKey,
  credential_profile: FactoryKey,
  network_host: String,
  project_permissions: FactoryPermissionSet,
  local_permissions: LocalPermissions,
  outputs: Vec<RoutingOutput>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileSelector {
  selection_policy: ImmutableReference,
  project_id: ProjectId,
  plan: FactoryDecisionSignalRequestPlan,
  baseline: FactoryKey,
  credential_profile: FactoryKey,
  project_permissions: FactoryPermissionSet,
  local_permissions: LocalPermissions,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoutingOutput {
  disposition: DecisionSignalDisposition,
  outcome: FactoryKey,
  schema: FlowDataSchema,
  projection: FlowDataMapping,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectChoices {
  project_id: ProjectId,
  #[serde(default)]
  role_profiles: BTreeMap<FactoryKey, RoleProfileDeclaration>,
  references: Vec<ReferenceChoice>,
  build_configurations: Vec<BuildChoice>,
}
// Deployment-owned compatibility only; this does not install a runtime or executor.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RoleProfileDeclaration {
  ceiling: FactoryRoleProfileDefinition,
  parameters: FlowDataSchema,
  public_environment: BTreeMap<String, FlowDataSchema>,
  enforcement: Vec<PermissionCategory>,
  #[serde(default)]
  model_discovery: Option<ModelDiscoveryDeclaration>,
  #[serde(default)]
  settings_support: Option<RuntimeSettingsSupportDeclaration>,
}

/// Private installation input may delegate canonical pins to their existing
/// domain owner. Retained pinned entries remain strict and are never repaired.
#[derive(Deserialize, Serialize)]
#[serde(untagged, deny_unknown_fields)]
enum McpConfigurationDeclaration {
  Pinned(FactoryMcpConfiguration),
  Declared {
    identity: FactoryKey,
    version: FactoryKey,
    server: FactoryMcpServer,
    #[serde(default)]
    integration: Option<FactoryRoleIntegrationBinding>,
    #[serde(default)]
    authorization: Option<FactoryMcpAuthorization>,
  },
}
impl McpConfigurationDeclaration {
  fn resolve(self) -> Result<FactoryMcpConfiguration, FactoryRuntimeInstallationError> {
    let invalid = |_| FactoryRuntimeInstallationError::Invalid;
    let configuration = match self {
      Self::Pinned(configuration) => configuration,
      Self::Declared {
        identity,
        version,
        server,
        integration,
        authorization,
      } => {
        let configuration = FactoryMcpConfiguration::new(identity, version, server, integration).map_err(invalid)?;
        match authorization {
          Some(authorization) => configuration.with_authorization(authorization).map_err(invalid)?,
          None => configuration,
        }
      }
    };
    configuration.validate().map_err(invalid)?;
    Ok(configuration)
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeSettingsSupportDeclaration {
  mcp_transports: std::collections::BTreeSet<FactoryMcpTransport>,
  mcp_executables: BTreeMap<String, ImmutableReference>,
  #[serde(default)]
  authenticated_mcp: BTreeMap<FactoryKey, McpConfigurationDeclaration>,
}
impl RuntimeSettingsSupportDeclaration {
  fn resolve(self) -> Result<FactoryRuntimeSettingsSupport, FactoryRuntimeInstallationError> {
    Ok(FactoryRuntimeSettingsSupport {
      mcp_transports: self.mcp_transports,
      mcp_executables: self.mcp_executables,
      authenticated_mcp: self
        .authenticated_mcp
        .into_iter()
        .map(|(alias, configuration)| Ok((alias, configuration.resolve()?)))
        .collect::<Result<_, FactoryRuntimeInstallationError>>()?,
    })
  }
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelDiscoveryDeclaration {
  executable: std::path::PathBuf,
  executable_sha256: String,
  #[serde(default)]
  environment: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReferenceChoice {
  kind: FactoryChoiceKind,
  alias: FactoryKey,
  reference: ImmutableReference,
  /// Optional bounded authoring declarations from the same trusted installation owner.
  #[serde(default)]
  metadata: Option<FactoryChoiceMetadata>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BuildChoice {
  alias: FactoryKey,
  reference: BuildConfigurationRef,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Toolchain {
  plugin: ImmutableReference,
  executable: ImmutableReference,
  model: ImmutableReference,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct LocalPermissions {
  grants: FactoryPermissionSet,
  enforceable: Vec<PermissionCategory>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CaptureProfile {
  tool: ImmutableReference,
  instruction: octacity_protocol::ChangeSetCaptureV3,
}
#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
enum CodexExecutionMode {
  ProtectedTools,
  ScopedValidation,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct CodexProfile {
  #[serde(default)]
  authentication: octacity_server_application::FactoryCodexAuthentication,
  #[serde(default)]
  mcp_configurations: Vec<McpConfigurationDeclaration>,
  toolchain: Toolchain,
  build_configuration: BuildConfigurationRef,
  instructions: FactoryText,
  credentials: FactoryCredentialProfiles,
  credential_purpose: FactoryCredentialPurpose,
  #[serde(default)]
  execution_mode: Option<CodexExecutionMode>,
  usage_policy: FactoryCodexUsagePolicy,
  #[serde(default)]
  tool_response_limits: Option<octacity_protocol::FactoryToolResponseLimitsV3>,
  #[serde(default)]
  candidate_capture_tool: Option<ImmutableReference>,
  #[serde(default)]
  reviewer: Option<octacity_server_application::FactoryCodexReviewerPolicy>,
  #[serde(default)]
  capture: Option<CaptureProfile>,
  #[serde(default)]
  protected_tests: Option<octacity_server_application::FactoryProtectedTestAuthoringPolicy>,
  pipeline_node: PipelineNodeId,
  parameters: BTreeMap<String, serde_json::Value>,
  project_permissions: FactoryPermissionSet,
  local_permissions: LocalPermissions,
}

impl FactoryRuntimeProfileCatalog {
  /// Input bound for offline validation of archived catalog records.
  pub const MAX_ARCHIVE_BYTES: usize = 3 * MAX_PROFILE_BYTES;

  /// Projects exact selectors from the same typed command profiles as installation.
  pub fn command_selections(
    bytes: &[u8],
  ) -> Result<Vec<FactoryBuildPipelineSelection>, FactoryRuntimeInstallationError> {
    let invalid = FactoryRuntimeInstallationError::Invalid;
    let profiles: Vec<CommandProfile> = serde_json::from_slice(bytes).map_err(|_| invalid)?;
    profiles
      .into_iter()
      .map(|profile| Ok(profile.native()?.pipeline_contract().selection()))
      .collect()
  }

  /// Fingerprints typed records for recovery deduplication, or names the first invalid collection.
  /// Historical native binding resolution still belongs to installation preflight.
  pub fn archive_record_digests(bytes: &[u8]) -> Result<BTreeMap<&'static str, Vec<FactoryDigest>>, &'static str> {
    use serde_json::{Map, Value};

    fn digests<T: serde::de::DeserializeOwned + Serialize>(
      snapshot: &Map<String, Value>,
      key: &'static str,
    ) -> Result<Vec<FactoryDigest>, &'static str> {
      let Some(records) = snapshot.get(key) else {
        return Ok(Vec::new());
      };
      let records = Vec::<T>::deserialize(records).map_err(|_| key)?;
      records
        .iter()
        .map(|record| {
          let canonical = serde_json::to_vec(record).map_err(|_| key)?;
          Ok(FactoryDigest::sha256(
            "octacity.factory.archive-record.v1",
            &[&canonical],
          ))
        })
        .collect()
    }

    let snapshot = serde_json::from_slice(bytes).map_err(|_| "archive")?;
    Ok(BTreeMap::from([
      ("codex", digests::<CodexProfile>(&snapshot, "codex")?),
      (
        "execution_contracts",
        digests::<ExecutionContractEntry>(&snapshot, "execution_contracts")?,
      ),
      (
        "retained_execution_contracts",
        digests::<ExecutionContractEntry>(&snapshot, "retained_execution_contracts")?,
      ),
    ]))
  }

  /// Reads a stable owner-only regular file without exposing its path or private
  /// content in diagnostics. The same bounded parser validates loaded bytes.
  pub async fn load(path: &std::path::Path) -> Result<Self, FactoryRuntimeInstallationError> {
    Self::load_with_signal_providers(path, &[]).await
  }
  /// Loads the same private catalog while resolving only trusted installed connectors.
  pub async fn load_with_signal_providers(
    path: &std::path::Path,
    providers: &[FactoryRuntimeSignalConnector],
  ) -> Result<Self, FactoryRuntimeInstallationError> {
    let bytes = crate::runtime::assembly::read_private_bytes("Factory profiles", path, MAX_PROFILE_BYTES as u64)
      .await
      .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    Self::parse_json_with_signal_providers(&bytes, providers)
  }
  /// Parses bounded operator-owned JSON. Diagnostics never include private
  /// instructions, permission paths, credentials or decoder source text.
  /// Provider transports are installed separately through DecisionSignalProvider.
  pub fn parse_json(bytes: &[u8]) -> Result<Self, FactoryRuntimeInstallationError> {
    Self::parse_json_with_signal_providers(bytes, &[])
  }

  /// Resolves routing metadata against already installed exact connectors.
  /// This never constructs transports or resolves credentials from task data.
  pub fn parse_json_with_signal_providers(
    bytes: &[u8],
    providers: &[FactoryRuntimeSignalConnector],
  ) -> Result<Self, FactoryRuntimeInstallationError> {
    let (catalog, bindings) = Self::parse_file_json(bytes, providers)?;
    if !bindings.protected_validation.is_empty()
      || !bindings.promotions.is_empty()
      || !bindings.commands.is_empty()
      || !bindings.authors.is_empty()
      || !bindings.protected_validation_evidence.is_empty()
      || !bindings.evaluation_decisions.is_empty()
      || !bindings.delivery.is_empty()
      || !bindings.model_discovery.is_empty()
      || !bindings.issue_status_actions.is_empty()
      || !bindings.issue_classification_actions.is_empty()
    {
      return Err(FactoryRuntimeInstallationError::Invalid);
    }
    Ok(catalog)
  }
  fn parse_file_json(
    bytes: &[u8],
    providers: &[FactoryRuntimeSignalConnector],
  ) -> Result<(Self, FileBindings), FactoryRuntimeInstallationError> {
    use FactoryRuntimeInstallationError::Invalid;
    if bytes.len() > MAX_PROFILE_BYTES || providers.len() > MAX_FACTORY_EXECUTOR_BINDINGS {
      return Err(Invalid);
    }
    for (index, provider) in providers.iter().enumerate() {
      if providers[..index].iter().any(|previous| {
        previous.capability() == provider.capability() && previous.credential_profile() == provider.credential_profile()
      }) {
        return Err(Invalid);
      }
    }
    let file: CatalogFile =
      serde_json::from_slice(bytes).map_err(|error| FactoryRuntimeInstallationError::CatalogSchema {
        line: error.line(),
        column: error.column(),
      })?;
    if file.version != 1 {
      return Err(Invalid);
    }
    for (collection, actual) in [
      ("projects", file.projects.len()),
      ("codex", file.codex.len()),
      (
        "execution_contracts",
        file.execution_contracts.len() + file.retained_execution_contracts.len(),
      ),
      ("signals", file.signals.len()),
      (
        "issue_actions",
        file.issue_status_actions.len() + file.issue_classification_actions.len(),
      ),
      ("profile_selectors", file.profile_selectors.len()),
      ("tool_risk", file.tool_risk.len()),
      ("review_planning", file.review_planning.len()),
      ("evaluation_decisions", file.evaluation_decisions.len()),
      (
        "protected_validation_evidence",
        file.protected_validation_evidence.len(),
      ),
      ("delivery", file.delivery.len()),
      ("commands", file.commands.len()),
      ("protected_test_authors", file.protected_test_authors.len()),
      ("promotions", file.promotions.len()),
      ("protected_validation", file.protected_validation.len()),
    ] {
      if actual > MAX_FACTORY_EXECUTOR_BINDINGS {
        return Err(FactoryRuntimeInstallationError::CatalogLimit {
          collection,
          actual,
          limit: MAX_FACTORY_EXECUTOR_BINDINGS,
        });
      }
    }
    let mut issue_action_identities = BTreeSet::new();
    for action in file
      .issue_status_actions
      .iter()
      .chain(&file.issue_classification_actions)
    {
      octacity_server_application::ManagementActor::authenticated(&action.principal).map_err(|_| Invalid)?;
      if !issue_action_identities.insert(&action.identity) {
        return Err(Invalid);
      }
    }
    let mut model_discovery = Vec::new();
    let projects = file
      .projects
      .into_iter()
      .map(|project| {
        let metadata: Vec<_> = project
          .references
          .iter()
          .filter_map(|choice| {
            choice
              .metadata
              .clone()
              .map(|metadata| (choice.kind, choice.alias.clone(), metadata))
          })
          .collect();
        let mut choices = FactoryConfigurationChoices::try_new_installation(FactoryConfigurationChoiceEntries {
          references: project
            .references
            .into_iter()
            .map(|choice| FactoryReferenceChoice {
              kind: choice.kind,
              alias: choice.alias,
              reference: choice.reference,
            })
            .collect(),
          build_configurations: project
            .build_configurations
            .into_iter()
            .map(|choice| (choice.alias, choice.reference))
            .collect(),
        })
        .map_err(|error| match error {
          FactoryError::DuplicateChoiceAlias { kind } => FactoryRuntimeInstallationError::ChoiceAliasDuplicate { kind },
          _ => Invalid,
        })?;
        for (kind, alias, metadata) in metadata {
          // Routing contracts are derived from bindings, not another file declaration.
          if metadata.decision_signal.is_some() {
            return Err(Invalid);
          }
          choices = choices
            .with_choice_metadata(kind, alias, metadata)
            .map_err(|_| Invalid)?;
        }
        if choices.issue_classification().is_some_and(|(plugin, _)| {
          !file
            .issue_classification_actions
            .iter()
            .any(|writer| &writer.identity == plugin)
        }) {
          return Err(Invalid);
        }
        for (alias, declaration) in project.role_profiles {
          if declaration.ceiling.build_configuration.project_id() != project.project_id
            || !choices
              .entries()
              .build_configurations
              .iter()
              .any(|(_, reference)| reference == &declaration.ceiling.build_configuration)
          {
            return Err(Invalid);
          }
          if let Some(discovery) = declaration.model_discovery {
            model_discovery.push((project.project_id, alias.clone(), discovery));
          }
          let local_permissions =
            LocalPermissionCeiling::try_new(declaration.ceiling.permissions.clone(), declaration.enforcement)
              .map_err(|_| Invalid)?;
          choices = choices
            .with_role_profile_capability(
              alias.clone(),
              FactoryRoleProfileCapability {
                mcp_required_environment: Default::default(),
                model_catalog: None,
                ceiling: declaration.ceiling,
                parameters: declaration.parameters,
                public_environment: declaration.public_environment,
                local_permissions,
              },
            )
            .map_err(|_| Invalid)?;
          if let Some(support) = declaration.settings_support {
            choices = choices
              .with_runtime_settings_support(alias, support.resolve()?)
              .map_err(|_| Invalid)?;
          }
        }
        Ok((project.project_id, choices))
      })
      .collect::<Result<_, FactoryRuntimeInstallationError>>()?;
    let scoped_profiles = file
      .codex
      .iter()
      .filter(|profile| matches!(profile.execution_mode, Some(CodexExecutionMode::ScopedValidation)))
      .map(|profile| (profile.toolchain.model.clone(), profile.build_configuration.clone()))
      .collect::<Vec<_>>();
    let mut codex: Vec<FactoryCodexBuildProfile> = file
      .codex
      .into_iter()
      .map(|profile| {
        if let Some(limits) = profile.tool_response_limits {
          limits.validate().map_err(|_| Invalid)?;
        }
        if profile.mcp_configurations.len() > MAX_FACTORY_ROLE_PROFILE_ENTRIES {
          return Err(Invalid);
        }
        let mcp_configurations = profile
          .mcp_configurations
          .into_iter()
          .map(|configuration| configuration.resolve()?.try_into().map_err(|_| Invalid))
          .collect::<Result<_, FactoryRuntimeInstallationError>>()?;
        let capture = profile
          .capture
          .map(|capture| FactoryCodexCapturePolicy::new(capture.tool, capture.instruction).map_err(|_| Invalid))
          .transpose()?;
        let consumer = match (profile.execution_mode, profile.credential_purpose, capture.is_some()) {
          (None, FactoryCredentialPurpose::Evaluator, false) => FactoryCredentialConsumer::ReadOnlyReview,
          (None, FactoryCredentialPurpose::Model, true) => FactoryCredentialConsumer::CodingNode,
          (
            Some(CodexExecutionMode::ProtectedTools | CodexExecutionMode::ScopedValidation),
            FactoryCredentialPurpose::Model,
            false,
          ) if profile.candidate_capture_tool.is_none() && profile.tool_response_limits.is_some() => {
            FactoryCredentialConsumer::ToolReasoning
          }
          _ => return Err(Invalid),
        };
        Ok(FactoryCodexBuildProfile {
          authentication: profile.authentication,
          mcp_configurations,
          toolchain: FactoryTaskToolchain {
            plugin: profile.toolchain.plugin,
            executable: profile.toolchain.executable,
            model: profile.toolchain.model,
          },
          build_configuration: profile.build_configuration,
          instructions: profile.instructions,
          credentials: profile.credentials,
          consumer,
          usage_policy: profile.usage_policy,
          tool_risk: None,
          tool_response_limits: profile.tool_response_limits,
          reviewer: profile.reviewer,
          candidate_capture_tool: profile.candidate_capture_tool,
          capture,
          protected_tests: profile.protected_tests,
          pipeline_node: profile.pipeline_node,
          parameters: profile.parameters,
          project_permissions: profile.project_permissions,
          local_permissions: LocalPermissionCeiling::try_new(
            profile.local_permissions.grants,
            profile.local_permissions.enforceable,
          )
          .map_err(|_| Invalid)?,
        })
      })
      .collect::<Result<_, FactoryRuntimeInstallationError>>()?;
    let signals = file
      .signals
      .into_iter()
      .map(|profile| {
        let provider = providers
          .iter()
          .find(|provider| {
            provider.capability() == &profile.plan.capability
              && provider.credential_profile() == &profile.credential_profile
          })
          .ok_or(Invalid)?
          .provider()
          .clone();
        let binding = FactoryDecisionSignalNodeBinding {
          action: profile.action,
          project_id: profile.project_id,
          input_schema: profile.input_schema,
          plan: profile.plan,
          baseline_route: profile.baseline_route,
          credential_profile: profile.credential_profile,
          network_host: NetworkHost::new(profile.network_host).map_err(|_| Invalid)?,
          project_permissions: profile.project_permissions,
          local_permissions: LocalPermissionCeiling::try_new(
            profile.local_permissions.grants,
            profile.local_permissions.enforceable,
          )
          .map_err(|_| Invalid)?,
          outputs: profile
            .outputs
            .into_iter()
            .map(|output| FactoryDecisionSignalNodeOutput {
              disposition: output.disposition,
              outcome: output.outcome,
              schema: output.schema,
              projection: output.projection,
            })
            .collect(),
        }
        .pin_policy()
        .map_err(|_| Invalid)?;
        Ok(crate::runtime::FactoryRuntimeSignalProfile {
          provider,
          bindings: vec![binding],
        })
      })
      .collect::<Result<_, FactoryRuntimeInstallationError>>()?;
    let profile_selectors = file
      .profile_selectors
      .into_iter()
      .map(|profile| {
        let provider = providers
          .iter()
          .find(|provider| {
            provider.capability() == &profile.plan.capability
              && provider.credential_profile() == &profile.credential_profile
          })
          .ok_or(Invalid)?
          .provider()
          .clone();
        octacity_server_application::FactoryProfileSelector {
          selection_policy: profile.selection_policy,
          project_id: profile.project_id,
          plan: profile.plan,
          baseline: profile.baseline,
          provider,
          credential_profile: Some(profile.credential_profile),
          project_permissions: profile.project_permissions,
          local_permissions: LocalPermissionCeiling::try_new(
            profile.local_permissions.grants,
            profile.local_permissions.enforceable,
          )
          .map_err(|_| Invalid)?,
        }
        .pin_policy()
        .map_err(|_| Invalid)
      })
      .collect::<Result<Vec<_>, FactoryRuntimeInstallationError>>()?;
    let tool_risk: Vec<FactoryToolRiskNodeProfile> = file
      .tool_risk
      .into_iter()
      .map(|profile| {
        let provider = providers
          .iter()
          .find(|provider| {
            provider.capability() == &profile.plan.capability
              && provider.credential_profile() == &profile.credential_profile
          })
          .ok_or(Invalid)?
          .provider()
          .clone();
        let binding = FactoryToolRiskBinding {
          project_id: profile.project_id,
          plan: profile.plan,
          mapping: profile.mapping,
          max_calls: profile.max_calls,
          credential_profile: profile.credential_profile,
          network_host: NetworkHost::new(profile.network_host).map_err(|_| Invalid)?,
          project_permissions: profile.project_permissions,
          local_permissions: LocalPermissionCeiling::try_new(
            profile.local_permissions.grants,
            profile.local_permissions.enforceable,
          )
          .map_err(|_| Invalid)?,
        };
        binding.policy_digest().map_err(|_| Invalid)?;
        Ok(FactoryToolRiskNodeProfile {
          provider,
          binding,
          base_task_digest: profile.base_task_digest,
          build_configuration: profile.build_configuration,
        })
      })
      .collect::<Result<_, FactoryRuntimeInstallationError>>()?;
    for profile in &mut codex {
      if profile.consumer != FactoryCredentialConsumer::ToolReasoning {
        continue;
      }
      if scoped_profiles.contains(&(profile.toolchain.model.clone(), profile.build_configuration.clone())) {
        continue;
      }
      let base = profile.base_task_digest();
      let mut policies = tool_risk.iter().filter(|policy| {
        policy.base_task_digest == base
          && policy.build_configuration == profile.build_configuration
          && policy.binding.project_id == profile.build_configuration.project_id()
      });
      let policy = policies.next().ok_or(Invalid)?;
      if policies.next().is_some() {
        return Err(Invalid);
      }
      profile.tool_risk = Some(
        octacity_server_application::FactoryCodexToolRiskPolicy::from_binding(&policy.binding).map_err(|_| Invalid)?,
      );
    }
    let mut catalog = Self {
      projects,
      codex,
      signals,
      profile_selectors,
      tool_risk,
      review_planning: file
        .review_planning
        .into_iter()
        .map(|entry| {
          let profile = entry.profile;
          (
            entry.identity,
            FactoryReviewPlanningProfile {
              action: profile.action,
              ready: profile.ready,
              escalation: profile.escalation,
              purpose: profile.purpose,
              criterion_packs: profile.criterion_packs,
              branches: profile.branches,
              policy: profile.policy,
              data_handling: profile.data_handling,
              capabilities: profile.capabilities,
            },
          )
        })
        .collect(),
      executors: vec![],
    };
    catalog.validate(0)?;
    let commands = file
      .commands
      .into_iter()
      .map(CommandProfile::native)
      .collect::<Result<Vec<_>, _>>()?;
    validate_command_choices(&catalog, &commands)?;
    if commands.iter().any(|profile| profile.requires_protected_tests()) {
      return Err(Invalid);
    }
    let authors = file
      .protected_test_authors
      .into_iter()
      .map(|entry| {
        let command = entry.command.native()?;
        validate_command_choices(&catalog, std::slice::from_ref(&command))?;
        octacity_server_application::FactoryProtectedTestAuthoringProfile::new(command, entry.policy)
          .map_err(|_| Invalid)
      })
      .collect::<Result<Vec<_>, _>>()?;
    let promotions = file
      .promotions
      .into_iter()
      .map(|entry| {
        let profiles = entry
          .profiles
          .into_iter()
          .map(CommandProfile::native)
          .collect::<Result<Vec<_>, _>>()?;
        if profiles.is_empty() || profiles.len() > MAX_FACTORY_EXECUTOR_BINDINGS {
          return Err(Invalid);
        }
        validate_command_choices(&catalog, &profiles)?;
        if let Some(authority) = entry.deployment_authority {
          let authority = octacity_server_application::FactoryDeploymentCommandAuthority::new(
            authority.identity,
            authority.version,
            authority.environment,
            authority.endpoint,
            authority.credential_profile,
          )
          .map_err(|_| Invalid)?;
          let profiles = profiles
            .into_iter()
            .map(|command| {
              octacity_server_application::FactoryDeploymentCommandProfile::new(command, authority.clone())
                .map_err(|_| Invalid)
            })
            .collect::<Result<Vec<_>, _>>()?;
          Ok(PromotionCommandBinding::Deployment {
            identity: entry.identity,
            profiles,
          })
        } else {
          Ok(PromotionCommandBinding::Builtin {
            identity: entry.identity,
            profiles,
          })
        }
      })
      .collect::<Result<Vec<_>, FactoryRuntimeInstallationError>>()?;
    // Sharing is a file representation only. The native compiler still receives
    // the original program and validates the same task and output identities.
    let programs = file
      .protected_validation_programs
      .into_iter()
      .map(|program| {
        let bytes = serde_json::to_vec(&program).map_err(|_| Invalid)?.len();
        Ok((program, bytes))
      })
      .collect::<Result<Vec<_>, FactoryRuntimeInstallationError>>()?;
    let mut remaining = MAX_SHARED_PROGRAM_BYTES;
    let protected_validation = file
      .protected_validation
      .into_iter()
      .map(|entry| {
        let profiles = entry
          .profiles
          .into_iter()
          .map(|profile| profile.native_with_programs(&programs, &mut remaining))
          .collect::<Result<Vec<_>, _>>()?;
        if profiles.is_empty() || profiles.len() > MAX_FACTORY_EXECUTOR_BINDINGS {
          return Err(Invalid);
        }
        validate_command_choices(&catalog, &profiles)?;
        let mode = match (entry.inputs.capture_tool, entry.facts) {
          (Some(capture_tool), Some(facts)) if profiles.iter().all(|profile| !profile.requires_protected_tests()) => {
            ProtectedValidationMode::Candidate {
              capture_tool,
              facts: Box::new(facts),
            }
          }
          (None, None)
            if profiles.iter().all(|profile| {
              profile.requires_protected_tests()
                && profile.candidate_capture_tool.is_none()
                && profile.outputs.as_slice() == std::slice::from_ref(&entry.report)
            }) =>
          {
            ProtectedValidationMode::BaseObservation
          }
          _ => return Err(Invalid),
        };
        if matches!(mode, ProtectedValidationMode::BaseObservation)
          && profiles.iter().any(|profile| {
            let command = authors.iter().any(|author| {
              author.command().identity == entry.inputs.author_profile
                && author.command().build_configuration.project_id() == profile.build_configuration.project_id()
                && author.policy() == &entry.inputs.policy
                && author.inventory() == &entry.inputs.inventory
                && author.transcript().is_some()
            });
            let model = catalog.codex.iter().any(|author| {
              author.toolchain.model == entry.inputs.author_profile
                && author.build_configuration.project_id() == profile.build_configuration.project_id()
                && author.protected_tests.as_ref().is_some_and(|policy| {
                  policy.policy() == &entry.inputs.policy
                    && policy.inventory() == &entry.inputs.inventory
                    && policy.transcript().is_some()
                })
            });
            !command && !model
          })
        {
          return Err(Invalid);
        }
        Ok(ValidationCommandBinding {
          profiles,
          author_profile: entry.inputs.author_profile,
          policy: entry.inputs.policy,
          inventory: entry.inputs.inventory,
          accepts_supplement: entry.inputs.accepts_supplement,
          report: entry.report,
          mode,
        })
      })
      .collect::<Result<Vec<_>, FactoryRuntimeInstallationError>>()?;
    let bindings = FileBindings {
      issue_status_actions: file.issue_status_actions,
      issue_classification_actions: file.issue_classification_actions,
      model_discovery,
      protected_validation,
      promotions,
      commands,
      authors,
      protected_validation_evidence: file.protected_validation_evidence,
      evaluation_decisions: file
        .evaluation_decisions
        .into_iter()
        .map(EvaluationDecisionEntry::native)
        .collect::<Result<_, _>>()?,
      delivery: file.delivery,
    };
    let natives = bindings.pipeline_contracts(&catalog);
    for native in &natives {
      crate::runtime::factory::factory_profiles::install_pipeline_contract(&mut catalog.projects, native.clone());
    }
    for declaration in &file.execution_contracts {
      declaration.apply(&mut catalog.projects, &natives, false)?;
    }
    for retained in &file.retained_execution_implementations {
      super::factory_execution_contract_file::apply_retained(retained, &mut catalog.projects, &natives)?;
    }
    for declaration in file.retained_execution_contracts.iter().rev() {
      declaration.apply(&mut catalog.projects, &natives, true)?;
    }
    Ok((catalog, bindings))
  }
}

impl FileBindings {
  fn pipeline_contracts(&self, catalog: &FactoryRuntimeProfileCatalog) -> Vec<FactoryBuildPipelineContract> {
    use octacity_server_factory::{EvidenceOutputKind, FactoryProtectedTestBuildContract};
    let commands = self.commands.iter().map(|profile| profile.pipeline_contract());
    let authors = self.authors.iter().map(|profile| {
      let mut contract = profile.command().pipeline_contract();
      let report = profile
        .command()
        .outputs
        .iter()
        .find(|output| output.output_kind() == EvidenceOutputKind::Report)
        .expect("qualified protected test author has one public handoff");
      contract.protected_tests = Some(FactoryProtectedTestBuildContract::Author {
        result_output: report.kind().clone(),
        inventory: profile.inventory().clone(),
        classes: profile.policy().coverage().classes().to_vec(),
      });
      contract
    });
    let verifiers = self.protected_validation.iter().flat_map(|binding| {
      binding.profiles.iter().map(|profile| {
        let mut contract = profile.pipeline_contract();
        contract.protected_tests = Some(FactoryProtectedTestBuildContract::Verifier {
          author_profile: binding.author_profile.clone(),
          inventory: binding.inventory.clone(),
          accepts_supplement: binding.accepts_supplement,
        });
        contract
      })
    });
    let mut natives = commands.chain(authors).chain(verifiers).collect::<Vec<_>>();
    for binding in &self.promotions {
      match binding {
        PromotionCommandBinding::Builtin { profiles, .. } => {
          for profile in profiles {
            natives.push(profile.pipeline_contract());
          }
        }
        PromotionCommandBinding::Deployment { profiles, .. } => {
          for profile in profiles {
            natives.push(profile.command().pipeline_contract());
          }
        }
      }
    }
    natives.extend(catalog.codex.iter().map(|profile| profile.pipeline_contract()));
    let mut unique = Vec::new();
    for native in natives {
      if !unique.contains(&native) {
        unique.push(native);
      }
    }
    unique
  }
}

fn validate_command_choices(
  catalog: &FactoryRuntimeProfileCatalog,
  profiles: &[octacity_server_application::FactoryCommandBuildProfile],
) -> Result<(), FactoryRuntimeInstallationError> {
  if profiles.iter().any(|profile| {
    !catalog.projects.iter().any(|(project, choices)| {
      *project == profile.build_configuration.project_id()
        && choices
          .entries()
          .build_configurations
          .iter()
          .any(|(_, reference)| reference == &profile.build_configuration)
    })
  }) {
    return Err(FactoryRuntimeInstallationError::Invalid);
  }
  Ok(())
}
