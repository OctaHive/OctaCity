//! Integrity and schema checks over generic runner evidence.

use std::collections::BTreeMap;

use octacity_protocol::RunnerEventPayload;
use octacity_server_artifacts::{ArtifactIdentity, ArtifactType};
use octacity_server_factory::{FactoryArtifactReference, FactoryDigest, FactoryTaskEnvelope};
use octacity_server_store::FactoryExecutionTraceFailure;
use serde::Deserialize;

use super::{
  FactoryCodexOutputDocument,
  records::{CodexProvenanceRecord, CodexResultRecord, FactoryNativeCaptureStatus},
};
use crate::factory::codex::factory_codex_contract::{
  CODEX_EXECUTABLE_IDENTITY, CODEX_PLUGIN_PROVENANCE_IDENTITY, CODEX_RESULT_FORMAT, JSON_MEDIA_TYPE, TRACE_MEDIA_TYPE,
};

const MAX_TRACE_RECORDS: usize = 100_000;
const MAX_TRACE_DEPTH: usize = 16;
const MAX_TRACE_NODES: usize = 8_192;
const MAX_HARNESS_IDENTIFIERS: usize = 16;
const MAX_USAGE_FIELDS: usize = 16;

pub(super) fn output_map(outputs: &[ArtifactIdentity]) -> Option<BTreeMap<&str, &ArtifactIdentity>> {
  let mut mapped = BTreeMap::new();
  for output in outputs {
    if mapped.insert(output.logical_name.as_str(), output).is_some() {
      return None;
    }
  }
  Some(mapped)
}

pub(super) fn document_map<'a>(
  documents: &'a [FactoryCodexOutputDocument],
  outputs: &BTreeMap<&str, &ArtifactIdentity>,
) -> Option<BTreeMap<&'a str, &'a FactoryCodexOutputDocument>> {
  let mut mapped = BTreeMap::new();
  for document in documents {
    let expected = outputs.get(document.identity.logical_name.as_str())?;
    if *expected != &document.identity
      || document.identity.size_bytes != u64::try_from(document.bytes.len()).ok()?
      || FactoryDigest::content_sha256(&document.bytes).as_bytes() != document.identity.digest.as_bytes()
      || mapped
        .insert(document.identity.logical_name.as_str(), document)
        .is_some()
    {
      return None;
    }
  }
  Some(mapped)
}

pub(super) fn record_output_types(
  result: &FactoryCodexOutputDocument,
  trace: &FactoryCodexOutputDocument,
  provenance: &FactoryCodexOutputDocument,
) -> bool {
  result_output_type(&result.identity)
    && matches!(trace.identity.artifact_type, ArtifactType::Artifact)
    && trace.identity.media_type.as_str() == TRACE_MEDIA_TYPE
    && matches!(provenance.identity.artifact_type, ArtifactType::Artifact)
    && provenance.identity.media_type.as_str() == JSON_MEDIA_TYPE
}

pub(super) fn result_output_type(identity: &ArtifactIdentity) -> bool {
  // Released Octa reports keep their explicit format but regular-file media
  // defaults to binary. The caller still verifies exact bytes and JSON schema.
  matches!(
    &identity.artifact_type,
    ArtifactType::Report(format) if format.as_str() == CODEX_RESULT_FORMAT
  ) && matches!(
    identity.media_type.as_str(),
    JSON_MEDIA_TYPE | "application/octet-stream"
  )
}

pub(super) fn artifact_reference(identity: &ArtifactIdentity) -> Option<FactoryArtifactReference> {
  FactoryArtifactReference::new(
    identity.artifact_id,
    FactoryDigest::from_bytes(identity.digest.as_bytes()),
    identity.size_bytes,
  )
  .ok()
}

pub(super) fn valid_provenance<T>(
  envelope: &FactoryTaskEnvelope,
  result: &CodexResultRecord<T>,
  provenance: &CodexProvenanceRecord,
) -> bool {
  let Some(source_revision) = expected_revision(envelope) else {
    return false;
  };
  valid_provenance_for(
    CodexProvenanceExpectation {
      plugin: envelope.plugin(),
      executable: envelope.executable(),
      model: envelope.model(),
      model_identifier: None,
      prompt_digest: envelope.digests().prompt_provenance,
      source_revision: Some(source_revision),
    },
    result,
    provenance,
  )
}

/// Exact invocation identity established from frozen execution inputs.
/// Capturing evidence does not require a semantic result schema or cost policy.
pub struct FactoryCodexProvenanceContract<'a> {
  /// Executed immutable plugin.
  pub plugin: &'a octacity_server_factory::ImmutableReference,
  /// Executed immutable native client.
  pub executable: &'a octacity_server_factory::ImmutableReference,
  /// Installed immutable model/accounting identity.
  pub model: &'a octacity_server_factory::ImmutableReference,
  /// Exact optional model identifier selected by the retained Role Profile.
  pub model_identifier: Option<&'a str>,
  /// Digest of the actual protected prompt.
  pub prompt_digest: FactoryDigest,
  /// Materialized revision, or explicit absence established from source-free Job intent.
  pub source_revision: Option<&'a str>,
}
pub(super) type CodexProvenanceExpectation<'a> = FactoryCodexProvenanceContract<'a>;

pub(super) fn valid_provenance_for<T>(
  expected: CodexProvenanceExpectation<'_>,
  result: &CodexResultRecord<T>,
  provenance: &CodexProvenanceRecord,
) -> bool {
  let supported_format = match (
    provenance.format_version,
    provenance.trace_format_version,
    &provenance.capture,
  ) {
    (1, 1, None) => true,
    (2, 2, Some(capture)) => {
      capture.status == FactoryNativeCaptureStatus::Complete
        && capture.terminal_observed
        && capture.coverage == "emitted_native_events"
    }
    _ => false,
  };
  supported_format
    && result.format_version == octacity_protocol::CODEX_RESULT_FORMAT_VERSION
    && valid_identifiers(&result.harness_identifiers)
    && valid_usage(&result.usage)
    && valid_provenance_identity(expected, provenance)
    && provenance.outcome == result.outcome
    && provenance.usage == result.usage
}

pub(super) fn valid_provenance_identity(
  expected: CodexProvenanceExpectation<'_>,
  provenance: &CodexProvenanceRecord,
) -> bool {
  provenance.result_format_version == 1
    && provenance.plugin.name == CODEX_PLUGIN_PROVENANCE_IDENTITY
    && provenance.plugin.version == expected.plugin.version().as_str()
    && provenance.codex.name == CODEX_EXECUTABLE_IDENTITY
    && provenance.codex.version == expected.executable.version().as_str()
    && provenance.settings.model.as_deref()
      == Some(expected.model_identifier.unwrap_or(expected.model.identity().as_str()))
    && provenance
      .settings
      .reasoning_effort
      .as_deref()
      .is_none_or(|value| matches!(value, "low" | "medium" | "high" | "xhigh"))
    && provenance.prompt_digest.algorithm == "blake3"
    && provenance.prompt_digest.value == expected.prompt_digest.to_string()
    && provenance.source_revision.as_deref() == expected.source_revision
    && provenance.timing.finished_unix_millis >= provenance.timing.started_unix_millis
    && provenance.timing.finished_unix_millis - provenance.timing.started_unix_millis
      == provenance.timing.duration_millis
}

pub(super) fn valid_provenance_window(
  provenance: &CodexProvenanceRecord,
  window: &std::ops::RangeInclusive<octacity_server_domain::Timestamp>,
) -> bool {
  [
    provenance.timing.started_unix_millis,
    provenance.timing.finished_unix_millis,
  ]
  .into_iter()
  .all(|value| {
    i64::try_from(value)
      .ok()
      .and_then(|value| octacity_server_domain::Timestamp::from_unix_millis(value).ok())
      .is_some_and(|value| window.contains(&value))
  })
}

fn expected_revision(envelope: &FactoryTaskEnvelope) -> Option<&str> {
  envelope
    .subject()
    .candidate()
    .map(|candidate| candidate.candidate_revision())
    .or_else(|| envelope.subject().exact().ok().map(|subject| subject.base_revision()))
    .map(|revision| revision.as_str())
}

fn valid_identifiers(values: &BTreeMap<String, String>) -> bool {
  values.len() <= MAX_HARNESS_IDENTIFIERS
    && values
      .iter()
      .all(|(key, value)| valid_field_name(key) && !value.is_empty() && value.len() <= 256 && control_free(value))
}

fn valid_usage(values: &BTreeMap<String, u64>) -> bool {
  !values.is_empty()
    && values.len() <= MAX_USAGE_FIELDS
    && values.contains_key("input_tokens")
    && values.contains_key("output_tokens")
    && values.keys().all(|key| valid_field_name(key))
}

fn valid_field_name(value: &str) -> bool {
  !value.is_empty()
    && value.len() <= 64
    && value
      .bytes()
      .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_')
}

fn control_free(value: &str) -> bool {
  value.chars().all(|character| !character.is_control())
}

pub(super) fn validate_trace(
  bytes: &[u8],
  provenance: &CodexProvenanceRecord,
) -> Result<(), FactoryExecutionTraceFailure> {
  use FactoryExecutionTraceFailure::{IntegrityMismatch, InvalidFormat, InvalidSequence};
  if !bytes.is_empty() && !bytes.ends_with(b"\n") {
    return Err(InvalidFormat);
  }
  let mut expected_sequence = 0_u64;
  let mut last_observed = provenance.timing.started_unix_millis;
  let mut terminal_observed = false;
  for (index, line) in bytes
    .split(|byte| *byte == b'\n')
    .filter(|line| !line.is_empty())
    .enumerate()
  {
    if index >= MAX_TRACE_RECORDS {
      return Err(InvalidFormat);
    }
    let record: CodexTraceRecord = serde_json::from_slice(line).map_err(|_| InvalidFormat)?;
    if record.format_version != provenance.trace_format_version {
      return Err(InvalidFormat);
    }
    if (record.format_version == 2 && terminal_observed) || record.sequence != expected_sequence {
      return Err(InvalidSequence);
    }
    validate_trace_event(&record.event)?;
    match (record.format_version, record.observed_at_unix_millis) {
      (1, None) => {}
      (2, Some(observed)) if observed >= last_observed && observed <= provenance.timing.finished_unix_millis => {
        last_observed = observed
      }
      (1 | 2, _) => return Err(InvalidSequence),
      _ => return Err(InvalidFormat),
    }
    terminal_observed |= matches!(
      record.event.get("type").and_then(serde_json::Value::as_str),
      Some("turn.completed" | "turn.failed")
    );
    expected_sequence = expected_sequence.saturating_add(1);
  }
  match (
    provenance.format_version,
    provenance.trace_format_version,
    &provenance.capture,
  ) {
    (1, 1, None) if expected_sequence > 0 => Ok(()),
    (2, 2, Some(capture))
      if (capture.status != FactoryNativeCaptureStatus::Complete || terminal_observed)
        && capture.coverage == "emitted_native_events"
        && capture.record_count == expected_sequence
        && capture.terminal_observed == terminal_observed
        && capture.trace_digest.algorithm == "blake3"
        && capture.trace_digest.value == FactoryDigest::content_blake3(bytes).to_string() =>
    {
      Ok(())
    }
    (2, 2, _) => Err(IntegrityMismatch),
    _ => Err(InvalidFormat),
  }
}

fn validate_trace_event(event: &serde_json::Value) -> Result<(), FactoryExecutionTraceFailure> {
  if !event
    .get("type")
    .and_then(serde_json::Value::as_str)
    .is_some_and(valid_trace_discriminator)
  {
    return Err(FactoryExecutionTraceFailure::InvalidFormat);
  }
  let mut remaining = MAX_TRACE_NODES;
  validate_trace_value(event, 0, &mut remaining)
}

fn valid_trace_discriminator(value: &str) -> bool {
  !value.is_empty()
    && value.len() <= 64
    && value
      .bytes()
      .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'.' | b'-'))
}

fn validate_trace_value(
  value: &serde_json::Value,
  depth: usize,
  remaining: &mut usize,
) -> Result<(), FactoryExecutionTraceFailure> {
  use FactoryExecutionTraceFailure::{InvalidFormat, SensitiveMaterial};
  if depth > MAX_TRACE_DEPTH || *remaining == 0 {
    return Err(InvalidFormat);
  }
  *remaining -= 1;
  match value {
    // Tool output may contain JSON-escaped control bytes. The caller bounds
    // the complete Artifact instead of imposing the UI's per-string limit.
    serde_json::Value::String(value) if octacity_server_factory::contains_sensitive_material(value) => {
      Err(SensitiveMaterial)
    }
    serde_json::Value::Array(values) => values
      .iter()
      .try_for_each(|value| validate_trace_value(value, depth + 1, remaining)),
    serde_json::Value::Object(values) => values.iter().try_for_each(|(key, value)| {
      validate_trace_key(key)?;
      validate_trace_value(value, depth + 1, remaining)
    }),
    _ => Ok(()),
  }
}

fn validate_trace_key(value: &str) -> Result<(), FactoryExecutionTraceFailure> {
  if value.len() > 64 || !control_free(value) {
    return Err(FactoryExecutionTraceFailure::InvalidFormat);
  }
  if matches!(
    value.to_ascii_lowercase().as_str(),
    "authorization" | "credential" | "password" | "private_key" | "secret" | "signature" | "token"
  ) {
    return Err(FactoryExecutionTraceFailure::SensitiveMaterial);
  }
  Ok(())
}

pub(super) fn valid_runner_events(events: &[RunnerEventPayload]) -> bool {
  let mut expected_sequence = 0_u64;
  let mut started_run = None;
  let mut finished = false;
  for event in events {
    if event.schema_version != 4
      || event.sequence != expected_sequence
      || !matches!(event.category.as_str(), "execution" | "diagnostic" | "document")
    {
      return false;
    }
    expected_sequence = expected_sequence.saturating_add(1);
    if event.category != "execution" {
      if started_run.is_none() || finished {
        return false;
      }
      continue;
    }
    match event.data.get("type").and_then(serde_json::Value::as_str) {
      Some("run_started") if started_run.is_none() && !finished => {
        started_run = event.data.get("run_id").and_then(serde_json::Value::as_u64);
        if started_run.is_none() {
          return false;
        }
      }
      Some("run_finished") if started_run.is_some() && !finished => {
        if event.data.get("run_id").and_then(serde_json::Value::as_u64) != started_run
          || event.data.get("status").and_then(serde_json::Value::as_str) != Some("success")
        {
          return false;
        }
        finished = true;
      }
      Some(_) if started_run.is_some() && !finished => {}
      _ => return false,
    }
  }
  finished
}

pub(super) fn valid_provider_unavailable_events(events: &[RunnerEventPayload]) -> bool {
  let mut expected_sequence = 0_u64;
  let mut run_id = None;
  let mut unavailable = false;
  let mut failed = false;
  for event in events {
    if event.schema_version != 4
      || event.sequence != expected_sequence
      || !matches!(event.category.as_str(), "execution" | "diagnostic" | "document")
    {
      return false;
    }
    expected_sequence = expected_sequence.saturating_add(1);
    match (
      event.category.as_str(),
      event.data.get("type").and_then(serde_json::Value::as_str),
    ) {
      ("execution", Some("run_started")) if run_id.is_none() => {
        run_id = event.data.get("run_id").and_then(serde_json::Value::as_u64);
        if run_id.is_none() {
          return false;
        }
      }
      ("diagnostic", Some("provider_unavailable")) if run_id.is_some() && !failed => unavailable = true,
      ("execution", Some("run_finished")) if run_id.is_some() && !failed => {
        failed = event.data.get("run_id").and_then(serde_json::Value::as_u64) == run_id
          && event.data.get("status").and_then(serde_json::Value::as_str) == Some("failed");
        if !failed {
          return false;
        }
      }
      (_, Some(_)) if run_id.is_some() && !failed => {}
      _ => return false,
    }
  }
  unavailable && failed
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CodexTraceRecord {
  format_version: u16,
  sequence: u64,
  #[serde(default)]
  observed_at_unix_millis: Option<u64>,
  event: serde_json::Value,
}
