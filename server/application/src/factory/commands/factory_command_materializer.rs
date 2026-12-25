//! Ordinary Build preparation from an exact installed command and retained inputs.
use crate::factory::execution::{
  factory_build_materialization::materialize_with_prepared_environment,
  factory_environment_inputs::{FactoryEnvironmentInvocation, prepare_environment, publish_with_environment},
};
use crate::*;
use async_trait::async_trait;
use octacity_artifact_store::ArtifactBytePublisher;
use octacity_server_domain::Timestamp;
use octacity_server_factory::{AdmittedFlow, FactoryClaimOwnership, FlowBuildIntent, resolve_factory_permissions};
use octacity_server_store::{AcceptFactoryBuild, ArtifactRecordStore, FactoryExecutionInputStore};
use std::{collections::BTreeMap, sync::Arc};

/// Uses the ordinary owner fence, Artifact publication and signed Build boundary.
pub struct FactoryCommandBuildMaterializer<C, S, B> {
  contexts: Arc<C>,
  publisher: Arc<FactoryExecutionInputPublisher<S, B>>,
  catalog: crate::factory::commands::factory_command_catalog::FactoryCommandCatalog,
  candidate_context: Option<Arc<dyn FactoryNodeCandidateContextSource>>,
  validation: Option<Arc<dyn FactoryProtectedValidationInputSource>>,
  test_observation: Option<Arc<dyn FactoryProtectedTestObservationInputSource>>,
  work_inputs: Option<Arc<dyn ArtifactRecordStore>>,
  environment_inputs: Option<Arc<dyn FactoryEnvironmentInputSource>>,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<C, S, B> FactoryCommandBuildMaterializer<C, S, B> {
  /// Installs exact immutable context resolution and finite operator profiles.
  pub fn new(
    contexts: Arc<C>,
    publisher: Arc<FactoryExecutionInputPublisher<S, B>>,
    profiles: Vec<FactoryCommandBuildProfile>,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Result<Self, OrdinaryBuildApplicationError> {
    if profiles.is_empty()
      || profiles.len() > MAX_FACTORY_EXECUTOR_BINDINGS
      || profiles.iter().enumerate().any(|(index, profile)| {
        profiles[..index]
          .iter()
          .any(|prior| prior.task_digest() == profile.task_digest())
      })
    {
      return Err(OrdinaryBuildApplicationError::Invalid);
    }
    Ok(Self {
      contexts,
      publisher,
      catalog: crate::factory::commands::factory_command_catalog::FactoryCommandCatalog::builtin(profiles)?,
      candidate_context: None,
      validation: None,
      test_observation: None,
      work_inputs: None,
      environment_inputs: None,
      clock,
    })
  }
  /// Installs explicit deployment qualification and its trusted approved toolchain.
  /// The actual ordinary context must still match this snapshot before publication.
  pub fn for_deployment(
    contexts: Arc<C>,
    publisher: Arc<FactoryExecutionInputPublisher<S, B>>,
    profiles: Vec<FactoryDeploymentCommandProfile>,
    approved: JobSpecToolchainPolicy,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Result<Self, OrdinaryBuildApplicationError> {
    Ok(Self {
      contexts,
      publisher,
      catalog: crate::factory::commands::factory_command_catalog::FactoryCommandCatalog::deployment(
        profiles, approved,
      )?,
      candidate_context: None,
      validation: None,
      test_observation: None,
      work_inputs: None,
      environment_inputs: None,
      clock,
    })
  }
  /// Adds exact dependency input preparation for reviewed environment selections.
  pub fn with_environment_inputs(mut self, source: Arc<dyn FactoryEnvironmentInputSource>) -> Self {
    self.environment_inputs = Some(source);
    self
  }
  /// Adds exact owner-fenced candidate reconstruction; absent by default.
  #[must_use]
  pub fn with_candidate_context_source(mut self, source: Arc<dyn FactoryNodeCandidateContextSource>) -> Self {
    self.candidate_context = Some(source);
    self
  }
  /// Adds the original private validation selection shared with result verification.
  #[must_use]
  pub fn with_protected_validation_input_source(
    mut self,
    source: Arc<dyn FactoryProtectedValidationInputSource>,
  ) -> Self {
    self.validation = Some(source);
    self
  }
  /// Installs protected inputs for qualified observations on the original Work revision.
  #[must_use]
  pub fn with_protected_test_observation_input_source(
    mut self,
    source: Arc<dyn FactoryProtectedTestObservationInputSource>,
  ) -> Self {
    self.test_observation = Some(source);
    self
  }
  /// Resolves the publication selected by an explicit original Work task binding.
  #[must_use]
  pub fn with_work_input_store(mut self, store: Arc<dyn ArtifactRecordStore>) -> Self {
    self.work_inputs = Some(store);
    self
  }
  /// Selects the installed promotion role. Ordinary commands never infer it
  /// from a Flow kind, action name or untrusted request payload.
  #[must_use]
  pub fn with_promotion(mut self) -> Self {
    self.catalog = self.catalog.with_promotion();
    self
  }
}
#[async_trait]
impl<C: BuildExecutionContextSource, S: FactoryExecutionInputStore, B: ArtifactBytePublisher> FactoryBuildMaterializer
  for FactoryCommandBuildMaterializer<C, S, B>
{
  fn action_input(
    &self,
    intent: &FlowBuildIntent,
    admitted: &AdmittedFlow,
  ) -> Result<Option<serde_json::Value>, OrdinaryBuildApplicationError> {
    if !self.catalog.is_promotion() {
      return Ok(None);
    }
    if self.validation.is_some()
      || self
        .catalog
        .profiles()
        .filter(|profile| profile.matches_intent(intent))
        .count()
        != 1
    {
      return Err(OrdinaryBuildApplicationError::Invalid);
    }
    let plan = octacity_server_factory::PromotionPlan::freeze(admitted, intent.input())
      .map_err(|_| OrdinaryBuildApplicationError::Invalid)?;
    crate::factory::commands::factory_command::promotion_action_input(&plan).map(Some)
  }
  async fn materialize(
    &self,
    intent: &FlowBuildIntent,
    admitted: &AdmittedFlow,
    ownership: FactoryClaimOwnership,
    at: Timestamp,
  ) -> Result<AcceptFactoryBuild, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Conflict, Invalid, Unavailable};
    if at >= intent.node().deadline() || intent.node().verify_observer(&ownership, at).is_err() {
      return Err(Invalid);
    }
    let profile = self.catalog.retained_profile(intent, admitted)?;
    if crate::factory::execution::factory_code_sources::uses_repository_check_plan(intent.input().payload().schema())
      && profile.program.repository_verifier().is_none()
    {
      return Err(OrdinaryBuildApplicationError::PreparationRejected(
        FlowPreparationFailure::RepositoryVerifierIsolationRequired,
      ));
    }
    if profile.requires_protected_tests() != self.test_observation.is_some() {
      return Err(Invalid);
    }
    let effective = resolve_factory_permissions(
      &profile.project_permissions,
      &intent
        .execution_ceiling(admitted.limits().permissions())
        .map_err(|_| Invalid)?,
      intent.permissions(),
      &profile.local_permissions,
    )
    .map_err(|_| Invalid)?;
    if &effective != intent.permissions() {
      return Err(Invalid);
    }
    if self.catalog.is_promotion() && self.validation.is_some() {
      return Err(Invalid);
    }
    let mut compiled = self.catalog.compile(intent, admitted)?;
    let candidate_selected = intent
      .input()
      .context()
      .is_some_and(|context| context.subject().candidate().is_some());
    if candidate_selected && self.candidate_context.is_none() {
      return Err(Invalid);
    }
    let context = self
      .contexts
      .load(
        intent.input().subject().project_id(),
        profile.build_configuration.id(),
        profile.build_configuration.version(),
      )
      .await
      .map_err(|error| OrdinaryBuildApplicationError::from_execution_context(error, intent, admitted))?;
    crate::factory::execution::factory_build_materialization::validate_factory_build_context(&context, intent)?;
    self.catalog.validate_dispatch(intent, &context.job_spec_toolchain)?;
    if !profile
      .pipeline_contract()
      .matches_nodes(context.pipeline.dag.nodes().iter().map(|node| node.id()))
    {
      return Err(Invalid);
    }
    let now = self.clock.now().map_err(|_| Unavailable)?;
    if now >= intent.node().deadline() || intent.node().verify_observer(&ownership, now).is_err() {
      return Err(Conflict);
    }
    let candidate = if candidate_selected {
      Some(
        self
          .candidate_context
          .as_ref()
          .ok_or(Invalid)?
          .read_candidate_context(intent, &ownership, now, intent.node().deadline())
          .await
          .map_err(|error| {
            crate::factory::execution::factory_build_materialization::candidate_context_error(&context, error, Invalid)
          })?,
      )
    } else {
      None
    };
    if let Some(context) = &candidate {
      compiled = compiled.with_candidate(context.candidate(), now)?;
    }
    if let Some(source) = &self.validation {
      let candidate = candidate.as_ref().ok_or(Invalid)?;
      let validation = source
        .materialization_with_candidate(intent, candidate)
        .await
        .map_err(super::factory_command::command_input_error)?;
      compiled = compiled.with_protected_validation(&validation)?;
    }
    if let Some(source) = &self.test_observation {
      if candidate_selected || self.validation.is_some() {
        return Err(Invalid);
      }
      let proof = source
        .observation_inputs(intent)
        .await
        .map_err(super::factory_command::command_input_error)?;
      compiled = compiled.with_test_observation_inputs(&proof)?;
    }
    let mut task_inputs = Vec::new();
    for (destination, document) in compiled.work_documents() {
      let published = self
        .work_inputs
        .as_ref()
        .ok_or(Invalid)?
        .published_execution_input(document.artifact_id())
        .await
        .map_err(|error| super::factory_command::command_input_error(error.into()))?;
      task_inputs.push(crate::CompiledFactoryCommandTask::task_document_input(
        destination.to_owned(),
        document,
        &published,
        intent.node().deadline(),
      )?);
    }
    let environment = prepare_environment(
      self.environment_inputs.as_deref(),
      &context,
      intent,
      admitted,
      FactoryEnvironmentInvocation {
        candidate: candidate.as_ref(),
        task_digest: profile.task_digest(),
        tasks: &profile.program.tasks.iter().map(String::as_str).collect::<Vec<_>>(),
        documents: compiled.documents(),
        additional_inputs: compiled.additional_inputs(),
        work_inputs: &task_inputs,
      },
      &ownership,
      self.clock.as_ref(),
    )
    .await?;
    let (mut manifest, environment) = publish_with_environment(
      self.publisher.as_ref(),
      intent,
      &ownership,
      compiled.documents().to_vec(),
      environment,
    )
    .await?;
    manifest.inputs.extend_from_slice(compiled.additional_inputs());
    manifest.inputs.extend(task_inputs);
    manifest
      .inputs
      .sort_by(|left, right| left.artifact_id.cmp(&right.artifact_id));
    let program = compiled.managed_program(manifest)?;
    let command = compiled.command_proof(&program)?;
    let now = self.clock.now().map_err(|_| Unavailable)?;
    if now >= intent.node().deadline() || intent.node().verify_observer(&ownership, now).is_err() {
      return Err(Conflict);
    }
    materialize_with_prepared_environment(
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
        command: Some(command),
        candidate: candidate.map(|context| context.candidate().clone()),
        capture: None,
      },
      environment,
    )
  }
}
