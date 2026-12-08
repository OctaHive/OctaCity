//! Offline schema resolution must agree with native installation across JSON runtimes.
use octacity_server_application::FactoryCommandObservationContract;
use octacity_server_factory::{FactoryDigest, FactoryKey, FlowDataSchema, FlowValueSchema, ImmutableReference};
use serde_json::json;
use std::{
  collections::BTreeMap,
  io::Write,
  process::{Command, Stdio},
};

#[test]
fn packaged_delivery_schemas_preserve_each_installed_contract() {
  let result = Command::new(env!("CARGO_BIN_EXE_octacity-server"))
    .arg("factory-delivery-schemas")
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  let schemas: BTreeMap<String, FlowDataSchema> = serde_json::from_slice(&result.stdout).unwrap();
  for (name, digest) in [
    (
      "candidate_capture_facts",
      "6195ec1ac14725e493ba936e79de04d476ecb0713b009116e936b220b40ab552",
    ),
    (
      "protected_test_handoff",
      "9bfbf661ab315809ad236beffbb82961e70bc4868ce2046b52cbf585c5cded52",
    ),
    (
      "protected_validation_facts",
      "674afd0cd1bbefb7d6cb628b62aa61b4358096164b735b7678c9a49e5043a684",
    ),
    (
      "protected_validation_report",
      "b0d3472fa27abac58913091b854bc6fa7723b09f27b51a338980267996fa013a",
    ),
    (
      "protected_validation_diagnostics",
      "5020c3222d16244e37a239a804faaa3fea4a7ad5d9e07cdd2ae792cb43fe972e",
    ),
    (
      "repository_check_report",
      "3ccc4595c80796accaf490a8439b08141be86ea4c20b1956f0a2b8eb76a38629",
    ),
    (
      "pull_request_receipt",
      "a885b63cd4cd64186c464073e95ced23477cfa15d2e614edccdc7cafa8d11976",
    ),
    (
      "test_observation",
      "e23bd61261c59632158cc6f6f7feb1da56a21b7d4e9ed5ae6b5be0e0fa232e05",
    ),
    (
      "command_parameters",
      "f71783404ff637ef791647e030a85298e1173ab85109ffb33a9f7d65fb52b8ab",
    ),
  ] {
    assert_eq!(schemas[name].reference().digest().to_string(), digest, "{name}");
  }
  let schema = &schemas["repository_check_report"];
  assert_eq!(
    schema.reference().identity().as_str(),
    "factory.base.protected_validation_report"
  );
  assert_eq!(schema.reference().version().as_str(), "v3");
  let shape = serde_json::to_value(schema.shape()).unwrap();
  let targets = &shape["fields"]["classes"]["value"]["item"]["fields"]["repository_targets"];
  assert_eq!(targets["value"]["item"]["fields"]["target"]["value"]["type"], "string");
}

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
