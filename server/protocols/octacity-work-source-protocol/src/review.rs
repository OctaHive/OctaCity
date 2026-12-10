//! Independently authorized, read-only code review observations.
use crate::*;
use std::{
  collections::BTreeSet,
  num::{NonZeroU32, NonZeroU64},
};

/// Original metadata and display-only check protocol.
pub const PROTOCOL_VERSION: u16 = 1;
/// Head-scoped human reviews and check provenance protocol.
pub const HEAD_SCOPED_PROTOCOL_VERSION: u16 = 2;
/// Maximum UTF-8 bytes retained from a submitted review body.
pub const MAX_REVIEW_BODY_BYTES: usize = 4096;
/// Maximum inline findings in one human review page.
pub const MAX_REVIEW_FINDINGS: u16 = 100;
/// One bounded read or cancellation, without publication or merge operations.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
  /// Selected review protocol version.
  pub protocol_version: u16,
  /// Original process correlation.
  pub request_id: String,
  /// Read-only operation.
  pub command: Command,
}
/// Closed review reader operations.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(
  tag = "operation",
  content = "payload",
  rename_all = "snake_case",
  deny_unknown_fields
)]
pub enum Command {
  /// Observe one repository-scoped native review identity.
  Observe(Box<Intent>),
  /// Read one bounded page of checks for the original head.
  Checks(Box<Intent>),
  /// Enumerate checks for a workflow evidence pass.
  WorkflowChecks(Box<Intent>),
  /// Read one page of jobs in a suite from the same workflow evidence pass.
  WorkflowJobs(Box<WorkflowJobsIntent>),
  /// Read one bounded page of submitted human decisions for the exact current head.
  Reviews(Box<Intent>),
  /// Resolve only current installed repository read authority, without provider I/O.
  Authorize(Box<Intent>),
  /// Stop only the original read.
  Cancel {
    /// Original trusted read identity.
    target_read_id: String,
  },
}
/// Exact installed repository authority and caller-narrowed read bounds.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
  /// Stable server-owned read identity.
  pub read_id: String,
  /// Exact installed profile digest.
  pub configuration_digest: String,
  /// Separately authorized code repository, never a ticket container grant.
  pub resource: ResourceAccess,
  /// Provider-native review key within the exact repository.
  pub item_id: String,
  /// Original head when reading head-scoped facts.
  pub head: Option<String>,
  /// Installed destination ceiling.
  pub network_hosts: Vec<String>,
  /// Opaque continuation, never network authority.
  pub cursor: Option<String>,
  /// Maximum records per page, at most 100.
  pub max_items: u16,
  /// Encoded response ceiling, at most 4 MiB.
  pub max_page_bytes: u32,
}
impl Intent {
  /// Validates independent authority and bounded input before private grant resolution.
  pub fn validate(&self) -> Result<(), ProtocolError> {
    digest(&self.read_id)?;
    digest(&self.configuration_digest)?;
    self.resource.validate(CredentialClass::RepositoryRead)?;
    field(&self.item_id)?;
    if let Some(head) = &self.head {
      field(head)?;
    }
    common::require_network_hosts(&self.network_hosts).map_err(|_| ProtocolError::Invalid)?;
    if let Some(cursor) = &self.cursor {
      common::require_bounded_text(cursor, source::MAX_CURSOR_BYTES).map_err(|_| ProtocolError::Invalid)?;
    }
    if !(1..=source::MAX_ITEMS).contains(&self.max_items)
      || !(1..=MAX_RESPONSE_BYTES as u32).contains(&self.max_page_bytes)
    {
      return Err(ProtocolError::Invalid);
    }
    Ok(())
  }
  /// Exact response scope, excluding private handles.
  pub fn subject(&self) -> Subject {
    Subject {
      read_id: self.read_id.clone(),
      configuration_digest: self.configuration_digest.clone(),
      resource_id: self.resource.resource_id.clone(),
      item_id: self.item_id.clone(),
    }
  }
}
/// Repository-scoped request for jobs in one check suite.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowJobsIntent {
  /// Original repository, review, head and read bounds.
  pub read: Intent,
  /// Native suite observed during the same check pass.
  pub suite_id: String,
}

/// Correlation binding facts to their original installed repository and native review.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Subject {
  /// Original trusted read.
  pub read_id: String,
  /// Exact installed profile.
  pub configuration_digest: String,
  /// Original native code repository.
  pub resource_id: String,
  /// Original repository-scoped review key.
  pub item_id: String,
}
/// Provider-neutral lifecycle fact, never an Issue transition.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
  /// Open review.
  Open,
  /// Closed without merge.
  Closed,
  /// Provider reports a completed merge.
  Merged,
}
/// Bounded optional metadata; absent fields remain unknown.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Facts {
  /// Safe title.
  pub title: Option<String>,
  /// Display number, not repository authority.
  pub number: Option<String>,
  /// Provider navigation hint, not read authority.
  pub url: Option<String>,
  /// Safe public author identifier.
  pub author: Option<String>,
  /// Observed lifecycle, if supported.
  pub state: Option<State>,
  /// Draft status, if supported.
  pub draft: Option<bool>,
  /// Original immutable head revision.
  pub head: Option<String>,
  /// Original immutable base revision.
  pub base: Option<String>,
  /// Changed file count, if supported.
  pub changed_files: Option<u64>,
  /// Added line count, if supported.
  pub additions: Option<u64>,
  /// Deleted line count, if supported.
  pub deletions: Option<u64>,
  /// Optional bounded review summary, never an acceptance decision.
  pub review: Option<String>,
  /// Optional bounded checks summary, never an acceptance decision.
  pub checks: Option<String>,
}
impl Facts {
  fn validate(&self) -> Result<(), ProtocolError> {
    for value in [
      &self.title,
      &self.number,
      &self.url,
      &self.author,
      &self.head,
      &self.base,
      &self.review,
      &self.checks,
    ]
    .into_iter()
    .flatten()
    {
      field(value)?;
    }
    Ok(())
  }
}
/// One bounded read result.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Observation {
  /// Exact original scope.
  pub subject: Subject,
  /// Supported public facts.
  pub facts: Facts,
}
/// Correlated terminal response.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Response {
  /// Selected review protocol.
  pub protocol_version: u16,
  /// Original request correlation.
  pub request_id: String,
  /// Safe normalized result.
  pub outcome: Outcome,
}
/// Closed read outcomes; no arbitrary provider DTO or diagnostic text.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "status", content = "payload", rename_all = "snake_case", deny_unknown_fields)]
pub enum Outcome {
  /// One review observation.
  Observed(Observation),
  /// One original-head check page; continuation means incomplete facts.
  Checks(CheckPage),
  /// One bounded page of workflow job facts.
  WorkflowJobs(WorkflowJobsPage),
  /// One current-head human review page; continuation means incomplete facts.
  Reviews(ReviewPage),
  /// Current installed repository read grant.
  Authorized(Subject),
  /// Same-read cancellation acknowledgement.
  Acknowledged {
    /// Original trusted read identity.
    read_id: String,
  },
  /// Closed failure category, distinct from unsupported metadata.
  Failure(Failure),
}
impl Request {
  /// Checks the closed role and input scope.
  pub fn validate(&self) -> Result<(), ProtocolError> {
    if !matches!(self.protocol_version, PROTOCOL_VERSION | HEAD_SCOPED_PROTOCOL_VERSION)
      || (matches!(
        self.command,
        Command::Reviews(_) | Command::WorkflowChecks(_) | Command::WorkflowJobs(_)
      ) && self.protocol_version != HEAD_SCOPED_PROTOCOL_VERSION)
    {
      return Err(ProtocolError::IncompatibleVersion);
    }
    field(&self.request_id)?;
    match &self.command {
      Command::Observe(intent) | Command::Authorize(intent) => {
        intent.validate()?;
        if intent.cursor.is_some() || intent.head.is_some() {
          return Err(ProtocolError::Invalid);
        }
        Ok(())
      }
      Command::Checks(intent) | Command::WorkflowChecks(intent) | Command::Reviews(intent) => {
        intent.validate()?;
        field(intent.head.as_deref().ok_or(ProtocolError::Invalid)?)
      }
      Command::WorkflowJobs(intent) => {
        intent.read.validate()?;
        field(intent.read.head.as_deref().ok_or(ProtocolError::Invalid)?)?;
        field(&intent.suite_id)
      }
      Command::Cancel { target_read_id } => digest(target_read_id),
    }
  }
}
impl Response {
  /// Rejects responses belonging to another request, profile, repository or review.
  pub fn validate_for(&self, request: &Request) -> Result<(), ProtocolError> {
    common::require_correlation(
      self.protocol_version,
      &self.request_id,
      request.protocol_version,
      &request.request_id,
    )
    .map_err(|_| ProtocolError::Invalid)?;
    match (&self.outcome, &request.command) {
      (Outcome::Failure(failure), _) => failure.validate(),
      (Outcome::Observed(observation), Command::Observe(intent)) if observation.subject == intent.subject() => {
        observation.facts.validate()
      }
      (Outcome::Authorized(subject), Command::Authorize(intent)) if *subject == intent.subject() => Ok(()),
      (Outcome::Acknowledged { read_id }, Command::Cancel { target_read_id }) if read_id == target_read_id => Ok(()),
      (Outcome::Checks(page), Command::Checks(intent) | Command::WorkflowChecks(intent)) => {
        validate_page(
          intent,
          &page.subject,
          &page.head,
          page.items.len(),
          page.next_cursor.as_deref(),
        )?;
        let head_scoped = request.protocol_version == HEAD_SCOPED_PROTOCOL_VERSION;
        if head_scoped != page.coverage.is_some() {
          return Err(ProtocolError::Invalid);
        }
        if let Some(coverage) = &page.coverage {
          coverage.validate(intent, page.items.len(), page.next_cursor.is_some())?;
        }
        let mut ids = BTreeSet::new();
        for check in &page.items {
          field(&check.id)?;
          field(&check.name)?;
          for value in [&check.producer, &check.producer_id, &check.url].into_iter().flatten() {
            field(value)?;
          }
          if !ids.insert(&check.id)
            || (check.state != CheckState::Completed && check.conclusion.is_some())
            || (!head_scoped && check.producer_id.is_some())
            || (head_scoped != check.attempt.is_some())
          {
            return Err(ProtocolError::Invalid);
          }
          if let Some(attempt) = &check.attempt {
            if let Some(suite) = &attempt.suite_id {
              field(suite)?;
            }
            if let Some((started, completed)) = attempt.started_at_micros.zip(attempt.completed_at_micros)
              && completed < started
            {
              return Err(ProtocolError::Invalid);
            }
          }
        }
        Ok(())
      }
      (Outcome::WorkflowJobs(page), Command::WorkflowJobs(intent)) => {
        validate_page(
          &intent.read,
          &page.subject,
          &page.head,
          page.items.len(),
          page.next_cursor.as_deref(),
        )?;
        if page.suite_id != intent.suite_id {
          return Err(ProtocolError::Invalid);
        }
        page
          .coverage
          .validate(&intent.read, page.items.len(), page.next_cursor.is_some())?;
        if let Some(run) = &page.run {
          field(&run.workflow_id)?;
          field(&run.event)?;
        } else if page.coverage.total_count != 0 {
          return Err(ProtocolError::Invalid);
        }
        let mut ids = BTreeSet::new();
        let mut check_ids = BTreeSet::new();
        for job in &page.items {
          if !ids.insert(job.id) {
            return Err(ProtocolError::Invalid);
          }
          if let Some(check) = &job.check {
            field(&check.id)?;
            field(&check.name)?;
            if !check_ids.insert(&check.id) {
              return Err(ProtocolError::Invalid);
            }
          }
        }
        Ok(())
      }
      (Outcome::Reviews(page), Command::Reviews(intent)) => {
        validate_page(
          intent,
          &page.subject,
          &page.head,
          page.items.len(),
          page.next_cursor.as_deref(),
        )?;
        let mut ids = BTreeSet::new();
        let mut findings = BTreeSet::new();
        for item in &page.items {
          field(&item.id)?;
          field(&item.reviewer_id)?;
          if !ids.insert(&item.id) {
            return Err(ProtocolError::Invalid);
          }
          if item.state != ReviewState::ChangesRequested && (item.body.is_some() || !item.findings.is_empty()) {
            return Err(ProtocolError::Invalid);
          }
          if let Some(body) = &item.body {
            validate_review_body(body)?;
          }
          for finding in &item.findings {
            finding.validate()?;
            if !findings.insert(&finding.id) {
              return Err(ProtocolError::Invalid);
            }
            if findings.len() > usize::from(MAX_REVIEW_FINDINGS) {
              return Err(ProtocolError::LimitExceeded);
            }
          }
        }
        Ok(())
      }
      _ => Err(ProtocolError::Invalid),
    }
  }
}

fn validate_page(
  intent: &Intent,
  subject: &Subject,
  head: &str,
  count: usize,
  next_cursor: Option<&str>,
) -> Result<(), ProtocolError> {
  if *subject != intent.subject() || Some(head) != intent.head.as_deref() {
    return Err(ProtocolError::Invalid);
  }
  if count > usize::from(intent.max_items) {
    return Err(ProtocolError::LimitExceeded);
  }
  if let Some(cursor) = next_cursor {
    common::require_bounded_text(cursor, source::MAX_CURSOR_BYTES).map_err(|_| ProtocolError::Invalid)?;
  }
  Ok(())
}

/// Bounded multiline reference text from an authorized submitted review.
pub fn validate_review_body(body: &str) -> Result<(), ProtocolError> {
  if body.len() > MAX_REVIEW_BODY_BYTES {
    return Err(ProtocolError::LimitExceeded);
  }
  if body.is_empty() || body.chars().any(|c| c.is_control() && !matches!(c, '\n' | '\t')) {
    return Err(ProtocolError::Invalid);
  }
  Ok(())
}

/// Repository permission independently observed after reading a review.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewPermission {
  /// The provider confirmed repository read access.
  Read,
  /// The provider confirmed repository write access.
  Write,
  /// The provider confirmed repository administration access.
  Admin,
}

/// Closed submitted human review state. Review policy is owned by the caller.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewState {
  /// Human reviewer requested changes.
  ChangesRequested,
  /// Human reviewer approved the head.
  Approved,
  /// Provider dismissed a submitted review.
  Dismissed,
}

/// One submitted human review observed for the page's original head.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HumanReview {
  /// Stable native review identity.
  pub id: String,
  /// Stable native human account identity.
  pub reviewer_id: String,
  /// Current provider-reported repository access, before caller policy.
  pub permission: ReviewPermission,
  /// Submitted review state.
  pub state: ReviewState,
  /// Provider submission time in microseconds since the Unix epoch.
  pub submitted_at_micros: u64,
  /// Bounded change-request text for reference.
  pub body: Option<String>,
  /// Bounded inline comments authored as part of this submitted review.
  pub findings: Vec<ReviewFinding>,
}

/// One inline finding on a repository-relative path in the reviewed diff.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewFinding {
  /// Stable native comment identity.
  pub id: String,
  /// Repository-relative file path.
  pub path: String,
  /// Line number when available, counted from one.
  pub line: Option<NonZeroU64>,
  /// The side of the diff containing the line, when available.
  pub side: Option<ReviewSide>,
  /// Bounded comment text for reference.
  pub body: String,
}

impl ReviewFinding {
  fn validate(&self) -> Result<(), ProtocolError> {
    field(&self.id)?;
    field(&self.path)?;
    if self.path.contains('\\')
      || self.path.as_bytes().get(1) == Some(&b':')
      || self.path.split('/').any(|part| matches!(part, "" | "." | ".."))
      || self.side.is_some() && self.line.is_none()
    {
      return Err(ProtocolError::Invalid);
    }
    validate_review_body(&self.body)
  }
}

/// Side of a diff containing a review finding.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewSide {
  /// Base side of the diff.
  Left,
  /// Candidate side of the diff.
  Right,
}

/// One bounded page of human reviews, correlated to the original read and head.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ReviewPage {
  /// Original scope.
  pub subject: Subject,
  /// Exact current head verified for this read.
  pub head: String,
  /// Human decisions with verified scope and current repository access.
  pub items: Vec<HumanReview>,
  /// Opaque continuation; a page alone does not establish full review coverage.
  pub next_cursor: Option<String>,
}

/// Normalized check lifecycle; unknown facts never imply success.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckState {
  /// Waiting to run.
  Pending,
  /// Running.
  Running,
  /// Provider reports completion; conclusion can remain unavailable.
  Completed,
  /// Unsupported provider state.
  Unknown,
}
/// One supported public check fact, with no logs, outputs or private annotations.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
  /// Stable native check identity.
  pub id: String,
  /// Safe display name.
  pub name: String,
  /// Visible producer, if supported.
  pub producer: Option<String>,
  /// Stable producer identity from the provider, available in the head-scoped protocol.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub producer_id: Option<String>,
  /// Provider chronology for the exact attempt, available in the head-scoped protocol.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub attempt: Option<CheckAttempt>,
  /// Normalized lifecycle.
  pub state: CheckState,
  /// Supported terminal conclusion; absence remains unknown.
  pub conclusion: Option<Conclusion>,
  /// Safe navigation hint, never read authority.
  pub url: Option<String>,
}
/// Native check attempt facts. Missing times provide no relative order.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckAttempt {
  /// Provider identity of the check suite when available.
  pub suite_id: Option<String>,
  /// Start time in microseconds since the Unix epoch.
  pub started_at_micros: Option<u64>,
  /// Completion time in microseconds since the Unix epoch.
  pub completed_at_micros: Option<u64>,
}
/// One bounded workflow jobs page, including jobs without matching check proof.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowJobsPage {
  /// Original read scope.
  pub subject: Subject,
  /// Exact original review head.
  pub head: String,
  /// Native suite chosen by the caller.
  pub suite_id: String,
  /// Confirmed run for this suite, when one exists.
  pub run: Option<CheckWorkflowRun>,
  /// Normalized jobs in this page, before filtering by check ID.
  pub items: Vec<WorkflowJob>,
  /// One-based page and the provider's total job count.
  pub coverage: CheckCoverage,
  /// Opaque continuation within this suite.
  pub next_cursor: Option<String>,
}

/// One provider job in the confirmed run.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowJob {
  /// Native job identity used to detect duplicate records.
  pub id: NonZeroU64,
  /// Exact check reported for this job, if verified.
  pub check: Option<WorkflowJobCheck>,
}

/// Normalized identity needed to bind a check to a workflow job.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkflowJobCheck {
  /// Exact native check run identity.
  pub id: String,
  /// Name from the Jobs API.
  pub name: String,
  /// Provider-assigned attempt number of the exact job, when available.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub attempt: Option<NonZeroU32>,
}
/// Verified scope and sequence of a workflow run.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckWorkflowRun {
  /// Stable native run identity across job pages.
  pub id: NonZeroU64,
  /// Stable workflow identity within the native repository.
  pub workflow_id: String,
  /// Native event that triggered the workflow.
  pub event: String,
  /// Provider association with the exact review.
  pub review: WorkflowReview,
  /// Provider-assigned run number within the workflow.
  pub number: NonZeroU64,
}

/// Scope of a workflow run relative to the review being read.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkflowReview {
  /// The provider lists the exact review.
  Current,
  /// The provider lists other reviews and the exact review is absent.
  Other,
  /// The provider has not established the review association.
  Unknown,
}
/// Closed supported conclusions; none is an OctaCity acceptance decision.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Conclusion {
  /// Provider reports success.
  Success,
  /// Provider reports failure.
  Failure,
  /// Provider reports cancellation.
  Cancelled,
  /// Provider reports skipped work.
  Skipped,
  /// Provider reports a neutral outcome.
  Neutral,
  /// Provider reports timeout.
  TimedOut,
  /// Provider requires action.
  ActionRequired,
  /// Provider reports stale completion.
  Stale,
}
/// Bounded checks for exactly one original review head.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckPage {
  /// Original scope.
  pub subject: Subject,
  /// Immutable original head, never silently replaced with a newer head.
  pub head: String,
  /// One bounded page, potentially incomplete.
  pub items: Vec<Check>,
  /// Page position and provider-reported attempt count, available in the head-scoped protocol.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub coverage: Option<CheckCoverage>,
  /// Opaque continuation; absence means this pass ended, not acceptance.
  pub next_cursor: Option<String>,
}
/// Pagination facts for the verified head-scoped check result.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CheckCoverage {
  /// One-based position of this page.
  pub page: NonZeroU32,
  /// Provider-reported count of check attempts in the uncapped result.
  pub total_count: u64,
}

impl CheckCoverage {
  fn validate(&self, intent: &Intent, count: usize, has_next: bool) -> Result<(), ProtocolError> {
    let page = self.page.get();
    let through_page = u64::from(page - 1) * u64::from(intent.max_items) + count as u64;
    if (page == 1) != intent.cursor.is_none()
      || through_page > self.total_count
      || (through_page < self.total_count) != has_next
      || (has_next && count != usize::from(intent.max_items))
      || (page > 1 && count == 0)
    {
      return Err(ProtocolError::Invalid);
    }
    Ok(())
  }
}
impl Command {
  /// Read intent, absent for same-read cancellation.
  pub fn intent(&self) -> Option<&Intent> {
    match self {
      Self::Observe(intent)
      | Self::Checks(intent)
      | Self::WorkflowChecks(intent)
      | Self::Reviews(intent)
      | Self::Authorize(intent) => Some(intent),
      Self::WorkflowJobs(intent) => Some(&intent.read),
      Self::Cancel { .. } => None,
    }
  }
}
