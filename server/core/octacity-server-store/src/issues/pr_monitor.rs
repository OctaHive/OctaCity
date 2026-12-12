//! Durable observation leases for published pull requests.
use crate::{IssueCodeReviewAssociation, IssueCodeReviewObservation};
use octacity_server_factory::{FactoryDigest, FactorySafeText};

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
  /// Observation was unavailable. Retain the last accepted observation.
  Unavailable,
  /// The pinned policy or read authority no longer permits observation.
  Blocked,
}

/// Namespace reserved for the fenced PR continuation admission operation.
pub const PR_REWORK_SOURCE: &str = "delivery-pr-rework";
/// Maximum distinct feedback identities in one rework observation.
pub const MAX_REWORK_TRIGGERS: u16 = 64;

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
  triggers: std::collections::BTreeSet<PrReworkTrigger>,
  #[serde(skip)]
  fence: uuid::Uuid,
  #[serde(skip)]
  observed_at: octacity_server_domain::Timestamp,
}

impl PrReworkIntent {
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
      triggers: triggers.into_iter().collect(),
      fence: claim.fence,
      observed_at: observation.observed_at,
    })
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

  /// Binds the safe rework data to one exact ordinary Work and admitted Flow.
  pub fn incoming(
    &self,
    admission: &crate::AdmitFactoryWork,
  ) -> Result<octacity_server_factory::FlowIncomingData, crate::StoreError> {
    use octacity_server_factory::{FlowIncomingData, FlowPayload};
    let schema = Self::schema();
    if admission.flow.data_schema(schema.reference()).is_none() {
      return Err(rework_conflict());
    }
    let payload = FlowPayload::new(
      &schema,
      serde_json::json!({
        "head": self.head,
        "branch": self.branch,
        "origin_run": self.origin.run_id,
        "publication": self.publication,
        "triggers": self.trigger_digests().collect::<Vec<_>>(),
      }),
    )
    .map_err(|_| rework_conflict())?;
    FlowIncomingData::new(&admission.work, &admission.flow, payload).map_err(|_| rework_conflict())
  }
}

pub(crate) fn rework_conflict() -> crate::StoreError {
  crate::StoreError::Conflict {
    entity: octacity_server_domain::EntityKind::FactoryRun,
  }
}
