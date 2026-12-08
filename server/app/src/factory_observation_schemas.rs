//! Offline installation uses the same typed schema owner as native execution.
use octacity_server_application::FactoryCommandObservationContract;
use std::io::{self, Read, Write};

pub(super) fn delivery(output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
  let schemas = octacity_server_application::delivery_installation_schemas()
    .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid bundled Delivery schemas"))?;
  serde_json::to_writer(output, &schemas)?;
  Ok(())
}

pub(super) fn resolve(input: impl Read, output: impl Write) -> Result<(), Box<dyn std::error::Error>> {
  // Match the installation catalog byte ceiling; never read unbounded stdin.
  const MAX_BYTES: u64 = 4 * 1024 * 1024;
  let invalid = || io::Error::new(io::ErrorKind::InvalidData, "invalid observation schema request");
  let mut bytes = Vec::new();
  input.take(MAX_BYTES + 1).read_to_end(&mut bytes)?;
  if bytes.len() as u64 > MAX_BYTES {
    return Err(invalid().into());
  }
  let contracts: Vec<FactoryCommandObservationContract> = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
  let references = contracts
    .iter()
    .map(|contract| {
      contract
        .report_schema()
        .map(|schema| schema.reference().clone())
        .map_err(|_| invalid())
    })
    .collect::<Result<Vec<_>, _>>()?;
  serde_json::to_writer(output, &references)?;
  Ok(())
}
