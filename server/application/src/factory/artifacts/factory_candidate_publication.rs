//! Exact candidate publication as an installed trusted action, independent of Flow names.
use crate::factory::validation::factory_protected_validation::{
  VerifiedFactoryChecks, VerifiedFactoryValidation, verify_factory_validation,
};
use crate::*;
use async_trait::async_trait;
use octacity_server_domain::{ImmutableRevision, Timestamp};
pub(crate) use octacity_server_factory::PUBLISH_CANDIDATE_ACTION;
use octacity_server_factory::*;
use octacity_server_store::{
  FactoryActionRecovery, FactoryOutboxFailure, FactoryPublicationReservation, FactoryPublicationWriteClaim,
  FactoryRunSnapshot, FactoryRunStore, PrReworkIntent, SelectedFlowRecordSource,
};
use serde::Deserialize;
use std::{borrow::Cow, sync::Arc};

mod review_summary;
pub use review_summary::FactoryReviewSummaryWorker;
pub(crate) use review_summary::effect_kind as review_summary_effect_kind;

/// Live Run authority for dispatching a rework update after preparation.
pub struct FactoryReviewUpdateAdmission<'a> {
  runs: &'a dyn FactoryRunStore,
  claim: FactoryPublicationWriteClaim,
  expires_at: Timestamp,
}

impl FactoryReviewUpdateAdmission<'_> {
  /// Hands off a prepared command while the exact attempt and owner are protected from revocation.
  pub async fn dispatch<T: Send>(
    &self,
    observed_at: Timestamp,
    handoff: impl std::future::Future<Output = T> + Send,
  ) -> Result<T, ApplicationError> {
    let mut result = None;
    self
      .runs
      .dispatch_factory_review_update(
        FactoryPublicationWriteClaim {
          observed_at: observed_at.max(self.claim.observed_at),
          ..self.claim
        },
        self.expires_at,
        Box::pin(async { result = Some(handoff.await) }),
      )
      .await?;
    result.ok_or_else(ApplicationError::unavailable)
  }
}

/// Frozen publication intent; the connector receives no reasoning session.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryCandidatePublicationRequest {
  /// Stable identity reused after an unknown response.
  pub operation_id: FactoryDigest,
  /// Exact Work and correction cycle owning this publication.
  pub work_id: WorkEnvelopeId,
  /// Exact cycle; receipts from a superseded cycle cannot authorize this action.
  pub cycle_id: WorkflowCycleId,
  /// Complete frozen configured input and its trusted record provenance.
  /// This proof binds the publication to the selected owner decisions.
  pub accepted_input_digest: FactoryDigest,
  /// Captured source identity, including the original immutable base.
  pub candidate: CandidateSubject,
  /// Self-contained candidate bytes selected by the declared Context.
  pub bundle: FactoryArtifactReference,
  /// Exact capture manifest selected by the declared Context.
  pub manifest: FactoryArtifactReference,
  /// Operator-selected delivery policy; never a model-selected branch or merge.
  pub target: ImmutableReference,
  /// Optional public title and summary from a reviewed Flow projection.
  pub review_metadata: Option<FactoryPublicationReview>,
  /// Exact original PR update selected from the admitted rework and trusted proofs.
  pub rework: Option<FactoryReviewBranchUpdate>,
  /// Whether the configured outcome requires a verified review URL.
  pub require_review_url: bool,
  /// Hard authority ceiling to enforce before credential resolution or effects.
  pub permissions: FactoryPermissionSet,
  /// Resource ceiling inherited from the action.
  pub budget: BudgetLimit,
  /// Original attempt deadline, unchanged on replay.
  pub deadline: Timestamp,
  /// Optional earlier cutoff for forge writes; observing the original operation is read-only.
  pub publish_until: Option<Timestamp>,
  /// Original persisted attempt start, used for cumulative elapsed accounting.
  pub started_at: Timestamp,
  /// Current observer authority; a replacement observer cannot extend the hard deadline.
  pub authority_expires_at: Timestamp,
}

impl FactoryCandidatePublicationRequest {
  /// Returns the original attempt deadline capped by its elapsed-time budget.
  pub fn attempt_deadline(&self) -> Result<Timestamp, ApplicationError> {
    let budget_millis = i64::try_from(self.budget.max_elapsed_millis()).map_err(|_| ApplicationError::invalid())?;
    let budget_end = self.started_at.unix_millis().saturating_add(budget_millis);
    Timestamp::from_unix_millis(self.deadline.unix_millis().min(budget_end)).map_err(|_| ApplicationError::invalid())
  }
}

/// Trusted destination and proof for an append to an already published review.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryReviewBranchUpdate {
  /// Stable effect identity across replacement attempts for this Work and proof.
  pub update_id: FactoryDigest,
  /// Receipt of the original Delivery publication.
  pub publication: FactoryDigest,
  /// Native repository selected by the admitted monitor.
  pub repository: ExternalWorkIdentity,
  /// Exact original PR, from the trusted publication record.
  pub review: FactorySafeText,
  /// Original published branch.
  pub branch: FactorySafeText,
  /// Exact admitted PR head.
  pub head: ImmutableRevision,
  /// Exact independent review decision record.
  pub decision: FactoryDigest,
  /// Exact required verification record.
  pub verification: FactoryDigest,
}
/// Public metadata for review. The target and draft mode belong to the installed policy.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryPublicationReview {
  title: String,
  summary: String,
  #[serde(skip)]
  verification: Option<VerifiedFactoryChecks>,
}
impl FactoryPublicationReview {
  /// Supplies server-owned verification data to the hosted publisher's transport tests.
  #[cfg(feature = "test-support")]
  pub fn verified_fixture(title: &str, summary: String) -> Self {
    Self {
      title: title.into(),
      summary,
      verification: Some(VerifiedFactoryChecks {
        candidate_revision: octacity_server_domain::ImmutableRevision::new("2".repeat(40)).unwrap(),
        protected_checks_passed: true,
        passed_public_targets: vec!["fixture.public_test".into()],
      }),
    }
  }

  /// Title sent to the forge.
  pub fn title(&self) -> &str {
    &self.title
  }

  /// Configured public summary before adding the verifier's evidence.
  pub fn summary(&self) -> &str {
    &self.summary
  }

  /// Adds the exact candidate's accepted verification to the public summary within the connector limit.
  pub fn summary_with_verification(&self, max_bytes: usize) -> Option<String> {
    let verification = self.verification.as_ref()?;
    let revision = verification.candidate_revision.as_str();
    let mut summary = format!("### Verified checks\n\nCandidate revision\n\n    {revision}\n\n");
    if verification.protected_checks_passed {
      summary.push_str("- Protected checks passed\n");
    }
    let omitted = |count| format!("- {count} additional verified targets\n");
    for (index, target) in verification.passed_public_targets.iter().enumerate() {
      let remaining = verification.passed_public_targets.len() - index;
      let line = format!("- `{target}` passed\n");
      let reserve = if remaining > 1 { omitted(remaining - 1).len() } else { 0 };
      if summary.len() + line.len() + reserve > max_bytes {
        summary.push_str(&omitted(remaining));
        break;
      }
      summary.push_str(&line);
    }
    if !self.summary.is_empty() && summary.len() < max_bytes {
      summary.push('\n');
      let available = (max_bytes - summary.len()).min(self.summary.len());
      summary.push_str(&self.summary[..self.summary.floor_char_boundary(available)]);
    }
    summary.truncate(summary.floor_char_boundary(max_bytes.min(summary.len())));
    Some(summary)
  }

  fn project(mapping: &FlowDataMapping, input: &FlowPayload) -> Result<Self, ApplicationError> {
    let value = mapping
      .project_raw(input.value())
      .map_err(|_| ApplicationError::invalid())?;
    // The installed publisher applies its protocol's metadata rules before effects.
    serde_json::from_value(value).map_err(|_| ApplicationError::invalid())
  }
}

/// Observed durable publication of the exact requested candidate.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryCandidatePublication {
  /// Original publication operation observed by the connector.
  pub operation_id: FactoryDigest,
  /// Actual published subject; substitution is rejected by the action.
  pub candidate: CandidateSubject,
  /// Retained connector receipt for the original operation.
  pub receipt: FactoryDigest,
  /// Verified external identities retained in the common append-only node record.
  pub facts: FactoryPublicationFacts,
  /// Measured usage, excluding the owner's attempt charge.
  pub usage: BudgetUsage,
}
/// External review facts are observations; they never authorize a Flow transition.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryReviewState {
  /// Candidate is available for review.
  Open,
  /// Externally closed without merge.
  Closed,
  /// The same candidate was merged externally; this action cannot merge it.
  MergedExternally,
}
/// Bounded publication facts. A review URL may come from an installed target policy.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FactoryPublicationFacts {
  branch_reference: FactorySafeText,
  remote_head: octacity_server_domain::ImmutableRevision,
  review_identity: FactorySafeText,
  review_state: FactoryReviewState,
  #[serde(skip_serializing_if = "Option::is_none")]
  review_url: Option<String>,
  #[serde(
    rename = "summary_pending",
    skip_serializing_if = "Option::is_none",
    serialize_with = "serialize_summary_pending"
  )]
  summary_observation: Option<FactoryReviewSummaryObservation>,
}
/// The publisher's observation of the managed comment, independently of branch acceptance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FactoryReviewSummaryObservation {
  /// The exact verification comment exists.
  Confirmed,
  /// A complete lookup found no comment for this update.
  Missing,
  /// Reading did not confirm the comment or establish that a write is safe.
  Pending,
  /// An older v2 adapter reported only the confirmation flag.
  Unqualified,
  /// The summary cannot be safely reconciled through the current provider.
  Rejected(FactoryOutboxFailure),
}
impl FactoryPublicationFacts {
  /// Accepts only bounded non-URL external identities and an exact immutable head.
  pub fn new(
    branch: String,
    head: octacity_server_domain::ImmutableRevision,
    review: String,
    state: FactoryReviewState,
  ) -> Result<Self, ApplicationError> {
    if branch.is_empty()
      || branch.len() > 1024
      || branch.contains("://")
      || branch.chars().any(char::is_control)
      || review.is_empty()
      || review.len() > 256
      || !review
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_.:".contains(&b))
    {
      return Err(ApplicationError::invalid());
    }
    Ok(Self {
      branch_reference: FactorySafeText::new(branch).map_err(|_| ApplicationError::invalid())?,
      remote_head: head,
      review_identity: FactorySafeText::new(review).map_err(|_| ApplicationError::invalid())?,
      review_state: state,
      review_url: None,
      summary_observation: None,
    })
  }

  /// Records a qualified comment observation without changing the branch receipt schema.
  pub fn with_summary_observation(mut self, observation: FactoryReviewSummaryObservation) -> Self {
    self.summary_observation = Some(observation);
    self
  }
  fn summary_pending(&self) -> Option<bool> {
    self
      .summary_observation
      .map(|status| status != FactoryReviewSummaryObservation::Confirmed)
  }
  /// Adds a credential-free HTTPS URL resolved by the trusted publisher.
  pub fn with_review_url(mut self, url: url::Url) -> Result<Self, ApplicationError> {
    if !Self::is_safe_review_url(&url) {
      return Err(ApplicationError::invalid());
    }
    self.review_url = Some(url.into());
    Ok(self)
  }

  pub(crate) fn is_safe_review_url(url: &url::Url) -> bool {
    url.scheme() == "https"
      && url.host_str().is_some()
      && url.username().is_empty()
      && url.password().is_none()
      && url.query().is_none()
      && url.fragment().is_none()
      && url.as_str().len() <= 2048
  }
}
fn serialize_summary_pending<S: serde::Serializer>(
  status: &Option<FactoryReviewSummaryObservation>,
  serializer: S,
) -> Result<S::Ok, S::Error> {
  serializer.serialize_bool(*status != Some(FactoryReviewSummaryObservation::Confirmed))
}

const PUBLICATION_REJECTIONS: [FactoryPublicationRejection; 3] = [
  FactoryPublicationRejection::ProviderRejected,
  FactoryPublicationRejection::InvalidReviewMetadata,
  FactoryPublicationRejection::ValidationExpired,
];

/// Protected write boundary separate from read-only VCS and repository Jobs.
/// Implementations verify bundle/manifest bytes, candidate digest and original
/// base ancestry, enforce the target policy and authority, and deduplicate the
/// complete request by operation identity. Changed remote ancestry is a conflict;
/// neither observing nor publishing may silently rebase or substitute a candidate.
#[async_trait]
pub trait FactoryCandidatePublisher: Send + Sync {
  /// Observes only this exact logical operation, verifying its target and ancestry.
  async fn observe(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError>;
  /// Confirms the receipt of a write already accepted by the provider.
  async fn confirm_write(
    &self,
    request: &FactoryCandidatePublicationRequest,
    _review_identity: Option<&FactorySafeText>,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    self.observe(request).await
  }
  /// Validates the projected review metadata before effects and publishes the verified
  /// exact candidate after observing absence. No merge authority.
  async fn publish(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError>;
  /// Publishes an exact branch update under the current Run lease.
  /// Publishers opting in must use admission for the command handoff only.
  /// Preparation and waiting for the provider remain outside the Run lock.
  async fn publish_rework(
    &self,
    _request: &FactoryCandidatePublicationRequest,
    _admission: FactoryReviewUpdateAdmission<'_>,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    Err(ApplicationError::capability_unavailable())
  }
  /// Recovers a managed comment for an accepted branch receipt.
  /// Legacy publishers may use their combined observation.
  async fn observe_summary(
    &self,
    request: &FactoryCandidatePublicationRequest,
  ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
    self.observe(request).await
  }
  /// Retries only the managed summary of an independently confirmed rework append.
  async fn reconcile_summary(
    &self,
    _request: &FactoryCandidatePublicationRequest,
  ) -> Result<FactoryCandidatePublication, ApplicationError> {
    Err(ApplicationError::invalid())
  }
  /// Stops or observes only the original operation, without creating a new write.
  async fn cancel(
    &self,
    request: &FactoryCandidatePublicationRequest,
    requested_at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError>;
}
/// Reusable publication capability installed under an immutable plugin identity.
pub struct FactoryCandidatePublicationAction<P> {
  identity: ImmutableReference,
  publisher: Arc<P>,
  outcome: FlowOutcomeDefinition,
  runs: Option<Arc<dyn FactoryRunStore>>,
}
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Parameters {
  bundle: FactoryKey,
  manifest: FactoryKey,
  target: ImmutableReference,
  #[serde(default)]
  valid_until: Option<FlowDataMapping>,
  #[serde(default)]
  review_valid_until: Option<FlowDataMapping>,
  /// Exact accepted review record: automatic report or human decision, never a fabricated expiry.
  #[serde(default)]
  review_record: Option<FlowDataMapping>,
  #[serde(default)]
  review_metadata: Option<FlowDataMapping>,
  #[serde(default)]
  include_verified_checks: bool,
  #[serde(default)]
  require_project_checks: bool,
  #[serde(default)]
  require_review_url: bool,
  #[serde(default)]
  rework_outcome: Option<FactoryKey>,
  conflict_outcome: Option<FactoryKey>,
  rejected_outcome: Option<FactoryKey>,
}
struct PublicationProofs {
  review_valid_until: Option<Timestamp>,
  verification: VerifiedFactoryValidation,
  review_digest: FactoryDigest,
  verification_digest: FactoryDigest,
}

#[derive(Deserialize)]
struct AdmittedReviewBranch {
  origin_run: FactoryRunId,
  publication: FactoryDigest,
  native_repository: ExternalWorkIdentity,
  branch: FactorySafeText,
  head: ImmutableRevision,
}
impl Parameters {
  fn parse(binding: &FlowActionBinding) -> Result<Self, ApplicationError> {
    let result: Self = serde_json::from_value(binding.parameters().clone()).map_err(|_| ApplicationError::invalid())?;
    if result.require_project_checks && (result.review_record.is_none() || result.valid_until.is_none()) {
      return Err(ApplicationError::invalid());
    }
    Ok(result)
  }

  fn rejection_reasons(&self) -> impl Iterator<Item = FactoryPublicationRejection> {
    PUBLICATION_REJECTIONS.into_iter().chain(
      self
        .review_valid_until
        .as_ref()
        .or(self.review_record.as_ref())
        .map(|_| FactoryPublicationRejection::CandidateProofMismatch),
    )
  }
}
/// Resolves the same typed frozen policy used by publication, without dispatching the publisher.
pub(crate) fn publication_target(binding: &FlowActionBinding) -> Result<ImmutableReference, ApplicationError> {
  Ok(Parameters::parse(binding)?.target)
}

pub(crate) fn is_rework_result(binding: &FlowActionBinding, outcome: &FactoryKey) -> bool {
  Parameters::parse(binding).is_ok_and(|parameters| parameters.rework_outcome.as_ref() == Some(outcome))
}

/// Projects the same pinned verifier evidence used by publication, without checking its current freshness.
pub(crate) fn retained_verifier_checks(
  snapshot: &FactoryRunSnapshot,
  record: &FlowNodeRecord,
  binding: &FlowActionBinding,
  candidate: &CandidateSubject,
) -> Option<VerifiedFactoryChecks> {
  let parameters = Parameters::parse(binding).ok()?;
  let definition = snapshot
    .admitted_flow
    .closure()
    .definition(record.input().definition())?;
  let source =
    snapshot.selected_record_source_for_mapping(definition, record.input(), parameters.valid_until.as_ref()?)?;
  verify_candidate_checks(
    &snapshot.admitted_flow,
    &source,
    candidate,
    parameters.require_project_checks,
  )
  .map(|verification| verification.public_checks())
}

fn verify_candidate_checks(
  flow: &AdmittedFlow,
  source: &SelectedFlowRecordSource<'_>,
  candidate: &CandidateSubject,
  require_project_checks: bool,
) -> Option<VerifiedFactoryValidation> {
  let output = verifier_output(flow.data_schemas(), source.producer, source.result, &source.path)?;
  if !record_matches_candidate(source.record, candidate) {
    return None;
  }
  if require_project_checks {
    let input = source.record.input();
    let binding = flow.execution_binding(input.definition(), input.node(), None).ok()?;
    if !crate::factory::execution::factory_code_sources::uses_project_check_plan(input.payload().schema())
      || !flow.execution_bindings().iter().any(|pin| {
        pin.definition == input.definition()
          && &pin.node == input.node()
          && pin.candidate.is_none()
          && pin.binding == *binding
          && pin.environment.is_some()
      })
    {
      return None;
    }
  }
  verify_factory_validation(source.record, output, candidate)
}

pub(crate) fn updates_review_branch(binding: &FlowActionBinding) -> bool {
  Parameters::parse(binding).is_ok_and(|parameters| parameters.rework_outcome.is_some())
}

fn parse_expiry(value: &serde_json::Value) -> Result<Timestamp, ApplicationError> {
  value
    .as_i64()
    .filter(|value| *value >= 0)
    .and_then(|value| Timestamp::from_unix_millis(value).ok())
    .ok_or_else(ApplicationError::invalid)
}

fn valid_expiry_mapping(mapping: &FlowValueMapping) -> bool {
  match mapping {
    FlowValueMapping::Constant { value } => parse_expiry(value).is_ok(),
    FlowValueMapping::IfPresent { then, otherwise, .. } => {
      valid_expiry_mapping(then) && valid_expiry_mapping(otherwise)
    }
    FlowValueMapping::Pointer { .. } => true,
    _ => false,
  }
}

#[derive(Clone, Copy)]
enum PublicationProof {
  Validation,
  Review,
  ReviewRecord,
}

#[derive(Deserialize)]
struct CandidateReview {
  candidate_revision: octacity_server_domain::ImmutableRevision,
  candidate_digest: FactoryDigest,
  input_digest: FactoryDigest,
  quality: ReviewQuality,
  findings: Vec<serde_json::Value>,
  #[serde(default)]
  preparation_failure: Option<octacity_server_factory::CommandPreparationFailure>,
  #[serde(default)]
  public_check_failures: Vec<ReviewPublicCheck>,
}

#[derive(Deserialize)]
struct ReviewPublicCheck {
  exit_code: i16,
}

impl CandidateReview {
  // A reported environment/code failure cannot be overridden by the aggregate
  // quality flag or a human approval in an operator-authored Flow.
  fn public_checks_passed(&self) -> bool {
    self.quality.public_tests == AssessmentOutcome::Satisfied
      && self.preparation_failure.is_none()
      && self.public_check_failures.iter().all(|check| check.exit_code == 0)
  }
}

#[derive(Deserialize)]
struct ReviewQuality {
  correctness: AssessmentOutcome,
  maintainability: AssessmentOutcome,
  public_tests: AssessmentOutcome,
  security: AssessmentOutcome,
}

fn code_review_passed(record: &FlowNodeRecord, candidate: &CandidateSubject) -> bool {
  let Ok(report) = CandidateReview::deserialize(record.payload().value()) else {
    return false;
  };
  record.primary_build_output().is_some()
    && report.candidate_revision == *candidate.candidate_revision()
    && report.candidate_digest == candidate.changeset_digest()
    && record
      .input()
      .digest()
      .is_ok_and(|digest| digest == report.input_digest)
    && [
      report.quality.correctness,
      report.quality.maintainability,
      report.quality.security,
    ]
    .into_iter()
    .all(|outcome| outcome == AssessmentOutcome::Satisfied)
    && report.findings.is_empty()
    && report.public_checks_passed()
}

fn schema_declares(schemas: &[FlowDataSchema], schema: &ImmutableReference, required: &[&str]) -> bool {
  schemas.iter().any(|entry| {
    entry.reference() == schema
      && matches!(entry.shape(), FlowValueSchema::Object { fields } if required.iter().all(|name| {
        fields.iter().any(|(key, field)| key.as_str() == *name && field.is_required())
      }))
  })
}

fn verifier_output<'path>(
  schemas: &[FlowDataSchema],
  producer: &FlowNodeDefinition,
  result: &FlowOutcomeDefinition,
  path: &'path str,
) -> Option<&'path str> {
  let output = ValidationFacts::output_from_expiry_path(path)?;
  if producer.kind() != FlowNodeKind::BuildCommand
    || !schema_declares(schemas, result.schema(), &["candidate", "tests", "classes"])
  {
    return None;
  }
  let mut bindings = producer.build_bindings();
  let verifies = |build: &FlowBuildBinding| {
    &build.result_outcome == result.key()
      && build.result_output_kind == EvidenceOutputKind::Report
      && build.evidence.iter().any(|evidence| {
        evidence.kind().as_str() == output
          && evidence.output_kind() == EvidenceOutputKind::Report
          && schema_declares(
            schemas,
            evidence.schema(),
            &["accepted", "report_digest", "fresh_until"],
          )
      })
  };
  (bindings.next().is_some_and(verifies) && bindings.all(verifies)).then_some(output)
}

fn review_output(schemas: &[FlowDataSchema], producer: &FlowNodeDefinition, result: &FlowOutcomeDefinition) -> bool {
  producer.kind() == FlowNodeKind::Reasoning
    && candidate_review_schema(schemas, result.schema())
    && producer
      .build_bindings()
      .any(|build| &build.result_outcome == result.key() && build.result_output_kind == EvidenceOutputKind::Report)
}

fn candidate_review_schema(schemas: &[FlowDataSchema], schema: &ImmutableReference) -> bool {
  schema_declares(
    schemas,
    schema,
    &[
      "candidate_revision",
      "candidate_digest",
      "input_digest",
      "quality",
      "findings",
    ],
  )
}

const REVIEW_EXPIRY_PATH: &str = "/build/primary_fresh_until";
const REVIEW_RECORD_PATH: &str = "/record_digest";
const REVIEW_GATE_EXPIRY_PATH: &str = "/fresh_until";

fn record_matches_candidate(record: &FlowNodeRecord, candidate: &CandidateSubject) -> bool {
  record
    .input()
    .context()
    .and_then(|context| context.subject().candidate())
    == Some(candidate)
}

fn selected_review_expiry(
  source: &SelectedFlowRecordSource<'_>,
  schemas: &[FlowDataSchema],
  candidate: &CandidateSubject,
) -> Option<Timestamp> {
  if !review_output(schemas, source.producer, source.result)
    || !record_matches_candidate(source.record, candidate)
    || !code_review_passed(source.record, candidate)
  {
    return None;
  }
  Some(source.record.primary_build_output()?.fresh_until)
}

/// Qualifies every declared alternative before a new Flow can be published.
struct PublicationProofTrace<'a> {
  definition: &'a FlowDefinition,
  schemas: &'a [FlowDataSchema],
  proof: PublicationProof,
  remaining: usize,
}

impl PublicationProofTrace<'_> {
  fn selects(&mut self, node: &FlowNodeDefinition, mapping: &FlowDataMapping) -> bool {
    mapping.selects_only("", &mut |path| self.input(node, path))
  }

  fn input(&mut self, node: &FlowNodeDefinition, path: &str) -> bool {
    if self.remaining == 0 {
      return false;
    }
    self.remaining -= 1;
    node.input_binding().is_some_and(|binding| {
      binding.selects_only(path, |source, tail| match source {
        FlowInputSource::Record {
          node,
          outcome,
          view,
          path,
        } => self.source(node, outcome, *view, &format!("{path}{tail}")),
        FlowInputSource::Predecessor { view, path } => {
          let mut incoming = self.definition.transitions().iter().filter(|edge| {
            matches!(edge.target(), FlowTransitionTarget::Node(key) if key == node.key())
              || edge.exhausted_node() == Some(node.key())
          });
          let path = format!("{path}{tail}");
          let mut check = |edge: &FlowTransition| self.source(edge.predecessor(), edge.outcome(), *view, &path);
          incoming.next().is_some_and(&mut check) && incoming.all(check)
        }
        _ => false,
      })
    })
  }

  fn source(&mut self, key: &FactoryKey, outcome: &FactoryKey, view: FlowRecordView, path: &str) -> bool {
    let Some(producer) = self.definition.node(key) else {
      return false;
    };
    let Some(result) = producer
      .outcome(outcome)
      .filter(|outcome| outcome.kind() == FlowOutcomeKind::Success)
    else {
      return false;
    };
    match view {
      FlowRecordView::InputPayload => self.input(producer, path),
      FlowRecordView::Payload => FlowGateProgram::from_node(producer)
        .is_ok_and(|program| program.outcome_selects_only(outcome, path, &mut |path| self.input(producer, path))),
      FlowRecordView::Metadata => match self.proof {
        PublicationProof::Validation => verifier_output(self.schemas, producer, result, path).is_some(),
        PublicationProof::Review => path == REVIEW_EXPIRY_PATH && review_output(self.schemas, producer, result),
        PublicationProof::ReviewRecord => {
          if path != REVIEW_RECORD_PATH {
            return false;
          }
          match producer.kind() {
            FlowNodeKind::HumanGate => producer
              .input_schema()
              .is_some_and(|schema| candidate_review_schema(self.schemas, schema)),
            FlowNodeKind::Reasoning => review_output(self.schemas, producer, result),
            FlowNodeKind::DeterministicGate => {
              self.proof = PublicationProof::Review;
              let qualified = self.input(producer, REVIEW_GATE_EXPIRY_PATH);
              self.proof = PublicationProof::ReviewRecord;
              qualified
            }
            _ => false,
          }
        }
      },
      FlowRecordView::PrimaryArtifact => false,
    }
  }
}

/// Validates the installed publication target, emitted receipt, and explicit inputs.
pub(crate) fn validate_publication_selection(
  definition: &FlowDefinition,
  node: &octacity_server_factory::FlowNodeDefinition,
  binding: &FlowActionBinding,
  choices: &octacity_server_factory::FactoryConfigurationChoices,
  schemas: &[FlowDataSchema],
  authoring_flow: bool,
) -> Result<(), &'static str> {
  let parameters = Parameters::parse(binding).map_err(|_| "/action/parameters")?;
  let choice = choices
    .candidate_publications()
    .iter()
    .find(|choice| {
      &choice.plugin == binding.plugin()
        && choice.target == parameters.target
        && (!parameters.require_review_url || choice.review_url)
        && (parameters.rework_outcome.is_none() || choice.review_branch_update)
    })
    .ok_or("/action/target")?;
  if !choice.permissions.is_no_broader_than(node.permissions()) {
    return Err("/permissions");
  }
  validate_publication_outcomes(&parameters, node.outcomes(), &choice.outcome).map_err(|_| "/action/parameters")?;
  let receipt = schemas
    .iter()
    .find(|schema| schema.reference() == choice.outcome.schema())
    .ok_or("/outcomes")?;
  if !publication_receipt_is_compatible(receipt, parameters.require_review_url) {
    return Err("/outcomes");
  }
  if let Some(outcome) = &parameters.rework_outcome {
    let receipt = node
      .outcome(outcome)
      .and_then(|output| schemas.iter().find(|schema| schema.reference() == output.schema()))
      .ok_or("/outcomes")?;
    if !publication_receipt_matches(receipt, parameters.require_review_url, true) {
      return Err("/outcomes");
    }
  }
  let text = FlowValueSchema::String {
    min_bytes: 0,
    max_bytes: MAX_FLOW_DATA_BYTES,
  };
  let metadata = object([("title", text.clone()), ("summary", text)]).map_err(|_| "/action/parameters")?;
  let timestamp = FlowValueSchema::Integer {
    minimum: i64::MIN,
    maximum: i64::MAX,
  };
  let input = node
    .input_schema()
    .and_then(|reference| schemas.iter().find(|schema| schema.reference() == reference))
    .map(FlowDataSchema::shape);
  let requires_freshness = authoring_flow && choice.review_url && choice.receipt_schema.is_some();
  if parameters.include_verified_checks
    && (parameters.valid_until.is_none() || parameters.review_record.is_none() || parameters.review_metadata.is_none())
  {
    return Err("/action/parameters/include_verified_checks");
  }
  if parameters.review_record.is_some() && parameters.review_valid_until.is_some() {
    return Err("/action/parameters/review_record");
  }
  for (mapping, path, proof) in [
    (
      &parameters.valid_until,
      "/action/parameters/valid_until",
      PublicationProof::Validation,
    ),
    (
      &parameters.review_valid_until,
      "/action/parameters/review_valid_until",
      PublicationProof::Review,
    ),
  ] {
    if matches!(proof, PublicationProof::Review)
      && requires_freshness
      && parameters.review_record.is_none()
      && parameters.review_valid_until.is_none()
      && matches!(input, Some(FlowValueSchema::Object { fields }) if fields.keys().any(|key| key.as_str() == "review_record"))
    {
      return Err("/action/parameters/review_record");
    }
    // New drafts must supply the same proof required to publish at runtime.
    // Retained Flows keep their original admission rules and are verified before writes.
    let requires_proof = requires_freshness
      || authoring_flow
        && (parameters.review_valid_until.is_some()
          || matches!(proof, PublicationProof::Validation) && parameters.review_record.is_some());
    if !mapping.as_ref().map_or(
      !requires_proof || matches!(proof, PublicationProof::Review) && parameters.review_record.is_some(),
      |mapping| {
        input.is_some_and(|shape| mapping.fits(shape, &timestamp))
          && if requires_proof {
            (PublicationProofTrace {
              definition,
              schemas,
              proof,
              remaining: MAX_FLOW_SCHEMA_ENTRIES,
            })
            .selects(node, mapping)
          } else {
            valid_expiry_mapping(mapping.value())
          }
      },
    ) {
      return Err(path);
    }
  }
  if let Some(mapping) = &parameters.review_record {
    let digest = FlowValueSchema::String {
      min_bytes: 64,
      max_bytes: 64,
    };
    if !input.is_some_and(|shape| mapping.fits(shape, &digest))
      || !(PublicationProofTrace {
        definition,
        schemas,
        proof: PublicationProof::ReviewRecord,
        remaining: MAX_FLOW_SCHEMA_ENTRIES,
      })
      .selects(node, mapping)
    {
      return Err("/action/parameters/review_record");
    }
  }
  if parameters
    .review_metadata
    .as_ref()
    .is_some_and(|mapping| !input.is_some_and(|shape| mapping.fits(shape, &metadata)))
  {
    return Err("/action/parameters/review_metadata");
  }
  if let Some(key) = &parameters.conflict_outcome {
    publication_failure_payload(
      node.outcomes(),
      schemas,
      key,
      FactoryPublicationRejection::PublicationConflict,
    )
    .map_err(|_| "/outcomes")?;
  }
  if let Some(key) = &parameters.rejected_outcome {
    for reason in parameters.rejection_reasons() {
      publication_failure_payload(node.outcomes(), schemas, key, reason).map_err(|_| "/outcomes")?;
    }
  }
  if node.outcomes().iter().any(|outcome| {
    matches!(
      outcome.issue_presentation(),
      Some(octacity_server_factory::FlowIssuePresentation::PublicationV1 { .. })
    ) && !outcome.matches_contract(&choice.outcome)
  }) {
    return Err("/outcomes/issue_presentation");
  }
  let candidate_source = matches!(
    node.code(),
    Some(octacity_server_factory::FlowCodeBinding::Source {
      revision: octacity_server_factory::FlowCodeRevision::AcceptedCandidate { .. },
      ..
    })
  );
  if !node.context_binding().is_some_and(|context| {
    (context.selects_candidate() || candidate_source)
      && context.guarantees_artifact(&parameters.bundle)
      && context.guarantees_artifact(&parameters.manifest)
  }) {
    return Err("/context_binding");
  }
  Ok(())
}

fn validate_publication_outcomes(
  parameters: &Parameters,
  outcomes: &[FlowOutcomeDefinition],
  receipt: &FlowOutcomeDefinition,
) -> Result<(), ApplicationError> {
  if !outcomes.iter().any(|outcome| outcome.matches_contract(receipt))
    || parameters.bundle == parameters.manifest
    || parameters.rework_outcome.as_ref().is_some_and(|key| {
      parameters.valid_until.is_none()
        || parameters.review_record.is_none()
        || parameters.review_metadata.is_none()
        || key == receipt.key()
        || !outcomes
          .iter()
          .any(|outcome| outcome.key() == key && outcome.kind() == FlowOutcomeKind::Success)
    })
    || [
      parameters.conflict_outcome.as_ref(),
      parameters.rejected_outcome.as_ref(),
    ]
    .into_iter()
    .flatten()
    .any(|key| {
      !outcomes
        .iter()
        .any(|outcome| outcome.key() == key && outcome.kind() == FlowOutcomeKind::Failure)
    })
  {
    return Err(ApplicationError::invalid());
  }
  Ok(())
}
impl<P> FactoryCandidatePublicationAction<P> {
  /// Selects the trusted publisher and the configured successful receipt outcome.
  #[must_use]
  pub fn new(identity: ImmutableReference, publisher: Arc<P>, outcome: FlowOutcomeDefinition) -> Self {
    Self {
      identity,
      publisher,
      outcome,
      runs: None,
    }
  }

  /// Supplies durable write reservations and exact, frozen review records.
  #[must_use]
  pub fn with_run_store(mut self, runs: Arc<dyn FactoryRunStore>) -> Self {
    self.runs = Some(runs);
    self
  }

  async fn publish_with_reservation(
    &self,
    intent: &FactoryCandidatePublicationRequest,
    claim: FactoryPublicationWriteClaim,
    expires_at: Timestamp,
  ) -> Result<FactoryCandidatePublication, ApplicationError>
  where
    P: FactoryCandidatePublisher,
  {
    let runs = self.runs.as_ref().ok_or_else(ApplicationError::invalid)?;
    if intent.rework.is_some() {
      return self
        .publisher
        .publish_rework(
          intent,
          FactoryReviewUpdateAdmission {
            runs: runs.as_ref(),
            claim,
            expires_at: intent.authority_expires_at,
          },
        )
        .await;
    }
    let reserved = runs
      .reserve_factory_publication_write(claim, expires_at)
      .await
      .map_err(|error| match error {
        StoreError::Unavailable => ApplicationError::PublicationUnconfirmed,
        other => other.into(),
      })?;
    match reserved {
      FactoryPublicationReservation::Reserved => {}
      FactoryPublicationReservation::AlreadyReserved => return Err(ApplicationError::PublicationUnconfirmed),
      FactoryPublicationReservation::NotDispatched => {
        return Err(ApplicationError::PublicationRecovery(Box::new(FactoryActionRecovery {
          write_ruled_out: true,
          ..FlowResultRejection::PublicationUnconfirmed.into()
        })));
      }
    }
    match self.publisher.publish(intent).await {
      Err(ApplicationError::PublicationBeforeWrite(mut recovery)) => {
        recovery.write_ruled_out = true;
        Err(ApplicationError::PublicationReservationRecovery(Box::new((
          *recovery, claim,
        ))))
      }
      result => result,
    }
  }

  fn check_review_record(
    snapshot: &FactoryRunSnapshot,
    definition: &FlowDefinition,
    source: SelectedFlowRecordSource<'_>,
    candidate: &CandidateSubject,
  ) -> Result<Option<Timestamp>, ApplicationError> {
    let mismatch = || ApplicationError::PublicationRejected(FactoryPublicationRejection::CandidateProofMismatch);
    if source.path != REVIEW_RECORD_PATH {
      return Err(mismatch());
    }
    let schemas = snapshot.admitted_flow.data_schemas();
    let decision = source.record;
    match source.producer.kind() {
      FlowNodeKind::Reasoning => {
        return selected_review_expiry(&source, schemas, candidate)
          .map(Some)
          .ok_or_else(mismatch);
      }
      FlowNodeKind::DeterministicGate => {
        let report = snapshot
          .selected_record_source(definition, decision.input(), REVIEW_GATE_EXPIRY_PATH.into())
          .filter(|report| report.path == REVIEW_EXPIRY_PATH)
          .ok_or_else(mismatch)?;
        return selected_review_expiry(&report, schemas, candidate)
          .map(Some)
          .ok_or_else(mismatch);
      }
      FlowNodeKind::HumanGate
        if source
          .producer
          .input_schema()
          .is_some_and(|schema| candidate_review_schema(schemas, schema)) => {}
      _ => return Err(mismatch()),
    }
    let report = decision.input().payload().value();
    let mut pending = vec![decision];
    let mut seen = std::collections::BTreeSet::new();
    while let Some(record) = pending.pop() {
      if !seen.insert(record.node_attempt_id()) {
        continue;
      }
      if record.payload().value() == report && record.primary_build_output().is_some() {
        let review: CandidateReview = serde_json::from_value(report.clone()).map_err(|_| mismatch())?;
        if review.candidate_revision != *candidate.candidate_revision()
          || review.candidate_digest != candidate.changeset_digest()
          || record.input().digest().ok() != Some(review.input_digest)
          || record
            .input()
            .context()
            .and_then(|context| context.subject().candidate())
            != Some(candidate)
          || !review.public_checks_passed()
        {
          return Err(mismatch());
        }
        return Ok(None);
      }
      for source in record.input().sources() {
        if let Some(record) = snapshot.record_for_reference(source) {
          pending.push(record);
        }
      }
    }
    Err(mismatch())
  }

  fn check_candidate_proofs(
    snapshot: &FactoryRunSnapshot,
    input: &FlowNodeInput,
    candidate: &CandidateSubject,
    validation: Option<&FlowDataMapping>,
    review: &FlowDataMapping,
    review_proof: PublicationProof,
    require_project_checks: bool,
  ) -> Result<PublicationProofs, ApplicationError> {
    let mismatch = || ApplicationError::PublicationRejected(FactoryPublicationRejection::CandidateProofMismatch);
    let definition = snapshot
      .admitted_flow
      .closure()
      .definition(input.definition())
      .ok_or_else(mismatch)?;
    let selected = |mapping| {
      snapshot
        .selected_record_source_for_mapping(definition, input, mapping)
        .ok_or_else(mismatch)
    };
    let schemas = snapshot.admitted_flow.data_schemas();
    let verifier = selected(validation.ok_or_else(mismatch)?)?;
    let verification = verify_candidate_checks(&snapshot.admitted_flow, &verifier, candidate, require_project_checks)
      .ok_or_else(mismatch)?;
    let review = selected(review)?;
    let review_digest = review.record.digest().map_err(|_| mismatch())?;
    let cutoff = match review_proof {
      PublicationProof::ReviewRecord => Self::check_review_record(snapshot, definition, review, candidate)?,
      PublicationProof::Review if review.path == REVIEW_EXPIRY_PATH => {
        Some(selected_review_expiry(&review, schemas, candidate).ok_or_else(mismatch)?)
      }
      _ => return Err(mismatch()),
    };
    Ok(PublicationProofs {
      review_valid_until: cutoff,
      verification,
      review_digest,
      verification_digest: verifier.record.digest().map_err(|_| mismatch())?,
    })
  }

  async fn rework_intent(
    &self,
    current: &FactoryRunSnapshot,
    input: &FlowNodeInput,
    intent: &mut FactoryCandidatePublicationRequest,
    proofs: &PublicationProofs,
    accepted_review: Option<FactorySafeText>,
  ) -> Result<Option<Timestamp>, ApplicationError> {
    let mismatch = || ApplicationError::PublicationRejected(FactoryPublicationRejection::CandidateProofMismatch);
    let schema = PrReworkIntent::execution_input(&current.admitted_flow)
      .filter(|schema| PrReworkIntent::publishes_branch(schema))
      .ok_or_else(mismatch)?;
    let Some(incoming) = current
      .flow
      .data
      .incoming
      .iter()
      .find(|row| row.payload().schema() == schema.reference())
    else {
      return if input.payload().value().get("pr_publication").is_none() {
        Ok(None)
      } else {
        Err(mismatch())
      };
    };
    incoming
      .verify(&current.work, &current.admitted_flow)
      .map_err(|_| mismatch())?;
    let admitted: AdmittedReviewBranch =
      serde_json::from_value(incoming.payload().value().clone()).map_err(|_| mismatch())?;
    if input.incoming_digest() != Some(incoming.digest().map_err(|_| mismatch())?)
      || input.payload().value().get("pr_publication") != Some(&serde_json::json!(admitted.publication))
      || current.work.id() != input.work_id()
      || intent.candidate.exact().base_revision() != &admitted.head
    {
      return Err(mismatch());
    }
    let update_id = FactoryDigest::sha256(
      "octacity.delivery-pr-update.v1",
      &[
        &admitted.publication.as_bytes(),
        current.work.id().as_uuid().as_bytes(),
        admitted.head.as_str().as_bytes(),
        intent.candidate.candidate_revision().as_str().as_bytes(),
        &proofs.review_digest.as_bytes(),
        &proofs.verification_digest.as_bytes(),
      ],
    );
    let (review, retry_at) = if let Some(review) = accepted_review {
      (review, None)
    } else {
      let runs = self.runs.as_ref().ok_or_else(mismatch)?;
      let run = current.run.id();
      let key = publication_checkpoint_key(update_id, &intent.target);
      let cached = runs.factory_review_publication_checkpoint(run, key).await?;
      let checkpoint = if let Some(cached) = cached {
        cached
      } else {
        let checkpoint = octacity_server_store::FactoryReviewPublicationCheckpoint {
          review: self.authorize_original_review(current, intent, &admitted).await?,
          retry_at: None,
        };
        // This commits before even observing the provider. A successor can
        // replay the exact authorization after the original Run is hidden.
        runs
          .save_factory_review_publication_checkpoint(run, key, &checkpoint)
          .await?;
        checkpoint
      };
      (checkpoint.review, checkpoint.retry_at)
    };
    intent.rework = Some(FactoryReviewBranchUpdate {
      update_id,
      publication: admitted.publication,
      repository: admitted.native_repository,
      review,
      branch: admitted.branch,
      head: admitted.head,
      decision: proofs.review_digest,
      verification: proofs.verification_digest,
    });
    let metadata = intent.review_metadata.as_mut().ok_or_else(mismatch)?;
    metadata.summary.clear();
    metadata.verification = Some(proofs.verification.public_checks());
    Ok(retry_at)
  }

  async fn authorize_original_review(
    &self,
    current: &FactoryRunSnapshot,
    intent: &FactoryCandidatePublicationRequest,
    admitted: &AdmittedReviewBranch,
  ) -> Result<FactorySafeText, ApplicationError> {
    let mismatch = || ApplicationError::PublicationRejected(FactoryPublicationRejection::CandidateProofMismatch);
    let runs = self.runs.as_ref().ok_or_else(mismatch)?;
    let origin = runs.factory_run_snapshot(admitted.origin_run).await?;
    let (_, original) = origin.resolved_terminal_result()?.ok_or_else(mismatch)?;
    let binding = origin
      .admitted_flow
      .closure()
      .definition(original.input().definition())
      .and_then(|definition| definition.node(original.input().node()))
      .and_then(FlowNodeDefinition::action)
      .filter(|binding| {
        binding.action().as_str() == PUBLISH_CANDIDATE_ACTION && !is_rework_result(binding, original.outcome())
      })
      .ok_or_else(mismatch)?;
    let original_candidate = original
      .discovery()
      .and_then(|facts| facts.published_candidate())
      .ok_or_else(mismatch)?;
    let data = original.payload().value();
    if origin.work.id() == current.work.id()
      || origin.work.configuration() != current.work.configuration()
      || origin.work.artifacts() != current.work.artifacts()
      || original_candidate.exact().project_id() != intent.candidate.exact().project_id()
      || original_candidate.exact().repository_id() != intent.candidate.exact().repository_id()
      || publication_target(binding)? != intent.target
      || data.get("receipt") != Some(&serde_json::json!(admitted.publication))
      || data.pointer("/external/branch_reference") != Some(&serde_json::json!(admitted.branch))
    {
      return Err(mismatch());
    }
    serde_json::from_value(data["external"]["review_identity"].clone()).map_err(|_| mismatch())
  }

  async fn proof_snapshot<'a>(
    &self,
    run: FactoryRunId,
    snapshot: Option<&'a FactoryRunSnapshot>,
  ) -> Result<Cow<'a, FactoryRunSnapshot>, ApplicationError> {
    if let Some(snapshot) = snapshot {
      if snapshot.run.id() != run {
        return Err(ApplicationError::invalid());
      }
      return Ok(Cow::Borrowed(snapshot));
    }
    let runs = self.runs.as_ref().ok_or(ApplicationError::PublicationRejected(
      FactoryPublicationRejection::CandidateProofMismatch,
    ))?;
    Ok(Cow::Owned(runs.factory_run_snapshot(run).await?))
  }

  async fn prepare_review_record(
    &self,
    request: &FactoryFlowActionRequest<'_>,
    parameters: &Parameters,
    intent: &mut FactoryCandidatePublicationRequest,
    snapshot: Option<&FactoryRunSnapshot>,
    accepted: Option<&FlowNodeRecord>,
  ) -> Result<Option<Timestamp>, ApplicationError> {
    let Some(review) = &parameters.review_record else {
      return Ok(None);
    };
    let snapshot = self.proof_snapshot(request.input.factory_run_id(), snapshot).await?;
    let proofs = Self::check_candidate_proofs(
      &snapshot,
      request.input,
      &intent.candidate,
      parameters.valid_until.as_ref(),
      review,
      PublicationProof::ReviewRecord,
      parameters.require_project_checks,
    )?;
    intent.publish_until = intent.publish_until.into_iter().chain(proofs.review_valid_until).min();
    let retry_at = if parameters.rework_outcome.is_some() {
      // The persisted output digest binds the review identity already checked
      // before publication. Retry needs only the accepted rework and its inputs.
      let accepted_review = accepted
        .map(|record| {
          serde_json::from_value(record.payload().value()["external"]["review_identity"].clone())
            .map_err(|_| ApplicationError::invalid())
        })
        .transpose()?;
      self
        .rework_intent(&snapshot, request.input, intent, &proofs, accepted_review)
        .await?
    } else {
      None
    };
    if parameters.include_verified_checks && intent.rework.is_none() {
      intent
        .review_metadata
        .as_mut()
        .ok_or_else(ApplicationError::invalid)?
        .verification = Some(proofs.verification.public_checks());
    }
    Ok(retry_at)
  }

  fn request(
    &self,
    request: &FactoryFlowActionRequest<'_>,
    parameters: &Parameters,
  ) -> Result<FactoryCandidatePublicationRequest, ApplicationError> {
    let context = request.input.context().ok_or_else(ApplicationError::invalid)?;
    let publish_until = [parameters.valid_until.as_ref(), parameters.review_valid_until.as_ref()]
      .into_iter()
      .flatten()
      .map(|validity| {
        let value = validity
          .project_raw(request.input.payload().value())
          .map_err(|_| ApplicationError::invalid())?;
        parse_expiry(&value)
      })
      .try_fold(None, |earliest: Option<Timestamp>, cutoff| {
        let cutoff = cutoff?;
        Ok::<_, ApplicationError>(Some(earliest.map_or(cutoff, |current| current.min(cutoff))))
      })?;
    let candidate = context.subject().candidate().ok_or_else(ApplicationError::invalid)?;
    if candidate.exact()
      != request
        .input
        .exact_resource()
        .map_err(|_| ApplicationError::invalid())?
    {
      return Err(ApplicationError::invalid());
    }
    let artifact = |name: &FactoryKey| {
      let mut entries = context
        .entries()
        .iter()
        .filter(|entry| entry.logical_identity() == name);
      let entry = entries.next().ok_or_else(ApplicationError::invalid)?;
      if entries.next().is_some() {
        return Err(ApplicationError::invalid());
      }
      match entry.source() {
        FactoryContextReference::Artifact(reference) => Ok(reference.clone()),
        _ => Err(ApplicationError::invalid()),
      }
    };
    let bundle = artifact(&parameters.bundle)?;
    let manifest = artifact(&parameters.manifest)?;
    if bundle.artifact_id() == manifest.artifact_id() {
      return Err(ApplicationError::invalid());
    }
    Ok(FactoryCandidatePublicationRequest {
      operation_id: request.operation_id,
      work_id: request.work_id,
      cycle_id: request.input.cycle_id(),
      accepted_input_digest: request.input.digest().map_err(|_| ApplicationError::invalid())?,
      candidate: candidate.clone(),
      bundle,
      manifest,
      target: parameters.target.clone(),
      review_metadata: parameters
        .review_metadata
        .as_ref()
        .map(|mapping| FactoryPublicationReview::project(mapping, request.input.payload()))
        .transpose()?,
      require_review_url: parameters.require_review_url,
      rework: None,
      permissions: request.permissions.clone(),
      budget: request.budget,
      deadline: request.deadline,
      publish_until,
      started_at: request.started_at,
      authority_expires_at: request.authority_expires_at,
    })
  }

  fn selected_receipt<'a>(
    &self,
    request: &FactoryFlowActionRequest<'a>,
    parameters: &Parameters,
    rework: bool,
  ) -> Result<(&'a FactoryKey, &'a FlowDataSchema), ApplicationError> {
    let selected = if rework {
      parameters
        .rework_outcome
        .as_ref()
        .ok_or_else(ApplicationError::invalid)?
    } else {
      self.outcome.key()
    };
    let outcome = request
      .outcomes
      .iter()
      .find(|outcome| outcome.key() == selected)
      .ok_or_else(ApplicationError::invalid)?;
    let schema = request
      .schemas
      .iter()
      .find(|schema| schema.reference() == outcome.schema())
      .ok_or_else(ApplicationError::invalid)?;
    Ok((outcome.key(), schema))
  }
}
#[async_trait]
impl<P: FactoryCandidatePublisher> FactoryFlowActionPlugin for FactoryCandidatePublicationAction<P> {
  fn identity(&self) -> ImmutableReference {
    self.identity.clone()
  }

  fn validate_installation(&self) -> Result<(), ApplicationError> {
    self.runs.as_ref().map(|_| ()).ok_or_else(ApplicationError::invalid)
  }
  fn validate(&self, binding: &FlowActionBinding, outcomes: &[FlowOutcomeDefinition]) -> Result<(), ApplicationError> {
    let parameters = Parameters::parse(binding)?;
    if binding.action().as_str() != PUBLISH_CANDIDATE_ACTION {
      return Err(ApplicationError::invalid());
    }
    validate_publication_outcomes(&parameters, outcomes, &self.outcome)
  }
  async fn cancel(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    self.cancel_publication(request, requested_at, None).await
  }
  async fn cancel_in_snapshot(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: Timestamp,
    snapshot: crate::FactoryActionSnapshot<'_>,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    self.cancel_publication(request, requested_at, Some(snapshot.0)).await
  }
  async fn execute(
    &self,
    request: FactoryFlowActionRequest<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    self.execute_publication(request, None).await
  }

  async fn execute_in_snapshot(
    &self,
    request: FactoryFlowActionRequest<'_>,
    snapshot: crate::FactoryActionSnapshot<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    self.execute_publication(request, Some(snapshot.0)).await
  }
}

impl<P: FactoryCandidatePublisher> FactoryCandidatePublicationAction<P> {
  async fn cancel_publication(
    &self,
    request: FactoryFlowActionRequest<'_>,
    requested_at: Timestamp,
    snapshot: Option<&FactoryRunSnapshot>,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    let parameters = Parameters::parse(request.binding)?;
    let mut intent = self.request(&request, &parameters)?;
    self
      .prepare_review_record(&request, &parameters, &mut intent, snapshot, None)
      .await?;
    self.publisher.cancel(&intent, requested_at).await
  }

  async fn execute_publication(
    &self,
    request: FactoryFlowActionRequest<'_>,
    snapshot: Option<&FactoryRunSnapshot>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    let parameters = Parameters::parse(request.binding)?;
    let conflict = parameters
      .conflict_outcome
      .as_ref()
      .map(|key| publication_failure(&request, key, FactoryPublicationRejection::PublicationConflict))
      .transpose()?;
    let rejected = parameters.rejected_outcome.as_ref();
    if let Some(key) = rejected {
      for reason in parameters.rejection_reasons() {
        publication_failure_payload(request.outcomes, request.schemas, key, reason)?;
      }
    }
    let observed_at = request.observed_at;
    let mut intent = self.request(&request, &parameters)?;
    let write_claim = FactoryPublicationWriteClaim {
      run_id: request.input.factory_run_id(),
      attempt_id: request.node_attempt_id,
      fence: request.claim_fence,
      reservation_id: FactoryDigest::sha256(
        "octacity.factory.publication-write.v1",
        &[uuid::Uuid::new_v4().as_bytes()],
      ),
      observed_at,
    };
    if observed_at >= intent.deadline {
      return Err(ApplicationError::invalid());
    }
    if let Some(recovery) = request.recovery
      && recovery.retry_at.is_some_and(|retry_at| observed_at < retry_at)
    {
      return Err(ApplicationError::PublicationRecovery(Box::new(recovery.clone())));
    }
    let prepared = self
      .prepare_review_record(&request, &parameters, &mut intent, snapshot, None)
      .await;
    if let Ok(Some(retry_at)) = &prepared
      && observed_at < *retry_at
    {
      return Err(ApplicationError::PublicationDeferred(*retry_at));
    }
    let mut refused_before_write = None;
    let published = async {
      prepared?;
      let (_, schema) = self.selected_receipt(&request, &parameters, intent.rework.is_some())?;
      // Establish compatibility with the entire producer contract before effects.
      if !schema.accepts_all(&publication_shape(
        FlowValueSchema::Enum {
          values: vec![serde_json::json!(intent.candidate.candidate_revision())],
        },
        FlowValueSchema::Enum {
          values: vec![serde_json::json!(intent.candidate.changeset_digest())],
        },
        intent.require_review_url,
        intent.rework.is_some(),
      )?) {
        return Err(ApplicationError::invalid());
      }
      let expires_at = intent.attempt_deadline()?.min(intent.authority_expires_at);
      let confirmation = request.recovery.filter(|state| state.requires_write_confirmation());
      let reserved = if intent.rework.is_none()
        && confirmation.is_none()
        && let Some(runs) = self.runs.as_ref()
      {
        Some(
          runs
            .factory_publication_write_reserved(write_claim.run_id, write_claim.attempt_id, expires_at)
            .await?,
        )
      } else {
        None
      };
      if confirmation.is_some() || reserved == Some(true) {
        let review_identity = confirmation
          .and_then(|state| state.accepted_write.as_ref())
          .and_then(|write| write.review_identity.as_ref());
        return match self.publisher.confirm_write(&intent, review_identity).await {
          Ok(Some(publication))
            if review_identity.is_none_or(|review| &publication.facts.review_identity == review) =>
          {
            Ok(publication)
          }
          Ok(Some(_)) => Err(ApplicationError::PreconditionFailed),
          Ok(None) | Err(ApplicationError::Store(StoreError::Unavailable)) => {
            Err(ApplicationError::PublicationUnconfirmed)
          }
          Err(error) => Err(error),
        };
      }
      match self.publisher.observe(&intent).await {
        Ok(Some(publication)) => Ok(publication),
        Ok(None) if intent.publish_until.is_some_and(|cutoff| observed_at >= cutoff) => {
          // A legacy Flow cannot route expiry without a configured rejection outcome.
          // A retained reservation or ACK was already routed to confirmation above.
          if intent.rework.is_none()
            && (rejected.is_none()
              || (reserved != Some(false) && request.recovery.is_some_and(|state| !state.confirms_no_write())))
          {
            Err(ApplicationError::PublicationUnconfirmed)
          } else {
            Err(ApplicationError::PublicationRejected(
              FactoryPublicationRejection::ValidationExpired,
            ))
          }
        }
        Ok(None) => match async {
          if let Some(review) = &parameters.review_valid_until {
            let snapshot = self
              .proof_snapshot(request.input.factory_run_id(), snapshot)
              .await
              .map_err(|error| match error {
                ApplicationError::Store(StoreError::Unavailable) if intent.rework.is_none() => {
                  ApplicationError::PublicationUnconfirmed
                }
                other => other,
              })?;
            Self::check_candidate_proofs(
              &snapshot,
              request.input,
              &intent.candidate,
              parameters.valid_until.as_ref(),
              review,
              PublicationProof::Review,
              parameters.require_project_checks,
            )?;
          }
          self.publish_with_reservation(&intent, write_claim, expires_at).await
        }
        .await
        {
          Err(ApplicationError::PublicationBeforeWriteRejected(reason)) if intent.rework.is_none() => {
            refused_before_write = Some(write_claim);
            Err(ApplicationError::PublicationRejected(reason))
          }
          Err(ApplicationError::PublicationDeferred(retry_at)) if intent.rework.is_none() => {
            // After a publish command, throttling can mask the result of a PR write.
            Err(ApplicationError::PublicationRecovery(Box::new(FactoryActionRecovery {
              write_may_have_applied: true,
              retry_at: Some(retry_at),
              ..FlowResultRejection::PublicationUnconfirmed.into()
            })))
          }
          Err(
            error @ (ApplicationError::Store(StoreError::Unavailable)
            | ApplicationError::PublicationTimedOut(_)
            | ApplicationError::PublicationRejected(FactoryPublicationRejection::ValidationExpired)),
          ) => {
            // A write may lose its reply, or the write deadline may expire after the first read.
            // Recover only by observing the original intent under the remaining authority.
            let before_write_expiry = intent.rework.is_none()
              && matches!(
                error,
                ApplicationError::PublicationRejected(FactoryPublicationRejection::ValidationExpired)
              );
            if before_write_expiry {
              refused_before_write = Some(write_claim);
            }
            let pending = match (intent.rework.is_none(), before_write_expiry) {
              (_, true) => Some(FactoryActionRecovery {
                write_ruled_out: true,
                ..FlowResultRejection::PublicationUnconfirmed.into()
              }),
              (true, false) => publication_write_recovery(&error),
              (false, false) => None,
            };
            let observation = if pending
              .as_ref()
              .is_some_and(FactoryActionRecovery::requires_write_confirmation)
            {
              self.publisher.confirm_write(&intent, None).await
            } else {
              self.publisher.observe(&intent).await
            };
            if before_write_expiry && rejected.is_some() && matches!(observation, Ok(None)) {
              return Err(error);
            }
            if let Some(mut pending) = pending
              && matches!(
                observation,
                Ok(None)
                  | Err(
                    ApplicationError::Store(StoreError::Unavailable)
                      | ApplicationError::PublicationTimedOut(_)
                      | ApplicationError::PublicationDeferred(_)
                  )
              )
            {
              match observation {
                Err(ApplicationError::PublicationDeferred(retry_at)) => pending.retry_at = Some(retry_at),
                Err(ApplicationError::PublicationTimedOut(phase))
                  if pending.rejection == FlowResultRejection::PublicationUnconfirmed =>
                {
                  pending.rejection = FlowResultRejection::PublicationTimedOut { phase };
                }
                _ => {}
              }
              return Err(if before_write_expiry {
                ApplicationError::PublicationReservationRecovery(Box::new((pending, write_claim)))
              } else {
                ApplicationError::PublicationRecovery(Box::new(pending))
              });
            }
            match observation {
              Ok(Some(publication)) => Ok(publication),
              Err(
                error @ (ApplicationError::PreconditionFailed
                | ApplicationError::PublicationRejected(_)
                | ApplicationError::PublicationDeferred(_)),
              ) => Err(error),
              Ok(None) if matches!(error, ApplicationError::Store(StoreError::Unavailable)) => {
                Err(ApplicationError::PublicationUnconfirmed)
              }
              Err(ApplicationError::Store(StoreError::Unavailable))
                if !matches!(error, ApplicationError::PublicationTimedOut(_)) =>
              {
                Err(ApplicationError::PublicationUnconfirmed)
              }
              Err(recovery @ ApplicationError::PublicationTimedOut(_))
                if !matches!(error, ApplicationError::PublicationTimedOut(_)) =>
              {
                Err(recovery)
              }
              _ => Err(error),
            }
          }
          result => result,
        },
        Err(ApplicationError::PublicationDeferred(retry_at)) if intent.rework.is_none() => {
          Err(ApplicationError::PublicationRecovery(Box::new(FactoryActionRecovery {
            write_ruled_out: true,
            retry_at: Some(retry_at),
            ..FlowResultRejection::PublicationUnconfirmed.into()
          })))
        }
        Err(ApplicationError::PublicationTimedOut(phase)) if reserved == Some(false) => {
          Err(ApplicationError::PublicationRecovery(Box::new(FactoryActionRecovery {
            write_ruled_out: true,
            ..FlowResultRejection::PublicationTimedOut { phase }.into()
          })))
        }
        Err(ApplicationError::Store(StoreError::Unavailable)) if intent.rework.is_none() => {
          Err(ApplicationError::PublicationUnconfirmed)
        }
        Err(error) => Err(error),
      }
    }
    .await;
    if let Err(ApplicationError::PublicationDeferred(retry_at)) = &published
      && let Some(update) = &intent.rework
    {
      self
        .runs
        .as_ref()
        .ok_or_else(ApplicationError::invalid)?
        .save_factory_review_publication_checkpoint(
          request.input.factory_run_id(),
          publication_checkpoint_key(update.update_id, &intent.target),
          &octacity_server_store::FactoryReviewPublicationCheckpoint {
            review: update.review.clone(),
            retry_at: Some(*retry_at),
          },
        )
        .await?;
    }
    let mut publication = match published {
      Err(ApplicationError::PublicationDeferred(retry_at)) if intent.rework.is_none() => {
        return Err(ApplicationError::PublicationRecovery(Box::new(FactoryActionRecovery {
          retry_at: Some(retry_at),
          ..FlowResultRejection::PublicationUnconfirmed.into()
        })));
      }
      Err(ApplicationError::PreconditionFailed) => {
        return settle_publication_rejection(conflict, refused_before_write, ApplicationError::PreconditionFailed);
      }
      Err(ApplicationError::PublicationRejected(reason)) => {
        // The frozen outcome schema also decides whether it can represent newer safe reasons.
        let configured = rejected.and_then(|key| publication_failure(&request, key, reason).ok());
        return settle_publication_rejection(configured, refused_before_write, ApplicationError::invalid());
      }
      result => result?,
    };
    if !intent.require_review_url {
      publication.facts.review_url = None;
    }
    if publication.operation_id != intent.operation_id
      || publication.candidate != intent.candidate
      || publication.facts.remote_head != *intent.candidate.candidate_revision()
      || (intent.require_review_url && publication.facts.review_url.is_none())
      || intent.rework.as_ref().map_or_else(
        || publication.facts.summary_observation.is_some(),
        |update| {
          publication.facts.branch_reference != update.branch
            || publication.facts.review_identity != update.review
            || publication.facts.summary_observation.is_none()
        },
      )
      || publication.usage.attempts != 0
      || publication.usage.validate(intent.budget).is_err()
    {
      return Err(ApplicationError::invalid());
    }
    if intent.rework.is_none() && publication.facts.review_state == FactoryReviewState::Closed {
      return settle_publication_rejection(conflict, refused_before_write, ApplicationError::PreconditionFailed);
    }
    let discovery = if let Some(update) = &intent.rework {
      let verified = intent
        .review_metadata
        .as_ref()
        .and_then(|metadata| metadata.verification.as_ref())
        .ok_or_else(ApplicationError::invalid)?;
      FlowDiscoveryFacts::review_update(
        publication.candidate.clone(),
        publication.facts.review_url.clone(),
        octacity_server_factory::FactoryPrUpdateVerification {
          operation_id: update.update_id,
          protected_checks_passed: verified.protected_checks_passed,
          passed_public_targets: verified.passed_public_targets.clone(),
        },
      )
    } else {
      match &publication.facts.review_url {
        Some(url) => FlowDiscoveryFacts::candidate_with_review(publication.candidate.clone(), url.clone()),
        None => FlowDiscoveryFacts::candidate(publication.candidate.clone()),
      }
    };
    let (outcome, schema) = self.selected_receipt(&request, &parameters, intent.rework.is_some())?;
    let outbox = match &intent.rework {
      Some(update) if publication.facts.summary_pending() == Some(true) => {
        vec![FactoryNodeOutboxEffect {
          operation_id: update.update_id,
          kind: review_summary::effect_kind(&self.identity)?,
        }]
      }
      _ => vec![],
    };
    Ok(FactoryFlowActionObservation {
      discovery: Some(discovery),
      outcome: outcome.clone(),
      payload: FlowPayload::new(
        schema,
        publication_payload(publication.receipt, &publication.candidate, &publication.facts),
      )
      .map_err(|_| ApplicationError::invalid())?,
      usage: publication.usage,
      outbox,
    })
  }
}
fn publication_checkpoint_key(update: FactoryDigest, target: &ImmutableReference) -> FactoryDigest {
  FactoryDigest::sha256(
    "octacity.delivery.review-publication-checkpoint.v1",
    &[
      &update.as_bytes(),
      target.identity().as_str().as_bytes(),
      target.version().as_str().as_bytes(),
      &target.digest().as_bytes(),
    ],
  )
}

fn publication_write_recovery(error: &ApplicationError) -> Option<FactoryActionRecovery> {
  let (reason, write_may_have_applied) = match *error {
    ApplicationError::PublicationTimedOut(phase) => (
      FlowResultRejection::PublicationTimedOut { phase },
      matches!(
        phase,
        FactoryPublicationPhase::Adapter
          | FactoryPublicationPhase::ReadPullRequest
          | FactoryPublicationPhase::CreatePullRequest
          | FactoryPublicationPhase::UpdatePullRequest
      ),
    ),
    ApplicationError::Store(StoreError::Unavailable) => (FlowResultRejection::PublicationUnconfirmed, true),
    _ => return None,
  };
  Some(FactoryActionRecovery {
    write_may_have_applied,
    ..reason.into()
  })
}

fn settle_publication_rejection(
  configured: Option<FactoryFlowActionObservation>,
  reservation: Option<FactoryPublicationWriteClaim>,
  fallback: ApplicationError,
) -> Result<FactoryFlowActionObservation, ApplicationError> {
  match (configured, reservation) {
    (Some(result), None) => Ok(result),
    (Some(result), Some(claim)) => Err(ApplicationError::PublicationRejectionWithReservation(Box::new((
      result.outcome,
      result.payload,
      claim,
    )))),
    (None, Some(claim)) => Err(ApplicationError::PublicationReservationRecovery(Box::new((
      FactoryActionRecovery {
        write_ruled_out: true,
        ..FlowResultRejection::PublicationUnconfirmed.into()
      },
      claim,
    )))),
    (None, None) => Err(fallback),
  }
}

fn publication_failure(
  request: &FactoryFlowActionRequest<'_>,
  key: &FactoryKey,
  reason: FactoryPublicationRejection,
) -> Result<FactoryFlowActionObservation, ApplicationError> {
  Ok(FactoryFlowActionObservation {
    discovery: None,
    outcome: key.clone(),
    payload: publication_failure_payload(request.outcomes, request.schemas, key, reason)?,
    usage: BudgetUsage::default(),
    outbox: vec![],
  })
}

fn publication_failure_payload(
  outcomes: &[FlowOutcomeDefinition],
  schemas: &[FlowDataSchema],
  key: &FactoryKey,
  reason: FactoryPublicationRejection,
) -> Result<FlowPayload, ApplicationError> {
  let outcome = outcomes
    .iter()
    .find(|outcome| outcome.key() == key)
    .ok_or_else(ApplicationError::invalid)?;
  let schema = schemas
    .iter()
    .find(|schema| schema.reference() == outcome.schema())
    .ok_or_else(ApplicationError::invalid)?;
  FlowPayload::new(schema, serde_json::json!({"reason":reason})).map_err(|_| ApplicationError::invalid())
}

fn publication_payload(
  receipt: FactoryDigest,
  candidate: &CandidateSubject,
  facts: &FactoryPublicationFacts,
) -> serde_json::Value {
  serde_json::json!({"receipt":receipt,"candidate_revision":candidate.candidate_revision(),"changeset_digest":candidate.changeset_digest(),"external":facts})
}

/// Checks the invariant receipt shape before offering or saving a publisher.
pub(crate) fn publication_receipt_is_compatible(schema: &FlowDataSchema, require_review_url: bool) -> bool {
  publication_receipt_matches(schema, require_review_url, false)
}

fn publication_receipt_matches(schema: &FlowDataSchema, require_review_url: bool, rework: bool) -> bool {
  let FlowValueSchema::Object { fields } = schema.shape() else {
    return false;
  };
  let Some(revision) = fields
    .get(&FactoryKey::new("candidate_revision").expect("static key"))
    .map(FlowFieldSchema::value)
  else {
    return false;
  };
  let digest_shape = FlowValueSchema::String {
    min_bytes: 64,
    max_bytes: 64,
  };
  let changeset = fields
    .get(&FactoryKey::new("changeset_digest").expect("static key"))
    .map(FlowFieldSchema::value);
  let changeset = match changeset {
    Some(shape @ FlowValueSchema::Enum { values })
      if values.iter().all(|value| {
        value
          .as_str()
          .is_some_and(|value| value.parse::<FactoryDigest>().is_ok())
      }) =>
    {
      shape.clone()
    }
    _ => digest_shape,
  };
  let valid = match revision {
    FlowValueSchema::String { max_bytes, .. } => *max_bytes > 0,
    FlowValueSchema::Enum { values } => values.iter().all(|value| value.as_str().is_some_and(|s| !s.is_empty())),
    _ => false,
  };
  // Context supplies the revision and changeset. Legacy receipts may pin an
  // exact digest; the executor still validates the actual candidate value.
  valid
    && publication_shape(revision.clone(), changeset, require_review_url, rework)
      .is_ok_and(|producer| schema.accepts_all(&producer))
}

fn object<'a>(
  fields: impl IntoIterator<Item = (&'a str, FlowValueSchema)>,
) -> Result<FlowValueSchema, ApplicationError> {
  Ok(FlowValueSchema::Object {
    fields: fields
      .into_iter()
      .map(|(name, shape)| {
        Ok((
          FactoryKey::new(name).map_err(|_| ApplicationError::invalid())?,
          FlowFieldSchema::required(shape),
        ))
      })
      .collect::<Result<_, ApplicationError>>()?,
  })
}

fn publication_shape(
  revision: FlowValueSchema,
  changeset_digest: FlowValueSchema,
  require_review_url: bool,
  rework: bool,
) -> Result<FlowValueSchema, ApplicationError> {
  let text = |min_bytes, max_bytes| FlowValueSchema::String { min_bytes, max_bytes };
  let mut external = vec![
    ("branch_reference", text(1, 1024)),
    ("remote_head", revision.clone()),
    ("review_identity", text(1, 256)),
    (
      "review_state",
      FlowValueSchema::Enum {
        values: vec![serde_json::json!("open"), serde_json::json!("merged_externally")],
      },
    ),
  ];
  if require_review_url {
    external.push(("review_url", text(1, 2048)));
  }
  let receipt = object([
    ("receipt", text(64, 64)),
    ("candidate_revision", revision),
    ("changeset_digest", changeset_digest),
    ("external", object(external)?),
  ])?;
  if rework {
    review_branch_receipt_shape(receipt).map_err(|_| ApplicationError::invalid())
  } else {
    Ok(receipt)
  }
}

/// Extends the ordinary publication receipt for a verified append to an existing review.
pub(crate) fn review_branch_receipt_shape(mut receipt: FlowValueSchema) -> Result<FlowValueSchema, FactoryError> {
  let invalid = || FactoryError::InvalidConfiguration {
    field: "review branch receipt",
  };
  let external_key = FactoryKey::new("external")?;
  let FlowValueSchema::Object { fields } = &mut receipt else {
    return Err(invalid());
  };
  let FlowValueSchema::Object { fields: mut external } = fields.get(&external_key).ok_or_else(invalid)?.value().clone()
  else {
    return Err(invalid());
  };
  external.insert(
    FactoryKey::new("summary_pending")?,
    FlowFieldSchema::required(FlowValueSchema::Boolean),
  );
  external.insert(
    FactoryKey::new("review_state")?,
    FlowFieldSchema::required(FlowValueSchema::Enum {
      values: ["open", "closed", "merged_externally"]
        .map(|state| serde_json::json!(state))
        .to_vec(),
    }),
  );
  fields.insert(
    external_key,
    FlowFieldSchema::required(FlowValueSchema::Object { fields: external }),
  );
  Ok(receipt)
}

#[cfg(test)]
mod tests {
  use super::*;
  use octacity_server_store::testing::{InMemoryFactoryConfigurationStore, factory_node_journal_contract_fixture};

  #[test]
  fn an_unsplit_publisher_cannot_accept_a_rework_handoff() {
    struct UnsplitPublisher;

    #[async_trait]
    impl FactoryCandidatePublisher for UnsplitPublisher {
      async fn observe(
        &self,
        _: &FactoryCandidatePublicationRequest,
      ) -> Result<Option<FactoryCandidatePublication>, ApplicationError> {
        unreachable!()
      }

      async fn publish(
        &self,
        _: &FactoryCandidatePublicationRequest,
      ) -> Result<FactoryCandidatePublication, ApplicationError> {
        panic!("ordinary provider calls must never execute under the rework handoff")
      }

      async fn cancel(
        &self,
        _: &FactoryCandidatePublicationRequest,
        _: Timestamp,
      ) -> Result<Option<BudgetUsage>, ApplicationError> {
        unreachable!()
      }
    }

    crate::factory::admission::tests::factory_admission_tests::run_ready(async {
      let fixture = factory_node_journal_contract_fixture();
      let store = InMemoryFactoryConfigurationStore::new();
      let work = &fixture.admission.work;
      let attempt = &fixture.attempt;
      let id = FactoryDigest::from_bytes([41; 32]);
      let exact = work.subject().repository().unwrap();
      let request = FactoryCandidatePublicationRequest {
        operation_id: id,
        work_id: work.id(),
        cycle_id: attempt.workflow_cycle_id(),
        accepted_input_digest: id,
        candidate: CandidateSubject::new(exact.clone(), ImmutableRevision::new("new-head").unwrap(), id),
        bundle: work.artifacts().task().clone(),
        manifest: work.artifacts().task().clone(),
        target: ImmutableReference::new("published-branch".parse().unwrap(), "v1".parse().unwrap(), id),
        review_metadata: None,
        rework: Some(FactoryReviewBranchUpdate {
          update_id: id,
          publication: id,
          repository: "417".parse().unwrap(),
          review: FactorySafeText::new("23").unwrap(),
          branch: FactorySafeText::new("refs/heads/review").unwrap(),
          head: exact.base_revision().clone(),
          decision: id,
          verification: id,
        }),
        require_review_url: false,
        permissions: FactoryPermissionSet::deny_all(),
        budget: attempt.budget(),
        deadline: attempt.deadline(),
        publish_until: None,
        started_at: attempt.started_at(),
        authority_expires_at: attempt.claim().expires_at(),
      };
      let admission = FactoryReviewUpdateAdmission {
        runs: &store,
        claim: FactoryPublicationWriteClaim {
          run_id: fixture.admission.run.id(),
          attempt_id: attempt.id(),
          fence: attempt.claim().fence(),
          reservation_id: id,
          observed_at: attempt.started_at(),
        },
        expires_at: request.authority_expires_at,
      };
      let result = UnsplitPublisher.publish_rework(&request, admission).await;
      assert!(
        matches!(result, Err(ApplicationError::CapabilityUnavailable)),
        "{result:?}"
      );
    });
  }
}
