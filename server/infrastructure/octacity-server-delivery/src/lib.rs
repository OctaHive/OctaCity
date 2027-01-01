//! Provider-neutral Delivery registry and bounded process execution.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

use octacity_delivery_protocol::{
  AdapterManifest, Capabilities, Command, DELIVERY_HOST_CONTAINS_PROCESSES_ENV, DELIVERY_PROTOCOL_VERSION,
  DELIVERY_RECOVERY_DETAILS_ENV, DELIVERY_TIMEOUT_DIAGNOSTIC_ENV, DELIVERY_WRITE_ACK_ENV, MAX_DELIVERY_MESSAGE_BYTES,
  Outcome, ProtocolRange, Request, decode_response,
};
use octacity_server_adapter_host::{
  AdapterRegistry, ProcessDispatchGate, ProcessRequest, RegistryAdapter, VerifiedExecutable, cancel_request_id,
  execute_process_with_response_recovery, load_verified_adapter,
};
pub use octacity_server_adapter_host::{HostError, HostFailureClass, OperationBudget, RegistryError};
use std::{collections::BTreeMap, path::Path, time::Duration};
use tokio_util::sync::CancellationToken;

/// Immutable operator inventory; repository or model input cannot install adapters.
pub type DeliveryAdapterRegistry = AdapterRegistry<InstalledDeliveryAdapter>;
/// Returns the operation timeout and cleanup grace that fit the effect and ownership windows.
pub fn delivery_time_budget(
  timeout: Duration,
  grace: Duration,
  effect_remaining: Duration,
  authority_remaining: Duration,
) -> (Duration, Duration) {
  // Leave time to stop any work before the effect cutoff and to record its result under the lease.
  let grace = grace.min(effect_remaining / 2).min(authority_remaining / 3);
  let timeout = timeout
    .min(effect_remaining - grace)
    .min(authority_remaining - grace * 2);
  (timeout, grace)
}

/// One pinned Delivery capability of a provider plugin.
#[derive(Clone, Debug)]
pub struct InstalledDeliveryAdapter {
  /// Independently negotiated wire contract and profile identity.
  pub manifest: AdapterManifest,
  executable: VerifiedExecutable,
}
impl RegistryAdapter for InstalledDeliveryAdapter {
  fn load(directory: &Path) -> Result<Self, RegistryError> {
    let (manifest, executable) = load_verified_adapter(
      directory,
      |id, sha, protocol: ProtocolRange, capabilities: Capabilities| {
        let manifest = AdapterManifest {
          adapter_id: id.to_owned(),
          executable_sha256: sha.to_owned(),
          protocol,
          capabilities,
        };
        manifest.validate().map_err(|error| error.to_string())?;
        ProtocolRange {
          min: DELIVERY_PROTOCOL_VERSION,
          max: DELIVERY_PROTOCOL_VERSION,
        }
        .negotiate(protocol)
        .map_err(|error| error.to_string())?;
        Ok(manifest)
      },
    )?;
    Ok(Self { manifest, executable })
  }
  fn adapter_id(&self) -> &str {
    &self.manifest.adapter_id
  }
  fn executable_sha256(&self) -> &str {
    &self.manifest.executable_sha256
  }
  fn protocol_family() -> &'static str {
    "delivery"
  }
}
impl InstalledDeliveryAdapter {
  /// Directory used as the installed adapter process's working directory.
  pub fn working_directory(&self) -> Option<&Path> {
    self.executable.path().parent()
  }

  /// Stops the process by the effect deadline and reserves time to settle the
  /// result before ownership expires. The caller separately caps the operation
  /// timeout by the remaining node time and budget.
  pub async fn execute_before(
    &self,
    request: Request,
    timeout: Duration,
    grace: Duration,
    effect_remaining: Duration,
    authority_remaining: Duration,
    cancellation: CancellationToken,
  ) -> Result<Outcome, HostError> {
    let (timeout, grace) = delivery_time_budget(timeout, grace, effect_remaining, authority_remaining);
    let budget = OperationBudget::new(timeout, grace)?;
    self.execute_with_budget(request, budget, cancellation, None).await
  }

  /// Executes one bounded, correlated request with clean environment and whole-tree cleanup.
  /// Profile/capability validation happens before any protected handle is passed.
  pub async fn execute(
    &self,
    request: Request,
    timeout: Duration,
    grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Outcome, HostError> {
    let budget = OperationBudget::new(timeout, grace)?;
    self.execute_with_budget(request, budget, cancellation, None).await
  }

  /// Runs one adapter request with the caller's deadline and optional frame authorization.
  pub async fn execute_with_budget(
    &self,
    request: Request,
    budget: OperationBudget,
    cancellation: CancellationToken,
    dispatch_gate: Option<&dyn ProcessDispatchGate>,
  ) -> Result<Outcome, HostError> {
    request.validate().map_err(|_| invalid())?;
    let capabilities = &self.manifest.capabilities;
    let version = request.protocol_version;
    let (configuration, supported) = match &request.command {
      Command::Observe(intent) | Command::ConfirmPublication { intent, .. } => {
        (Some(&intent.configuration_digest), capabilities.observe)
      }
      Command::Publish(intent) => (Some(&intent.configuration_digest), capabilities.publish),
      Command::UpdateReviewBranch(intent) => (Some(&intent.configuration_digest), capabilities.publish),
      Command::ObserveReviewBranch(intent) => (Some(&intent.configuration_digest), capabilities.observe),
      Command::ObserveReviewBranchUpdate(intent) | Command::ObserveReviewBranchSummary(intent) => {
        (Some(&intent.update.configuration_digest), capabilities.observe)
      }
      Command::ReconcileReviewBranchSummary(intent) => {
        (Some(&intent.update.configuration_digest), capabilities.publish)
      }
      Command::Cancel { .. } => (None, capabilities.cancel),
    };
    if configuration.is_some_and(|digest| digest != &capabilities.configuration_digest) {
      return Err(invalid());
    }
    if !supported || !(self.manifest.protocol.min..=self.manifest.protocol.max).contains(&version) {
      return Err(HostError::Unsupported {
        adapter: self.manifest.adapter_id.clone(),
        operation: "delivery",
      });
    }
    let cancel = match &request.command {
      Command::Observe(_)
      | Command::ConfirmPublication { .. }
      | Command::Publish(_)
      | Command::UpdateReviewBranch(_)
      | Command::ObserveReviewBranch(_)
      | Command::ObserveReviewBranchSummary(_)
      | Command::ObserveReviewBranchUpdate(_)
      | Command::ReconcileReviewBranchSummary(_) => Some(Request {
        protocol_version: request.protocol_version,
        request_id: cancel_request_id(&request.request_id),
        command: Command::Cancel {
          target_delivery_id: request.command.delivery_id().to_owned(),
        },
      }),
      Command::Cancel { .. } => None,
    };
    let report_timeout = matches!(
      &request.command,
      Command::Observe(_) | Command::Publish(_) | Command::ConfirmPublication { .. }
    );
    let mut environment = BTreeMap::from([
      (DELIVERY_HOST_CONTAINS_PROCESSES_ENV.to_owned(), "1".to_owned()),
      (DELIVERY_RECOVERY_DETAILS_ENV.to_owned(), "1".to_owned()),
    ]);
    if report_timeout {
      environment.insert(DELIVERY_TIMEOUT_DIAGNOSTIC_ENV.to_owned(), "1".to_owned());
    }
    if capabilities.write_acknowledgment && matches!(&request.command, Command::Publish(_)) {
      environment.insert(DELIVERY_WRITE_ACK_ENV.to_owned(), "1".to_owned());
    }
    let process = ProcessRequest::new(
      &self.executable,
      &request.request_id,
      serde_json::to_vec(&request).map_err(|_| invalid())?,
      cancel
        .as_ref()
        .map(serde_json::to_vec)
        .transpose()
        .map_err(|_| invalid())?,
      MAX_DELIVERY_MESSAGE_BYTES,
    )
    .with_launch(&[], &environment)
    .with_dispatch_gate(dispatch_gate);
    execute_process_with_response_recovery(
      process,
      budget,
      cancellation,
      |frame| {
        let response = decode_response(frame, &request).map_err(|error| error.to_string())?;
        if matches!(&response.outcome, Outcome::Failure(failure) if failure.class.is_timeout()) {
          return Err("timeout diagnostic outside shutdown".to_owned());
        }
        Ok(response.outcome)
      },
      |frame| {
        let outcome = decode_response(frame, &request).ok()?.outcome;
        if matches!(&outcome, Outcome::WriteAccepted { .. })
          || (report_timeout
            && matches!(&outcome, Outcome::Failure(failure) if
          failure.class.is_timeout() && failure.retry_after_millis.is_none()))
        {
          Some(outcome)
        } else {
          None
        }
      },
      |outcome| matches!(outcome, Outcome::WriteAccepted { .. }),
    )
    .await
  }
}
fn invalid() -> HostError {
  HostError::InvalidRequest {
    message: "Delivery request does not match its installed capability".into(),
  }
}
