//! Reconciles a managed comment from an accepted branch receipt under the outbox fence.
use super::*;
use crate::factory::reporting::factory_work_status_outbox::settle_outbox_item;
use octacity_server_store::{ClaimFactoryOutbox, FactoryOutboxRecord, FactoryOutboxSettlement, SettleFactoryOutbox};

pub(crate) fn effect_kind(plugin: &ImmutableReference) -> Result<FactoryKey, ApplicationError> {
  let pin = serde_json::to_vec(plugin).map_err(|_| ApplicationError::invalid())?;
  FactoryKey::new(format!(
    "delivery.review-summary.{}",
    FactoryDigest::content_sha256(&pin)
  ))
  .map_err(|_| ApplicationError::invalid())
}

/// Owns the deferred summary without changing the Run or its branch receipt.
pub struct FactoryReviewSummaryWorker<P> {
  action: Arc<FactoryCandidatePublicationAction<P>>,
  settings: FactoryReporterWorkerSettings,
  clock: Arc<dyn FactoryExecutionClock>,
}

impl<P> FactoryReviewSummaryWorker<P> {
  /// Uses the same installed publisher and the configured local-effects lease.
  pub fn new(
    action: Arc<FactoryCandidatePublicationAction<P>>,
    settings: FactoryReporterWorkerSettings,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Self {
    Self {
      action,
      settings,
      clock,
    }
  }

  fn store(&self) -> Result<&dyn FactoryRunStore, ApplicationError> {
    self.action.runs.as_deref().ok_or_else(ApplicationError::invalid)
  }
}

impl<P: FactoryCandidatePublisher> FactoryReviewSummaryWorker<P> {
  async fn reconcile(
    &self,
    row: &FactoryOutboxRecord,
    attempt: &NodeAttempt,
    recovery_end: Timestamp,
    at: Timestamp,
  ) -> Result<bool, ApplicationError> {
    let store = self.store()?;
    let claim = row.claim.ok_or_else(ApplicationError::invalid)?;
    let snapshot = store
      .factory_run_snapshot(row.subject.run_id().ok_or_else(ApplicationError::invalid)?)
      .await?;
    let record = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|record| record.node_attempt_id() == attempt.id() && record.digest().ok() == Some(row.input_digest))
      .ok_or_else(ApplicationError::invalid)?;
    let input = record.input();
    let node = snapshot
      .admitted_flow
      .closure()
      .definition(input.definition())
      .and_then(|definition| definition.node(input.node()))
      .ok_or_else(ApplicationError::invalid)?;
    let binding = node
      .action()
      .filter(|binding| binding.plugin() == &self.action.identity && is_rework_result(binding, record.outcome()))
      .ok_or_else(ApplicationError::invalid)?;
    let permissions = snapshot.admitted_flow.execution_permissions(node.permissions());
    if !permissions.plugins().any(|plugin| plugin == binding.plugin()) {
      return Err(ApplicationError::invalid());
    }
    let payload = record.payload().value();
    if payload
      .pointer("/external/summary_pending")
      .and_then(serde_json::Value::as_bool)
      != Some(true)
    {
      return Err(ApplicationError::invalid());
    }
    let receipt: FactoryDigest =
      serde_json::from_value(payload["receipt"].clone()).map_err(|_| ApplicationError::invalid())?;
    let deadline = recovery_end.min(claim.expires_at());
    let scoped = FactoryFlowActionRequest {
      operation_id: row.operation_id,
      work_id: snapshot.work.id(),
      node_attempt_id: attempt.id(),
      external_identity: snapshot.work.external_identity(),
      subject: snapshot.work.subject(),
      binding,
      input,
      schemas: snapshot.admitted_flow.data_schemas(),
      outcomes: node.outcomes(),
      permissions,
      budget: attempt.budget(),
      deadline,
      started_at: at,
      authority_expires_at: claim.expires_at(),
      claim_fence: claim.fence(),
      observed_at: at,
      recovery: None,
    };
    let parameters = Parameters::parse(binding)?;
    let mut request = self.action.request(&scoped, &parameters)?;
    self
      .action
      .prepare_review_record(&scoped, &parameters, &mut request, Some(&snapshot), Some(record))
      .await?;
    let update = request
      .rework
      .as_ref()
      .filter(|update| update.update_id == row.operation_id)
      .ok_or_else(ApplicationError::invalid)?;
    let cutoff = request
      .publish_until
      .ok_or_else(ApplicationError::invalid)?
      .min(attempt.deadline());
    request.publish_until = Some(cutoff);

    let inspect =
      |publication: &FactoryCandidatePublication| -> Result<FactoryReviewSummaryObservation, ApplicationError> {
        if publication.operation_id != request.operation_id
          || publication.receipt != receipt
          || publication.candidate != request.candidate
          || publication.facts.branch_reference != update.branch
          || publication.facts.review_identity != update.review
          || publication.facts.remote_head != *request.candidate.candidate_revision()
        {
          return Err(ApplicationError::PreconditionFailed);
        }
        match publication.facts.summary_observation {
          Some(FactoryReviewSummaryObservation::Rejected(reason)) => Err(ApplicationError::ReporterRejected(reason)),
          Some(status) => Ok(status),
          None => Ok(FactoryReviewSummaryObservation::Pending),
        }
      };
    let Some(observed) = self.action.publisher.observe_summary(&request).await? else {
      return Ok(false);
    };
    match inspect(&observed)? {
      FactoryReviewSummaryObservation::Confirmed => return Ok(true),
      // Original v2 adapters check for the marker before sending their one POST.
      FactoryReviewSummaryObservation::Missing | FactoryReviewSummaryObservation::Unqualified
        if observed.facts.review_state == FactoryReviewState::Open => {}
      _ => return Ok(false),
    }
    let now = self.clock.now()?.max(at);
    if now >= cutoff || now >= deadline || !store.reserve_factory_outbox_write(row, now).await? {
      return Ok(false);
    }
    // A claimant can consume the reservation only once. If this call or its
    // result gets lost, every successor observes the same marker without POST.
    Ok(
      inspect(&self.action.publisher.reconcile_summary(&request).await?)? == FactoryReviewSummaryObservation::Confirmed,
    )
  }
}

#[async_trait]
impl<P: FactoryCandidatePublisher> FactoryOutboxDispatcher for FactoryReviewSummaryWorker<P> {
  async fn dispatch_once(&self, at: Timestamp) -> Result<FactoryOutboxDispatchSummary, ApplicationError> {
    let store = self.store()?;
    let at = self.clock.now()?.max(at);
    let expires = add_millis(at, self.settings.claim_millis)?;
    let claims = store
      .claim_factory_outbox(
        ClaimFactoryOutbox::new(self.settings.owner.clone(), at, expires, self.settings.limit)?
          .only_kind(effect_kind(&self.action.identity)?),
      )
      .await?;
    let mut progress = FactoryOutboxDispatchSummary {
      claimed: claims.len().try_into().map_err(|_| ApplicationError::invalid())?,
      ..Default::default()
    };
    for claimed in claims {
      let row = claimed.record;
      let claim = row.claim.ok_or_else(ApplicationError::invalid)?;
      let started_at = self.clock.now()?.max(at);
      if started_at >= claim.expires_at() {
        break;
      }
      // The accepted attempt sets the read window even when the Run snapshot
      // cannot be loaded. A new write still has the original attempt deadline.
      let recovery = async {
        let attempt = store
          .factory_outbox_attempt(&row)
          .await?
          .ok_or_else(ApplicationError::invalid)?;
        let end = add_millis(attempt.deadline(), attempt.budget().max_elapsed_millis())?;
        Ok((attempt, end))
      }
      .await;
      let (recovery_end, result) = match recovery {
        Ok((attempt, end)) if self.clock.now()?.max(started_at) < end => {
          (Some(end), self.reconcile(&row, &attempt, end, started_at).await)
        }
        Ok((_, end)) => (
          Some(end),
          Err(ApplicationError::ReporterRejected(FactoryOutboxFailure::Exhausted)),
        ),
        Err(error) => (None, Err(error)),
      };
      let now = self.clock.now()?.max(started_at);
      if now >= claim.expires_at() {
        continue;
      }
      let settlement = match result {
        Ok(true) => FactoryOutboxSettlement::Delivered,
        Ok(false)
        | Err(
          ApplicationError::Store(StoreError::Unavailable)
          | ApplicationError::PublicationRejected(FactoryPublicationRejection::ValidationExpired),
        ) => FactoryOutboxSettlement::RetryAt(now),
        Err(ApplicationError::PublicationDeferred(retry_at)) => FactoryOutboxSettlement::RetryAt(retry_at.max(now)),
        Err(error) => FactoryOutboxSettlement::Rejected(match error {
          ApplicationError::ReporterRejected(reason) => reason,
          ApplicationError::PreconditionFailed => FactoryOutboxFailure::Conflict,
          ApplicationError::PublicationRejected(FactoryPublicationRejection::ProviderRejected) => {
            FactoryOutboxFailure::Forbidden
          }
          _ => FactoryOutboxFailure::Unsupported,
        }),
      };
      let settlement = match settlement {
        FactoryOutboxSettlement::RetryAt(retry_at) if recovery_end.is_some_and(|end| retry_at >= end) => {
          FactoryOutboxSettlement::Rejected(FactoryOutboxFailure::Exhausted)
        }
        settlement => settlement,
      };
      settle_outbox_item(
        store,
        SettleFactoryOutbox {
          operation_id: row.operation_id,
          owner: self.settings.owner.clone(),
          fence: claim.fence(),
          observed_at: now,
          settlement,
        },
        &mut progress,
      )
      .await?;
    }
    Ok(progress)
  }
}

fn add_millis(at: Timestamp, millis: u64) -> Result<Timestamp, ApplicationError> {
  let duration = i64::try_from(millis).map_err(|_| ApplicationError::invalid())?;
  at.unix_millis()
    .checked_add(duration)
    .and_then(|value| Timestamp::from_unix_millis(value).ok())
    .ok_or_else(ApplicationError::invalid)
}
