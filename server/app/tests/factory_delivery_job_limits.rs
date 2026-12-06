//! Validate the ordinary verifier limits emitted by the stand installer at the JobSpec boundary.
#![cfg(unix)]

use octacity_protocol::{JobBinding, JobSpecV3};
use std::{path::Path, process::Command};

#[test]
fn staged_verifiers_fit_the_signed_job_runtime() {
  let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/tests");
  let output = Command::new("python3")
    .env("PYTHONPATH", tools)
    .env("PYTHONDONTWRITEBYTECODE", "1")
    .args([
      "-c",
      r#"
import json
from test_factory_delivery_setup import FactoryDeliverySetupTests

fixture = FactoryDeliverySetupTests()
limits = []
try:
    fixture.setUp()
    fixture.assert_staged_delivery_resources(lambda runtime, elapsed: limits.append([runtime, elapsed]))
finally:
    fixture.doCleanups()
print(json.dumps(limits))
"#,
    ])
    .output()
    .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  let limits: Vec<(u64, u64)> = serde_json::from_slice(&output.stdout).unwrap();
  assert_eq!(limits.len(), 3, "baseline, candidate and diagnostic candidate");
  for (runtime_seconds, elapsed_millis) in limits {
    let mut spec: JobSpecV3 = serde_json::from_str(include_str!(
      "../../../shared/protocol-fixtures/job-spec/job-spec-v3.json"
    ))
    .unwrap();
    spec.runtime.timeout_seconds = runtime_seconds;
    spec.permissions.resources.elapsed_millis = elapsed_millis;
    let job_id = spec.job_id.clone();
    let binding = JobBinding {
      job_id: &job_id,
      attempt: spec.attempt,
      now: spec.issued_at,
    };
    spec.validate(&binding).unwrap();
    spec.runtime.timeout_seconds = 60;
    assert_eq!(
      spec.validate(&binding).unwrap_err(),
      "Factory permission resources exceed signed runtime limits"
    );
  }
}
