//! Private diagnostic copies of the already-redacted, observed attempt stream.
//!
//! Delivery acknowledgement never deletes this copy. It is not an ATIF capture:
//! events never received from the runner cannot be reconstructed here. A missing
//! terminal record means interruption, including a process crash during a write.

use octacity_job::JobCompletion;
use octacity_private_fs::RootedReadDirectory;
use octacity_protocol::{AttemptEventEnvelope, JobCompletionStatus, LeaseFence};
use octacity_runner::RunnerRedactions;
use serde_json::json;
use std::{
  fs,
  io::{BufRead as _, Read as _, Write as _},
  path::{Path, PathBuf},
};

const TERMINAL_RECORD_RESERVE_BYTES: u64 = 128;
const MAX_HEADER_BYTES: u64 = 4096;
const MAX_CODEX_STDERR_BYTES: u64 = 64 * 1024;

/// Operator bounds for private host-side diagnostic copies, independent of output quotas.
#[derive(Clone, Debug)]
pub struct DiagnosticArchiveLimits {
  /// Maximum bytes per attempt, including its header and terminal marker.
  pub max_attempt_bytes: u64,
  /// Maximum combined retained allocation; active attempts are never evicted.
  pub max_total_bytes: u64,
  /// Maximum number of retained attempts.
  pub max_archives: usize,
}

impl DiagnosticArchiveLimits {
  pub(crate) fn validate(&self) -> Result<(), crate::JobLifecycleError> {
    if self.max_attempt_bytes < 1024 || self.max_total_bytes < self.max_attempt_bytes || self.max_archives == 0 {
      return Err(crate::JobLifecycleError::Invalid("diagnostic archive limits require at least 1024 bytes per attempt, a total at least that large, and a positive archive count".to_owned()));
    }
    Ok(())
  }
}

pub(crate) struct DiagnosticArchive {
  file: fs::File,
  finished: bool,
  bytes: u64,
  limit: u64,
  truncated: bool,
}

impl DiagnosticArchive {
  pub(crate) fn create(
    state_root: &Path,
    fence: &LeaseFence,
    limits: &DiagnosticArchiveLimits,
  ) -> std::io::Result<Self> {
    let root = state_root.join("diagnostics");
    if fs::symlink_metadata(&root).is_ok_and(|metadata| !metadata.is_dir() || metadata.file_type().is_symlink()) {
      return Err(std::io::Error::other("diagnostic root is not an owned directory"));
    }
    super::lifecycle::create_private_directory(&root, false).map_err(std::io::Error::other)?;
    reserve_archive(state_root, &root, limits)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
      use std::os::unix::fs::OpenOptionsExt as _;
      options.mode(0o600);
    }
    let path = root.join(format!("{}.jsonl", super::lifecycle::attempt_directory(fence)));
    let file = options.open(&path)?;
    let mut archive = Self {
      file,
      finished: false,
      bytes: 0,
      limit: limits.max_attempt_bytes,
      truncated: false,
    };
    let header = json!({
      "type": "header", "format": "octacity-attempt-diagnostics", "version": 1,
      "coverage": "observed_runner_events", "job_id": fence.job_id, "attempt": fence.attempt,
    });
    if let Err(error) = archive.write(&header) {
      archive.finished = true;
      drop(archive);
      let _ = fs::remove_file(&path);
      return Err(error);
    }
    // Persist creation as well as event bytes on hosts with directory fsync.
    #[cfg(unix)]
    fs::File::open(&root)?.sync_all()?;
    Ok(archive)
  }

  pub(crate) fn append(&mut self, event: &AttemptEventEnvelope) -> std::io::Result<()> {
    self.append_row(&json!({
      "type": "event", "sequence": event.stream_sequence,
      "occurred_at_unix_ms": event.occurred_at_unix_ms, "kind": event.kind,
    }))
  }

  pub(crate) fn retain_codex_stderr(&mut self, completion: &JobCompletion) -> std::io::Result<()> {
    if self.truncated {
      return Ok(());
    }
    let Some(path) = codex_stderr_path(completion.publication_prefix(), &completion.runner().results) else {
      return Ok(());
    };
    // The guest can replace anything below Output or Source. The only host
    // read goes through the retained root and rejects links and special files.
    let Ok(bytes) = RootedReadDirectory::open(completion.publication_workspace())
      .and_then(|root| root.read_bounded(&path, MAX_CODEX_STDERR_BYTES))
    else {
      return Ok(());
    };
    // Native Codex may update its login file. Include both its initial and
    // latest values when redacting this late, local-only diagnostic.
    let Ok(sensitive) = completion.output_sensitive_values() else {
      return Ok(());
    };
    let message = RunnerRedactions::new(sensitive.values()).message(String::from_utf8_lossy(&bytes).into_owned());
    self.append_row(&json!({"type": "codex_stderr", "message": message}))
  }

  fn append_row(&mut self, row: &serde_json::Value) -> std::io::Result<()> {
    // Reserve a small fixed upper bound for the terminal status/truncation marker.
    // Once full, retain a contiguous prefix instead of silently skipping events.
    let encoded = serde_json::to_vec(row)?;
    if self.truncated
      || self
        .bytes
        .saturating_add(encoded.len() as u64 + 1 + TERMINAL_RECORD_RESERVE_BYTES)
        > self.limit
    {
      self.truncated = true;
      return Ok(());
    }
    self.write_encoded(encoded)
  }

  pub(crate) fn finish(&mut self, status: JobCompletionStatus) -> std::io::Result<()> {
    self.finished = true;
    self.write(&json!({"type": "terminal", "status": status, "truncated": self.truncated}))?;
    Ok(())
  }

  fn write(&mut self, row: &serde_json::Value) -> std::io::Result<()> {
    self.write_encoded(serde_json::to_vec(row)?)
  }

  fn write_encoded(&mut self, mut bytes: Vec<u8>) -> std::io::Result<()> {
    bytes.push(b'\n');
    self.file.write_all(&bytes)?;
    self.bytes += bytes.len() as u64;
    self.file.sync_data()
  }
}

fn codex_stderr_path(prefix: Option<&Path>, results: &[serde_json::Value]) -> Option<PathBuf> {
  let (prefix, roots): (_, &[&str]) = match prefix {
    Some(prefix) => (prefix, &["codex-runs"]),
    None => (Path::new(""), &[".octa/codex-runs", ".octa/factory/codex-runs"]),
  };
  results
    .iter()
    .flat_map(|run| run["tasks"].as_array().into_iter().flatten())
    .flat_map(|task| task["artifacts"].as_array().into_iter().flatten())
    .filter(|artifact| artifact["name"] == "codex-run-trace")
    .find_map(|artifact| {
      let trace = Path::new(artifact["path"].as_str()?).strip_prefix(prefix).ok()?;
      if trace.file_name()? != "trace.jsonl" {
        return None;
      }
      let directory = trace.parent()?;
      let invocation = directory.parent()?;
      if directory.file_name()? != "records" || !roots.iter().any(|root| invocation.parent() == Some(Path::new(root))) {
        return None;
      }
      let hash = invocation.file_name()?.to_str()?.strip_prefix("run-")?;
      (hash.len() == 64 && hash.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')))
        .then(|| directory.join("stderr.log"))
    })
}

impl Drop for DiagnosticArchive {
  fn drop(&mut self) {
    if !self.finished {
      let _ = self.write(&json!({"type": "terminal", "status": "interrupted", "truncated": self.truncated}));
    }
  }
}

// The agent holds exclusive state-root ownership. An attempt directory, including
// one pending crash recovery, protects its archive from reclamation. Foreign
// entries and links never grant removal authority.
fn reserve_archive(state_root: &Path, root: &Path, limits: &DiagnosticArchiveLimits) -> std::io::Result<()> {
  let mut candidates = Vec::new();
  let mut count = 0_usize;
  let mut total = 0_u64;
  for entry in fs::read_dir(root)? {
    let entry = entry?;
    if !entry.file_type()?.is_file() {
      continue;
    }
    let path = entry.path();
    let Some(stem) = path.file_stem().and_then(|name| name.to_str()) else {
      continue;
    };
    if path.extension().and_then(|name| name.to_str()) != Some("jsonl") || !super::lifecycle::is_attempt_directory(stem)
    {
      continue;
    }
    let file = octacity_private_fs::open_regular_file_no_follow(&path)?;
    let metadata = file.metadata()?;
    let mut header = String::new();
    std::io::BufReader::new(file.take(MAX_HEADER_BYTES)).read_line(&mut header)?;
    let Ok(header) = serde_json::from_str::<serde_json::Value>(&header) else {
      continue;
    };
    if header["format"] != "octacity-attempt-diagnostics" || header["version"] != 1 || header["type"] != "header" {
      continue;
    }
    count = count.saturating_add(1);
    total = total.saturating_add(metadata.len());
    if !state_root.join("jobs").join(stem).try_exists()? {
      candidates.push((metadata.modified()?, path, metadata.len()));
    }
  }
  candidates.sort();
  for (_, path, bytes) in candidates {
    if count < limits.max_archives && total.saturating_add(limits.max_attempt_bytes) <= limits.max_total_bytes {
      break;
    }
    fs::remove_file(path)?;
    count -= 1;
    total = total.saturating_sub(bytes);
  }
  if count >= limits.max_archives || total.saturating_add(limits.max_attempt_bytes) > limits.max_total_bytes {
    return Err(std::io::Error::other(
      "diagnostic archive quota is occupied by active attempts",
    ));
  }
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn resolves_private_stderr_only_below_the_anchored_codex_record_root() {
    let records = format!("codex-runs/run-{}/records", "b".repeat(64));
    let results = |path: String| json!([{"tasks": [{"artifacts": [{"name": "codex-run-trace", "path": path}]}]}]);
    let prefix = Some(Path::new("output"));
    let valid = results(format!("output/{records}/trace.jsonl"));
    assert_eq!(
      codex_stderr_path(prefix, valid.as_array().unwrap()),
      Some(PathBuf::from(&records).join("stderr.log")),
    );
    for path in [
      format!("scratch/{records}/trace.jsonl"),
      format!("output/../output/{records}/trace.jsonl"),
      format!("output/{records}/other.jsonl"),
    ] {
      assert_eq!(codex_stderr_path(prefix, results(path).as_array().unwrap()), None);
    }
  }
}
