//! Fenced execution of configured nodes over one common append-only journal.
use crate::{ApplicationError, FactoryReconciliationError};
use async_trait::async_trait;
use octacity_server_domain::Timestamp;
use octacity_server_factory::*;
use octacity_server_store::*;
use std::sync::Arc;

/// Trusted owner time, read again after asynchronous capability calls.
/// Provider result timestamps never extend execution or observer ownership.
pub trait FactoryExecutionClock: Send + Sync {
  /// Reads authoritative wall time, failing closed if the clock is unavailable.
  fn now(&self) -> Result<Timestamp, ApplicationError>;
}
/// Production wall clock shared by configured Flow and node owners.
pub struct SystemFactoryExecutionClock;
impl FactoryExecutionClock for SystemFactoryExecutionClock {
  fn now(&self) -> Result<Timestamp, ApplicationError> {
    let millis = std::time::SystemTime::now()
      .duration_since(std::time::UNIX_EPOCH)
      .ok()
      .and_then(|duration| i64::try_from(duration.as_millis()).ok())
      .ok_or_else(ApplicationError::unavailable)?;
    Timestamp::from_unix_millis(millis).map_err(|_| ApplicationError::unavailable())
  }
}

/// Exact owning Flow and cycle; node names carry no runtime semantics.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryNodeTarget {
  /// Persisted Flow instance.
  pub flow_run_id: FlowRunId,
  /// Persisted workflow cycle.
  pub cycle_id: WorkflowCycleId,
  /// Operator-defined node key.
  pub node: FactoryKey,
}

/// Owner-verified proof view shared with built-in actions.
/// Generic plugins cannot inspect the Run's other inputs or journal.
#[derive(Clone, Copy)]
pub struct FactoryActionSnapshot<'a>(pub(crate) &'a FactoryRunSnapshot);

#[cfg(any(test, feature = "test-support"))]
impl<'a> FactoryActionSnapshot<'a> {
  /// Supplies a frozen owner snapshot to an application contract test.
  #[must_use]
  pub fn fixture(snapshot: &'a FactoryRunSnapshot) -> Self {
    Self(snapshot)
  }
}
/// Frozen request supplied only after its input and attempt have been committed.
pub struct FactoryNodeExecutionRequest<'a> {
  /// Exact owning Run, independent of capability lifecycle records.
  pub run_id: FactoryRunId,
  /// Immutable admitted graph and its selected contracts.
  pub admitted: &'a AdmittedFlow,
  /// Immutable source identity and subject, with no capability execution history.
  pub work: &'a WorkEnvelope,
  /// Frozen input, including selected context and source provenance.
  pub input: &'a FlowNodeInput,
  /// Persisted attempt owning this operation.
  pub attempt: &'a NodeAttempt,
  /// Persisted ordinary Build intent for command and reasoning execution.
  pub build: Option<&'a FlowBuildIntent>,
  /// Current successor or original observer ownership.
  pub ownership: FactoryClaimOwnership,
  /// Authoritative observation time.
  pub observed_at: Timestamp,
}
impl FactoryNodeExecutionRequest<'_> {
  /// Classifies absent exact dispatch from this Run's retained qualification, without selecting a replacement.
  pub fn missing_execution_error(&self) -> ApplicationError {
    self.build.map_or_else(ApplicationError::invalid, |intent| {
      super::factory_node_build::build_error(crate::OrdinaryBuildApplicationError::missing_execution(
        intent,
        self.admitted,
      ))
    })
  }
}
/// Observations from a trusted execution adapter; routing remains in the definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryNodeOutboxEffect {
  /// Stable logical side-effect identity, reused by the selected dispatcher.
  pub operation_id: FactoryDigest,
  /// Registered technical effect family, independent of Flow and node names.
  pub kind: FactoryKey,
}

/// Observations from a trusted execution adapter; routing remains in the definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FactoryNodeExecutionStep {
  /// No terminal execution observation yet.
  Waiting {
    /// Exact ordinary execution to retain, when execution uses a Build.
    execution: Option<Box<FlowBuildExecution>>,
  },
  /// A trusted action has an unknown outcome and can reconcile the same attempt.
  RecoveringAction {
    /// Evidence and scheduling retained for the next observation.
    recovery: FactoryActionRecovery,
    /// A proved pre-write failure can release this exact reservation with the checkpoint.
    release: Option<octacity_server_store::FactoryPublicationWriteClaim>,
  },
  /// The configured action rejected publication before dispatch.
  PublicationRejectedBeforeWrite {
    /// Semantic failure of the exact attempt.
    record: Box<FlowNodeRecord>,
    /// Remove the exact write reservation together with this outcome.
    release: octacity_server_store::FactoryPublicationWriteClaim,
  },
  /// The ordinary execution is confirmed stopped without verified consumption.
  StoppedWithoutUsage {
    /// Exact stopped execution; unknown accounting must not become a measured zero.
    execution: Box<FlowBuildExecution>,
    /// Positive deadline evidence from the exact terminal Jobs, independent of accounting.
    execution_timed_out: bool,
    /// An independently confirmed cause that does not require consumption reports.
    rejection: Option<FlowResultRejection>,
  },
  /// Bounded independently verified result and measured consumption.
  Completed {
    /// Exact ordinary execution to retain with the result, when present.
    execution: Option<Box<FlowBuildExecution>>,
    /// Exact retained node result.
    record: Box<FlowNodeRecord>,
    /// Consumption of this execution; attempts are charged at creation.
    usage: BudgetUsage,
    /// Deferred effects accepted atomically with this exact retained result.
    outbox: Vec<FactoryNodeOutboxEffect>,
  },
  /// Execution failure stays distinct from a semantic configured outcome.
  ExecutionStopped {
    /// Positive terminal evidence that execution exceeded its deadline.
    execution_timed_out: bool,
    /// Positive Agent evidence that the environment failed before task startup.
    execution_not_started: bool,
    /// Safe, positive credential-access refusal before task startup.
    credential_check_failed: bool,
    /// Closed credential check diagnosis, without native output.
    credential_check_failure: Option<octacity_server_factory::CredentialCheckFailure>,
    /// Safe environment preparation cause, without backend prose.
    environment_failure: Option<octacity_server_factory::EnvironmentPreparationFailure>,
    /// Exact stopped ordinary execution, when present.
    execution: Option<Box<FlowBuildExecution>>,
    /// Measured resources across the failed operation; unavailable usage cannot become zero.
    usage: BudgetUsage,
    /// Safe validation metadata, without the rejected answer.
    rejection: Option<FlowResultRejection>,
  },
}
/// Technical observation from an exact adapter, with no semantic outcome.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FactoryNodeCancellationStep {
  /// An accepted cancellation is still awaiting authoritative terminal facts.
  Waiting {
    /// Ordinary execution identities, when dispatched.
    execution: Option<Box<FlowBuildExecution>>,
  },
  /// Every owned Job stopped, but aggregate terminal accounting is unavailable.
  /// This confirms cessation of effects without claiming zero consumption.
  StoppedWithoutUsage {
    /// Exact stopped operation whose reservation remains in the journal.
    execution: Box<FlowBuildExecution>,
  },
  /// The operation is absent or all its owned effects have stopped.
  Stopped {
    /// Actual ordinary execution, when dispatched.
    execution: Option<Box<FlowBuildExecution>>,
    /// Measured consumption across the operation's retries.
    usage: BudgetUsage,
  },
}
/// Internal operation on the runner bound to the current caller's Flow.
pub enum FactoryScopedValidationCall {
  /// Accept a Build using the current caller lease as additional dispatch authority.
  Start(octacity_server_store::FactoryScopedBuildCaller),
  /// Read the existing verified verdict without dispatching work.
  Status,
}

/// Installed execution capabilities for closed primitive kinds, independent of phase names.
#[async_trait]
pub trait FactoryNodeExecutor: Send + Sync {
  /// Validates required dependencies before advertising this executor.
  fn validate_installation(&self) -> Result<(), ApplicationError> {
    Ok(())
  }

  /// Starts or reads a runner that the admitted Flow binds to a current Tester lease.
  async fn scoped_validation(
    &self,
    _action: FactoryScopedValidationCall,
    _request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryScopedValidationVerdict, ApplicationError> {
    Err(ApplicationError::invalid())
  }

  /// Stops or observes the existing operation without creating or replaying effects.
  /// The original accepted cancellation time is retained across owner replacement.
  async fn cancel(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
    requested_at: Timestamp,
  ) -> Result<FactoryNodeCancellationStep, ApplicationError>;

  /// Stops the existing operation using the Run snapshot that selected it.
  async fn cancel_in_snapshot(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
    requested_at: Timestamp,
    _snapshot: FactoryActionSnapshot<'_>,
  ) -> Result<FactoryNodeCancellationStep, ApplicationError> {
    self.cancel(request, requested_at).await
  }
  /// Observes the exact persisted operation; adapters must use stable identities before side effects.
  async fn observe(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<FactoryNodeExecutionStep, ApplicationError>;

  /// Continues the original action under its retained recovery state.
  async fn observe_recovery(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
    _recovery: &FactoryActionRecovery,
  ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
    self.observe(request).await
  }

  /// Observes against the same authoritative Run snapshot that selected the attempt.
  async fn observe_in_snapshot(
    &self,
    request: FactoryNodeExecutionRequest<'_>,
    recovery: Option<&FactoryActionRecovery>,
    _snapshot: FactoryActionSnapshot<'_>,
  ) -> Result<FactoryNodeExecutionStep, ApplicationError> {
    match recovery {
      Some(recovery) => self.observe_recovery(request, recovery).await,
      None => self.observe(request).await,
    }
  }
}
/// One bounded owner reconciliation result.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FactoryNodeStep {
  /// Frozen input and execution intent were committed; dispatch occurs on a later pass.
  Advanced,
  /// External execution is still pending.
  Waiting,
  /// Trusted execution failed, without selecting any business outcome.
  ExecutionStopped,
  /// Exact accepted result; configured transitions can now consume it.
  Completed(Box<FlowNodeRecord>),
}

pub(super) enum NodeReconciliation {
  Step(FactoryNodeStep),
  Confirm(Box<PublicationConfirmation>),
}

impl From<FactoryNodeStep> for NodeReconciliation {
  fn from(step: FactoryNodeStep) -> Self {
    Self::Step(step)
  }
}

impl NodeReconciliation {
  pub(super) fn into_step(self) -> FactoryNodeStep {
    match self {
      Self::Step(step) => step,
      Self::Confirm(_) => FactoryNodeStep::Waiting,
    }
  }
}

pub(super) struct PublicationConfirmation {
  pub(super) claim: ClaimFactoryRun,
  pub(super) target: FactoryNodeTarget,
  pub(super) attempt: NodeAttemptId,
}
/// Prepares input only from immutable incoming data, Work or retained predecessor results.
pub fn prepare_factory_flow_input(
  snapshot: &FactoryRunSnapshot,
  target: &FactoryNodeTarget,
) -> Result<FlowNodeInput, ApplicationError> {
  let flow = snapshot
    .flow
    .runs
    .iter()
    .find(|row| row.id() == target.flow_run_id)
    .ok_or_else(ApplicationError::invalid)?;
  let cycle = snapshot
    .flow
    .cycles
    .iter()
    .find(|row| row.id() == target.cycle_id)
    .ok_or_else(ApplicationError::invalid)?;
  if !runtime(snapshot).is_current_cycle(cycle.id()) {
    return Err(ApplicationError::invalid());
  }
  let node = snapshot
    .admitted_flow
    .closure()
    .definition(flow.definition())
    .and_then(|definition| definition.node(&target.node))
    .ok_or_else(ApplicationError::invalid)?;
  let schema = node
    .input_schema()
    .and_then(|schema| snapshot.admitted_flow.data_schema(schema))
    .ok_or_else(ApplicationError::invalid)?;
  FlowNodeInput::prepare(FlowInputPreparation {
    work: &snapshot.work,
    admitted: &snapshot.admitted_flow,
    flow,
    cycle,
    node: target.node.clone(),
    schema,
    history: runtime(snapshot),
    records: &snapshot.flow.data.records,
    inputs: &snapshot.flow.data.inputs,
    incoming: snapshot.flow.data.incoming.first(),
  })
  .map_err(|_| crate::FactoryValidationDiagnostics::invalid_binding(flow.definition(), &target.node, "/input_binding"))
}

/// Common owner for any configured node. Ordinary execution appends one fenced step;
/// pre-dispatch Signal reservations and receipts are separately fenced around provider I/O.
pub struct FactoryNodeRunner<S, E> {
  store: Arc<S>,
  executor: Arc<E>,
  clock: Arc<dyn FactoryExecutionClock>,
  profile_catalog: Option<Arc<dyn FactoryConfigurationStore>>,
  profile_selectors: Option<Arc<dyn crate::FactoryProfileSelectionDriver>>,
}
impl<S: FactoryRunStore, E: FactoryNodeExecutor> FactoryNodeRunner<S, E> {
  /// Connects persistence and installed execution adapters.
  pub fn new(store: Arc<S>, executor: Arc<E>, clock: Arc<dyn FactoryExecutionClock>) -> Self {
    Self {
      store,
      executor,
      clock,
      profile_catalog: None,
      profile_selectors: None,
    }
  }
  /// Qualifies reserve choices and revalidates retained profiles before execution.
  /// Static execution and unselected manual waits need no catalog; selected profiles fail closed without one.
  pub fn with_profile_catalog(mut self, catalog: Arc<dyn FactoryConfigurationStore>) -> Self {
    self.profile_catalog = Some(catalog);
    self
  }
  /// Installs the separate pre-dispatch consumer; static/manual/rules execution bypasses it.
  pub fn with_profile_selectors(mut self, selectors: Arc<dyn crate::FactoryProfileSelectionDriver>) -> Self {
    self.profile_selectors = Some(selectors);
    self
  }
  pub(super) fn current_time(&self, at: Timestamp) -> Result<Timestamp, ApplicationError> {
    Ok(at.max(self.clock.now()?))
  }
  pub(super) async fn scoped_validation(
    &self,
    action: FactoryScopedValidationCall,
    request: FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryScopedValidationVerdict, ApplicationError> {
    self.executor.scoped_validation(action, request).await
  }
  /// Prepares input only from immutable incoming data, Work or retained predecessor results.
  pub fn prepare_input(
    snapshot: &FactoryRunSnapshot,
    target: &FactoryNodeTarget,
  ) -> Result<FlowNodeInput, ApplicationError> {
    prepare_factory_flow_input(snapshot, target)
  }
  /// Starts or observes one ready node under the exact current Run claim.
  ///
  /// Initial context is supplied by the trusted context owner and freezes once.
  /// Restart reads the original intent instead of consulting current profiles.
  pub async fn run_once(
    &self,
    run: FactoryRunId,
    claim_id: FactoryDigest,
    target: FactoryNodeTarget,
    input: Option<FlowNodeInput>,
    at: Timestamp,
  ) -> Result<FactoryNodeStep, ApplicationError> {
    Ok(self.run_step(run, claim_id, target, input, at).await?.into_step())
  }

  pub(super) async fn run_step(
    &self,
    run: FactoryRunId,
    claim_id: FactoryDigest,
    target: FactoryNodeTarget,
    input: Option<FlowNodeInput>,
    at: Timestamp,
  ) -> Result<NodeReconciliation, ApplicationError> {
    let snapshot = self.store.factory_run_snapshot(run).await?;
    self.run_loaded(&snapshot, claim_id, target, input, at, None).await
  }

  pub(super) async fn run_loaded(
    &self,
    snapshot: &FactoryRunSnapshot,
    claim_id: FactoryDigest,
    target: FactoryNodeTarget,
    input: Option<FlowNodeInput>,
    at: Timestamp,
    confirm_attempt: Option<NodeAttemptId>,
  ) -> Result<NodeReconciliation, ApplicationError> {
    let mut at = self.current_time(at)?;
    let claim = snapshot
      .current_claim
      .as_ref()
      .filter(|row| row.id == claim_id)
      .ok_or_else(ApplicationError::invalid)?;
    claim.claim.verify_fence(claim.claim.fence(), at).map_err(invalid)?;
    let checkpoint = snapshot
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)
      .ok_or_else(ApplicationError::invalid)?;
    if checkpoint.cancellation_requested || snapshot.run.state().is_terminal() {
      return Err(ApplicationError::invalid());
    }
    let flow = snapshot
      .flow
      .runs
      .iter()
      .find(|row| row.id() == target.flow_run_id)
      .ok_or_else(ApplicationError::invalid)?;
    let cycle = snapshot
      .flow
      .cycles
      .iter()
      .find(|row| row.id() == target.cycle_id && row.flow_run_id() == flow.id())
      .ok_or_else(ApplicationError::invalid)?;
    if !runtime(snapshot).is_current_cycle(cycle.id()) {
      return Err(ApplicationError::invalid());
    }
    let definition = snapshot
      .admitted_flow
      .closure()
      .definition(flow.definition())
      .ok_or_else(ApplicationError::invalid)?;
    let node = definition.node(&target.node).ok_or_else(ApplicationError::invalid)?;
    let ownership = FactoryClaimOwnership::new(claim.owner.clone(), claim.claim);
    let attempt = snapshot
      .flow
      .attempts
      .iter()
      .filter(|row| {
        row.flow_run_id() == flow.id() && row.workflow_cycle_id() == cycle.id() && row.node_key() == &target.node
      })
      .max_by_key(|row| row.number());
    let retry_input = pending_node_retry(snapshot, &target)?;
    let retry = retry_input.as_ref().map(|(attempt, _)| *attempt);
    let attempt = match attempt {
      Some(_) if retry.is_some() => None,
      Some(attempt) if ready_again(snapshot, &target, attempt)? => None,
      other => other,
    };
    if let Some(expected) = confirm_attempt
      && attempt.is_none_or(|attempt| attempt.id() != expected || at >= attempt.deadline())
    {
      return Err(ApplicationError::PreconditionFailed);
    }
    let mut input = input;
    let retry_build = retry.and_then(|previous| {
      snapshot
        .flow
        .data
        .build_intents
        .iter()
        .find(|intent| intent.node().id() == previous.id())
    });
    if let Some(profile) = retry_build.and_then(|intent| intent.selected_profile()) {
      let candidate = node
        .profile_selection()
        .and_then(|binding| {
          binding
            .candidates
            .values()
            .find(|candidate| candidate.profile.reference() == profile)
        })
        .ok_or_else(ApplicationError::invalid)?;
      crate::factory::profiles::factory_profile_selection::validate_candidate(
        snapshot,
        self.profile_catalog.as_deref(),
        candidate,
      )
      .await?;
      at = self.current_time(at)?;
    }
    let selection = if attempt.is_none() && retry.is_none() && node.profile_selection().is_some() {
      if let Some(append) = crate::factory::profiles::factory_profile_selection::prepare(
        snapshot,
        &target,
        input.clone(),
        at,
        self.profile_catalog.as_deref(),
      )
      .await?
      {
        self.commit(snapshot, append, at).await?;
        return Ok(FactoryNodeStep::Advanced.into());
      }
      let frozen = crate::factory::profiles::factory_profile_selection::frozen_input(snapshot, &target)?
        .ok_or_else(ApplicationError::invalid)?;
      let selection = snapshot
        .flow
        .data
        .current_profile_selection(frozen.digest().map_err(invalid)?)
        .ok_or_else(ApplicationError::invalid)?;
      if selection.candidate().is_none() {
        if matches!(
          &node.profile_selection().ok_or_else(ApplicationError::invalid)?.policy,
          FlowProfileSelectionPolicy::DecisionApi { .. }
        ) && selection.manual_control().is_none()
          && selection.recovery().is_none()
        {
          if let Some(selectors) = &self.profile_selectors {
            selectors.advance(snapshot, frozen, selection, at).await?;
          } else {
            let next = selection
              .unavailable_selector(frozen, &snapshot.admitted_flow, at)
              .map_err(invalid)?;
            let mut append = FactoryRunHistoryAppend::default();
            append.flow.data.profile_selections.push(next);
            self.commit(snapshot, append, at).await?;
          }
          return Ok(FactoryNodeStep::Advanced.into());
        }
        return Ok(FactoryNodeStep::Waiting.into());
      }
      input = Some(frozen.clone());
      Some(selection)
    } else {
      None
    };
    if let Some(attempt) = attempt {
      let frozen = snapshot
        .flow
        .data
        .inputs
        .iter()
        .find(|row| row.digest().ok() == Some(attempt.input_digest()))
        .ok_or_else(ApplicationError::invalid)?;
      if input.as_ref().is_some_and(|input| input != frozen) {
        return Err(ApplicationError::invalid());
      }
      if let Some(record) = snapshot
        .flow
        .data
        .records
        .iter()
        .find(|record| record.node_attempt_id() == attempt.id())
      {
        return Ok(FactoryNodeStep::Completed(Box::new(record.clone())).into());
      }
      if let Some(receipt) = snapshot
        .flow
        .data
        .stops
        .iter()
        .find(|row| row.node_attempt_id() == attempt.id())
      {
        return match receipt.reason() {
          FlowNodeStopReason::ExecutionFailed => Ok(FactoryNodeStep::ExecutionStopped.into()),
          FlowNodeStopReason::Cancelled { .. } => Err(ApplicationError::invalid()),
        };
      }
      attempt
        .verify_reconciliation_observer(&ownership, at, snapshot.recovering_action(attempt.id()).is_some())
        .map_err(invalid)?;
      let mut append = FactoryRunHistoryAppend::default();
      let mut effects = vec![];
      let mut release_publication_write = None;
      let (record, usage) = if node.kind() == FlowNodeKind::DeterministicGate {
        if attempt.result_deadline_passed(at) {
          return Err(ApplicationError::FactoryNodeExecutionTimedOut {
            limit_millis: attempt.budget().max_elapsed_millis(),
            observed_at: at,
          });
        }
        let program = FlowGateProgram::from_node(node).map_err(invalid)?;
        let outcome = program.select_at(frozen.payload(), at).map_err(invalid)?;
        let schema = node
          .outcome(&outcome)
          .and_then(|outcome| snapshot.admitted_flow.data_schema(outcome.schema()))
          .ok_or_else(ApplicationError::invalid)?;
        (
          Box::new(
            program
              .record(frozen, attempt, definition, schema, at)
              .map_err(invalid)?,
          ),
          BudgetUsage::default(),
        )
      } else if node.kind() == FlowNodeKind::FanOut {
        // A fork routes its already frozen payload; it has no external executor.
        let [outcome] = node.outcomes() else {
          return Err(ApplicationError::invalid());
        };
        (
          Box::new(
            FlowNodeRecord::new(
              frozen,
              attempt,
              definition,
              FlowRecordObservation {
                outcome: outcome.key().clone(),
                payload: frozen.payload().clone(),
                producer: attempt.execution().clone(),
                observed_at: at,
              },
            )
            .map_err(invalid)?,
          ),
          BudgetUsage::default(),
        )
      } else if node.kind() == FlowNodeKind::HumanGate {
        let Some((response, outcome, payload)) = snapshot.controls.iter().find_map(|row| match &row.intent {
          FactoryRunControlIntent::ResolveNode {
            node_attempt_id,
            outcome,
            payload,
          } if *node_attempt_id == attempt.id() => Some((row, outcome, payload)),
          _ => None,
        }) else {
          if snapshot.run.state() != FactoryRunState::Waiting {
            self
              .commit_progress(snapshot, append, at, GraphDisposition::Waiting, vec![])
              .await?;
          }
          return Ok(FactoryNodeStep::Waiting.into());
        };
        (
          Box::new(
            FlowNodeRecord::new(
              frozen,
              attempt,
              definition,
              FlowRecordObservation {
                outcome: outcome.clone(),
                payload: payload.clone(),
                producer: attempt.execution().clone(),
                observed_at: response.recorded_at,
              },
            )
            .map_err(invalid)?,
          ),
          BudgetUsage::default(),
        )
      } else if node.kind() == FlowNodeKind::SubflowCall {
        (
          Box::new(
            snapshot
              .flow
              .data
              .subflow_result(&snapshot.admitted_flow, runtime(snapshot), attempt)
              .map_err(invalid)?
              .ok_or_else(ApplicationError::invalid)?,
          ),
          BudgetUsage::default(),
        )
      } else {
        // Old admissions could retain an empty intersection for a required plugin.
        // Reject that unchanged intent before invoking an executor; accepted Build
        // observations remain owned by their existing execution receipt.
        if !snapshot
          .flow
          .data
          .build_executions
          .iter()
          .any(|row| row.node_attempt_id() == attempt.id())
          && let Some(intent) = snapshot
            .flow
            .data
            .build_intents
            .iter()
            .find(|row| row.node().id() == attempt.id())
          && let Some(conflict) = crate::factory::validation::factory_access_profile_compatibility::for_intent(
            &snapshot.admitted_flow,
            intent,
          )
        {
          append.flow.data.stops.push(
            FlowNodeStop::new(
              attempt,
              ownership.clone(),
              FlowNodeStopReason::ExecutionFailed,
              at,
              BudgetUsage::default(),
              None,
            )
            .map_err(invalid)?
            .with_access_conflict(Some(conflict))
            .map_err(invalid)?,
          );
          self
            .commit_progress(snapshot, append, at, GraphDisposition::Waiting, vec![])
            .await?;
          return Ok(FactoryNodeStep::ExecutionStopped.into());
        }
        let before_deadline = at < attempt.deadline();
        let prior_recovery = snapshot.action_recovery(attempt.id());
        let execution_request = FactoryNodeExecutionRequest {
          run_id: snapshot.run.id(),
          admitted: &snapshot.admitted_flow,
          work: &snapshot.work,
          input: frozen,
          attempt,
          build: snapshot
            .flow
            .data
            .build_intents
            .iter()
            .find(|intent| intent.node().id() == attempt.id()),
          ownership: ownership.clone(),
          observed_at: at,
        };
        let step = self
          .executor
          .observe_in_snapshot(execution_request, prior_recovery, FactoryActionSnapshot(snapshot))
          .await;
        at = self.current_time(at)?;
        attempt.verify_observer(&ownership, at).map_err(invalid)?;
        let preparation = match &step {
          Err(ApplicationError::FactoryPreparationRejected(failure)) => Some((*failure, None)),
          Err(ApplicationError::FactoryBuildLimitConflict(conflict)) => Some((
            FlowPreparationFailure::BuildConfigurationInvalid,
            Some(conflict.as_ref().clone()),
          )),
          _ => None,
        };
        if let Some((failure, conflict)) = preparation {
          // This typed refusal is emitted only before ordinary Build acceptance.
          // Never attach it to an execution already retained by this attempt.
          if snapshot
            .flow
            .data
            .build_executions
            .iter()
            .any(|row| row.node_attempt_id() == attempt.id())
          {
            return Err(ApplicationError::invalid());
          }
          append.flow.data.stops.push(
            FlowNodeStop::new(
              attempt,
              ownership,
              FlowNodeStopReason::ExecutionFailed,
              at,
              BudgetUsage::default(),
              None,
            )
            .map_err(invalid)?
            .with_preparation_failure(Some(failure))
            .map_err(invalid)?
            .with_build_limit_conflict(conflict)
            .map_err(invalid)?,
          );
          self
            .commit_progress(snapshot, append, at, GraphDisposition::Waiting, vec![])
            .await?;
          return Ok(FactoryNodeStep::ExecutionStopped.into());
        }
        let step = match step {
          Err(ApplicationError::RetainedExecutionUnavailable) => {
            self.retain_execution_wait(snapshot, append, attempt.id(), at).await?;
            return Ok(FactoryNodeStep::Waiting.into());
          }
          Err(error @ ApplicationError::Store(StoreError::Unavailable)) if before_deadline => {
            let Some(recovery) = prior_recovery else {
              return Err(error);
            };
            FactoryNodeExecutionStep::RecoveringAction {
              recovery: recovery.clone(),
              release: None,
            }
          }
          other => other?,
        };
        match step {
          FactoryNodeExecutionStep::StoppedWithoutUsage {
            execution,
            execution_timed_out,
            rejection,
          } => {
            append.flow.data.stops.push(
              FlowNodeStop::new(
                attempt,
                ownership,
                FlowNodeStopReason::ExecutionFailed,
                at,
                BudgetUsage {
                  cost_micro_units: BudgetCost::unknown(),
                  ..Default::default()
                },
                Some(&execution),
              )
              .map_err(invalid)?
              .with_incomplete_usage(true)
              .map_err(invalid)?
              .with_rejection(rejection)
              .map_err(invalid)?
              .with_execution_timed_out(execution_timed_out)
              .map_err(invalid)?,
            );
            retain_execution(snapshot, &mut append, Some(execution));
            self
              .commit_progress(snapshot, append, at, GraphDisposition::Waiting, vec![])
              .await?;
            return Ok(FactoryNodeStep::ExecutionStopped.into());
          }
          FactoryNodeExecutionStep::RecoveringAction { mut recovery, release } => {
            if let Some(previous) = prior_recovery {
              recovery = recovery.after(previous);
            }
            let newly_acknowledged = recovery.accepted_write.is_some()
              && prior_recovery.is_none_or(|previous| previous.accepted_write.is_none())
              && recovery.retry_at.is_none_or(|retry_at| retry_at <= at);
            if release.is_none() && prior_recovery == Some(&recovery) && append.record_count() == 0 {
              // The provider read has ended. Yield only this fence, leaving the original reason
              // and operator version intact while another worker can retry the same attempt.
              match self
                .store
                .yield_factory_run_claim(snapshot.run.id(), snapshot.run.version(), claim_id, at)
                .await
              {
                Ok(()) | Err(StoreError::Conflict { .. } | StoreError::Unavailable) => {}
                Err(error) => return Err(error.into()),
              }
            } else {
              let version = self
                .commit_progress(
                  snapshot,
                  append,
                  at,
                  GraphDisposition::ActionRecovery(attempt.id(), recovery, release),
                  vec![],
                )
                .await?;
              let expires_at = claim.claim.expires_at().min(attempt.deadline());
              if newly_acknowledged && at < expires_at {
                // Reconciliation can preempt this read-only claim if the successor's reply is lost.
                let claim = ClaimFactoryRun::for_publication_confirmation(
                  snapshot.run.id(),
                  version,
                  &claim.owner,
                  at,
                  expires_at,
                )?;
                return Ok(NodeReconciliation::Confirm(Box::new(PublicationConfirmation {
                  claim,
                  target,
                  attempt: attempt.id(),
                })));
              }
            }
            return Ok(FactoryNodeStep::Waiting.into());
          }
          FactoryNodeExecutionStep::Waiting { execution } => {
            retain_execution(snapshot, &mut append, execution);
            if snapshot.execution_unavailable(attempt.id()) {
              self
                .commit_progress(
                  snapshot,
                  append,
                  at,
                  GraphDisposition::ExecutionAvailable(attempt.id()),
                  vec![],
                )
                .await?;
            } else if append.record_count() != 0 {
              self.commit(snapshot, append, at).await?;
            }
            return Ok(FactoryNodeStep::Waiting.into());
          }
          FactoryNodeExecutionStep::ExecutionStopped {
            execution_timed_out,
            execution_not_started,
            credential_check_failed,
            credential_check_failure,
            environment_failure,
            execution,
            usage,
            rejection,
          } => {
            let rejection = rejection.or_else(|| snapshot.recovering_action(attempt.id()).cloned());
            append.flow.data.stops.push(
              FlowNodeStop::new(
                attempt,
                ownership,
                FlowNodeStopReason::ExecutionFailed,
                at,
                usage,
                execution.as_deref(),
              )
              .map_err(invalid)?
              .with_rejection(rejection)
              .map_err(invalid)?
              .with_execution_timed_out(execution_timed_out)
              .map_err(invalid)?
              .with_execution_not_started(execution_not_started)
              .map_err(invalid)?
              .with_credential_check_failed(credential_check_failed)
              .map_err(invalid)?
              .with_credential_check_failure(credential_check_failure)
              .map_err(invalid)?
              .with_environment_failure(environment_failure)
              .map_err(invalid)?,
            );
            retain_execution(snapshot, &mut append, execution);
            self
              .commit_progress(snapshot, append, at, GraphDisposition::Waiting, vec![])
              .await?;
            return Ok(FactoryNodeStep::ExecutionStopped.into());
          }
          FactoryNodeExecutionStep::Completed {
            record,
            usage,
            execution,
            outbox,
          } => {
            retain_execution(snapshot, &mut append, execution);
            effects = outbox;
            (record, usage)
          }
          FactoryNodeExecutionStep::PublicationRejectedBeforeWrite { record, release } => {
            release_publication_write = Some(release);
            (record, BudgetUsage::default())
          }
        }
      };
      let completion = record
        .completion(attempt, definition, ownership, BudgetUsage { attempts: 0, ..usage }, at)
        .map_err(invalid)?;
      append.flow.completions.push(completion);
      append.flow.data.records.push(*record.clone());
      if !effects.is_empty() && node.kind() != FlowNodeKind::TrustedAction || effects.len() > 16 {
        return Err(ApplicationError::invalid());
      }
      let mut unique = std::collections::BTreeSet::new();
      let input_digest = record.digest().map_err(invalid)?;
      let mut outbox = vec![];
      for effect in effects {
        if !unique.insert(effect.operation_id) {
          return Err(ApplicationError::invalid());
        }
        outbox.push(FactoryOutboxRecord::pending(
          effect.operation_id,
          snapshot.run.id(),
          effect.kind,
          input_digest,
          at,
          at,
        ));
      }
      if let Some(write) = node
        .outcome(record.outcome())
        .and_then(FlowOutcomeDefinition::issue_fields)
      {
        if node.kind() != FlowNodeKind::Reasoning
          || node
            .outcome(record.outcome())
            .is_none_or(|outcome| outcome.kind() != FlowOutcomeKind::Success)
          || frozen.issue_field_baseline().is_none()
          || !snapshot
            .admitted_flow
            .execution_permissions(node.permissions())
            .plugins()
            .any(|allowed| allowed == &write.writer)
        {
          return Err(ApplicationError::invalid());
        }
        let effect =
          crate::factory::reporting::factory_issue_classification_action::automatic::accepted_effect(&record, write)?;
        outbox.push(FactoryOutboxRecord::pending(
          effect.operation_id,
          snapshot.run.id(),
          effect.kind,
          input_digest,
          at,
          at,
        ));
      }
      self
        .commit_progress(
          snapshot,
          append,
          at,
          GraphDisposition::Running(release_publication_write),
          outbox,
        )
        .await?;
      return Ok(FactoryNodeStep::Completed(record).into());
    }
    let input = if let Some((_, expected)) = retry_input {
      if input.as_ref().is_some_and(|row| row != &expected) {
        return Err(ApplicationError::invalid());
      }
      expected
    } else {
      input
        .map(Ok)
        .unwrap_or_else(|| Self::prepare_input(snapshot, &target))?
    };
    if input.flow_run_id() != flow.id() || input.cycle_id() != cycle.id() || input.node() != &target.node {
      return Err(ApplicationError::invalid());
    }
    if node.outcomes().iter().any(|outcome| outcome.issue_fields().is_some()) && input.issue_field_baseline().is_none()
    {
      return Err(ApplicationError::invalid());
    }
    let number = snapshot
      .flow
      .attempts
      .iter()
      .filter(|row| row.flow_run_id() == flow.id())
      .map(|row| row.number().get())
      .max()
      .unwrap_or(0)
      .checked_add(1)
      .ok_or_else(ApplicationError::invalid)?;
    let deadline = if let Some(selection) = selection {
      selection.deadline()
    } else {
      Timestamp::from_unix_millis(
        at.unix_millis()
          .checked_add(i64::try_from(node.budget().max_elapsed_millis()).map_err(|_| ApplicationError::invalid())?)
          .ok_or_else(ApplicationError::invalid)?,
      )
      .map_err(|_| ApplicationError::invalid())?
    };
    let build = if let Some(previous) = retry_build {
      Some(previous.admitted_binding(&snapshot.admitted_flow).map_err(invalid)?)
    } else {
      selection
        .and_then(|selection| node.profile_selection()?.candidates.get(selection.candidate()?))
        .map(|candidate| {
          snapshot.admitted_flow.execution_binding(
            definition.reference(),
            node.key(),
            Some(candidate.profile.reference()),
          )
        })
        .or_else(|| {
          node.build().map(|_| {
            snapshot
              .admitted_flow
              .execution_binding(definition.reference(), node.key(), None)
          })
        })
        .transpose()
        .map_err(invalid)?
    };
    let execution = if let Some(build) = build {
      NodeExecutionIdentity::External(build.tool.clone())
    } else if let Some(action) = node.action() {
      NodeExecutionIdentity::External(action.plugin().clone())
    } else {
      NodeExecutionIdentity::BuiltIn
    };
    let mut attempt = NodeAttempt::new(
      flow,
      cycle,
      definition,
      NodeAttemptInput {
        id: NodeAttemptId::generate(),
        node_key: target.node,
        node_kind: node.kind(),
        number: NodeAttemptNumber::new(number).map_err(invalid)?,
        input_digest: input.digest().map_err(invalid)?,
        budget: node.budget(),
        started_at: at,
        deadline,
        execution,
        ownership,
      },
    )
    .map_err(invalid)?;
    if let Some(previous) = retry {
      attempt = attempt.with_retry_of(previous).map_err(invalid)?;
    }
    let mut append = FactoryRunHistoryAppend::default();
    if let Some(child_definition) = node.subflow_definition() {
      let child = FlowRun::nested(
        FlowRunId::from_uuid(attempt.id().as_uuid()).map_err(invalid)?,
        snapshot.run.id(),
        child_definition,
        FlowRunParent::new(flow.id(), attempt.id()),
      );
      append
        .flow
        .cycles
        .push(WorkflowCycle::initial(&child).map_err(invalid)?);
      append.flow.runs.push(child);
    }
    if build.is_some() {
      let intent = if let Some(previous) = retry_build {
        previous.retry(
          input.clone(),
          &snapshot.admitted_flow,
          attempt.clone(),
          current_usage(snapshot)?,
          i64::from(snapshot.work.priority().get()),
        )
      } else if let Some(selection) = selection {
        FlowBuildIntent::selected(
          input.clone(),
          &snapshot.admitted_flow,
          attempt.clone(),
          current_usage(snapshot)?,
          i64::from(snapshot.work.priority().get()),
          selection,
        )
      } else {
        FlowBuildIntent::new(
          input.clone(),
          &snapshot.admitted_flow,
          attempt.clone(),
          current_usage(snapshot)?,
          i64::from(snapshot.work.priority().get()),
        )
      }
      .map_err(invalid)?;
      intent
        .verify_reservation(&snapshot.admitted_flow, runtime(snapshot), &snapshot.flow.data)
        .map_err(invalid)?;
      append.flow.data.build_intents.push(intent);
    }
    if !snapshot.flow.data.inputs.contains(&input) {
      append.flow.data.inputs.push(input);
    }
    append.flow.attempts.push(attempt);
    self.commit(snapshot, append, at).await?;
    Ok(FactoryNodeStep::Advanced.into())
  }
  pub(crate) async fn commit(
    &self,
    snapshot: &FactoryRunSnapshot,
    append: FactoryRunHistoryAppend,
    at: Timestamp,
  ) -> Result<(), ApplicationError> {
    self
      .commit_progress(snapshot, append, at, GraphDisposition::Running(None), vec![])
      .await
      .map(|_| ())
  }
  /// Stops before dispatch when immutable selected data fails the frozen input contract.
  pub(crate) async fn reject_input(
    &self,
    snapshot: &FactoryRunSnapshot,
    rejection: FactoryFlowInputRejection,
    at: Timestamp,
  ) -> Result<(), ApplicationError> {
    self
      .commit_progress(
        snapshot,
        FactoryRunHistoryAppend::default(),
        at,
        GraphDisposition::InputRejected(rejection),
        vec![],
      )
      .await
      .map(|_| ())
  }
  /// Retains a permanent, payload-free Flow failure under the current claim.
  pub(crate) async fn fail_flow(
    &self,
    snapshot: &FactoryRunSnapshot,
    failure: FactoryFlowFailure,
    at: Timestamp,
  ) -> Result<(), ApplicationError> {
    self
      .commit_progress(
        snapshot,
        FactoryRunHistoryAppend::default(),
        at,
        GraphDisposition::FlowFailed(failure),
        vec![],
      )
      .await
      .map(|_| ())
  }

  /// Completes only the root Flow; the store independently verifies its terminal proof.
  pub(crate) async fn resolve(
    &self,
    snapshot: &FactoryRunSnapshot,
    terminal: FactoryKey,
    at: Timestamp,
  ) -> Result<(), ApplicationError> {
    self
      .commit_progress(
        snapshot,
        FactoryRunHistoryAppend::default(),
        at,
        GraphDisposition::Resolved(terminal),
        vec![],
      )
      .await
      .map(|_| ())
  }
  /// Reconciles at most one effectful stop receipt before finalizing the root.
  /// Returns true only after every pending operation is independently stopped.
  pub(crate) async fn cancel(&self, snapshot: &FactoryRunSnapshot, at: Timestamp) -> Result<bool, ApplicationError> {
    let mut at = self.current_time(at)?;
    let claim = snapshot.current_claim.as_ref().ok_or_else(ApplicationError::invalid)?;
    claim.claim.verify_fence(claim.claim.fence(), at).map_err(invalid)?;
    let requested_at = snapshot
      .controls
      .iter()
      .filter(|row| row.intent == FactoryRunControlIntent::Cancel)
      .map(|row| row.recorded_at)
      .min()
      .ok_or_else(ApplicationError::invalid)?;
    let pending = snapshot.flow.attempts.iter().find(|attempt| {
      !matches!(
        attempt.node_kind(),
        FlowNodeKind::HumanGate | FlowNodeKind::SubflowCall | FlowNodeKind::DeterministicGate | FlowNodeKind::FanOut
      ) && !snapshot
        .flow
        .completions
        .iter()
        .any(|row| row.node_attempt_id() == attempt.id())
        && !snapshot
          .flow
          .data
          .stops
          .iter()
          .any(|row| row.node_attempt_id() == attempt.id())
    });
    if let Some(attempt) = pending {
      let input = snapshot
        .flow
        .data
        .inputs
        .iter()
        .find(|row| row.digest().ok() == Some(attempt.input_digest()))
        .ok_or_else(ApplicationError::invalid)?;
      let ownership = FactoryClaimOwnership::new(claim.owner.clone(), claim.claim);
      attempt
        .verify_reconciliation_observer(&ownership, at, snapshot.recovering_action(attempt.id()).is_some())
        .map_err(invalid)?;
      let step = self
        .executor
        .cancel_in_snapshot(
          FactoryNodeExecutionRequest {
            run_id: snapshot.run.id(),
            admitted: &snapshot.admitted_flow,
            work: &snapshot.work,
            input,
            attempt,
            build: snapshot
              .flow
              .data
              .build_intents
              .iter()
              .find(|row| row.node().id() == attempt.id()),
            ownership: ownership.clone(),
            observed_at: at,
          },
          requested_at,
          FactoryActionSnapshot(snapshot),
        )
        .await;
      at = self.current_time(at)?;
      attempt.verify_observer(&ownership, at).map_err(invalid)?;
      let step = match step {
        Err(ApplicationError::RetainedExecutionUnavailable) => {
          self
            .retain_execution_wait(snapshot, FactoryRunHistoryAppend::default(), attempt.id(), at)
            .await?;
          return Ok(false);
        }
        other => other?,
      };
      let mut append = FactoryRunHistoryAppend::default();
      let stopped = match step {
        FactoryNodeCancellationStep::Waiting { execution } => {
          retain_execution(snapshot, &mut append, execution);
          None
        }
        FactoryNodeCancellationStep::Stopped { execution, usage } => Some((execution, usage, false)),
        FactoryNodeCancellationStep::StoppedWithoutUsage { execution } => Some((
          Some(execution),
          BudgetUsage {
            cost_micro_units: BudgetCost::unknown(),
            ..Default::default()
          },
          true,
        )),
      };
      if let Some((execution, usage, incomplete)) = stopped {
        append.flow.data.stops.push(
          FlowNodeStop::new(
            attempt,
            ownership,
            FlowNodeStopReason::Cancelled { requested_at },
            at,
            usage,
            execution.as_deref(),
          )
          .map_err(invalid)?
          .with_incomplete_usage(incomplete)
          .map_err(invalid)?,
        );
        retain_execution(snapshot, &mut append, execution);
      }
      if snapshot.execution_unavailable(attempt.id()) {
        self
          .commit_progress(
            snapshot,
            append,
            at,
            GraphDisposition::ExecutionAvailable(attempt.id()),
            vec![],
          )
          .await?;
      } else if append.record_count() != 0 {
        self.commit(snapshot, append, at).await?;
      }
      return Ok(false);
    }
    self
      .commit_progress(
        snapshot,
        FactoryRunHistoryAppend::default(),
        at,
        GraphDisposition::Cancelled,
        vec![],
      )
      .await?;
    Ok(true)
  }
  /// Both observation and cancellation retain the same bounded, fenced current wait.
  async fn retain_execution_wait(
    &self,
    snapshot: &FactoryRunSnapshot,
    append: FactoryRunHistoryAppend,
    attempt: octacity_server_factory::NodeAttemptId,
    at: Timestamp,
  ) -> Result<(), ApplicationError> {
    if !snapshot.execution_unavailable(attempt) {
      self
        .commit_progress(
          snapshot,
          append,
          at,
          GraphDisposition::ExecutionUnavailable(attempt),
          vec![],
        )
        .await?;
    }
    Ok(())
  }
  async fn commit_progress(
    &self,
    snapshot: &FactoryRunSnapshot,
    append: FactoryRunHistoryAppend,
    at: Timestamp,
    disposition: GraphDisposition,
    outbox: Vec<FactoryOutboxRecord>,
  ) -> Result<FactoryRunVersion, ApplicationError> {
    let failed = runtime(snapshot).failed_node_attempts().any(|attempt| {
      !append
        .flow
        .attempts
        .iter()
        .any(|next| next.retry_of() == Some(attempt.id()))
    }) || append
      .flow
      .data
      .stops
      .iter()
      .any(|stop| stop.reason() == FlowNodeStopReason::ExecutionFailed);
    let claim = snapshot.current_claim.as_ref().ok_or_else(ApplicationError::invalid)?;
    let publication_time = self.current_time(at)?;
    claim
      .claim
      .verify_fence(claim.claim.fence(), publication_time)
      .map_err(invalid)?;
    // Catalog reads may outlive the selection window while the worker lease remains valid.
    if append
      .flow
      .data
      .profile_selections
      .iter()
      .any(|selection| publication_time >= selection.deadline())
      || append
        .flow
        .data
        .build_intents
        .iter()
        .any(|intent| intent.selected_profile().is_some() && publication_time >= intent.node().deadline())
    {
      return Err(ApplicationError::FactoryProfileSelectionTimedOut);
    }
    let version = FactoryRunVersion::new(
      snapshot
        .run
        .version()
        .get()
        .checked_add(1)
        .ok_or_else(ApplicationError::invalid)?,
    )
    .map_err(invalid)?;
    let mut usage = current_usage(snapshot)?;
    usage.attempts = usage
      .attempts
      .checked_add(u32::try_from(append.flow.attempts.len()).map_err(|_| ApplicationError::invalid())?)
      .ok_or_else(ApplicationError::invalid)?;
    for completion in &append.flow.completions {
      usage = usage
        .checked_add(completion.usage())
        .ok_or_else(ApplicationError::invalid)?;
    }
    for selection in &append.flow.data.profile_selections {
      usage = usage
        .checked_add(
          selection
            .additional_signal_usage(snapshot.flow.data.current_profile_selection(selection.input_digest()))
            .map_err(invalid)?,
        )
        .ok_or_else(ApplicationError::invalid)?;
    }
    for receipt in &append.flow.data.stops {
      usage = usage
        .checked_add(receipt.usage())
        .ok_or_else(ApplicationError::invalid)?;
    }
    let budget = FactoryBudgetRecord::new(snapshot.run.id(), version, usage, at);
    let previous = snapshot
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)
      .ok_or_else(ApplicationError::invalid)?;
    let mut checkpoint = previous.advance(version, at);
    checkpoint.progress = match &disposition {
      GraphDisposition::Running(_)
      | GraphDisposition::InputRejected(_)
      | GraphDisposition::FlowFailed(_)
      | GraphDisposition::Waiting
      | GraphDisposition::ActionRecovery(..)
      | GraphDisposition::ExecutionUnavailable(_)
      | GraphDisposition::ExecutionAvailable(_) => FactoryLifecycleProgress::FlowRunning {
        root: snapshot.admitted_flow.root_run().id(),
      },
      GraphDisposition::Resolved(terminal) => FactoryLifecycleProgress::FlowResolved {
        root: snapshot.admitted_flow.root_run().id(),
        terminal: terminal.clone(),
      },
      GraphDisposition::Cancelled => FactoryLifecycleProgress::FlowCancelled {
        root: snapshot.admitted_flow.root_run().id(),
      },
    };
    match &disposition {
      GraphDisposition::InputRejected(reason) => checkpoint.input_rejection = Some(reason.clone()),
      GraphDisposition::FlowFailed(failure) => checkpoint.flow_failure = Some(failure.clone()),
      GraphDisposition::Cancelled => {
        checkpoint.input_rejection = None;
        checkpoint.flow_failure = None;
      }
      _ => {}
    }
    checkpoint.awaiting_terminal_usage = None;
    let remains_active = |id: &octacity_server_factory::NodeAttemptId| {
      !matches!(disposition, GraphDisposition::Cancelled)
        && !append.flow.completions.iter().any(|row| row.node_attempt_id() == *id)
        && !append.flow.data.stops.iter().any(|row| row.node_attempt_id() == *id)
    };
    checkpoint.unavailable_executions.retain(remains_active);
    checkpoint.recovering_actions.retain(|id, _| remains_active(id));
    match &disposition {
      GraphDisposition::ActionRecovery(attempt, recovery, _) => {
        checkpoint.recovering_actions.insert(*attempt, recovery.clone());
      }
      GraphDisposition::ExecutionUnavailable(attempt) => {
        if !checkpoint.unavailable_executions.contains(attempt) {
          checkpoint.unavailable_executions.push(*attempt);
          checkpoint.unavailable_executions.sort();
        }
      }
      GraphDisposition::ExecutionAvailable(attempt) => {
        checkpoint.unavailable_executions.retain(|id| id != attempt);
      }
      _ => {}
    }
    let mut current = snapshot.current.clone();
    current.budget_id = budget.id;
    current.lifecycle_checkpoint_id = checkpoint.id;
    // Bind the audit to the complete accepted journal, including protected
    // context and execution provenance. Only its digest enters diagnostics.
    let flow = &append.flow;
    let transition_bytes = serde_json::to_vec(&(
      snapshot.run.id(),
      snapshot.run.version(),
      claim.id,
      (&flow.runs, &flow.cycles, &flow.attempts, &flow.completions),
      (
        &flow.data.stops,
        &flow.data.incoming,
        &flow.data.inputs,
        &flow.data.records,
        &flow.data.build_intents,
        &flow.data.build_executions,
      ),
      budget.usage,
      checkpoint.id,
      outbox.iter().map(|row| row.id).collect::<Vec<_>>(),
    ))
    .map_err(|_| ApplicationError::invalid())?;
    let audit = FactoryAuditFact::new(
      snapshot.run.id(),
      AuditActorKind::Worker,
      None,
      FactoryKey::new("factory.node.advance").map_err(invalid)?,
      FactoryDigest::sha256("octacity.factory.node-transition.v2", &[&transition_bytes]),
      FactoryKey::new("accepted").map_err(invalid)?,
      at,
    );
    let transition = CommitFactoryRunTransition {
      run_id: snapshot.run.id(),
      expected_version: snapshot.run.version(),
      claim_id: claim.id,
      owner: claim.owner.clone(),
      fence: claim.claim.fence(),
      release_publication_write: match disposition {
        GraphDisposition::Running(release) | GraphDisposition::ActionRecovery(_, _, release) => release,
        _ => None,
      },
      committed_at: at,
      next_run: FactoryRun::restore(
        snapshot.run.id(),
        snapshot.run.configuration().clone(),
        &snapshot.work,
        snapshot.run.subject().clone(),
        match disposition {
          GraphDisposition::Resolved(_) => FactoryRunState::Completed,
          GraphDisposition::InputRejected(_) => FactoryRunState::Stopped,
          GraphDisposition::FlowFailed(_) => FactoryRunState::Stopped,
          GraphDisposition::Running(_)
          | GraphDisposition::Waiting
          | GraphDisposition::ActionRecovery(..)
          | GraphDisposition::ExecutionUnavailable(_)
          | GraphDisposition::ExecutionAvailable(_)
            if failed || checkpoint.input_rejection.is_some() || checkpoint.flow_failure.is_some() =>
          {
            FactoryRunState::Stopped
          }
          GraphDisposition::Running(_) => FactoryRunState::Running,
          GraphDisposition::Waiting
          | GraphDisposition::ActionRecovery(..)
          | GraphDisposition::ExecutionUnavailable(_)
          | GraphDisposition::ExecutionAvailable(_) => FactoryRunState::Waiting,
          GraphDisposition::Cancelled => FactoryRunState::Cancelled,
        },
        version,
      )
      .map_err(invalid)?,
      budget,
      lifecycle_checkpoint: checkpoint,
      append,
      current,
      audit,
      outbox,
    };
    let observation =
      crate::factory::execution::factory_observability::FactoryTransitionObservation::new(snapshot, &transition);
    let committed = self.store.commit_factory_run_transition(transition).await?;
    observation.emit();
    Ok(committed.version)
  }
}
fn current_usage(snapshot: &FactoryRunSnapshot) -> Result<BudgetUsage, ApplicationError> {
  snapshot
    .budgets
    .iter()
    .find(|row| row.id == snapshot.current.budget_id)
    .map(|row| row.usage)
    .ok_or_else(ApplicationError::invalid)
}
fn runtime(snapshot: &FactoryRunSnapshot) -> FlowRuntimeHistory<'_> {
  FlowRuntimeHistory {
    stops: &snapshot.flow.data.stops,
    flow_runs: &snapshot.flow.runs,
    cycles: &snapshot.flow.cycles,
    attempts: &snapshot.flow.attempts,
    completions: &snapshot.flow.completions,
  }
}
fn invalid(_: FactoryError) -> ApplicationError {
  ApplicationError::invalid()
}

enum GraphDisposition {
  FlowFailed(FactoryFlowFailure),
  Running(Option<octacity_server_store::FactoryPublicationWriteClaim>),
  InputRejected(FactoryFlowInputRejection),
  Waiting,
  ActionRecovery(
    octacity_server_factory::NodeAttemptId,
    FactoryActionRecovery,
    Option<octacity_server_store::FactoryPublicationWriteClaim>,
  ),
  ExecutionUnavailable(octacity_server_factory::NodeAttemptId),
  ExecutionAvailable(octacity_server_factory::NodeAttemptId),
  Resolved(FactoryKey),
  Cancelled,
}

fn retain_execution(
  snapshot: &FactoryRunSnapshot,
  append: &mut FactoryRunHistoryAppend,
  execution: Option<Box<FlowBuildExecution>>,
) {
  if let Some(execution) = execution
    && !snapshot.flow.data.build_executions.contains(&execution)
  {
    append.flow.data.build_executions.push(*execution);
  }
}

/// One bounded observation of a configured graph by its owning application.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum FactoryFlowStep {
  /// A fenced node or graph fact was appended.
  Advanced,
  /// External work or configured readiness is pending.
  Waiting,
  /// A configured node is waiting for durable queue selection.
  Ready(Box<PhasePoolEntry>),
  /// A finite configured terminal was reached.
  Resolved(FactoryKey),
  /// Technical execution was cancelled without selecting a logical terminal.
  Cancelled,
}

/// Composition boundary for configured graph execution, independent of business phases.
#[async_trait]
pub trait FactoryFlowCoordinator: Send + Sync {
  /// Reconciles one node under the stored claim. A newly acknowledged publication
  /// can follow with one read-only confirmation under a successor claim.
  async fn reconcile_flow(
    &self,
    run: FactoryRunId,
    claim: FactoryDigest,
    at: Timestamp,
  ) -> Result<FactoryFlowStep, ApplicationError>;

  /// Validates and reconciles a batch claim under its exact Run version and lease.
  async fn reconcile_claimed_flow(
    &self,
    store: &dyn FactoryRunStore,
    claimed: &ClaimedFactoryRun,
    clock: &dyn FactoryExecutionClock,
  ) -> Result<FactoryFlowStep, FactoryReconciliationError> {
    let snapshot = store.factory_run_snapshot(claimed.run_id).await?;
    super::factory_reconciliation::validate_claimed_snapshot(&snapshot, claimed)?;
    self
      .reconcile_flow(claimed.run_id, claimed.record.id, clock.now()?)
      .await
      .map_err(Into::into)
  }
}

// A completed attempt is replayed until a later accepted control edge (or an
// unexhausted self-repeat) makes another attempt ready. Its new input is frozen
// independently, including its generation even when the selected payload repeats.
fn ready_again(
  snapshot: &FactoryRunSnapshot,
  target: &FactoryNodeTarget,
  previous: &NodeAttempt,
) -> Result<bool, ApplicationError> {
  if !snapshot
    .flow
    .completions
    .iter()
    .any(|row| row.node_attempt_id() == previous.id())
  {
    return Ok(false);
  }
  let flow = snapshot
    .flow
    .runs
    .iter()
    .find(|flow| flow.id() == target.flow_run_id)
    .ok_or_else(ApplicationError::invalid)?;
  let cycle = snapshot
    .flow
    .cycles
    .iter()
    .find(|cycle| cycle.id() == target.cycle_id)
    .ok_or_else(ApplicationError::invalid)?;
  let validated = snapshot.admitted_flow.validated().map_err(invalid)?;
  let interpreter = FlowInterpreter::new(&validated);
  for predecessor in snapshot.flow.attempts.iter().filter(|attempt| {
    attempt.flow_run_id() == flow.id()
      && attempt.workflow_cycle_id() == cycle.id()
      && attempt.number() >= previous.number()
  }) {
    if let Some(completion)=snapshot.flow.completions.iter().find(|row|row.node_attempt_id()==predecessor.id())
      && interpreter.advance(flow,cycle,predecessor,completion,snapshot.flow.runtime()).map_err(invalid)?.iter().any(|directive|matches!(directive,FlowDirective::ExecuteNode { node,.. }|FlowDirective::EnterSubflow { node,.. } if node==&target.node)) { return Ok(true); }
  }
  Ok(false)
}

fn retry_requested(snapshot: &FactoryRunSnapshot, attempt: &NodeAttempt) -> bool {
  snapshot.flow.data.stops.iter().any(|row| row.node_attempt_id() == attempt.id() && row.reason() == FlowNodeStopReason::ExecutionFailed)
    && snapshot.controls.iter().any(|row| matches!(row.intent, FactoryRunControlIntent::RetryNode { node_attempt_id } if node_attempt_id == attempt.id()))
}

/// Returns the exact next execution input only for the latest accepted technical retry.
pub(crate) fn pending_node_retry<'a>(
  snapshot: &'a FactoryRunSnapshot,
  target: &FactoryNodeTarget,
) -> Result<Option<(&'a NodeAttempt, FlowNodeInput)>, ApplicationError> {
  let previous = snapshot
    .flow
    .attempts
    .iter()
    .filter(|row| {
      row.flow_run_id() == target.flow_run_id
        && row.workflow_cycle_id() == target.cycle_id
        && row.node_key() == &target.node
    })
    .max_by_key(|row| row.number())
    .filter(|row| retry_requested(snapshot, row));
  previous
    .map(|attempt| {
      let input = snapshot
        .flow
        .data
        .inputs
        .iter()
        .find(|row| row.digest().ok() == Some(attempt.input_digest()))
        .ok_or_else(ApplicationError::invalid)?
        .retry()
        .map_err(invalid)?;
      Ok((attempt, input))
    })
    .transpose()
}
