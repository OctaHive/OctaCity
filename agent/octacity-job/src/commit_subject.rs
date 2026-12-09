//! Reads the optional subject from the completed Coder's declared result.

use std::path::Path;

use octacity_changeset::CommitSubject;
use octacity_private_fs::RootedReadDirectory;
use octacity_protocol::{
  CHANGE_SET_COMMIT_SUBJECT_FIELD, CODEX_RESULT_FORMAT, CODEX_RESULT_FORMAT_VERSION, CODEX_RUN_RESULT,
  CodexResultOutcomeV1, CodexResultRecordV1, RunnerOutputDeclarations,
};
use octacity_runner::{RunnerRedactions, RunnerSensitiveValues};
use serde_json::Value;

// The normalized result allows 256 KiB for structured output. Leave room for
// its usage and invocation metadata, independently of the generic Job quota.
const MAX_RESULT_REPORT_BYTES: u64 = 512 * 1024;

pub(super) fn read(
  output: &Path,
  results: &[Value],
  max_bytes: u64,
  sensitive: &RunnerSensitiveValues,
) -> Option<CommitSubject> {
  let runs = results
    .iter()
    .map(RunnerOutputDeclarations::decode)
    .collect::<Result<Vec<_>, _>>()
    .ok()?;
  let mut reports = runs
    .into_iter()
    .flat_map(|run| run.tasks)
    .flat_map(|task| task.reports)
    .filter(|report| report.name == CODEX_RUN_RESULT);
  let report = reports.next()?;
  if reports.next().is_some() || report.format != CODEX_RESULT_FORMAT {
    return None;
  }
  let relative = Path::new(&report.path)
    .strip_prefix(super::managed_output_prefix())
    .ok()?;
  let bytes = RootedReadDirectory::open(output)
    .ok()?
    .read_bounded(relative, max_bytes.min(MAX_RESULT_REPORT_BYTES))
    .ok()?;
  let record: CodexResultRecordV1<Value> = serde_json::from_slice(&bytes).ok()?;
  if record.format_version != CODEX_RESULT_FORMAT_VERSION || record.outcome != CodexResultOutcomeV1::Completed {
    return None;
  }
  let subject = CommitSubject::parse(record.structured_result[CHANGE_SET_COMMIT_SUBJECT_FIELD].as_str()?)?;
  let filtered = RunnerRedactions::new(sensitive.values()).message(subject.as_str().to_owned());
  (filtered == subject.as_str()).then_some(subject)
}
