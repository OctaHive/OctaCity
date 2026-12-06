//! Offline schema resolution must agree with native installation across JSON runtimes.
use octacity_server_application::FactoryCommandObservationContract;
use octacity_server_factory::{FactoryDigest, FactoryKey, FlowDataSchema, FlowValueSchema, ImmutableReference};
use serde_json::json;
use std::{
  io::Write,
  process::{Command, Stdio},
};

#[test]
fn invalid_offline_request_returns_no_schema_or_input_content() {
  let mut child = Command::new(env!("CARGO_BIN_EXE_octacity-server"))
    .arg("factory-observation-schemas")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(b"[{\"private-contract-field\":true}]")
    .unwrap();
  let result = child.wait_with_output().unwrap();
  assert!(!result.status.success());
  assert!(
    result.stdout.is_empty(),
    "stdout is reserved for a complete schema response"
  );
  let error = String::from_utf8(result.stderr).unwrap();
  assert!(error.contains("invalid observation schema request"));
  assert!(!error.contains("private-contract-field"));
}

#[test]
fn catalog_upgrade_preserves_fractional_enum_schema_and_retires_only_stale_reports() {
  let pin = ImmutableReference::new(
    FactoryKey::new("fractional-observer").unwrap(),
    FactoryKey::new("v1").unwrap(),
    FactoryDigest::from_bytes([7; 32]),
  );
  let observations = FlowDataSchema::new(
    FactoryKey::new("fractional-observations").unwrap(),
    FactoryKey::new("v1").unwrap(),
    FlowValueSchema::Enum {
      values: vec![json!(1e-7)],
    },
  )
  .unwrap();
  let contract: FactoryCommandObservationContract = serde_json::from_value(json!({
    "environment":pin,"criterion":pin,"observations":observations,
    "completion":{"operation":"exists","operand":{"source":"path","path":""}},
    "symptom":{"operation":"exists","operand":{"source":"path","path":""}}
  }))
  .unwrap();
  let schema = contract.report_schema().unwrap();
  let current = json!({"identity":pin,"observation_contract":contract,"project_permissions":{"plugins":[]},
    "outputs":[{"output_kind":"report","schema":schema.reference()}]});
  let mut stale = current.clone();
  stale["outputs"][0]["schema"]["digest"] = json!("a".repeat(64));
  let catalog = json!({"commands":[current.clone(),stale.clone()],
    "protected_validation":[{"profiles":[current.clone()]},{"profiles":[stale]}]});
  let mut child = Command::new(if cfg!(windows) { "python" } else { "python3" })
    .arg("-c")
    .arg(
      r#"
import json, sys
from unittest.mock import patch
sys.path.insert(0, sys.argv[1])
import factory_delivery_setup as delivery

resolve = delivery.resolve_observation_schemas
with patch.object(delivery, 'resolve_observation_schemas',
                  side_effect=lambda contracts: resolve(contracts, command=[sys.argv[2], 'factory-observation-schemas'])):
    json.dump(delivery.current_runtime_catalog(json.load(sys.stdin), []), sys.stdout)
"#,
    )
    .arg(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools"))
    .arg(env!("CARGO_BIN_EXE_octacity-server"))
    .stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap();
  child
    .stdin
    .take()
    .unwrap()
    .write_all(&serde_json::to_vec(&catalog).unwrap())
    .unwrap();
  let result = child.wait_with_output().unwrap();
  assert!(result.status.success());
  let active: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
  assert_eq!(active["commands"], json!([current.clone()]));
  assert_eq!(active["protected_validation"], json!([{"profiles":[current]}]));
}
