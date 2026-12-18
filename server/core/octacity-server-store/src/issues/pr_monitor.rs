//! Durable observation leases for published pull requests.
use crate::{IssueCodeReviewAssociation, IssueCodeReviewObservation};
use octacity_server_factory::{FactoryDigest, FactorySafeText};
use std::collections::BTreeMap;

/// A fenced poll of one confirmed Delivery association.
#[derive(Debug)]
pub struct PrMonitorClaim {
  /// Stored monitor identity.
  pub id: i64,
  /// Opaque token changed whenever a claim is taken over.
  pub fence: uuid::Uuid,
  /// Start of the observation lease under the Server clock.
  pub claimed_at: octacity_server_domain::Timestamp,
  /// Exact read grant and enabled continuation policy fingerprint.
  pub policy: FactoryDigest,
  /// Published head branch retained from the original receipt.
  pub branch: FactorySafeText,
  /// Immutable confirmed Delivery association.
  pub association: IssueCodeReviewAssociation,
  /// Consecutive unsuccessful polls used to calculate bounded backoff.
  pub failures: u16,
}

/// Outcome of an authorized observation attempt, without execution authority.
pub enum PrMonitorPoll {
  /// One exact scoped observation. Merge or closure retires the monitor.
  Observed(Box<IssueCodeReviewObservation>),
  /// Metadata changed after reading the earlier head's feedback.
  Rechecked {
    /// Authorized feedback on the preceding PR state, with its original time.
    earlier: Box<IssueCodeReviewObservation>,
    /// Fresh metadata controlling the monitor's next state.
    current: Box<IssueCodeReviewObservation>,
  },
  /// The open observation was already saved during reconciliation.
  Retained,
  /// The eligible intent remains pending after a durable admission refusal.
  AdmissionBlocked(PrReworkAdmissionBlocker),
  /// Observation was unavailable. Retain the last accepted observation.
  Unavailable,
  /// The pinned policy or read authority no longer permits observation.
  Blocked,
}

/// Retained scheduler status, independent of the last successful observation.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrMonitorStatus {
  /// Polling is scheduled or in progress.
  Waiting,
  /// The last poll failed to obtain an observation.
  Unavailable,
  /// The installed policy or read authority blocks observation.
  Blocked,
  /// A confirmed closure or merge retired the monitor.
  Finished,
}

/// Scoped read of an enrolled monitor. No lease, policy identity or feedback text is exposed.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct IssuePrMonitor {
  /// Latest persisted scheduling status.
  pub status: PrMonitorStatus,
  /// Run that originally published this PR, subject to independent Run visibility.
  pub origin_run_id: octacity_server_factory::FactoryRunId,
  /// Last observation accepted by this monitor, separately from manual refreshes.
  pub observation: Option<IssueCodeReviewObservation>,
  /// Original publication's scoped local association.
  pub origin: Option<crate::IssueWorkAssociation>,
  /// Current unconsumed signals, excluding the private remediation input.
  pub pending: Option<IssuePrPendingRework>,
  /// Newest eligible Run with active work first, independent of the requested historical result.
  pub current_run: Option<IssuePrReworkRun>,
  /// Bounded recent continuation Runs, or the exact Run requested.
  pub runs: Vec<IssuePrReworkRun>,
  /// Newest visible accepted branch receipt, or the selected Run's receipt on an exact read.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub publication: Option<IssuePrPublishedRun>,
}

/// Compact trusted branch receipt and current summary delivery status.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct IssuePrPublishedRun {
  /// Independently authorized Work association.
  pub association: crate::IssueWorkAssociation,
  /// Exact commit confirmed by the PR update.
  pub commit: octacity_server_domain::ImmutableRevision,
  /// Public proof sealed with new receipts. Exact legacy reads can resolve older proof.
  pub verification: Option<octacity_server_factory::FactoryPrUpdateVerification>,
  /// Whether the original receipt deferred confirmation of the PR summary.
  pub summary_pending: bool,
  /// Current result of the exact deferred summary operation.
  pub summary_delivery: Option<crate::FactoryOutboxState>,
}

/// Allowlisted category of a retained rework trigger.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePrReworkReason {
  /// An authorized human requested changes.
  HumanReview,
  /// A required check reported a test defect.
  RequiredCheck,
}

/// Why an authorized rework input has not been admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum IssuePrPendingReason {
  /// The input is eligible for admission.
  Ready,
  /// An existing Run owns the slot.
  ActiveRun,
  /// The PR's configured allowance has been exhausted.
  RoundLimit,
}

/// Read-only pending rework, with no native event identifiers or feedback text.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct IssuePrPendingRework {
  /// Admission status at the time of the observation.
  pub reason: IssuePrPendingReason,
  /// Distinct kinds of authorized feedback.
  pub reasons: Vec<IssuePrReworkReason>,
  /// Safe refusal for this exact pending intent, independently of provider read status.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub admission_blocker: Option<PrReworkAdmissionBlocker>,
}

/// Allowlisted reasons an eligible PR intent could not be admitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PrReworkAdmissionBlocker {
  /// Current launch policy disallows automatic Work.
  LaunchPolicyDenied,
  /// The configured capture step cannot use the exact PR head.
  CheckoutMismatch,
  /// A required admission capability or configuration is unavailable.
  AdmissionUnavailable,
}

/// A rework Run recorded under this PR monitor.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize, serde::Serialize)]
pub struct IssuePrReworkRun {
  /// Exact local association, independently authorized on presentation.
  pub association: crate::IssueWorkAssociation,
  /// Immutable PR head used at admission.
  pub head: octacity_server_domain::ImmutableRevision,
  /// Distinct kinds of the original authorized feedback.
  pub reasons: Vec<IssuePrReworkReason>,
}

/// Bounded lifecycle and outcome for an Issue's follow-up link.
#[derive(Clone, Debug)]
pub struct IssuePrRunStatus {
  /// Exact Run and Work identity in the requested Project.
  pub run_id: octacity_server_factory::FactoryRunId,
  /// Immutable Work linked to the Run.
  pub work_id: octacity_server_factory::WorkEnvelopeId,
  /// Retained lifecycle state.
  pub state: octacity_server_factory::FactoryRunState,
  /// Version used to fence an optional historical journal read.
  pub version: octacity_server_factory::FactoryRunVersion,
  /// Safe terminal outcome, if available.
  pub completion: Option<crate::FactoryRunCompletionSummary>,
  /// Safe unresolved failure, if included in the backend's bounded projection.
  pub failure: Option<IssuePrExecutionStop>,
  /// Reason retained by the current lifecycle checkpoint, including stops before an attempt.
  pub flow_failure: Option<crate::FactoryFlowFailureReason>,
  /// Whether the current checkpoint rejected a node's resolved input.
  pub input_rejected: bool,
}

/// Safe fields read from an execution stop receipt for the Issue continuation.
/// Historical receipts can omit diagnostic flags.
#[derive(Clone, Debug, Eq, PartialEq, serde::Deserialize)]
pub struct IssuePrExecutionStop {
  /// Failure before Build dispatch.
  pub preparation_failure: Option<octacity_server_factory::FlowPreparationFailure>,
  /// Rejected credential access before startup.
  #[serde(default)]
  pub credential_check_failed: bool,
  /// Retained environment preparation cause.
  pub environment_failure: Option<octacity_server_factory::EnvironmentPreparationFailure>,
  /// Positive evidence that execution did not start.
  #[serde(default)]
  pub execution_not_started: bool,
  /// Positive evidence that the execution timed out.
  #[serde(default)]
  pub execution_timed_out: bool,
  /// Rejection of the retained result by the execution owner.
  pub rejection: Option<octacity_server_factory::FlowResultRejection>,
}

impl From<crate::FactoryRunFailureSummary> for IssuePrExecutionStop {
  fn from(summary: crate::FactoryRunFailureSummary) -> Self {
    Self {
      preparation_failure: summary.preparation_failure,
      credential_check_failed: summary.credential_check_failed,
      environment_failure: summary.environment_failure,
      execution_not_started: summary.execution_not_started,
      execution_timed_out: summary.execution_timed_out,
      rejection: summary.rejection,
    }
  }
}

/// Namespace reserved for the fenced PR continuation admission operation.
pub const PR_REWORK_SOURCE: &str = "delivery-pr-rework";
/// Execution-ready rework input. Older contracts retain their recorded routing.
pub const PR_REWORK_EXECUTION_VERSION: &str = "v2";
/// Maximum distinct feedback identities in one rework observation.
pub const MAX_REWORK_TRIGGERS: u16 = 64;
/// Maximum number of bounded comments or check summaries frozen for the model.
pub const MAX_REWORK_FINDINGS: u16 = 12;
/// Recent follow-up links per PR in collection reads. Exact Run lookup has no recency limit.
pub const MAX_RECENT_PR_REWORK_RUNS: u16 = 3;

/// Bounded, authorized observations keyed by their verified native event digest.
pub type PrReworkFeedback = BTreeMap<FactoryDigest, Vec<FactorySafeText>>;

/// Result of comparing fresh PR feedback with the accepted admission history.
pub enum PrReworkDecision {
  /// No current unconsumed trigger, or automatic rework is disabled.
  Idle,
  /// An existing Run owns the slot. The fresh signals are retained for reassessment.
  Pending,
  /// The PR has exhausted its round allowance. The current cause remains recorded.
  LimitReached,
  /// The same observation produced one immutable admission input.
  Ready(Box<PrReworkIntent>),
}

/// Native event identities selected by the installed PR continuation policy.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd, serde::Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum PrReworkTrigger {
  /// One submitted human change request with verified current authority.
  HumanReview {
    /// Stable provider review ID.
    id: u64,
  },
  /// One confirmed required check attempt classified as a test defect.
  RequiredCheck {
    /// Stable provider check run identity.
    id: octacity_server_factory::ExternalWorkIdentity,
  },
}

impl PrReworkTrigger {
  /// Immutable event identity, independent of poll time and ordering.
  pub fn digest(&self) -> FactoryDigest {
    let (kind, id) = match self {
      Self::HumanReview { id } => ("human-review", id.to_string()),
      Self::RequiredCheck { id } => ("required-check", id.to_string()),
    };
    FactoryDigest::sha256("octacity.delivery-pr-trigger.v1", &[kind.as_bytes(), id.as_bytes()])
  }
}

/// One frozen Work admission intent derived from an exact, open PR observation.
///
/// A new poll of the same head and event set can recover the same intent even
/// when its transport request, timestamp and lease have changed.
#[derive(Debug, serde::Serialize)]
pub struct PrReworkIntent {
  monitor_id: i64,
  association: FactoryDigest,
  policy: FactoryDigest,
  branch: FactorySafeText,
  head: octacity_server_domain::ImmutableRevision,
  publication: FactoryDigest,
  origin: crate::IssueWorkAssociation,
  #[serde(skip)]
  native_repository: octacity_server_factory::ExternalWorkIdentity,
  triggers: std::collections::BTreeSet<PrReworkTrigger>,
  #[serde(skip_serializing_if = "Vec::is_empty")]
  remediation: Vec<FactorySafeText>,
  #[serde(skip)]
  fence: uuid::Uuid,
  #[serde(skip)]
  observed_at: octacity_server_domain::Timestamp,
}

impl PrReworkIntent {
  /// The released Coder input contract distinguishes the implementation role from other reasoning steps.
  pub fn is_execution_coder(
    node: &octacity_server_factory::FlowNodeDefinition,
    schemas: &[octacity_server_factory::FlowDataSchema],
  ) -> bool {
    node.kind() == octacity_server_factory::FlowNodeKind::Reasoning
      && node.input_schema().is_some_and(|reference| {
        schemas
          .iter()
          .any(|schema| schema.reference() == reference && schema.is_pr_rework_coder_input())
      })
  }

  /// Freezes bounded, provider-verified event identities and original lineage.
  pub fn new(
    claim: &PrMonitorClaim,
    observation: &IssueCodeReviewObservation,
    triggers: impl IntoIterator<Item = PrReworkTrigger>,
  ) -> Result<Self, crate::StoreError> {
    let crate::IssueCodeReviewProvenance::Delivery { receipt } = claim.association.provenance else {
      return Err(rework_conflict());
    };
    let origin = &claim
      .association
      .binding
      .as_ref()
      .ok_or_else(rework_conflict)?
      .association;
    observation.validate()?;
    let head = observation.head.clone().ok_or_else(rework_conflict)?;
    if observation.selection != claim.association.selection
      || observation.state != Some(crate::IssueCodeReviewState::Open)
      || observation.draft != Some(false)
      || origin.requirements_version.is_none()
    {
      return Err(rework_conflict());
    }
    let triggers = triggers
      .into_iter()
      .take(usize::from(MAX_REWORK_TRIGGERS) + 1)
      .collect::<Vec<_>>();
    if triggers.is_empty()
      || triggers.len() > usize::from(MAX_REWORK_TRIGGERS)
      || triggers
        .iter()
        .any(|trigger| matches!(trigger, PrReworkTrigger::HumanReview { id: 0 }))
    {
      return Err(rework_conflict());
    }
    Ok(Self {
      monitor_id: claim.id,
      association: claim.association.id,
      policy: claim.policy,
      branch: claim.branch.clone(),
      head,
      publication: receipt,
      origin: origin.clone(),
      native_repository: claim.association.selection.item.resource.clone(),
      triggers: triggers.into_iter().collect(),
      remediation: Vec::new(),
      fence: claim.fence,
      observed_at: observation.observed_at,
    })
  }

  /// Freezes one executable-contract batch of unconsumed signals, with safe fallback notes.
  /// Legacy admission retains its original trigger set and skips this projection.
  #[must_use]
  pub fn with_execution_feedback(mut self, feedback: &PrReworkFeedback) -> Self {
    let (reviews, checks): (Vec<_>, Vec<_>) = self
      .triggers
      .into_iter()
      .partition(|trigger| matches!(trigger, PrReworkTrigger::HumanReview { .. }));
    let limit = usize::from(MAX_REWORK_FINDINGS);
    // Alternate reviews and checks. Only claim events represented in this round.
    let selected = (0..reviews.len().max(checks.len()))
      .flat_map(|index| [reviews.get(index), checks.get(index)].into_iter().flatten())
      .take(limit)
      .cloned()
      .collect::<Vec<_>>();
    let notes = selected
      .iter()
      .map(|trigger| feedback.get(&trigger.digest()).map_or(&[][..], Vec::as_slice))
      .collect::<Vec<_>>();
    self.remediation = selected
      .iter()
      .zip(&notes)
      .map(|(trigger, notes)| {
        notes.first().cloned().unwrap_or_else(|| {
          let fallback = match trigger {
            PrReworkTrigger::HumanReview { id } => {
              format!("Human review {id} requested changes without a usable note.")
            }
            PrReworkTrigger::RequiredCheck { .. } => "A required check failed without usable details.".into(),
          };
          FactorySafeText::new(fallback).expect("fixed bounded feedback")
        })
      })
      .collect();
    // Take one note from each event before taking another from any event.
    self.remediation.extend(
      (1..limit)
        .flat_map(|index| notes.iter().filter_map(move |notes| notes.get(index)))
        .take(limit - selected.len())
        .cloned(),
    );
    self.triggers = selected.into_iter().collect();
    self
  }

  /// Matches the persisted monitor identity for receipt recovery across leases and policy rekeys.
  pub fn matches_monitor(&self, claim: &PrMonitorClaim) -> bool {
    self.monitor_id == claim.id
      && self.association == claim.association.id
      && self.branch == claim.branch
      && matches!(claim.association.provenance, crate::IssueCodeReviewProvenance::Delivery { receipt } if receipt == self.publication)
      && claim
        .association
        .binding
        .as_ref()
        .is_some_and(|binding| binding.association == self.origin)
  }

  /// Exact current PR head to use as the new Work's repository revision.
  pub const fn head(&self) -> &octacity_server_domain::ImmutableRevision {
    &self.head
  }

  /// Original publication's linked Work and accepted Issue revision.
  pub const fn origin(&self) -> &crate::IssueWorkAssociation {
    &self.origin
  }

  /// Confirmed receipt that anchors the original exact verifier inputs.
  pub const fn publication(&self) -> FactoryDigest {
    self.publication
  }

  /// Whether this observation belongs to the current policy and lease for a fresh admission.
  pub fn observed_under(&self, claim: &PrMonitorClaim, admitted_at: octacity_server_domain::Timestamp) -> bool {
    self.policy == claim.policy
      && self.fence == claim.fence
      && (claim.claimed_at..=admitted_at).contains(&self.observed_at)
  }

  /// Native identities to claim atomically with the admission.
  pub fn trigger_digests(&self) -> impl Iterator<Item = FactoryDigest> + '_ {
    self.triggers.iter().map(PrReworkTrigger::digest)
  }

  /// Stable ordinary Work admission identity for this exact intent.
  pub fn probe(
    &self,
    scope: &crate::ManagementSecurityScope,
  ) -> Result<crate::FactoryAdmissionProbe, crate::StoreError> {
    let bytes = serde_json::to_vec(self).map_err(|_| rework_conflict())?;
    let digest = FactoryDigest::sha256("octacity.delivery-pr-rework-intent.v1", &[&bytes]);
    let key = format!("pr-rework-{digest}");
    Ok(crate::FactoryAdmissionProbe {
      source_scope: crate::FactoryWorkSourceScope {
        source: PR_REWORK_SOURCE.parse().expect("static source identity"),
        security_scope: scope.clone(),
      },
      external_identity: key.parse().map_err(|_| rework_conflict())?,
      intent_digest: digest,
      idempotency_key: crate::IdempotencyKey::new(&key).map_err(|_| rework_conflict())?,
    })
  }

  /// Exact opt-in input contract required by the rework entry.
  pub fn schema() -> octacity_server_factory::FlowDataSchema {
    use octacity_server_factory::{FlowDataSchema, FlowFieldSchema, FlowValueSchema};
    let text = |maximum| FlowValueSchema::String {
      min_bytes: 1,
      max_bytes: maximum,
    };
    let fields = [
      ("head", text(octacity_server_domain::MAX_IMMUTABLE_REVISION_BYTES)),
      ("branch", text(octacity_server_domain::MAX_SOURCE_REFERENCE_BYTES)),
      ("origin_run", text(36)),
      ("publication", text(64)),
      (
        "triggers",
        FlowValueSchema::Array {
          item: Box::new(text(64)),
          min_items: 1,
          max_items: MAX_REWORK_TRIGGERS,
        },
      ),
    ];
    FlowDataSchema::new(
      PR_REWORK_SOURCE.parse().expect("static schema identity"),
      "v1".parse().expect("static schema version"),
      FlowValueSchema::Object {
        fields: fields
          .into_iter()
          .map(|(key, value)| {
            (
              key.parse().expect("static field identity"),
              FlowFieldSchema::required(value),
            )
          })
          .collect(),
      },
    )
    .expect("bounded static rework input schema")
  }

  /// Adds bounded remediation and retained verifier inputs to the original lineage contract.
  pub fn execution_schema(
    accepted: octacity_server_factory::FlowValueSchema,
    inventory: octacity_server_factory::FlowValueSchema,
    classes: octacity_server_factory::FlowValueSchema,
  ) -> Result<octacity_server_factory::FlowDataSchema, octacity_server_factory::FactoryError> {
    use octacity_server_factory::{FlowDataSchema, FlowFieldSchema, FlowValueSchema, MAX_FACTORY_SAFE_TEXT_BYTES};
    let FlowValueSchema::Object { mut fields } = Self::schema().shape().clone() else {
      unreachable!("rework lineage is an object")
    };
    let digest = || FlowValueSchema::String {
      min_bytes: 64,
      max_bytes: 64,
    };
    fields.insert(
      "remediation".parse()?,
      FlowFieldSchema::required(FlowValueSchema::Array {
        item: Box::new(FlowValueSchema::String {
          min_bytes: 1,
          max_bytes: MAX_FACTORY_SAFE_TEXT_BYTES,
        }),
        min_items: 0,
        max_items: MAX_REWORK_FINDINGS,
      }),
    );
    fields.insert(
      "material".parse()?,
      FlowFieldSchema::optional(FlowValueSchema::Object {
        fields: [
          ("accepted", FlowFieldSchema::required(accepted)),
          ("retained_manifest", FlowFieldSchema::optional(inventory.clone())),
          ("inventory", FlowFieldSchema::required(inventory)),
          ("classes", FlowFieldSchema::required(classes)),
          ("accepted_contract", FlowFieldSchema::required(digest())),
          ("verification", FlowFieldSchema::required(digest())),
        ]
        .into_iter()
        .map(|(key, value)| Ok((key.parse()?, value)))
        .collect::<Result<_, octacity_server_factory::FactoryError>>()?,
      }),
    );
    FlowDataSchema::new(
      PR_REWORK_SOURCE.parse()?,
      PR_REWORK_EXECUTION_VERSION.parse()?,
      FlowValueSchema::Object { fields },
    )
  }

  /// Finds the execution contract pinned by the destination graph.
  pub fn execution_input(
    flow: &octacity_server_factory::AdmittedFlow,
  ) -> Option<&octacity_server_factory::FlowDataSchema> {
    Self::input_contract(flow.closure(), flow.data_schemas())
      .filter(|schema| schema.reference().version().as_str() == PR_REWORK_EXECUTION_VERSION)
  }

  /// New execution schemas can freeze the native destination for branch publication.
  pub fn publishes_branch(schema: &octacity_server_factory::FlowDataSchema) -> bool {
    matches!(schema.shape(), octacity_server_factory::FlowValueSchema::Object { fields }
      if fields.keys().any(|key| key.as_str() == "native_repository"))
  }

  /// Resolves the preferred exact admitted contract, including the immutable legacy handoff.
  pub fn input_contract<'a>(
    closure: &octacity_server_factory::PinnedFlowDefinitionClosure,
    schemas: &'a [octacity_server_factory::FlowDataSchema],
  ) -> Option<&'a octacity_server_factory::FlowDataSchema> {
    let root = closure.definition(closure.root())?;
    if let Some(binding) = root.node(root.entry()).and_then(|entry| entry.input_binding()) {
      let references = binding
        .incoming_schemas()
        .chain(binding.optional_incoming_schemas())
        .filter(|reference| {
          reference.identity().as_str() == PR_REWORK_SOURCE
            && reference.version().as_str() == PR_REWORK_EXECUTION_VERSION
        })
        .collect::<std::collections::BTreeSet<_>>();
      match references.len() {
        0 => (),
        1 => return schemas.iter().find(|schema| references.contains(schema.reference())),
        _ => return None,
      }
    }
    let legacy = Self::schema();
    closure
      .accepts_incoming_schema(legacy.reference())
      .then(|| schemas.iter().find(|schema| schema.reference() == legacy.reference()))
      .flatten()
  }

  /// Binds the safe rework data to one exact ordinary Work and admitted Flow.
  pub fn incoming(
    &self,
    admission: &crate::AdmitFactoryWork,
  ) -> Result<octacity_server_factory::FlowIncomingData, crate::StoreError> {
    self.incoming_with_material(admission, None)
  }

  /// Binds the retained private inventory reference separately from the model's notes.
  pub fn incoming_with_material(
    &self,
    admission: &crate::AdmitFactoryWork,
    material: Option<&crate::PrReworkMaterial>,
  ) -> Result<octacity_server_factory::FlowIncomingData, crate::StoreError> {
    use octacity_server_factory::{FlowIncomingData, FlowPayload};
    let schema =
      Self::input_contract(admission.flow.closure(), admission.flow.data_schemas()).ok_or_else(rework_conflict)?;
    let mut value = serde_json::json!({
        "head": self.head,
        "branch": self.branch,
        "origin_run": self.origin.run_id,
        "publication": self.publication,
        "triggers": self.trigger_digests().collect::<Vec<_>>(),
    });
    if schema.reference().version().as_str() == PR_REWORK_EXECUTION_VERSION {
      value["remediation"] = serde_json::json!(self.remediation);
      if Self::publishes_branch(schema) {
        value["native_repository"] = serde_json::json!(self.native_repository);
      }
      if let Some(material) = material {
        value["material"] = serde_json::to_value(material.clone().for_schema(schema)).map_err(|_| rework_conflict())?;
      }
    }
    let payload = FlowPayload::new(schema, value).map_err(|_| rework_conflict())?;
    FlowIncomingData::new(&admission.work, &admission.flow, payload).map_err(|_| rework_conflict())
  }
}

pub(crate) fn rework_conflict() -> crate::StoreError {
  crate::StoreError::Conflict {
    entity: octacity_server_domain::EntityKind::FactoryRun,
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use octacity_server_factory::*;

  #[test]
  fn rework_material_respects_the_exact_historical_v2_schema() {
    let v2 = PrReworkIntent::execution_schema(
      FlowValueSchema::Boolean,
      FlowValueSchema::Boolean,
      FlowValueSchema::Boolean,
    )
    .unwrap();
    let mut legacy_shape = v2.shape().clone();
    let FlowValueSchema::Object { fields } = &mut legacy_shape else {
      panic!("expected rework object")
    };
    let material = fields.get_mut(&"material".parse::<FactoryKey>().unwrap()).unwrap();
    let FlowValueSchema::Object { mut fields } = material.value().clone() else {
      panic!("expected material object")
    };
    fields.remove(&"retained_manifest".parse::<FactoryKey>().unwrap());
    *material = FlowFieldSchema::optional(FlowValueSchema::Object { fields });
    let legacy = FlowDataSchema::new(
      v2.reference().identity().clone(),
      v2.reference().version().clone(),
      legacy_shape,
    )
    .unwrap();
    let artifact = |value| {
      FactoryArtifactReference::new(
        octacity_server_domain::ArtifactId::generate(),
        FactoryDigest::from_bytes([value; 32]),
        12,
      )
      .unwrap()
    };
    let original = crate::PrReworkMaterial {
      accepted: serde_json::json!({"summary":"accepted"}),
      inventory: artifact(1),
      classes: vec!["protected".parse().unwrap()],
      accepted_contract: FactoryDigest::from_bytes([2; 32]),
      retained_manifest: Some(artifact(3)),
      verification: FactoryDigest::from_bytes([4; 32]),
    };
    let mut frozen = original.clone();
    frozen.retained_manifest = None;
    assert_eq!(original.clone().for_schema(&legacy), frozen);
    assert_eq!(original.clone().for_schema(&v2), original);
    assert_ne!(
      original.clone().for_schema(&v2),
      frozen,
      "a v2 schema with the new field still requires exact proof"
    );
    frozen.inventory = artifact(5);
    assert_ne!(
      original.for_schema(&legacy),
      frozen,
      "legacy input still binds the original inventory"
    );
  }

  #[test]
  fn rework_contract_belongs_to_the_opted_in_entry() {
    let value = FlowValueSchema::Boolean;
    let mut schemas = [
      PrReworkIntent::execution_schema(value.clone(), value.clone(), value.clone()).unwrap(),
      PrReworkIntent::execution_schema(
        FlowValueSchema::Integer { minimum: 0, maximum: 2 },
        value.clone(),
        value,
      )
      .unwrap(),
    ];
    schemas.sort_by_key(|schema| schema.reference().clone());
    let budget = BudgetLimit::new(1, 1000, 0, 0, 4096).unwrap();
    let grant = FactoryPermissionSet::deny_all();
    let first: FactoryKey = "entry".parse().unwrap();
    let later: FactoryKey = "later".parse().unwrap();
    let done: FactoryKey = "done".parse().unwrap();
    let audit = |key: FactoryKey, input: &FlowDataSchema| {
      FlowNodeDefinition::new(FlowNodeDefinitionInput {
        key,
        kind: FlowNodeKind::DeterministicGate,
        input_schema: Some(input.reference().clone()),
        outcomes: vec![FlowOutcomeDefinition::new(
          done.clone(),
          FlowOutcomeKind::Success,
          input.reference().clone(),
        )],
        budget,
        permissions: grant.clone(),
        required: true,
        subflow: None,
      })
      .unwrap()
      .with_input_binding(
        FlowInputBinding::new(
          [(
            "event".parse().unwrap(),
            FlowInputSource::OptionalIncoming {
              schema: input.reference().clone(),
              path: "".into(),
            },
          )]
          .into(),
          FlowDataMapping::new(FlowValueMapping::Pointer { path: "/event".into() }).unwrap(),
        )
        .unwrap(),
      )
      .unwrap()
    };
    let definition = FlowDefinition::new(FlowDefinitionInput {
      id: FlowDefinitionId::generate(),
      version: FlowDefinitionVersion::INITIAL,
      input_schema: Some(schemas[1].reference().clone()),
      entry: first.clone(),
      nodes: vec![audit(first.clone(), &schemas[1]), audit(later.clone(), &schemas[0])],
      transitions: vec![
        FlowTransition::new(first, done.clone(), FlowTransitionTarget::Node(later.clone())),
        FlowTransition::new(later, done.clone(), FlowTransitionTarget::Terminal(done.clone())),
      ],
      terminals: vec![FlowTerminalDefinition::new(done, schemas[0].reference().clone())],
      context_projections: vec![],
      data_projections: vec![],
      execution: FlowExecutionPolicy::new(BudgetLimit::new(2, 2000, 0, 0, 8192).unwrap(), grant, 1).unwrap(),
    })
    .unwrap();
    let closure = PinnedFlowDefinitionClosure::new(definition.reference(), vec![definition]).unwrap();
    assert_eq!(PrReworkIntent::input_contract(&closure, &schemas), Some(&schemas[1]));
  }
}
