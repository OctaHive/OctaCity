//! Optional installed review reads; no store, task intake or background poller.
use super::pr_check_reconciliation::{PrCheckCoverageError, PrCheckJobs, PrCheckPass, PrCheckReconciliation};
use octacity_server_application::*;
use octacity_server_domain::{ImmutableRevision, ProjectId, RepositoryId};
use octacity_server_factory::*;
use octacity_server_store::{IssueCodeReviewRepositoryVisibility, PrReworkTrigger};
use octacity_server_work_source::WorkAdapterRegistry;
use octacity_work_source_protocol::{Request, ResourceAccess, Response, review};
use std::{
  collections::{BTreeMap, BTreeSet},
  num::NonZeroU16,
  sync::Arc,
  time::Duration,
};
use tokio_util::sync::CancellationToken;

/// Explicit repository reader, independently pinned and granted through existing connections.
#[derive(Clone)]
pub struct IssueCodeReviewReadProfile {
  /// Current managed repository read authority; ticket and Delivery grants do not substitute it.
  pub managed_access: ManagedIntegrationAccess,
  /// Owning Project.
  pub project_id: ProjectId,
  /// Exact installed namespace, capability, configuration and resource pins.
  pub binding: WorkSourceBinding,
  /// Explicit mapping to the local code Repository; absent mappings cannot attach candidate lineage.
  pub repository: Option<RepositoryId>,
  /// Exact frozen Delivery policy pins targeting this installed native repository.
  /// These prove destination correspondence only and never grant Delivery authority.
  pub publication_targets: Vec<ImmutableReference>,
  /// Content-verified provider executable.
  pub plugin: ImmutableReference,
  /// Exact private provider transport/repository profile.
  pub provider_configuration: FactoryDigest,
  /// Native code repository and existing opaque `vcs_read` grant handle.
  pub resource: ResourceAccess,
  /// Installed destination ceiling.
  pub network_hosts: Vec<String>,
  /// Installation owner's accepted management security partition.
  pub context: ManagementRequestContext,
  /// Maximum check records in one explicit page, at most 100.
  pub page_items: u16,
  /// Encoded normalized page ceiling, at most 4 MiB.
  pub max_page_bytes: u32,
}
/// One explicit original-head check page. Its stable read identity survives continuation/retry.
#[derive(Clone)]
pub struct ReadIssueCodeReviewChecks {
  /// Owning Project.
  pub project_id: ProjectId,
  /// Exact installed/native review selection.
  pub selection: IssueCodeReviewSelection,
  /// Original immutable head, never substituted with the current remote head.
  pub head: octacity_server_domain::ImmutableRevision,
  /// Server-owned identity of this paging pass.
  pub read_id: FactoryDigest,
  /// Private opaque continuation within this original pass.
  pub continuation: Option<String>,
  /// Caller-narrowed records per page.
  pub limit: u16,
}

/// Failure to establish the required checks for one exact head.
#[derive(Debug, thiserror::Error)]
pub enum PrCheckReadError {
  /// Repository authorization, provider or process-host failure.
  #[error(transparent)]
  Read(#[from] ApplicationError),
  /// The available pages disagree or do not cover the whole check pass.
  #[error(transparent)]
  Coverage(#[from] PrCheckCoverageError),
  /// The bounded pass ended while the reader still advertised another page.
  #[error("pull request check page budget exhausted")]
  PageBudgetExhausted,
}

/// One fully reconciled observation and its eligible native event identities.
pub(in crate::runtime) struct DeliveryPrPoll {
  pub(in crate::runtime) observation: IssueCodeReviewObservation,
  /// Feedback collected before the closing or replacement metadata read.
  pub(in crate::runtime) earlier: Option<Box<IssueCodeReviewObservation>>,
  pub(in crate::runtime) triggers: Vec<PrReworkTrigger>,
  /// Remediation text keyed by an eligible native event, bound to this poll's exact head.
  pub(in crate::runtime) feedback: BTreeMap<FactoryDigest, Vec<FactorySafeText>>,
}

struct LatestReview {
  submitted_at_micros: u64,
  state: Option<review::ReviewState>,
  rework_id: Option<u64>,
  feedback: Vec<FactorySafeText>,
}

/// Bounded explicit observations over the common verified Work adapter process host.
/// Construction and retained-data queries never dispatch a process or start a worker.
pub struct HostedIssueCodeReviewObservations {
  registry: Arc<WorkAdapterRegistry>,
  profiles: Vec<IssueCodeReviewReadProfile>,
  clock: Arc<dyn FactoryExecutionClock>,
  timeout: Duration,
  grace: Duration,
  cancellation: CancellationToken,
}
impl HostedIssueCodeReviewObservations {
  /// Installs finite profiles without acquiring credentials or contacting providers.
  pub fn new(
    registry: Arc<WorkAdapterRegistry>,
    profiles: Vec<IssueCodeReviewReadProfile>,
    clock: Arc<dyn FactoryExecutionClock>,
    timeout: Duration,
    grace: Duration,
    cancellation: CancellationToken,
  ) -> Result<Self, ApplicationError> {
    if timeout.is_zero() || grace.is_zero() || profiles.len() > MAX_FACTORY_EXECUTOR_BINDINGS {
      return Err(ApplicationError::invalid());
    }
    for (index, profile) in profiles.iter().enumerate() {
      if profile.publication_targets.len() > MAX_FACTORY_EXECUTOR_BINDINGS
        || (profile.repository.is_none() && !profile.publication_targets.is_empty())
        || profile
          .publication_targets
          .iter()
          .enumerate()
          .any(|(i, target)| profile.publication_targets[..i].contains(target))
      {
        return Err(ApplicationError::invalid());
      }
      profile
        .intent("validation", FactoryDigest::from_bytes([0; 32]))
        .validate()
        .map_err(|_| ApplicationError::invalid())?;
      if profiles[..index]
        .iter()
        .any(|other| other.project_id == profile.project_id && other.binding == profile.binding)
      {
        return Err(ApplicationError::invalid());
      }
    }
    Ok(Self {
      registry,
      profiles,
      clock,
      timeout,
      grace,
      cancellation,
    })
  }
  /// Reads one bounded original-head page under current repository authority.
  /// A retry hint is returned through the existing dependency error; no retry or polling is scheduled.
  pub async fn read_checks(
    &self,
    context: &ManagementRequestContext,
    request: ReadIssueCodeReviewChecks,
  ) -> Result<review::CheckPage, ApplicationError> {
    self
      .read_checks_until(context, request, tokio::time::Instant::now() + self.timeout)
      .await
  }

  /// Reads one bounded v2 pass and assesses the configured required checks for its exact head.
  pub async fn read_rework_checks(
    &self,
    context: &ManagementRequestContext,
    request: ReadIssueCodeReviewChecks,
    policy: &RequiredPrChecks,
    max_pages: NonZeroU16,
  ) -> Result<PrCheckReconciliation, PrCheckReadError> {
    self
      .read_rework_checks_until(
        context,
        request,
        policy,
        max_pages,
        tokio::time::Instant::now() + self.timeout,
      )
      .await
  }

  async fn read_rework_checks_until(
    &self,
    context: &ManagementRequestContext,
    request: ReadIssueCodeReviewChecks,
    policy: &RequiredPrChecks,
    max_pages: NonZeroU16,
    deadline: tokio::time::Instant,
  ) -> Result<PrCheckReconciliation, PrCheckReadError> {
    if request.limit == 0 || request.continuation.is_some() {
      return Err(ApplicationError::invalid().into());
    }
    let profile = self.profile(context, request.project_id, &request.selection)?;
    let mut intent = profile.checks_intent(request);
    let mut pass = PrCheckPass::new(&intent)?;
    for _ in 0..max_pages.get() {
      let page = self
        .check_page(
          profile,
          review::Command::WorkflowChecks(Box::new(intent.clone())),
          review::HEAD_SCOPED_PROTOCOL_VERSION,
          deadline,
        )
        .await?;
      let Some(next) = pass.push(page)? else {
        intent.cursor = None;
        for suite_id in pass.suites() {
          let jobs = self
            .read_workflow_jobs(profile, intent.clone(), suite_id, &mut pass, deadline)
            .await?;
          pass.add_jobs(jobs)?;
        }
        return Ok(pass.finish(policy)?);
      };
      intent.cursor = Some(next);
    }
    Err(PrCheckReadError::PageBudgetExhausted)
  }

  pub(in crate::runtime) async fn poll_delivery_review(
    &self,
    context: &ManagementRequestContext,
    project: ProjectId,
    selection: &IssueCodeReviewSelection,
    policy: &RequiredPrChecks,
    reviewers: &BTreeSet<u64>,
    max_pages: NonZeroU16,
  ) -> Result<DeliveryPrPoll, PrCheckReadError> {
    let deadline = tokio::time::Instant::now() + self.timeout;
    let profile = self.profile(context, project, selection)?;
    let read_id = FactoryDigest::content_sha256(uuid::Uuid::new_v4().as_bytes());
    let observed_at = self.clock.now()?;
    let mut observation = self
      .read_metadata(
        profile,
        selection,
        read_id,
        Some(observed_at),
        review::HEAD_SCOPED_PROTOCOL_VERSION,
        deadline,
      )
      .await?;
    let Some(head) = open_pr_head(&observation)?.cloned() else {
      return Ok(DeliveryPrPoll {
        observation,
        earlier: None,
        triggers: vec![],
        feedback: BTreeMap::new(),
      });
    };
    let mut intent = profile.intent(selection.item.item.as_str(), read_id);
    intent.head = Some(head.as_str().to_owned());
    let (review, mut events) = self
      .read_review_summary(profile, intent, reviewers, max_pages, deadline)
      .await?;
    observation.review = Some(review);
    if !policy.is_empty() {
      let reconciled = self
        .read_rework_checks_until(
          context,
          ReadIssueCodeReviewChecks {
            project_id: project,
            selection: selection.clone(),
            head: head.clone(),
            read_id,
            continuation: None,
            limit: MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE,
          },
          policy,
          max_pages,
          deadline,
        )
        .await?;
      events.extend(reconciled.required.iter().filter_map(|(identity, result)| {
        if result.status == PrCheckStatus::TestDefect {
          let trigger = PrReworkTrigger::RequiredCheck {
            id: result.attempt_id.clone()?,
          };
          let details = FactorySafeText::new(format!("Required check failed: {}", identity.name))
            .into_iter()
            .collect();
          Some((trigger, details))
        } else {
          None
        }
      }));
      let items = reconciled
        .required
        .iter()
        .map(|(identity, result)| {
          let id = result.attempt_id.as_ref().map(ToString::to_string).unwrap_or_else(|| {
            let check = FactoryDigest::sha256(
              "octacity.required-pr-check-display.v1",
              &[
                identity.name.as_str().as_bytes(),
                identity.producer_id.as_str().as_bytes(),
                identity.workflow_id.as_str().as_bytes(),
                identity.event.as_str().as_bytes(),
              ],
            );
            format!("required/{check}")
          });
          Ok(IssueExternalCheck {
            id: id.parse().map_err(|_| ApplicationError::invalid())?,
            name: identity.name.clone(),
            producer: identity.producer_id.as_str().parse().ok(),
            required: Some(true),
            state: match result.status {
              PrCheckStatus::Passed => IssueCheckState::Pass,
              PrCheckStatus::TestDefect => IssueCheckState::Fail,
              PrCheckStatus::InfrastructureFailure => IssueCheckState::Unavailable,
              PrCheckStatus::Pending => IssueCheckState::Pending,
              PrCheckStatus::Running => IssueCheckState::Running,
              PrCheckStatus::Skipped => IssueCheckState::Skipped,
              PrCheckStatus::Cancelled => IssueCheckState::Cancelled,
              PrCheckStatus::Missing => IssueCheckState::Missing,
              PrCheckStatus::Indeterminate => IssueCheckState::Indeterminate,
            },
          })
        })
        .collect::<Result<Vec<_>, ApplicationError>>()?;
      observation.check_details = Some(IssueExternalChecks {
        source: IssueExternalCheckSource::ExternalCi,
        head,
        observed_at,
        has_more: false,
        items,
      });
    }
    if observation.draft != Some(false) {
      events.clear();
    }
    let mut earlier = None;
    if events.is_empty() {
      self.authorize_until(profile, deadline).await?;
    } else {
      // Feedback can take several requests. Recheck draft and the head under the same deadline.
      let metadata_read_id = FactoryDigest::content_sha256(uuid::Uuid::new_v4().as_bytes());
      let mut current = self
        .read_metadata(
          profile,
          selection,
          metadata_read_id,
          None,
          review::HEAD_SCOPED_PROTOCOL_VERSION,
          deadline,
        )
        .await?;
      if open_pr_head(&current)? == observation.head.as_ref() {
        current.review = observation.review;
        current.check_details = observation.check_details;
        if current.draft != Some(false) {
          events.clear();
        }
      } else {
        events.clear();
        observation.validate().map_err(ApplicationError::from)?;
        earlier = Some(Box::new(observation));
      }
      observation = current;
    }
    observation.validate().map_err(ApplicationError::from)?;
    let feedback = events
      .iter()
      .filter(|(_, notes)| !notes.is_empty())
      .map(|(trigger, notes)| (trigger.digest(), notes.clone()))
      .collect();
    Ok(DeliveryPrPoll {
      observation,
      earlier,
      triggers: events.into_iter().map(|(trigger, _)| trigger).collect(),
      feedback,
    })
  }

  async fn read_review_summary(
    &self,
    profile: &IssueCodeReviewReadProfile,
    mut intent: review::Intent,
    reviewers: &BTreeSet<u64>,
    max_pages: NonZeroU16,
    deadline: tokio::time::Instant,
  ) -> Result<(FactorySafeText, Vec<(PrReworkTrigger, Vec<FactorySafeText>)>), PrCheckReadError> {
    let mut cursors = BTreeSet::new();
    let mut reviews = BTreeSet::new();
    let mut latest = BTreeMap::<_, LatestReview>::new();
    for _ in 0..max_pages.get() {
      let review::Outcome::Reviews(page) = self
        .execute(
          profile,
          review::Command::Reviews(Box::new(intent.clone())),
          review::HEAD_SCOPED_PROTOCOL_VERSION,
          deadline,
        )
        .await?
      else {
        return Err(ApplicationError::capability_unavailable().into());
      };
      for review in page.items {
        if !reviews.insert(review.id.clone()) {
          return Err(PrCheckCoverageError::Incomplete.into());
        }
        let trigger = if review.state == review::ReviewState::ChangesRequested
          && matches!(
            review.permission,
            review::ReviewPermission::Admin | review::ReviewPermission::Write
          )
          && review
            .reviewer_id
            .parse::<u64>()
            .is_ok_and(|id| reviewers.contains(&id))
        {
          review.id.parse::<u64>().ok()
        } else {
          None
        };
        use std::collections::btree_map::Entry;
        let feedback = trigger.map_or_else(Vec::new, |_| review_feedback(&review));
        let observed = LatestReview {
          submitted_at_micros: review.submitted_at_micros,
          state: Some(review.state),
          rework_id: trigger,
          feedback,
        };
        match latest.entry(review.reviewer_id) {
          Entry::Vacant(slot) => {
            slot.insert(observed);
          }
          Entry::Occupied(mut slot) => {
            let current = slot.get_mut();
            if current.submitted_at_micros < observed.submitted_at_micros {
              *current = observed;
            } else if current.submitted_at_micros == observed.submitted_at_micros {
              if current.state != observed.state {
                current.state = None;
              }
              current.rework_id = None;
            }
          }
        }
      }
      let Some(next) = page.next_cursor else {
        let has = |state| latest.values().any(|review| review.state == Some(state));
        let summary = if has(review::ReviewState::ChangesRequested) {
          "changes_requested"
        } else if has(review::ReviewState::Approved) {
          "approved"
        } else {
          "awaiting_review"
        };
        let triggers = latest
          .into_values()
          .filter_map(|review| {
            review
              .rework_id
              .map(|id| (PrReworkTrigger::HumanReview { id }, review.feedback))
          })
          .collect();
        return Ok((summary.parse().expect("static review summary"), triggers));
      };
      if !cursors.insert(next.clone()) {
        return Err(PrCheckCoverageError::Incomplete.into());
      }
      intent.cursor = Some(next);
    }
    Err(PrCheckReadError::PageBudgetExhausted)
  }

  async fn read_workflow_jobs(
    &self,
    profile: &IssueCodeReviewReadProfile,
    read: review::Intent,
    suite_id: String,
    pass: &mut PrCheckPass,
    deadline: tokio::time::Instant,
  ) -> Result<PrCheckJobs, PrCheckReadError> {
    let mut jobs = PrCheckJobs::new(&read, suite_id.clone())?;
    let mut intent = review::WorkflowJobsIntent { read, suite_id };
    loop {
      let review::Outcome::WorkflowJobs(page) = self
        .execute(
          profile,
          review::Command::WorkflowJobs(Box::new(intent.clone())),
          review::HEAD_SCOPED_PROTOCOL_VERSION,
          deadline,
        )
        .await?
      else {
        return Err(ApplicationError::capability_unavailable().into());
      };
      let Some(next) = pass.push_jobs(&mut jobs, page)? else {
        return Ok(jobs);
      };
      intent.read.cursor = Some(next);
    }
  }

  async fn read_checks_until(
    &self,
    context: &ManagementRequestContext,
    request: ReadIssueCodeReviewChecks,
    deadline: tokio::time::Instant,
  ) -> Result<review::CheckPage, ApplicationError> {
    if request.limit == 0 {
      return Err(ApplicationError::invalid());
    }
    let profile = self.profile(context, request.project_id, &request.selection)?;
    self
      .check_page(
        profile,
        review::Command::Checks(Box::new(profile.checks_intent(request))),
        review::PROTOCOL_VERSION,
        deadline,
      )
      .await
  }
  async fn check_page(
    &self,
    profile: &IssueCodeReviewReadProfile,
    command: review::Command,
    protocol_version: u16,
    deadline: tokio::time::Instant,
  ) -> Result<review::CheckPage, ApplicationError> {
    match self.execute(profile, command, protocol_version, deadline).await? {
      review::Outcome::Checks(page) => Ok(page),
      _ => Err(ApplicationError::capability_unavailable()),
    }
  }
  fn profile(
    &self,
    context: &ManagementRequestContext,
    project: ProjectId,
    selection: &IssueCodeReviewSelection,
  ) -> Result<&IssueCodeReviewReadProfile, ApplicationError> {
    self
      .profiles
      .iter()
      .find(|profile| {
        profile.project_id == project
          && profile.context.security_scope() == context.security_scope()
          && profile.binding == selection.source
          && profile.resource.resource_id == selection.item.resource.as_str()
      })
      .ok_or_else(ApplicationError::capability_unavailable)
  }
  async fn read_metadata(
    &self,
    profile: &IssueCodeReviewReadProfile,
    selection: &IssueCodeReviewSelection,
    read_id: FactoryDigest,
    started_at: Option<octacity_server_domain::Timestamp>,
    protocol_version: u16,
    deadline: tokio::time::Instant,
  ) -> Result<IssueCodeReviewObservation, ApplicationError> {
    let review::Outcome::Observed(observation) = self
      .execute(
        profile,
        review::Command::Observe(Box::new(profile.intent(selection.item.item.as_str(), read_id))),
        protocol_version,
        deadline,
      )
      .await?
    else {
      return Err(ApplicationError::capability_unavailable());
    };
    let facts = observation.facts;
    let observation = IssueCodeReviewObservation {
      selection: selection.clone(),
      observed_at: started_at.map_or_else(|| self.clock.now(), Ok)?,
      title: safe(facts.title),
      number: safe(facts.number),
      url: safe(facts.url),
      author: safe(facts.author),
      state: facts.state.map(|state| match state {
        review::State::Open => IssueCodeReviewState::Open,
        review::State::Closed => IssueCodeReviewState::Closed,
        review::State::Merged => IssueCodeReviewState::Merged,
      }),
      draft: facts.draft,
      head: facts.head.and_then(|head| head.parse().ok()),
      base: facts.base.and_then(|base| base.parse().ok()),
      changed_files: facts.changed_files,
      additions: facts.additions,
      deletions: facts.deletions,
      review: safe(facts.review),
      checks: safe(facts.checks),
      check_details: None,
    };
    observation.validate()?;
    Ok(observation)
  }
  async fn authorize_until(
    &self,
    profile: &IssueCodeReviewReadProfile,
    deadline: tokio::time::Instant,
  ) -> Result<(), ApplicationError> {
    tokio::select! {
      biased;
      _ = self.cancellation.cancelled() => Err(dependency(WorkSourceFailure::Cancelled)),
      result = tokio::time::timeout_at(deadline, profile.managed_access.authorize_work_binding(profile.project_id, &profile.binding, &profile.plugin, &profile.resource.resource_id, octacity_server_store::IntegrationPurpose::RepositoryRead)) => result.map_err(|_| dependency(WorkSourceFailure::Timeout))?,
    }
  }
  async fn execute(
    &self,
    profile: &IssueCodeReviewReadProfile,
    command: review::Command,
    protocol_version: u16,
    deadline: tokio::time::Instant,
  ) -> Result<review::Outcome, ApplicationError> {
    self.authorize_until(profile, deadline).await?;
    let response = crate::runtime::sources::work_integration_read::execute_read(
      &self.registry,
      &profile.plugin,
      Request::Review(review::Request {
        protocol_version,
        request_id: uuid::Uuid::new_v4().to_string(),
        command,
      }),
      deadline.saturating_duration_since(tokio::time::Instant::now()),
      self.grace,
      self.cancellation.clone(),
    )
    .await?;
    self.authorize_until(profile, deadline).await?;
    match response {
      Response::Review(response) => Ok(response.outcome),
      _ => Err(ApplicationError::capability_unavailable()),
    }
  }
}
impl IssueCodeReviewReadProfile {
  fn checks_intent(&self, request: ReadIssueCodeReviewChecks) -> review::Intent {
    let mut intent = self.intent(request.selection.item.item.as_str(), request.read_id);
    intent.head = Some(request.head.as_str().to_owned());
    intent.cursor = request.continuation;
    intent.max_items = request.limit.min(self.page_items);
    intent
  }

  fn intent(&self, item_id: &str, read_id: FactoryDigest) -> review::Intent {
    review::Intent {
      read_id: read_id.to_string(),
      configuration_digest: self.provider_configuration.to_string(),
      resource: self.resource.clone(),
      item_id: item_id.into(),
      head: None,
      network_hosts: self.network_hosts.clone(),
      cursor: None,
      max_items: self.page_items,
      max_page_bytes: self.max_page_bytes,
    }
  }
}
#[async_trait::async_trait]
impl IssueCodeReviewObservations for HostedIssueCodeReviewObservations {
  async fn visibility(
    &self,
    context: &ManagementRequestContext,
    project: ProjectId,
  ) -> Result<IssueCodeReviewRepositoryVisibility, ApplicationError> {
    let mut identities = std::collections::BTreeSet::new();
    for profile in self
      .profiles
      .iter()
      .filter(|profile| profile.project_id == project && profile.context.security_scope() == context.security_scope())
    {
      let repository =
        ExternalWorkIdentity::new(profile.resource.resource_id.clone()).map_err(|_| ApplicationError::invalid())?;
      identities.insert(IssueCodeReviewSelection::repository_identity_for(
        profile.binding.installation.identity(),
        &repository,
      ));
    }
    if identities.is_empty() {
      Ok(IssueCodeReviewRepositoryVisibility::none())
    } else {
      IssueCodeReviewRepositoryVisibility::restricted(identities).map_err(|_| ApplicationError::invalid())
    }
  }
  async fn authorize(
    &self,
    context: &ManagementRequestContext,
    project: ProjectId,
    selection: &IssueCodeReviewSelection,
  ) -> Result<(), ApplicationError> {
    self
      .authorize_until(
        self.profile(context, project, selection)?,
        tokio::time::Instant::now() + self.timeout,
      )
      .await
  }
  async fn authorize_candidate(
    &self,
    context: &ManagementRequestContext,
    selection: &IssueCodeReviewSelection,
    candidate: &CandidateSubject,
  ) -> Result<(), ApplicationError> {
    let profile = self.profile(context, candidate.exact().project_id(), selection)?;
    if profile.repository != Some(candidate.exact().repository_id()) {
      return Err(ApplicationError::capability_unavailable());
    }
    self
      .authorize_until(profile, tokio::time::Instant::now() + self.timeout)
      .await
  }
  async fn authorize_publication(
    &self,
    context: &ManagementRequestContext,
    project: ProjectId,
    selection: &IssueCodeReviewSelection,
    target: &ImmutableReference,
  ) -> Result<(), ApplicationError> {
    let profile = self.profile(context, project, selection)?;
    if !profile.publication_targets.contains(target) {
      return Err(ApplicationError::capability_unavailable());
    }
    self
      .authorize_until(profile, tokio::time::Instant::now() + self.timeout)
      .await
  }
  async fn read(
    &self,
    context: &ManagementRequestContext,
    project: ProjectId,
    selection: &IssueCodeReviewSelection,
  ) -> Result<IssueCodeReviewObservation, ApplicationError> {
    let deadline = tokio::time::Instant::now() + self.timeout;
    let observed_at = self.clock.now()?;
    let profile = self.profile(context, project, selection)?;
    let read_id = FactoryDigest::content_sha256(uuid::Uuid::new_v4().as_bytes());
    let mut observation = self
      .read_metadata(
        profile,
        selection,
        read_id,
        Some(observed_at),
        review::PROTOCOL_VERSION,
        deadline,
      )
      .await?;
    if let Some(head) = &observation.head
      && let Ok(page) = self
        .read_checks_until(
          context,
          ReadIssueCodeReviewChecks {
            project_id: project,
            selection: selection.clone(),
            head: head.clone(),
            read_id,
            continuation: None,
            limit: MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE,
          },
          deadline,
        )
        .await
    {
      if page.head != head.as_str() {
        return Err(ApplicationError::invalid());
      }
      let items = page
        .items
        .into_iter()
        .map(|check| {
          Ok(IssueExternalCheck {
            id: safe(Some(check.id)).ok_or_else(ApplicationError::invalid)?,
            name: safe(Some(check.name)).ok_or_else(ApplicationError::invalid)?,
            producer: safe(check.producer),
            required: None,
            state: match (check.state, check.conclusion) {
              (review::CheckState::Pending, _) => IssueCheckState::Pending,
              (review::CheckState::Running, _) => IssueCheckState::Running,
              (review::CheckState::Completed, Some(review::Conclusion::Success)) => IssueCheckState::Pass,
              (
                review::CheckState::Completed,
                Some(review::Conclusion::Failure | review::Conclusion::TimedOut | review::Conclusion::ActionRequired),
              ) => IssueCheckState::Fail,
              (review::CheckState::Completed, Some(review::Conclusion::Cancelled)) => IssueCheckState::Cancelled,
              (review::CheckState::Completed, Some(review::Conclusion::Skipped)) => IssueCheckState::Skipped,
              _ => IssueCheckState::Indeterminate,
            },
          })
        })
        .collect::<Result<Vec<_>, ApplicationError>>()?;
      observation.check_details = Some(IssueExternalChecks {
        source: IssueExternalCheckSource::ExternalCi,
        head: head.clone(),
        observed_at,
        has_more: page.next_cursor.is_some(),
        items,
      });
    }
    self.authorize_until(profile, deadline).await?;
    observation.validate()?;
    Ok(observation)
  }
}
fn safe(value: Option<String>) -> Option<FactorySafeText> {
  value.and_then(|value| value.parse().ok())
}
fn review_feedback(review: &review::HumanReview) -> Vec<FactorySafeText> {
  let findings = review.findings.iter().map(|finding| {
    let mut location = finding.path.clone();
    if let Some(line) = finding.line {
      location.push_str(&format!(":{line}"));
    }
    if let Some(side) = finding.side {
      location.push_str(match side {
        review::ReviewSide::Left => " (base)",
        review::ReviewSide::Right => " (candidate)",
      });
    }
    format!("{location}: {}", finding.body)
  });
  review
    .body
    .iter()
    .cloned()
    .chain(findings)
    .filter_map(bounded_review_note)
    .take(usize::from(octacity_server_store::MAX_REWORK_TRIGGERS))
    .collect()
}

fn bounded_review_note(text: String) -> Option<FactorySafeText> {
  use octacity_server_factory::{MAX_FACTORY_SAFE_TEXT_BYTES, contains_sensitive_material};
  let mut note = text.split_whitespace().collect::<Vec<_>>().join(" ");
  if contains_sensitive_material(&note) {
    return None;
  }
  const MARKER: &str = "…";
  if note.len() > MAX_FACTORY_SAFE_TEXT_BYTES {
    note.truncate(note.floor_char_boundary(MAX_FACTORY_SAFE_TEXT_BYTES - MARKER.len()));
    note.push_str(MARKER);
  }
  FactorySafeText::new(note).ok()
}

fn open_pr_head(observation: &IssueCodeReviewObservation) -> Result<Option<&ImmutableRevision>, ApplicationError> {
  match (observation.state, observation.head.as_ref()) {
    (Some(IssueCodeReviewState::Open), Some(head)) => Ok(Some(head)),
    (Some(IssueCodeReviewState::Closed | IssueCodeReviewState::Merged), _) => Ok(None),
    _ => Err(dependency(WorkSourceFailure::ProtocolFault)),
  }
}

fn dependency(class: WorkSourceFailure) -> ApplicationError {
  ApplicationError::SourceDependency {
    class,
    retry_after_millis: None,
  }
}
