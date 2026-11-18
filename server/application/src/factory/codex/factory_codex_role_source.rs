//! Initial role packages over immutable catalog versions and retained input readers.
use crate::{
  ApplicationError, FactoryCodexBuildProfile, FactoryCodexCandidateReaderFactory, FactoryNodeContextSource,
  FactoryRoleInvocation, FactoryRoleInvocationSource,
};
use octacity_artifact_store::ArtifactByteReader;
use octacity_server_domain::Timestamp;
use octacity_server_factory::*;
use octacity_server_store::{
  FactoryConfigurationAvailability, FactoryConfigurationStore, FactoryRoleProfileStore, FactoryRuntimeSettingsStore,
  IntegrationAdministrationStore, IntegrationConnectionStore, IntegrationProjectAccessStore, ProjectSkillImportStore,
};
use std::{
  collections::{BTreeMap, BTreeSet},
  sync::Arc,
};

/// Resolves the first package; replay remains owned by the existing publication journal.
/// No current defaults, provider requests or ambient skill lookup participate.
pub struct FactoryStoredCodexRoleInvocationSource<S, B> {
  store: Arc<S>,
  bytes: Arc<B>,
  context: Arc<dyn FactoryNodeContextSource>,
  profiles: Vec<FactoryCodexBuildProfile>,
  candidate_context: Option<Arc<dyn FactoryCodexCandidateReaderFactory>>,
}
impl<S, B> FactoryStoredCodexRoleInvocationSource<S, B> {
  /// Shares the installed compiler policies, exact catalog and existing retained readers.
  pub fn new(
    store: Arc<S>,
    bytes: Arc<B>,
    context: Arc<dyn FactoryNodeContextSource>,
    profiles: Vec<FactoryCodexBuildProfile>,
  ) -> Self {
    Self {
      store,
      bytes,
      context,
      profiles,
      candidate_context: None,
    }
  }

  /// Supplies the retained producer pin when legacy profile selection is ambiguous.
  pub fn with_candidate_context_source(mut self, source: Arc<dyn FactoryCodexCandidateReaderFactory>) -> Self {
    self.candidate_context = Some(source);
    self
  }
}
#[async_trait::async_trait]
impl<
  S: FactoryConfigurationStore
    + FactoryRoleProfileStore
    + FactoryRuntimeSettingsStore
    + ProjectSkillImportStore
    + IntegrationProjectAccessStore
    + IntegrationConnectionStore
    + IntegrationAdministrationStore,
  B: ArtifactByteReader,
> FactoryRoleInvocationSource for FactoryStoredCodexRoleInvocationSource<S, B>
{
  async fn authorize_dependencies(&self, invocation: &FactoryRoleInvocation) -> Result<(), ApplicationError> {
    self.authorize_profile(&invocation.package().inputs().profile).await?;
    let installed = self
      .profiles
      .iter()
      .flat_map(|profile| profile.mcp_configurations.iter().cloned())
      .collect::<Vec<_>>();
    let configurations =
      crate::factory::codex::factory_codex_mcp::configurations(&installed, Some(invocation), Some(self.store.as_ref()))
        .await?;
    self.authorize_mcp(invocation, &configurations).await
  }
  async fn invocation(
    &self,
    intent: &FlowBuildIntent,
    observed_at: Timestamp,
    required_until: Timestamp,
  ) -> Result<Option<FactoryRoleInvocation>, ApplicationError> {
    let invalid = ApplicationError::invalid;
    let Some(selected) = intent.selected_profile() else {
      return Ok(None);
    };
    if required_until <= observed_at || required_until > intent.node().deadline() {
      return Err(invalid());
    }
    let profile = self
      .store
      .factory_role_profile(selected.project_id, selected.id, Some(selected.version))
      .await?;
    if profile.reference() != selected {
      return Err(invalid());
    }
    self.authorize_profile(&profile).await?;
    let role = self
      .store
      .factory_role(selected.project_id, profile.role().id, Some(profile.role().version))
      .await?;
    if role.reference() != profile.role() {
      return Err(invalid());
    }
    let installed = FactoryCodexBuildProfile::select_for_intent(
      &self.profiles,
      intent,
      Some(&profile),
      self.candidate_context.as_deref(),
    )
    .await?
    .ok_or_else(|| {
      if intent.execution_contract().is_some() {
        ApplicationError::RetainedExecutionUnavailable
      } else {
        invalid()
      }
    })?;
    if !matches!(
      installed.consumer,
      FactoryCredentialConsumer::ReadOnlyReview
        | FactoryCredentialConsumer::ToolReasoning
        | FactoryCredentialConsumer::CodingNode
    ) {
      return Err(invalid());
    }
    let coding = installed.consumer == FactoryCredentialConsumer::CodingNode;
    if coding && installed.capture.is_none() {
      return Err(invalid());
    }
    let context = intent.input().context().ok_or_else(invalid)?;
    // Candidate capture files are verified source inputs, never model text.
    // Resolve the same retained lineage used by the compiler before rendering
    // only the explicitly selected textual context for the role package.
    let candidate = if context.subject().candidate().is_some() {
      Some(
        self
          .candidate_context
          .as_ref()
          .ok_or_else(invalid)?
          .for_capture(installed.candidate_capture_tool.as_ref().ok_or_else(invalid)?)
          .read_retained_candidate_context(intent, observed_at, required_until)
          .await?,
      )
    } else {
      None
    };
    let bytes = if let Some(candidate) = &candidate {
      candidate.model_context().clone()
    } else {
      self
        .context
        .read_context(intent.input(), observed_at, required_until)
        .await?
    };
    let source_inputs = candidate.as_ref().map(|candidate| {
      [
        candidate.bundle().identity().artifact_id,
        candidate.manifest().identity().artifact_id,
      ]
    });
    let rendered = crate::factory::codex::factory_codex::render_selected_context(
      intent,
      &bytes,
      source_inputs.as_ref().map_or(&[], |inputs| inputs.as_slice()),
    )
    .map_err(|_| invalid())?;
    let mut rules = Vec::new();
    let mut tasks = Vec::new();
    let mut specifications = Vec::new();
    let mut prior_findings = BTreeSet::new();
    for entry in context.entries() {
      match entry.source_kind() {
        ContextSourceKind::Policy => {
          let FactoryContextReference::Artifact(artifact) = entry.source() else {
            return Err(invalid());
          };
          rules.push(FactoryRoleProjectRule {
            source: entry.logical_identity().clone(),
            instructions: String::from_utf8(bytes.get(&artifact.artifact_id()).ok_or_else(invalid)?.clone())
              .map_err(|_| invalid())?,
          });
        }
        ContextSourceKind::Task | ContextSourceKind::Specification => {
          let FactoryContextReference::Artifact(artifact) = entry.source() else {
            return Err(invalid());
          };
          if entry.source_kind() == ContextSourceKind::Task {
            tasks.push(artifact.clone());
          } else {
            specifications.push(artifact.clone());
          }
        }
        ContextSourceKind::TypedResult => {
          prior_findings.insert(entry.content_digest());
        }
        _ => {}
      }
    }
    let task = tasks.first().cloned().ok_or_else(invalid)?;
    specifications.extend(tasks.into_iter().skip(1));
    // Context retains every explicit alias; the native task inventory contains each
    // immutable document once and never lists the primary task as its own specification.
    specifications.retain(|reference| reference != &task);
    specifications.sort();
    specifications.dedup();
    let prompt = crate::factory::codex::factory_codex::render_role_prompt(
      intent,
      &installed.instructions,
      Some(&rendered),
      Some(crate::factory::codex::factory_codex::RolePrompt {
        rules: &rules,
        role: &role,
        profile: &profile,
      }),
    )
    .map_err(|_| invalid())?;
    let operation = intent.operation_id().map_err(|_| invalid())?;
    let envelope = FactoryTaskEnvelope::new(
      FactoryTaskDeclaration {
        id: TaskEnvelopeId::from_uuid(uuid::Uuid::new_v5(&uuid::Uuid::NAMESPACE_OID, &operation.as_bytes()))
          .map_err(|_| invalid())?,
        node_attempt_id: intent.node().id(),
        subject: context.subject().clone(),
        mode: if coding {
          if context.subject().candidate().is_some() {
            FactoryTaskMode::Rework
          } else {
            FactoryTaskMode::Implement
          }
        } else {
          FactoryTaskMode::Observe
        },
      },
      FactoryTaskDefinition {
        task,
        specifications,
        prior_findings: prior_findings.into_iter().collect(),
        permissions: intent.permissions().clone(),
        budget: intent.budget(),
        result_schema: if coding {
          FactoryTaskResultSchema::ImplementationV1
        } else {
          FactoryTaskResultSchema::FlowV1
        },
        // The trusted capture produces this canonical bundle independently of model prose.
        deliverables: if coding {
          vec![FactoryTaskDeliverable::new(
            FactoryKey::new(octacity_protocol::CHANGE_SET_BUNDLE_OUTPUT).map_err(|_| invalid())?,
            FactoryRepositoryPath::new(octacity_protocol::CHANGE_SET_BUNDLE_OUTPUT).map_err(|_| invalid())?,
            true,
          )]
        } else {
          vec![]
        },
      },
      context,
      FactoryTaskToolchain {
        plugin: intent.profile().plugin.clone(),
        executable: intent.profile().tool.clone(),
        model: intent.profile().model_or_tool.clone(),
      },
      FactoryTaskControlDigests {
        policy: intent.profile().task_digest,
        prompt: crate::codex_prompt_digest(&prompt),
        prompt_provenance: crate::codex_prompt_provenance_digest(&prompt),
        // The exact installed/selected task policy also controls provenance validation.
        provenance: intent.profile().task_digest,
      },
    )
    .map_err(|_| invalid())?;
    let mut skills = BTreeMap::new();
    for (alias, reference) in role.effective_skills(&profile).map_err(|_| invalid())? {
      let imported = self
        .store
        .project_skill_import(selected.project_id, &reference)
        .await?
        .ok_or_else(invalid)?;
      skills.insert(alias, imported.intent.bundle);
    }
    let package = FactoryRoleExecutionPackage::for_intent(
      FactoryRoleExecutionPackageInput {
        project_rules: rules,
        role,
        profile,
        skills,
        task: envelope,
        context: context.clone(),
      },
      intent,
    )
    .map_err(|_| invalid())?;
    let invocation = crate::factory::profiles::factory_role_invocation::prepare_factory_role_invocation(
      self.store.as_ref(),
      self.bytes.as_ref(),
      package,
      BTreeMap::new(),
    )
    .await?;
    let configurations = crate::factory::codex::factory_codex_mcp::configurations(
      &installed.mcp_configurations,
      Some(&invocation),
      Some(self.store.as_ref()),
    )
    .await?;
    self.authorize_mcp(&invocation, &configurations).await?;
    let mut secret_variables = BTreeMap::new();
    for (alias, binding) in &invocation.package().inputs().profile.definition().execution.mcp_servers {
      let configuration = configurations
        .iter()
        .find(|configuration| configuration.reference() == &binding.configuration)
        .ok_or_else(invalid)?;
      if let Some(authorization) = configuration.authorization() {
        let variable = format!(
          "OCTACITY_MCP_{}",
          FactoryDigest::content_sha256(alias.as_str().as_bytes())
            .to_string()
            .to_ascii_uppercase()
        );
        if secret_variables
          .insert(variable, authorization.secret.clone())
          .is_some()
        {
          return Err(invalid());
        }
      }
    }
    let invocation = FactoryRoleInvocation::new(
      invocation.package().clone(),
      invocation.skills().cloned(),
      secret_variables,
    )?;
    crate::factory::codex::factory_codex_mcp::credential_bindings(&invocation, &configurations, &installed.credentials)
      .map_err(|_| invalid())?;
    invocation.verify_intent(intent)?;
    Ok(Some(invocation))
  }
}

impl<S: IntegrationProjectAccessStore + IntegrationConnectionStore + IntegrationAdministrationStore, B>
  FactoryStoredCodexRoleInvocationSource<S, B>
{
  async fn authorize_profile(&self, profile: &FactoryRoleProfile) -> Result<(), ApplicationError> {
    for binding in profile.definition().execution.integrations.values() {
      if !crate::factory::profiles::factory_role_profile_catalog::factory_role_integration_available(
        self.store.as_ref(),
        binding,
      )
      .await?
      {
        return Err(ApplicationError::capability_unavailable());
      }
    }
    Ok(())
  }
}

impl<S: FactoryConfigurationStore, B> FactoryStoredCodexRoleInvocationSource<S, B> {
  // Reuse current installation authority without replacing immutable transport
  // history. Static compiler inventory and configurable Runtime peers retain
  // their existing owners; neither a retained package nor a secret locator grants access.
  async fn authorize_mcp(
    &self,
    invocation: &FactoryRoleInvocation,
    configurations: &[crate::FactoryCodexMcpConfiguration],
  ) -> Result<(), ApplicationError> {
    let profile = &invocation.package().inputs().profile;
    let selected = profile
      .definition()
      .execution
      .mcp_servers
      .values()
      .map(|binding| &binding.configuration)
      .collect::<BTreeSet<_>>();
    let authenticated = configurations
      .iter()
      .filter(|configuration| selected.contains(configuration.reference()) && configuration.authorization().is_some())
      .collect::<Vec<_>>();
    if authenticated.is_empty() {
      return Ok(());
    }
    let FactoryConfigurationAvailability::Available(choices) = self
      .store
      .factory_configuration_installation(profile.reference().project_id)
      .await?
    else {
      return Err(ApplicationError::capability_unavailable());
    };
    for configuration in authenticated {
      let static_approval = self
        .profiles
        .iter()
        .flat_map(|profile| &profile.mcp_configurations)
        .any(|installed| installed.reference() == configuration.reference());
      let runtime_approval = choices
        .role_profile_capabilities()
        .keys()
        .filter_map(|alias| choices.runtime_settings_support(alias))
        .flat_map(|support| support.authenticated_mcp.values())
        .any(|approved| configuration.same_authority(approved));
      if !static_approval && !runtime_approval {
        return Err(ApplicationError::capability_unavailable());
      }
    }
    Ok(())
  }
}
