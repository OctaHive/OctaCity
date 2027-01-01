//! Bounded configuration-driven graph ownership over the common node executor.
use super::factory_node::{NodeReconciliation, PublicationConfirmation};
use crate::*;
use async_trait::async_trait;
use futures_util::future::{Either, select};
use octacity_protocol::ScopedValidationAction;
use octacity_server_domain::Timestamp;
use octacity_server_factory::*;
use octacity_server_store::MutationDisposition;
use octacity_server_store::*;
use std::{future::Future, pin::Pin, sync::Arc, time::Duration};

type ConfirmationTimer = dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync;

/// Trusted input owner for explicitly selected Context and immutable incoming data.
/// It may resolve protected bytes, but cannot change the admitted schema or graph.
#[async_trait]
pub trait FactoryFlowInputPreparer: Send + Sync {
  /// Prepares the configured node projection and its explicitly selected Context.
  async fn prepare(
    &self,
    snapshot: &FactoryRunSnapshot,
    target: &FactoryNodeTarget,
  ) -> Result<FlowNodeInput, ApplicationError>;
}
/// One graph reconciler shared by supplied templates and operator-authored Flows.
/// Each pass starts, observes or publishes readiness for at most one node.
pub struct FactoryFlowRunner<S, E, I: ?Sized> {
  store: Arc<S>,
  nodes: FactoryNodeRunner<S, E>,
  inputs: Arc<I>,
  confirmation_timer: Option<Arc<ConfirmationTimer>>,
}

/// Resolves the Tester Job to its exact admitted Flow and invokes its bound runner.
pub struct FactoryScopedValidationService<S, E, I: ?Sized> {
  flow: Arc<FactoryFlowRunner<S, E, I>>,
  builds: Arc<dyn BuildQueryStore>,
  leases: Arc<dyn JobExecutionStore>,
}

impl<S, E, I: ?Sized> FactoryScopedValidationService<S, E, I> {
  /// Connects ordinary Build queries to the existing Flow owner.
  pub fn new(
    flow: Arc<FactoryFlowRunner<S, E, I>>,
    builds: Arc<dyn BuildQueryStore>,
    leases: Arc<dyn JobExecutionStore>,
  ) -> Self {
    Self { flow, builds, leases }
  }
}

#[async_trait]
impl<S, E, I> LeaseBoundScopedValidation for FactoryScopedValidationService<S, E, I>
where
  S: FactoryRunStore + FactoryPhasePoolStore,
  E: FactoryNodeExecutor,
  I: FactoryFlowInputPreparer + ?Sized,
{
  async fn run(
    &self,
    input: LeaseBoundScopedValidationInput,
  ) -> Result<FactoryScopedValidationVerdict, AgentToolActionError> {
    let job = self.builds.job(input.job_id).await?;
    let attempt = self.builds.attempt(job.attempt_id).await?;
    let build = self.builds.build(attempt.build_id).await?;
    let BuildOrigin::Factory(origin) = build.origin else {
      return Err(AgentToolActionError::InvalidRequest);
    };
    if attempt.number != input.attempt
      || job.terminal.is_some()
      || job
        .assignment
        .is_none_or(|assignment| assignment.agent_id != input.lease.agent_id)
      || self.builds.latest_attempt(attempt.build_id).await?.id != attempt.id
    {
      return Err(AgentToolActionError::Fenced);
    }
    self
      .flow
      .invoke_scoped_validation(&origin, &input, self.leases.as_ref())
      .await
  }
}

impl<S: FactoryRunStore + FactoryPhasePoolStore, E: FactoryNodeExecutor, I: FactoryFlowInputPreparer + ?Sized>
  FactoryFlowRunner<S, E, I>
{
  /// Connects graph persistence, trusted execution capabilities and input preparation.
  pub fn new(store: Arc<S>, executor: Arc<E>, inputs: Arc<I>, clock: Arc<dyn FactoryExecutionClock>) -> Self {
    Self {
      nodes: FactoryNodeRunner::new(store.clone(), executor, clock),
      store,
      inputs,
      confirmation_timer: None,
    }
  }
  /// Bounds immediate and resumed PR confirmation using the runtime's monotonic timer.
  /// Without a timer the durable reconciliation pass confirms acknowledgments.
  #[must_use]
  pub fn with_publication_confirmation_timer(
    mut self,
    timer: impl Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync + 'static,
  ) -> Self {
    self.confirmation_timer = Some(Arc::new(timer));
    self
  }
  /// Supplies the existing Project catalog without adding dependencies to static stages.
  pub fn with_profile_catalog(mut self, catalog: Arc<dyn FactoryConfigurationStore>) -> Self {
    self.nodes = self.nodes.with_profile_catalog(catalog);
    self
  }
  /// Supplies the optional separate provider consumer; manual and static stages remain independent.
  pub fn with_profile_selectors(mut self, selectors: Arc<dyn FactoryProfileSelectionDriver>) -> Self {
    self.nodes = self.nodes.with_profile_selectors(selectors);
    self
  }

  async fn invoke_scoped_validation(
    &self,
    origin: &FactoryBuildOrigin,
    caller: &LeaseBoundScopedValidationInput,
    leases: &dyn JobExecutionStore,
  ) -> Result<FactoryScopedValidationVerdict, AgentToolActionError> {
    use AgentToolActionError::{Expired, InvalidRequest, Unavailable};
    let at = self.nodes.current_time(caller.observed_at).map_err(|_| Unavailable)?;
    let mut snapshot = self.store.factory_run_snapshot(origin.run_id).await?;
    let target = scoped_validation_target(&snapshot, origin, at)?;
    let find_runner = |snapshot: &FactoryRunSnapshot| {
      snapshot
        .flow
        .attempts
        .iter()
        .filter(|node| {
          node.flow_run_id() == target.flow_run_id
            && node.workflow_cycle_id() == target.cycle_id
            && node.node_key() == &target.node
        })
        .max_by_key(|node| node.number())
        .map(NodeAttempt::id)
    };
    if find_runner(&snapshot).is_none() {
      if caller.action == ScopedValidationAction::Status {
        return Ok(FactoryScopedValidationVerdict::Waiting);
      }
      let claim = snapshot.current_claim.as_ref().ok_or(Unavailable)?.id;
      let selected = self.inputs.prepare(&snapshot, &target).await.map_err(|_| Unavailable)?;
      let at = self.nodes.current_time(at).map_err(|_| Unavailable)?;
      leases
        .authorize_tool_action_lease(caller.lease, caller.job_id, caller.attempt, at)
        .await?;
      self
        .nodes
        .run_once(origin.run_id, claim, target.clone(), Some(selected), at)
        .await
        .map_err(|_| Unavailable)?;
      snapshot = self.store.factory_run_snapshot(origin.run_id).await?;
    }
    let at = self.nodes.current_time(at).map_err(|_| Unavailable)?;
    if scoped_validation_target(&snapshot, origin, at)? != target {
      return Err(InvalidRequest);
    }
    let id = find_runner(&snapshot).ok_or(Unavailable)?;
    if snapshot.flow.data.stops.iter().any(|row| row.node_attempt_id() == id) {
      return Ok(FactoryScopedValidationVerdict::Stopped);
    }
    let intent = snapshot
      .flow
      .data
      .build_intents
      .iter()
      .find(|row| row.node().id() == id)
      .ok_or(Unavailable)?;
    let claim = snapshot.current_claim.as_ref().ok_or(Unavailable)?;
    claim.claim.verify_fence(claim.claim.fence(), at).map_err(|_| Expired)?;
    leases
      .authorize_tool_action_lease(caller.lease, caller.job_id, caller.attempt, at)
      .await?;
    self
      .nodes
      .scoped_validation(
        match caller.action {
          ScopedValidationAction::Start => FactoryScopedValidationCall::Start(FactoryScopedBuildCaller {
            lease: caller.lease,
            job_id: caller.job_id,
            attempt: caller.attempt,
          }),
          ScopedValidationAction::Status => FactoryScopedValidationCall::Status,
        },
        FactoryNodeExecutionRequest {
          run_id: origin.run_id,
          admitted: &snapshot.admitted_flow,
          work: &snapshot.work,
          input: intent.input(),
          attempt: intent.node(),
          build: Some(intent),
          ownership: FactoryClaimOwnership::new(claim.owner.clone(), claim.claim),
          observed_at: at,
        },
      )
      .await
      .map_err(|_| Unavailable)
  }
}

fn scoped_validation_target(
  snapshot: &FactoryRunSnapshot,
  origin: &FactoryBuildOrigin,
  at: Timestamp,
) -> Result<FactoryNodeTarget, AgentToolActionError> {
  use AgentToolActionError::{Expired, InvalidRequest};
  let checkpoint = snapshot
    .lifecycle_checkpoints
    .iter()
    .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)
    .ok_or(InvalidRequest)?;
  let caller = snapshot
    .flow
    .data
    .build_intents
    .iter()
    .find(|intent| intent.node().id() == origin.node_attempt_id)
    .filter(|intent| FactoryBuildOrigin::from_intent(intent).ok().as_ref() == Some(origin))
    .ok_or(InvalidRequest)?;
  let attempt = caller.node();
  if checkpoint.cancellation_requested
    || snapshot.run.state().is_terminal()
    || !snapshot
      .flow
      .runtime()
      .active_nodes()
      .any(|row| row.id() == attempt.id())
  {
    return Err(InvalidRequest);
  }
  if at >= attempt.deadline() {
    return Err(Expired);
  }
  let definition = snapshot
    .admitted_flow
    .closure()
    .definition(caller.input().definition())
    .ok_or(InvalidRequest)?;
  let node = definition
    .node(caller.input().node())
    .and_then(FlowNodeDefinition::scoped_validation_runner)
    .filter(|node| {
      definition
        .node(node)
        .is_some_and(|runner| runner.phase_pool().is_none())
    })
    .ok_or(InvalidRequest)?;
  let flow = snapshot
    .flow
    .runs
    .iter()
    .find(|row| row.id() == attempt.flow_run_id())
    .ok_or(InvalidRequest)?;
  let cycle = snapshot
    .flow
    .cycles
    .iter()
    .find(|row| row.id() == attempt.workflow_cycle_id() && row.flow_run_id() == flow.id())
    .ok_or(InvalidRequest)?;
  let history = snapshot.flow.runtime();
  if !history.is_current_cycle(cycle.id()) {
    return Err(InvalidRequest);
  }
  let validated = snapshot.admitted_flow.validated().map_err(|_| InvalidRequest)?;
  let ready = FlowInterpreter::new(&validated)
    .ready_nodes(flow, cycle, history)
    .map_err(|_| InvalidRequest)?;
  if !ready.contains(node)
    && !snapshot
      .flow
      .attempts
      .iter()
      .any(|row| row.flow_run_id() == flow.id() && row.workflow_cycle_id() == cycle.id() && row.node_key() == node)
  {
    return Err(InvalidRequest);
  }
  Ok(FactoryNodeTarget {
    flow_run_id: flow.id(),
    cycle_id: cycle.id(),
    node: node.clone(),
  })
}
#[async_trait]
impl<S: FactoryRunStore + FactoryPhasePoolStore, E: FactoryNodeExecutor, I: FactoryFlowInputPreparer + ?Sized>
  FactoryFlowCoordinator for FactoryFlowRunner<S, E, I>
{
  async fn reconcile_flow(
    &self,
    run: FactoryRunId,
    claim: FactoryDigest,
    at: Timestamp,
  ) -> Result<FactoryFlowStep, ApplicationError> {
    let snapshot = self.store.factory_run_snapshot(run).await?;
    self.reconcile_snapshot(&snapshot, claim, at, None).await
  }

  async fn reconcile_claimed_flow(
    &self,
    store: &dyn FactoryRunStore,
    claimed: &ClaimedFactoryRun,
    clock: &dyn FactoryExecutionClock,
  ) -> Result<FactoryFlowStep, FactoryReconciliationError> {
    let reconcile = |confirmation_bound| async move {
      let snapshot = store.factory_run_snapshot(claimed.run_id).await?;
      super::factory_reconciliation::validate_claimed_snapshot(&snapshot, claimed)?;
      self
        .reconcile_snapshot(&snapshot, claimed.record.id, clock.now()?, confirmation_bound)
        .await
        .map_err(Into::into)
    };
    if let Some(deadline) = claimed.publication_confirmation_deadline
      && self.confirmation_timer.is_some()
    {
      let at = clock.now()?;
      let lease_end = claimed.record.claim.expires_at();
      // An already expired attempt can still record its stop under a live lease.
      let expires_at = if at < deadline {
        lease_end.min(deadline)
      } else {
        lease_end
      };
      if let Some(result) = self
        .within_confirmation_window(at, expires_at, |_| reconcile(Some(expires_at)))
        .await
      {
        return result;
      }
      self
        .yield_confirmation_claim(claimed.run_id, claimed.expected_version, &claimed.record, at)
        .await?;
      return Ok(FactoryFlowStep::Waiting);
    }
    reconcile(None).await
  }
}

enum FlowReconciliation {
  Step(FactoryFlowStep),
  Confirm(Box<PublicationConfirmation>),
}

impl From<FactoryFlowStep> for FlowReconciliation {
  fn from(step: FactoryFlowStep) -> Self {
    Self::Step(step)
  }
}

impl From<NodeReconciliation> for FlowReconciliation {
  fn from(result: NodeReconciliation) -> Self {
    match result {
      NodeReconciliation::Step(step) => Self::Step(flow_step(step)),
      NodeReconciliation::Confirm(confirmation) => Self::Confirm(confirmation),
    }
  }
}

fn flow_step(step: FactoryNodeStep) -> FactoryFlowStep {
  match step {
    FactoryNodeStep::Advanced | FactoryNodeStep::Completed(_) => FactoryFlowStep::Advanced,
    FactoryNodeStep::Waiting | FactoryNodeStep::ExecutionStopped => FactoryFlowStep::Waiting,
  }
}

impl<S: FactoryRunStore + FactoryPhasePoolStore, E: FactoryNodeExecutor, I: FactoryFlowInputPreparer + ?Sized>
  FactoryFlowRunner<S, E, I>
{
  async fn reconcile_snapshot(
    &self,
    snapshot: &FactoryRunSnapshot,
    claim: FactoryDigest,
    at: Timestamp,
    confirmation_bound: Option<Timestamp>,
  ) -> Result<FactoryFlowStep, ApplicationError> {
    match self.reconcile_step(snapshot, claim, at, confirmation_bound).await? {
      FlowReconciliation::Step(step) => Ok(step),
      FlowReconciliation::Confirm(confirmation) => self.confirm_publication(&confirmation, at).await,
    }
  }

  async fn confirm_publication(
    &self,
    confirmation: &PublicationConfirmation,
    at: Timestamp,
  ) -> Result<FactoryFlowStep, ApplicationError> {
    if self.confirmation_timer.is_none() {
      return Ok(FactoryFlowStep::Waiting);
    }
    let claim = &confirmation.claim;
    let at = self.nodes.current_time(at)?;
    self
      .within_confirmation_window(at, claim.record.claim.expires_at(), |timeout| async move {
        match self
          .store
          .try_claim_publication_confirmation(claim.clone(), timeout)
          .await
        {
          Ok(acquired) if acquired.disposition == MutationDisposition::Applied => {
            let snapshot = match self.store.factory_run_snapshot(claim.run_id).await {
              Ok(snapshot)
                if snapshot.run.version() == claim.expected_version
                  && snapshot
                    .action_recovery(confirmation.attempt)
                    .is_some_and(|recovery| recovery.accepted_write.is_some()) =>
              {
                snapshot
              }
              Ok(_) | Err(StoreError::Unavailable | StoreError::Conflict { .. } | StoreError::NotFound { .. }) => {
                return Ok(FactoryFlowStep::Waiting);
              }
              Err(error) => return Err(error.into()),
            };
            return self
              .observe_publication_confirmation(
                &snapshot,
                &claim.record,
                confirmation.target.clone(),
                confirmation.attempt,
                at,
              )
              .await;
          }
          Ok(_) | Err(StoreError::Unavailable | StoreError::Conflict { .. } | StoreError::NotFound { .. }) => {}
          Err(error) => return Err(error.into()),
        }
        Ok(FactoryFlowStep::Waiting)
      })
      .await
      .unwrap_or(Ok(FactoryFlowStep::Waiting))
  }

  async fn observe_publication_confirmation(
    &self,
    snapshot: &FactoryRunSnapshot,
    claim: &FactoryRunClaimRecord,
    target: FactoryNodeTarget,
    attempt: NodeAttemptId,
    at: Timestamp,
  ) -> Result<FactoryFlowStep, ApplicationError> {
    // Taking over a confirmation does not advance the Run version. Never
    // interpret loss of this exact claim as a permanent observation failure.
    if snapshot.current_claim.as_ref() != Some(claim) {
      return Ok(FactoryFlowStep::Waiting);
    }
    match self
      .nodes
      .run_loaded(snapshot, claim.id, target.clone(), None, at, Some(attempt))
      .await
    {
      Ok(step) => Ok(flow_step(step.into_step())),
      Err(
        ApplicationError::PreconditionFailed
        | ApplicationError::Store(StoreError::Unavailable | StoreError::Conflict { .. } | StoreError::NotFound { .. }),
      ) => Ok(FactoryFlowStep::Waiting),
      Err(error) => {
        self
          .record_flow_failure(snapshot, target, FactoryFlowFailurePhase::NodeExecution, at, error)
          .await
      }
    }
  }

  async fn within_confirmation_window<T, F: Future<Output = T>>(
    &self,
    at: Timestamp,
    expires_at: Timestamp,
    confirm: impl FnOnce(Duration) -> F,
  ) -> Option<T> {
    let timer = self.confirmation_timer.as_ref()?;
    if at >= expires_at {
      return None;
    }
    let timeout = Duration::from_millis((expires_at.unix_millis() - at.unix_millis()) as u64);
    // Keep the durable acknowledgment for a later pass if confirmation times out.
    match select(std::pin::pin!(confirm(timeout)), timer(timeout)).await {
      Either::Left((step, _)) => Some(step),
      Either::Right(_) => None,
    }
  }

  async fn yield_confirmation_claim(
    &self,
    run: FactoryRunId,
    version: FactoryRunVersion,
    claim: &FactoryRunClaimRecord,
    at: Timestamp,
  ) -> Result<(), ApplicationError> {
    let at = self.nodes.current_time(at)?;
    let result = self
      .within_confirmation_window(at, claim.claim.expires_at(), |_| {
        self.store.yield_factory_run_claim(run, version, claim.id, at)
      })
      .await;
    match result {
      None
      | Some(Ok(()) | Err(StoreError::Conflict { .. } | StoreError::Unavailable | StoreError::NotFound { .. })) => {
        Ok(())
      }
      Some(Err(error)) => Err(error.into()),
    }
  }

  async fn reconcile_step(
    &self,
    snapshot: &FactoryRunSnapshot,
    claim: FactoryDigest,
    at: Timestamp,
    confirmation_bound: Option<Timestamp>,
  ) -> Result<FlowReconciliation, ApplicationError> {
    let run = snapshot.run.id();
    if snapshot.run.state() == FactoryRunState::Cancelled {
      return Ok(FactoryFlowStep::Cancelled.into());
    }
    if let Some(FactoryLifecycleProgress::FlowResolved { terminal, .. }) = snapshot
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)
      .map(|row| &row.progress)
    {
      return Ok(FactoryFlowStep::Resolved(terminal.clone()).into());
    }
    let ownership = snapshot
      .current_claim
      .as_ref()
      .filter(|row| row.id == claim)
      .ok_or_else(ApplicationError::invalid)?;
    ownership
      .claim
      .verify_fence(ownership.claim.fence(), at)
      .map_err(invalid)?;
    if snapshot.run.state().is_terminal() {
      return Err(ApplicationError::invalid());
    }
    let checkpoint = snapshot
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)
      .ok_or_else(ApplicationError::invalid)?;
    if checkpoint.cancellation_requested {
      return Ok(
        if self.nodes.cancel(snapshot, at).await? {
          FactoryFlowStep::Cancelled
        } else {
          FactoryFlowStep::Waiting
        }
        .into(),
      );
    }
    if checkpoint.input_rejection.is_some() || checkpoint.flow_failure.is_some() {
      return Ok(FactoryFlowStep::Waiting.into());
    }
    // Older servers retained confirmed failures as waiting. Reconcile their
    // existing journal without re-running a Build or charging its usage again.
    if snapshot.run.state() != FactoryRunState::Stopped
      && snapshot.flow.runtime().failed_node_attempts().next().is_some()
    {
      self
        .nodes
        .commit(snapshot, FactoryRunHistoryAppend::default(), at)
        .await?;
      return Ok(FactoryFlowStep::Advanced.into());
    }
    let target = match next(snapshot)? {
      Next::Blocked(failure) => {
        self.nodes.fail_flow(snapshot, failure, at).await?;
        return Ok(FactoryFlowStep::Advanced.into());
      }
      Next::Node(target) => target,
      Next::Terminal(terminal) => {
        self.nodes.resolve(snapshot, terminal.clone(), at).await?;
        return Ok(FactoryFlowStep::Resolved(terminal).into());
      }
      Next::Waiting => return Ok(FactoryFlowStep::Waiting.into()),
      Next::Restart { cycle, source } => {
        let previous = snapshot
          .flow
          .cycles
          .iter()
          .find(|row| row.id() == cycle)
          .ok_or_else(ApplicationError::invalid)?;
        let trigger = snapshot
          .flow
          .attempts
          .iter()
          .find(|row| row.id() == source)
          .ok_or_else(ApplicationError::invalid)?;
        let mut append = FactoryRunHistoryAppend::default();
        append.flow.cycles.push(
          WorkflowCycle::restart(
            WorkflowCycleId::from_uuid(source.as_uuid()).map_err(invalid)?,
            previous,
            trigger,
          )
          .map_err(invalid)?,
        );
        self.nodes.commit(snapshot, append, at).await?;
        return Ok(FactoryFlowStep::Advanced.into());
      }
    };
    let resumed = if self.confirmation_timer.is_some() && !checkpoint.recovering_actions.is_empty() {
      snapshot
        .flow
        .runtime()
        .active_nodes()
        .find(|attempt| {
          attempt.flow_run_id() == target.flow_run_id
            && attempt.workflow_cycle_id() == target.cycle_id
            && attempt.node_key() == &target.node
            && checkpoint
              .recovering_actions
              .get(&attempt.id())
              .is_some_and(|recovery| recovery.accepted_write.is_some())
        })
        .map(|attempt| (attempt.id(), attempt.deadline()))
    } else {
      None
    };
    if let Some((attempt, deadline)) = resumed {
      let observed_at = self.nodes.current_time(at)?;
      if observed_at < deadline {
        let expires_at = deadline.min(ownership.claim.expires_at());
        let confirm = self.observe_publication_confirmation(snapshot, ownership, target, attempt, observed_at);
        if confirmation_bound.is_some_and(|bound| bound <= expires_at) {
          return confirm.await.map(Into::into);
        }
        if let Some(result) = self
          .within_confirmation_window(observed_at, expires_at, |_| confirm)
          .await
        {
          return result.map(Into::into);
        }
        self
          .yield_confirmation_claim(run, snapshot.run.version(), ownership, observed_at)
          .await?;
        return Ok(FactoryFlowStep::Waiting.into());
      }
    }
    let mut phase = FactoryFlowFailurePhase::NodeExecution;
    let result = async {
      let definition = snapshot
        .flow
        .runs
        .iter()
        .find(|flow| flow.id() == target.flow_run_id)
        .and_then(|flow| snapshot.admitted_flow.closure().definition(flow.definition()))
        .ok_or_else(ApplicationError::invalid)?;
      let node = definition.node(&target.node).ok_or_else(ApplicationError::invalid)?;
      let mut preparation_error = |error| {
        phase = if node.context_binding().is_some() {
          FactoryFlowFailurePhase::ContextPreparation
        } else {
          FactoryFlowFailurePhase::InputPreparation
        };
        error
      };
      let retry_input =
        crate::factory::execution::factory_node::pending_node_retry(snapshot, &target)?.map(|(_, input)| input);
      let pending = retry_input.is_none()
        && snapshot.flow.attempts.iter().any(|attempt| {
          attempt.flow_run_id() == target.flow_run_id
            && attempt.workflow_cycle_id() == target.cycle_id
            && attempt.node_key() == &target.node
            && !snapshot
              .flow
              .completions
              .iter()
              .any(|row| row.node_attempt_id() == attempt.id())
        });
      let mut input = None;
      if !pending {
        if retry_input.is_none() && node.profile_selection().is_some() {
          input = Some(
            match crate::factory::profiles::factory_profile_selection::frozen_input(snapshot, &target)? {
              Some(frozen) => frozen.clone(),
              None => match retry_input.clone() {
                Some(input) => input,
                None => self
                  .inputs
                  .prepare(snapshot, &target)
                  .await
                  .map_err(&mut preparation_error)?,
              },
            },
          );
        }
        if node.profile_selection().is_some()
          && let Some(input) = input.as_ref()
        {
          crate::factory::profiles::factory_profile_selection::verify_wait(snapshot, input, at)?;
        }
        let selection_pending = retry_input.is_none()
          && node.profile_selection().is_some()
          && input.as_ref().is_none_or(|input| {
            input
              .digest()
              .ok()
              .and_then(|digest| snapshot.flow.data.current_profile_selection(digest))
              .is_none_or(|selection| selection.candidate().is_none())
          });
        if !selection_pending && let Some(pool) = node.phase_pool() {
          let frozen = crate::factory::profiles::factory_profile_selection::frozen_input(snapshot, &target)?;
          let Some(frozen) = frozen else {
            let input = match retry_input {
              Some(input) => input,
              None => self
                .inputs
                .prepare(snapshot, &target)
                .await
                .map_err(&mut preparation_error)?,
            };
            let mut append = FactoryRunHistoryAppend::default();
            append.flow.data.inputs.push(input);
            self.nodes.commit(snapshot, append, at).await?;
            return Ok(FactoryFlowStep::Advanced.into());
          };
          let selected = self.store.phase_pool_selection_for_claim(run, claim).await?;
          let input_digest = frozen.digest().map_err(invalid)?;
          let generation = frozen.generation();
          if selected.as_ref().is_none_or(|selection| {
            selection.entry.input.flow_run_id != target.flow_run_id
              || selection.entry.input.cycle_id != target.cycle_id
              || selection.entry.input.node != target.node
              || selection.entry.input.phase_input_digest != input_digest
              || selection.entry.input.generation != generation
          }) {
            let settings = snapshot
              .admitted_flow
              .pool_settings()
              .get(pool)
              .ok_or_else(ApplicationError::invalid)?;
            let entry = self
              .store
              .publish_phase_ready(settings.policy.clone(), configured_phase_pool_input(snapshot, frozen)?)
              .await?;
            return Ok(FactoryFlowStep::Ready(Box::new(entry)).into());
          }
          input = Some(frozen.clone());
        } else if input.is_none() && node.kind() != FlowNodeKind::DeterministicGate {
          input = Some(match retry_input {
            Some(input) => input,
            None => self
              .inputs
              .prepare(snapshot, &target)
              .await
              .map_err(&mut preparation_error)?,
          });
        }
      }
      let step = if pending {
        self
          .nodes
          .run_loaded(snapshot, claim, target.clone(), None, at, None)
          .await?
      } else {
        // Input preparation can await other owners, so refresh before admitting it.
        self.nodes.run_step(run, claim, target.clone(), input, at).await?
      };
      Ok(step.into())
    }
    .await;
    match result {
      Err(ApplicationError::FactoryValidation(report))
        if report
          .errors
          .iter()
          .any(|issue| issue.field == "/input_binding" && issue.node.as_ref() == Some(&target.node)) =>
      {
        let schema = snapshot
          .flow
          .runs
          .iter()
          .find(|flow| flow.id() == target.flow_run_id)
          .and_then(|flow| snapshot.admitted_flow.closure().definition(flow.definition()))
          .and_then(|definition| definition.node(&target.node))
          .and_then(|node| node.input_schema())
          .cloned()
          .ok_or_else(ApplicationError::invalid)?;
        self
          .nodes
          .reject_input(
            snapshot,
            FactoryFlowInputRejection {
              flow_run_id: target.flow_run_id,
              cycle_id: target.cycle_id,
              node: target.node,
              schema,
            },
            at,
          )
          .await?;
        Ok(FactoryFlowStep::Advanced.into())
      }
      Err(error) => self
        .record_flow_failure(snapshot, target, phase, at, error)
        .await
        .map(Into::into),
      Ok(step) => Ok(step),
    }
  }

  async fn record_flow_failure(
    &self,
    snapshot: &FactoryRunSnapshot,
    target: FactoryNodeTarget,
    phase: FactoryFlowFailurePhase,
    at: Timestamp,
    error: ApplicationError,
  ) -> Result<FactoryFlowStep, ApplicationError> {
    if error.classification() != ApplicationFailure::Invalid
      && !matches!(
        error,
        ApplicationError::ContextInputUnavailable {
          failure: ApplicationFailure::NotFound,
          ..
        }
      )
    {
      return Err(error);
    }
    let (reason, recorded_at) = match error {
      ApplicationError::FactoryExecutionTraceInvalid(detail) => (
        Some(FactoryFlowFailureReason::ExecutionTraceInvalid { detail: Some(detail) }),
        at,
      ),
      ApplicationError::FactoryProfileSelectionTimedOut => {
        (Some(FactoryFlowFailureReason::ProfileSelectionTimedOut), at)
      }
      ApplicationError::FactoryNodeExecutionTimedOut {
        limit_millis,
        observed_at,
      } => (
        Some(FactoryFlowFailureReason::NodeExecutionTimedOut { limit_millis }),
        observed_at,
      ),
      ApplicationError::ContextInputUnavailable { input, .. } => {
        (Some(FactoryFlowFailureReason::ContextInputInvalid { input }), at)
      }
      _ => (None, at),
    };
    self
      .nodes
      .fail_flow(
        snapshot,
        FactoryFlowFailure {
          flow_run_id: target.flow_run_id,
          cycle_id: target.cycle_id,
          node: Some(target.node),
          phase,
          reason,
        },
        recorded_at,
      )
      .await?;
    Ok(FactoryFlowStep::Advanced)
  }
}
enum Next {
  Blocked(FactoryFlowFailure),
  Node(FactoryNodeTarget),
  Restart {
    cycle: WorkflowCycleId,
    source: NodeAttemptId,
  },
  Terminal(FactoryKey),
  Waiting,
}
fn next(snapshot: &FactoryRunSnapshot) -> Result<Next, ApplicationError> {
  next_in_flow(snapshot, snapshot.admitted_flow.root_run())
}
fn next_in_flow(snapshot: &FactoryRunSnapshot, flow: &FlowRun) -> Result<Next, ApplicationError> {
  let validated = snapshot.admitted_flow.validated().map_err(invalid)?;
  let cycle = snapshot
    .flow
    .cycles
    .iter()
    .filter(|row| row.flow_run_id() == flow.id())
    .max_by_key(|row| row.number())
    .ok_or_else(ApplicationError::invalid)?;
  let history = FlowRuntimeHistory {
    stops: &snapshot.flow.data.stops,
    flow_runs: &snapshot.flow.runs,
    cycles: &snapshot.flow.cycles,
    attempts: &snapshot.flow.attempts,
    completions: &snapshot.flow.completions,
  };
  // Bind a control failure where it occurs, before recursive callers unwind.
  // The store independently proves failure for these exact Flow/cycle coordinates.
  let progress = match FlowInterpreter::new(&validated).progress(flow, cycle, history) {
    Ok(progress) => progress,
    Err(_) => {
      return Ok(Next::Blocked(FactoryFlowFailure {
        flow_run_id: flow.id(),
        cycle_id: cycle.id(),
        node: None,
        phase: FactoryFlowFailurePhase::Control,
        reason: None,
      }));
    }
  };
  match progress {
    FlowProgress::RestartCycle { source, .. } => Ok(Next::Restart {
      cycle: cycle.id(),
      source,
    }),
    FlowProgress::Node(node) => {
      let target = FactoryNodeTarget {
        flow_run_id: flow.id(),
        cycle_id: cycle.id(),
        node: node.clone(),
      };
      let pending = snapshot.flow.attempts.iter().find(|row| {
        row.flow_run_id() == flow.id()
          && row.workflow_cycle_id() == cycle.id()
          && row.node_key() == &node
          && row.node_kind() == FlowNodeKind::SubflowCall
          && !snapshot
            .flow
            .completions
            .iter()
            .any(|done| done.node_attempt_id() == row.id())
      });
      if let Some(call) = pending {
        let child = snapshot
          .flow
          .runs
          .iter()
          .find(|row| row.parent() == Some(FlowRunParent::new(flow.id(), call.id())))
          .ok_or_else(ApplicationError::invalid)?;
        return Ok(match next_in_flow(snapshot, child)? {
          Next::Terminal(_) => Next::Node(target),
          other => other,
        });
      }
      Ok(Next::Node(target))
    }
    FlowProgress::Terminal { key, .. } => Ok(Next::Terminal(key)),
    FlowProgress::Waiting => Ok(Next::Waiting),
  }
}
fn invalid(_: FactoryError) -> ApplicationError {
  ApplicationError::invalid()
}
