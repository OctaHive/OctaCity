use octacity_server_store::{ReleaseBuildResultHoldError, ReplaceFactoryConfigurationError, StoreError};
use thiserror::Error;

use crate::ProjectionError;

/// Stable transport-neutral classification of an application failure.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ApplicationFailure {
  /// Caller input is invalid independently of current state.
  Invalid,
  /// A referenced resource does not exist.
  NotFound,
  /// Current authoritative state conflicts with the request.
  Conflict,
  /// The supplied optimistic resource version is no longer current.
  PreconditionFailed,
  /// The selected installed adapter does not advertise the requested capability.
  CapabilityUnavailable,
  /// A required authoritative dependency is temporarily unavailable.
  Unavailable,
  /// Safe projection or another internal invariant failed.
  Internal,
}

/// Transport-independent failure from a typed application handler.
#[derive(Debug, Error)]
pub enum ApplicationError {
  /// A native execution journal failed bounded format, safety or integrity checks.
  /// Contains no rejected transcript, command, protected output or credentials.
  #[error("Factory execution journal failed verification ({0:?})")]
  FactoryExecutionTraceInvalid(octacity_server_store::FactoryExecutionTraceFailure),
  /// Exact public configuration and output ceiling that prevented Build acceptance.
  #[error("Factory Build output limit conflicts with its configuration ({0:?})")]
  FactoryBuildLimitConflict(Box<octacity_server_factory::FactoryBuildLimitConflict>),
  /// Positive, secret-free evidence of a terminal failure before ordinary Build acceptance.
  #[error("Factory Build preparation was rejected ({0:?})")]
  FactoryPreparationRejected(octacity_server_factory::FlowPreparationFailure),
  /// The retained profile-selection window expired before node dispatch.
  #[error("the profile selection deadline expired")]
  FactoryProfileSelectionTimedOut,
  /// A deterministic gate exceeded the deadline frozen for its attempt.
  #[error("the node execution deadline of {limit_millis} ms expired")]
  FactoryNodeExecutionTimedOut {
    /// Attempt limit from the admitted Flow.
    limit_millis: u64,
    /// Time used to establish that the attempt's deadline had passed.
    observed_at: octacity_server_domain::Timestamp,
  },
  /// An admitted Run cannot resolve its exact retained native implementation.
  #[error("the execution implementation retained by this Run is unavailable")]
  RetainedExecutionUnavailable,
  /// A required declared Context input could not be read or verified.
  /// Only the configured logical name and safe failure class reach diagnostics.
  #[error("required Context input {input} is unavailable ({failure:?})")]
  ContextInputUnavailable {
    /// Selected logical identity; never a document body, backend path or remote diagnostic.
    input: octacity_server_factory::FactoryKey,
    /// Original transport-neutral failure class, preserving retry and authorization behavior.
    failure: ApplicationFailure,
  },
  /// Safe terminal Reporter outcome; no remote diagnostics or retry authority.
  #[error("reporter rejected the projection: {0:?}")]
  ReporterRejected(octacity_server_store::FactoryOutboxFailure),
  /// Safe terminal Delivery failure. The publisher exposes no provider diagnostics.
  #[error("candidate publication was rejected: {0:?}")]
  PublicationRejected(crate::FactoryPublicationRejection),
  /// A bounded publication operation timed out before it could return a receipt.
  #[error("candidate publication timed out: {0:?}")]
  PublicationTimedOut(octacity_server_factory::FactoryPublicationPhase),
  /// Neither the publication call nor the first read established the remote result.
  #[error("candidate publication result could not be confirmed")]
  PublicationUnconfirmed,
  /// The forge accepted the write. Only observation can complete this publication.
  #[error("the forge accepted the publication write")]
  PublicationWriteAccepted(Option<octacity_server_factory::FactorySafeText>),
  /// Absolute time before which the Delivery provider has asked callers to wait.
  #[error("candidate publication retry deferred")]
  PublicationDeferred(octacity_server_domain::Timestamp),
  /// Initial PR publication must resume from the retained observation state.
  #[error("candidate publication awaits observation")]
  PublicationRecovery(Box<octacity_server_store::FactoryActionRecovery>),
  /// The publisher has evidence that it stopped before attempting a PR write.
  #[error("candidate publication stopped before sending the PR write")]
  PublicationBeforeWrite(Box<octacity_server_store::FactoryActionRecovery>),
  /// The publisher rejected candidate preparation before dispatching a PR write.
  #[error("candidate publication was rejected before sending the PR write: {0:?}")]
  PublicationBeforeWriteRejected(crate::FactoryPublicationRejection),
  /// A reserved initial publication proved no PR write was dispatched.
  #[error("reserved Factory publication requires recovery before writing")]
  PublicationReservationRecovery(
    Box<(
      octacity_server_store::FactoryActionRecovery,
      octacity_server_store::FactoryPublicationWriteClaim,
    )>,
  ),
  /// A configured delivery rejection and the exact reservation for a write that was never sent.
  #[error("reserved Factory publication was rejected before sending the write")]
  PublicationRejectionWithReservation(
    Box<(
      octacity_server_factory::FactoryKey,
      octacity_server_factory::FlowPayload,
      octacity_server_store::FactoryPublicationWriteClaim,
    )>,
  ),
  /// Safe source dependency facts, preserving an original provider retry lower bound.
  #[error("source dependency failed: {class:?}")]
  SourceDependency {
    /// Closed provider-neutral failure; never raw provider diagnostics.
    class: octacity_server_store::WorkSourceFailure,
    /// Validated delay in milliseconds, at most one hour for installed Work protocols.
    retry_after_millis: Option<u32>,
  },
  /// A bounded Source lookup yielded a private continuation for the next worker pass.
  #[error("source predecessor search has another page")]
  SourcePredecessorSearchPending(octacity_server_store::WorkSourcePredecessorCursor),
  /// Typed application input violated a command-specific invariant.
  #[error("application input is invalid")]
  InvalidInput,
  /// Safe field diagnostics from authoritative Factory validation.
  #[error("factory definition failed validation")]
  FactoryValidation(Box<crate::FactoryValidationDiagnostics>),
  /// A selected adapter does not implement an optional operation.
  #[error("application capability is unavailable")]
  CapabilityUnavailable,
  /// The supplied optimistic resource version is no longer current.
  #[error("application precondition is no longer current")]
  PreconditionFailed,
  /// An authoritative backend-neutral port rejected or could not complete the operation.
  #[error("authoritative application port failed")]
  Store(#[from] StoreError),
  /// Authoritative data could not be represented by a safe application projection.
  #[error("authoritative state cannot be projected safely")]
  Projection(#[from] ProjectionError),
  /// A policy grant could not be represented by the protected query's read port.
  #[error("authorization visibility is incompatible with the application query")]
  InvalidAuthorizationVisibility,
}

impl ApplicationError {
  pub(crate) fn context_input(input: octacity_server_factory::FactoryKey, cause: &Self) -> Self {
    Self::ContextInputUnavailable {
      input,
      failure: cause.classification(),
    }
  }
  // The same protected-input failure can be seen after a Build was accepted.
  // Keep the post-execution stop separate from the pre-dispatch refusal receipt.
  pub(crate) fn rework_verification_rejection(&self) -> Option<octacity_server_factory::FlowResultRejection> {
    use octacity_server_factory::{FlowPreparationFailure, FlowResultRejection};
    match self {
      Self::FactoryPreparationRejected(FlowPreparationFailure::PrReworkVerificationUnavailable) => {
        Some(FlowResultRejection::PrReworkVerificationUnavailable)
      }
      Self::FactoryPreparationRejected(FlowPreparationFailure::PrReworkVerificationMismatch) => {
        Some(FlowResultRejection::PrReworkVerificationMismatch)
      }
      _ => None,
    }
  }

  /// Classifies terminal verifier input recovery without conflating storage outages with loss.
  pub(crate) fn validation_input_rejection(&self) -> Option<octacity_server_factory::FlowResultRejection> {
    self.rework_verification_rejection().or_else(|| {
      matches!(
        self.classification(),
        ApplicationFailure::Invalid | ApplicationFailure::NotFound | ApplicationFailure::CapabilityUnavailable
      )
      .then_some(octacity_server_factory::FlowResultRejection::ValidationInputsUnavailable)
    })
  }

  /// Constructs a transport-neutral invalid-input failure.
  #[must_use]
  pub const fn invalid() -> Self {
    Self::InvalidInput
  }

  /// Constructs an unavailable dependency failure for adapter-boundary tests.
  #[must_use]
  pub const fn unavailable() -> Self {
    Self::Store(StoreError::Unavailable)
  }

  /// Constructs a stable optional-capability failure.
  #[must_use]
  pub const fn capability_unavailable() -> Self {
    Self::CapabilityUnavailable
  }

  /// Returns a transport-neutral failure classification.
  #[must_use]
  pub const fn classification(&self) -> ApplicationFailure {
    match self {
      Self::ContextInputUnavailable { failure, .. } => *failure,
      Self::ReporterRejected(octacity_server_store::FactoryOutboxFailure::Unsupported) => {
        ApplicationFailure::CapabilityUnavailable
      }
      Self::ReporterRejected(octacity_server_store::FactoryOutboxFailure::Conflict) => ApplicationFailure::Conflict,
      Self::ReporterRejected(_) => ApplicationFailure::Unavailable,
      Self::PublicationRejected(_)
      | Self::PublicationBeforeWriteRejected(_)
      | Self::PublicationRejectionWithReservation(_) => ApplicationFailure::Invalid,
      Self::PublicationTimedOut(_)
      | Self::PublicationUnconfirmed
      | Self::PublicationWriteAccepted(_)
      | Self::PublicationDeferred(_)
      | Self::PublicationRecovery(_)
      | Self::PublicationBeforeWrite(_)
      | Self::PublicationReservationRecovery(_)
      | Self::SourceDependency { .. }
      | Self::SourcePredecessorSearchPending(_)
      | Self::RetainedExecutionUnavailable => ApplicationFailure::Unavailable,
      Self::FactoryBuildLimitConflict(_)
      | Self::FactoryPreparationRejected(_)
      | Self::FactoryExecutionTraceInvalid(_)
      | Self::FactoryProfileSelectionTimedOut
      | Self::FactoryNodeExecutionTimedOut { .. }
      | Self::InvalidInput
      | Self::FactoryValidation(_) => ApplicationFailure::Invalid,
      Self::CapabilityUnavailable => ApplicationFailure::CapabilityUnavailable,
      Self::PreconditionFailed => ApplicationFailure::PreconditionFailed,
      Self::Store(StoreError::InvalidInput { .. }) => ApplicationFailure::Invalid,
      Self::Store(StoreError::NotFound { .. }) => ApplicationFailure::NotFound,
      Self::Store(
        StoreError::Conflict { .. }
        | StoreError::Duplicate { .. }
        | StoreError::FactoryRunLimitReached { .. }
        | StoreError::ProjectTextInProgress,
      ) => ApplicationFailure::Conflict,
      Self::Store(StoreError::Unavailable | StoreError::CapacityUnavailable) => ApplicationFailure::Unavailable,
      Self::Store(
        StoreError::Fenced { .. }
        | StoreError::Expired { .. }
        | StoreError::EventGap { .. }
        | StoreError::EventsMissing { .. }
        | StoreError::CredentialRejected,
      ) => ApplicationFailure::Conflict,
      Self::Projection(_) | Self::InvalidAuthorizationVisibility => ApplicationFailure::Internal,
    }
  }
}

impl From<ReleaseBuildResultHoldError> for ApplicationError {
  fn from(error: ReleaseBuildResultHoldError) -> Self {
    match error {
      ReleaseBuildResultHoldError::PreconditionFailed => Self::PreconditionFailed,
      ReleaseBuildResultHoldError::Store(error) => Self::Store(error),
    }
  }
}

impl From<ReplaceFactoryConfigurationError> for ApplicationError {
  fn from(error: ReplaceFactoryConfigurationError) -> Self {
    match error {
      ReplaceFactoryConfigurationError::PreconditionFailed => Self::PreconditionFailed,
      ReplaceFactoryConfigurationError::Store(error) => Self::Store(error),
    }
  }
}

impl From<octacity_server_store::FactoryRoleProfilePublicationError> for ApplicationError {
  fn from(error: octacity_server_store::FactoryRoleProfilePublicationError) -> Self {
    match error {
      octacity_server_store::FactoryRoleProfilePublicationError::PreconditionFailed => Self::PreconditionFailed,
      octacity_server_store::FactoryRoleProfilePublicationError::Store(error) => Self::Store(error),
    }
  }
}

impl From<octacity_server_store::FactoryRuntimeSettingsPublicationError> for ApplicationError {
  fn from(error: octacity_server_store::FactoryRuntimeSettingsPublicationError) -> Self {
    match error {
      octacity_server_store::FactoryRuntimeSettingsPublicationError::PreconditionFailed => Self::PreconditionFailed,
      octacity_server_store::FactoryRuntimeSettingsPublicationError::Store(error) => error.into(),
    }
  }
}

impl From<octacity_server_store::FactoryProjectPolicyPublicationError> for ApplicationError {
  fn from(error: octacity_server_store::FactoryProjectPolicyPublicationError) -> Self {
    match error {
      octacity_server_store::FactoryProjectPolicyPublicationError::PreconditionFailed => Self::PreconditionFailed,
      octacity_server_store::FactoryProjectPolicyPublicationError::Store(error) => error.into(),
    }
  }
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn active_run_limit_keeps_the_admission_conflict_contract() {
    let error = ApplicationError::Store(StoreError::FactoryRunLimitReached {
      active_runs: 1,
      max_active_runs: 1,
    });
    assert_eq!(error.classification(), ApplicationFailure::Conflict);
  }
}
