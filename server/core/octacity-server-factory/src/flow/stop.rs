use crate::{
  BudgetUsage, FactoryClaimOwnership, FactoryDigest, FactoryError, FlowBuildExecution, MAX_FLOW_DATA_BYTES,
  NodeAttempt, NodeAttemptId,
};
use octacity_server_domain::Timestamp;
use serde::{Deserialize, Serialize};

/// Secret-free stage or local cause reported by the trusted credential checker.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CredentialCheckFailure {
  /// Native account refresh failed; it does not alone prove revoked authorization.
  Refresh,
  /// Authenticated account rate-limit access failed.
  RateLimits,
  /// Model discovery failed or returned no available models.
  Models,
  /// The bounded access check exceeded its deadline.
  Timeout,
  /// The native client could not initialize or returned an invalid/closed response.
  Client,
  /// The installed session file is invalid.
  Session,
  /// No stand-owned signed-in account is available.
  SignIn,
}
impl CredentialCheckFailure {
  /// Complete public vocabulary used by the API schema.
  pub const ALL: [Self; 7] = [
    Self::Refresh,
    Self::RateLimits,
    Self::Models,
    Self::Timeout,
    Self::Client,
    Self::Session,
    Self::SignIn,
  ];
}

/// Closed environment preparation cause; never contains backend logs or URLs.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EnvironmentPreparationFailure {
  /// Required immutable image bytes are missing from the local cache.
  ImageNotCached,
  /// Image registry communication failed.
  ImageRegistry,
  /// Image content failed integrity verification.
  ImageIntegrity,
  /// Local image cache access or materialization failed.
  ImageCache,
  /// Image selection or preparation failed.
  ImagePreparation,
  /// Startup exhausted the original deadline.
  EnvironmentTimeout,
}
impl EnvironmentPreparationFailure {
  /// Public vocabulary shared by discovery and UI schema generation.
  pub const ALL: [Self; 6] = [
    Self::ImageNotCached,
    Self::ImageRegistry,
    Self::ImageIntegrity,
    Self::ImageCache,
    Self::ImagePreparation,
    Self::EnvironmentTimeout,
  ];
}

/// Definitive pre-Build failure. No provider prose, task or protected input is retained.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowPreparationFailure {
  /// Ordinary Build admission rejected an invalid immutable request before accepting effects.
  BuildRequestInvalid,
  /// The immutable Build configuration, repository or source no longer matches the intent.
  BuildConfigurationInvalid,
  /// Effective Project, Flow, role or worker permissions differ from the frozen request.
  PermissionsMismatch,
  /// The original node deadline expired before any ordinary Build was accepted.
  DispatchDeadlineExceeded,
  /// The pinned repository verifier cannot run with the required isolation.
  RepositoryVerifierIsolationRequired,
  /// The installed protected verifier's report or facts differ from the Run's admitted outputs.
  ProtectedVerifierOutputMismatch,
  /// The original verified PR inputs are missing or expired.
  PrReworkVerificationUnavailable,
  /// The original proof disagrees with the frozen rework inputs or installed verifier.
  PrReworkVerificationMismatch,
  /// The reviewed package preparation adapter is absent from this installation.
  DependencyAdapterUnavailable,
  /// A declared dependency manifest does not satisfy its reviewed format.
  DependencyManifestInvalid,
  /// The retained Git candidate could not be verified against the exact Build source.
  DependencyCandidateInvalid,
  /// A requested package origin falls outside current deployment or reviewed Project authority.
  DependencySourceDenied,
  /// A returned dependency differs from the frozen size or digest.
  DependencyIntegrityMismatch,
  /// The preparation or download exceeded the remaining Build or preparation time.
  DependencyPreparationTimeout,
  /// A dependency response was interrupted before its complete contents were received.
  DependencyDownloadInterrupted,
  /// The dependency set exceeds the applicable size or count budget.
  DependencyResourceLimit,
  /// The authorized repository could not supply a dependency.
  DependencyDownloadUnavailable,
  /// The managed task differs from the invocation qualified by its environment.
  DependencyInvocationMismatch,
}
impl FlowPreparationFailure {
  /// Complete public vocabulary shared by discovery and the management API.
  pub const ALL: [Self; 18] = [
    Self::BuildRequestInvalid,
    Self::BuildConfigurationInvalid,
    Self::PermissionsMismatch,
    Self::DispatchDeadlineExceeded,
    Self::RepositoryVerifierIsolationRequired,
    Self::ProtectedVerifierOutputMismatch,
    Self::PrReworkVerificationUnavailable,
    Self::PrReworkVerificationMismatch,
    Self::DependencyAdapterUnavailable,
    Self::DependencyManifestInvalid,
    Self::DependencyCandidateInvalid,
    Self::DependencySourceDenied,
    Self::DependencyIntegrityMismatch,
    Self::DependencyPreparationTimeout,
    Self::DependencyDownloadInterrupted,
    Self::DependencyResourceLimit,
    Self::DependencyDownloadUnavailable,
    Self::DependencyInvocationMismatch,
  ];
}

/// Technical reason for a stopped operation; it never selects a business outcome.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "kind", deny_unknown_fields)]
pub enum FlowNodeStopReason {
  /// Original accepted operator intent, retained through observer replacement.
  Cancelled {
    /// Authoritative acceptance time of the original cancellation intent.
    requested_at: Timestamp,
  },
  /// Independently confirmed execution failure, with diagnostics in the execution journal.
  ExecutionFailed,
}

/// Retained technical stop receipt. It has no semantic outcome or routing authority.
/// The trusted executor confirms that the exact operation has no remaining effects.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowNodeStop {
  node_attempt_id: NodeAttemptId,
  input_digest: FactoryDigest,
  ownership: FactoryClaimOwnership,
  reason: FlowNodeStopReason,
  observed_at: Timestamp,
  usage: BudgetUsage,
  execution: Option<FactoryDigest>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  rejection: Option<crate::FlowResultRejection>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  execution_not_started: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  execution_timed_out: bool,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  credential_check_failed: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  credential_check_failure: Option<CredentialCheckFailure>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  environment_failure: Option<EnvironmentPreparationFailure>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  access_conflict: Option<crate::FactoryAccessProfileConflict>,
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  usage_incomplete: bool,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  preparation_failure: Option<FlowPreparationFailure>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  build_limit_conflict: Option<crate::FactoryBuildLimitConflict>,
}
impl FlowNodeStop {
  /// Binds a confirmed stop and its measured consumption to the current fenced observer.
  pub fn new(
    attempt: &NodeAttempt,
    ownership: FactoryClaimOwnership,
    reason: FlowNodeStopReason,
    observed_at: Timestamp,
    usage: BudgetUsage,
    execution: Option<&FlowBuildExecution>,
  ) -> Result<Self, FactoryError> {
    attempt.verify_observer(&ownership, observed_at)?;
    if observed_at < attempt.started_at()
      || matches!(reason, FlowNodeStopReason::Cancelled { requested_at } if requested_at < attempt.started_at() || requested_at > observed_at)
      || usage.attempts != 0
      || execution.is_some_and(|row| row.node_attempt_id() != attempt.id())
    {
      return Err(invalid());
    }
    // Already measured tokens, cost and time cannot be rejected or clipped to
    // a reservation. Stops confer no result/dispatch authority. Output bytes
    // remain bounded because their verification requires bounded reads.
    if usage.output_bytes > attempt.budget().max_output_bytes() {
      return Err(invalid());
    }
    Ok(Self {
      node_attempt_id: attempt.id(),
      input_digest: attempt.input_digest(),
      ownership,
      reason,
      observed_at,
      usage,
      execution: execution.map(FlowBuildExecution::digest).transpose()?,
      rejection: None,
      execution_not_started: false,
      execution_timed_out: false,
      credential_check_failed: false,
      credential_check_failure: None,
      environment_failure: None,
      access_conflict: None,
      usage_incomplete: false,
      preparation_failure: None,
      build_limit_conflict: None,
    })
  }
  /// Restores canonical retained bytes against their exact attempt and execution link.
  pub fn restore(
    bytes: &[u8],
    attempt: &NodeAttempt,
    execution: Option<&FlowBuildExecution>,
    expected: FactoryDigest,
  ) -> Result<Self, FactoryError> {
    if bytes.len() > MAX_FLOW_DATA_BYTES {
      return Err(invalid());
    }
    let value: serde_json::Value = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    let wire: Self = serde_json::from_value(value.clone()).map_err(|_| invalid())?;
    let restored = Self::new(
      attempt,
      wire.ownership.clone(),
      wire.reason,
      wire.observed_at,
      wire.usage,
      execution,
    )?
    .with_rejection(wire.rejection)?
    .with_execution_not_started(wire.execution_not_started)?
    .with_execution_timed_out(wire.execution_timed_out)?
    .with_credential_check_failed(wire.credential_check_failed)?
    .with_credential_check_failure(wire.credential_check_failure)?
    .with_environment_failure(wire.environment_failure)?
    .with_access_conflict(wire.access_conflict)?
    .with_incomplete_usage(wire.usage_incomplete)?
    .with_preparation_failure(wire.preparation_failure)?
    .with_build_limit_conflict(wire.build_limit_conflict)?;
    if value != serde_json::to_value(&restored).map_err(|_| invalid())? || restored.digest()? != expected {
      return Err(invalid());
    }
    Ok(restored)
  }
  /// Complete identity including ownership, observation time and measured consumption.
  pub fn digest(&self) -> Result<FactoryDigest, FactoryError> {
    Ok(FactoryDigest::sha256(
      "octacity.factory.node-stop.v1",
      &[&serde_json::to_vec(self).map_err(|_| invalid())?],
    ))
  }
  /// Exact stopped Node Attempt.
  #[must_use]
  pub const fn node_attempt_id(&self) -> NodeAttemptId {
    self.node_attempt_id
  }
  /// Confirmed technical disposition, independent of graph outcomes.
  #[must_use]
  pub const fn reason(&self) -> FlowNodeStopReason {
    self.reason
  }
  /// Retains a public access-policy conflict only for an operation that never started.
  pub fn with_access_conflict(
    mut self,
    conflict: Option<crate::FactoryAccessProfileConflict>,
  ) -> Result<Self, FactoryError> {
    if conflict.is_some()
      && (self.reason != FlowNodeStopReason::ExecutionFailed
        || self.execution.is_some()
        || self.credential_check_failed
        || self.environment_failure.is_some()
        || self.rejection.is_some()
        || self.preparation_failure.is_some())
    {
      return Err(invalid());
    }
    self.access_conflict = conflict;
    Ok(self)
  }
  /// Records a terminal failure only when no ordinary execution was accepted.
  pub fn with_preparation_failure(mut self, failure: Option<FlowPreparationFailure>) -> Result<Self, FactoryError> {
    if self.build_limit_conflict.is_some() && failure != Some(FlowPreparationFailure::BuildConfigurationInvalid) {
      return Err(invalid());
    }
    if failure.is_some()
      && (self.reason != FlowNodeStopReason::ExecutionFailed
        || self.execution.is_some()
        || self.usage != BudgetUsage::default()
        || self.rejection.is_some()
        || self.access_conflict.is_some()
        || self.execution_not_started
        || self.credential_check_failed
        || self.usage_incomplete)
    {
      return Err(invalid());
    }
    self.preparation_failure = failure;
    Ok(self)
  }
  /// Safe cause of a pre-Build failure; absent for historical receipts.
  pub const fn preparation_failure(&self) -> Option<FlowPreparationFailure> {
    self.preparation_failure
  }
  /// Attaches public scalar evidence only to a refused pre-Build configuration.
  pub fn with_build_limit_conflict(
    mut self,
    conflict: Option<crate::FactoryBuildLimitConflict>,
  ) -> Result<Self, FactoryError> {
    if conflict.as_ref().is_some_and(|detail| {
      self.preparation_failure != Some(FlowPreparationFailure::BuildConfigurationInvalid)
        || detail.required <= detail.available
        || detail.name.as_str().len() > crate::MAX_FACTORY_SAFE_TEXT_BYTES
    }) {
      return Err(invalid());
    }
    self.build_limit_conflict = conflict;
    Ok(self)
  }
  /// Immutable limiting configuration and capacities; absent in historical records.
  pub const fn build_limit_conflict(&self) -> Option<&crate::FactoryBuildLimitConflict> {
    self.build_limit_conflict.as_ref()
  }
  /// Exact policy and missing execution identity, without private task or test data.
  #[must_use]
  pub const fn access_conflict(&self) -> Option<&crate::FactoryAccessProfileConflict> {
    self.access_conflict.as_ref()
  }
  /// Attaches trusted validation metadata without retaining rejected content.
  pub fn with_rejection(mut self, rejection: Option<crate::FlowResultRejection>) -> Result<Self, FactoryError> {
    if rejection.as_ref().is_some_and(|detail| {
      self.reason != FlowNodeStopReason::ExecutionFailed
        || (self.execution_not_started && detail.requires_started_execution())
        || self.access_conflict.is_some()
        || self.preparation_failure.is_some()
        || !detail.is_valid()
    }) {
      return Err(invalid());
    }
    self.rejection = rejection;
    Ok(self)
  }
  /// Retains positive coordinator or Agent startup evidence without private diagnostics.
  pub fn with_execution_not_started(mut self, value: bool) -> Result<Self, FactoryError> {
    if !value && self.environment_failure.is_some() {
      return Err(invalid());
    }
    if value
      && (self.reason != FlowNodeStopReason::ExecutionFailed
        || self.execution.is_none()
        || self
          .rejection
          .as_ref()
          .is_some_and(|detail| detail.requires_started_execution())
        || self.usage.tokens != 0
        || self.usage.output_bytes != 0
        || self.usage.cost_micro_units != 0)
    {
      return Err(invalid());
    }
    self.execution_not_started = value;
    Ok(self)
  }
  /// Whether the Agent confirmed that no task was started for this operation.
  pub const fn execution_not_started(&self) -> bool {
    self.execution_not_started
  }
  /// Retains the Agent's credential-access refusal without provider logs or tokens.
  pub fn with_credential_check_failed(mut self, failed: bool) -> Result<Self, FactoryError> {
    if failed && (!self.execution_not_started || self.environment_failure.is_some()) {
      return Err(invalid());
    }
    self.credential_check_failed = failed;
    Ok(self)
  }
  /// Whether installed credential access was rejected before task startup.
  pub const fn credential_check_failed(&self) -> bool {
    self.credential_check_failed
  }
  /// Attaches only a closed diagnosis to positive credential-access startup evidence.
  pub fn with_credential_check_failure(
    mut self,
    failure: Option<CredentialCheckFailure>,
  ) -> Result<Self, FactoryError> {
    if failure.is_some() && !self.credential_check_failed {
      return Err(invalid());
    }
    self.credential_check_failure = failure;
    Ok(self)
  }
  /// The trusted checker's retained stage/cause; absent for historical generic refusals.
  pub const fn credential_check_failure(&self) -> Option<CredentialCheckFailure> {
    self.credential_check_failure
  }
  /// Retains a closed environment cause only for a positive non-credential startup refusal.
  pub fn with_environment_failure(
    mut self,
    failure: Option<EnvironmentPreparationFailure>,
  ) -> Result<Self, FactoryError> {
    if failure.is_some() && (!self.execution_not_started || self.credential_check_failed) {
      return Err(invalid());
    }
    self.environment_failure = failure;
    Ok(self)
  }
  /// Detailed environment refusal, absent on historical generic records.
  pub const fn environment_failure(&self) -> Option<EnvironmentPreparationFailure> {
    self.environment_failure
  }
  /// Records unavailable accounting for a confirmed stopped Build.
  /// Numeric usage remains the known subtotal;
  /// the original attempt budget remains in history, not a zero-cost receipt.
  pub fn with_incomplete_usage(mut self, incomplete: bool) -> Result<Self, FactoryError> {
    if incomplete
      && (self.execution.is_none()
        || self.usage.cost_micro_units.is_known()
        || self.usage.tokens != 0
        || self.usage.elapsed_millis != 0
        || self.usage.output_bytes != 0)
    {
      return Err(invalid());
    }
    self.usage_incomplete = incomplete;
    Ok(self)
  }
  /// True when the receipt retains unavailable consumption rather than a measured zero.
  pub const fn usage_incomplete(&self) -> bool {
    self.usage_incomplete
  }
  /// Retains positive terminal Job evidence independently of unavailable usage.
  /// Historical receipts omit this flag and preserve their original digest.
  pub fn with_execution_timed_out(mut self, timed_out: bool) -> Result<Self, FactoryError> {
    if timed_out && (self.execution.is_none() || self.reason != FlowNodeStopReason::ExecutionFailed) {
      return Err(invalid());
    }
    self.execution_timed_out = timed_out;
    Ok(self)
  }
  /// Whether the exact execution's latest Attempt contains a confirmed timeout.
  pub const fn execution_timed_out(&self) -> bool {
    self.execution_timed_out
  }
  /// Safe reason for rejecting an otherwise completed execution, when known.
  pub const fn rejection(&self) -> Option<&crate::FlowResultRejection> {
    self.rejection.as_ref()
  }
  /// Authoritative time at which stopping was independently confirmed.
  #[must_use]
  pub const fn observed_at(&self) -> Timestamp {
    self.observed_at
  }
  /// Measured resources charged once by the owning transaction.
  #[must_use]
  pub const fn usage(&self) -> BudgetUsage {
    self.usage
  }
  /// Exact observed ordinary execution, or an operation with no ordinary Build.
  #[must_use]
  pub const fn execution(&self) -> Option<FactoryDigest> {
    self.execution
  }
  /// Fenced observer which accepted the receipt.
  #[must_use]
  pub const fn ownership(&self) -> &FactoryClaimOwnership {
    &self.ownership
  }
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Node stop receipt",
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::flow_test_support::execution_fixture;
  fn time(value: i64) -> Timestamp {
    Timestamp::from_unix_millis(value).unwrap()
  }
  #[test]
  fn build_limit_conflict_round_trips_without_accepting_a_false_or_changed_ceiling() {
    let (_, admitted, _, _, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let conflict = crate::FactoryBuildLimitConflict {
      configuration: admitted.closure().definitions()[0].nodes()[0]
        .build()
        .unwrap()
        .build_configuration
        .clone(),
      name: crate::FactoryText::new("Delivery Coder").unwrap(),
      resource: crate::FactoryBuildOutputLimit::ArtifactCount,
      required: 5,
      available: 4,
    };
    let base = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage::default(),
      None,
    )
    .unwrap()
    .with_preparation_failure(Some(FlowPreparationFailure::BuildConfigurationInvalid))
    .unwrap();
    let receipt = base.clone().with_build_limit_conflict(Some(conflict.clone())).unwrap();
    let encoded = serde_json::to_vec(&receipt).unwrap();
    let restored = FlowNodeStop::restore(&encoded, &attempt, None, receipt.digest().unwrap()).unwrap();
    assert_eq!(restored.build_limit_conflict(), Some(&conflict));
    assert_eq!(serde_json::to_vec(&restored).unwrap(), encoded);
    let mut changed = serde_json::to_value(&receipt).unwrap();
    changed["build_limit_conflict"]["available"] = serde_json::json!(3);
    assert!(
      FlowNodeStop::restore(
        &serde_json::to_vec(&changed).unwrap(),
        &attempt,
        None,
        receipt.digest().unwrap()
      )
      .is_err()
    );
    let mut false_conflict = conflict;
    false_conflict.available = false_conflict.required;
    assert!(base.clone().with_build_limit_conflict(Some(false_conflict)).is_err());
    assert_eq!(
      FlowNodeStop::restore(
        &serde_json::to_vec(&base).unwrap(),
        &attempt,
        None,
        base.digest().unwrap(),
      )
      .unwrap()
      .build_limit_conflict(),
      None,
      "legacy receipts retain the absence of precise evidence"
    );
    assert!(
      receipt
        .with_preparation_failure(Some(FlowPreparationFailure::DispatchDeadlineExceeded))
        .is_err()
    );
  }

  #[test]
  fn a_pre_build_timeout_restores_its_cause_and_identity_from_saved_bytes() {
    let (_, _, _, _, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let deadline = attempt.deadline().unix_millis();
    let ownership = FactoryClaimOwnership::new(
      attempt.owner().clone(),
      crate::FactoryClaim::new(
        crate::FactoryClaimFence::new(FactoryDigest::from_bytes([65; 32])),
        attempt.deadline(),
        time(deadline + 100),
      )
      .unwrap(),
    );
    let receipt = FlowNodeStop::new(
      &attempt,
      ownership.clone(),
      FlowNodeStopReason::ExecutionFailed,
      time(deadline + 1),
      BudgetUsage::default(),
      None,
    )
    .unwrap()
    .with_preparation_failure(Some(FlowPreparationFailure::DispatchDeadlineExceeded))
    .unwrap();
    let encoded = serde_json::to_vec(&receipt).unwrap();
    let expected_digest = receipt.digest().unwrap();
    let restored = FlowNodeStop::restore(&encoded, &attempt, None, expected_digest).unwrap();
    assert_eq!(
      restored.preparation_failure(),
      Some(FlowPreparationFailure::DispatchDeadlineExceeded)
    );
    assert_eq!(restored.node_attempt_id(), attempt.id());
    assert_eq!(restored.ownership(), &ownership);
    assert_eq!(restored.observed_at(), time(deadline + 1));
    assert_eq!(restored.usage(), BudgetUsage::default());
    assert_eq!(restored.execution(), None);
    assert_eq!(restored.digest().unwrap(), expected_digest);
    assert_eq!(serde_json::to_vec(&restored).unwrap(), encoded);
    let mut tampered = serde_json::from_slice::<serde_json::Value>(&encoded).unwrap();
    assert_eq!(tampered["preparation_failure"], "dispatch_deadline_exceeded");
    tampered["preparation_failure"] = serde_json::json!("permissions_mismatch");
    assert!(
      FlowNodeStop::restore(&serde_json::to_vec(&tampered).unwrap(), &attempt, None, expected_digest).is_err(),
      "changing the saved cause must invalidate the original receipt digest"
    );
  }

  #[test]
  fn an_access_refusal_round_trips_without_claiming_a_completed_test_result() {
    let (_, _, _, _, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let profile = crate::FactoryAccessProfile::publish(
      crate::FactoryAccessProfileId::generate(),
      octacity_server_domain::ProjectId::generate(),
      crate::FactoryAccessProfileDefinition {
        name: crate::FactoryText::new("Delivery").unwrap(),
        permissions: crate::FactoryPermissionSet::deny_all(),
      },
    )
    .unwrap();
    let conflict = crate::FactoryAccessProfileConflict {
      profile: profile.reference().clone(),
      name: profile.definition().name.clone(),
      category: crate::FactoryExecutionPermissionCategory::Plugins,
      required: crate::flow_test_support::reference("runner"),
    };
    let receipt = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage::default(),
      None,
    )
    .unwrap()
    .with_access_conflict(Some(conflict))
    .unwrap();
    assert_eq!(
      FlowNodeStop::restore(
        &serde_json::to_vec(&receipt).unwrap(),
        &attempt,
        None,
        receipt.digest().unwrap()
      )
      .unwrap(),
      receipt
    );
    assert!(
      receipt
        .with_rejection(Some(crate::FlowResultRejection::Schema))
        .is_err(),
      "an undispatched operation cannot claim that a test result was rejected"
    );
  }

  #[test]
  fn a_failed_operation_releases_execution_capacity_without_selecting_a_business_outcome() {
    let (_, admitted, _, _, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let receipt = crate::FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      crate::FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage {
        tokens: 23,
        elapsed_millis: 2,
        ..Default::default()
      },
      None,
    )
    .unwrap();
    let encoded = serde_json::to_vec(&receipt).unwrap();
    assert_eq!(
      crate::FlowNodeStop::restore(&encoded, &attempt, None, receipt.digest().unwrap()).unwrap(),
      receipt
    );
    assert_eq!(receipt.usage().tokens, 23);
    let history = crate::FlowRuntimeHistory {
      stops: std::slice::from_ref(&receipt),
      flow_runs: std::slice::from_ref(admitted.root_run()),
      cycles: std::slice::from_ref(admitted.initial_cycle()),
      attempts: std::slice::from_ref(&attempt),
      completions: &[],
    };
    crate::validate_flow_runtime_history(&admitted, history).unwrap();
    assert_eq!(history.active_node_count(), 0);
    let validated = admitted.validated().unwrap();
    assert_eq!(
      crate::FlowInterpreter::new(&validated)
        .progress(admitted.root_run(), admitted.initial_cycle(), history)
        .unwrap(),
      crate::FlowProgress::Node(attempt.node_key().clone())
    );
    let mut forged = serde_json::to_value(&receipt).unwrap();
    forged["outcome"] = serde_json::json!("success");
    assert!(
      crate::FlowNodeStop::restore(
        &serde_json::to_vec(&forged).unwrap(),
        &attempt,
        None,
        receipt.digest().unwrap()
      )
      .is_err()
    );
  }
  #[test]
  fn an_unstarted_task_cannot_also_retain_a_rejected_result() {
    let (_, admitted, _, input, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let intent = crate::FlowBuildIntent::new(input, &admitted, attempt.clone(), BudgetUsage::default(), 7).unwrap();
    let execution = FlowBuildExecution::new(
      &intent,
      octacity_server_domain::BuildId::generate(),
      octacity_server_domain::AttemptId::generate(),
      vec![octacity_server_domain::JobId::generate()],
    )
    .unwrap();
    let receipt = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage::default(),
      Some(&execution),
    )
    .unwrap()
    .with_execution_not_started(true)
    .unwrap();
    let rejection = serde_json::from_value(serde_json::json!({"kind":"schema"})).unwrap();
    assert!(
      receipt.clone().with_rejection(Some(rejection)).is_err(),
      "a positive no-task fact cannot coexist with a rejected task result"
    );
    for rejection in [
      crate::FlowResultRejection::PrReworkVerificationUnavailable,
      crate::FlowResultRejection::PrReworkVerificationMismatch,
    ] {
      let stopped = receipt.clone().with_rejection(Some(rejection.clone())).unwrap();
      let restored = FlowNodeStop::restore(
        &serde_json::to_vec(&stopped).unwrap(),
        &attempt,
        Some(&execution),
        stopped.digest().unwrap(),
      )
      .unwrap();
      assert!(restored.execution_not_started());
      assert_eq!(restored.rejection(), Some(&rejection));
    }
  }
  #[test]
  fn an_environment_diagnosis_cannot_be_reclassified_as_a_started_task_or_credential_refusal() {
    let (_, admitted, _, input, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let intent = crate::FlowBuildIntent::new(input, &admitted, attempt.clone(), BudgetUsage::default(), 7).unwrap();
    let execution = FlowBuildExecution::new(
      &intent,
      octacity_server_domain::BuildId::generate(),
      octacity_server_domain::AttemptId::generate(),
      vec![octacity_server_domain::JobId::generate()],
    )
    .unwrap();
    let receipt = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage::default(),
      Some(&execution),
    )
    .unwrap()
    .with_execution_not_started(true)
    .unwrap()
    .with_environment_failure(Some(EnvironmentPreparationFailure::ImageNotCached))
    .unwrap();
    assert!(
      receipt.clone().with_credential_check_failed(true).is_err(),
      "image preparation is not a credential check"
    );
    assert!(
      receipt.with_execution_not_started(false).is_err(),
      "keep positive no-task evidence with its diagnosis"
    );
  }
  #[test]
  fn a_confirmed_failed_build_can_stop_without_claiming_known_consumption() {
    let (_, admitted, _, input, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let intent = crate::FlowBuildIntent::new(input, &admitted, attempt.clone(), BudgetUsage::default(), 7).unwrap();
    let execution = FlowBuildExecution::new(
      &intent,
      octacity_server_domain::BuildId::generate(),
      octacity_server_domain::AttemptId::generate(),
      vec![octacity_server_domain::JobId::generate()],
    )
    .unwrap();
    let receipt = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage {
        cost_micro_units: crate::BudgetCost::unknown(),
        ..Default::default()
      },
      Some(&execution),
    )
    .unwrap()
    .with_incomplete_usage(true)
    .expect("a stopped Build must not wait forever for absent accounting");
    assert!(receipt.usage_incomplete());
    assert!(!receipt.usage().cost_micro_units.is_known());
    assert_eq!(
      FlowNodeStop::restore(
        &serde_json::to_vec(&receipt).unwrap(),
        &attempt,
        Some(&execution),
        receipt.digest().unwrap()
      )
      .unwrap(),
      receipt
    );
  }
  #[test]
  fn rejected_large_text_retains_counts_without_retaining_the_answer() {
    let (_, _, _, _, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let schema = crate::FlowDataSchema::new(
      crate::FactoryKey::new("bounded").unwrap(),
      crate::FactoryKey::new("v1").unwrap(),
      crate::FlowValueSchema::String {
        min_bytes: 1,
        max_bytes: 32,
      },
    )
    .unwrap();
    let receipt = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::ExecutionFailed,
      time(15),
      BudgetUsage::default(),
      None,
    )
    .unwrap()
    .with_rejection(schema.rejection(&serde_json::json!("x".repeat(MAX_FLOW_DATA_BYTES + 1))))
    .unwrap();
    let encoded = serde_json::to_vec(&receipt).unwrap();
    assert!(encoded.len() < 2048);
    assert_eq!(
      FlowNodeStop::restore(&encoded, &attempt, None, receipt.digest().unwrap()).unwrap(),
      receipt
    );
  }
  #[test]
  fn cancellation_restoration_rejects_extra_authority_and_preserves_its_exact_owner() {
    let (_, _, _, _, attempt) = execution_fixture(crate::FlowNodeKind::Reasoning);
    let receipt = FlowNodeStop::new(
      &attempt,
      FactoryClaimOwnership::new(attempt.owner().clone(), attempt.claim()),
      FlowNodeStopReason::Cancelled { requested_at: time(11) },
      time(15),
      BudgetUsage::default(),
      None,
    )
    .unwrap();
    let encoded = serde_json::to_vec(&receipt).unwrap();
    assert_eq!(
      FlowNodeStop::restore(&encoded, &attempt, None, receipt.digest().unwrap()).unwrap(),
      receipt
    );
    let mut wire = serde_json::to_value(&receipt).unwrap();
    wire["ownership"]["hidden_authority"] = serde_json::json!(true);
    assert!(
      FlowNodeStop::restore(
        &serde_json::to_vec(&wire).unwrap(),
        &attempt,
        None,
        receipt.digest().unwrap()
      )
      .is_err(),
      "restoration must check all retained bytes, including nested authority"
    );
  }
}
