//! Qualified Codex compilation into the existing ordinary Build boundary.
use crate::{
  BuildExecutionContextSource, FactoryBuildMaterializer, FactoryBuildPolicyLayers, FactoryCodexCandidateReaderFactory,
  FactoryCodexFlowCompilationOptions, FactoryExecutionClock, FactoryExecutionDocument, FactoryExecutionInputPublisher,
  FactoryManagedBuildInput, FactoryManagedSourcePlan, FactoryNodeContextSource, OrdinaryBuildApplicationError,
  compile_codex_flow_task_with_options,
};
use async_trait::async_trait;
use octacity_artifact_store::ArtifactBytePublisher;
use octacity_server_domain::{PipelineNodeId, Timestamp};
use octacity_server_factory::{
  AdmittedFlow, BuildConfigurationRef, FactoryClaimOwnership, FactoryCredentialConsumer, FactoryCredentialProfiles,
  FactoryCredentialPurpose, FactoryPermissionSet, FactoryTaskToolchain, FactoryText, FlowBuildIntent,
  FlowPreparationFailure, LocalPermissionCeiling,
};
use octacity_server_store::{AcceptFactoryBuild, FactoryExecutionInputStore};
use std::{collections::BTreeMap, sync::Arc};

/// Installed trusted producer capture, independent of candidate consumer pins.
/// This policy grants no model command or protected-tool authority and does not
/// qualify a backend. Placement separately requires a qualified workspace route.
#[derive(Clone)]
pub struct FactoryCodexCapturePolicy {
  tool: octacity_server_factory::ImmutableReference,
  instruction: octacity_protocol::ChangeSetCaptureV3,
}
impl FactoryCodexCapturePolicy {
  /// Freezes the independently installed implementation and deterministic limits.
  pub fn new(
    tool: octacity_server_factory::ImmutableReference,
    instruction: octacity_protocol::ChangeSetCaptureV3,
  ) -> Result<Self, crate::CodexCompilationError> {
    use crate::factory::codex::factory_codex_contract::{CODEX_RUN_PROVENANCE, CODEX_RUN_RESULT, CODEX_RUN_TRACE};
    instruction
      .validate_template()
      .map_err(|_| crate::CodexCompilationError::CandidateWriteAccess)?;
    if instruction.observation.as_ref().is_some_and(|observation| {
      [CODEX_RUN_PROVENANCE, CODEX_RUN_RESULT, CODEX_RUN_TRACE].contains(&observation.name.as_str())
    }) {
      return Err(crate::CodexCompilationError::MissingAuthority);
    }
    if let Some(output) = &instruction.observation {
      // Protocol versions are bounded text; Flow schema references require a
      // canonical key. Reject incompatible installation metadata before authoring.
      output
        .schema
        .version
        .parse::<octacity_server_factory::FactoryKey>()
        .map_err(|_| crate::CodexCompilationError::MissingAuthority)?;
    }
    Ok(Self { tool, instruction })
  }
  /// Implementation whose exact pin must match declared trusted capture evidence.
  pub fn tool(&self) -> &octacity_server_factory::ImmutableReference {
    &self.tool
  }
  /// Validated instruction later signed with the exact admitted source paths.
  pub fn instruction(&self) -> &octacity_protocol::ChangeSetCaptureV3 {
    &self.instruction
  }
  /// Compiler-owned output defaults for common Role/Profile authoring. Artifact
  /// schema pins describe the versioned protocol media contract; observation
  /// Reports retain the exact independently installed data schema.
  fn evidence(
    &self,
    plugin: &octacity_server_factory::ImmutableReference,
  ) -> Vec<octacity_server_factory::EvidenceRequirement> {
    use octacity_protocol::{
      CHANGE_SET_BUNDLE_MEDIA_TYPE, CHANGE_SET_BUNDLE_OUTPUT, CHANGE_SET_MANIFEST_MEDIA_TYPE,
      CHANGE_SET_MANIFEST_OUTPUT, CHANGE_SET_PATCH_MEDIA_TYPE, CHANGE_SET_PATCH_OUTPUT,
    };
    use octacity_server_factory::{EvidenceOutputKind, EvidenceRequirement, FactoryDigest, ImmutableReference};
    let mut outputs = vec![
      (CHANGE_SET_BUNDLE_OUTPUT, CHANGE_SET_BUNDLE_MEDIA_TYPE),
      (CHANGE_SET_MANIFEST_OUTPUT, CHANGE_SET_MANIFEST_MEDIA_TYPE),
    ];
    if self.instruction.patch_max_bytes.is_some() {
      outputs.push((CHANGE_SET_PATCH_OUTPUT, CHANGE_SET_PATCH_MEDIA_TYPE));
    }
    let mut evidence: Vec<_> = outputs
      .into_iter()
      .map(|(name, media)| {
        EvidenceRequirement::new(
          name.parse().expect("protocol capture output key"),
          EvidenceOutputKind::Artifact,
          ImmutableReference::new(
            name.parse().expect("protocol capture output key"),
            "v1".parse().expect("protocol version"),
            FactoryDigest::content_sha256(media.as_bytes()),
          ),
          self.tool.clone(),
          plugin.clone(),
        )
      })
      .collect();
    if let Some(output) = &self.instruction.observation {
      evidence.push(EvidenceRequirement::new(
        output.name.parse().expect("validated observation key"),
        EvidenceOutputKind::Report,
        ImmutableReference::new(
          output.schema.identity.parse().expect("validated observation identity"),
          output.schema.version.parse().expect("validated observation version"),
          output.schema.sha256.parse().expect("validated observation digest"),
        ),
        self.tool.clone(),
        plugin.clone(),
      ));
    }
    evidence
  }
  pub(crate) fn task_digest(
    &self,
    base: octacity_server_factory::FactoryDigest,
  ) -> octacity_server_factory::FactoryDigest {
    let bytes = serde_json::to_vec(&(&self.tool, &self.instruction))
      .expect("validated capture policy has a canonical JSON encoding");
    octacity_server_factory::FactoryDigest::sha256(
      "octacity.factory.codex.capture-policy.v1",
      &[&base.as_bytes(), &bytes],
    )
  }
  /// Narrows the signed instruction to the admitted step without changing the
  /// installed policy used to identify the native compiler's task.
  pub(crate) fn for_intent(&self, intent: &FlowBuildIntent) -> Result<Self, crate::CodexCompilationError> {
    use crate::CodexCompilationError::MissingAuthority;
    let paths = intent.profile().capture_write_paths.as_ref().ok_or(MissingAuthority)?;
    let ceiling = self
      .instruction
      .policy
      .allowed_path_prefixes
      .iter()
      .map(octacity_server_factory::FactoryRepositoryPath::new)
      .collect::<Result<Vec<_>, _>>()
      .map_err(|_| MissingAuthority)?;
    if paths
      .iter()
      .any(|path| !ceiling.iter().any(|parent| path.is_within(parent)))
    {
      return Err(MissingAuthority);
    }
    let mut instruction = self.instruction.clone();
    instruction.retained_paths = intent
      .input()
      .context()
      .map(|context| {
        context
          .retained_deliverable_paths()
          .iter()
          .map(|path| path.as_str().to_owned())
          .collect()
      })
      .unwrap_or_default();
    instruction.policy.allowed_path_prefixes = paths.iter().map(|path| path.as_str().to_owned()).collect();
    if instruction.commit_style.is_some() {
      // Recovery uses the same durable attempt time, independent of the current clock.
      instruction.committed_at =
        u64::try_from(intent.node().started_at().unix_millis() / 1000).map_err(|_| MissingAuthority)?;
    }
    instruction.validate().map_err(|_| MissingAuthority)?;
    Ok(Self {
      tool: self.tool.clone(),
      instruction,
    })
  }

  pub(crate) fn validate_intent(
    &self,
    intent: &FlowBuildIntent,
    admitted: &AdmittedFlow,
  ) -> Result<(), crate::CodexCompilationError> {
    use crate::CodexCompilationError::MissingAuthority;
    use octacity_protocol::{CHANGE_SET_BUNDLE_OUTPUT, CHANGE_SET_MANIFEST_OUTPUT, CHANGE_SET_PATCH_OUTPUT};
    let selected = self.for_intent(intent)?;
    crate::factory::execution::factory_build_materialization::factory_capture_source_paths(
      intent,
      Some(selected.instruction()),
    )
    .map_err(|_| MissingAuthority)?;
    let binding = intent.admitted_binding(admitted).map_err(|_| MissingAuthority)?;
    let mut required = vec![CHANGE_SET_BUNDLE_OUTPUT, CHANGE_SET_MANIFEST_OUTPUT];
    if self.instruction.patch_max_bytes.is_some() {
      required.push(CHANGE_SET_PATCH_OUTPUT);
    }
    if required.into_iter().any(|name| {
      !binding.evidence.iter().any(|evidence| {
        evidence.kind().as_str() == name
          && evidence.output_kind() == octacity_server_factory::EvidenceOutputKind::Artifact
          && evidence.tool() == &self.tool
          && evidence.plugin() == &intent.profile().plugin
      })
    }) {
      return Err(MissingAuthority);
    }
    if let Some(observation) = &self.instruction.observation
      && !binding.evidence.iter().any(|evidence| {
        evidence.kind().as_str() == observation.name
          && evidence.output_kind() == octacity_server_factory::EvidenceOutputKind::Report
          && evidence.schema().identity().as_str() == observation.schema.identity
          && evidence.schema().version().as_str() == observation.schema.version
          && evidence.schema().digest().to_string() == observation.schema.sha256
          && admitted.data_schema(evidence.schema()).is_some()
          && evidence.tool() == &self.tool
          && evidence.plugin() == &intent.profile().plugin
      })
    {
      return Err(MissingAuthority);
    }
    Ok(())
  }
}

/// Exact independent evaluator policy selected by the operator installation.
/// Its task pin is separate from ordinary readonly model observations.
#[derive(Clone, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryCodexReviewerPolicy {
  /// Immutable evaluator identity selected by the frozen Evaluation Plan.
  pub evaluator: octacity_server_factory::ImmutableReference,
}
impl FactoryCodexReviewerPolicy {
  pub(crate) fn task_digest(
    &self,
    base: octacity_server_factory::FactoryDigest,
  ) -> octacity_server_factory::FactoryDigest {
    let bytes = serde_json::to_vec(self).expect("typed evaluator policy has a canonical JSON encoding");
    octacity_server_factory::FactoryDigest::sha256(
      "octacity.factory.codex.reviewer-policy.v1",
      &[&base.as_bytes(), &bytes],
    )
  }
}

/// Operator-installed execution identity and independent permission ceilings.
/// No logical Flow or node name selects these instructions or credential purpose.
#[derive(Clone)]
pub struct FactoryCodexBuildProfile {
  /// Installed authentication method; no credential bytes enter this profile.
  pub authentication: crate::FactoryCodexAuthentication,
  /// Immutable installed MCP transport versions; selection grants no additional authority.
  pub mcp_configurations: Vec<crate::FactoryCodexMcpConfiguration>,
  /// Exact installed executable, plugin and model, independent of Flow names.
  pub toolchain: FactoryTaskToolchain,
  /// Exact immutable ordinary Build Configuration authorized for this capability.
  pub build_configuration: BuildConfigurationRef,
  /// Installed instructions with the exact declared task digest.
  pub instructions: FactoryText,
  /// Separate credential purposes; contains no credential material.
  pub credentials: FactoryCredentialProfiles,
  /// Trusted purpose assigned by the installation.
  pub consumer: FactoryCredentialConsumer,
  /// Explicit cost basis frozen in the protected invocation documents.
  pub usage_policy: crate::FactoryCodexUsagePolicy,
  /// Exact server-only tool-risk pin and finite provider resource reservation.
  /// Provider credentials and API data never enter the ordinary Job profile.
  pub tool_risk: Option<crate::FactoryCodexToolRiskPolicy>,
  /// Explicit signed reader byte quotas; absent on tool-free profiles.
  pub tool_response_limits: Option<octacity_protocol::FactoryToolResponseLimitsV3>,
  /// Trusted capture implementation accepted for this consumer's retained source.
  /// This deployment metadata grants no capture or model command authority.
  pub candidate_capture_tool: Option<octacity_server_factory::ImmutableReference>,
  /// Explicit independent review role; ordinary readonly tasks retain `None`.
  pub reviewer: Option<FactoryCodexReviewerPolicy>,
  /// Independent trusted producer capture policy; absent on readonly profiles.
  pub capture: Option<FactoryCodexCapturePolicy>,
  /// Private deliverables of a read-only protected-test author.
  pub protected_tests: Option<crate::FactoryProtectedTestAuthoringPolicy>,
  /// Explicit qualified single-job Pipeline node; any valid identifier is accepted.
  pub pipeline_node: PipelineNodeId,
  /// Bounded ordinary Build parameters selected by the installation.
  pub parameters: BTreeMap<String, serde_json::Value>,
  /// Installed Project-owned Factory permission ceiling.
  pub project_permissions: FactoryPermissionSet,
  /// Qualified backend's enforceable permission ceiling.
  pub local_permissions: LocalPermissionCeiling,
}

impl FactoryCodexBuildProfile {
  /// Installation metadata shared with readiness and the materializer's shape check.
  pub fn pipeline_contract(&self) -> octacity_server_factory::FactoryBuildPipelineContract {
    let result_output: octacity_server_factory::FactoryKey = if self.protected_tests.is_some() {
      super::factory_codex::PROTECTED_TEST_HANDOFF
    } else {
      crate::factory::codex::factory_codex_contract::CODEX_RUN_RESULT
    }
    .parse()
    .expect("native output key");
    octacity_server_factory::FactoryBuildPipelineContract {
      execution_contract: None,
      protected_tests: self.protected_tests.as_ref().map(|policy| {
        octacity_server_factory::FactoryProtectedTestBuildContract::Author {
          result_output: result_output.clone(),
          inventory: policy.inventory().clone(),
          classes: policy.policy().coverage().classes().to_vec(),
        }
      }),
      command: None,
      build_configuration: self.build_configuration.clone(),
      tool: self.toolchain.executable.clone(),
      plugin: self.toolchain.plugin.clone(),
      model_or_tool: self.toolchain.model.clone(),
      pipeline_node: self.pipeline_node.clone(),
      compilation: Some(octacity_server_factory::FactoryBuildCompilationContract {
        capture_commit_style: self
          .capture
          .as_ref()
          .and_then(|capture| capture.instruction().commit_style),
        permissions: Some(self.project_permissions.clone()),
        scoped_validation: self.consumer == FactoryCredentialConsumer::ToolReasoning && self.tool_risk.is_none(),
        capture_write_paths: self.capture.as_ref().map(|capture| {
          capture
            .instruction()
            .policy
            .allowed_path_prefixes
            .iter()
            .map(|path| {
              octacity_server_factory::FactoryRepositoryPath::new(path).expect("validated installed capture path")
            })
            .collect()
        }),
        task_digest: self.task_digest(),
        role_profiles: true,
        requires_task_context: true,
        result_output: result_output.clone(),
        result_output_kind: octacity_server_factory::EvidenceOutputKind::Report,
        mcp_result_tool: self
          .protected_tests
          .is_none()
          .then(crate::factory_mcp_evidence_verifier),
        evidence: self
          .protected_tests
          .iter()
          .map(|policy| policy.inventory().clone())
          .chain(
            self
              .capture
              .iter()
              .flat_map(|capture| capture.evidence(&self.toolchain.plugin)),
          )
          .collect(),
      }),
    }
  }

  /// Exact installed compilation policy retained alongside older policy versions.
  pub fn task_digest(&self) -> octacity_server_factory::FactoryDigest {
    super::factory_codex::candidate_capture_task_digest(self.legacy_task_digest(), self.candidate_capture_tool.as_ref())
  }

  fn legacy_task_digest(&self) -> octacity_server_factory::FactoryDigest {
    let base = self.base_task_digest();
    let selected = self.tool_risk.map_or(base, |policy| policy.task_digest(base));
    let selected = self
      .capture
      .as_ref()
      .map_or(selected, |capture| capture.task_digest(selected));
    let selected = self
      .reviewer
      .as_ref()
      .map_or(selected, |reviewer| reviewer.task_digest(selected));
    self.protected_tests.as_ref().map_or(selected, |policy| {
      crate::codex_protected_test_task_digest(selected, policy)
    })
  }
  /// Installed model task before the separately pinned provider allocation.
  pub fn base_task_digest(&self) -> octacity_server_factory::FactoryDigest {
    self
      .authentication
      .task_digest(crate::factory::codex::factory_codex::codex_response_policy_digest(
        crate::codex_flow_task_digest(
          &self.instructions,
          self.credentials.profile(self.consumer.purpose()),
          self.consumer,
          &self.usage_policy,
        ),
        self.tool_response_limits,
      ))
  }
  /// Reports whether this profile can consume a verified candidate. Writable
  /// consumers also pin the original capture tool and their own scoped capture.
  pub fn permits_candidate_context(&self) -> bool {
    self.tool_risk.is_none()
      && match self.consumer {
        FactoryCredentialConsumer::ReadOnlyReview => self.capture.is_none(),
        FactoryCredentialConsumer::CodingNode => {
          self.capture.is_some() && self.candidate_capture_tool.is_some() && self.tool_response_limits.is_none()
        }
        _ => false,
      }
  }
  fn matches_binding(&self, intent: &FlowBuildIntent) -> bool {
    intent.profile().tool == self.toolchain.executable
      && intent.profile().plugin == self.toolchain.plugin
      && intent.profile().model_or_tool == self.toolchain.model
      && intent.profile().build_configuration == self.build_configuration
  }

  /// Selects the installed profile for the frozen Build, including legacy intents
  /// whose task identity predates the candidate capture pin.
  pub async fn select_for_intent<'a>(
    profiles: &'a [Self],
    intent: &FlowBuildIntent,
    role: Option<&octacity_server_factory::FactoryRoleProfile>,
    candidate_context: Option<&dyn FactoryCodexCandidateReaderFactory>,
  ) -> Result<Option<&'a Self>, crate::ApplicationError> {
    let invalid = crate::ApplicationError::invalid;
    let matches_digest = |digest| {
      intent.profile().task_digest == role.map_or(digest, |role| crate::factory_role_task_digest(digest, role))
    };
    let has_candidate = intent
      .input()
      .context()
      .is_some_and(|context| context.subject().candidate().is_some());
    let matching = profiles.iter().filter(|profile| {
      profile.matches_binding(intent)
        && (!has_candidate || (profile.permits_candidate_context() && profile.candidate_capture_tool.is_some()))
    });
    let mut exact = matching.clone().filter(|profile| matches_digest(profile.task_digest()));
    if let Some(profile) = exact.next() {
      return if exact.next().is_none() {
        Ok(Some(profile))
      } else {
        Err(invalid())
      };
    }
    let mut legacy = matching.filter(|profile| matches_digest(profile.legacy_task_digest()));
    let Some(first) = legacy.next() else {
      return Ok(None);
    };
    let Some(second) = legacy.next() else {
      return Ok(Some(first));
    };
    // Only legacy identities can share a digest across different capture pins.
    // Resolve the pin from the retained producer, never from installation order.
    let tool = candidate_context
      .ok_or_else(invalid)?
      .retained_capture_tool(intent)
      .await?;
    let mut pinned = [first, second]
      .into_iter()
      .chain(legacy)
      .filter(|profile| profile.candidate_capture_tool.as_ref() == Some(&tool));
    let profile = pinned.next().ok_or_else(invalid)?;
    if pinned.next().is_some() {
      return Err(invalid());
    }
    Ok(Some(profile))
  }

  /// Rejects unqualified package selections and authority before installing an executor.
  /// Actual immutable configuration and current owner checks still run per operation.
  pub fn validate_installation(
    &self,
    approved: &crate::JobSpecToolchainPolicy,
  ) -> Result<(), crate::CodexCompilationError> {
    use crate::CodexCompilationError;
    use crate::factory::codex::factory_codex_contract::{
      CODEX_EXECUTABLE_IDENTITY, CODEX_PLUGIN_IDENTITY, CODEX_RUN_PROVENANCE, CODEX_RUN_RESULT, CODEX_RUN_TRACE,
    };
    if self.mcp_configurations.len() > octacity_server_factory::MAX_FACTORY_ROLE_PROFILE_ENTRIES {
      return Err(CodexCompilationError::UnsupportedToolchain);
    }
    for configuration in &self.mcp_configurations {
      configuration.validate()?;
    }
    approved
      .validate()
      .map_err(|_| CodexCompilationError::UnsupportedToolchain)?;
    if self.toolchain.plugin.identity().as_str() != CODEX_PLUGIN_IDENTITY
      || !self.usage_policy.matches_authentication(self.authentication)
      || !self.usage_policy.matches_model(&self.toolchain.model)
      || self.toolchain.executable.identity().as_str() != CODEX_EXECUTABLE_IDENTITY
      || approved.octa.plugin_digests.get(CODEX_PLUGIN_IDENTITY) != Some(&self.toolchain.plugin.digest().to_string())
    {
      return Err(CodexCompilationError::UnsupportedToolchain);
    }
    let permissions = &self.project_permissions;
    if self.reviewer.is_some()
      && (self.consumer != FactoryCredentialConsumer::ReadOnlyReview
        || self.candidate_capture_tool.is_none()
        || self.capture.is_some()
        || self.tool_risk.is_some()
        || self.tool_response_limits.is_some()
        || permissions.tools().next().is_some())
    {
      return Err(CodexCompilationError::ReviewerBindings);
    }
    let protected_tools = self.consumer == FactoryCredentialConsumer::ToolReasoning;
    let author = match (self.consumer, self.capture.as_ref()) {
      (FactoryCredentialConsumer::ReadOnlyReview | FactoryCredentialConsumer::ToolReasoning, None) => false,
      (FactoryCredentialConsumer::CodingNode, Some(_)) => true,
      _ => return Err(CodexCompilationError::CredentialProfile),
    };
    let model_profile = self.credentials.profile(self.consumer.purpose());
    // Installation grants the possible independent MCP profiles. Compilation
    // subsequently requires exactly the selected qualified peer bindings.
    let profiles = permissions.secret_profiles().collect::<std::collections::BTreeSet<_>>();
    if (self.tool_risk.is_some() && !protected_tools)
      || !profiles.contains(model_profile)
      || [
        FactoryCredentialPurpose::Model,
        FactoryCredentialPurpose::Evaluator,
        FactoryCredentialPurpose::Source,
        FactoryCredentialPurpose::Delivery,
      ]
      .into_iter()
      .any(|purpose| purpose != self.consumer.purpose() && profiles.contains(self.credentials.profile(purpose)))
    {
      return Err(CodexCompilationError::CredentialProfile);
    }
    if protected_tools {
      self
        .tool_response_limits
        .ok_or(CodexCompilationError::MissingAuthority)?
        .validate()
        .map_err(|_| CodexCompilationError::MissingAuthority)?;
      if self.candidate_capture_tool.is_some() {
        return Err(CodexCompilationError::MissingAuthority);
      }
    }
    let mut expected_outputs =
      std::collections::BTreeSet::from([CODEX_RUN_TRACE, CODEX_RUN_PROVENANCE, CODEX_RUN_RESULT]);
    if let Some(policy) = &self.protected_tests {
      if self.consumer != FactoryCredentialConsumer::ReadOnlyReview
        || self.reviewer.is_some()
        || self.capture.is_some()
        || self.tool_risk.is_some()
        || self.tool_response_limits.is_some()
        || !self.mcp_configurations.is_empty()
        || !super::factory_codex::valid_protected_test_policy(policy)
        || policy.inventory().tool() != &self.toolchain.executable
        || policy.inventory().plugin() != &self.toolchain.plugin
        || !permissions
          .mounts()
          .any(|mount| mount.root().as_str() == octacity_protocol::FACTORY_SOURCE_ROOT)
      {
        return Err(CodexCompilationError::MissingAuthority);
      }
      expected_outputs.extend(super::factory_codex::protected_test_outputs(policy));
    }
    if let Some(capture) = &self.capture {
      expected_outputs.extend([
        octacity_protocol::CHANGE_SET_BUNDLE_OUTPUT,
        octacity_protocol::CHANGE_SET_MANIFEST_OUTPUT,
      ]);
      if capture.instruction().patch_max_bytes.is_some() {
        expected_outputs.insert(octacity_protocol::CHANGE_SET_PATCH_OUTPUT);
      }
      if let Some(observation) = &capture.instruction().observation {
        expected_outputs.insert(observation.name.as_str());
      }
      if !permissions.mounts().any(|mount| {
        mount.root().as_str() == octacity_protocol::FACTORY_SOURCE_ROOT
          && mount.mode() == octacity_server_factory::MountMode::ReadWrite
      }) {
        return Err(CodexCompilationError::MissingAuthority);
      }
    }
    if !permissions
      .plugins()
      .any(|reference| reference == &self.toolchain.plugin)
      || !permissions
        .executables()
        .any(|reference| reference == &self.toolchain.executable)
      || !permissions
        .commands()
        .any(|command| command.executable() == &self.toolchain.executable)
      || permissions.tools().next().is_some() != protected_tools
      || permissions.mounts().any(|mount| {
        !(author
          && mount.root().as_str() == octacity_protocol::FACTORY_SOURCE_ROOT
          && mount.mode() == octacity_server_factory::MountMode::ReadWrite)
          && !matches!(
            (mount.root().as_str(), mount.mode()),
            (
              octacity_protocol::FACTORY_SOURCE_ROOT | octacity_protocol::PROTECTED_INPUT_ROOT,
              octacity_server_factory::MountMode::ReadOnly
            ) | (
              octacity_protocol::FACTORY_OUTPUT_ROOT | octacity_protocol::FACTORY_SCRATCH_ROOT,
              octacity_server_factory::MountMode::ReadWrite
            )
          )
      })
      || permissions
        .outputs()
        .kinds()
        .map(|kind| kind.as_str())
        .collect::<std::collections::BTreeSet<_>>()
        != expected_outputs
    {
      return Err(CodexCompilationError::MissingAuthority);
    }
    let effective = octacity_server_factory::resolve_factory_permissions(
      permissions,
      permissions,
      permissions,
      &self.local_permissions,
    )
    .map_err(|_| CodexCompilationError::MissingAuthority)?;
    if &effective != permissions {
      return Err(CodexCompilationError::MissingAuthority);
    }
    Ok(())
  }
}

/// Publishes protected compiler documents before preparing ordinary Job templates.
/// Readonly jobs use explicit Artifact context; author capture requires an
/// independent producer policy. This boundary does not qualify native execution.
pub struct FactoryCodexBuildMaterializer<C, S, B> {
  contexts: Arc<C>,
  publisher: Arc<FactoryExecutionInputPublisher<S, B>>,
  profiles: Vec<FactoryCodexBuildProfile>,
  context_bytes: Arc<dyn FactoryNodeContextSource>,
  candidate_context: Option<Arc<dyn FactoryCodexCandidateReaderFactory>>,
  review: Option<Arc<dyn crate::FactoryReviewInvocationSource>>,
  role: Option<Arc<dyn crate::FactoryRoleInvocationSource>>,
  runtime_settings: Option<Arc<dyn octacity_server_store::FactoryRuntimeSettingsStore>>,
  environment_inputs: Option<Arc<dyn crate::FactoryEnvironmentInputSource>>,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<C, S, B> FactoryCodexBuildMaterializer<C, S, B> {
  /// Installs exact configuration resolution, fenced publication and capability policy.
  pub fn new(
    contexts: Arc<C>,
    publisher: Arc<FactoryExecutionInputPublisher<S, B>>,
    profiles: Vec<FactoryCodexBuildProfile>,
    context_bytes: Arc<dyn FactoryNodeContextSource>,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Result<Self, crate::CodexCompilationError> {
    if profiles.is_empty()
      || profiles.len() > crate::MAX_FACTORY_EXECUTOR_BINDINGS
      || profiles.iter().enumerate().any(|(index, profile)| {
        profiles[..index].iter().any(|other| {
          profile.toolchain == other.toolchain
            && profile.build_configuration == other.build_configuration
            && profile.task_digest() == other.task_digest()
        })
      })
    {
      return Err(crate::CodexCompilationError::NodeBindings);
    }
    Ok(Self {
      contexts,
      publisher,
      profiles,
      context_bytes,
      candidate_context: None,
      review: None,
      role: None,
      runtime_settings: None,
      environment_inputs: None,
      clock,
    })
  }

  /// Adds exact dependency input preparation for reviewed environment selections.
  pub fn with_environment_inputs(mut self, source: Arc<dyn crate::FactoryEnvironmentInputSource>) -> Self {
    self.environment_inputs = Some(source);
    self
  }

  /// Adds immutable Project role content without changing static executor registration.
  #[must_use]
  pub fn with_role_invocation_source(mut self, source: Arc<dyn crate::FactoryRoleInvocationSource>) -> Self {
    self.role = Some(source);
    self
  }

  async fn authorize_role_dependencies(
    &self,
    role: &crate::FactoryRoleInvocation,
  ) -> Result<(), OrdinaryBuildApplicationError> {
    let execution = &role.package().inputs().profile.definition().execution;
    if !execution.integrations.is_empty() || !execution.mcp_servers.is_empty() {
      self
        .role
        .as_ref()
        .ok_or(OrdinaryBuildApplicationError::Unavailable)?
        .authorize_dependencies(role)
        .await
        .map_err(|_| OrdinaryBuildApplicationError::Unavailable)?;
    }
    Ok(())
  }

  /// Resolves selected immutable MCP content alongside installation-owned transports.
  #[must_use]
  pub fn with_runtime_settings_store(
    mut self,
    store: Arc<dyn octacity_server_store::FactoryRuntimeSettingsStore>,
  ) -> Self {
    self.runtime_settings = Some(store);
    self
  }

  /// Installs exact whole-plan/evidence qualification for independent readonly reviews.
  #[must_use]
  pub fn with_review_invocation_source(mut self, source: Arc<dyn crate::FactoryReviewInvocationSource>) -> Self {
    self.review = Some(source);
    self
  }

  /// Installs owner-fenced recovery for exact candidate consumers. The frozen
  /// profile and signed source paths still determine any writable scope.
  #[must_use]
  pub fn with_candidate_context_source(mut self, source: Arc<dyn FactoryCodexCandidateReaderFactory>) -> Self {
    self.candidate_context = Some(source);
    self
  }
}
#[async_trait]
impl<
  C: BuildExecutionContextSource,
  S: FactoryExecutionInputStore + octacity_server_store::FactoryRoleInvocationStore,
  B: ArtifactBytePublisher,
> FactoryBuildMaterializer for FactoryCodexBuildMaterializer<C, S, B>
{
  async fn materialize(
    &self,
    intent: &FlowBuildIntent,
    admitted: &AdmittedFlow,
    ownership: FactoryClaimOwnership,
    at: Timestamp,
  ) -> Result<AcceptFactoryBuild, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Conflict, Invalid, Unavailable};
    let is_candidate = intent
      .input()
      .context()
      .is_some_and(|context| context.subject().candidate().is_some());
    if is_candidate && self.candidate_context.is_none() {
      return Err(Invalid);
    }
    if at >= intent.node().deadline() || intent.node().verify_observer(&ownership, at).is_err() {
      return Err(Invalid);
    }
    let context = self
      .contexts
      .load(
        intent.input().subject().project_id(),
        intent.profile().build_configuration.id(),
        intent.profile().build_configuration.version(),
      )
      .await
      .map_err(|error| OrdinaryBuildApplicationError::from_execution_context(error, intent, admitted))?;
    crate::factory::execution::factory_build_materialization::validate_factory_build_context(&context, intent)
      .map_err(|error| match error {
        Invalid => {
          OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::BuildConfigurationInvalid)
        }
        other => other,
      })?;
    let static_profile = if intent.selected_profile().is_none() {
      FactoryCodexBuildProfile::select_for_intent(&self.profiles, intent, None, self.candidate_context.as_deref())
        .await
        .map_err(super::factory_codex_candidate_context::classify_selection)?
    } else {
      None
    };
    // A static invocation has no selected Role package to recover when its
    // original native implementation has disappeared.
    let missing_static_error = if intent.selected_profile().is_none() {
      OrdinaryBuildApplicationError::missing_execution(intent, admitted)
    } else {
      Invalid
    };
    let (profile, role) = if let Some(profile) = static_profile {
      (profile, None)
    } else {
      let role = if let Some(role) = self.publisher.role_invocation(intent).await.map_err(|_| Unavailable)? {
        self.authorize_role_dependencies(&role).await?;
        role
      } else {
        self
          .role
          .as_ref()
          .ok_or(missing_static_error.clone())?
          .invocation(intent, at, intent.node().deadline())
          .await
          .map_err(|error| match error {
            crate::ApplicationError::RetainedExecutionUnavailable => {
              OrdinaryBuildApplicationError::missing_execution(intent, admitted)
            }
            _ => Unavailable,
          })?
          .ok_or(missing_static_error)?
      };
      let profile = FactoryCodexBuildProfile::select_for_intent(
        &self.profiles,
        intent,
        Some(&role.package().inputs().profile),
        self.candidate_context.as_deref(),
      )
      .await
      .map_err(super::factory_codex_candidate_context::classify_selection)?
      .ok_or_else(|| OrdinaryBuildApplicationError::missing_execution(intent, admitted))?;
      (profile, Some(role))
    };
    let selected_capture = profile
      .capture
      .as_ref()
      .map(|capture| capture.for_intent(intent))
      .transpose()
      .map_err(|_| Invalid)?;
    if let Some(capture) = &profile.capture {
      if profile.consumer != FactoryCredentialConsumer::CodingNode
        || profile.tool_risk.is_some()
        || profile.tool_response_limits.is_some()
        || intent.permissions().tools().next().is_some()
      {
        return Err(Invalid);
      }
      capture.validate_intent(intent, admitted).map_err(|_| Invalid)?;
    } else {
      crate::factory::execution::factory_build_materialization::factory_capture_source_paths(intent, None)?;
    }
    if is_candidate && (!profile.permits_candidate_context() || intent.permissions().tools().next().is_some()) {
      return Err(Invalid);
    }
    let effective = octacity_server_factory::resolve_factory_permissions(
      &profile.project_permissions,
      &intent
        .execution_ceiling(admitted.limits().permissions())
        .map_err(|_| Invalid)?,
      intent.permissions(),
      &profile.local_permissions,
    )
    .map_err(|_| OrdinaryBuildApplicationError::PreparationRejected(FlowPreparationFailure::PermissionsMismatch))?;
    if &effective != intent.permissions() {
      return Err(OrdinaryBuildApplicationError::PreparationRejected(
        FlowPreparationFailure::PermissionsMismatch,
      ));
    }
    if !profile
      .pipeline_contract()
      .matches_nodes(context.pipeline.dag.nodes().iter().map(|node| node.id()))
    {
      return Err(Invalid);
    }
    let observed_at = self.clock.now().map_err(|_| Unavailable)?;
    if observed_at >= intent.node().deadline() || intent.node().verify_observer(&ownership, observed_at).is_err() {
      return Err(Conflict);
    }
    let candidate = if is_candidate {
      Some(
        self
          .candidate_context
          .as_ref()
          .ok_or(Invalid)?
          .for_capture(profile.candidate_capture_tool.as_ref().ok_or(Invalid)?)
          .read_candidate_context(intent, &ownership, observed_at, intent.node().deadline())
          .await
          .map_err(|error| {
            crate::factory::execution::factory_build_materialization::candidate_context_error(
              &context,
              error,
              Unavailable,
            )
          })?,
      )
    } else {
      None
    };
    let selected = if candidate.is_none() {
      Some(
        self
          .context_bytes
          .read_context(intent.input(), observed_at, intent.node().deadline())
          .await
          .map_err(|_| Unavailable)?,
      )
    } else {
      None
    };
    let review = if let Some(policy) = &profile.reviewer {
      Some(
        self
          .review
          .as_ref()
          .ok_or(Invalid)?
          .invocation(intent.input(), &policy.evaluator, observed_at)
          .await
          .map_err(|_| Invalid)?,
      )
    } else {
      None
    };
    let review = profile
      .reviewer
      .as_ref()
      .zip(review.as_ref())
      .map(|(policy, invocation)| crate::FactoryCodexReviewCompilation { policy, invocation });
    let mcp_configurations = crate::factory::codex::factory_codex_mcp::configurations(
      &profile.mcp_configurations,
      role.as_ref(),
      self.runtime_settings.as_deref(),
    )
    .await
    .map_err(|_| Unavailable)?;
    if let Some(role) = &role {
      self.authorize_role_dependencies(role).await?;
    }
    let compiled = compile_codex_flow_task_with_options(
      intent,
      admitted,
      &profile.instructions,
      &profile.credentials,
      profile.consumer,
      &profile.usage_policy,
      FactoryCodexFlowCompilationOptions {
        authentication: profile.authentication,
        mcp_configurations: Some(&mcp_configurations),
        role: role.as_ref(),
        context: selected.as_ref(),
        candidate_context: candidate.as_ref(),
        candidate_capture_tool: profile.candidate_capture_tool.as_ref(),
        tool_risk: profile.tool_risk,
        tool_response_limits: profile.tool_response_limits,
        capture: profile.capture.as_ref(),
        reviewer: review,
        protected_tests: profile.protected_tests.as_ref(),
      },
    )
    .map_err(|_| Invalid)?;
    if let Some(role) = &role {
      self
        .publisher
        .retain_role_invocation(intent, &ownership, role)
        .await
        .map_err(|_| Unavailable)?;
    }
    let documents = compiled
      .documents()
      .iter()
      .map(|document| {
        FactoryExecutionDocument::new(document.destination(), document.media_type(), document.bytes().to_vec())
          .map_err(|_| Invalid)
      })
      .collect::<Result<Vec<_>, _>>()?;
    use crate::factory::execution::factory_environment_inputs::{
      FactoryEnvironmentInvocation, prepare_environment, publish_with_environment,
    };
    let environment = prepare_environment(
      self.environment_inputs.as_deref(),
      &context,
      intent,
      admitted,
      FactoryEnvironmentInvocation {
        candidate: candidate.as_ref(),
        task_digest: profile.task_digest(),
        tasks: &[compiled.task_name()],
        documents: &documents,
        additional_inputs: compiled.additional_inputs(),
        work_inputs: &[],
      },
      &ownership,
      self.clock.as_ref(),
    )
    .await?;
    let (mut manifest, environment) =
      publish_with_environment(self.publisher.as_ref(), intent, &ownership, documents, environment).await?;
    manifest.inputs.extend_from_slice(compiled.additional_inputs());
    manifest.inputs.sort_by(|a, b| a.artifact_id.cmp(&b.artifact_id));
    let program = compiled.managed_program(manifest).map_err(|_| Invalid)?;
    if let Some(role) = &role {
      self.authorize_role_dependencies(role).await?;
    }
    let now = self.clock.now().map_err(|_| Unavailable)?;
    if now >= intent.node().deadline() || intent.node().verify_observer(&ownership, now).is_err() {
      return Err(Conflict);
    }
    crate::factory::execution::factory_build_materialization::materialize_with_prepared_environment(
      FactoryManagedBuildInput {
        context,
        intent: intent.clone(),
        ownership,
        parameters: profile.parameters.clone(),
        programs: BTreeMap::from([(profile.pipeline_node.clone(), program)]),
        policy_layers: FactoryBuildPolicyLayers {
          project: profile.project_permissions.clone(),
          configuration: intent
            .execution_ceiling(admitted.limits().permissions())
            .map_err(|_| Invalid)?,
          task: intent.permissions().clone(),
          local: profile.local_permissions.clone(),
        },
        accepted_at: at,
      },
      FactoryManagedSourcePlan {
        command: None,
        candidate: candidate.map(|context| context.candidate().clone()),
        capture: selected_capture.map(|capture| capture.instruction().clone()),
      },
      environment,
    )
  }
}
