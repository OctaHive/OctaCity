//! Normalized terminal result emitted by the pinned Octa Codex plugin.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Logical name of the normalized result report.
pub const CODEX_RUN_RESULT: &str = "codex-run-result";
/// Report format of the normalized result.
pub const CODEX_RESULT_FORMAT: &str = "octa.codex.result.v1";
/// Numeric wire version carried in the result body.
pub const CODEX_RESULT_FORMAT_VERSION: u16 = 1;

/// Outcome reported by the harness, before independent Flow verification.
#[derive(Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum CodexResultOutcomeV1 {
  /// The harness completed the invocation.
  Completed,
  /// Policy or environment prevented progress.
  Blocked,
  /// The harness requires more input.
  NeedsInput,
  /// The harness exhausted its execution budget.
  BudgetExhausted,
  /// The harness reported failure.
  Failed,
}

/// Strict record for a terminal invocation with structured output.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CodexResultRecordV1<T> {
  /// Actual wire version of this record.
  pub format_version: u16,
  /// Reported harness outcome.
  pub outcome: CodexResultOutcomeV1,
  /// Model output validated by the plugin's configured schema.
  pub structured_result: T,
  /// Private identifiers reported by the harness.
  pub harness_identifiers: BTreeMap<String, String>,
  /// Terminal usage as reported by the harness.
  pub usage: BTreeMap<String, u64>,
}
