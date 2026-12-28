//! Retained JSON observations from exact operator-installed ordinary command Jobs.
use crate::*;
use async_trait::async_trait;
use octacity_artifact_store::{ArtifactByteReader, MAX_ARTIFACT_READ_BYTES};
use octacity_server_domain::{AttemptId, AttemptNumber, BuildId, Timestamp};
use octacity_server_factory::*;
use octacity_server_job::JobState;
use octacity_server_orchestrator::{AttemptState, BuildState};
use octacity_server_store::*;
use std::{collections::BTreeSet, sync::Arc};

const PROTECTED_VALIDATION_FRESHNESS_MILLIS: i64 = 15 * 60 * 1000;

/// Matches the immutable executed program and owner intent before interpreting
/// retained JSON. Schemas and producer pins come only from installed profiles.
/// Command profiles carry no model accounting: elapsed consumption is a
/// conservative server wall-time bound, including queueing and cleanup.
pub struct FactoryCommandBuildOutputSource<R, Q, A, B> {
  runs: Arc<R>,
  builds: Arc<Q>,
  artifacts: Arc<A>,
  reader: FactoryArtifactReader<A, Q, B>,
  catalog: crate::factory::commands::factory_command_catalog::FactoryCommandCatalog,
  candidate_context: Option<Arc<dyn FactoryRetainedCandidateContextSource>>,
  validation_input: Option<(Arc<dyn FactoryProtectedValidationInputSource>, EvidenceRequirement)>,
  test_observation: Option<Arc<dyn FactoryProtectedTestObservationInputSource>>,
  authors: Vec<FactoryProtectedTestAuthoringProfile>,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<R, Q: BuildQueryStore, A: ArtifactRecordStore, B: ArtifactByteReader> FactoryCommandBuildOutputSource<R, Q, A, B> {
  /// Installs authoritative ordinary records, retained byte access and finite
  /// command profiles. JSON cannot select an alternative verifier or schema.
  pub fn new(
    runs: Arc<R>,
    builds: Arc<Q>,
    artifacts: Arc<A>,
    bytes: Arc<B>,
    profiles: Vec<FactoryCommandBuildProfile>,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Result<Self, OrdinaryBuildApplicationError> {
    if profiles.is_empty() || profiles.len() > MAX_FACTORY_EXECUTOR_BINDINGS {
      return Err(OrdinaryBuildApplicationError::Invalid);
    }
    Ok(Self {
      runs,
      reader: FactoryArtifactReader::new(artifacts.clone(), builds.clone(), bytes),
      builds,
      artifacts,
      catalog: crate::factory::commands::factory_command_catalog::FactoryCommandCatalog::builtin(profiles)?,
      candidate_context: None,
      validation_input: None,
      test_observation: None,
      authors: vec![],
      clock,
    })
  }

  /// Installs the same bounded deployment role and approved toolchain as dispatch.
  /// Approval is operator-owned and is never reconstructed from Job/report data.
  pub fn for_deployment(
    runs: Arc<R>,
    builds: Arc<Q>,
    artifacts: Arc<A>,
    bytes: Arc<B>,
    profiles: Vec<FactoryDeploymentCommandProfile>,
    approved: JobSpecToolchainPolicy,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Result<Self, OrdinaryBuildApplicationError> {
    Ok(Self {
      runs,
      reader: FactoryArtifactReader::new(artifacts.clone(), builds.clone(), bytes),
      builds,
      artifacts,
      catalog: crate::factory::commands::factory_command_catalog::FactoryCommandCatalog::deployment(
        profiles, approved,
      )?,
      candidate_context: None,
      validation_input: None,
      test_observation: None,
      authors: vec![],
      clock,
    })
  }

  /// Installs the exact private output policy for protected-test authors.
  /// Files and inventory remain opaque Artifacts; only the public Report is
  /// interpreted as Flow data. The author adapter separately verifies the bundle.
  pub fn with_protected_test_authoring(
    mut self,
    authors: Vec<FactoryProtectedTestAuthoringProfile>,
  ) -> Result<Self, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::Invalid;
    let mut seen = BTreeSet::new();
    if authors.len() != self.catalog.profiles().count()
      || authors.iter().any(|author| {
        !seen.insert(author.command().task_digest())
          || !crate::factory::validation::factory_protected_test_profile::protected_author_outputs_fit(
            author.private_outputs().count(),
            author.command().outputs.len(),
          )
          || !self
            .catalog
            .profiles()
            .any(|profile| profile.task_digest() == author.command().task_digest())
      })
    {
      return Err(Invalid);
    }
    self.authors = authors;
    Ok(self)
  }

  fn author(&self, intent: &FlowBuildIntent) -> Option<&FactoryProtectedTestAuthoringProfile> {
    self
      .authors
      .iter()
      .find(|author| author.command().matches_intent(intent))
  }

  /// Installs exact retained candidate recovery for readonly command consumers.
  /// No candidate input is accepted through the default observer.
  #[must_use]
  pub fn with_retained_candidate_context_source(
    mut self,
    source: Arc<dyn FactoryRetainedCandidateContextSource>,
  ) -> Self {
    self.candidate_context = Some(source);
    self
  }

  /// Installs the same exact private input proof used by the command compiler.
  /// Its closed retained identities and generated invocation metadata must all
  /// match the signed Job before a JSON result can become a semantic observation.
  #[must_use]
  pub fn with_protected_validation_input_source(
    mut self,
    source: Arc<dyn FactoryProtectedValidationInputSource>,
    report: EvidenceRequirement,
  ) -> Self {
    self.validation_input = Some((source, report));
    self
  }

  /// Rechecks the same private test inputs before trusting a baseline observation.
  #[must_use]
  pub fn with_protected_test_observation_input_source(
    mut self,
    source: Arc<dyn FactoryProtectedTestObservationInputSource>,
  ) -> Self {
    self.test_observation = Some(source);
    self
  }

  /// Selects the installed promotion role explicitly. Its immutable plan is
  /// rederived from the persisted admission and input, never from report JSON.
  #[must_use]
  pub fn with_promotion(mut self) -> Self {
    self.catalog = self.catalog.with_promotion();
    self
  }
}

struct InspectedAttempt {
  snapshot: FactoryRunSnapshot,
  intent: FlowBuildIntent,
  profile: FactoryCommandBuildProfile,
  uploads: Vec<ArtifactUploadRecord>,
  usage: BudgetUsage,
  succeeded: bool,
  completed_at: Timestamp,
  observed_at: Timestamp,
  input_snapshot: serde_json::Value,
  program: FactoryManagedJobProgram,
  candidate_instruction: Option<octacity_protocol::ChangeSetMaterializationV3>,
}

impl<R: FactoryRunStore, Q: BuildQueryStore, A: ArtifactRecordStore, B: ArtifactByteReader>
  FactoryCommandBuildOutputSource<R, Q, A, B>
{
  async fn inspect(
    &self,
    build_id: BuildId,
    attempt_id: AttemptId,
  ) -> Result<InspectedAttempt, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, Unavailable};
    let now = self.clock.now().map_err(|_| Unavailable)?;
    let build = self.builds.build(build_id).await.map_err(classify)?;
    let attempt = self.builds.attempt(attempt_id).await.map_err(classify)?;
    if build.build.id != build_id
      || !build.state.is_terminal()
      || build.updated_at > now
      || attempt.id != attempt_id
      || attempt.build_id != build_id
      || !attempt.state.is_terminal()
      || attempt.updated_at > now
      || attempt.jobs.len() != 1
    {
      return Err(Invalid);
    }
    let BuildOrigin::Factory(origin) = &build.origin else {
      return Err(Invalid);
    };
    let snapshot = self.runs.factory_run_snapshot(origin.run_id).await.map_err(classify)?;
    let mut intents = snapshot
      .flow
      .data
      .build_intents
      .iter()
      .filter(|intent| intent.node().id() == origin.node_attempt_id);
    let intent = intents.next().ok_or(Invalid)?.clone();
    let resource = intent.input().exact_resource().ok();
    let source_mode = matches!(intent.input().code(), Some(octacity_server_factory::FlowNodeCode::None))
      .then_some(octacity_server_domain::BuildSourceMode::SourceFreeV1);
    if intents.next().is_some()
      || build.build.validate().is_err()
      || build.build.source != source_mode
      || FactoryBuildOrigin::from_intent(&intent).map_err(|_| Invalid)? != *origin
      || build.build.project_id != intent.input().subject().project_id()
      || build.build.repository_id != resource.map(|resource| resource.repository_id())
      || build.build.configuration_id != intent.profile().build_configuration.id()
      || build.build.configuration_version != intent.profile().build_configuration.version()
      || build.build.immutable_revision.as_ref() != resource.map(|resource| resource.base_revision())
    {
      return Err(Invalid);
    }
    let profile = self.catalog.retained_profile(&intent, &snapshot.admitted_flow)?;
    if profile.requires_protected_tests() != self.test_observation.is_some() {
      return Err(Invalid);
    }
    if profile.observation_contract.is_none() {
      profile.observation_bindings()?;
    }
    let job = &attempt.jobs[0];
    let terminal = job.terminal.as_ref().ok_or(Unavailable)?;
    if job.attempt_id != attempt_id
      || !job.state.is_terminal()
      || job.assignment.is_none()
      || terminal.state != job.state
      || job.state == JobState::Succeeded && (terminal.timed_out || terminal.failure_class.is_some())
      || terminal.completed_at > now
      || job.updated_at > now
      || job.created_at < attempt.created_at
      || job.created_at < build.created_at
      || job.created_at < intent.node().started_at()
      || terminal.completed_at < job.created_at
    {
      return Err(Invalid);
    }
    self
      .catalog
      .validate_observed_toolchain(&build.build, &job.job.job_spec_template)?;
    let compiled = self.catalog.compile(&intent, &snapshot.admitted_flow)?;
    let program = verify_compiled_command_job(&intent, &snapshot.admitted_flow, profile, job, build_id, &compiled)?;
    let managed = job.job.job_spec_template.managed_intent().ok_or(Invalid)?;
    let query = ListPublishedArtifacts {
      build_id,
      attempt_id: Some(attempt_id),
      limit: MAX_ARTIFACT_PAGE_SIZE,
      visibility: ArtifactListVisibility::all(),
    };
    let uploads = if self.validation_input.is_some() {
      self.artifacts.list_verified_build_outputs(query).await
    } else {
      self.artifacts.list_published_artifacts(query).await
    }
    .map_err(classify)?;
    let mut names = BTreeSet::new();
    let mut total = 0_u64;
    for upload in &uploads {
      let identity = upload.artifact.identity();
      if identity.build_id != build_id
        || identity.attempt_id != attempt_id
        || identity.job_id != job.id()
        || !names.insert(identity.logical_name.as_str())
        || !profile
          .outputs
          .iter()
          .any(|output| output.kind().as_str() == identity.logical_name.as_str())
          && !self.author(&intent).is_some_and(|author| {
            author
              .private_outputs()
              .any(|name| name.as_str() == identity.logical_name.as_str())
          })
      {
        return Err(Invalid);
      }
      total = total.checked_add(identity.size_bytes).ok_or(Invalid)?;
    }
    // This is an upper bound over ordinary server-owned timestamps, not an
    // incomplete periodic Agent sample or self-reported command JSON usage.
    let elapsed_millis = u64::try_from(
      terminal
        .completed_at
        .unix_millis()
        .checked_sub(job.created_at.unix_millis())
        .ok_or(Invalid)?,
    )
    .map_err(|_| Invalid)?;
    Ok(InspectedAttempt {
      intent,
      profile: profile.clone(),
      uploads,
      usage: BudgetUsage {
        attempts: 0,
        elapsed_millis,
        output_bytes: total,
        tokens: 0,
        cost_micro_units: 0.into(),
      },
      succeeded: build.state == BuildState::Succeeded
        && attempt.state == AttemptState::Succeeded
        && job.state == JobState::Succeeded,
      completed_at: terminal.completed_at,
      snapshot,
      observed_at: now,
      input_snapshot: build.build.input_snapshot,
      program,
      candidate_instruction: managed
        .factory()
        .ok_or(OrdinaryBuildApplicationError::Invalid)?
        .change_set_materialization
        .clone(),
    })
  }

  async fn current(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<InspectedAttempt, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::Invalid;
    let latest = self.builds.latest_attempt(build).await.map_err(classify)?;
    if latest.id != attempt || latest.build_id != build {
      return Err(Invalid);
    }
    let mut inspected = self.inspect(build, attempt).await?;
    let mut current = latest;
    let mut seen = BTreeSet::from([attempt]);
    for _ in 0..MAX_FACTORY_ATTEMPTS {
      let Some(previous) = current.retry_of_attempt_id else {
        if current.number != AttemptNumber::FIRST {
          return Err(Invalid);
        }
        return Ok(inspected);
      };
      if !seen.insert(previous) {
        return Err(Invalid);
      }
      let predecessor = self.builds.attempt(previous).await.map_err(classify)?;
      if predecessor.id != previous
        || predecessor.build_id != build
        || predecessor.number.get().checked_add(1) != Some(current.number.get())
      {
        return Err(Invalid);
      }
      let spent = self.inspect(build, previous).await?;
      inspected.usage = inspected.usage.checked_add(spent.usage).ok_or(Invalid)?;
      current = predecessor;
    }
    Err(Invalid)
  }

  async fn outputs(
    &self,
    inspected: InspectedAttempt,
    maximum: u64,
    verified_validation: Option<&FactoryProtectedValidationMaterialization>,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, Unavailable};
    // Terminal resource facts survive cancellation. Only semantic completion
    // requires the input to remain the current uncancelled consumer.
    crate::factory::artifacts::factory_stored_candidate_context::verify_retained_consumer(
      &inspected.snapshot,
      &inspected.intent,
    )
    .map_err(|_| Invalid)?;
    if !inspected.succeeded {
      return Ok(FactoryNodeBuildOutputObservation::ExecutionStopped {
        rejection: None,
        usage: Some(inspected.usage),
      });
    }
    let InspectedAttempt {
      snapshot,
      intent,
      profile,
      uploads,
      usage,
      completed_at,
      observed_at: now,
      input_snapshot,
      program,
      candidate_instruction,
      ..
    } = inspected;
    if maximum > MAX_ARTIFACT_READ_BYTES
      || usage.output_bytes > maximum
      || usage.output_bytes > intent.budget().max_output_bytes()
    {
      return Err(Invalid);
    }
    let author = self.author(&intent);
    if uploads.len() != profile.outputs.len() + author.map_or(0, |author| author.private_outputs().count()) {
      return Err(Unavailable);
    }
    if (self.catalog.is_promotion() && self.validation_input.is_some())
      || (author.is_some() && (self.catalog.is_promotion() || self.validation_input.is_some()))
    {
      return Err(Invalid);
    }
    let required_until =
      Timestamp::from_unix_millis(now.unix_millis().checked_add(1).ok_or(Invalid)?).map_err(|_| Invalid)?;
    let has_candidate = intent
      .input()
      .context()
      .is_some_and(|context| context.subject().candidate().is_some());
    if has_candidate && profile.candidate_capture_tool.is_none() {
      return Err(Invalid);
    }
    let recovered;
    let validation = if let Some((source, _)) = &self.validation_input {
      if !has_candidate {
        return Err(Invalid);
      }
      let materialized = if let Some(verified) = verified_validation {
        verified
      } else {
        recovered = match source.retained_materialization(&intent).await {
          Ok(materialized) => materialized,
          Err(error) => {
            if let Some(rejection) = error.validation_input_rejection() {
              return Ok(FactoryNodeBuildOutputObservation::ExecutionStopped {
                rejection: Some(rejection),
                usage: Some(usage),
              });
            }
            return Err(Unavailable);
          }
        };
        &recovered
      };
      if materialized.input() != intent.input() {
        return Err(Invalid);
      }
      Some(materialized)
    } else {
      if verified_validation.is_some() {
        return Err(Invalid);
      }
      None
    };
    let candidate = if has_candidate && validation.is_none() {
      Some(
        self
          .candidate_context
          .as_ref()
          .ok_or(Invalid)?
          .read_retained_candidate_context(&intent, now, intent.node().deadline().max(required_until))
          .await
          .map_err(|_| Unavailable)?,
      )
    } else {
      None
    };
    let test_observation = if let Some(source) = &self.test_observation {
      if has_candidate || validation.is_some() {
        return Err(Invalid);
      }
      Some(
        source
          .observation_inputs(&intent)
          .await
          .map_err(super::factory_command::command_input_error)?,
      )
    } else {
      None
    };
    let compiled = self.catalog.compile(&intent, &snapshot.admitted_flow)?;
    let compiled = if let Some(proof) = &test_observation {
      compiled.with_test_observation_inputs(proof)?
    } else if let Some(validation) = validation {
      compiled.with_protected_validation(validation)?
    } else if let Some(candidate) = &candidate {
      compiled.with_candidate(candidate.candidate(), now)?
    } else {
      compiled
    };
    if self.catalog.is_promotion() {
      PromotionPlan::freeze(&snapshot.admitted_flow, intent.input())
        .map_err(|_| Invalid)?
        .authorize(&snapshot.work, &snapshot.admitted_flow, intent.input())
        .map_err(|_| Invalid)?;
    }
    let expected = compiled.managed_program(
      crate::factory::execution::factory_environment_inputs::without_prepared_dependencies(
        program.protected_inputs.clone(),
        &intent,
        &snapshot.admitted_flow,
        &profile.pipeline_node,
        &input_snapshot,
      )?,
    )?;
    let expected_materialization = if let Some(validation) = validation {
      Some(validation.wire_inputs(&[]).map_err(|_| Invalid)?.0)
    } else {
      candidate
        .as_ref()
        .map(|candidate| candidate.candidate().materialization(intent.input(), now))
        .transpose()?
        .map(|source| source.wire_inputs().0)
    };
    if expected.execution != program.execution
      || expected.required_enforcement != program.required_enforcement
      || candidate_instruction != expected_materialization
    {
      return Err(Invalid);
    }
    let result_deadline = if validation.is_some() {
      Timestamp::from_unix_millis(
        completed_at
          .unix_millis()
          .checked_add(PROTECTED_VALIDATION_FRESHNESS_MILLIS)
          .ok_or(Invalid)?,
      )
      .map_err(|_| Invalid)?
    } else {
      intent.node().deadline()
    };
    let fresh_until = uploads
      .iter()
      .filter_map(|upload| upload.artifact.identity().retention.delete_after())
      .chain(
        validation
          .and_then(|proof| proof.retained_until())
          .or_else(|| test_observation.as_ref().and_then(|proof| proof.retained_until())),
      )
      .fold(result_deadline, Timestamp::min);
    let validation_stop_at = |at| -> Result<_, OrdinaryBuildApplicationError> {
      let Some(proof) = validation else { return Ok(None) };
      let rejection = proof.expiry_rejection_at(at, fresh_until).map_err(|_| Unavailable)?;
      Ok(
        rejection.map(|rejection| FactoryNodeBuildOutputObservation::ExecutionStopped {
          usage: Some(usage),
          rejection: Some(rejection),
        }),
      )
    };
    if let Some(stopped) = validation_stop_at(now)? {
      return Ok(stopped);
    }
    let verified_at = uploads
      .iter()
      .filter_map(|upload| upload.artifact.published_at())
      .max()
      .ok_or(Unavailable)?;
    if verified_at >= fresh_until {
      return Err(Invalid);
    }
    let mut documents = Vec::with_capacity(uploads.len());
    let mut inconclusive = false;
    let mut rejection = None;
    for upload in &uploads {
      let identity = upload.artifact.identity();
      let installed = profile
        .outputs
        .iter()
        .find(|output| output.kind().as_str() == identity.logical_name.as_str())
        .or_else(|| {
          author
            .filter(|author| {
              author
                .private_outputs()
                .any(|name| name.as_str() == identity.logical_name.as_str())
            })
            .map(|author| author.inventory())
        })
        .ok_or(Invalid)?;
      let kind = match identity.artifact_type {
        ArtifactType::Artifact => EvidenceOutputKind::Artifact,
        ArtifactType::Report(_) => EvidenceOutputKind::Report,
      };
      // Ordinary Report publication preserves the Agent's binary transfer type.
      // The installed schema, not this transport label, still validates JSON.
      let json_transport = identity.media_type.as_str() == "application/json"
        || (kind == EvidenceOutputKind::Report && identity.media_type.as_str() == "application/octet-stream");
      let opaque = author.is_some() && kind == EvidenceOutputKind::Artifact;
      if kind != installed.output_kind() || (!opaque && !json_transport) {
        return Err(Invalid);
      }
      let retained = self
        .reader
        .read(ReadFactoryArtifact {
          project_id: intent.input().subject().project_id(),
          artifact: FactoryArtifactReference::new(
            identity.artifact_id,
            FactoryDigest::from_bytes(identity.digest.as_bytes()),
            identity.size_bytes,
          )
          .map_err(|_| Invalid)?,
          maximum_bytes: maximum,
          observed_at: now,
          required_until: required_until.max(fresh_until),
        })
        .await;
      let retained = match retained {
        Ok(retained) => retained,
        Err(_) => {
          if validation.is_some()
            && let Some(stopped) = validation_stop_at(self.clock.now().map_err(|_| Unavailable)?.max(now))?
          {
            return Ok(stopped);
          }
          return Err(Unavailable);
        }
      };
      let data = if opaque {
        None
      } else {
        let schema = snapshot.admitted_flow.data_schema(installed.schema()).ok_or(Invalid)?;
        let value = serde_json::from_slice(retained.bytes()).map_err(|_| Invalid)?;
        if let Some(reason) = validation
          .zip(self.validation_input.as_ref())
          .and_then(|(proof, (_, report))| {
            protected_validation_output_rejection(report, installed, proof, schema, &value)
          })
        {
          rejection = Some(reason);
          continue;
        }
        Some(FlowVerifiedBuildData::new(schema.clone(), value).map_err(|_| Invalid)?)
      };
      if identity.logical_name.as_str() == intent.profile().result_output.as_str()
        && let Some(contract) = &profile.observation_contract
      {
        let report = data.as_ref().ok_or(Invalid)?;
        let finding = super::factory_command_observation::verify_command_observation(
          contract,
          &intent,
          report.payload().value(),
          test_observation
            .as_ref()
            .map(FactoryProtectedTestObservationInputs::classes),
        )?;
        inconclusive = contract.stop_on_indeterminate && finding == FactoryCommandFinding::Indeterminate;
      }
      documents.push(FactoryNodeBuildOutputDocument {
        record: retained.record().clone(),
        bytes: retained.bytes().to_vec(),
        data,
        schema: installed.schema().clone(),
        tool: installed.tool().clone(),
        plugin: installed.plugin().clone(),
      });
    }
    let current = self
      .runs
      .factory_run_snapshot(intent.input().factory_run_id())
      .await
      .map_err(classify)?;
    crate::factory::artifacts::factory_stored_candidate_context::verify_retained_consumer(&current, &intent)
      .map_err(|_| Invalid)?;
    let actual_now = self.clock.now().map_err(|_| Unavailable)?.max(now);
    if let Some(stopped) = validation_stop_at(actual_now)? {
      return Ok(stopped);
    }
    if candidate
      .as_ref()
      .is_some_and(|context| !context.is_retained_at(actual_now))
      || uploads.iter().any(|upload| {
        upload
          .artifact
          .identity()
          .retention
          .delete_after()
          .is_some_and(|deadline| actual_now >= deadline)
      })
    {
      return Err(Invalid);
    }
    if inconclusive || rejection.is_some() {
      return Ok(FactoryNodeBuildOutputObservation::ExecutionStopped {
        rejection,
        usage: Some(usage),
      });
    }
    Ok(FactoryNodeBuildOutputObservation::Verified(Box::new(
      FactoryNodeBuildOutputs {
        execution: FactoryNodeBuildExecutionFacts {
          profile: intent.profile().clone(),
          input_digest: intent.input().digest().map_err(|_| Invalid)?,
          permissions: intent.permissions().clone(),
          budget: intent.budget(),
          deadline: intent.node().deadline(),
        },
        documents,
        usage: BudgetUsage { attempts: 1, ..usage },
        verified_at,
        fresh_until,
      },
    )))
  }
}

/// Routes the diagnostic through the verifier's exact evidence requirement,
/// whether the Flow selects the report as its main result or as evidence.
pub(crate) fn protected_validation_output_rejection(
  report: &EvidenceRequirement,
  output: &EvidenceRequirement,
  proof: &FactoryProtectedValidationMaterialization,
  schema: &FlowDataSchema,
  value: &serde_json::Value,
) -> Option<FlowResultRejection> {
  if report != output {
    return None;
  }
  proof.empty_repository_targets_rejection(schema, value)
}

#[async_trait]
impl<R: FactoryRunStore, Q: BuildQueryStore, A: ArtifactRecordStore, B: ArtifactByteReader> FactoryNodeBuildOutputSource
  for FactoryCommandBuildOutputSource<R, Q, A, B>
{
  async fn terminal_usage(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<BudgetUsage, OrdinaryBuildApplicationError> {
    Ok(self.current(build, attempt).await?.usage)
  }
  async fn published_outputs(
    &self,
    build: BuildId,
    attempt: AttemptId,
    max_bytes: u64,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    self.outputs(self.current(build, attempt).await?, max_bytes, None).await
  }
  async fn published_outputs_with_validation(
    &self,
    build: BuildId,
    attempt: AttemptId,
    max_bytes: u64,
    validation: &FactoryProtectedValidationMaterialization,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    self
      .outputs(self.current(build, attempt).await?, max_bytes, Some(validation))
      .await
  }
}
fn classify(error: StoreError) -> OrdinaryBuildApplicationError {
  match error {
    StoreError::Unavailable => OrdinaryBuildApplicationError::Unavailable,
    _ => OrdinaryBuildApplicationError::Invalid,
  }
}

/// Verifies the installed command and its signed immutable Job inputs without
/// requiring terminal state. Callers independently establish current Job/Lease
/// ownership and prove any additional retained candidate or validation inputs.
pub(crate) fn verify_command_job(
  intent: &FlowBuildIntent,
  admitted: &AdmittedFlow,
  profile: &FactoryCommandBuildProfile,
  job: &JobRecord,
  build_id: BuildId,
) -> Result<FactoryManagedJobProgram, OrdinaryBuildApplicationError> {
  let compiled = compile_factory_command_task(intent, admitted, profile)?;
  verify_compiled_command_job(intent, admitted, profile, job, build_id, &compiled)
}
fn verify_compiled_command_job(
  intent: &FlowBuildIntent,
  admitted: &AdmittedFlow,
  profile: &FactoryCommandBuildProfile,
  job: &JobRecord,
  build_id: BuildId,
  compiled: &CompiledFactoryCommandTask,
) -> Result<FactoryManagedJobProgram, OrdinaryBuildApplicationError> {
  use OrdinaryBuildApplicationError::Invalid;
  let permissions = resolve_factory_permissions(
    &profile.project_permissions,
    &intent
      .execution_ceiling(admitted.limits().permissions())
      .map_err(|_| Invalid)?,
    intent.permissions(),
    &profile.local_permissions,
  )
  .map_err(|_| Invalid)?;
  if &permissions != intent.permissions() {
    return Err(Invalid);
  }
  let template = &job.job.job_spec_template;
  let managed = template.managed_intent().ok_or(Invalid)?;
  let causality = managed.factory().ok_or(Invalid)?;
  let origin = FactoryBuildOrigin::from_intent(intent).map_err(|_| Invalid)?;
  if template.build_id() != build_id
    || template.source_revision()
      != intent
        .input()
        .exact_resource()
        .ok()
        .map(|resource| resource.base_revision())
    || template.execution_deadline() != Some(intent.node().deadline())
    || template.pipeline_node_id() != &profile.pipeline_node
    || managed.permissions() != &factory_job_permissions(&permissions).map_err(|_| Invalid)?
    || causality.factory_run_id != origin.run_id.to_string()
    || causality.node_attempt_id != origin.node_attempt_id.to_string()
    || causality.input_digest != origin.input_digest.to_string()
    || causality.subject_digest != intent.input().subject().digest().to_string()
    || causality.factory_configuration_id != intent.input().configuration().id().to_string()
    || causality.factory_configuration_version != intent.input().configuration().version().get()
    || causality.flow_run_id != intent.input().flow_run_id().to_string()
    || causality.workflow_cycle_id != intent.input().cycle_id().to_string()
    || causality.source_write_paths.is_some()
    || causality.change_set_capture.is_some()
    || template
      .placement_policy()
      .octa
      .plugin_digests
      .get(profile.plugin.identity().as_str())
      != Some(&profile.plugin.digest().to_string())
  {
    return Err(Invalid);
  }
  template.validate().map_err(|_| Invalid)?;
  // Every generated document for this installed role participates in attribution.
  // Candidate/private retained inputs still require their separate opaque proof.
  let program = compiled.attribution_program(managed.protected_inputs())?;
  let source_scope = factory_job_source_scope(intent.input(), &permissions).map_err(|_| Invalid)?;
  let required = crate::factory::execution::factory_build_materialization::managed_factory_enforcement(
    &program.required_enforcement,
    causality,
  );
  if causality.source_scope != source_scope
    || managed.execution() != &program.execution
    || template.required_factory_enforcement() != Some(required.as_slice())
  {
    return Err(Invalid);
  }
  Ok(FactoryManagedJobProgram {
    execution: managed.execution().clone(),
    protected_inputs: managed.protected_inputs().clone(),
    required_enforcement: program.required_enforcement,
  })
}
