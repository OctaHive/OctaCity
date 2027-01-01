//! Trusted configured publication bridge to the provider-neutral process host.

pub(in crate::runtime) mod delivery_material;
#[cfg(all(test, unix))]
pub(in crate::runtime) mod delivery_material_tests;
#[cfg(test)]
pub(in crate::runtime) mod delivery_tests;
pub(in crate::runtime) mod factory_delivery_file;

use octacity_delivery_protocol::{
  ArtifactInput, Command, CredentialClass, CredentialHandle, DELIVERY_PROTOCOL_VERSION, DeliveryIntent,
  DeliveryReceipt, FailureClass, Outcome, PUBLICATION_CONFIRMATION_PROTOCOL_VERSION,
  REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION, REVIEW_SUMMARY_PROTOCOL_VERSION, RepositoryAccess, Request,
  ReviewBranchObservation, ReviewBranchReconciliation, ReviewBranchUpdateIntent, ReviewMetadata, ReviewState,
  ReviewSummaryStatus, TargetPolicy,
};
use octacity_server_adapter_host::{ProcessDispatchGate, ProcessFrameDispatch};
use octacity_server_application::{
  ApplicationError, FactoryCandidatePublication, FactoryCandidatePublicationRequest, FactoryCandidatePublisher,
  FactoryExecutionClock, FactoryPublicationRejection, FactoryReviewSummaryObservation, FactoryReviewUpdateAdmission,
};
use octacity_server_delivery::{
  DeliveryAdapterRegistry, HostError, HostFailureClass, OperationBudget, delivery_time_budget,
};
use octacity_server_domain::{ProjectId, RepositoryId, Timestamp};
use octacity_server_factory::*;
use octacity_server_store::{FactoryActionRecovery, FactoryOutboxFailure};
use std::{
  collections::BTreeMap,
  sync::{Arc, Mutex},
  time::Duration,
};
use tokio_util::sync::CancellationToken;

/// Reusable operator-owned branch policy; exact references are frozen per operation.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryDeliveryTargetPolicy {
  /// Operator-selected base reference, unchanged across replay.
  pub base_reference: String,
  /// Prefix for candidate references; the stable operation digest is appended.
  /// No Flow or node name participates in materialization.
  pub candidate_reference_prefix: String,
}
impl FactoryDeliveryTargetPolicy {
  fn materialize(&self, operation_id: FactoryDigest) -> TargetPolicy {
    TargetPolicy {
      base_reference: self.base_reference.clone(),
      candidate_reference: format!("{}{}", self.candidate_reference_prefix, operation_id),
    }
  }
}
/// Operator-owned provider policy. This draft has no Debug implementation:
/// locators and protected credential handles are confined to the trusted host.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryDeliveryPolicyDraft {
  /// Exact installed provider plugin, not a Flow or node identity.
  pub plugin: ImmutableReference,
  /// Verified immutable provider configuration excluding token rotation.
  pub configuration_digest: FactoryDigest,
  /// Admitted Project scope.
  pub project_id: ProjectId,
  /// Admitted Repository scope.
  pub repository_id: RepositoryId,
  /// Provider-owned repository selection.
  pub repository_locator: String,
  /// Required frozen secret-delivery ceiling.
  pub credential_profile: FactoryKey,
  /// Opaque installed handle; the server never resolves the token.
  pub credential_handle: String,
  /// Provider profile's declared exact network hosts.
  #[serde(serialize_with = "serialize_hosts", deserialize_with = "deserialize_hosts")]
  pub network_hosts: Vec<NetworkHost>,
  /// Reusable operator-selected branch strategy.
  pub target: FactoryDeliveryTargetPolicy,
  /// Bounded operator-selected review metadata.
  pub review: ReviewMetadata,
}
fn serialize_hosts<S: serde::Serializer>(hosts: &[NetworkHost], serializer: S) -> Result<S::Ok, S::Error> {
  serde::Serialize::serialize(&hosts.iter().map(NetworkHost::as_str).collect::<Vec<_>>(), serializer)
}
fn deserialize_hosts<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<NetworkHost>, D::Error> {
  use serde::Deserialize as _;
  Vec::<String>::deserialize(deserializer)?
    .into_iter()
    .map(|host| NetworkHost::new(host).map_err(|_| serde::de::Error::custom("invalid Delivery host")))
    .collect()
}
/// Immutable, scope-bound provider policy selected by action parameters.
pub struct FactoryDeliveryPolicy {
  reference: ImmutableReference,
  draft: FactoryDeliveryPolicyDraft,
  review_links: Option<Box<ReviewLinkResolver>>,
}
type ReviewLinkResolver = dyn Fn(&str) -> Result<url::Url, ApplicationError> + Send + Sync;
impl FactoryDeliveryPolicy {
  /// Freezes the complete operator profile under a content-derived identity.
  pub fn new(
    identity: FactoryKey,
    version: FactoryKey,
    mut draft: FactoryDeliveryPolicyDraft,
  ) -> Result<Self, ApplicationError> {
    if draft.network_hosts.is_empty()
      || draft.network_hosts.len() > 256
      || draft.repository_locator.is_empty()
      || draft.repository_locator.len() > 1024
      || draft.credential_handle.is_empty()
      || draft.credential_handle.len() > 1024
      || draft.repository_locator.chars().any(char::is_control)
      || draft.credential_handle.chars().any(char::is_control)
      || draft.target.base_reference.is_empty()
      || draft.target.base_reference.len() > 1024
      || draft.target.base_reference.chars().any(char::is_control)
      || draft.target.candidate_reference_prefix.is_empty()
      || draft.target.candidate_reference_prefix.len() > 1024 - 64
      || draft.target.candidate_reference_prefix.chars().any(char::is_control)
    {
      return Err(ApplicationError::invalid());
    }
    draft.network_hosts.sort();
    draft.network_hosts.dedup();
    let bytes = serde_json::to_vec(&draft).map_err(|_| ApplicationError::invalid())?;
    let reference = ImmutableReference::new(
      identity,
      version,
      FactoryDigest::sha256("octacity.factory.delivery-policy.v1", &[&bytes]),
    );
    Ok(Self {
      reference,
      draft,
      review_links: None,
    })
  }
  fn required_permissions(
    &self,
    action: Option<&ImmutableReference>,
  ) -> Result<FactoryPermissionSet, ApplicationError> {
    let draft = &self.draft;
    FactoryPermissionSet::try_new(FactoryPermissionDraft {
      plugins: std::iter::once(&draft.plugin)
        .chain(action.filter(|action| *action != &draft.plugin))
        .cloned()
        .collect(),
      secret_profiles: vec![draft.credential_profile.clone()],
      network_hosts: draft.network_hosts.clone(),
      ..Default::default()
    })
    .map_err(|_| ApplicationError::invalid())
  }

  /// Exact content identity to publish in the action's configured target.
  pub fn reference(&self) -> &ImmutableReference {
    &self.reference
  }
}
/// Protected retained inputs; no server-side or model-side forge token.
pub struct FactoryDeliveryInputs {
  /// Exact authorized capture bundle handle and integrity metadata.
  pub bundle: ArtifactInput,
  /// Exact authorized manifest handle and integrity metadata.
  pub manifest: ArtifactInput,
}
pub(super) fn delivery_artifact_input(
  operation: FactoryDigest,
  role: &str,
  artifact: &FactoryArtifactReference,
) -> ArtifactInput {
  ArtifactInput {
    handle: format!("factory.delivery:{operation}:{role}"),
    sha256: artifact.content_digest().to_string(),
    size_bytes: artifact.encoded_size(),
  }
}
/// Deployment materializer for already-authorized immutable capture artifacts.
/// Implementations verify Artifact ownership and bytes before staging them in
/// the provider's private input directory under the supplied hashed handles.
#[async_trait::async_trait]
pub trait FactoryDeliveryMaterializer: Send + Sync {
  /// Stages only the exact selected artifacts, never source-provided paths or tokens.
  /// A proof rejection reports its explicit reason. A local preparation failure carries pre-write evidence.
  async fn stage(
    &self,
    request: &FactoryCandidatePublicationRequest,
    inputs: &FactoryDeliveryInputs,
  ) -> Result<(), ApplicationError>;
}
/// Trusted publication capability backed by the common Delivery process host.
///
/// A custom Factory installer can pass the actual worker interval from its runtime resources:
///
/// ```
/// use octacity_server::{FactoryRuntimeResources, HostedFactoryCandidatePublisher};
///
/// fn configure_delivery(
///   publisher: HostedFactoryCandidatePublisher,
///   resources: &FactoryRuntimeResources,
/// ) -> HostedFactoryCandidatePublisher {
///   publisher.with_factory_poll_interval(resources.reconciliation_poll_interval)
/// }
/// ```
pub struct HostedFactoryCandidatePublisher {
  registry: Arc<DeliveryAdapterRegistry>,
  policies: BTreeMap<ImmutableReference, FactoryDeliveryPolicy>,
  material: Arc<dyn FactoryDeliveryMaterializer>,
  clock: Arc<dyn FactoryExecutionClock>,
  timeout: Duration,
  grace: Duration,
  poll_interval: Duration,
  cancellation: CancellationToken,
  active: Mutex<BTreeMap<FactoryDigest, (CancellationToken, u32)>>,
}
#[derive(Clone, Copy, Eq, PartialEq)]
enum DeliveryEffect<'a> {
  Observe,
  ConfirmWrite(Option<&'a FactorySafeText>),
  ObserveSummary,
  Publish,
  Summarize,
}

struct ReviewUpdateDispatch<'a> {
  admission: FactoryReviewUpdateAdmission<'a>,
  clock: &'a dyn FactoryExecutionClock,
}

impl ProcessDispatchGate for ReviewUpdateDispatch<'_> {
  fn dispatch<'a>(&'a self, write: ProcessFrameDispatch<'a>) -> ProcessFrameDispatch<'a> {
    Box::pin(async move {
      let authorization_error = |error| HostError::DispatchAuthorization(Box::new(error));
      let now = self.clock.now().map_err(authorization_error)?;
      self.admission.dispatch(now, write).await.map_err(authorization_error)?
    })
  }
}
impl HostedFactoryCandidatePublisher {
  /// Installs exact policies and protected materialization without resolving credentials.
  pub fn new(
    registry: Arc<DeliveryAdapterRegistry>,
    policies: Vec<FactoryDeliveryPolicy>,
    material: Arc<dyn FactoryDeliveryMaterializer>,
    clock: Arc<dyn FactoryExecutionClock>,
    timeout: Duration,
    grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Self, ApplicationError> {
    if policies.is_empty() || policies.len() > 256 || timeout.is_zero() || grace.is_zero() {
      return Err(ApplicationError::invalid());
    }
    let mut selected = BTreeMap::new();
    for policy in policies {
      if selected.insert(policy.reference.clone(), policy).is_some() {
        return Err(ApplicationError::invalid());
      }
    }
    Ok(Self {
      registry,
      policies: selected,
      material,
      clock,
      timeout,
      grace,
      poll_interval: Duration::ZERO,
      cancellation,
      active: Mutex::new(BTreeMap::new()),
    })
  }
  /// Reserves the configured delay before the Factory worker can confirm an accepted write.
  #[must_use]
  pub fn with_factory_poll_interval(mut self, poll_interval: Duration) -> Self {
    self.poll_interval = poll_interval;
    self
  }
  fn active_operation(&self, id: FactoryDigest) -> Result<ActiveDelivery<'_>, ApplicationError> {
    let mut active = self.active.lock().map_err(|_| ApplicationError::unavailable())?;
    let (token, count) = active.entry(id).or_insert_with(|| (self.cancellation.child_token(), 0));
    *count = count.checked_add(1).ok_or_else(ApplicationError::invalid)?;
    Ok(ActiveDelivery {
      id,
      token: token.clone(),
      active: &self.active,
    })
  }
  fn authorize(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<&FactoryDeliveryPolicy, ApplicationError> {
    let policy = self
      .policies
      .get(&request.target)
      .ok_or_else(ApplicationError::invalid)?;
    let draft = &policy.draft;
    if request.candidate.exact().project_id() != draft.project_id
      || request.candidate.exact().repository_id() != draft.repository_id
      || !policy
        .required_permissions(None)?
        .is_no_broader_than(&request.permissions)
    {
      return Err(ApplicationError::invalid());
    }
    Ok(policy)
  }
  fn command(
    request: &FactoryCandidatePublicationRequest,
    policy: &FactoryDeliveryPolicy,
    inputs: &FactoryDeliveryInputs,
    effect: DeliveryEffect<'_>,
    protocol_version: u16,
  ) -> Result<Command, ApplicationError> {
    let draft = &policy.draft;
    let repository = RepositoryAccess {
      repository_id: draft.repository_id.to_string(),
      repository_locator: draft.repository_locator.clone(),
      credential: CredentialHandle {
        class: CredentialClass::DeliveryWrite,
        handle: draft.credential_handle.clone(),
      },
    };
    let base_revision = request.candidate.exact().base_revision().to_string();
    let candidate_revision = request.candidate.candidate_revision().to_string();
    let configuration_digest = draft.configuration_digest.to_string();
    let network_hosts = draft
      .network_hosts
      .iter()
      .map(|host| host.as_str().to_owned())
      .collect();
    if let Some(update) = &request.rework {
      let suffix = update
        .branch
        .as_str()
        .strip_prefix(&draft.target.candidate_reference_prefix)
        .and_then(|suffix| suffix.parse::<FactoryDigest>().ok())
        .ok_or_else(ApplicationError::invalid)?;
      let branch_update = ReviewBranchUpdateIntent {
        delivery_id: update.update_id.to_string(),
        publication_id: update.publication.to_string(),
        repository,
        native_repository_id: update.repository.as_str().to_owned(),
        review_identity: update.review.as_str().to_owned(),
        base_revision,
        expected_head: update.head.to_string(),
        candidate_revision,
        decision_digest: update.decision.to_string(),
        verification_digest: update.verification.to_string(),
        configuration_digest,
        network_hosts,
        target: draft.target.materialize(suffix),
        bundle: inputs.bundle.clone(),
        manifest: inputs.manifest.clone(),
      };
      if effect == DeliveryEffect::Publish {
        return Ok(Command::UpdateReviewBranch(branch_update));
      }
      if effect == DeliveryEffect::Observe && protocol_version == REVIEW_SUMMARY_PROTOCOL_VERSION {
        return Ok(Command::ObserveReviewBranch(branch_update));
      }
      let summary = request
        .review_metadata
        .as_ref()
        .and_then(|metadata| metadata.summary_with_verification(ReviewMetadata::MAX_SUMMARY_BYTES))
        .ok_or_else(ApplicationError::invalid)?;
      let reconciliation = ReviewBranchReconciliation {
        update: branch_update,
        summary,
      };
      return Ok(if effect == DeliveryEffect::Summarize {
        Command::ReconcileReviewBranchSummary(reconciliation)
      } else if protocol_version == REVIEW_SUMMARY_PROTOCOL_VERSION {
        Command::ObserveReviewBranchSummary(reconciliation)
      } else {
        Command::ObserveReviewBranchUpdate(reconciliation)
      });
    }
    let review = request.review_metadata.as_ref().map_or_else(
      || draft.review.clone(),
      |metadata| ReviewMetadata {
        title: metadata.title().to_owned(),
        summary: metadata
          .summary_with_verification(ReviewMetadata::MAX_SUMMARY_BYTES)
          .unwrap_or_else(|| metadata.summary().to_owned()),
        draft: draft.review.draft,
      },
    );
    review
      .validate()
      .map_err(|_| ApplicationError::PublicationRejected(FactoryPublicationRejection::InvalidReviewMetadata))?;
    let intent = DeliveryIntent {
      delivery_id: request.operation_id.to_string(),
      repository,
      base_revision,
      candidate_revision,
      // Delivery v1 calls the retained manifest SHA changeset_digest.
      changeset_digest: request.manifest.content_digest().to_string(),
      decision_digest: request.accepted_input_digest.to_string(),
      configuration_digest,
      network_hosts,
      target: draft.target.materialize(request.operation_id),
      bundle: inputs.bundle.clone(),
      manifest: inputs.manifest.clone(),
      review,
    };
    match effect {
      DeliveryEffect::ConfirmWrite(Some(review_identity))
        if protocol_version == PUBLICATION_CONFIRMATION_PROTOCOL_VERSION =>
      {
        Ok(Command::ConfirmPublication {
          intent,
          review_identity: review_identity.as_str().to_owned(),
        })
      }
      DeliveryEffect::Observe | DeliveryEffect::ConfirmWrite(_) => Ok(Command::Observe(intent)),
      DeliveryEffect::Publish => Ok(Command::Publish(intent)),
      DeliveryEffect::ObserveSummary | DeliveryEffect::Summarize => Err(ApplicationError::invalid()),
    }
  }
  async fn execute(
    &self,
    request: &FactoryCandidatePublicationRequest,
    effect: DeliveryEffect<'_>,
    rework_dispatch: Option<&dyn ProcessDispatchGate>,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    if (effect == DeliveryEffect::Publish && request.rework.is_some()) != rework_dispatch.is_some() {
      return Err(ApplicationError::invalid());
    }
    let publish = matches!(effect, DeliveryEffect::Publish | DeliveryEffect::Summarize);
    let initial_publish = effect == DeliveryEffect::Publish && request.rework.is_none();
    let before_write_timeout = |phase| {
      ApplicationError::PublicationBeforeWrite(Box::new(FlowResultRejection::PublicationTimedOut { phase }.into()))
    };
    let elapsed_error = || {
      if matches!(effect, DeliveryEffect::ObserveSummary | DeliveryEffect::Summarize) {
        ApplicationError::unavailable()
      } else {
        ApplicationError::invalid()
      }
    };
    let policy = self.authorize(request)?;
    let now = self.clock.now()?;
    if now < request.started_at {
      return Err(ApplicationError::invalid());
    }
    let attempt_end = request.attempt_deadline()?;
    let lease_end = request.authority_expires_at;
    let run_end = attempt_end.min(lease_end);
    if now >= run_end {
      return Err(if initial_publish {
        before_write_timeout(FactoryPublicationPhase::Adapter)
      } else {
        elapsed_error()
      });
    }
    let effect_end = if publish && let Some(cutoff) = request.publish_until {
      if now >= cutoff {
        return Err(ApplicationError::PublicationRejected(
          FactoryPublicationRejection::ValidationExpired,
        ));
      }
      lease_end.min(cutoff)
    } else {
      lease_end
    };
    let dispatch_end = run_end.min(effect_end);
    let remaining =
      |until: Timestamp, from: Timestamp| Duration::from_millis((until.unix_millis() - from.unix_millis()) as u64);
    let adapter = self
      .registry
      .resolve(
        policy.draft.plugin.identity().as_str(),
        &policy.draft.plugin.digest().to_string(),
      )
      .map_err(|_| ApplicationError::invalid())?;
    if adapter.manifest.capabilities.configuration_digest != policy.draft.configuration_digest.to_string() {
      return Err(ApplicationError::invalid());
    }
    let legacy_publication = request.rework.is_none() && !adapter.manifest.capabilities.write_acknowledgment;
    let reserve_confirmation = initial_publish && !legacy_publication;
    // The next pass has a new lease. Reserve its poll delay against the attempt,
    // while dispatch and settlement still have to fit the current lease.
    let settlement_remaining = |from: Timestamp| {
      let lease = remaining(lease_end, from);
      if reserve_confirmation {
        lease.min(remaining(attempt_end, from).saturating_sub(self.poll_interval))
      } else {
        lease
      }
    };
    let review_links = if request.require_review_url {
      Some(policy.review_links.as_deref().ok_or_else(ApplicationError::invalid)?)
    } else {
      None
    };
    let inputs = FactoryDeliveryInputs {
      bundle: delivery_artifact_input(request.operation_id, "bundle", &request.bundle),
      manifest: delivery_artifact_input(request.operation_id, "manifest", &request.manifest),
    };
    let protocol_version = if request.rework.is_none() {
      if matches!(effect, DeliveryEffect::ConfirmWrite(Some(_)))
        && (adapter.manifest.protocol.min..=adapter.manifest.protocol.max)
          .contains(&PUBLICATION_CONFIRMATION_PROTOCOL_VERSION)
      {
        PUBLICATION_CONFIRMATION_PROTOCOL_VERSION
      } else {
        DELIVERY_PROTOCOL_VERSION
      }
    } else if (adapter.manifest.protocol.min..=adapter.manifest.protocol.max).contains(&REVIEW_SUMMARY_PROTOCOL_VERSION)
    {
      REVIEW_SUMMARY_PROTOCOL_VERSION
    } else {
      REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION
    };
    let wire = Request {
      protocol_version,
      request_id: request.operation_id.to_string(),
      command: Self::command(request, policy, &inputs, effect, protocol_version)?,
    };
    wire.validate().map_err(|_| ApplicationError::invalid())?;
    let active = self.active_operation(request.operation_id)?;
    if effect == DeliveryEffect::Publish {
      let settlement = settlement_remaining(now).min(remaining(request.deadline, now));
      if settlement.is_zero() {
        return Err(before_write_timeout(FactoryPublicationPhase::ConfirmationWindow));
      }
      let until_dispatch = remaining(dispatch_end, now);
      let stage_timeout = if reserve_confirmation {
        delivery_time_budget(
          self.timeout.min(until_dispatch),
          self.grace,
          remaining(effect_end, now),
          settlement,
        )
        .0
      } else {
        // Preparation may use the manual step window. Only ownership needs time to settle a no-write result.
        let lease = remaining(lease_end, now);
        let settlement_grace = self.grace.min(lease / 3);
        self.timeout.min(until_dispatch.min(lease - settlement_grace))
      };
      let stage_deadline = tokio::time::Instant::now() + stage_timeout;
      let staged = tokio::select! {
        biased;
        _=active.token.cancelled()=>Err(ApplicationError::unavailable()),
        staged = tokio::time::timeout_at(stage_deadline, self.material.stage(request, &inputs)) => {
          match staged {
            Ok(result) if tokio::time::Instant::now() < stage_deadline => result,
            _ if initial_publish => {
              let rejection = FlowResultRejection::PublicationTimedOut { phase: FactoryPublicationPhase::PrepareCandidate };
              Err(ApplicationError::PublicationBeforeWrite(Box::new(rejection.into())))
            }
            _ => Err(ApplicationError::unavailable()),
          }
        }
      };
      match staged {
        Err(ApplicationError::PublicationRejected(reason)) if initial_publish => {
          return Err(ApplicationError::PublicationBeforeWriteRejected(reason));
        }
        Err(ApplicationError::PublicationBeforeWrite(recovery)) if !initial_publish => {
          return Err(ApplicationError::PublicationRecovery(recovery));
        }
        Err(
          ApplicationError::InvalidInput
          | ApplicationError::Store(
            octacity_server_store::StoreError::Unavailable | octacity_server_store::StoreError::NotFound { .. },
          ),
        ) if initial_publish => {
          return Err(ApplicationError::PublicationBeforeWrite(Box::new(
            FlowResultRejection::PublicationUnconfirmed.into(),
          )));
        }
        result => result?,
      }
    }
    let budget_started = tokio::time::Instant::now();
    let end = self.clock.now()?;
    if end >= dispatch_end {
      if publish && end < run_end {
        return Err(ApplicationError::PublicationRejected(
          FactoryPublicationRejection::ValidationExpired,
        ));
      }
      return Err(if initial_publish {
        before_write_timeout(FactoryPublicationPhase::Adapter)
      } else {
        elapsed_error()
      });
    }
    let settlement = settlement_remaining(end);
    if settlement.is_zero() {
      return Err(before_write_timeout(FactoryPublicationPhase::ConfirmationWindow));
    }
    let budget = if legacy_publication {
      let authority = remaining(dispatch_end, end);
      let cutoff = budget_started
        .checked_add(authority)
        .ok_or_else(ApplicationError::invalid)?;
      OperationBudget::new(self.timeout.min(authority), self.grace).map(|budget| budget.with_execution_cutoff(cutoff))
    } else {
      let (timeout, grace) = delivery_time_budget(
        self.timeout.min(remaining(run_end, end)),
        self.grace,
        remaining(effect_end, end),
        settlement,
      );
      OperationBudget::new(timeout, grace)
    }
    .map_err(|_| ApplicationError::invalid())?;
    let outcome = adapter
      .execute_with_budget(wire, budget, active.token.clone(), rework_dispatch)
      .await
      .map_err(|error| {
        let error = match error {
          HostError::DispatchAuthorization(source) => {
            return source
              .downcast::<ApplicationError>()
              .map(|error| *error)
              .unwrap_or_else(|_| ApplicationError::unavailable());
          }
          HostError::BeforeDispatch(cause) if initial_publish => {
            return if matches!(*cause, HostError::TimedOut { .. }) {
              before_write_timeout(FactoryPublicationPhase::Adapter)
            } else {
              ApplicationError::PublicationBeforeWrite(Box::new(FlowResultRejection::PublicationUnconfirmed.into()))
            };
          }
          HostError::BeforeDispatch(cause) => *cause,
          other => other,
        };
        match error {
          HostError::TimedOut { .. } if request.rework.is_none() => {
            ApplicationError::PublicationTimedOut(octacity_server_factory::FactoryPublicationPhase::Adapter)
          }
          error => match error.class() {
            HostFailureClass::Transient | HostFailureClass::Cancelled => ApplicationError::unavailable(),
            _ => ApplicationError::invalid(),
          },
        }
      })?;
    let response_usage = || {
      let observed_at = self.clock.now()?;
      if observed_at < request.started_at {
        return Err(ApplicationError::invalid());
      }
      if observed_at >= run_end {
        return Err(elapsed_error());
      }
      Ok(BudgetUsage {
        elapsed_millis: (observed_at.unix_millis() - request.started_at.unix_millis()) as u64,
        ..Default::default()
      })
    };
    match outcome {
      Outcome::Absent if !publish => Ok(None),
      Outcome::RepairRequired(receipt) if !publish => {
        // Confirmation needs the existing PR identity and candidate, even when its metadata has changed.
        let read_back = matches!(effect, DeliveryEffect::ConfirmWrite(_))
          || match request.publish_until {
            Some(cutoff) => self.clock.now()? >= cutoff,
            None => false,
          };
        if read_back {
          return self
            .publication(request, review_links, *receipt, response_usage()?)
            .map(Some);
        }
        Ok(None)
      }
      Outcome::Observed(receipt) if receipt.review.is_some() => self
        .publication(request, review_links, *receipt, response_usage()?)
        .map(Some),
      // A partially published branch is repairable by the adapter's original identity.
      Outcome::Observed(_) if !publish => Ok(None),
      Outcome::WriteAccepted { review_identity, .. } => Err(ApplicationError::PublicationWriteAccepted(
        review_identity
          .map(octacity_server_factory::FactorySafeText::new)
          .transpose()
          .map_err(|_| ApplicationError::invalid())?,
      )),
      Outcome::ReviewBranchUpdated(receipt) => self
        .update_publication(
          request,
          review_links,
          ReviewBranchObservation {
            receipt: *receipt,
            state: ReviewState::Open,
            summary_confirmed: false,
            summary_status: None,
          },
          response_usage()?,
        )
        .map(Some),
      Outcome::ReviewBranchObserved(observation) => self
        .update_publication(request, review_links, *observation, response_usage()?)
        .map(Some),
      Outcome::Failure(failure)
        if matches!(
          failure.class,
          FailureClass::BeforeWriteTransient | FailureClass::BeforeWriteTimeout(_)
        ) =>
      {
        let retry_at = failure
          .retry_after_millis
          .map(|delay| self.provider_retry_at(delay))
          .transpose()?;
        let rejection = match failure.class {
          FailureClass::BeforeWriteTimeout(phase) => FlowResultRejection::PublicationTimedOut {
            phase: publication_phase(phase),
          },
          _ => FlowResultRejection::PublicationUnconfirmed,
        };
        Err(ApplicationError::PublicationBeforeWrite(Box::new(
          FactoryActionRecovery {
            retry_at,
            ..rejection.into()
          },
        )))
      }
      Outcome::Failure(failure)
        if failure.class == FailureClass::Transient
          && let Some(delay) = failure.retry_after_millis =>
      {
        Err(ApplicationError::PublicationDeferred(self.provider_retry_at(delay)?))
      }
      Outcome::Failure(failure) => Err(match failure.class {
        FailureClass::Timeout(phase) => {
          let phase = publication_phase(phase);
          tracing::warn!(operation_id = %request.operation_id, ?phase, "Delivery publication operation timed out");
          ApplicationError::PublicationTimedOut(phase)
        }
        FailureClass::Transient | FailureClass::Cancelled => ApplicationError::unavailable(),
        FailureClass::Conflict => ApplicationError::PreconditionFailed,
        FailureClass::Permanent | FailureClass::Unsupported => {
          ApplicationError::PublicationRejected(FactoryPublicationRejection::ProviderRejected)
        }
        _ => ApplicationError::invalid(),
      }),
      _ => Err(ApplicationError::invalid()),
    }
  }

  fn provider_retry_at(&self, delay: u64) -> Result<Timestamp, ApplicationError> {
    let now = self.clock.now()?.unix_millis();
    let delay = delay.min((octacity_server_domain::MAX_TIMESTAMP_MILLIS - now) as u64) as i64;
    Timestamp::from_unix_millis(now + delay).map_err(|_| ApplicationError::invalid())
  }

  fn publication(
    &self,
    request: &FactoryCandidatePublicationRequest,
    review_links: Option<&ReviewLinkResolver>,
    receipt: DeliveryReceipt,
    mut usage: BudgetUsage,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    let bytes = serde_json::to_vec(&receipt).map_err(|_| ApplicationError::invalid())?;
    usage.output_bytes = bytes.len() as u64;
    let review = receipt.review.ok_or_else(ApplicationError::invalid)?;
    let state = match review.state {
      ReviewState::Open => octacity_server_application::FactoryReviewState::Open,
      ReviewState::MergedExternally => octacity_server_application::FactoryReviewState::MergedExternally,
      ReviewState::Closed => return Err(ApplicationError::PreconditionFailed),
    };
    let facts = octacity_server_application::FactoryPublicationFacts::new(
      receipt.branch_reference,
      octacity_server_domain::ImmutableRevision::new(receipt.remote_head).map_err(|_| ApplicationError::invalid())?,
      review.identity.clone(),
      state,
    )?;
    self.record_publication(
      request,
      review_links,
      &review.identity,
      facts,
      FactoryDigest::sha256("octacity.factory.delivery-receipt.v1", &[&bytes]),
      usage,
    )
  }

  fn update_publication(
    &self,
    request: &FactoryCandidatePublicationRequest,
    review_links: Option<&ReviewLinkResolver>,
    observation: ReviewBranchObservation,
    mut usage: BudgetUsage,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    let bytes = serde_json::to_vec(&observation.receipt).map_err(|_| ApplicationError::invalid())?;
    usage.output_bytes = serde_json::to_vec(&observation)
      .map_err(|_| ApplicationError::invalid())?
      .len() as u64;
    let receipt = observation.receipt;
    let state = match observation.state {
      ReviewState::Open => octacity_server_application::FactoryReviewState::Open,
      ReviewState::MergedExternally => octacity_server_application::FactoryReviewState::MergedExternally,
      ReviewState::Closed => octacity_server_application::FactoryReviewState::Closed,
    };
    let facts = octacity_server_application::FactoryPublicationFacts::new(
      receipt.target.candidate_reference,
      octacity_server_domain::ImmutableRevision::new(receipt.remote_head).map_err(|_| ApplicationError::invalid())?,
      receipt.review_identity.clone(),
      state,
    )?
    .with_summary_observation(match observation.summary_status {
      Some(ReviewSummaryStatus::Confirmed) => FactoryReviewSummaryObservation::Confirmed,
      Some(ReviewSummaryStatus::Missing) => FactoryReviewSummaryObservation::Missing,
      Some(ReviewSummaryStatus::Unavailable) => FactoryReviewSummaryObservation::Pending,
      Some(ReviewSummaryStatus::Conflict) => FactoryReviewSummaryObservation::Rejected(FactoryOutboxFailure::Conflict),
      Some(ReviewSummaryStatus::Forbidden) => {
        FactoryReviewSummaryObservation::Rejected(FactoryOutboxFailure::Forbidden)
      }
      None if observation.summary_confirmed => FactoryReviewSummaryObservation::Confirmed,
      None => FactoryReviewSummaryObservation::Unqualified,
    });
    self.record_publication(
      request,
      review_links,
      &receipt.review_identity,
      facts,
      FactoryDigest::sha256("octacity.factory.delivery-review-branch-receipt.v2", &[&bytes]),
      usage,
    )
  }

  fn record_publication(
    &self,
    request: &FactoryCandidatePublicationRequest,
    review_links: Option<&ReviewLinkResolver>,
    review: &str,
    mut facts: octacity_server_application::FactoryPublicationFacts,
    receipt: FactoryDigest,
    usage: BudgetUsage,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    usage
      .validate(request.budget)
      .map_err(|_| ApplicationError::invalid())?;
    if let Some(resolve) = review_links {
      facts = facts.with_review_url(resolve(review)?)?;
    }
    Ok(FactoryCandidatePublication {
      operation_id: request.operation_id,
      candidate: request.candidate.clone(),
      receipt,
      facts,
      usage,
    })
  }
}

fn publication_phase(phase: octacity_delivery_protocol::PublicationPhase) -> FactoryPublicationPhase {
  use octacity_delivery_protocol::PublicationPhase;

  match phase {
    PublicationPhase::PrepareCandidate => FactoryPublicationPhase::PrepareCandidate,
    PublicationPhase::FetchBase => FactoryPublicationPhase::FetchBase,
    PublicationPhase::ReadBaseRef => FactoryPublicationPhase::ReadBaseRef,
    PublicationPhase::ReadCandidateRef => FactoryPublicationPhase::ReadCandidateRef,
    PublicationPhase::ReadPullRequest => FactoryPublicationPhase::ReadPullRequest,
    PublicationPhase::PushBranch => FactoryPublicationPhase::PushBranch,
    PublicationPhase::CreatePullRequest => FactoryPublicationPhase::CreatePullRequest,
    PublicationPhase::UpdatePullRequest => FactoryPublicationPhase::UpdatePullRequest,
  }
}
#[async_trait::async_trait]
impl FactoryCandidatePublisher for HostedFactoryCandidatePublisher {
  async fn observe(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    self.execute(request, DeliveryEffect::Observe, None).await
  }
  async fn confirm_write(
    &self,
    request: &FactoryCandidatePublicationRequest,
    review_identity: Option<&FactorySafeText>,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    self
      .execute(request, DeliveryEffect::ConfirmWrite(review_identity), None)
      .await
  }
  async fn publish(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    self
      .execute(request, DeliveryEffect::Publish, None)
      .await?
      .ok_or_else(ApplicationError::invalid)
  }
  async fn publish_rework(
    &self,
    request: &FactoryCandidatePublicationRequest,
    admission: FactoryReviewUpdateAdmission<'_>,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    let dispatch = ReviewUpdateDispatch {
      admission,
      clock: self.clock.as_ref(),
    };
    self
      .execute(request, DeliveryEffect::Publish, Some(&dispatch))
      .await?
      .ok_or_else(ApplicationError::invalid)
  }
  async fn observe_summary(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    self.execute(request, DeliveryEffect::ObserveSummary, None).await
  }
  async fn reconcile_summary(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    self
      .execute(request, DeliveryEffect::Summarize, None)
      .await?
      .ok_or_else(ApplicationError::invalid)
  }
  async fn cancel(
    &self,
    request: &FactoryCandidatePublicationRequest,
    requested_at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    let policy = self.authorize(request)?;
    let now = self.clock.now()?;
    if requested_at < request.started_at || requested_at > now || now >= request.authority_expires_at {
      return Err(ApplicationError::invalid());
    }
    if let Some((token, _)) = self
      .active
      .lock()
      .map_err(|_| ApplicationError::unavailable())?
      .get(&request.operation_id)
    {
      token.cancel();
      return Ok(None);
    }
    let adapter = self
      .registry
      .resolve(
        policy.draft.plugin.identity().as_str(),
        &policy.draft.plugin.digest().to_string(),
      )
      .map_err(|_| ApplicationError::invalid())?;
    if adapter.manifest.capabilities.configuration_digest != policy.draft.configuration_digest.to_string() {
      return Err(ApplicationError::invalid());
    }
    let remaining = Duration::from_millis((request.authority_expires_at.unix_millis() - now.unix_millis()) as u64);
    let outcome = adapter
      .execute_before(
        Request {
          protocol_version: request
            .rework
            .as_ref()
            .map_or(DELIVERY_PROTOCOL_VERSION, |_| REVIEW_BRANCH_UPDATE_PROTOCOL_VERSION),
          request_id: request.operation_id.to_string(),
          command: Command::Cancel {
            target_delivery_id: request
              .rework
              .as_ref()
              .map_or(request.operation_id, |update| update.update_id)
              .to_string(),
          },
        },
        self.timeout,
        self.grace,
        remaining,
        remaining,
        self.cancellation.child_token(),
      )
      .await
      .map_err(|_| ApplicationError::unavailable())?;
    if !matches!(outcome, Outcome::Acknowledged { .. }) {
      return Err(ApplicationError::unavailable());
    }
    // The original deadline closes the authorized execution window even when
    // this replacement observer acknowledges the stop after that deadline.
    let end = self.clock.now()?.min(request.deadline);
    let usage = BudgetUsage {
      elapsed_millis: u64::try_from(end.unix_millis() - request.started_at.unix_millis())
        .map_err(|_| ApplicationError::invalid())?,
      ..Default::default()
    };
    usage
      .validate(request.budget)
      .map_err(|_| ApplicationError::invalid())?;
    Ok(Some(usage))
  }
}
struct ActiveDelivery<'a> {
  id: FactoryDigest,
  token: CancellationToken,
  active: &'a Mutex<BTreeMap<FactoryDigest, (CancellationToken, u32)>>,
}
impl Drop for ActiveDelivery<'_> {
  fn drop(&mut self) {
    if let Ok(mut active) = self.active.lock()
      && let Some((token, count)) = active.get_mut(&self.id)
    {
      *count -= 1;
      if *count == 0 {
        token.cancel();
        active.remove(&self.id);
      }
    }
  }
}
