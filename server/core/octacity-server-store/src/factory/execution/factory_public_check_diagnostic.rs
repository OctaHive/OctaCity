//! Public, producer-redacted check observations shared by Run and human-action views.
use crate::FactoryRunCommandStatus;
use octacity_server_factory::{
  AdmittedFlow, CommandClassResult, CommandPreparationFailure, DeterministicGateOutcome, FactoryDigest, FactoryKey,
  FlowFieldSchema, FlowNodeRecord, FlowValueSchema, ImmutableReference,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{collections::BTreeMap, sync::LazyLock};

// v1 diagnostic wire limits apply to retained data across releases.
const PUBLIC_CHECK_MAX_ITEMS: u16 = 32;
const PUBLIC_CHECK_MAX_TEXT_BYTES: usize = 2048;
const PUBLIC_CHECK_EXIT_CODES: (i64, i64) = (-1, 255);

// Schema identity alone does not authorize report text. Retained pins are
// checked alongside the report's provenance or the outcome's disclosure flag.
const BASE_REVIEW_REPORT_V1: &[&str] = &[
  "9e005c086ea80fc6b7a97fa197bf1a1ef179656fb5e589b0e7414de1dce905d6", // Delivery v1/v2
  "4d50a320bf15a3145ee8c20f997a10fe064fa4f945724394cf40f9230126327c", // Delivery v3/v4
];
const BASE_CODER_REPORT_V1: &[&str] = &[
  "253584604a60be0956801244ac9c1d89f10c6efadf0d4137cbe246b19b5d5160", // Delivery v1
  "0966e2e38cfc5c8485323eb3d27eab20a9bd008665003a6c3fd61e11fabd0760", // Delivery v3
];
const ISSUE_CODER_REPORT_V2: &[&str] = &[
  "7e7b9d1d84ed9267d95c3b4823e4e8bec6324e5b40f0595b76a223201fd689a6", // Delivery v2
  "61cd03d3d3110ba44478daee880fb9d54266d04204ff2f8c91de710a1b968e31", // Delivery v4
];
const REVIEW_ENVIRONMENT_REPORT_V1: &[&str] = &[
  "ea757bbe3459e64f29dad3a0228a9577a894578f674ca301796ca7f5f9686d34", // Delivery v3/v4
];
const REVIEW_ENVIRONMENT_REPORT_V2: &[&str] = &[
  "3f8893e877b07562431f274fc015e72f98b7af9a8e16ecceca5b61f2ca76a9c8", // Delivery v6
];

fn pinned(schema: &ImmutableReference, digests: &[&str]) -> bool {
  digests
    .iter()
    .any(|digest| FactoryDigest::from_lower_hex(digest) == Ok(schema.digest()))
}

pub(crate) fn terminal_check_report(schema: &ImmutableReference) -> bool {
  schema.identity().as_str() == "factory.review-environment"
    && match schema.version().as_str() {
      "v1" => pinned(schema, REVIEW_ENVIRONMENT_REPORT_V1),
      "v2" => pinned(schema, REVIEW_ENVIRONMENT_REPORT_V2),
      _ => false,
    }
}

fn pinned_report_field(schema: &ImmutableReference) -> Option<&'static str> {
  match (schema.identity().as_str(), schema.version().as_str()) {
    ("factory.base.code_review", "v1") if pinned(schema, BASE_REVIEW_REPORT_V1) => Some("public_check_failures"),
    ("factory.base.summary", "v1") if pinned(schema, BASE_CODER_REPORT_V1) => Some("public_checks"),
    ("factory.ticket-delivery.issue-summary", "v2") if pinned(schema, ISSUE_CODER_REPORT_V2) => Some("public_checks"),
    _ => None,
  }
}

pub(crate) fn report_field(record: &FlowNodeRecord, admitted: &AdmittedFlow) -> Option<&'static str> {
  let schema = record.payload().schema();
  if let Some(field) = pinned_report_field(schema) {
    return Some(field);
  }
  if schema.identity().as_str() != "factory.ticket-delivery.issue-summary"
    || !matches!(schema.version().as_str(), "v2" | "v3")
  {
    return None;
  }
  // The capture executor publishes this fact after verifying the output.
  // A configured capture policy alone does not identify the producer.
  record.discovery()?.published_candidate()?;
  record.build_provenance()?.profile().capture_deliverables.as_ref()?;
  let FlowValueSchema::Object { fields } = admitted.data_schema(schema)?.shape() else {
    return None;
  };
  let (key, shapes) = &*ISSUE_CODER_PUBLIC_CHECKS;
  shapes.contains(fields.get(key)?.value()).then_some("public_checks")
}

/// Projects only a closed cause from the retained command-class contract.
pub(crate) fn class_preparation_failure(classes: Option<&serde_json::Value>) -> Option<CommandPreparationFailure> {
  let classes: Vec<CommandClassResult> = serde_json::from_value(classes?.clone()).ok()?;
  classes
    .into_iter()
    .filter(|item| item.outcome == DeterministicGateOutcome::Indeterminate)
    .find_map(|item| item.preparation_failure)
}

static ISSUE_CODER_PUBLIC_CHECKS: LazyLock<(FactoryKey, [FlowValueSchema; 3])> = LazyLock::new(|| {
  let key = |value| FactoryKey::new(value).expect("fixed public check field");
  let text = FlowValueSchema::String {
    min_bytes: 1,
    max_bytes: PUBLIC_CHECK_MAX_TEXT_BYTES,
  };
  let (minimum, maximum) = PUBLIC_CHECK_EXIT_CODES;
  let list = |fields| FlowValueSchema::Array {
    min_items: 0,
    max_items: PUBLIC_CHECK_MAX_ITEMS,
    item: Box::new(FlowValueSchema::Object { fields }),
  };
  let mut fields = BTreeMap::from([
    (key("command"), FlowFieldSchema::required(text.clone())),
    (
      key("exit_code"),
      FlowFieldSchema::required(FlowValueSchema::Integer { minimum, maximum }),
    ),
  ]);
  let legacy = list(fields.clone());
  fields.insert(key("diagnostic"), FlowFieldSchema::optional(text));
  let diagnostics = list(fields.clone());
  fields.insert(
    key("blocker_reason"),
    FlowFieldSchema::optional(FlowValueSchema::Enum {
      values: FactoryPublicCheckDiagnostic::blocker_reasons()
        .iter()
        .map(|reason| serde_json::to_value(reason).expect("fixed public check reason"))
        .collect(),
    }),
  );
  (key("public_checks"), [legacy, diagnostics, list(fields)])
});

/// Closed cause attached to the unsuccessful check that stopped Coder.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PublicCheckBlockerReason {
  /// The same check failed for the same reason on the original revision.
  BaselineFailure,
  /// A confirmed environment problem prevented a reliable check result.
  EnvironmentFailure,
}

/// A public check's retained failure, never a raw log or protected assertion body.
/// Producers redact secrets before publishing the report; only public report schemas may project it.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryPublicCheckDiagnostic {
  /// Public command selected by the project, or an em dash if only the closed cause is available.
  pub command: String,
  /// Actual exit status; -1 means the check could not run.
  pub exit_code: i16,
  /// Short public explanation. Coder reports and historical observations may omit it.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub diagnostic: Option<String>,
  /// Closed blocker independent of the optional explanatory text.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub blocker_reason: Option<PublicCheckBlockerReason>,
}

impl FactoryPublicCheckDiagnostic {
  /// Closed wire vocabulary shared with the public schema.
  pub fn blocker_reasons() -> &'static [PublicCheckBlockerReason] {
    &[
      PublicCheckBlockerReason::BaselineFailure,
      PublicCheckBlockerReason::EnvironmentFailure,
    ]
  }
  /// Bounds are the existing public-check report contract, independent of error vocabulary.
  pub fn max_items() -> u16 {
    PUBLIC_CHECK_MAX_ITEMS
  }
  /// Maximum UTF-8 bytes in each public command or explanation.
  pub fn max_text_bytes() -> usize {
    PUBLIC_CHECK_MAX_TEXT_BYTES
  }
  /// Inclusive bounds on public check exit codes.
  pub fn exit_code_bounds() -> (i64, i64) {
    PUBLIC_CHECK_EXIT_CODES
  }

  pub(crate) fn from_report(value: Option<&Value>) -> Vec<Self> {
    Self::reported_failures(value)
      .filter_map(Self::with_display_text)
      .collect()
  }

  fn reported_failures(value: Option<&Value>) -> impl Iterator<Item = Self> + '_ {
    let (minimum, maximum) = Self::exit_code_bounds();
    value
      .and_then(Value::as_array)
      .filter(|rows| rows.len() <= usize::from(Self::max_items()))
      .into_iter()
      .flatten()
      .filter_map(|row| Self::deserialize(row).ok())
      .filter(move |row| (minimum..=maximum).contains(&i64::from(row.exit_code)) && row.exit_code != 0)
  }

  fn observed_blocker(&self) -> Option<PublicCheckBlockerReason> {
    if self.exit_code == -1 {
      Some(PublicCheckBlockerReason::EnvironmentFailure)
    } else {
      self.blocker_reason
    }
  }

  fn with_display_text(mut self) -> Option<Self> {
    self.blocker_reason = self.blocker_reason.and(self.observed_blocker());
    self.diagnostic = self.diagnostic.filter(|text| valid_text(text));
    if !valid_text(&self.command) {
      self.blocker_reason?;
      self.command = "—".to_owned();
    }
    Some(self)
  }
}

/// Safe explanation derived from a retained public terminal check result.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryTerminalCheckDiagnostics {
  /// Command status after distinguishing baseline failures from execution blockers.
  pub command_status: Option<FactoryRunCommandStatus>,
  /// Specific preparation failure when the execution environment was unavailable.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub preparation_failure: Option<CommandPreparationFailure>,
  /// Bounded public check observations supporting the diagnosis.
  pub public_check_failures: Vec<FactoryPublicCheckDiagnostic>,
}

impl FactoryTerminalCheckDiagnostics {
  /// Reads the classified check contract after the caller verifies public result visibility.
  pub fn from_observation(schema: &ImmutableReference, payload: &Value) -> Option<Self> {
    if schema.version().as_str() != "v2" || !terminal_check_report(schema) {
      return None;
    }
    let rows = payload.get("public_check_failures")?;
    let mut public_check_failures = Vec::new();
    let mut baseline = false;
    let mut environment = false;
    for mut row in FactoryPublicCheckDiagnostic::reported_failures(Some(rows)) {
      row.blocker_reason = row.observed_blocker();
      match row.blocker_reason {
        Some(PublicCheckBlockerReason::BaselineFailure) => baseline = true,
        Some(PublicCheckBlockerReason::EnvironmentFailure) => environment = true,
        None => {}
      }
      public_check_failures.extend(row.with_display_text());
    }
    let command_status = payload
      .get("status")
      .and_then(|value| FactoryRunCommandStatus::deserialize(value).ok());
    // The pinned gate writes a generic preparation failure for classified blockers.
    let preparation_failure = payload
      .get("preparation_failure")
      .and_then(|value| CommandPreparationFailure::deserialize(value).ok());
    let (command_status, preparation_failure) =
      if baseline && !environment && preparation_failure == Some(CommandPreparationFailure::CheckExecutionFailed) {
        (None, None)
      } else {
        (command_status, preparation_failure)
      };
    Some(Self {
      command_status,
      preparation_failure,
      public_check_failures,
    })
  }
}

fn valid_text(value: &str) -> bool {
  !value.trim().is_empty() && value.len() <= FactoryPublicCheckDiagnostic::max_text_bytes() && !value.contains('\0')
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn released_delivery_reports_match_the_reviewed_disclosure_shapes() {
    use octacity_server_factory::FlowDefinitionTemplate;
    let config = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config/factory");
    for version in 1..=6 {
      let manifest = config.join(format!("presets/ticket-delivery/v{version}.json"));
      let template = FlowDefinitionTemplate::from_manifest(&std::fs::read(manifest).unwrap(), |part| {
        Ok(std::fs::read(config.join(part.as_str())).unwrap())
      })
      .unwrap();
      let schemas = template.data_schemas().unwrap();
      let schema = |alias: &str| schemas[&FactoryKey::new(alias).unwrap()].reference();
      assert_eq!(
        pinned_report_field(schema("code_review")),
        Some("public_check_failures"),
        "v{version}"
      );
      if version <= 4 {
        assert_eq!(
          pinned_report_field(schema("summary")),
          Some("public_checks"),
          "v{version}"
        );
      }
      assert_eq!(
        terminal_check_report(schema("review_environment_diagnostic")),
        version >= 3,
        "v{version}"
      );
    }
  }

  #[test]
  fn archived_public_checks_keep_v1_transport_bounds() {
    let rows = json!(vec![
      json!({"command": "c".repeat(2048), "exit_code": 255,
      "diagnostic": "d".repeat(2048)});
      32
    ]);
    let retained = FactoryPublicCheckDiagnostic::from_report(Some(&rows));
    assert_eq!(retained.len(), 32);
    assert_eq!(retained[0].diagnostic.as_ref().map(String::len), Some(2048));
  }
}
