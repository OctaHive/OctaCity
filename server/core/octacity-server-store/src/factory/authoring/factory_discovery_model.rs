use std::num::NonZeroU16;

use octacity_server_domain::{ProjectId, Timestamp};
use octacity_server_factory::{
  ExternalWorkIdentity, FactoryConfigurationId, FactoryConfigurationVersion, FactoryKey, FactoryPublicationRejection,
  FactoryRunId, FactoryRunState, FactoryRunVersion, FlowGateBinding, FlowNodeDefinition, FlowNodeRecord,
  ImmutableReference, WorkEnvelopeId,
};

use crate::factory::execution::factory_public_check_diagnostic::{class_preparation_failure, terminal_check_report};
use crate::{
  FactoryConfigurationListVisibility, FactoryRunListVisibility, FactoryTerminalCheckDiagnostics, StoreError,
  StoreInputError, StoreOperation,
};

/// Maximum current Factory Configurations returned by one Project page.
pub const MAX_FACTORY_CONFIGURATION_PAGE_SIZE: u16 = 200;
/// Maximum current Factory Runs returned by one discovery page.
pub const MAX_FACTORY_RUN_PAGE_SIZE: u16 = 200;

/// Composite position in deterministic newest-first Factory Configuration order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FactoryConfigurationPagePosition {
  /// Authoritative identity creation time.
  pub created_at: Timestamp,
  /// Stable identity used to break equal-time ties.
  pub configuration_id: FactoryConfigurationId,
}

/// Bounded Project-scoped current Factory Configuration discovery request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListProjectFactoryConfigurations {
  project_id: ProjectId,
  after: Option<FactoryConfigurationPagePosition>,
  limit: NonZeroU16,
  visibility: FactoryConfigurationListVisibility,
}

impl ListProjectFactoryConfigurations {
  /// Constructs one validated current Factory Configuration page request.
  pub fn new(
    project_id: ProjectId,
    after: Option<FactoryConfigurationPagePosition>,
    limit: u16,
    visibility: FactoryConfigurationListVisibility,
  ) -> Result<Self, StoreError> {
    let limit = NonZeroU16::new(limit)
      .filter(|limit| limit.get() <= MAX_FACTORY_CONFIGURATION_PAGE_SIZE)
      .ok_or(StoreError::invalid(
        StoreOperation::ListProjectFactoryConfigurations,
        StoreInputError::InvalidFactoryConfigurationPageSize,
      ))?;
    Ok(Self {
      project_id,
      after,
      limit,
      visibility,
    })
  }

  /// Returns the owning Project.
  #[must_use]
  pub const fn project_id(&self) -> ProjectId {
    self.project_id
  }

  /// Returns the exclusive continuation position.
  #[must_use]
  pub const fn after(&self) -> Option<FactoryConfigurationPagePosition> {
    self.after
  }

  /// Returns the validated positive page size.
  #[must_use]
  pub const fn limit(&self) -> NonZeroU16 {
    self.limit
  }

  /// Returns authorization-derived visibility.
  #[must_use]
  pub const fn visibility(&self) -> &FactoryConfigurationListVisibility {
    &self.visibility
  }
}

/// Safe current immutable Factory Configuration facts used by discovery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurrentFactoryConfigurationSummary {
  /// Stable configuration identity.
  pub id: FactoryConfigurationId,
  /// Owning Project identity.
  pub project_id: ProjectId,
  /// Current immutable version.
  pub version: FactoryConfigurationVersion,
  /// Whether new Work may select the current version.
  pub enabled: bool,
  /// Display name of the exact root Flow pinned to this configuration version, if named.
  pub flow_name: Option<String>,
  /// Authoritative identity creation time.
  pub created_at: Timestamp,
  /// Authoritative current-version publication time.
  pub published_at: Timestamp,
}

impl CurrentFactoryConfigurationSummary {
  /// Returns this summary's deterministic newest-first position.
  #[must_use]
  pub const fn page_position(&self) -> FactoryConfigurationPagePosition {
    FactoryConfigurationPagePosition {
      created_at: self.created_at,
      configuration_id: self.id,
    }
  }
}

/// One deterministic page of visible current Factory Configurations.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CurrentFactoryConfigurationPage {
  /// Matching visible count before cursor pagination.
  pub total: u64,
  /// Current summaries in deterministic newest-first order.
  pub items: Vec<CurrentFactoryConfigurationSummary>,
  /// Exclusive continuation position when another item exists.
  pub next_cursor: Option<FactoryConfigurationPagePosition>,
}

/// Exact optional predicates applied after visibility and before ordering.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct FactoryRunFilter {
  /// Exact Factory Configuration identity, when selected.
  pub configuration_id: Option<FactoryConfigurationId>,
  /// Exact Work Source adapter kind, when selected.
  pub source: Option<FactoryKey>,
  /// Exact current lifecycle state, when selected.
  pub state: Option<FactoryRunState>,
  /// Exact authoritative disposition for the current candidate; signals do not match.
  pub decision: Option<octacity_server_factory::DecisionOutcome>,
  /// Exact current-candidate delivery state.
  pub delivery_state: Option<octacity_server_factory::DeliveryState>,
  /// Inclusive lower admission-time bound.
  pub admitted_from: Option<Timestamp>,
  /// Exclusive upper admission-time bound.
  pub admitted_before: Option<Timestamp>,
}

/// Composite position in deterministic newest-first Factory Run order.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct FactoryRunPagePosition {
  /// Authoritative Work admission time.
  pub admitted_at: Timestamp,
  /// Stable identity used to break equal-time ties.
  pub run_id: FactoryRunId,
}

/// Bounded Project-scoped or global Factory Run discovery request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListFactoryRuns {
  project_id: Option<ProjectId>,
  filter: FactoryRunFilter,
  after: Option<FactoryRunPagePosition>,
  limit: NonZeroU16,
  visibility: FactoryRunListVisibility,
}

impl ListFactoryRuns {
  /// Constructs one validated Factory Run discovery request.
  pub fn new(
    project_id: Option<ProjectId>,
    filter: FactoryRunFilter,
    after: Option<FactoryRunPagePosition>,
    limit: u16,
    visibility: FactoryRunListVisibility,
  ) -> Result<Self, StoreError> {
    let limit = NonZeroU16::new(limit)
      .filter(|limit| limit.get() <= MAX_FACTORY_RUN_PAGE_SIZE)
      .ok_or(StoreError::invalid(
        StoreOperation::ListFactoryRuns,
        StoreInputError::InvalidFactoryRunPageSize,
      ))?;
    if filter
      .admitted_from
      .zip(filter.admitted_before)
      .is_some_and(|(from, before)| from >= before)
    {
      return Err(StoreError::invalid(
        StoreOperation::ListFactoryRuns,
        StoreInputError::InvalidFactoryRunFilter,
      ));
    }
    Ok(Self {
      project_id,
      filter,
      after,
      limit,
      visibility,
    })
  }

  /// Returns an optional Project scope; absence denotes the global collection.
  #[must_use]
  pub const fn project_id(&self) -> Option<ProjectId> {
    self.project_id
  }

  /// Returns exact predicates applied to visible rows.
  #[must_use]
  pub const fn filter(&self) -> &FactoryRunFilter {
    &self.filter
  }

  /// Returns the exclusive continuation position.
  #[must_use]
  pub const fn after(&self) -> Option<FactoryRunPagePosition> {
    self.after
  }

  /// Returns the validated positive page size.
  #[must_use]
  pub const fn limit(&self) -> NonZeroU16 {
    self.limit
  }

  /// Returns authorization-derived visibility.
  #[must_use]
  pub const fn visibility(&self) -> &FactoryRunListVisibility {
    &self.visibility
  }
}

/// Maximum active node summaries embedded in one collection item.
pub const MAX_FACTORY_RUN_SUMMARY_NODES: usize = 32;
/// Safe current facts, derived only from the common owner-verified journal.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunSummaryDiagnostics {
  /// Bounded unanswered human decisions, with the same safe context as the action queue.
  #[serde(default)]
  pub human_actions: Vec<crate::FactoryNodeActionDescription>,
  /// Safe historical execution coordinates and resource ceilings for the failure.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub failure_context: Option<crate::FactoryExecutionFailureContext>,
  /// Exact admitted repository base, or no VCS base for Project/input Work.
  pub base_revision: Option<octacity_server_domain::ImmutableRevision>,
  /// Latest exact candidate; no subject is inferred from prose or logical node names.
  pub candidate: Option<octacity_server_factory::CandidateSubject>,
  /// Bounded active attempts in stable Flow/cycle/node/attempt order.
  pub current_nodes: Vec<FactoryRunNodeSummary>,
  /// Total active attempts before truncating their summaries.
  pub active_node_count: u64,
  /// Current authoritative aggregate consumption and its admission-time ceiling.
  pub budget: FactoryRunBudgetSummary,
  /// Latest disposition for this exact current candidate, independently of signals.
  pub latest_decision: Option<FactoryRunDecisionSummary>,
  /// Latest delivery for this exact current candidate.
  pub delivery: Option<FactoryRunDeliverySummary>,
  /// Latest unresolved execution failure, without rejected result contents.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub execution_failure: Option<FactoryRunFailureSummary>,
  /// First active retained implementation wait in stable node order.
  /// All affected attempts also expose their wait reason through node diagnostics.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub execution_unavailable: Option<FactoryRunNodeSummary>,
  /// First active publication recovering an uncertain result in stable node order.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub publication_recovery: Option<FactoryRunPublicationRecovery>,
  /// Frozen input contract rejected the selected data before a node attempt was created.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub input_rejection: Option<crate::FactoryFlowInputRejection>,
  /// Payload-free permanent Flow failure, including failures before an attempt exists.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub flow_failure: Option<crate::FactoryFlowFailure>,
  /// Exact resolved root terminal; technical completion does not imply a successful outcome.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub completion: Option<FactoryRunCompletionSummary>,
  /// Latest escalation identity without private reason text.
  pub escalation: Option<octacity_server_factory::EscalationId>,
}

/// Safe diagnostics while the Run checks the result of an interrupted publication.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunPublicationRecovery {
  /// Exact active attempt for navigation.
  pub node_attempt_id: octacity_server_factory::NodeAttemptId,
  /// Configured step owning the publication.
  pub node: FactoryKey,
  /// Applicable timeout phase, when the interrupted call reported a timeout.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub phase: Option<octacity_server_factory::FactoryPublicationPhase>,
  /// Local preparation failure reported before the adapter was invoked.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preparation_failure: Option<octacity_server_factory::FactoryPublicationPreparationFailure>,
}

impl FactoryRunPublicationRecovery {
  /// Projects only the current public reason, leaving write evidence in the private checkpoint.
  #[must_use]
  pub fn from_action(
    node_attempt_id: octacity_server_factory::NodeAttemptId,
    node: FactoryKey,
    recovery: &crate::FactoryActionRecovery,
  ) -> Option<Self> {
    let (phase, preparation_failure) = match recovery.diagnostic_rejection() {
      octacity_server_factory::FlowResultRejection::PublicationTimedOut { phase } => (Some(*phase), None),
      octacity_server_factory::FlowResultRejection::PublicationPreparationFailed { failure } => (None, Some(*failure)),
      octacity_server_factory::FlowResultRejection::PublicationUnconfirmed => (None, None),
      _ => return None,
    };
    Some(Self {
      node_attempt_id,
      node,
      phase,
      preparation_failure,
    })
  }
}

/// Allowlisted result of a completed root Flow, without private result content.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunCompletionSummary {
  /// Configured terminal key.
  pub terminal: FactoryKey,
  /// Exact source attempt for navigation.
  pub node_attempt_id: octacity_server_factory::NodeAttemptId,
  /// Source step key.
  pub node: FactoryKey,
  /// Configured outcome key.
  pub outcome: FactoryKey,
  /// Declared outcome category; never inferred from its name.
  pub kind: octacity_server_factory::FlowOutcomeKind,
  /// Safe installed command status when its observation explains the terminal result.
  pub command_status: Option<FactoryRunCommandStatus>,
  /// Closed actionable cause, available only for a verified unavailable command environment.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preparation_failure: Option<octacity_server_factory::CommandPreparationFailure>,
  /// Reason a public Triage eligibility decision reached project review.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub triage_review_reason: Option<EligibilityReviewReason>,
  /// Closed reason from the retained pull request publication result.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub publication_failure: Option<FactoryPublicationRejection>,
  /// Successful Delivery receipt. Used for PR discovery, without granting monitor authority.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub published_pr: bool,
  /// Public, producer-redacted check failures preserved by the observation contract.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub public_check_failures: Vec<crate::FactoryPublicCheckDiagnostic>,
}
/// Bounded facts projected from an exact, public eligibility result.
#[derive(serde::Deserialize)]
pub struct FactoryEligibilityObservation {
  decision: Option<String>,
  duplicate_coverage: Option<String>,
  lookup_failure: Option<String>,
  legacy_search_failed: bool,
  deadline_expired: Option<bool>,
}

impl FactoryEligibilityObservation {
  fn supports(schema: &ImmutableReference) -> bool {
    schema.identity().as_str() == "factory.triage.eligibility_accepted"
      && matches!(schema.version().as_str(), "v3" | "v4")
  }

  fn from_payload(payload: &serde_json::Value, deadline_expired: Option<bool>) -> Self {
    Self {
      decision: payload["decision"].as_str().map(str::to_owned),
      duplicate_coverage: payload["duplicate_coverage"].as_str().map(str::to_owned),
      lookup_failure: payload["lookup"]["failure"].as_str().map(str::to_owned),
      legacy_search_failed: payload["lookup"]["observations"].as_array().is_some_and(|calls| {
        calls
          .iter()
          .any(|call| call["connection"] == "issues" && call["tool"] == "search_issues" && call["status"] == "failed")
      }),
      deadline_expired,
    }
  }

  /// Computes the compact expiry fact from the pinned public eligibility gate and its exact input.
  /// Absence means the record does not use this review contract.
  pub fn recorded_deadline_expiry(record: &FlowNodeRecord, node: &FlowNodeDefinition) -> Option<bool> {
    let outcome = node.outcome(record.outcome())?;
    let gate = node.gate()?;
    let output_schema = record.payload().schema();
    let input = record.input().payload();
    (outcome.public_result()
      && outcome.schema() == output_schema
      && Self::supports(output_schema)
      && record.outcome().as_str() == "review")
      .then(|| {
        Self::deadline_blocks(
          gate,
          record.outcome(),
          input.schema(),
          input.value(),
          output_schema,
          record.observed_at(),
        )
      })
  }

  /// Adds the previously unrecorded deadline fact from a legacy record's original JSON.
  pub fn replay_deadline(
    &mut self,
    gate: &FlowGateBinding,
    outcome: &FactoryKey,
    input_schema: &ImmutableReference,
    input: &serde_json::Value,
    output_schema: &ImmutableReference,
    observed_at: Timestamp,
  ) {
    self
      .deadline_expired
      .get_or_insert_with(|| Self::deadline_blocks(gate, outcome, input_schema, input, output_schema, observed_at));
  }

  fn deadline_blocks(
    gate: &FlowGateBinding,
    outcome: &FactoryKey,
    input_schema: &ImmutableReference,
    input: &serde_json::Value,
    output_schema: &ImmutableReference,
    observed_at: Timestamp,
  ) -> bool {
    input_schema.identity().as_str() == "factory.triage.eligibility_gate_input"
      && matches!(
        (input_schema.version().as_str(), output_schema.version().as_str()),
        ("v2", "v3") | ("v3", "v4")
      )
      && octacity_server_factory::FlowGateProgram::expired_deadline_blocks(
        gate,
        outcome,
        input,
        "/fresh_until",
        observed_at,
      )
  }
}

impl FactoryRunCompletionSummary {
  /// Adds typed reasons and explicitly public check diagnostics from an owner-verified observation.
  /// Shared by snapshot and bounded PostgreSQL discovery; private result data
  /// and unrecognized status/reason text never enter the public summary.
  /// A freshness diagnosis requires the exact recorded gate's deadline check.
  #[must_use]
  pub fn with_observation(
    mut self,
    schema: &ImmutableReference,
    payload: &serde_json::Value,
    public_result: bool,
    eligibility: Option<&FactoryEligibilityObservation>,
  ) -> Self {
    self.published_pr = self.kind == octacity_server_factory::FlowOutcomeKind::Success
      && schema.identity().as_str() == "factory.ticket-delivery.pull-request-receipt"
      && schema.version().as_str() == "v1";
    if self.kind == octacity_server_factory::FlowOutcomeKind::Failure
      && schema.identity().as_str() == "factory.ticket-delivery.pull-request-blocked"
      && schema.version().as_str() == "v1"
    {
      self.publication_failure = payload
        .get("reason")
        .and_then(|reason| serde::Deserialize::deserialize(reason).ok());
    }
    let public_failure = public_result && self.kind == octacity_server_factory::FlowOutcomeKind::Failure;
    let check_diagnostics = public_failure
      .then(|| FactoryTerminalCheckDiagnostics::from_observation(schema, payload))
      .flatten();
    if let Some(checks) = check_diagnostics {
      self.command_status = checks.command_status;
      self.preparation_failure = checks.preparation_failure;
      self.public_check_failures = checks.public_check_failures;
    } else {
      self.command_status = matches!(
        schema.identity().as_str(),
        "factory.command-observation" | "factory.review-environment"
      )
      .then(|| payload.get("status").cloned())
      .flatten()
      .and_then(|status| serde_json::from_value(status).ok());
      self.preparation_failure = (self.command_status == Some(FactoryRunCommandStatus::EnvironmentUnavailable))
        .then(|| payload.get("preparation_failure").cloned())
        .flatten()
        .and_then(|reason| serde_json::from_value(reason).ok())
        .or_else(|| {
          // Gate mappings preserve this shared, closed class-result contract.
          // It is presentation evidence only and grants no acceptance authority.
          if self.kind != octacity_server_factory::FlowOutcomeKind::Failure {
            return None;
          }
          class_preparation_failure(payload.get("classes"))
        });
      self.public_check_failures = if public_failure && terminal_check_report(schema) {
        crate::FactoryPublicCheckDiagnostic::from_report(payload.get("public_check_failures"))
      } else {
        vec![]
      };
    }
    self.triage_review_reason = eligibility
      .filter(|_| public_result && FactoryEligibilityObservation::supports(schema))
      .and_then(|facts| EligibilityReviewReason::from_observation(facts, schema, &self.outcome));
    self
  }
}
/// Safe reason from accepted Triage evidence, independent of the model's free-text assessment.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EligibilityReviewReason {
  /// A search call failed and coverage was not accepted.
  SearchFailed,
  /// Reading the Issue failed independently of duplicate search coverage.
  IssueReadFailed,
  /// Another required lookup did not complete.
  LookupFailed,
  /// The exact eligibility evidence was already expired when the gate evaluated it.
  EvidenceExpired,
  /// The search did not establish the required bounded coverage.
  CoverageUnverified,
  /// The accepted result retains no search observations.
  SearchSkipped,
  /// The bounded search passed and the assessment still requires review.
  AssessmentUncertain,
  /// The assessment requires further task information.
  NeedsInput,
}
impl EligibilityReviewReason {
  fn from_observation(
    facts: &FactoryEligibilityObservation,
    schema: &ImmutableReference,
    outcome: &FactoryKey,
  ) -> Option<Self> {
    let decision = facts.decision.as_deref()?;
    if decision != outcome.as_str() {
      return None;
    }
    let coverage = facts.duplicate_coverage.as_deref();
    if decision == "review" {
      if schema.version().as_str() == "v4" {
        match facts.lookup_failure.as_deref() {
          Some("search_failed") => return Some(Self::SearchFailed),
          Some("issue_read_failed") => return Some(Self::IssueReadFailed),
          Some("lookup_failed") => return Some(Self::LookupFailed),
          _ => {}
        }
      } else if coverage == Some("unknown") && facts.legacy_search_failed {
        return Some(Self::SearchFailed);
      }
      if facts.deadline_expired == Some(true) {
        return Some(Self::EvidenceExpired);
      }
    }
    match (decision, coverage?) {
      ("needs_input", "complete" | "unknown" | "not_checked") => Some(Self::NeedsInput),
      ("review", "complete") => Some(Self::AssessmentUncertain),
      ("review", "not_checked") => Some(Self::SearchSkipped),
      ("review", "unknown") => Some(Self::CoverageUnverified),
      _ => None,
    }
  }
}
/// Closed command observation statuses that explain an inconclusive terminal.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryRunCommandStatus {
  /// The installed verifier could not establish its execution prerequisites.
  EnvironmentUnavailable,
  /// The selected verification requires additional input.
  NeedsInput,
}
pub use octacity_protocol::RunnerFailureCode as FactoryRunnerFailure;

/// Safe journal-derived failure facts for the current workflow cycle.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunFailureSummary {
  /// Verified stopped usage compared with the frozen execution budget, never the current catalog.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub budget_exceeded: Option<octacity_server_factory::BudgetUsageExceeded>,
  /// Definitive pre-Build refusal, without private input or backend diagnostics.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preparation_failure: Option<octacity_server_factory::FlowPreparationFailure>,
  /// Public policy metadata explaining an immutable pre-dispatch denial.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub access_conflict: Option<octacity_server_factory::FactoryAccessProfileConflict>,
  /// The Agent rejected credential access before task startup.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub credential_check_failed: bool,
  /// Retained secret-free credential checker stage/cause.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub credential_check_failure: Option<octacity_server_factory::CredentialCheckFailure>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  /// Safe environment preparation cause, without backend prose.
  pub environment_failure: Option<octacity_server_factory::EnvironmentPreparationFailure>,
  /// Validated immutable image selected by the retained Job, without backend logs.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub environment_image: Option<String>,
  /// Positive coordinator or Agent evidence of a startup refusal, without raw logs.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub execution_not_started: bool,
  /// Positive terminal deadline evidence, independent of incomplete usage.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub execution_timed_out: bool,
  /// Safe classification recovered from the exact failed Job's retained events.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub runner_failure: Option<FactoryRunnerFailure>,
  /// Exact failed attempt for navigation.
  pub node_attempt_id: octacity_server_factory::NodeAttemptId,
  /// Caller-configured step name.
  pub node: FactoryKey,
  /// Ordinary execution when one was dispatched.
  pub build_id: Option<octacity_server_domain::BuildId>,
  /// Trusted schema rejection metadata; older receipts may omit it.
  pub rejection: Option<octacity_server_factory::FlowResultRejection>,
}
/// One active attempt without input, execution commands or context payloads.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunNodeSummary {
  /// Exact retained attempt identity.
  pub id: octacity_server_factory::NodeAttemptId,
  /// Owning root or nested Flow instance.
  pub flow_run_id: octacity_server_factory::FlowRunId,
  /// Exact workflow cycle.
  pub cycle_id: octacity_server_factory::WorkflowCycleId,
  /// Caller-configured logical node key.
  pub node: FactoryKey,
  /// Retained node kind when available from the active-attempt projection.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub node_kind: Option<octacity_server_factory::FlowNodeKind>,
  /// Positive attempt number.
  pub attempt: u64,
}
/// Authoritative budget counters, including zero consumable allowances.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunBudgetSummary {
  /// Confirmed stopped execution retained unavailable usage; counters are known subtotals.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub usage_incomplete: bool,
  /// Consumption from the current immutable budget record.
  pub usage: octacity_server_factory::BudgetUsage,
  /// Limits frozen at admission.
  pub limit: octacity_server_factory::BudgetLimit,
}
/// Safe authoritative disposition without reasons, assessments or findings.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunDecisionSummary {
  /// Immutable Decision identity.
  pub id: octacity_server_factory::DecisionId,
  /// Exact subject to distinguish rework candidates.
  pub subject: octacity_server_factory::CandidateSubject,
  /// Authoritative disposition.
  pub outcome: octacity_server_factory::DecisionOutcome,
}
/// Safe delivery state without connector payloads, credentials or private URLs.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryRunDeliverySummary {
  /// Immutable delivery attempt identity.
  pub id: octacity_server_factory::DeliveryAttemptId,
  /// Correlated authoritative Decision.
  pub decision_id: octacity_server_factory::DecisionId,
  /// Exact candidate to which delivery applies.
  pub subject: octacity_server_factory::CandidateSubject,
  /// Closed delivery state.
  pub state: octacity_server_factory::DeliveryState,
}
impl FactoryRunSummaryDiagnostics {
  /// Projects a validated snapshot without publishing arbitrary result payload fields.
  pub fn from_snapshot(snapshot: &crate::FactoryRunSnapshot) -> Result<Self, StoreError> {
    let mut records = snapshot.flow.data.records.iter().collect::<Vec<_>>();
    records.sort_by_key(|record| (record.observed_at(), record.node_attempt_id()));
    let context = snapshot
      .flow
      .attempts
      .iter()
      .filter_map(|attempt| {
        snapshot
          .flow
          .data
          .inputs
          .iter()
          .find(|input| input.digest().ok() == Some(attempt.input_digest()))
          .and_then(|input| input.context())
          .and_then(|context| context.subject().candidate())
          .map(|candidate| (attempt.started_at(), attempt.id(), candidate))
      })
      .max_by_key(|(at, id, _)| (*at, *id))
      .map(|(_, _, candidate)| candidate);
    let facts = records.iter().rev().filter_map(|record| record.discovery());
    let selected = facts
      .clone()
      .find(|facts| facts.published_candidate().is_some())
      .or_else(|| facts.into_iter().find(|facts| facts.candidate_subject().is_some()));
    let candidate = selected
      .and_then(|facts| facts.select_current_candidate(context))
      .or(context)
      .cloned();
    let matching = records
      .iter()
      .rev()
      .filter_map(|record| record.discovery())
      .filter(|facts| facts.candidate_subject() == candidate.as_ref())
      .collect::<Vec<_>>();
    let latest_decision = matching.iter().find_map(|facts| {
      facts.decision_summary().map(|(id, outcome)| FactoryRunDecisionSummary {
        id,
        outcome,
        subject: facts.candidate_subject().expect("Decision carries a candidate").clone(),
      })
    });
    let delivery = matching.iter().find_map(|facts| {
      facts
        .delivery_summary()
        .map(|(id, decision_id, state)| FactoryRunDeliverySummary {
          id,
          decision_id,
          state,
          subject: facts.candidate_subject().expect("delivery carries a candidate").clone(),
        })
    });
    let escalation = records
      .iter()
      .rev()
      .find_map(|record| record.discovery().and_then(|facts| facts.escalation_id()));
    let mut active = snapshot
      .flow
      .attempts
      .iter()
      .filter(|attempt| {
        !snapshot
          .flow
          .completions
          .iter()
          .any(|completion| completion.node_attempt_id() == attempt.id())
          && !snapshot
            .flow
            .data
            .stops
            .iter()
            .any(|stop| stop.node_attempt_id() == attempt.id())
      })
      .map(|attempt| FactoryRunNodeSummary {
        id: attempt.id(),
        flow_run_id: attempt.flow_run_id(),
        cycle_id: attempt.workflow_cycle_id(),
        node: attempt.node_key().clone(),
        node_kind: Some(attempt.node_kind()),
        attempt: attempt.number().get(),
      })
      .collect::<Vec<_>>();
    active.sort_by(|left, right| {
      (left.flow_run_id, left.cycle_id, &left.node, left.attempt).cmp(&(
        right.flow_run_id,
        right.cycle_id,
        &right.node,
        right.attempt,
      ))
    });
    let active_node_count = active.len() as u64;
    let lifecycle = snapshot
      .lifecycle_checkpoints
      .iter()
      .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id);
    let active_lifecycle = lifecycle.filter(|_| !snapshot.run.state().is_terminal());
    let execution_unavailable = active_lifecycle.and_then(|checkpoint| {
      active
        .iter()
        .find(|node| checkpoint.unavailable_executions.contains(&node.id))
        .cloned()
    });
    let publication_recovery = active_lifecycle.and_then(|checkpoint| {
      active.iter().find_map(|node| {
        FactoryRunPublicationRecovery::from_action(
          node.id,
          node.node.clone(),
          checkpoint.recovering_actions.get(&node.id)?,
        )
      })
    });
    active.truncate(MAX_FACTORY_RUN_SUMMARY_NODES);
    let usage = snapshot
      .budgets
      .iter()
      .find(|row| row.id == snapshot.current.budget_id)
      .ok_or(StoreError::Unavailable)?
      .usage;
    let execution_failure = snapshot
      .flow
      .runtime()
      .failed_node_attempts()
      .filter_map(|attempt| {
        snapshot
          .flow
          .data
          .stops
          .iter()
          .find(|stop| stop.node_attempt_id() == attempt.id())
          .map(|stop| (attempt, stop))
      })
      .max_by_key(|(attempt, stop)| (stop.observed_at(), attempt.id()))
      .map(|(attempt, stop)| FactoryRunFailureSummary {
        // Stops already retain the verified counters. Derive the safe explanation
        // without changing historical stop bytes or their canonical identities.
        budget_exceeded: stop.usage().first_exceeded(
          snapshot
            .flow
            .data
            .build_intents
            .iter()
            .find(|intent| intent.node().id() == attempt.id())
            .map_or_else(|| attempt.budget(), |intent| intent.budget()),
        ),
        preparation_failure: stop.preparation_failure(),
        access_conflict: stop.access_conflict().cloned(),
        credential_check_failed: stop.credential_check_failed(),
        credential_check_failure: stop.credential_check_failure(),
        environment_failure: stop.environment_failure(),
        environment_image: None,
        execution_not_started: stop.execution_not_started(),
        execution_timed_out: stop.execution_timed_out(),
        runner_failure: None,
        node_attempt_id: attempt.id(),
        node: attempt.node_key().clone(),
        build_id: snapshot
          .flow
          .data
          .build_executions
          .iter()
          .find(|execution| execution.node_attempt_id() == attempt.id())
          .map(|execution| execution.build_id()),
        rejection: stop.rejection().cloned(),
      });
    let (completion, reports_blocked_checks) = snapshot
      .resolved_terminal_result()?
      .map(|(terminal, record)| {
        let node = snapshot
          .admitted_flow
          .closure()
          .definition(record.input().definition())
          .and_then(|flow| flow.node(record.input().node()))
          .ok_or(StoreError::Unavailable)?;
        let outcome = node.outcome(record.outcome()).ok_or(StoreError::Unavailable)?;
        let eligibility =
          (outcome.public_result() && FactoryEligibilityObservation::supports(record.payload().schema())).then(|| {
            FactoryEligibilityObservation::from_payload(
              record.payload().value(),
              FactoryEligibilityObservation::recorded_deadline_expiry(record, node),
            )
          });
        let completion = FactoryRunCompletionSummary {
          terminal,
          node_attempt_id: record.node_attempt_id(),
          node: record.input().node().clone(),
          outcome: record.outcome().clone(),
          kind: outcome.kind(),
          command_status: None,
          preparation_failure: None,
          triage_review_reason: None,
          publication_failure: None,
          published_pr: false,
          public_check_failures: vec![],
        }
        .with_observation(
          record.payload().schema(),
          record.payload().value(),
          outcome.public_result(),
          eligibility.as_ref(),
        );
        Ok((
          completion,
          outcome.public_result() && terminal_check_report(record.payload().schema()),
        ))
      })
      .transpose()?
      .unzip();
    let failure_context = execution_failure
      .as_ref()
      .and_then(|failure| crate::FactoryExecutionFailureContext::from_snapshot(snapshot, failure.node_attempt_id))
      .or_else(|| {
        completion
          .as_ref()
          .filter(|row| row.kind == octacity_server_factory::FlowOutcomeKind::Failure)
          .and_then(|row| {
            // Follow upstream execution for verified check and environment reports.
            // Source attribution also applies when the checks failed on the base.
            if reports_blocked_checks == Some(true) || row.preparation_failure.is_some() || row.command_status.is_some()
            {
              crate::FactoryExecutionFailureContext::from_completion(snapshot, row.node_attempt_id)
            } else {
              crate::FactoryExecutionFailureContext::from_snapshot(snapshot, row.node_attempt_id)
            }
          })
      });
    Ok(Self {
      human_actions: snapshot
        .flow
        .attempts
        .iter()
        .filter(|attempt| attempt.node_kind() == octacity_server_factory::FlowNodeKind::HumanGate)
        .filter_map(|attempt| {
          crate::FactoryNodeActionDescription::from_snapshot(
            snapshot,
            attempt.id(),
            snapshot
              .lifecycle_checkpoints
              .iter()
              .find(|row| row.id == snapshot.current.lifecycle_checkpoint_id)?
              .recorded_at,
          )
        })
        .take(MAX_FACTORY_RUN_SUMMARY_NODES)
        .collect(),
      failure_context,
      execution_failure,
      input_rejection: lifecycle.and_then(|row| row.input_rejection.clone()),
      execution_unavailable,
      publication_recovery,
      flow_failure: lifecycle.and_then(|row| row.flow_failure.clone()),
      completion,
      base_revision: snapshot
        .work
        .subject()
        .repository()
        .ok()
        .map(|subject| subject.base_revision().clone()),
      candidate,
      current_nodes: active,
      active_node_count,
      budget: FactoryRunBudgetSummary {
        usage_incomplete: snapshot.flow.data.stops.iter().any(|stop| stop.usage_incomplete()),
        usage,
        limit: snapshot.admitted_flow.limits().budget(),
      },
      latest_decision,
      delivery,
      escalation,
    })
  }
}

/// Safe current Factory Run and admitted Work facts used by discovery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryRunSummary {
  /// Optional independently authorized task navigation; absence is not proof of no association.
  pub issue_association: Option<crate::IssueWorkAssociation>,
  /// Bounded safe current facts derived from the owner journal.
  pub diagnostics: FactoryRunSummaryDiagnostics,
  /// Stable Factory Run identity.
  pub id: FactoryRunId,
  /// Owning Project identity.
  pub project_id: ProjectId,
  /// Immutable admitted Work identity.
  pub work_id: WorkEnvelopeId,
  /// Exact Factory Configuration identity.
  pub configuration_id: FactoryConfigurationId,
  /// Exact immutable Factory Configuration version.
  pub configuration_version: FactoryConfigurationVersion,
  /// Provider-neutral Work Source kind.
  pub source: FactoryKey,
  /// Source-scoped external Work identity.
  pub external_identity: ExternalWorkIdentity,
  /// Current durable lifecycle state.
  pub state: FactoryRunState,
  /// Current optimistic aggregate version.
  pub version: FactoryRunVersion,
  /// Authoritative admission time.
  pub admitted_at: Timestamp,
  /// Authoritative last transition time.
  pub updated_at: Timestamp,
}

impl FactoryRunSummary {
  /// Returns this summary's deterministic newest-first position.
  #[must_use]
  pub const fn page_position(&self) -> FactoryRunPagePosition {
    FactoryRunPagePosition {
      admitted_at: self.admitted_at,
      run_id: self.id,
    }
  }
}

/// One deterministic page of visible matching Factory Runs.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryRunPage {
  /// Matching visible count before cursor pagination.
  pub total: u64,
  /// Current summaries in deterministic newest-first order.
  pub items: Vec<FactoryRunSummary>,
  /// Exclusive continuation position when another item exists.
  pub next_cursor: Option<FactoryRunPagePosition>,
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn triage_review_summary_explains_the_public_evidence_without_copying_the_report() {
    let summary: FactoryRunCompletionSummary = serde_json::from_value(serde_json::json!({
      "terminal":"project_review", "node_attempt_id":"11111111-1111-4111-8111-111111111111",
      "node":"eligibility_gate", "outcome":"review", "kind":"success", "command_status":null
    }))
    .unwrap();
    let schema = ImmutableReference::new(
      FactoryKey::new("factory.triage.eligibility_accepted").unwrap(),
      FactoryKey::new("v3").unwrap(),
      octacity_server_factory::FactoryDigest::from_bytes([1; 32]),
    );
    let payload = serde_json::json!({
      "accepted":false, "decision":"review", "duplicate_coverage":"unknown", "conclusion":"report-canary",
      "lookup":{"observations":[{"connection":"issues","tool":"search_issues","status":"failed"}]}
    });
    let facts = FactoryEligibilityObservation::from_payload(&payload, None);
    let projected =
      serde_json::to_value(summary.clone().with_observation(&schema, &payload, true, Some(&facts))).unwrap();
    assert_eq!(projected["triage_review_reason"], "search_failed");
    assert!(!projected.to_string().contains("report-canary"));
    let private =
      serde_json::to_value(summary.clone().with_observation(&schema, &payload, false, Some(&facts))).unwrap();
    assert!(private.get("triage_review_reason").is_none());
    let verified = ImmutableReference::new(
      schema.identity().clone(),
      FactoryKey::new("v4").unwrap(),
      schema.digest(),
    );
    let gate = octacity_server_factory::FlowGateProgram::new(vec![], FactoryKey::new("review").unwrap())
      .unwrap()
      .with_precondition(
        serde_json::from_value(serde_json::json!({
          "operation":"compare","left":{"source":"path","path":"/fresh_until"},
          "comparison":"greater","right":{"source":"observation_time"}
        }))
        .unwrap(),
      )
      .unwrap()
      .binding()
      .unwrap();
    let input_schema = ImmutableReference::new(
      FactoryKey::new("factory.triage.eligibility_gate_input").unwrap(),
      FactoryKey::new("v3").unwrap(),
      schema.digest(),
    );
    for (deadline, failure, expected) in [
      (16, None, "evidence_expired"),
      (17, None, "coverage_unverified"),
      (16, Some("issue_read_failed"), "issue_read_failed"),
    ] {
      let mut result = payload.clone();
      result["lookup"]["failure"] = serde_json::json!(failure);
      let mut facts = FactoryEligibilityObservation::from_payload(&result, None);
      facts.replay_deadline(
        &gate,
        &summary.outcome,
        &input_schema,
        &serde_json::json!({"fresh_until":deadline}),
        &verified,
        Timestamp::from_unix_millis(16).unwrap(),
      );
      let projected = summary.clone().with_observation(&verified, &result, true, Some(&facts));
      assert_eq!(
        serde_json::to_value(projected).unwrap()["triage_review_reason"],
        expected
      );
    }
    let legacy = ImmutableReference::new(
      schema.identity().clone(),
      FactoryKey::new("v1").unwrap(),
      schema.digest(),
    );
    for (schema, payload) in [
      (&legacy, payload.clone()),
      (&schema, serde_json::json!({"decision":"review"})),
    ] {
      let facts = FactoryEligibilityObservation::from_payload(&payload, None);
      let projected =
        serde_json::to_value(summary.clone().with_observation(schema, &payload, true, Some(&facts))).unwrap();
      assert!(projected.get("triage_review_reason").is_none());
    }
  }

  #[test]
  fn factory_discovery_requests_enforce_bounds_and_time_order() {
    let project_id = ProjectId::generate();
    assert!(
      ListProjectFactoryConfigurations::new(project_id, None, 0, FactoryConfigurationListVisibility::all(),).is_err()
    );
    assert!(
      ListFactoryRuns::new(
        None,
        FactoryRunFilter::default(),
        None,
        0,
        FactoryRunListVisibility::all()
      )
      .is_err()
    );
    let error = ListFactoryRuns::new(
      None,
      FactoryRunFilter {
        admitted_from: Some(Timestamp::from_unix_millis(2).unwrap()),
        admitted_before: Some(Timestamp::from_unix_millis(1).unwrap()),
        ..FactoryRunFilter::default()
      },
      None,
      1,
      FactoryRunListVisibility::all(),
    )
    .unwrap_err();
    assert!(matches!(
      error,
      StoreError::InvalidInput {
        source: StoreInputError::InvalidFactoryRunFilter,
        ..
      }
    ));
  }
}
