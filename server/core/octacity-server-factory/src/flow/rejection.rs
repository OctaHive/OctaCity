use crate::{FactoryKey, FactorySafeText, FlowDataSchema, FlowValueSchema, MAX_FLOW_DATA_BYTES, MAX_TASK_ARTIFACTS};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Safe explanation of rejected data. Contains schema locations and counts,
/// never model text, input documents, credentials or execution authority.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FlowResultRejection {
  /// The decoded result does not match its admitted shape.
  Schema,
  /// A decoded string violates the admitted UTF-8 byte interval.
  StringBytes {
    /// Diagnostic location; `/` denotes the root result.
    path: FactorySafeText,
    /// Inclusive minimum from the admitted schema.
    minimum: usize,
    /// Inclusive maximum from the admitted schema.
    maximum: usize,
    /// Observed UTF-8 bytes, without their contents.
    actual: usize,
  },
  /// The verifier did not report exactly one result per planned repository check.
  RepositoryChecks {
    /// Missing identifiers from the frozen Flow.
    missing: Vec<FactoryKey>,
    /// Repeated identifiers from the frozen Flow.
    duplicated: Vec<FactoryKey>,
    /// Number of unplanned rows, excluding their untrusted names.
    unexpected: usize,
  },
  /// The verifier did not report the ordered targets required by the frozen plan.
  RepositoryCheckTargets,
  /// The original protected PR verification material disappeared or expired.
  PrReworkVerificationUnavailable,
  /// The pinned PR verification inputs or verifier differ from their proof.
  PrReworkVerificationMismatch,
  /// The accepted verifier's immutable input proof could not be restored.
  ValidationInputsUnavailable,
  /// The verified report could no longer qualify a result at observation time.
  ValidationEvidenceExpired,
}

impl FlowResultRejection {
  pub(super) const fn requires_started_execution(&self) -> bool {
    !matches!(
      self,
      Self::PrReworkVerificationUnavailable | Self::PrReworkVerificationMismatch | Self::ValidationInputsUnavailable
    )
  }

  pub(super) fn is_valid(&self) -> bool {
    match self {
      Self::Schema
      | Self::RepositoryCheckTargets
      | Self::PrReworkVerificationUnavailable
      | Self::PrReworkVerificationMismatch
      | Self::ValidationInputsUnavailable
      | Self::ValidationEvidenceExpired => true,
      Self::StringBytes {
        minimum,
        maximum,
        actual,
        ..
      } => minimum <= maximum && *maximum <= MAX_FLOW_DATA_BYTES && (actual < minimum || actual > maximum),
      Self::RepositoryChecks {
        missing,
        duplicated,
        unexpected,
      } => {
        let expected = missing.len() + duplicated.len();
        expected <= MAX_TASK_ARTIFACTS && *unexpected <= MAX_TASK_ARTIFACTS && (expected != 0 || *unexpected != 0)
      }
    }
  }
}

impl FlowDataSchema {
  /// Explains a rejection using metadata only. The unchanged payload validator
  /// remains the acceptance boundary; valid values have no rejection.
  pub fn rejection(&self, value: &Value) -> Option<FlowResultRejection> {
    if self.shape().accepts(value) {
      return None;
    }
    Some(string_rejection(self.shape(), value, "").unwrap_or(FlowResultRejection::Schema))
  }
}

// Run only on rejected data, leaving successful validation allocation-free.
fn string_rejection(shape: &FlowValueSchema, value: &Value, path: &str) -> Option<FlowResultRejection> {
  match (shape, value) {
    (FlowValueSchema::String { min_bytes, max_bytes }, Value::String(text))
      if text.len() < *min_bytes || text.len() > *max_bytes =>
    {
      Some(FlowResultRejection::StringBytes {
        path: FactorySafeText::new(if path.is_empty() { "/" } else { path }).ok()?,
        minimum: *min_bytes,
        maximum: *max_bytes,
        actual: text.len(),
      })
    }
    (FlowValueSchema::Object { fields }, Value::Object(object)) => fields.iter().find_map(|(key, field)| {
      string_rejection(
        field.value(),
        object.get(key.as_str())?,
        &format!("{path}/{}", key.as_str()),
      )
    }),
    (FlowValueSchema::Array { item, .. }, Value::Array(items)) => items
      .iter()
      .enumerate()
      .find_map(|(index, value)| string_rejection(item, value, &format!("{path}/{index}"))),
    (FlowValueSchema::ExternallyTagged { variants }, Value::Object(object)) => {
      object.iter().find_map(|(key, value)| {
        string_rejection(
          variants.get(key)?.as_ref()?,
          value,
          &format!("{path}/{}", key.replace('~', "~0").replace('/', "~1")),
        )
      })
    }
    _ => None,
  }
}
