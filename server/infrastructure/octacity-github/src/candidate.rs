//! Exact retained candidate verification and non-overwriting branch publication.
use crate::config::{Config, Credential, read_private};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use octacity_delivery_protocol::{
  ArtifactInput, DELIVERY_HOST_CONTAINS_PROCESSES_ENV, DeliveryIntent, FailureClass, PublicationPhase,
  ReviewBranchUpdateIntent,
};
use octacity_protocol::CapturedChangeSetManifestV1;
use octacity_server_adapter_host::wait_and_drain_child_output;
use processkit::{Command, OutputBufferPolicy, OverflowMode};
use sha2::{Digest as _, Sha256};
use std::{fs, process::Stdio, time::Duration};
use tokio::io::{AsyncRead, AsyncReadExt as _};
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

const MAX_GIT_OUTPUT_BYTES: usize = 4096;

struct GitOutput {
  success: bool,
  stdout: Vec<u8>,
}

pub(crate) struct Candidate<'a> {
  scratch: tempfile::TempDir,
  config: &'a Config,
  credential: &'a Credential,
  cancellation: &'a CancellationToken,
  remote: &'a str,
  command_timeout: Option<Duration>,
}

pub(crate) struct CandidateProof<'a> {
  base: &'a str,
  candidate: &'a str,
  expected_parent: Option<&'a str>,
  bundle: &'a ArtifactInput,
  manifest: &'a ArtifactInput,
}
impl<'a> From<&'a DeliveryIntent> for CandidateProof<'a> {
  fn from(intent: &'a DeliveryIntent) -> Self {
    Self {
      base: &intent.base_revision,
      candidate: &intent.candidate_revision,
      expected_parent: None,
      bundle: &intent.bundle,
      manifest: &intent.manifest,
    }
  }
}
impl<'a> From<&'a ReviewBranchUpdateIntent> for CandidateProof<'a> {
  fn from(intent: &'a ReviewBranchUpdateIntent) -> Self {
    Self {
      base: &intent.base_revision,
      candidate: &intent.candidate_revision,
      expected_parent: Some(&intent.expected_head),
      bundle: &intent.bundle,
      manifest: &intent.manifest,
    }
  }
}
impl<'a> Candidate<'a> {
  pub(crate) async fn prepare(
    config: &'a Config,
    credential: &'a Credential,
    remote: &'a str,
    proof: CandidateProof<'_>,
    cancellation: &'a CancellationToken,
    phase: &mut Option<PublicationPhase>,
    command_timeout: Option<Duration>,
  ) -> Result<Self, FailureClass> {
    *phase = Some(PublicationPhase::PrepareCandidate);
    let manifest_bytes = input(config, proof.manifest)?;
    let manifest =
      CapturedChangeSetManifestV1::decode_canonical(&manifest_bytes).map_err(|_| FailureClass::InvalidRequest)?;
    let bundle = input(config, proof.bundle)?;
    if manifest.candidate_revision != proof.candidate
      || manifest.bundle.sha256 != proof.bundle.sha256
      || manifest.bundle.size_bytes != proof.bundle.size_bytes
      || proof
        .expected_parent
        .is_some_and(|parent| parent != manifest.base_revision)
      || manifest
        .cumulative_changes
        .as_ref()
        .is_none_or(|changes| changes.base_revision != proof.base)
    {
      return Err(FailureClass::Conflict);
    }
    let scratch = tempfile::Builder::new();
    #[cfg(unix)]
    let mut scratch = scratch;
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      scratch.permissions(fs::Permissions::from_mode(0o700));
    }
    let candidate = Self {
      // The installed private input directory is writable even when the host's
      // system temporary directory is read-only. Scratch remains provider-owned.
      scratch: scratch
        .tempdir_in(&config.input_directory)
        .map_err(|_| FailureClass::Permanent)?,
      config,
      credential,
      cancellation,
      remote,
      command_timeout,
    };
    fs::write(candidate.scratch.path().join("candidate.bundle"), &*bundle).map_err(|_| FailureClass::Permanent)?;
    fs::create_dir(candidate.scratch.path().join("hooks")).map_err(|_| FailureClass::Permanent)?;
    candidate.run(&["init", "--bare", "repository.git"]).await?;
    *phase = Some(PublicationPhase::FetchBase);
    let refspec = format!("{}:refs/octacity/base", proof.base);
    let mut fetch = vec!["fetch", "--no-tags", "--no-write-fetch-head"];
    // Merge history in a retained bundle can also require ancestors of the
    // pinned base. Git verifies all prerequisites after this scoped fetch.
    let has_other_prerequisite = bundle
      .split(|byte| *byte == b'\n')
      .skip(1)
      .take_while(|line| !line.is_empty())
      .filter_map(|line| line.strip_prefix(b"-"))
      .any(|line| line.split(|byte| *byte == b' ').next() != Some(proof.base.as_bytes()));
    if !has_other_prerequisite {
      fetch.push("--depth=1");
    }
    fetch.extend([candidate.remote, refspec.as_str()]);
    candidate.transfer(&fetch).await?;
    *phase = Some(PublicationPhase::PrepareCandidate);
    let bundle_path = candidate.scratch.path().join("candidate.bundle");
    let bundle_path = bundle_path.to_str().ok_or(FailureClass::Permanent)?;
    candidate.run(&["bundle", "verify", bundle_path]).await?;
    let heads = candidate.run(&["bundle", "list-heads", bundle_path]).await?;
    let mut heads = heads.lines();
    if heads
      .next()
      .and_then(|line| line.split_once(' '))
      .is_none_or(|(sha, _)| sha != proof.candidate)
      || heads.next().is_some()
    {
      return Err(FailureClass::Conflict);
    }
    candidate
      .run(&[
        "fetch",
        "--no-tags",
        "--no-write-fetch-head",
        bundle_path,
        &format!("{}:refs/octacity/candidate", proof.candidate),
      ])
      .await?;
    if candidate
      .run(&["rev-parse", "refs/octacity/candidate^{commit}"])
      .await?
      .trim()
      != proof.candidate
      || candidate
        .run(&["show", "--no-patch", "--format=%P", "refs/octacity/candidate"])
        .await?
        .trim()
        != manifest.base_revision
    {
      return Err(FailureClass::Conflict);
    }
    candidate
      .run(&["merge-base", "--is-ancestor", proof.base, proof.candidate])
      .await?;
    Ok(candidate)
  }
  pub(crate) async fn publish_branch(&self, intent: &DeliveryIntent) -> Result<(), FailureClass> {
    // The empty lease is an atomic absent-ref precondition. An unknown response
    // is subsequently observed; no remote head is ever overwritten or rebased.
    self
      .transfer(&[
        "push",
        "--porcelain",
        &format!("--force-with-lease={}:", intent.target.candidate_reference),
        self.remote,
        &format!("{}:{}", intent.candidate_revision, intent.target.candidate_reference),
      ])
      .await?;
    Ok(())
  }

  pub(crate) async fn update_branch(&self, intent: &ReviewBranchUpdateIntent) -> Result<(), FailureClass> {
    let reference = &intent.target.candidate_reference;
    let refspec = format!("{}:{reference}", intent.candidate_revision);
    // Preparation verified the sole parent. The explicit lease also fences
    // a head change between the PR read and the actual Git ref transaction.
    let output = self
      .output(&[
        "push",
        "--porcelain",
        &format!("--force-with-lease={reference}:{}", intent.expected_head),
        self.remote,
        &refspec,
      ])
      .await?;
    let stdout = std::str::from_utf8(&output.stdout).map_err(|_| FailureClass::Transient)?;
    let mut updates = stdout.lines().filter_map(|line| {
      let (status, rest) = line.split_once('\t')?;
      let (spec, summary) = rest.split_once('\t')?;
      (spec == refspec).then_some((status, summary))
    });
    match (output.success, updates.next(), updates.next()) {
      (true, Some((" ", _)), None) => Ok(()),
      // Git saw the exact candidate already at the ref. Recovery must still
      // observe the original PR before it can return a receipt.
      (true, Some(("=", _)), None) => Err(FailureClass::Transient),
      (false, Some(("!", "[rejected] (stale info)")), None) => Err(FailureClass::Conflict),
      _ => Err(FailureClass::Transient),
    }
  }
  async fn run(&self, args: &[&str]) -> Result<String, FailureClass> {
    self.command(args, FailureClass::Conflict).await
  }
  async fn transfer(&self, args: &[&str]) -> Result<String, FailureClass> {
    // A nonzero network operation does not prove a precondition conflict:
    // remote acceptance may precede a lost acknowledgment. Replay observes it.
    self.command(args, FailureClass::Transient).await
  }
  async fn command(&self, args: &[&str], nonzero: FailureClass) -> Result<String, FailureClass> {
    let output = self.output(args).await?;
    if !output.success {
      return Err(nonzero);
    }
    String::from_utf8(output.stdout).map_err(|_| FailureClass::ProtocolFault)
  }
  async fn output(&self, args: &[&str]) -> Result<GitOutput, FailureClass> {
    self.config.verify_git().map_err(|_| FailureClass::Permanent)?;
    let basic = Zeroizing::new(format!("x-access-token:{}", self.credential.token.as_str()));
    let header = Zeroizing::new(format!("Authorization: Basic {}", STANDARD.encode(basic.as_bytes())));
    let mut command = Command::new(&self.config.git_path)
      .env_clear()
      .env("GIT_CONFIG_NOSYSTEM", "1")
      .env("GIT_CONFIG_GLOBAL", if cfg!(windows) { "NUL" } else { "/dev/null" })
      .env("GIT_TERMINAL_PROMPT", "0")
      .env("GIT_LFS_SKIP_SMUDGE", "1")
      .env("LC_ALL", "C")
      .env("GIT_CONFIG_COUNT", "1")
      .env("GIT_CONFIG_KEY_0", format!("http.{}.extraHeader", self.remote))
      .env("GIT_CONFIG_VALUE_0", &*header)
      .arg("--no-optional-locks")
      .arg("-c")
      .arg(format!(
        "core.hooksPath={}",
        self.scratch.path().join("hooks").display()
      ))
      .args([
        "-c",
        "credential.helper=",
        "-c",
        "http.followRedirects=false",
        "-c",
        "protocol.ext.allow=never",
        "-c",
        "maintenance.auto=false",
        "-c",
        "gc.auto=0",
      ])
      .current_dir(self.scratch.path())
      .cancel_on(self.cancellation.clone())
      .output_buffer(
        OutputBufferPolicy::unbounded()
          .with_max_bytes(MAX_GIT_OUTPUT_BYTES)
          .with_overflow(OverflowMode::Error),
      );
    if let Some(timeout) = self.command_timeout {
      command = command.timeout(timeout);
    }
    // Bundle reads are confined local files. The selected remote is HTTPS-only
    // in installed configuration; no user Git config, helper or hook is loaded.
    if self.scratch.path().join("repository.git").is_dir() {
      command = command.arg("--git-dir=repository.git");
    }
    let command = command.args(args.iter().copied());
    let output = if cfg!(unix) && std::env::var_os(DELIVERY_HOST_CONTAINS_PROCESSES_ENV).is_some_and(|flag| flag == "1")
    {
      // Reuse the host's group on Unix so a forced adapter exit also stops Git and its helpers.
      self.hosted_output(&command).await?
    } else {
      let output = command.output_bytes().await.map_err(|_| {
        if self.cancellation.is_cancelled() {
          FailureClass::Cancelled
        } else {
          FailureClass::Transient
        }
      })?;
      GitOutput {
        success: output.is_success(),
        stdout: output.stdout().to_vec(),
      }
    };
    self.config.verify_git().map_err(|_| FailureClass::Permanent)?;
    Ok(output)
  }

  async fn hosted_output(&self, command: &Command) -> Result<GitOutput, FailureClass> {
    let mut command = command.to_tokio_command().map_err(|_| FailureClass::Transient)?;
    command
      .stdin(Stdio::null())
      .stdout(Stdio::piped())
      .stderr(Stdio::piped())
      .kill_on_drop(true);
    if self.cancellation.is_cancelled() {
      return Err(FailureClass::Cancelled);
    }
    let mut child = command.spawn().map_err(|_| FailureClass::Transient)?;
    let stdout_pipe = child.stdout.take().ok_or(FailureClass::Transient)?;
    let stderr_pipe = child.stderr.take().ok_or(FailureClass::Transient)?;
    let capture = async {
      let mut stdout = Vec::new();
      let mut stderr = Vec::new();
      let output = async {
        tokio::try_join!(
          read_output(stdout_pipe, &mut stdout),
          read_output(stderr_pipe, &mut stderr)
        )?;
        std::io::Result::Ok(())
      };
      let status = wait_and_drain_child_output(&mut child, output)
        .await
        .map_err(|_| FailureClass::Transient)?;
      Ok(GitOutput {
        success: status.success(),
        stdout,
      })
    };
    tokio::select! {
      biased;
      _ = self.cancellation.cancelled() => Err(FailureClass::Cancelled),
      result = async {
        if let Some(timeout) = self.command_timeout {
          tokio::time::timeout(timeout, capture).await.map_err(|_| FailureClass::Transient)?
        } else {
          capture.await
        }
      } => result,
    }
  }
}

async fn read_output(reader: impl AsyncRead + Unpin, output: &mut Vec<u8>) -> std::io::Result<()> {
  reader
    .take((MAX_GIT_OUTPUT_BYTES + 1) as u64)
    .read_to_end(output)
    .await?;
  if output.len() > MAX_GIT_OUTPUT_BYTES {
    return Err(std::io::ErrorKind::InvalidData.into());
  }
  Ok(())
}
fn input(config: &Config, input: &ArtifactInput) -> Result<Zeroizing<Vec<u8>>, FailureClass> {
  let path = config
    .input_directory
    .join(format!("{}.bin", hex::encode(Sha256::digest(&input.handle))));
  let bytes = read_private(&path, input.size_bytes).map_err(|_| FailureClass::InvalidRequest)?;
  if bytes.len() as u64 != input.size_bytes || hex::encode(Sha256::digest(&*bytes)) != input.sha256 {
    return Err(FailureClass::Conflict);
  }
  Ok(bytes)
}
