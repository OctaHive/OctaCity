//! Plugin extensions of configured trusted-action nodes over the common node journal.

use crate::ApplicationError;
use async_trait::async_trait;
use octacity_server_domain::Timestamp;
use octacity_server_factory::*;
use octacity_server_store::{FactoryActionRecovery, FactoryPublicationWrite};
use std::sync::Arc;

/// Scoped plugin input with no parent transcript, credentials or routing authority.
pub struct FactoryFlowActionRequest<'a> {
  /// Stable identity; plugins must deduplicate effects across retries and restart.
  pub operation_id: FactoryDigest,
  /// Internal Work identity.
  pub work_id: WorkEnvelopeId,
  /// Exact persisted attempt accepted by the common action adapter.
  pub node_attempt_id: NodeAttemptId,
  /// Provider-neutral source identity used by the selected connector.
  pub external_identity: &'a ExternalWorkIdentity,
  /// Exact admitted source subject.
  pub subject: &'a WorkSubject,
  /// Exact action and operator-published parameters.
  pub binding: &'a FlowActionBinding,
  /// Exact explicitly projected input; plugins receive no other node data.
  pub input: &'a FlowNodeInput,
  /// Published contracts for the finite declared outputs.
  pub schemas: &'a [FlowDataSchema],
  /// Finite outcomes declared by the selected node.
  pub outcomes: &'a [FlowOutcomeDefinition],
  /// Maximum authority; the plugin must enforce it before any effect.
  pub permissions: FactoryPermissionSet,
  /// Hard resource ceiling; the plugin must enforce it during execution.
  pub budget: BudgetLimit,
  /// Authoritative stop deadline, never extended by a retry.
  pub deadline: Timestamp,
  /// Persisted attempt start; retries do not reset elapsed accounting.
  pub started_at: Timestamp,
  /// Current fenced observer window, independent of the original hard deadline.
  pub authority_expires_at: Timestamp,
  /// Exact claim fence accepted by the generic adapter.
  pub claim_fence: FactoryClaimFence,
  /// Trusted observation time used to enforce input validity before effects.
  pub observed_at: Timestamp,
  /// Retained observations for the same attempt, when recovering a publication.
  pub recovery: Option<&'a FactoryActionRecovery>,
}

/// Trusted plugin execution facts; the Flow validates the declared outcome again.
pub struct FactoryFlowActionObservation {
  /// Verified domain facts for safe discovery, retained with the fenced result.
  /// Provider observations and arbitrary JSON cannot populate this projection.
  pub discovery: Option<FlowDiscoveryFacts>,
  /// One outcome declared by the immutable node.
  pub outcome: FactoryKey,
  /// Bounded result including the plugin's idempotent receipt, under a published contract.
  pub payload: FlowPayload,
  /// Measured resources; attempt creation is charged by the Flow owner.
  pub usage: BudgetUsage,
  /// Deferred effects; accepting the result never requires source availability.
  pub outbox: Vec<crate::FactoryNodeOutboxEffect>,
}

/// Server-installed extension of `trusted_action`, never a new primitive kind.
#[async_trait]
pub trait FactoryFlowActionPlugin: Send + Sync {
  /// Returns the exact installed plugin version and content identity.
  fn identity(&self) -> ImmutableReference;
  /// Checks dependencies that must be wired before the action is installed.
  fn validate_installation(&self) -> Result<(), ApplicationError> {
    Ok(())
  }

  /// Validates action parameters and every possible result before external effects.
  fn validate(&self, binding: &FlowActionBinding, outcomes: &[FlowOutcomeDefinition]) -> Result<(), ApplicationError>;
  /// Stops or observes only the original operation; never dispatches an absent one.
  /// None means stopping is pending; Some contains the final measured consumption.
  async fn cancel(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError>;

  /// Stops or observes the action with the same frozen proofs used to execute it.
  async fn cancel_in_snapshot(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: Timestamp,
    _snapshot: crate::FactoryActionSnapshot<'_>,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    self.cancel(request, requested_at).await
  }
  /// Executes idempotently within the supplied permissions, budget and deadline.
  async fn execute(
    &self,
    request: FactoryFlowActionRequest<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError>;

  /// Executes or recovers using the owner-verified snapshot when persisted proofs are needed.
  async fn execute_in_snapshot(
    &self,
    request: FactoryFlowActionRequest<'_>,
    _snapshot: crate::FactoryActionSnapshot<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    self.execute(request).await
  }
}

/// Validates a generic attempt and invokes its exact installed action plugin.
pub struct FactoryFlowActionAdapter {
  plugin: Arc<dyn FactoryFlowActionPlugin>,
}
impl FactoryFlowActionAdapter {
  /// Selects an installed plugin; definition binding and attempt identity are checked on every call.
  #[must_use]
  pub fn new(plugin: Arc<dyn FactoryFlowActionPlugin>) -> Self {
    Self { plugin }
  }
  fn scoped_request<'a>(
    &self,
    request: &crate::FactoryNodeExecutionRequest<'a>,
    executing: bool,
  ) -> Result<FactoryFlowActionRequest<'a>, ApplicationError> {
    let definition = request
      .admitted
      .closure()
      .definition(request.input.definition())
      .ok_or_else(ApplicationError::invalid)?;
    let node = definition
      .node(request.attempt.node_key())
      .ok_or_else(ApplicationError::invalid)?;
    let binding = node.action().ok_or_else(ApplicationError::invalid)?;
    let permissions = request.admitted.execution_permissions(node.permissions());
    if request.input.factory_run_id() != request.run_id
      || request.input.node() != request.attempt.node_key()
      || request.input.digest().map_err(|_| ApplicationError::invalid())? != request.attempt.input_digest()
      || node.kind() != FlowNodeKind::TrustedAction
      || request.attempt.node_kind() != node.kind()
      || request.attempt.budget() != node.budget()
      || executing && request.observed_at >= request.attempt.deadline()
      || binding.plugin() != &self.plugin.identity()
      || !permissions.plugins().any(|allowed| allowed == binding.plugin())
      || request.attempt.execution() != &NodeExecutionIdentity::External(binding.plugin().clone())
    {
      return Err(ApplicationError::invalid());
    }
    request
      .attempt
      .verify_observer(&request.ownership, request.observed_at)
      .map_err(|_| ApplicationError::invalid())?;
    self.plugin.validate(binding, node.outcomes())?;
    let bytes = serde_json::to_vec(&(
      request.work.id(),
      request.work.external_identity(),
      request.work.subject(),
      binding,
      definition.reference(),
      request.attempt.input_digest(),
    ))
    .map_err(|_| ApplicationError::invalid())?;
    let operation_id = FactoryDigest::sha256(
      "octacity.factory.flow-action.v1",
      &[request.attempt.id().as_uuid().as_bytes(), &bytes],
    );
    Ok(FactoryFlowActionRequest {
      operation_id,
      work_id: request.work.id(),
      node_attempt_id: request.attempt.id(),
      external_identity: request.work.external_identity(),
      subject: request.work.subject(),
      binding,
      input: request.input,
      schemas: request.admitted.data_schemas(),
      outcomes: node.outcomes(),
      permissions,
      budget: node.budget(),
      deadline: request.attempt.deadline(),
      started_at: request.attempt.started_at(),
      authority_expires_at: request.ownership.claim().expires_at(),
      claim_fence: request.ownership.claim().fence(),
      observed_at: request.observed_at,
      recovery: None,
    })
  }
}

#[async_trait]
impl crate::FactoryNodeExecutor for FactoryFlowActionAdapter {
  fn validate_installation(&self) -> Result<(), ApplicationError> {
    self.plugin.validate_installation()
  }

  async fn cancel(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    requested_at: Timestamp,
  ) -> Result<crate::FactoryNodeCancellationStep, ApplicationError> {
    self.cancel_action(request, requested_at, None).await
  }

  async fn cancel_in_snapshot(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    requested_at: Timestamp,
    snapshot: crate::FactoryActionSnapshot<'_>,
  ) -> Result<crate::FactoryNodeCancellationStep, ApplicationError> {
    self.cancel_action(request, requested_at, Some(snapshot)).await
  }

  async fn observe(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, ApplicationError> {
    self.observe_action(request, None, None).await
  }

  async fn observe_recovery(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    recovery: &FactoryActionRecovery,
  ) -> Result<crate::FactoryNodeExecutionStep, ApplicationError> {
    self.observe_action(request, Some(recovery), None).await
  }

  async fn observe_in_snapshot(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    recovery: Option<&FactoryActionRecovery>,
    snapshot: crate::FactoryActionSnapshot<'_>,
  ) -> Result<crate::FactoryNodeExecutionStep, ApplicationError> {
    self.observe_action(request, recovery, Some(snapshot)).await
  }
}

impl FactoryFlowActionAdapter {
  async fn cancel_action(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    requested_at: Timestamp,
    snapshot: Option<crate::FactoryActionSnapshot<'_>>,
  ) -> Result<crate::FactoryNodeCancellationStep, ApplicationError> {
    if requested_at > request.observed_at {
      return Err(ApplicationError::invalid());
    }
    let scoped = self.scoped_request(&request, false)?;
    let usage = match snapshot {
      Some(snapshot) => self.plugin.cancel_in_snapshot(scoped, requested_at, snapshot).await?,
      None => self.plugin.cancel(scoped, requested_at).await?,
    };
    match usage {
      None => Ok(crate::FactoryNodeCancellationStep::Waiting { execution: None }),
      Some(usage) if usage.attempts == 0 => Ok(crate::FactoryNodeCancellationStep::Stopped { execution: None, usage }),
      Some(_) => Err(ApplicationError::invalid()),
    }
  }

  async fn observe_action(
    &self,
    request: crate::FactoryNodeExecutionRequest<'_>,
    recovery: Option<&FactoryActionRecovery>,
    snapshot: Option<crate::FactoryActionSnapshot<'_>>,
  ) -> Result<crate::FactoryNodeExecutionStep, ApplicationError> {
    if request.observed_at >= request.attempt.deadline() {
      // A lost response can leave an external effect outstanding. Settle only
      // that original operation and its measured usage; never dispatch it again.
      let deadline = request.attempt.deadline();
      return match self.cancel_action(request, deadline, snapshot).await? {
        crate::FactoryNodeCancellationStep::StoppedWithoutUsage { .. } => Err(ApplicationError::invalid()),
        crate::FactoryNodeCancellationStep::Waiting { execution } => {
          Ok(crate::FactoryNodeExecutionStep::Waiting { execution })
        }
        crate::FactoryNodeCancellationStep::Stopped { execution, usage } => {
          Ok(crate::FactoryNodeExecutionStep::ExecutionStopped {
            execution_timed_out: false,
            execution_not_started: false,
            credential_check_failed: false,
            credential_check_failure: None,
            environment_failure: None,
            rejection: None,
            execution,
            usage,
          })
        }
      };
    }
    let mut scoped = self.scoped_request(&request, true)?;
    scoped.recovery = recovery;
    let definition = request
      .admitted
      .closure()
      .definition(request.input.definition())
      .ok_or_else(ApplicationError::invalid)?;
    let execution = match snapshot {
      Some(snapshot) => self.plugin.execute_in_snapshot(scoped, snapshot).await,
      None => self.plugin.execute(scoped).await,
    };
    let (result, reservation) = match execution {
      Ok(result) => (result, None),
      Err(ApplicationError::PublicationDeferred(_)) => {
        return Ok(crate::FactoryNodeExecutionStep::Waiting { execution: None });
      }
      Err(ApplicationError::PublicationTimedOut(phase)) => {
        let recovery = FlowResultRejection::PublicationTimedOut { phase }.into();
        return Ok(action_recovery(request.attempt, recovery, None));
      }
      Err(ApplicationError::PublicationUnconfirmed) => {
        return Ok(action_recovery(
          request.attempt,
          FlowResultRejection::PublicationUnconfirmed.into(),
          None,
        ));
      }
      Err(ApplicationError::PublicationWriteAccepted(review_identity)) => {
        let recovery = FactoryActionRecovery {
          accepted_write: Some(FactoryPublicationWrite { review_identity }),
          ..FlowResultRejection::PublicationUnconfirmed.into()
        };
        return Ok(action_recovery(request.attempt, recovery, None));
      }
      Err(ApplicationError::PublicationRecovery(recovery)) => {
        return Ok(action_recovery(request.attempt, *recovery, None));
      }
      Err(ApplicationError::PublicationReservationRecovery(observation)) => {
        let (recovery, release) = *observation;
        return Ok(action_recovery(request.attempt, recovery, Some(release)));
      }
      Err(ApplicationError::PublicationRejectionWithReservation(rejection)) => {
        let (outcome, payload, release) = *rejection;
        (
          FactoryFlowActionObservation {
            discovery: None,
            outcome,
            payload,
            usage: BudgetUsage::default(),
            outbox: vec![],
          },
          Some(release),
        )
      }
      Err(error) => {
        if let Some(rejection) = error.rework_verification_rejection() {
          return Ok(crate::FactoryNodeExecutionStep::ExecutionStopped {
            execution_timed_out: false,
            execution_not_started: false,
            credential_check_failed: false,
            credential_check_failure: None,
            environment_failure: None,
            rejection: Some(rejection),
            execution: None,
            usage: BudgetUsage::default(),
          });
        }
        return Err(error);
      }
    };
    if result.usage.attempts != 0 {
      return Err(ApplicationError::invalid());
    }
    let schema = request
      .admitted
      .data_schema(result.payload.schema())
      .ok_or_else(ApplicationError::invalid)?;
    FlowPayload::restore(
      &serde_json::to_vec(&result.payload).map_err(|_| ApplicationError::invalid())?,
      schema,
    )
    .map_err(|_| ApplicationError::invalid())?;
    let mut record = FlowNodeRecord::new(
      request.input,
      request.attempt,
      definition,
      FlowRecordObservation {
        outcome: result.outcome,
        payload: result.payload,
        producer: request.attempt.execution().clone(),
        observed_at: request.observed_at,
      },
    )
    .map_err(|_| ApplicationError::invalid())?;
    if let Some(facts) = result.discovery {
      record = record.with_discovery(facts).map_err(|_| ApplicationError::invalid())?;
    }
    if let Some(release) = reservation {
      return Ok(crate::FactoryNodeExecutionStep::PublicationRejectedBeforeWrite {
        record: Box::new(record),
        release,
      });
    }
    Ok(crate::FactoryNodeExecutionStep::Completed {
      execution: None,
      record: Box::new(record),
      usage: result.usage,
      outbox: result.outbox,
    })
  }
}

/// Configurable, non-authoritative projection of a Work status into its source.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryWorkStatusRequest {
  /// Idempotency key for one exact Flow action.
  pub operation_id: FactoryDigest,
  /// Current independently fenced outbox dispatch authority; absent for synchronous actions.
  /// Retries retain operation identity while receiving a new claim.
  pub outbox_claim: Option<FactoryClaim>,
  /// Internal Work identity.
  pub work_id: WorkEnvelopeId,
  /// Source identity understood only by the selected connector.
  pub external_identity: ExternalWorkIdentity,
  /// Exact admitted Project, Repository and revision.
  pub subject: WorkSubject,
  /// Operator-chosen status; no research-outcome vocabulary is imposed.
  pub status: FactorySafeText,
  /// Exact frozen authority; the connector checks hosts and credential profiles before effects.
  pub permissions: FactoryPermissionSet,
  /// Hard resource ceiling inherited from the action node.
  pub budget: BudgetLimit,
  /// Authoritative execution deadline.
  pub deadline: Timestamp,
}

/// Connector boundary: GitHub projects a status to a label; Jira to a native status.
///
/// Implementations deduplicate by operation identity, retain a receipt, enforce
/// the supplied permissions and execution bounds before protected operations,
/// and return its digest plus measured resource usage. Unknown or unenforceable
/// authority fails closed; credentials come only from allowed profiles.
/// Projection failure cannot undo an accepted node result or grant authority.
#[async_trait]
pub trait FactoryWorkStatusProjector: Send + Sync {
  /// Explicit installed task delivery support; Work-only consumers leave Issue events untouched.
  fn supports_issue_delivery(&self) -> bool {
    false
  }

  /// Reads exact installed Issue delivery policy; absence grants no Issue projection.
  fn issue_delivery_policy(
    &self,
    _: &octacity_server_store::IssuePushIntent,
  ) -> Result<crate::IssueReporterDeliveryPolicy, ApplicationError> {
    Err(ApplicationError::capability_unavailable())
  }
  /// Delivers one accepted task metadata effect under the same Reporter fence.
  async fn set_issue_status(
    &self,
    _: crate::IssueStatusProjectionRequest,
  ) -> Result<(FactoryDigest, BudgetUsage), ApplicationError> {
    Err(ApplicationError::capability_unavailable())
  }

  /// Observes/stops the existing projection without replaying writes or creating it.
  /// A terminal observation returns measured usage; None requires another observation.
  async fn cancel_status(
    &self,
    request: FactoryWorkStatusRequest,
    requested_at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError>;
  /// Projects the arbitrary configured value using trusted connector credentials.
  async fn set_status(
    &self,
    request: FactoryWorkStatusRequest,
  ) -> Result<(FactoryDigest, BudgetUsage), ApplicationError>;
}

/// One reusable action plugin; additional actions implement the same generic port.
pub struct FactoryWorkStatusAction<P> {
  identity: ImmutableReference,
  projector: Arc<P>,
  outcome: FlowOutcomeDefinition,
  managed_source: bool,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StatusParameters {
  pub(crate) status: FactorySafeText,
  #[serde(default)]
  pub(crate) source_update: Option<crate::FactoryStageSourceUpdate>,
  #[serde(default)]
  pub(crate) outbox: Option<FactoryReporterRetryPolicy>,
}
impl StatusParameters {
  pub(crate) fn from_binding(binding: &FlowActionBinding) -> Result<Self, ApplicationError> {
    let parameters: Self = serde_json::from_value(binding.parameters().clone())
      .map_err(|_| crate::FactoryValidationDiagnostics::invalid("/action/parameters"))?;
    parameters.validate(binding)?;
    Ok(parameters)
  }
  pub(crate) fn validate(&self, binding: &FlowActionBinding) -> Result<(), ApplicationError> {
    if let Some(policy) = self.outbox {
      policy.validate()?;
    }
    if let Some(update) = &self.source_update {
      update.validate()?;
      if self.outbox.is_none()
        || update.effects.status != self.status.as_str()
        || &update.reporter.capability != binding.plugin()
      {
        return Err(ApplicationError::invalid());
      }
    }
    Ok(())
  }
}
/// Published bounded retry policy for non-authoritative source projection.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryReporterRetryPolicy {
  /// Maximum actual dispatches, including the first.
  pub max_attempts: u16,
  /// Delay between bounded dispatches; it cannot extend the original deadline.
  pub retry_delay_millis: u64,
}
impl FactoryReporterRetryPolicy {
  /// Maximum published projection attempts, shared with the management schema.
  pub const MAX_ATTEMPTS: u16 = 1024;
  /// Maximum published delay; retries still cannot extend the original deadline.
  pub const MAX_RETRY_DELAY_MILLIS: u64 = 3_600_000;
  pub(crate) fn validate(self) -> Result<(), ApplicationError> {
    if self.max_attempts == 0
      || self.max_attempts > Self::MAX_ATTEMPTS
      || self.retry_delay_millis == 0
      || self.retry_delay_millis > Self::MAX_RETRY_DELAY_MILLIS
    {
      return Err(ApplicationError::invalid());
    }
    Ok(())
  }
}
impl<P> FactoryWorkStatusAction<P> {
  fn require_source_binding(&self, parameters: &StatusParameters) -> Result<(), ApplicationError> {
    if self.managed_source
      && (parameters.outbox.is_none()
        || parameters
          .source_update
          .as_ref()
          .is_none_or(|update| update.connection.is_none()))
    {
      return Err(ApplicationError::invalid());
    }
    Ok(())
  }
  /// Installs queued Source effects with exact managed connection pins and the native receipt.
  /// Legacy unbound status projection remains available only through explicit trusted installation.
  pub fn installed(identity: ImmutableReference, projector: Arc<P>) -> Result<Self, ApplicationError> {
    let contract = crate::FactoryWorkStatusActionContract::new(identity.clone())?;
    let mut action = Self::new(identity, projector, contract.outcome);
    action.managed_source = true;
    Ok(action)
  }
  /// Binds an exact installed version, source connector and declared successful result.
  #[must_use]
  pub fn new(identity: ImmutableReference, projector: Arc<P>, outcome: FlowOutcomeDefinition) -> Self {
    Self {
      identity,
      projector,
      outcome,
      managed_source: false,
    }
  }
}
#[async_trait]
impl<P: FactoryWorkStatusProjector> FactoryFlowActionPlugin for FactoryWorkStatusAction<P> {
  fn identity(&self) -> ImmutableReference {
    self.identity.clone()
  }
  fn validate(&self, binding: &FlowActionBinding, outcomes: &[FlowOutcomeDefinition]) -> Result<(), ApplicationError> {
    if binding.action().as_str() != "set_status" || !outcomes.contains(&self.outcome) {
      return Err(ApplicationError::invalid());
    }
    let parameters = serde_json::from_value::<StatusParameters>(binding.parameters().clone())
      .map_err(|_| ApplicationError::invalid())?;
    parameters.validate(binding)?;
    self.require_source_binding(&parameters)
  }
  async fn cancel(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    let parameters: StatusParameters =
      serde_json::from_value(request.binding.parameters().clone()).map_err(|_| ApplicationError::invalid())?;
    self.require_source_binding(&parameters)?;
    if parameters.outbox.is_some() {
      return Ok(Some(BudgetUsage::default()));
    }
    self
      .projector
      .cancel_status(
        FactoryWorkStatusRequest {
          operation_id: request.operation_id,
          outbox_claim: None,
          work_id: request.work_id,
          external_identity: request.external_identity.clone(),
          subject: request.subject.clone(),
          status: parameters.status,
          permissions: request.permissions.clone(),
          budget: request.budget,
          deadline: request.deadline,
        },
        requested_at,
      )
      .await
  }
  async fn execute(
    &self,
    request: FactoryFlowActionRequest<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    let parameters: StatusParameters =
      serde_json::from_value(request.binding.parameters().clone()).map_err(|_| ApplicationError::invalid())?;
    self.require_source_binding(&parameters)?;
    if let Some(policy) = parameters.outbox {
      policy.validate()?;
      return Ok(FactoryFlowActionObservation {
        discovery: None,
        outcome: self.outcome.key().clone(),
        payload: FlowPayload::new(
          request
            .schemas
            .iter()
            .find(|schema| schema.reference() == self.outcome.schema())
            .ok_or_else(ApplicationError::invalid)?,
          serde_json::json!({"receipt":request.operation_id}),
        )
        .map_err(|_| ApplicationError::invalid())?,
        usage: BudgetUsage::default(),
        outbox: vec![crate::FactoryNodeOutboxEffect {
          operation_id: request.operation_id,
          kind: FactoryKey::new("work.status.projection").map_err(|_| ApplicationError::invalid())?,
        }],
      });
    }
    let (digest, usage) = self
      .projector
      .set_status(FactoryWorkStatusRequest {
        operation_id: request.operation_id,
        outbox_claim: None,
        work_id: request.work_id,
        external_identity: request.external_identity.clone(),
        subject: request.subject.clone(),
        status: parameters.status,
        permissions: request.permissions.clone(),
        budget: request.budget,
        deadline: request.deadline,
      })
      .await?;
    Ok(FactoryFlowActionObservation {
      discovery: None,
      outcome: self.outcome.key().clone(),
      payload: FlowPayload::new(
        request
          .schemas
          .iter()
          .find(|schema| schema.reference() == self.outcome.schema())
          .ok_or_else(ApplicationError::invalid)?,
        serde_json::json!({"receipt":digest}),
      )
      .map_err(|_| ApplicationError::invalid())?,
      usage,
      outbox: vec![],
    })
  }
}

fn action_recovery(
  attempt: &octacity_server_factory::NodeAttempt,
  mut recovery: FactoryActionRecovery,
  release: Option<octacity_server_store::FactoryPublicationWriteClaim>,
) -> crate::FactoryNodeExecutionStep {
  recovery.retry_at = recovery.retry_at.map(|retry_at| retry_at.min(attempt.deadline()));
  crate::FactoryNodeExecutionStep::RecoveringAction { recovery, release }
}
