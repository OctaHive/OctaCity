//! Recovery must validate archived records before resolving an exact candidate.
use octacity_server_factory::{FactoryKey, FlowDataSchema, FlowValueSchema};
use serde_json::json;
use std::{
  io::Write,
  process::{Command, Stdio},
};

#[test]
fn offline_archive_validation_distinguishes_invalid_records_from_valid_history() {
  let project = "11111111-1111-4111-8111-111111111111";
  let schema = FlowDataSchema::new(
    FactoryKey::new("factory.command.parameters").unwrap(),
    FactoryKey::new("v1").unwrap(),
    FlowValueSchema::Object {
      fields: Default::default(),
    },
  )
  .unwrap();
  let reference = json!({"identity":"shell","version":"v1","digest":"a".repeat(64)});
  let build = json!({
    "project_id":project,"id":"22222222-2222-4222-8222-222222222222",
    "version":1,"definition_digest":"b".repeat(64)
  });
  let command = json!({
    "identity":"delivery-check","major":1,"input":schema,
    "build_configuration":build,"tool":reference,"plugin":reference,"model_or_tool":reference
  });
  let compiler = json!({
    "toolchain":{"plugin":reference,"executable":reference,"model":reference},
    "build_configuration":build,"instructions":"private fixture instruction",
    "credentials":{"model":"model","evaluator":"eval","source":"source","delivery":"delivery"},
    "credential_purpose":"evaluator","usage_policy":{"kind":"subscription"},"pipeline_node":"worker",
    "parameters":{},"project_permissions":octacity_server_factory::FactoryPermissionSet::default(),
    "local_permissions":{"grants":octacity_server_factory::FactoryPermissionSet::default(),"enforceable":[]}
  });
  let mut bad_command = command.clone();
  bad_command["input"]["reference"]["digest"] = json!("c".repeat(64));
  let mut bad_compiler = compiler.clone();
  bad_compiler["credentials"]["evaluator"] = json!("source");
  let payload = [
    json!({"execution_contracts":[bad_command.clone()]}),
    json!({"codex":[bad_compiler]}),
    json!({"retained_execution_contracts":[bad_command],"codex":[compiler.clone()]}),
    json!({"execution_contracts":[command],"codex":[compiler],"protected_validation":["ignored historical metadata"]}),
  ];
  let mut child = Command::new(env!("CARGO_BIN_EXE_octacity-server"))
    .arg("factory-archive-records")
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  let mut input = child.stdin.take().unwrap();
  for snapshot in payload {
    writeln!(input, "{snapshot}").unwrap();
  }
  drop(input);
  let result = child.wait_with_output().unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(result.stderr.is_empty());
  let verdicts: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
  let verdicts = verdicts.as_array().unwrap();
  assert_eq!(verdicts.len(), 4);
  assert_eq!(
    verdicts[..3],
    [
      json!("execution_contracts"),
      json!("codex"),
      json!("retained_execution_contracts")
    ]
  );
  let digests: std::collections::BTreeMap<String, Vec<octacity_server_factory::FactoryDigest>> =
    serde_json::from_value(verdicts[3].clone()).unwrap();
  assert_eq!(digests.len(), 3);
  assert_eq!(digests["execution_contracts"].len(), 1);
  assert_eq!(digests["codex"].len(), 1);
  assert!(digests["retained_execution_contracts"].is_empty());
}
