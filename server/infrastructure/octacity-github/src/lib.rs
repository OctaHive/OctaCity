//! One GitHub provider plugin, with capability-specific authority and shared transport.
#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod api;
mod candidate;
mod config;
#[cfg(any(target_os = "linux", target_os = "macos"))]
mod credential_files;
#[cfg(all(test, any(target_os = "linux", target_os = "macos")))]
mod credential_files_tests;
mod credential_management;
mod credential_publication;
pub use credential_management::{GithubCredentialClass, GithubCredentialManager, GithubCredentialTarget};
mod issue_pagination;
mod issue_reporter;
pub mod issue_selector;
mod issue_source;
mod protocol_io;
mod review_reader;
pub mod status_mapping;
mod work_api;
mod work_config;
mod work_protocol;
use config::Config;
use octacity_delivery_protocol::{
  Command, Failure, FailureClass, MAX_LEGACY_DELIVERY_RETRY_MILLIS, Outcome, PublicationPhase, Request,
  ReviewBranchUpdateReceipt,
};
pub use protocol_io::serve;
use std::{path::Path, time::Duration};
use tokio_util::sync::CancellationToken;
pub use work_config::{AuthorizedIssueAccess, GithubWorkProvider};

const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
// The optional number must not consume the time needed to persist and confirm the write.
const PUBLICATION_NUMBER_READ_TIMEOUT: Duration = Duration::from_millis(250);

#[derive(Default)]
struct DeliveryExecution {
  report_interruption: bool,
  separate_write_ack: bool,
  recovery_details: bool,
}

/// One installed GitHub provider plugin. Capability roles share transport/configuration,
/// while the requested protocol and installed credential class remain authoritative.
pub struct GithubPlugin {
  config: Config,
}
/// Secret-free failure loading operator-owned provider configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
#[error("GitHub plugin configuration is invalid")]
pub struct GithubConfigError;

/// Browser links for one repository verified against the installed provider configuration.
pub struct GithubDeliveryReviewLinks(url::Url);
impl GithubDeliveryReviewLinks {
  /// Resolves the numeric PR identity returned by this provider.
  pub fn resolve(&self, identity: &str) -> Result<url::Url, GithubConfigError> {
    native_id(identity).ok_or(GithubConfigError)?;
    self.0.join(identity).map_err(|_| GithubConfigError)
  }
}
impl GithubPlugin {
  /// Loads strict operator configuration without reading a forge token.
  pub fn load(directory: &Path) -> Result<Self, GithubConfigError> {
    Ok(Self {
      config: Config::load(directory)?,
    })
  }
  /// Immutable provider profile identity; credential rotation is excluded.
  pub fn configuration_digest(&self) -> &str {
    &self.config.digest
  }
  /// Derives a browser route from the same pinned GitHub repository used for Delivery.
  /// No credentials or network requests are needed to resolve this route.
  pub fn delivery_review_links(
    &self,
    configuration_digest: &str,
    repository_locator: &str,
    repository_id: &str,
    network_hosts: &[String],
  ) -> Result<GithubDeliveryReviewLinks, GithubConfigError> {
    if self.configuration_digest() != configuration_digest {
      return Err(GithubConfigError);
    }
    let repository = self.config.delivery_repository(repository_locator, repository_id)?;
    self.config.authorize_network(repository, network_hosts)?;
    let mut url = self.review_repository_url(repository)?;
    url.set_path(&format!("/{}/{}/pull/", repository.owner, repository.name));
    Ok(GithubDeliveryReviewLinks(url))
  }

  fn review_repository_url(&self, repository: &config::Repository) -> Result<url::Url, GithubConfigError> {
    let url = url::Url::parse(&repository.remote).map_err(|_| GithubConfigError)?;
    let api = &self.config.api_base;
    // GitHub.com uses separate public API and browser hosts; Enterprise can use one origin.
    let public_github = api.host_str() == Some("api.github.com")
      && url.host_str() == Some("github.com")
      && api.port().is_none()
      && url.port().is_none();
    let path = format!("/{}/{}", repository.owner, repository.name);
    if !(api.origin() == url.origin() || public_github)
      || !(url.path().eq_ignore_ascii_case(&path) || url.path().eq_ignore_ascii_case(&format!("{path}.git")))
    {
      return Err(GithubConfigError);
    }
    Ok(url)
  }
  /// Executes one scoped Delivery operation. Provider details never become diagnostics.
  pub async fn execute(&self, request: &Request, cancellation: CancellationToken) -> Outcome {
    self
      .execute_delivery(request, cancellation, DeliveryExecution::default())
      .await
  }

  async fn execute_delivery(
    &self,
    request: &Request,
    cancellation: CancellationToken,
    execution: DeliveryExecution,
  ) -> Outcome {
    if request.validate().is_err() {
      return failure(FailureClass::InvalidRequest);
    }
    if cancellation.is_cancelled() {
      return failure(FailureClass::Cancelled);
    }
    let (access, configuration, hosts) = match &request.command {
      Command::Observe(intent) | Command::Publish(intent) | Command::ConfirmPublication { intent, .. } => {
        (&intent.repository, &intent.configuration_digest, &intent.network_hosts)
      }
      Command::UpdateReviewBranch(intent) | Command::ObserveReviewBranch(intent) => {
        (&intent.repository, &intent.configuration_digest, &intent.network_hosts)
      }
      Command::ObserveReviewBranchUpdate(intent)
      | Command::ObserveReviewBranchSummary(intent)
      | Command::ReconcileReviewBranchSummary(intent) => (
        &intent.update.repository,
        &intent.update.configuration_digest,
        &intent.update.network_hosts,
      ),
      Command::Cancel { target_delivery_id } => {
        return Outcome::Acknowledged {
          delivery_id: target_delivery_id.clone(),
        };
      }
    };
    if configuration != &self.config.digest {
      return failure(FailureClass::Conflict);
    }
    let repository = match self
      .config
      .delivery_repository(&access.repository_locator, &access.repository_id)
    {
      Ok(repository) => repository,
      Err(_) => return failure(FailureClass::Permanent),
    };
    if self.config.authorize_network(repository, hosts).is_err() {
      return failure(FailureClass::InvalidRequest);
    }
    let credential = match self.config.delivery_credential(access) {
      Ok(credential) => credential,
      Err(_) => return failure(FailureClass::Permanent),
    };
    let mut phase = None;
    let mut accepted_creation = None;
    let mut attempted_pr_write = false;
    // The host owns the deadline when it requests interruption diagnostics.
    // Standalone callers retain the default timeout for each network operation.
    let transport_timeout = (!execution.report_interruption).then_some(DEFAULT_REQUEST_TIMEOUT);
    let operation = async {
      let (base, candidate, target) = match &request.command {
        Command::Observe(intent) | Command::Publish(intent) | Command::ConfirmPublication { intent, .. } => {
          (&intent.base_revision, &intent.candidate_revision, &intent.target)
        }
        Command::UpdateReviewBranch(intent) | Command::ObserveReviewBranch(intent) => {
          (&intent.base_revision, &intent.candidate_revision, &intent.target)
        }
        Command::ObserveReviewBranchUpdate(intent)
        | Command::ObserveReviewBranchSummary(intent)
        | Command::ReconcileReviewBranchSummary(intent) => (
          &intent.update.base_revision,
          &intent.update.candidate_revision,
          &intent.update.target,
        ),
        Command::Cancel { .. } => return Err(FailureClass::Unsupported.into()),
      };
      if !api::object_id(base) || !api::object_id(candidate) {
        return Err(FailureClass::InvalidRequest.into());
      }
      api::branch(&target.base_reference)?;
      api::branch(&target.candidate_reference)?;
      // The shared SDK client consumes a provider repository and scoped grant,
      // rather than a Delivery DTO; other capabilities reuse this transport.
      let api = api::GithubApi::new(&self.config, repository, &credential, transport_timeout)?;
      match &request.command {
        Command::Observe(intent) => api
          .inspect(intent, None, &mut phase)
          .await
          .map(|observation| match observation {
            None => Outcome::Absent,
            Some(observation)
              if !observation.metadata_matches
                && observation
                  .receipt
                  .review
                  .as_ref()
                  .is_some_and(|review| review.state == octacity_delivery_protocol::ReviewState::Open) =>
            {
              Outcome::RepairRequired(Box::new(observation.receipt))
            }
            Some(observation) => Outcome::Observed(Box::new(observation.receipt)),
          }),
        Command::ConfirmPublication {
          intent,
          review_identity,
        } => api
          .inspect(intent, Some(review_identity), &mut phase)
          .await
          .map(|observation| observation.map_or(Outcome::Absent, |value| Outcome::Observed(Box::new(value.receipt)))),
        Command::Publish(intent) => {
          let candidate = candidate::Candidate::prepare(
            &self.config,
            &credential,
            &repository.remote,
            intent.into(),
            &cancellation,
            &mut phase,
            transport_timeout,
          )
          .await?;
          let observed = api.inspect(intent, None, &mut phase).await?;
          if let Some(observation) = observed
            .as_ref()
            .filter(|observation| observation.receipt.review.is_some())
          {
            let review = observation.receipt.review.as_ref().ok_or(FailureClass::ProtocolFault)?;
            if review.state == octacity_delivery_protocol::ReviewState::Closed {
              return Err(FailureClass::Conflict.into());
            }
            if observation.metadata_matches || review.state == octacity_delivery_protocol::ReviewState::MergedExternally
            {
              return Ok(Outcome::Observed(Box::new(observation.receipt.clone())));
            }
            phase = Some(PublicationPhase::UpdatePullRequest);
            attempted_pr_write = true;
            api.repair_review(intent, &review.identity).await?;
            if execution.separate_write_ack {
              return Ok(write_accepted(&intent.delivery_id, Some(review.identity.clone())));
            }
            let repaired = api
              .inspect(intent, None, &mut phase)
              .await?
              .ok_or(FailureClass::Conflict)?;
            let confirmed = repaired.receipt.review.as_ref().ok_or(FailureClass::Transient)?;
            if confirmed.identity != review.identity
              || confirmed.state == octacity_delivery_protocol::ReviewState::Closed
            {
              return Err(FailureClass::Conflict.into());
            }
            if !repaired.metadata_matches {
              return Err(FailureClass::Transient.into());
            }
            return Ok(Outcome::Observed(Box::new(repaired.receipt)));
          }
          if observed.is_none() {
            phase = Some(PublicationPhase::PushBranch);
            candidate.publish_branch(intent).await?;
          }
          let observed = api
            .inspect(intent, None, &mut phase)
            .await?
            .ok_or(FailureClass::Conflict)?;
          if observed.receipt.review.is_none() {
            phase = Some(PublicationPhase::CreatePullRequest);
            attempted_pr_write = true;
            let number = api.create_review(intent).await?;
            if execution.separate_write_ack {
              accepted_creation = Some(intent.delivery_id.as_str());
              let number = tokio::time::timeout(PUBLICATION_NUMBER_READ_TIMEOUT, number)
                .await
                .ok()
                .flatten();
              return Ok(write_accepted(&intent.delivery_id, number));
            }
          }
          let receipt = api
            .inspect(intent, None, &mut phase)
            .await?
            .ok_or(FailureClass::Conflict)?
            .receipt;
          if receipt.review.is_none() {
            // The branch is confirmed, but the list has yet to confirm the PR.
            // Let the caller read back the same intent after the write.
            return Err(FailureClass::Transient.into());
          }
          Ok(Outcome::Observed(Box::new(receipt)))
        }
        Command::UpdateReviewBranch(intent) => {
          let (number, repository_id) = self.review_scope(repository, intent)?;
          let candidate = candidate::Candidate::prepare(
            &self.config,
            &credential,
            &repository.remote,
            intent.into(),
            &cancellation,
            &mut phase,
            transport_timeout,
          )
          .await?;
          phase = Some(PublicationPhase::ReadPullRequest);
          if let Err(failure) = api.require_open_review(intent, number, repository_id).await {
            return Ok(Outcome::Failure(failure));
          }
          // A revoked or replaced local grant cannot authorize a push that
          // was prepared with the previous token. GitHub enforces current
          // remote permissions when receiving the ref update.
          self.require_current_delivery_grant(access, &credential)?;
          phase = Some(PublicationPhase::PushBranch);
          candidate.update_branch(intent).await?;
          Ok(Outcome::ReviewBranchUpdated(Box::new(
            ReviewBranchUpdateReceipt::acknowledged(intent),
          )))
        }
        Command::ObserveReviewBranch(intent) => {
          let (number, repository_id) = self.review_scope(repository, intent)?;
          Ok(match api.observe_review_branch(intent, number, repository_id).await {
            Ok(Some(observation)) => Outcome::ReviewBranchObserved(Box::new(observation)),
            Ok(None) => Outcome::Absent,
            Err(failure) => Outcome::Failure(failure),
          })
        }
        Command::ObserveReviewBranchSummary(intent) => {
          let (number, repository_id) = self.review_scope(repository, &intent.update)?;
          Ok(match api.observe_review_summary(intent, number, repository_id).await {
            Ok(observation) => Outcome::ReviewBranchObserved(Box::new(observation)),
            Err(failure) => Outcome::Failure(failure),
          })
        }
        Command::ObserveReviewBranchUpdate(intent) | Command::ReconcileReviewBranchSummary(intent) => {
          let (number, repository_id) = self.review_scope(repository, &intent.update)?;
          let writer = matches!(request.command, Command::ReconcileReviewBranchSummary(_))
            .then_some(|| self.require_current_delivery_grant(access, &credential));
          match api.reconcile_review_branch(intent, number, repository_id, writer).await {
            Ok(Some(observation)) => Ok(Outcome::ReviewBranchObserved(Box::new(observation))),
            Ok(None) if writer.is_none() => Ok(Outcome::Absent),
            Ok(None) => Err(FailureClass::Conflict.into()),
            Err(failure) => Ok(Outcome::Failure(failure)),
          }
        }
        Command::Cancel { .. } => Err(FailureClass::Unsupported.into()),
      }
    };
    let result = tokio::select! {
      biased;
      _ = cancellation.cancelled() => None,
      result = operation => Some(result),
    };
    let mut outcome = result
      .unwrap_or_else(|| {
        if let Some(delivery_id) = accepted_creation {
          return Ok(write_accepted(delivery_id, None));
        }
        Err(
          phase
            .filter(|_| execution.report_interruption)
            .map_or(FailureClass::Cancelled, FailureClass::Timeout)
            .into(),
        )
      })
      .unwrap_or_else(Outcome::Failure);
    if let Outcome::Failure(failure) = &mut outcome {
      if !execution.recovery_details
        && failure
          .retry_after_millis
          .is_some_and(|delay| delay > MAX_LEGACY_DELIVERY_RETRY_MILLIS)
      {
        // The legacy peer cannot safely represent this wait. It must not retry early.
        *failure = FailureClass::Permanent.into();
      } else if (execution.recovery_details || execution.separate_write_ack)
        && matches!(request.command, Command::Publish(_))
        // The last phase can be a read after a write when the host wants a complete receipt.
        && !attempted_pr_write
      {
        failure.class = match failure.class {
          FailureClass::Transient => FailureClass::BeforeWriteTransient,
          FailureClass::Timeout(phase) if execution.recovery_details => FailureClass::BeforeWriteTimeout(phase),
          other => other,
        };
      }
    }
    outcome
  }

  fn review_scope(
    &self,
    repository: &config::Repository,
    intent: &octacity_delivery_protocol::ReviewBranchUpdateIntent,
  ) -> Result<(u64, u64), FailureClass> {
    if !api::object_id(&intent.expected_head) {
      return Err(FailureClass::InvalidRequest);
    }
    let number = native_id(&intent.review_identity).ok_or(FailureClass::InvalidRequest)?;
    let repository_id = native_id(&intent.native_repository_id).ok_or(FailureClass::InvalidRequest)?;
    self
      .review_repository_url(repository)
      .map_err(|_| FailureClass::Permanent)?;
    Ok((number, repository_id))
  }

  fn require_current_delivery_grant(
    &self,
    access: &octacity_delivery_protocol::RepositoryAccess,
    credential: &config::Credential,
  ) -> Result<(), FailureClass> {
    let current = self
      .config
      .delivery_credential(access)
      .map_err(|_| FailureClass::Permanent)?;
    if current.token != credential.token {
      return Err(FailureClass::Permanent);
    }
    Ok(())
  }
}
fn native_id(value: &str) -> Option<u64> {
  let id = value.parse::<u64>().ok()?;
  (id > 0 && id.to_string() == value).then_some(id)
}
fn write_accepted(delivery_id: &str, review_identity: Option<String>) -> Outcome {
  Outcome::WriteAccepted {
    delivery_id: delivery_id.to_owned(),
    review_identity,
  }
}
fn failure(class: FailureClass) -> Outcome {
  Outcome::Failure(Failure {
    class,
    retry_after_millis: None,
  })
}

#[cfg(all(test, unix))]
mod tests;
