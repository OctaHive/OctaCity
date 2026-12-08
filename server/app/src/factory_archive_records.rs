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
