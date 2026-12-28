//! Polls confirmed Delivery publications outside the Factory execution scheduler.
use super::issue_code_review_reader::{DeliveryPrPoll, HostedIssueCodeReviewObservations, PrCheckReadError};
use octacity_server_application::{
  ApplicationError, ApplicationFailure, CheckFailureMeaning, FactoryAdmissionDeadline, FactoryAdmissionHandlers,
  FactoryExecutionClock, IssueCodeReviewObservations, MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE, ManagementRequestContext,
  PrCheckIdentity, RequiredPrChecks, SystemFactoryExecutionClock, confirmed_pr_monitor_publication,
};
use octacity_server_domain::{IntegrationId, IntegrationVersion, RepositoryId, Timestamp};
use octacity_server_factory::{
  ExternalWorkIdentity, FactoryConfigurationRef, FactoryDigest, FactoryRunId, FlowDefinitionRef, ImmutableReference,
  WorkClassification, WorkSourceBinding,
};
use octacity_server_store::{
  AttachIssueCodeReview, AttachIssueCodeReviewIntent, FactoryRunStore, IssueCodeReviewAssociation,
  IssueCodeReviewObservation, IssueCodeReviewProvenance, IssueCodeReviewSelection, IssueCodeReviewState,
  IssueCodeReviewStore, IssueStore, IssueWorkAssociation, ManagementMutation, MutationAuditContext, PrMonitorClaim,
  PrMonitorPoll, PrReworkAdmissionBlocker, PrReworkDecision, PrReworkIntent, StoreError, WorkSourceFailure,
};
use octacity_server_store_postgres::PostgresStore;
use serde::{Deserialize, Serialize};
use std::{
  collections::{BTreeMap, BTreeSet},
  future::Future,
  num::NonZeroU16,
  ops::ControlFlow,
  sync::Arc,
  time::Duration,
};
use tokio::{
  sync::{Mutex, OwnedSemaphorePermit, Semaphore},
  task::JoinSet,
};
use tokio_util::{sync::CancellationToken, task::TaskTracker};

const MAX_MONITOR_INTERVAL_MILLIS: u64 = 3_600_000;
const MAX_MONITOR_BATCH: u16 = 32;
const MAX_MONITOR_STORE_TIMEOUT_MILLIS: u64 = 60_000;
pub(in crate::runtime) const PR_MONITOR_WORKER_NAME: &str = "delivery-pr-monitor";
pub(in crate::runtime) const PR_MONITOR_REGISTRATION_WORKER_NAME: &str = "delivery-pr-registration";

/// The integration read window, including cancellation grace.
pub(in crate::runtime) struct PrMonitorBudget(Duration);

impl PrMonitorBudget {
  pub(in crate::runtime) const fn new(reader: Duration) -> Self {
    Self(reader)
  }

  fn lease(&self, rework: bool, store: Duration) -> Duration {
    // Claim, possible rekey and settlement. Rework also reconciles, loads inputs and renews.
    self.0.saturating_add(store.saturating_mul(if rework { 6 } else { 3 }))
  }

  async fn prepare_and_recheck<P, R>(
    &self,
    preparation: impl Future<Output = Result<P, ApplicationError>>,
    recheck: impl Future<Output = Result<R, PrCheckReadError>>,
  ) -> Result<(P, R), ReworkError> {
    let prepared = preparation.await?;
    let current = tokio::time::timeout(self.0, recheck)
      .await
      .unwrap_or(Err(
        ApplicationError::SourceDependency {
          class: WorkSourceFailure::Timeout,
          retry_after_millis: None,
        }
        .into(),
      ))
      .map_err(ReworkError::Provider)?;
    Ok((prepared, current))
  }
}

#[derive(thiserror::Error, Debug)]
enum ReworkError {
  #[error("pull request preflight unavailable")]
  Provider(PrCheckReadError),
  #[error("pull request rework preparation unavailable")]
  Admission(#[from] ApplicationError),
  #[error("pull request rework persistence unavailable")]
  Store(#[from] StoreError),
  #[error("pull request monitor lease lost")]
  LeaseLost,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::runtime) struct PrMonitorSettings {
  poll_milliseconds: u64,
  maximum_backoff_milliseconds: u64,
  batch_size: u16,
  check_pages: NonZeroU16,
  #[serde(default = "default_monitor_store_timeout_milliseconds")]
  store_timeout_milliseconds: u64,
}

const fn default_monitor_store_timeout_milliseconds() -> u64 {
  5_000
}

impl PrMonitorSettings {
  fn validate(self) -> Result<(), ApplicationError> {
    if self.poll_milliseconds == 0
      || self.maximum_backoff_milliseconds < self.poll_milliseconds
      || self.maximum_backoff_milliseconds > MAX_MONITOR_INTERVAL_MILLIS
      || !(1..=MAX_MONITOR_BATCH).contains(&self.batch_size)
      || self.check_pages.get() > octacity_server_store::MAX_ISSUE_HISTORY_PAGE_SIZE
      || !(1..=MAX_MONITOR_STORE_TIMEOUT_MILLIS).contains(&self.store_timeout_milliseconds)
    {
      return Err(ApplicationError::invalid());
    }
    Ok(())
  }

  fn store_timeout(self) -> Duration {
    Duration::from_millis(self.store_timeout_milliseconds)
  }

  fn rework_lease_window(self) -> Duration {
    // Cover a renewal, a missed interval and the settling store operations.
    self.store_timeout().saturating_mul(4)
  }

  async fn keep_rework_lease<T, Renewal>(
    self,
    renew: impl Fn(Duration) -> Renewal + Send,
    work: impl Future<Output = Result<T, ReworkError>> + Send,
  ) -> Result<T, ReworkError>
  where
    Renewal: Future<Output = Result<(), ReworkError>> + Send,
  {
    let window = self.rework_lease_window();
    renew(window).await?;
    let heartbeat = async {
      loop {
        tokio::time::sleep(self.store_timeout()).await;
        renew(window).await?;
      }
    };
    tokio::select! {
      biased;
      result = heartbeat => result,
      result = work => result,
    }
  }

  fn settle_rework(self, failures: u16, result: Result<PrMonitorPoll, ReworkError>) -> (PrMonitorPoll, u64) {
    let poll = match result {
      Ok(poll) => poll,
      Err(ReworkError::Admission(error)) => match admission_blocker(&error) {
        Some(blocker) => PrMonitorPoll::AdmissionBlocked(blocker),
        None => {
          tracing::warn!("Delivery PR rework admission deferred");
          PrMonitorPoll::Retained
        }
      },
      Err(ReworkError::Provider(error)) => return self.defer(failures, &error),
      Err(_) => {
        tracing::warn!("Delivery PR rework admission deferred");
        PrMonitorPoll::Retained
      }
    };
    (poll, self.poll_milliseconds)
  }

  fn defer(self, failures: u16, error: &PrCheckReadError) -> (PrMonitorPoll, u64) {
    let delay = self
      .poll_milliseconds
      .saturating_mul(2_u64.saturating_pow(u32::from(failures)))
      .min(self.maximum_backoff_milliseconds);
    match error {
      PrCheckReadError::Read(ApplicationError::CapabilityUnavailable) => (PrMonitorPoll::Blocked, delay),
      PrCheckReadError::Read(ApplicationError::SourceDependency {
        class,
        retry_after_millis,
      }) => {
        let state = match class {
          WorkSourceFailure::InvalidConfiguration | WorkSourceFailure::PolicyDenied => PrMonitorPoll::Blocked,
          _ => PrMonitorPoll::Unavailable,
        };
        (state, delay.max(u64::from(retry_after_millis.unwrap_or_default())))
      }
      _ => (PrMonitorPoll::Unavailable, delay),
    }
  }
}

fn admission_blocker(error: &ApplicationError) -> Option<PrReworkAdmissionBlocker> {
  use PrReworkAdmissionBlocker as Block;
  if let ApplicationError::FactoryValidation(report) = error {
    for issue in &report.errors {
      match issue.code {
        "launch_policy_denied" => return Some(Block::LaunchPolicyDenied),
        "pr_rework_checkout_mismatch" => return Some(Block::CheckoutMismatch),
        _ => (),
      }
    }
  }
  match error.classification() {
    ApplicationFailure::Invalid | ApplicationFailure::NotFound | ApplicationFailure::CapabilityUnavailable => {
      Some(Block::AdmissionUnavailable)
    }
    _ => None,
  }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::runtime) struct PrMonitorDefinition {
  pub(in crate::runtime) configuration: FactoryConfigurationRef,
  pub(in crate::runtime) flow: FlowDefinitionRef,
  pub(in crate::runtime) repository: RepositoryId,
  pub(in crate::runtime) publication_target: ImmutableReference,
  #[serde(default)]
  required_checks: Vec<MonitorCheck>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  rework: Option<PrReworkSettings>,
}

impl PrMonitorDefinition {
  fn fingerprints(
    &mut self,
    grant: &PrMonitorReadGrant,
  ) -> Result<(FactoryDigest, BTreeSet<FactoryDigest>), ApplicationError> {
    let fingerprint = |definition: &Self, grant: &PrMonitorReadGrant| -> Result<_, ApplicationError> {
      let bytes = serde_json::to_vec(&(definition, grant)).map_err(|_| ApplicationError::invalid())?;
      Ok(FactoryDigest::sha256(
        "octacity.delivery-pr-monitor-policy.v1",
        &[&bytes],
      ))
    };
    let mut canonical_grant = grant.clone();
    canonical_grant.2.network_hosts.sort_unstable();
    let ordered = [fingerprint(self, grant)?, fingerprint(self, &canonical_grant)?];
    self
      .required_checks
      .sort_by(|left, right| left.identity.cmp(&right.identity));
    let canonical = fingerprint(self, &canonical_grant)?;
    let legacy = ordered
      .into_iter()
      .chain([fingerprint(self, grant)?])
      .filter(|id| *id != canonical)
      .collect();
    Ok((canonical, legacy))
  }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PrReworkSettings {
  max_rounds: NonZeroU16,
  #[serde(default)]
  reviewer_ids: BTreeSet<u64>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct MonitorCheck {
  identity: PrCheckIdentity,
  failure: CheckFailureMeaning,
}

// Preserve the serialized tuple used by the original monitor fingerprint.
pub(in crate::runtime) type PrMonitorReadGrant = (
  IntegrationId,
  IntegrationVersion,
  crate::runtime::IntegrationCheckProfile,
);

pub(in crate::runtime) struct InstalledPrMonitorPolicy {
  id: FactoryDigest,
  legacy_ids: BTreeSet<FactoryDigest>,
  definition: PrMonitorDefinition,
  checks: RequiredPrChecks,
  binding: WorkSourceBinding,
  native_repository: ExternalWorkIdentity,
}

impl InstalledPrMonitorPolicy {
  pub(in crate::runtime) fn new(
    mut definition: PrMonitorDefinition,
    grant: &PrMonitorReadGrant,
    profile: &super::issue_code_review_reader::IssueCodeReviewReadProfile,
  ) -> Result<Self, ApplicationError> {
    if definition.configuration.project_id() != profile.project_id
      || definition.required_checks.len() > usize::from(MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE)
      || definition.rework.as_ref().is_some_and(|settings| {
        settings.reviewer_ids.contains(&0)
          || settings.reviewer_ids.len() + definition.required_checks.len()
            > usize::from(octacity_server_store::MAX_REWORK_TRIGGERS)
      })
    {
      return Err(ApplicationError::invalid());
    }
    let checks: RequiredPrChecks = definition
      .required_checks
      .iter()
      .map(|check| (check.identity.clone(), check.failure))
      .collect();
    if checks.len() != definition.required_checks.len() {
      return Err(ApplicationError::invalid());
    }
    let (id, legacy_ids) = definition.fingerprints(grant)?;
    Ok(Self {
      id,
      legacy_ids,
      definition,
      checks,
      binding: profile.binding.clone(),
      native_repository: profile
        .resource
        .resource_id
        .parse()
        .map_err(|_| ApplicationError::invalid())?,
    })
  }
}

pub(in crate::runtime) struct PrMonitorWorker {
  pub(in crate::runtime) health: Arc<crate::readiness::WorkerHealth>,
  pub(in crate::runtime) scheduling: crate::config::WorkerPolicy,
  store: Arc<PostgresStore>,
  reader: Arc<HostedIssueCodeReviewObservations>,
  admission: Option<FactoryAdmissionHandlers<PostgresStore>>,
  policies: Vec<InstalledPrMonitorPolicy>,
  settings: PrMonitorSettings,
  budget: PrMonitorBudget,
  context: ManagementRequestContext,
  discovery: Mutex<Discovery>,
  reworks: TaskTracker,
  rework_slots: Arc<Semaphore>,
}

#[derive(Default)]
struct Discovery {
  next_policy: usize,
  after: BTreeMap<FactoryDigest, FactoryRunId>,
}

impl PrMonitorWorker {
  pub(in crate::runtime) fn new(
    store: Arc<PostgresStore>,
    reader: Arc<HostedIssueCodeReviewObservations>,
    policies: Vec<InstalledPrMonitorPolicy>,
    settings: PrMonitorSettings,
    principal: &str,
    budget: PrMonitorBudget,
  ) -> Result<Self, ApplicationError> {
    settings.validate()?;
    if policies.is_empty()
      || policies.iter().enumerate().any(|(index, policy)| {
        policies[..index].iter().any(|other| {
          other.definition.configuration == policy.definition.configuration
            && other.definition.flow == policy.definition.flow
            && other.definition.repository == policy.definition.repository
        })
      })
    {
      return Err(ApplicationError::invalid());
    }
    let lease = budget.lease(
      policies.iter().any(|policy| policy.definition.rework.is_some()),
      settings.store_timeout(),
    );
    let lease = u64::try_from(lease.as_millis()).map_err(|_| ApplicationError::invalid())?;
    let scheduling = crate::config::WorkerPolicy::new(settings.poll_milliseconds, lease, settings.batch_size);
    Ok(Self {
      health: Arc::new(crate::readiness::WorkerHealth::new(
        PR_MONITOR_WORKER_NAME,
        Duration::from_millis(lease).saturating_add(scheduling.poll_interval()),
      )),
      scheduling,
      store,
      reader,
      admission: None,
      policies,
      settings,
      budget,
      context: crate::runtime::integrations::integration_management::request_context(principal),
      discovery: Mutex::new(Discovery::default()),
      reworks: TaskTracker::new(),
      rework_slots: Arc::new(Semaphore::new(usize::from(settings.batch_size))),
    })
  }

  pub(in crate::runtime) fn with_admission(
    mut self,
    revisions: Arc<dyn octacity_server_application::RevisionResolver>,
    policy: Arc<dyn octacity_server_application::ManagementAuthorizationPolicy>,
    catalog: Arc<dyn octacity_server_store::FactoryConfigurationStore>,
  ) -> Self {
    self.admission = Some(
      FactoryAdmissionHandlers::with_policy(self.store.clone(), revisions, policy)
        .with_execution_catalog(catalog)
        .with_repositories(self.store.clone())
        .with_verification_inputs(self.store.clone()),
    );
    self
  }

  pub(in crate::runtime) async fn run_once(
    self: &Arc<Self>,
    at: Timestamp,
    until: Timestamp,
    cancellation: CancellationToken,
  ) -> Result<u16, ApplicationError> {
    let audit = MutationAuditContext::try_from(&self.context).map_err(|_| ApplicationError::invalid())?;
    let claims = tokio::select! {
      biased;
      _ = cancellation.cancelled() => return Ok(0),
      claims = self.store_window(self.store.claim_pr_monitors(audit.security_scope(), at, until, self.settings.batch_size)) => claims?,
    };
    let mut polls = JoinSet::new();
    for claim in claims {
      let worker = self.clone();
      let audit = audit.clone();
      let cancellation = cancellation.clone();
      polls.spawn(async move {
        tokio::select! {
          biased;
          _ = cancellation.cancelled() => Ok(false),
          result = worker.poll(claim, &audit, &cancellation) => result,
        }
      });
    }
    let mut completed = 0;
    while let Some(settled) = polls.join_next().await {
      match settled {
        Ok(Ok(true)) => completed += 1,
        Ok(Ok(false)) => {}
        _ => tracing::warn!("Delivery PR observation deferred; its lease can be recovered"),
      }
    }
    Ok(completed)
  }

  pub(in crate::runtime) async fn register_once(
    &self,
    cancellation: &CancellationToken,
  ) -> Result<(), ApplicationError> {
    let audit = MutationAuditContext::try_from(&self.context).map_err(|_| ApplicationError::invalid())?;
    tokio::select! {
      biased;
      _ = cancellation.cancelled() => Ok(()),
      result = self.discover(&audit) => result,
    }
  }

  async fn store_window<T, E: From<StoreError>>(&self, operation: impl Future<Output = Result<T, E>>) -> Result<T, E> {
    tokio::time::timeout(self.settings.store_timeout(), operation)
      .await
      .unwrap_or_else(|_| Err(StoreError::Unavailable.into()))
  }

  fn track_rework(
    &self,
    permit: OwnedSemaphorePermit,
    work: impl Future<Output = Result<bool, ApplicationError>> + Send + 'static,
  ) {
    drop(self.reworks.spawn(async move {
      let _permit = permit;
      if work.await.is_err() {
        tracing::warn!("Delivery PR rework settlement deferred; its lease can be recovered");
      }
    }));
  }

  pub(in crate::runtime) async fn drain_reworks(&self) {
    self.reworks.close();
    self.reworks.wait().await;
  }

  async fn poll(
    self: &Arc<Self>,
    mut claim: PrMonitorClaim,
    audit: &MutationAuditContext,
    cancellation: &CancellationToken,
  ) -> Result<bool, ApplicationError> {
    let Some(policy_index) = self
      .policies
      .iter()
      .position(|policy| policy.id == claim.policy || policy.legacy_ids.contains(&claim.policy))
    else {
      let (poll, millis) = self
        .settings
        .defer(claim.failures, &ApplicationError::capability_unavailable().into());
      return self.finish_poll(&claim, audit, poll, millis).await;
    };
    let policy = &self.policies[policy_index];
    if policy.id != claim.policy {
      let at = SystemFactoryExecutionClock.now()?;
      if !self
        .store_window(
          self
            .store
            .rekey_pr_monitor_policy(audit.security_scope(), &claim, policy.id, at),
        )
        .await?
      {
        return Ok(false);
      }
      claim.policy = policy.id;
    }
    let poll = match self.observe_pr(&claim, policy).await {
      Ok(poll) => poll,
      Err(error) => {
        let (poll, millis) = self.settings.defer(claim.failures, &error);
        return self.finish_poll(&claim, audit, poll, millis).await;
      }
    };
    let decision = if policy.definition.rework.is_some() {
      self.reconcile_rework(&claim, audit, &poll).await
    } else {
      None
    };
    let poll = match decision {
      Some(PrReworkDecision::Ready(intent)) => {
        if let Ok(permit) = self.rework_slots.clone().try_acquire_owned() {
          let worker = self.clone();
          let audit = audit.clone();
          let cancellation = cancellation.clone();
          self.track_rework(permit, async move {
            tokio::select! {
              biased;
              _ = cancellation.cancelled() => Ok(false),
              result = worker.run_rework(claim, audit, &worker.policies[policy_index], intent) => result,
            }
          });
          return Ok(false);
        }
        PrMonitorPoll::Retained
      }
      Some(_) => PrMonitorPoll::Retained,
      None => observed_poll(poll),
    };
    self
      .finish_poll(&claim, audit, poll, self.settings.poll_milliseconds)
      .await
  }

  async fn observe_pr(
    &self,
    claim: &PrMonitorClaim,
    policy: &InstalledPrMonitorPolicy,
  ) -> Result<DeliveryPrPoll, PrCheckReadError> {
    let no_reviewers = BTreeSet::new();
    self
      .reader
      .poll_delivery_review(
        &self.context,
        claim.association.project_id,
        &claim.association.selection,
        &policy.checks,
        policy
          .definition
          .rework
          .as_ref()
          .map_or(&no_reviewers, |settings| &settings.reviewer_ids),
        self.settings.check_pages,
      )
      .await
  }

  async fn reconcile_rework(
    &self,
    claim: &PrMonitorClaim,
    audit: &MutationAuditContext,
    poll: &DeliveryPrPoll,
  ) -> Option<PrReworkDecision> {
    if poll.earlier.is_some() || poll.observation.state != Some(IssueCodeReviewState::Open) {
      return None;
    }
    let result = async {
      let at = SystemFactoryExecutionClock.now()?;
      self
        .store_window(self.store.reconcile_pr_rework_with_feedback(
          audit.security_scope(),
          claim,
          &poll.observation,
          &poll.triggers,
          &poll.feedback,
          at,
        ))
        .await
        .map_err(ApplicationError::from)
    }
    .await;
    match result {
      Ok(decision) => Some(decision),
      Err(_) => {
        tracing::warn!("Delivery PR rework reconciliation deferred");
        None
      }
    }
  }

  async fn run_rework(
    &self,
    claim: PrMonitorClaim,
    audit: MutationAuditContext,
    policy: &InstalledPrMonitorPolicy,
    intent: Box<PrReworkIntent>,
  ) -> Result<bool, ApplicationError> {
    let result = self.admit_rework(&claim, &audit, policy, &intent).await;
    let (poll, millis) = self.settings.settle_rework(claim.failures, result);
    self.finish_poll(&claim, &audit, poll, millis).await
  }

  async fn finish_poll(
    &self,
    claim: &PrMonitorClaim,
    audit: &MutationAuditContext,
    poll: PrMonitorPoll,
    millis: u64,
  ) -> Result<bool, ApplicationError> {
    let at = SystemFactoryExecutionClock.now()?;
    let next = monitor_deadline(at, Duration::from_millis(millis))?;
    Ok(
      self
        .store_window(
          self
            .store
            .finish_pr_monitor(audit.security_scope(), claim, at, next, poll),
        )
        .await?,
    )
  }

  async fn admit_rework(
    &self,
    claim: &PrMonitorClaim,
    audit: &MutationAuditContext,
    policy: &InstalledPrMonitorPolicy,
    intent: &PrReworkIntent,
  ) -> Result<PrMonitorPoll, ReworkError> {
    let (origin, repository_version) = self.store_window(self.store.pr_rework_origin(intent)).await?;
    let admission = self
      .admission
      .as_ref()
      .ok_or_else(ApplicationError::capability_unavailable)?;
    let timer = || -> std::pin::Pin<Box<dyn Future<Output = ()> + Send>> {
      Box::pin(tokio::time::sleep(self.settings.store_timeout()))
    };
    let deadline = FactoryAdmissionDeadline::new(&timer);
    let at = SystemFactoryExecutionClock.now()?;
    let repository = origin
      .subject()
      .repository()
      .map_err(|_| ApplicationError::invalid())?
      .repository_id();
    let probe = intent.probe(audit.security_scope())?;
    let command = octacity_server_store::FactoryWorkAdmissionIntent {
      project_id: claim.association.project_id,
      configuration_id: origin.configuration().id(),
      configuration_version: origin.configuration().version(),
      repository_id: Some(repository),
      repository_version: Some(repository_version),
      external_identity: probe.external_identity.clone(),
      source: octacity_server_store::RepositorySourceSelection::ExactRevision(intent.head().clone()).into(),
      artifacts: origin.artifacts().clone(),
      classification: WorkClassification::new(origin.priority(), origin.risk(), origin.metadata().clone()),
      profile_overrides: origin.profile_overrides().clone(),
      idempotency_key: probe.idempotency_key.clone(),
      admitted_at: at,
    };
    let (prepared, current, decision) = self
      .settings
      .keep_rework_lease(|window| self.renew_rework_lease(claim, audit, window), async {
        let (prepared, current) = self
          .budget
          .prepare_and_recheck(
            admission.prepare_pr_rework(&self.context, command, probe, origin.configuration(), deadline),
            self.observe_pr(claim, policy),
          )
          .await?;
        // Retain the final observation before ordinary admission can reject Work.
        let decision = self.reconcile_rework(claim, audit, &current).await;
        Ok((prepared, current, decision))
      })
      .await?;
    if let ControlFlow::Break(poll) = self
      .authorize_rechecked_admission(claim, audit, current, decision, prepared.probe.intent_digest)
      .await?
    {
      return Ok(poll);
    }
    let at = SystemFactoryExecutionClock.now()?;
    self
      .store_window(
        self
          .store
          .admit_pr_rework(claim, intent, at, ManagementMutation::new(prepared, audit.clone())),
      )
      .await?;
    Ok(PrMonitorPoll::Retained)
  }

  async fn authorize_rechecked_admission(
    &self,
    claim: &PrMonitorClaim,
    audit: &MutationAuditContext,
    current: DeliveryPrPoll,
    decision: Option<PrReworkDecision>,
    expected: FactoryDigest,
  ) -> Result<ControlFlow<PrMonitorPoll>, ReworkError> {
    let Some(decision) = decision else {
      return Ok(ControlFlow::Break(observed_poll(current)));
    };
    let PrReworkDecision::Ready(confirmed) = decision else {
      return Ok(ControlFlow::Break(PrMonitorPoll::Retained));
    };
    if confirmed.probe(audit.security_scope())?.intent_digest != expected {
      return Ok(ControlFlow::Break(PrMonitorPoll::Retained));
    }
    // Reserve a new window for ordinary admission and settlement.
    self
      .renew_rework_lease(claim, audit, self.settings.rework_lease_window())
      .await?;
    Ok(ControlFlow::Continue(()))
  }

  async fn renew_rework_lease(
    &self,
    claim: &PrMonitorClaim,
    audit: &MutationAuditContext,
    window: Duration,
  ) -> Result<(), ReworkError> {
    let at = SystemFactoryExecutionClock.now()?;
    let until = monitor_deadline(at, window)?;
    if !self
      .store_window(
        self
          .store
          .renew_pr_monitor_lease(audit.security_scope(), claim, at, until),
      )
      .await?
    {
      return Err(ReworkError::LeaseLost);
    }
    Ok(())
  }

  async fn discover(&self, audit: &MutationAuditContext) -> Result<(), ApplicationError> {
    let mut position = self.discovery.lock().await;
    let policy = &self.policies[position.next_policy];
    position.next_policy = (position.next_policy + 1) % self.policies.len();
    let sources = self
      .store_window(self.store.pr_monitor_sources(
        audit.security_scope(),
        &policy.definition.configuration,
        policy.id,
        position.after.get(&policy.id).copied(),
        self.settings.batch_size,
      ))
      .await?;
    if sources.len() == usize::from(self.settings.batch_size) {
      if let Some(last) = sources.last() {
        position.after.insert(policy.id, last.run_id);
      }
    } else {
      position.after.remove(&policy.id);
    }
    drop(position);
    for source in sources {
      if self.enroll(audit, policy, source).await.is_err() {
        tracing::warn!("Delivery PR monitor registration deferred");
      }
    }
    Ok(())
  }

  async fn enroll(
    &self,
    audit: &MutationAuditContext,
    policy: &InstalledPrMonitorPolicy,
    source: IssueWorkAssociation,
  ) -> Result<(), ApplicationError> {
    let snapshot = self
      .store_window(self.store.factory_run_snapshot(source.run_id))
      .await?;
    let confirmed = confirmed_pr_monitor_publication(
      &snapshot,
      &source,
      &policy.definition.configuration,
      policy.definition.flow,
    )?;
    let Some(confirmed) = confirmed.filter(|confirmed| {
      confirmed.binding.candidate.exact().repository_id() == policy.definition.repository
        && confirmed.publication.target == policy.definition.publication_target
    }) else {
      self
        .store_window(
          self
            .store
            .record_pr_monitor_ineligible(audit.security_scope(), policy.id, source.run_id),
        )
        .await?;
      return Ok(());
    };
    let selection = IssueCodeReviewSelection {
      source: policy.binding.clone(),
      item: octacity_server_store::WorkSourceItem {
        resource: policy.native_repository.clone(),
        item: confirmed.review_id,
      },
    };
    self
      .reader
      .authorize_publication(
        &self.context,
        source.project_id,
        &selection,
        &confirmed.publication.target,
      )
      .await?;
    let scope = audit.security_scope();
    let id = selection.identity(source.project_id, source.issue_id);
    let provenance = IssueCodeReviewProvenance::Delivery {
      receipt: confirmed.publication.receipt,
    };
    let at = SystemFactoryExecutionClock.now()?;
    let mut association = match self
      .store_window(
        self
          .store
          .issue_code_review(source.project_id, source.issue_id, scope, id),
      )
      .await
    {
      Ok(association) => association,
      Err(StoreError::NotFound { .. }) => {
        let issue = self
          .store_window(self.store.issue(source.project_id, source.issue_id, None))
          .await?;
        let request = AttachIssueCodeReview {
          intent: AttachIssueCodeReviewIntent {
            project_id: source.project_id,
            issue_id: source.issue_id,
            expected_version: issue.version,
            selection: selection.clone(),
            binding: Some(confirmed.binding.clone()),
          },
          observation: publication_observation(
            selection.clone(),
            &confirmed.binding,
            confirmed.observed_at,
            confirmed.url,
          ),
          provenance: provenance.clone(),
          idempotency_key: confirmed
            .publication
            .receipt
            .to_string()
            .parse()
            .map_err(|_| ApplicationError::invalid())?,
          attached_at: at,
        };
        match self
          .store_window(
            self
              .store
              .attach_issue_code_review(ManagementMutation::new(request, audit.clone())),
          )
          .await
        {
          Ok(outcome) => outcome.association,
          Err(StoreError::Conflict { .. } | StoreError::Duplicate { .. }) => {
            self
              .store_window(
                self
                  .store
                  .issue_code_review(source.project_id, source.issue_id, scope, id),
              )
              .await?
          }
          Err(error) => return Err(error.into()),
        }
      }
      Err(error) => return Err(error.into()),
    };
    // Record verified publication on the monitor while keeping the original Issue attachment.
    if matches!(association.provenance, IssueCodeReviewProvenance::Explicit { .. }) {
      association.selection = selection.clone();
      association.binding = Some(confirmed.binding.clone());
      association.provenance = provenance.clone();
    }
    if exact_association(&association, &confirmed.binding, &selection, &provenance) {
      self
        .store_window(self.store.enroll_pr_monitor(
          scope,
          &association,
          policy.id,
          &confirmed.branch,
          policy.definition.rework.as_ref().map(|settings| settings.max_rounds),
          at,
        ))
        .await?;
    }
    Ok(())
  }
}

fn observed_poll(poll: DeliveryPrPoll) -> PrMonitorPoll {
  let current = Box::new(poll.observation);
  match poll.earlier {
    Some(earlier) => PrMonitorPoll::Rechecked { earlier, current },
    None => PrMonitorPoll::Observed(current),
  }
}

fn exact_association(
  association: &IssueCodeReviewAssociation,
  binding: &octacity_server_store::IssueCodeReviewBinding,
  selection: &IssueCodeReviewSelection,
  provenance: &IssueCodeReviewProvenance,
) -> bool {
  association.binding.as_ref() == Some(binding)
    && &association.selection == selection
    && &association.provenance == provenance
}

fn publication_observation(
  selection: IssueCodeReviewSelection,
  binding: &octacity_server_store::IssueCodeReviewBinding,
  observed_at: Timestamp,
  url: Option<octacity_server_factory::FactorySafeText>,
) -> IssueCodeReviewObservation {
  IssueCodeReviewObservation {
    number: selection.item.item.as_str().parse().ok(),
    selection,
    observed_at,
    url,
    title: None,
    author: None,
    state: Some(IssueCodeReviewState::Open),
    draft: None,
    head: Some(binding.candidate.candidate_revision().clone()),
    base: None,
    changed_files: None,
    additions: None,
    deletions: None,
    review: None,
    checks: None,
    check_details: None,
  }
}

fn monitor_deadline(at: Timestamp, duration: Duration) -> Result<Timestamp, ApplicationError> {
  let millis = i64::try_from(duration.as_millis()).map_err(|_| ApplicationError::invalid())?;
  Timestamp::from_unix_millis(at.unix_millis().saturating_add(millis)).map_err(|_| ApplicationError::invalid())
}

#[cfg(test)]
mod tests {
  use super::*;

  fn settings() -> PrMonitorSettings {
    serde_json::from_value(serde_json::json!({
      "poll_milliseconds": 1000, "maximum_backoff_milliseconds": 8000, "batch_size": 2, "check_pages": 1,
    }))
    .unwrap()
  }

  fn monitor_definition() -> PrMonitorDefinition {
    use octacity_server_factory::{
      FactoryConfigurationId, FactoryConfigurationVersion, FlowDefinitionId, FlowDefinitionVersion,
    };
    let project = octacity_server_domain::ProjectId::generate();
    PrMonitorDefinition {
      configuration: FactoryConfigurationRef::new(
        FactoryConfigurationId::generate(),
        FactoryConfigurationVersion::INITIAL,
        project,
        FactoryDigest::from_bytes([31; 32]),
      ),
      flow: FlowDefinitionRef::new(
        FlowDefinitionId::generate(),
        FlowDefinitionVersion::INITIAL,
        FactoryDigest::from_bytes([32; 32]),
      ),
      repository: RepositoryId::generate(),
      publication_target: ImmutableReference::new(
        "publication".parse().unwrap(),
        "v1".parse().unwrap(),
        FactoryDigest::from_bytes([33; 32]),
      ),
      required_checks: ["tests", "format"]
        .into_iter()
        .map(|name| MonitorCheck {
          identity: PrCheckIdentity {
            name: name.parse().unwrap(),
            producer_id: "17".parse().unwrap(),
            workflow_id: "5".parse().unwrap(),
            event: "pull_request".parse().unwrap(),
          },
          failure: CheckFailureMeaning::TestDefect,
        })
        .collect(),
      rework: None,
    }
  }

  #[test]
  fn reordering_required_checks_preserves_the_policy_and_recognizes_the_legacy_pin() {
    let mut definition = monitor_definition();
    let mut grant = monitor_grant();
    grant.2.network_hosts.sort_unstable();
    let original = serde_json::to_vec(&(&definition, &grant)).unwrap();
    let (canonical, legacy) = definition.fingerprints(&grant).unwrap();
    assert_eq!(
      legacy,
      BTreeSet::from([FactoryDigest::sha256(
        "octacity.delivery-pr-monitor-policy.v1",
        &[&original]
      )])
    );
    assert_eq!(definition.fingerprints(&grant).unwrap(), (canonical, BTreeSet::new()));
    definition.required_checks[0].failure = CheckFailureMeaning::Infrastructure;
    assert_ne!(definition.fingerprints(&grant).unwrap().0, canonical);
  }

  fn monitor_grant() -> PrMonitorReadGrant {
    let source = publication_observation_fixture().selection.source;
    (
      IntegrationId::generate(),
      IntegrationVersion::INITIAL,
      serde_json::from_value(serde_json::json!({
        "installation": source.installation,
        "resource_reference": source.resource,
        "capability": {
          "purpose":"repository_read", "capability":source.capability, "configuration":source.configuration,
          "credential":{"provider":"fixture","reference":"reader"}
        },
        "plugin": source.installation,
        "provider_configuration": FactoryDigest::from_bytes([32; 32]),
        "resource": {
          "resource_id":"native", "resource_locator":"repo",
          "credential":{"class":"vcs_read","handle":"reader"}
        },
        "network_hosts": ["mirror.example", "api.example"]
      }))
      .unwrap(),
    )
  }

  #[test]
  fn reordering_network_hosts_preserves_the_policy_but_changing_a_host_does_not() {
    let mut definition = monitor_definition();
    let mut grant = monitor_grant();
    let ordered = serde_json::to_vec(&(&definition, &grant)).unwrap();
    let (canonical, legacy) = definition.fingerprints(&grant).unwrap();
    let checks_only = serde_json::to_vec(&(&definition, &grant)).unwrap();
    for previous in [ordered, checks_only] {
      assert!(legacy.contains(&FactoryDigest::sha256(
        "octacity.delivery-pr-monitor-policy.v1",
        &[&previous]
      )));
    }
    grant.2.network_hosts.reverse();
    assert_eq!(definition.fingerprints(&grant).unwrap().0, canonical);
    grant.2.network_hosts[0] = "other.example".into();
    let (changed, aliases) = definition.fingerprints(&grant).unwrap();
    assert_ne!(changed, canonical);
    assert!(!aliases.contains(&canonical));
    assert!(aliases.is_disjoint(&legacy));
  }

  #[test]
  fn rework_lease_reserves_preparation_preflight_and_recording_only_when_needed() {
    let reader = Duration::from_secs(3);
    let budget = PrMonitorBudget::new(reader);
    let lease = budget.lease(true, Duration::from_secs(1));
    assert_eq!(lease, Duration::from_secs(9));
    assert_eq!(budget.lease(false, Duration::from_secs(1)), Duration::from_secs(6));
  }

  #[test]
  fn preflight_rate_limit_and_revocation_use_the_monitor_backoff() {
    let limited = ApplicationError::SourceDependency {
      class: WorkSourceFailure::RateLimited,
      retry_after_millis: Some(12_000),
    };
    let (poll, delay) = settings().settle_rework(2, Err(ReworkError::Provider(limited.into())));
    assert!(matches!(poll, PrMonitorPoll::Unavailable));
    assert_eq!(delay, 12_000);
    let (poll, delay) = settings().settle_rework(
      2,
      Err(ReworkError::Provider(ApplicationError::capability_unavailable().into())),
    );
    assert!(matches!(poll, PrMonitorPoll::Blocked));
    assert_eq!(delay, 4_000);
  }

  #[tokio::test(start_paused = true)]
  async fn sequential_repository_reads_leave_a_full_preflight_window() {
    let budget = PrMonitorBudget::new(Duration::from_secs(3));
    let observation = publication_observation_fixture();
    let result = budget
      .prepare_and_recheck(
        async {
          tokio::time::sleep(Duration::from_secs(4)).await;
          tokio::time::sleep(Duration::from_secs(4)).await;
          Ok(())
        },
        async {
          tokio::time::sleep(Duration::from_millis(2_500)).await;
          Ok(observation.clone())
        },
      )
      .await;
    assert_eq!(result.unwrap().1, observation);

    let result = budget
      .prepare_and_recheck(async { Ok(()) }, std::future::pending::<Result<(), PrCheckReadError>>())
      .await
      .map(|(_, ())| PrMonitorPoll::Retained);
    let (poll, delay) = settings().settle_rework(2, result);
    assert!(matches!(poll, PrMonitorPoll::Unavailable));
    assert_eq!(delay, 4_000);
  }

  #[tokio::test(start_paused = true)]
  async fn a_long_rework_renews_a_short_lease_and_stops_when_ownership_is_lost() {
    use std::sync::{
      Mutex,
      atomic::{AtomicBool, Ordering},
    };
    use tokio::time::Instant;

    let settings = PrMonitorSettings {
      store_timeout_milliseconds: 1_000,
      ..settings()
    };
    let lease = &Mutex::new((None::<Instant>, 0));
    let result = settings
      .keep_rework_lease(
        |window: Duration| async move {
          let now = Instant::now();
          let mut lease = lease.lock().unwrap();
          assert!(lease.0.is_none_or(|until| now < until));
          assert!(
            window <= Duration::from_secs(4),
            "one renewal must leave a short recovery window"
          );
          lease.0 = Some(now + window);
          lease.1 += 1;
          Ok(())
        },
        async {
          tokio::time::sleep(Duration::from_secs(12)).await;
          Ok(42)
        },
      )
      .await;
    assert_eq!(result.unwrap(), 42);
    let (expires, renewals) = *lease.lock().unwrap();
    assert!(renewals > 1);
    assert!(expires.unwrap() > Instant::now());
    tokio::time::advance(Duration::from_secs(4)).await;
    assert!(expires.unwrap() <= Instant::now());

    let changed_owner = AtomicBool::new(false);
    let result = settings
      .keep_rework_lease(
        |_| async {
          if changed_owner.swap(true, Ordering::Relaxed) {
            Err(ReworkError::LeaseLost)
          } else {
            Ok(())
          }
        },
        std::future::pending::<Result<(), ReworkError>>(),
      )
      .await;
    assert!(matches!(result, Err(ReworkError::LeaseLost)));
  }

  fn test_worker(
    pool: &sqlx::PgPool,
    provider_timeout: Duration,
    cancellation: CancellationToken,
  ) -> Arc<PrMonitorWorker> {
    let registry = tempfile::tempdir().unwrap();
    let reader = HostedIssueCodeReviewObservations::new(
      Arc::new(octacity_server_work_source::WorkAdapterRegistry::discover(registry.path()).unwrap()),
      vec![],
      Arc::new(SystemFactoryExecutionClock),
      provider_timeout,
      provider_timeout,
      cancellation,
    )
    .unwrap();
    let selection = publication_observation_fixture().selection;
    let definition = monitor_definition();
    Arc::new(
      PrMonitorWorker::new(
        Arc::new(PostgresStore::new(pool.clone())),
        Arc::new(reader),
        vec![InstalledPrMonitorPolicy {
          id: FactoryDigest::from_bytes([31; 32]),
          legacy_ids: BTreeSet::new(),
          definition,
          checks: RequiredPrChecks::default(),
          binding: selection.source,
          native_repository: selection.item.resource,
        }],
        PrMonitorSettings {
          batch_size: 1,
          ..settings()
        },
        "test-service",
        PrMonitorBudget::new(provider_timeout.saturating_mul(2)),
      )
      .unwrap(),
    )
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn database_claims_have_a_deadline_independent_of_the_provider() {
    let database = crate::runtime::postgres_test_support::TestDatabase::migrated().await;
    let cancellation = CancellationToken::new();
    let worker = test_worker(&database.pool, Duration::from_millis(10), cancellation.clone());
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE delivery_pr_monitors IN ACCESS EXCLUSIVE MODE")
      .execute(&mut *blocker)
      .await
      .unwrap();
    let poll_once = || async {
      let at = SystemFactoryExecutionClock.now().unwrap();
      let until = monitor_deadline(at, Duration::from_secs(30)).unwrap();
      worker.run_once(at, until, cancellation.clone()).await
    };
    let result = tokio::time::timeout(Duration::from_secs(7), poll_once()).await;
    blocker.rollback().await.unwrap();

    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE delivery_pr_monitors IN ACCESS EXCLUSIVE MODE")
      .execute(&mut *blocker)
      .await
      .unwrap();
    let (result_after_unlock, unlock) = tokio::join!(poll_once(), async {
      tokio::time::sleep(Duration::from_millis(100)).await;
      blocker.rollback().await
    });
    unlock.unwrap();
    database.cleanup().await;
    assert!(matches!(
      result.expect("the database claim must have a deadline"),
      Err(ApplicationError::Store(StoreError::Unavailable))
    ));
    assert_eq!(
      result_after_unlock.unwrap(),
      0,
      "a short provider timeout must not interrupt a database claim"
    );
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_blocked_registration_query_does_not_hold_up_the_poll_pass() {
    let database = crate::runtime::postgres_test_support::TestDatabase::migrated().await;
    let cancellation = CancellationToken::new();
    let worker = test_worker(&database.pool, Duration::from_secs(2), cancellation.clone());
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE factory_runs IN ACCESS EXCLUSIVE MODE")
      .execute(&mut *blocker)
      .await
      .unwrap();
    let registration = tokio::spawn({
      let worker = worker.clone();
      let cancellation = cancellation.clone();
      async move { worker.register_once(&cancellation).await }
    });
    let waiting = tokio::time::timeout(Duration::from_secs(2), async {
      while !sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS(SELECT 1 FROM pg_locks WHERE relation='factory_runs'::regclass AND NOT granted)",
      )
      .fetch_one(&database.pool)
      .await
      .unwrap()
      {
        tokio::time::sleep(Duration::from_millis(10)).await;
      }
    })
    .await;
    let at = SystemFactoryExecutionClock.now().unwrap();
    let until = monitor_deadline(at, worker.scheduling.claim_lifetime()).unwrap();
    let result = tokio::time::timeout(Duration::from_secs(2), worker.run_once(at, until, cancellation.clone())).await;
    cancellation.cancel();
    let stopped = tokio::time::timeout(Duration::from_secs(2), registration).await;
    blocker.rollback().await.unwrap();
    database.cleanup().await;
    waiting.expect("registration must reach the blocked database query");
    assert_eq!(result.expect("polling must not wait for registration").unwrap(), 0);
    stopped
      .expect("shutdown must cancel the blocked registration")
      .unwrap()
      .unwrap();
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_registration_snapshot_has_its_own_storage_deadline() {
    let database = crate::runtime::postgres_test_support::TestDatabase::migrated().await;
    let mut worker = Arc::into_inner(test_worker(
      &database.pool,
      Duration::from_secs(2),
      CancellationToken::new(),
    ))
    .unwrap_or_else(|| panic!("fixture owns its worker"));
    worker.settings.store_timeout_milliseconds = 100;
    let association = seed_waiting_pr(&worker, "registration-deadline").await;
    let source = association.binding.unwrap().association;
    let audit = MutationAuditContext::try_from(&worker.context).unwrap();
    let mut blocker = database.pool.begin().await.unwrap();
    sqlx::query("LOCK TABLE factory_runs IN ACCESS EXCLUSIVE MODE")
      .execute(&mut *blocker)
      .await
      .unwrap();
    let result = tokio::time::timeout(
      Duration::from_secs(2),
      worker.enroll(&audit, &worker.policies[0], source),
    )
    .await;
    blocker.rollback().await.unwrap();
    database.cleanup().await;
    assert!(matches!(
      result,
      Ok(Err(ApplicationError::Store(StoreError::Unavailable)))
    ));
  }

  async fn seed_waiting_pr(worker: &PrMonitorWorker, name: &str) -> IssueCodeReviewAssociation {
    use crate::runtime::postgres_test_support::factory_configuration::admit_repository_work;
    use octacity_server_domain::{IssueId, ProjectId, ProjectName};
    use octacity_server_factory::CandidateSubject;
    use octacity_server_store::{
      CreateIssue, CreateIssueIntent, CreateProject, IssueCodeReviewBinding, IssueContent, ProjectStore as _,
    };

    let audit = MutationAuditContext::try_from(&worker.context).unwrap();
    let at = SystemFactoryExecutionClock.now().unwrap();
    let project = ProjectId::generate();
    worker
      .store
      .create_project(ManagementMutation::new(
        CreateProject {
          id: project,
          parent_id: None,
          name: ProjectName::new(name).unwrap(),
          idempotency_key: format!("{name}-project").parse().unwrap(),
          created_at: at,
        },
        audit.clone(),
      ))
      .await
      .unwrap();
    let issue = worker
      .store
      .create_issue(ManagementMutation::new(
        CreateIssue {
          id: IssueId::generate(),
          intent: CreateIssueIntent {
            project_id: project,
            content: IssueContent {
              title: name.into(),
              description: String::new(),
              acceptance: None,
              priority: None,
            },
            planning: Default::default(),
          },
          assignees: Default::default(),
          idempotency_key: format!("{name}-issue").parse().unwrap(),
          created_at: at,
        },
        audit.clone(),
      ))
      .await
      .unwrap()
      .issue;
    let origin = admit_repository_work(&worker.store, project, &audit, at).await;
    let mut observation = publication_observation_fixture();
    observation.observed_at = at;
    observation.selection.item.resource = name.parse().unwrap();
    let binding = IssueCodeReviewBinding {
      association: IssueWorkAssociation {
        project_id: project,
        issue_id: issue.id,
        request_id: None,
        requirements_version: Some(issue.version),
        work_id: origin.work.id(),
        run_id: origin.run.id(),
      },
      record: FactoryDigest::from_bytes([61; 32]),
      candidate: CandidateSubject::new(
        origin.work.subject().repository().unwrap().clone(),
        "old-head".parse().unwrap(),
        FactoryDigest::from_bytes([62; 32]),
      ),
    };
    let association = worker
      .store
      .attach_issue_code_review(ManagementMutation::new(
        AttachIssueCodeReview {
          intent: AttachIssueCodeReviewIntent {
            project_id: project,
            issue_id: issue.id,
            expected_version: issue.version,
            selection: observation.selection.clone(),
            binding: Some(binding),
          },
          observation,
          provenance: IssueCodeReviewProvenance::Delivery {
            receipt: FactoryDigest::from_bytes([63; 32]),
          },
          idempotency_key: format!("{name}-pr").parse().unwrap(),
          attached_at: at,
        },
        audit.clone(),
      ))
      .await
      .unwrap()
      .association;
    worker
      .store
      .enroll_pr_monitor(
        audit.security_scope(),
        &association,
        worker.policies[0].id,
        &"refs/heads/delivery".parse().unwrap(),
        Some(NonZeroU16::MIN),
        at,
      )
      .await
      .unwrap();
    association
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_permanent_admission_refusal_replaces_queued_with_a_retained_blocker() {
    let database = crate::runtime::postgres_test_support::TestDatabase::migrated().await;
    let worker = test_worker(&database.pool, Duration::from_secs(2), CancellationToken::new());
    let audit = MutationAuditContext::try_from(&worker.context).unwrap();
    let scope = audit.security_scope();
    let association = seed_waiting_pr(&worker, "admission-blocked").await;
    let at = SystemFactoryExecutionClock.now().unwrap();
    let until = monitor_deadline(at, Duration::from_secs(30)).unwrap();
    let claim = worker
      .store
      .claim_pr_monitors(scope, at, until, 1)
      .await
      .unwrap()
      .pop()
      .unwrap();
    let mut observation = worker
      .store
      .latest_issue_code_review_observation(&association, scope)
      .await
      .unwrap()
      .unwrap();
    observation.observed_at = at;
    observation.draft = Some(false);
    let PrReworkDecision::Ready(intent) = worker
      .store
      .reconcile_pr_rework(
        scope,
        &claim,
        &observation,
        &[octacity_server_store::PrReworkTrigger::HumanReview { id: 1 }],
        at,
      )
      .await
      .unwrap()
    else {
      panic!("expected eligible feedback");
    };
    assert!(
      worker
        .run_rework(claim, audit.clone(), &worker.policies[0], intent)
        .await
        .unwrap()
    );
    use octacity_server_store::IssueCodeReviewStore as _;
    let page = worker
      .store
      .issue_code_reviews(octacity_server_store::ReadIssueCodeReviews {
        project_id: association.project_id,
        issue_id: association.issue_id,
        scope: audit.security_scope().clone(),
        boundary: None,
        after: None,
        limit: 1,
        run_id: None,
        visibility: octacity_server_store::IssueCodeReviewRepositoryVisibility::all(),
        run_visibility: octacity_server_store::FactoryRunListVisibility::all(),
      })
      .await
      .unwrap();
    let monitor = page.items[0].monitor.as_ref().unwrap();
    let pending = serde_json::to_value(monitor.pending.as_ref().unwrap()).unwrap();
    assert_eq!(pending["admission_blocker"], "admission_unavailable");
    assert_eq!(pending["reasons"], serde_json::json!(["human_review"]));
    assert_eq!(monitor.observation.as_ref(), Some(&observation));
    database.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn terminal_recheck_settles_under_live_lease_when_renewal_is_refused() {
    let database = crate::runtime::postgres_test_support::TestDatabase::migrated().await;
    let worker = test_worker(&database.pool, Duration::from_secs(2), CancellationToken::new());
    let audit = MutationAuditContext::try_from(&worker.context).unwrap();
    let scope = audit.security_scope();
    let association = seed_waiting_pr(&worker, "closing-rework").await;
    let at = SystemFactoryExecutionClock.now().unwrap();
    let until = monitor_deadline(at, Duration::from_secs(30)).unwrap();
    let mut claims = worker.store.claim_pr_monitors(scope, at, until, 1).await.unwrap();
    let claim = claims.pop().unwrap();
    let mut observation = worker
      .store
      .latest_issue_code_review_observation(&association, scope)
      .await
      .unwrap()
      .unwrap();
    observation.observed_at = at;
    observation.draft = Some(false);
    let PrReworkDecision::Ready(intent) = worker
      .store
      .reconcile_pr_rework(
        scope,
        &claim,
        &observation,
        &[octacity_server_store::PrReworkTrigger::HumanReview { id: 1 }],
        at,
      )
      .await
      .unwrap()
    else {
      panic!("the open PR must have pending rework");
    };
    sqlx::query("ALTER TABLE delivery_pr_monitors ADD CONSTRAINT refuse_renewal CHECK (lease_until IS NULL) NOT VALID")
      .execute(&database.pool)
      .await
      .unwrap();
    observation.state = Some(IssueCodeReviewState::Merged);
    let current = DeliveryPrPoll {
      observation: observation.clone(),
      earlier: None,
      triggers: vec![],
      feedback: Default::default(),
    };
    let ControlFlow::Break(poll) = worker
      .authorize_rechecked_admission(
        &claim,
        &audit,
        current,
        None,
        intent.probe(scope).unwrap().intent_digest,
      )
      .await
      .expect("recording a known terminal state must work without renewing the current lease")
    else {
      panic!("a merged PR cannot admit Work");
    };
    assert!(worker.finish_poll(&claim, &audit, poll, 1_000).await.unwrap());
    assert_eq!(
      worker
        .store
        .latest_issue_code_review_observation(&association, scope)
        .await
        .unwrap(),
      Some(observation)
    );
    let state: (String, bool) =
      sqlx::query_as("SELECT status, pending_rework IS NULL FROM delivery_pr_monitors WHERE id=$1")
        .bind(claim.id)
        .fetch_one(&database.pool)
        .await
        .unwrap();
    assert_eq!(state, ("finished".to_owned(), true));
    database.cleanup().await;
  }

  #[tokio::test]
  #[ignore = "requires an explicitly configured disposable PostgreSQL service"]
  async fn a_due_pr_is_polled_while_another_pr_uses_the_only_rework_slot() {
    let database = crate::runtime::postgres_test_support::TestDatabase::migrated().await;
    let cancellation = CancellationToken::new();
    let worker = test_worker(&database.pool, Duration::from_secs(2), cancellation.clone());
    let audit = MutationAuditContext::try_from(&worker.context).unwrap();
    let first = seed_waiting_pr(&worker, "slow-rework").await;
    let at = SystemFactoryExecutionClock.now().unwrap();
    let until = monitor_deadline(at, Duration::from_secs(30)).unwrap();
    let claimed = worker
      .store
      .claim_pr_monitors(audit.security_scope(), at, until, 1)
      .await
      .unwrap();
    assert_eq!(claimed[0].association, first);
    let second = seed_waiting_pr(&worker, "other-repository").await;

    let release = CancellationToken::new();
    let permit = worker.rework_slots.clone().try_acquire_owned().unwrap();
    worker.track_rework(permit, {
      let release = release.clone();
      async move {
        release.cancelled().await;
        Ok(false)
      }
    });
    let at = SystemFactoryExecutionClock.now().unwrap();
    let poll = tokio::time::timeout(
      Duration::from_secs(3),
      worker.run_once(
        at,
        monitor_deadline(at, worker.scheduling.claim_lifetime()).unwrap(),
        cancellation,
      ),
    )
    .await;
    let slot_was_busy = worker.rework_slots.try_acquire().is_err();
    release.cancel();
    worker.drain_reworks().await;
    assert!(slot_was_busy, "the only rework slot must remain occupied while polling");
    assert_eq!(poll.expect("polling must progress with a rework in flight").unwrap(), 1);
    let next_due = monitor_deadline(SystemFactoryExecutionClock.now().unwrap(), Duration::from_secs(3)).unwrap();
    let settled = worker
      .store
      .claim_pr_monitors(audit.security_scope(), next_due, until, 1)
      .await
      .unwrap();
    assert_eq!(settled[0].association, second);
    assert_eq!(
      settled[0].failures, 1,
      "the second PR must have recorded its unavailable reader"
    );
    database.cleanup().await;
  }

  fn publication_observation_fixture() -> IssueCodeReviewObservation {
    serde_json::from_value(serde_json::json!({
      "selection": {
        "source": {
          "installation":{"identity":"forge","version":"v1","digest":"01".repeat(32)},
          "capability":{"identity":"review","version":"v1","digest":"02".repeat(32)},
          "configuration":{"identity":"read","version":"v1","digest":"03".repeat(32)},
          "resource":{"identity":"repository","version":"v1","digest":"04".repeat(32)}
        },
        "item":{"resource":"native","item":"1"}
      },
      "observed_at": Timestamp::from_unix_millis(100).unwrap(),
      "state":"open","head":"old-head",
    }))
    .unwrap()
  }

  #[test]
  fn monitoring_defers_provider_errors_and_blocks_revoked_grants() {
    let settings = settings();
    let expired = PrCheckReadError::PageBudgetExhausted;
    let limited = PrCheckReadError::Read(ApplicationError::SourceDependency {
      class: WorkSourceFailure::RateLimited,
      retry_after_millis: Some(12_000),
    });
    let revoked = PrCheckReadError::Read(ApplicationError::capability_unavailable());
    let (poll, delay) = settings.defer(2, &expired);
    assert!(matches!(poll, PrMonitorPoll::Unavailable));
    assert_eq!(delay, 4_000);
    assert_eq!(settings.defer(100, &expired).1, 8_000);
    assert_eq!(settings.defer(2, &limited).1, 12_000);
    assert!(matches!(settings.defer(0, &revoked).0, PrMonitorPoll::Blocked));
  }
}
