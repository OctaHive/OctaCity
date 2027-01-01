//! Ordinary command execution with exact protected-input result verification.
use crate::factory::execution::factory_node_build::{build_error, factory_build_request};
use crate::{
  ApplicationError, FactoryCandidateContext, FactoryExecutionClock, FactoryNodeBuildAdapter,
  FactoryNodeBuildOutputObservation, FactoryNodeBuildOutputSource, FactoryNodeCancellationStep,
  FactoryNodeExecutionRequest, FactoryNodeExecutionStep, FactoryNodeExecutor, FactoryProtectedValidationClassResult,
  FactoryProtectedValidationMaterialization, FactoryProtectedValidationReport, FactoryScopedValidationCall,
  FactoryTerminalBuildUsage, OrdinaryBuildApplicationError, OrdinaryBuildCancellationApplication,
};
use async_trait::async_trait;
use octacity_server_domain::{AttemptId, BuildId, Timestamp};
use octacity_server_factory::{
  AdmittedFlow, BudgetUsage, DeterministicGateOutcome, EvidenceOutputKind, EvidenceRequirement, FactoryDigest,
  FlowBuildIntent, FlowNodeKind, FlowPreparationFailure, FlowResultRejection, FlowVerifiedBuildData,
};
use octacity_server_store::{BuildQueryStore, FactoryScopedBuildCaller};
use serde::Deserialize;
use std::sync::Arc;

/// Trusted compiler port that restores verified candidates and retained tests
/// from the input's explicit Context selections. It must never infer a logical
/// node name, select a mutable latest candidate or acquire undeclared Artifacts.
#[async_trait]
pub trait FactoryProtectedValidationInputSource: Send + Sync {
  /// Resolves the same exact materialization used to sign the ordinary command Job.
  async fn materialization(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError>;

  /// Recovers evidence for an independently accepted Build after the dispatch window.
  /// The caller still verifies the exact execution and its output freshness.
  async fn retained_materialization(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
    self.materialization(intent).await
  }

  /// Compiles private inputs using the candidate already verified under the dispatch claim.
  async fn materialization_with_candidate(
    &self,
    intent: &FlowBuildIntent,
    _candidate: &FactoryCandidateContext,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
    self.materialization(intent).await
  }
}

/// Bounded verification status for the authorized Tester invocation.
/// Artifact references, test contents and runner logs stay with the Build.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum FactoryScopedValidationVerdict {
  /// The runner has not produced a verified terminal result yet.
  Waiting,
  /// Execution stopped without a verified verdict.
  Stopped,
  /// Outcome derived from the exact independently verified report.
  Verified {
    /// Runner verdict across the complete declared classes.
    outcome: DeterministicGateOutcome,
    /// Class names and results without diagnostics or private references.
    classes: Vec<FactoryProtectedValidationClassResult>,
  },
}

impl From<FactoryScopedValidationVerdict> for octacity_protocol::ScopedValidationVerdict {
  fn from(verdict: FactoryScopedValidationVerdict) -> Self {
    use octacity_protocol::{ScopedValidationClass, ScopedValidationOutcome};
    let convert = |outcome| match outcome {
      DeterministicGateOutcome::Passed => ScopedValidationOutcome::Passed,
      DeterministicGateOutcome::Failed => ScopedValidationOutcome::Failed,
      DeterministicGateOutcome::Indeterminate => ScopedValidationOutcome::Indeterminate,
    };
    match verdict {
      FactoryScopedValidationVerdict::Waiting => Self::Waiting,
      FactoryScopedValidationVerdict::Stopped => Self::Stopped,
      FactoryScopedValidationVerdict::Verified { outcome, classes } => Self::Verified {
        outcome: convert(outcome),
        classes: classes
          .into_iter()
          .map(|result| ScopedValidationClass {
            class: result.class.as_str().to_owned(),
            outcome: convert(result.outcome),
          })
          .collect(),
      },
    }
  }
}
/// Installed command capability. Results are verified before common completion;
/// configured deterministic gates remain responsible for routing the outcome.
pub struct FactoryProtectedValidationAdapter<B, O, V: ?Sized> {
  builds: Arc<B>,
  outputs: Arc<O>,
  inputs: Arc<V>,
  report: EvidenceRequirement,
  facts: EvidenceRequirement,
  clock: Arc<dyn FactoryExecutionClock>,
  #[cfg(test)]
  scoped_launch: bool,
}
impl<B, O, V: ?Sized> FactoryProtectedValidationAdapter<B, O, V> {
  /// Binds existing ordinary execution, exact compiler inputs and declared outputs.
  pub fn new(
    builds: Arc<B>,
    outputs: Arc<O>,
    inputs: Arc<V>,
    report: EvidenceRequirement,
    facts: EvidenceRequirement,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Self {
    Self {
      builds,
      outputs,
      inputs,
      report,
      facts,
      clock,
      #[cfg(test)]
      scoped_launch: false,
    }
  }

  // Compare both observers over the same stored test intent. Production mode
  // always comes from the exact admitted definition.
  #[cfg(test)]
  pub(crate) fn with_scoped_launch(mut self) -> Self {
    self.scoped_launch = true;
    self
  }

  fn requires_scoped_launch(&self, request: &FactoryNodeExecutionRequest<'_>) -> bool {
    #[cfg(test)]
    if self.scoped_launch {
      return true;
    }
    request
      .admitted
      .closure()
      .definition(request.input.definition())
      .is_some_and(|definition| definition.scoped_validation_caller(request.input.node()).is_some())
  }
}
impl<B, O, V> FactoryProtectedValidationAdapter<B, O, V>
where
  B: OrdinaryBuildCancellationApplication + BuildQueryStore,
  O: FactoryNodeBuildOutputSource,
  V: FactoryProtectedValidationInputSource + ?Sized,
{
  async fn validation_intent<'a>(
    &self,
    request: &FactoryNodeExecutionRequest<'a>,
  ) -> Result<&'a FlowBuildIntent, ApplicationError> {
    let intent = request.build.ok_or_else(ApplicationError::invalid)?;
    if intent.node() != request.attempt
      || intent.input() != request.input
      || intent.node().node_kind() != FlowNodeKind::BuildCommand
    {
      return Err(ApplicationError::invalid());
    }
    intent
      .node()
      .verify_observer(&request.ownership, request.observed_at)
      .map_err(|_| ApplicationError::invalid())?;
    let node = request
      .admitted
      .closure()
      .definition(request.input.definition())
      .and_then(|definition| definition.node(request.input.node()))
      .ok_or_else(ApplicationError::invalid)?;
    let binding = intent
      .admitted_binding(request.admitted)
      .map_err(|_| ApplicationError::invalid())?;
    let primary = binding.result_output == *self.report.kind()
      && binding.result_output_kind == self.report.output_kind()
      && binding.result_tool() == self.report.tool()
      && binding.plugin == *self.report.plugin()
      && node
        .outcome(intent.result_outcome())
        .is_some_and(|outcome| outcome.schema() == self.report.schema());
    if self.report.output_kind() != EvidenceOutputKind::Report
      || self.facts.output_kind() != EvidenceOutputKind::Report
      || !binding.evidence.contains(&self.facts)
      || (!primary && !binding.evidence.contains(&self.report))
    {
      // An accepted Build with a lost response must not become a pre-Build refusal.
      if self
        .builds
        .factory_build_for_operation(intent.operation_id().map_err(|_| ApplicationError::invalid())?)
        .await
        .map_err(build_error)?
        .is_some()
      {
        return Err(ApplicationError::invalid());
      }
      return Err(ApplicationError::FactoryPreparationRejected(
        FlowPreparationFailure::ProtectedVerifierOutputMismatch,
      ));
    }
    Ok(intent)
  }
  /// Starts the exact retained runner operation after the caller has resolved
  /// the authorized Tester lease. Replay uses ordinary Build acceptance.
  pub async fn launch_scoped(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
    caller: FactoryScopedBuildCaller,
  ) -> Result<(), ApplicationError> {
    if !self.requires_scoped_launch(&request) {
      return Err(ApplicationError::invalid());
    }
    let intent = self.validation_intent(&request).await?;
    let build = factory_build_request(intent, request.ownership)?;
    if self
      .builds
      .factory_build_for_operation(build.operation_id)
      .await
      .map_err(build_error)?
      .is_none()
    {
      if request.observed_at >= intent.node().deadline() {
        return Err(ApplicationError::invalid());
      }
      self
        .builds
        .create_scoped_factory_build(build, caller)
        .await
        .map_err(build_error)?;
    }
    Ok(())
  }

  /// Observes the Factory-owned runner without dispatching it. The caller
  /// must resolve the request from an authorized Tester lease and frozen Flow.
  pub async fn scoped_verdict(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<FactoryScopedValidationVerdict, ApplicationError> {
    if !self.requires_scoped_launch(&request) {
      return Err(ApplicationError::invalid());
    }
    use FactoryScopedValidationVerdict::*;
    let intent = self.validation_intent(&request).await?;
    if self
      .builds
      .factory_build_for_operation(intent.operation_id().map_err(|_| ApplicationError::invalid())?)
      .await
      .map_err(build_error)?
      .is_none()
    {
      return Ok(if request.observed_at < intent.node().deadline() {
        Waiting
      } else {
        Stopped
      });
    }
    Ok(match self.observe(request).await? {
      FactoryNodeExecutionStep::Waiting { .. } => Waiting,
      FactoryNodeExecutionStep::RecoveringAction { .. }
      | FactoryNodeExecutionStep::PublicationRejectedBeforeWrite { .. } => return Err(ApplicationError::invalid()),
      FactoryNodeExecutionStep::ExecutionStopped { .. } | FactoryNodeExecutionStep::StoppedWithoutUsage { .. } => {
        Stopped
      }
      FactoryNodeExecutionStep::Completed { record, .. } => {
        let value = if record
          .primary_build_output()
          .is_some_and(|output| &output.name == self.report.kind())
        {
          record.payload().value()
        } else {
          record
            .build_provenance()
            .and_then(|build| build.outputs().iter().find(|output| &output.name == self.report.kind()))
            .and_then(|output| output.data.as_ref())
            .ok_or_else(ApplicationError::invalid)?
            .payload()
            .value()
        };
        let report = FactoryProtectedValidationReport::deserialize(value).map_err(|_| ApplicationError::invalid())?;
        Verified {
          outcome: report.verdict(),
          classes: report.classes,
        }
      }
    })
  }
}
#[async_trait]
impl<B, O, V> FactoryNodeExecutor for FactoryProtectedValidationAdapter<B, O, V>
where
  B: OrdinaryBuildCancellationApplication + BuildQueryStore,
  O: FactoryNodeBuildOutputSource,
  V: FactoryProtectedValidationInputSource + ?Sized,
{
  async fn scoped_validation(
    &self,
    action: FactoryScopedValidationCall,
    request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<FactoryScopedValidationVerdict, ApplicationError> {
    match action {
      FactoryScopedValidationCall::Start(caller) => {
        self.launch_scoped(request, caller).await?;
        Ok(FactoryScopedValidationVerdict::Waiting)
      }
      FactoryScopedValidationCall::Status => self.scoped_verdict(request).await,
    }
  }

  async fn observe(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
    let intent = self.validation_intent(&request).await?;
    let outputs = Arc::new(ProtectedValidationBuildOutputs {
      validator: self,
      intent,
      admitted: request.admitted,
      observed_at: request.observed_at,
    });
    FactoryNodeBuildAdapter::new(self.builds.clone(), outputs)
      .observe_execution(request, async || {
        let error = self.inputs.retained_materialization(intent).await.err()?;
        error.validation_input_rejection()
      })
      .await
  }
  async fn cancel(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
    at: Timestamp,
  ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
    FactoryNodeExecutor::cancel(
      &FactoryNodeBuildAdapter::new(self.builds.clone(), self.outputs.clone()),
      request,
      at,
    )
    .await
  }
}

// Terminal output qualification owns one restored proof. Ordinary state and
// accounting are available independently, including while evidence is missing.
struct ProtectedValidationBuildOutputs<'a, B, O, V: ?Sized> {
  validator: &'a FactoryProtectedValidationAdapter<B, O, V>,
  intent: &'a FlowBuildIntent,
  admitted: &'a AdmittedFlow,
  observed_at: Timestamp,
}

#[async_trait]
impl<B, O, V> FactoryNodeBuildOutputSource for ProtectedValidationBuildOutputs<'_, B, O, V>
where
  B: BuildQueryStore,
  O: FactoryNodeBuildOutputSource,
  V: FactoryProtectedValidationInputSource + ?Sized,
{
  async fn terminal_usage(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<BudgetUsage, OrdinaryBuildApplicationError> {
    self.validator.outputs.terminal_usage(build, attempt).await
  }

  async fn terminal_consumption(
    &self,
    build: BuildId,
    attempt: AttemptId,
  ) -> Result<FactoryTerminalBuildUsage, OrdinaryBuildApplicationError> {
    self.validator.outputs.terminal_consumption(build, attempt).await
  }

  async fn published_outputs(
    &self,
    build: BuildId,
    attempt: AttemptId,
    maximum: u64,
  ) -> Result<FactoryNodeBuildOutputObservation, OrdinaryBuildApplicationError> {
    use OrdinaryBuildApplicationError::{Invalid, Unavailable};
    let validator = self.validator;
    let materialized = match validator.inputs.retained_materialization(self.intent).await {
      Ok(proof) if proof.input() == self.intent.input() => proof,
      Ok(_) => return Err(Invalid),
      Err(error) => {
        let rejection = error.validation_input_rejection().ok_or(Unavailable)?;
        return Ok(FactoryNodeBuildOutputObservation::ExecutionStopped {
          usage: None,
          rejection: Some(rejection),
        });
      }
    };
    let observed_at = || validator.clock.now().map(|now| now.max(self.observed_at));
    let outputs = super::factory_verified_build_outputs::VerifiedNodeBuildOutputs {
      builds: validator.builds.as_ref(),
      source: validator.outputs.as_ref(),
      intent: self.intent,
      validation: Some(&materialized),
      qualify: |_: &octacity_server_factory::FlowBuildExecution,
                observation: &mut FactoryNodeBuildOutputObservation| {
        let outputs = match observation {
          FactoryNodeBuildOutputObservation::Verified(outputs) => outputs,
          FactoryNodeBuildOutputObservation::ExecutionStopped {
            rejection: Some(FlowResultRejection::ValidationEvidenceExpired),
            ..
          } => return materialized.input_expiry_rejection_at(observed_at()?),
          FactoryNodeBuildOutputObservation::ExecutionStopped { .. } => return Ok(None),
        };
        let selected = |requirement: &EvidenceRequirement| {
          crate::factory::execution::factory_node_build::selected_document(
            &outputs.documents,
            requirement.kind(),
            requirement.output_kind(),
            requirement.schema(),
            requirement.tool(),
            requirement.plugin(),
          )
        };
        let document = selected(&validator.report)?;
        let report: FactoryProtectedValidationReport =
          serde_json::from_slice(&document.bytes).map_err(|_| ApplicationError::invalid())?;
        if let Some(rejection) = materialized.repository_check_rejection(&report) {
          return Ok(Some(rejection));
        }
        materialized.verify_report(&report)?;
        let facts_document = selected(&validator.facts)?;
        let facts_id = facts_document.record.identity().artifact_id;
        let mut facts: serde_json::Value =
          serde_json::from_slice(&facts_document.bytes).map_err(|_| ApplicationError::invalid())?;
        // The installed runner wrote the frozen execution deadline as its default expiry.
        // Use the server-qualified window for that value while retaining explicit expiries.
        let deadline = self.intent.node().deadline();
        let project_server_expiry =
          outputs.fresh_until != deadline && facts["fresh_until"].as_i64() == Some(deadline.unix_millis());
        if project_server_expiry {
          facts["fresh_until"] = serde_json::json!(outputs.fresh_until);
        }
        let expires = materialized.verify_facts_identity(
          &report,
          FactoryDigest::content_sha256(&document.bytes),
          &facts,
          outputs.fresh_until,
        )?;
        let rejection = materialized.expiry_rejection_at(observed_at()?, expires)?;
        if project_server_expiry && rejection.is_none() {
          let schema = self
            .admitted
            .data_schema(validator.facts.schema())
            .ok_or_else(ApplicationError::invalid)?;
          let data = FlowVerifiedBuildData::new(schema.clone(), facts).map_err(|_| ApplicationError::invalid())?;
          outputs
            .documents
            .iter_mut()
            .find(|document| document.record.identity().artifact_id == facts_id)
            .ok_or_else(ApplicationError::invalid)?
            .data = Some(data);
        }
        Ok(rejection)
      },
    };
    outputs.published_outputs(build, attempt, maximum).await
  }
}
