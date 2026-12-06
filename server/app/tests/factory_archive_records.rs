//! Recovery must validate archived records before resolving an exact candidate.
use octacity_server_factory::{FactoryKey, FlowDataSchema, FlowValueSchema};
use serde_json::json;
use std::{
  io::Write,
  process::{Command, Stdio},
};

#[cfg(unix)]
fn assert_archive_recovery(scenario: &str) {
  let tools = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools");
  let result = Command::new("python3")
    .arg("-c")
    .arg(
      r#"
import json, subprocess, sys
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

sys.path.insert(0, sys.argv[1])
import factory_delivery_setup as delivery
from factory_execution_contracts import packaged_server_json

binary, scenario, permissions = sys.argv[2:]
permissions = json.loads(permissions)
project = {'project_id': '11111111-1111-4111-8111-111111111111'}
build = dict(project, id='22222222-2222-4222-8222-222222222222', version=1, definition_digest='b' * 64)
ref = {'identity': 'shell', 'version': 'v1', 'digest': 'a' * 64}
shape = {'type': 'object', 'fields': {}}
input_schema = {'reference': delivery._schema_pin('factory.command.parameters', 'v1', shape), 'shape': shape}
marker = dict(build_configuration=build, tool=ref, plugin=ref, model_or_tool=ref)
row = dict(marker, identity='delivery-check', major=1, input=input_schema)
if scenario == 'too_many_capabilities':
    row = dict(row, capabilities=[ref] * 256)
    archives = [row, dict(row, capabilities=[ref] * 257)]
elif scenario == 'null_selector':
    marker = dict(marker, task_digest=None)
    archives = [dict(row, task_digest=None)]
elif scenario == 'capability_order':
    a = dict(ref, identity='cap-a')
    b = dict(ref, identity='cap-b')
    row = dict(row, capabilities=[a, b])
    archives = [row, dict(row, capabilities=[b, a]), dict(row, capabilities=[a, b, a])]
elif scenario == 'marker_order':
    archives = [dict(row, build_configuration=dict(build, version=version)) for version in (1, 2, 3)]
else:
    other = {'different': dict(row, major=2), 'null_fields': dict(row, primary_schema=None)}
    archives = [row, other[scenario]]

command = {'executor': ref, 'plugin': ref, 'identity': ref, 'build_configuration': build,
           'pipeline_node': 'verify', 'program': {'octafile': '{"version":1,"tasks":{"check":{"shell":"true"}}}',
                                                  'tasks': ['check']},
           'input_destination': '/octacity/protected/input.json', 'parameters': {},
           'project_permissions': permissions, 'local_permissions': {'grants': permissions, 'enforceable': []},
           'outputs': [{'kind': 'receipt', 'output_kind': 'report', 'schema': ref, 'tool': ref, 'plugin': ref}]}
catalog = {'commands': [command], 'retained_execution_implementations': [marker]}
if scenario == 'marker_order':
    catalog['commands'] = [dict(command, build_configuration=entry['build_configuration']) for entry in archives]
    markers = [dict(marker, build_configuration=entry['build_configuration']) for entry in archives]
    catalog['retained_execution_implementations'] = [markers[0], markers[1], dict(markers[0], task_digest=None), markers[2]]
run = subprocess.run
def offline_server(command, *args, **kwargs):
    assert command[:2] == ['docker', 'run']
    return run([binary, command[-1]], *args, **kwargs)

def unqualified(row):
    return {key: value for key, value in row.items() if key != 'task_digest'}

with TemporaryDirectory() as directory:
    root = Path(directory)
    for archived in archives:
        compiler = dict(command, build_configuration=archived['build_configuration'])
        delivery.archive_runtime_catalog(root, {'commands': [compiler], 'execution_contracts': [archived]})
    with patch.object(subprocess, 'run', side_effect=offline_server):
        recovered = delivery.recover_retained_command_contracts(catalog, project, root)
        if scenario == 'different':
            assert not recovered and catalog['retained_execution_implementations'] == [marker]
        else:
            assert recovered, f'{scenario}: a unique valid verifier was not restored'
            retained = catalog['retained_execution_contracts']
            compiled = packaged_server_json('factory-command-selections', json.dumps(catalog['commands']).encode())
            assert [row['task_digest'] for row in retained] == [pin['task_digest'] for pin in compiled]
            if scenario == 'marker_order':
                assert [unqualified(row) for row in retained] == archives, 'duplicate marker changed verifier retirement order'
            else:
                restored, = retained
                assert unqualified(restored) in [unqualified(row) for row in archives]
                if scenario != 'capability_order':
                    assert restored.get('capabilities', []) == row.get('capabilities', [])
            assert catalog['retained_execution_implementations'] == []
            assert not delivery.recover_retained_command_contracts(catalog, project, root)
"#,
    )
    .arg(tools)
    .arg(env!("CARGO_BIN_EXE_octacity-server"))
    .arg(scenario)
    .arg(json!(octacity_server_factory::FactoryPermissionSet::default()).to_string())
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}

#[cfg(unix)]
#[test]
fn recovery_rejects_an_over_limit_contract_before_choosing_the_valid_verifier() {
  assert_archive_recovery("too_many_capabilities");
}

#[cfg(unix)]
#[test]
fn recovery_treats_null_as_an_omitted_optional_contract_field() {
  assert_archive_recovery("null_fields");
}

#[cfg(unix)]
#[test]
fn recovery_accepts_an_explicit_null_task_digest() {
  assert_archive_recovery("null_selector");
}

#[cfg(unix)]
#[test]
fn recovery_preserves_the_marker_for_distinct_valid_contracts() {
  assert_archive_recovery("different");
}

#[cfg(unix)]
#[test]
fn recovery_uses_the_installed_capability_set_order_and_uniqueness() {
  assert_archive_recovery("capability_order");
}

#[cfg(unix)]
#[test]
fn recovery_keeps_the_first_position_of_equivalent_legacy_markers() {
  assert_archive_recovery("marker_order");
}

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
