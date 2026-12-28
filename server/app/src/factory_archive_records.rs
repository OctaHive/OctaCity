//! Validate archived recovery records offline using the installed catalog types.
use octacity_server::FactoryRuntimeProfileCatalog;
use std::io::{self, Read, Write};

pub(super) fn validate(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
  let bytes = read_bounded(input)?;
  let results: Vec<_> = bytes
    .split(|byte| *byte == b'\n')
    .filter(|record| !record.is_empty())
    .map(
      |record| match FactoryRuntimeProfileCatalog::archive_record_digests(record) {
        Ok(digests) => serde_json::json!(digests),
        Err(collection) => serde_json::json!(collection),
      },
    )
    .collect();
  serde_json::to_writer(output, &results)?;
  Ok(())
}

pub(super) fn command_selections(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
  let bytes = read_bounded(input)?;
  let selections = FactoryRuntimeProfileCatalog::command_selections(&bytes)?;
  serde_json::to_writer(output, &selections)?;
  Ok(())
}

pub(super) fn repository_verifiers(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
  let bytes = read_bounded(input)?;
  let programs: Vec<octacity_server_application::FactoryCommandProgram> = serde_json::from_slice(&bytes)?;
  let verifiers: Vec<_> = programs.iter().map(|program| program.repository_verifier()).collect();
  serde_json::to_writer(output, &verifiers)?;
  Ok(())
}

pub(super) fn project_verifiers(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
  #[derive(serde::Deserialize)]
  struct Selection {
    build_configuration: octacity_server_factory::BuildConfigurationRef,
    pipeline_node: octacity_server_domain::PipelineNodeId,
    plugin: octacity_server_factory::ImmutableReference,
    author_profile: octacity_server_factory::ImmutableReference,
    program: octacity_server_application::FactoryCommandProgram,
    observation_contract: Option<octacity_server_application::FactoryCommandObservationContract>,
  }

  let bytes = read_bounded(input)?;
  let installed: Vec<Selection> = serde_json::from_slice(&bytes)?;
  let keys: Vec<_> = installed
    .iter()
    .map(|selection| {
      selection
        .program
        .project_verification(selection.observation_contract.as_ref())
        .filter(|plan| plan.supports_current_report)?
        .pair_key(
          &selection.build_configuration,
          &selection.pipeline_node,
          &selection.plugin,
          Some(&selection.author_profile),
        )
    })
    .collect();
  serde_json::to_writer(output, &keys)?;
  Ok(())
}

fn read_bounded(input: impl Read) -> io::Result<Vec<u8>> {
  let max = FactoryRuntimeProfileCatalog::MAX_ARCHIVE_BYTES;
  let mut bytes = Vec::new();
  input.take(max as u64 + 1).read_to_end(&mut bytes)?;
  if bytes.len() > max {
    return Err(io::Error::new(
      io::ErrorKind::InvalidData,
      "Factory catalog request exceeds the byte limit",
    ));
  }
  Ok(bytes)
}

#[cfg(test)]
mod tests {
  use super::project_verifiers;
  use serde_json::{Value, json};

  #[test]
  fn project_verifier_keys_match_the_pair_and_reject_different_execution() {
    let profile = |mode: &str, build_version: u32, exits: &[u8]| {
      let policy = json!({
        "isolate_checks": true, "environment": mode,
        "project_checks": [{ "class": "repository.make", "argv": ["make", "check"] }],
        "check_failure_exit_codes": { "repository.make": exits },
      });
      let shell = format!(
        "/usr/local/bin/node --input-type=module - {mode} '{policy}' {} {} {} <<'DELIVERY_COMMAND'\nreviewed runner\nDELIVERY_COMMAND",
        octacity_protocol::PROTECTED_INPUT_ROOT,
        octacity_protocol::FACTORY_SOURCE_ROOT,
        octacity_protocol::FACTORY_OUTPUT_ROOT,
      );
      json!({
        "build_configuration": {
          "id": "00000000-0000-4000-8000-000000000001", "project_id": "00000000-0000-4000-8000-000000000002",
          "version": build_version, "definition_digest": "a".repeat(64),
        },
        "pipeline_node": "test", "plugin": {"identity":"shell", "version":"v1", "digest":"b".repeat(64)},
        "author_profile": {"identity":"test-author", "version":"v1", "digest":"c".repeat(64)},
        "program": {"octafile": json!({"tasks":{"test":{"shell":shell}}}).to_string(), "tasks":["test"]},
      })
    };
    let input = serde_json::to_vec(&[
      profile("baseline", 1, &[1, 2]),
      profile("candidate", 1, &[2, 1]),
      profile("candidate", 2, &[1, 2]),
      profile("candidate", 1, &[2]),
      profile("candidate", 1, &[127]),
    ])
    .unwrap();
    let mut output = Vec::new();
    project_verifiers(input.as_slice(), &mut output).unwrap();
    let keys: Vec<Value> = serde_json::from_slice(&output).unwrap();
    assert!(keys[0].is_string());
    assert_eq!(keys[0], keys[1]);
    assert_ne!(keys[0], keys[2]);
    assert_ne!(keys[0], keys[3]);
    assert!(keys[4].is_null());
  }
}
