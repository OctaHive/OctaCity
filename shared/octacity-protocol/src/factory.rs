//! Strict provider-neutral managed values shared by JobSpec execution contracts v3 and v4.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{ExecutionMode, NetworkPolicy, OctaSpec, OutputLimits, RuntimeSpecV2};

/// Private per-execution credential files below the existing scratch mount.
/// These bytes are local credentials, never published protected Artifacts.
pub const FACTORY_PRIVATE_CREDENTIAL_ROOT: &str = "/workspace/scratch/.credentials";

/// Maximum entries in any v3 Factory permission category.
pub const MAX_FACTORY_PERMISSION_ENTRIES: usize = 256;
/// Maximum protected inputs carried by one managed execution manifest.
pub const MAX_PROTECTED_INPUTS: usize = 256;
/// Maximum aggregate bytes declared by one protected-input manifest.
pub const MAX_PROTECTED_INPUT_BYTES: u64 = 1024 * 1024 * 1024;
/// Maximum bytes in one portable execution path.
pub const MAX_FACTORY_PATH_BYTES: usize = 1024;
/// Maximum UTF-8 bytes in one bounded logical identity.
pub const MAX_FACTORY_WIRE_IDENTITY_BYTES: usize = 256;
/// Maximum UTF-8 bytes in one canonical ChangeSet author field.
pub const MAX_CHANGE_SET_AUTHOR_BYTES: usize = 256;
/// Maximum Unicode characters in a semantic ChangeSet commit subject.
pub const MAX_CHANGE_SET_COMMIT_SUBJECT_CHARS: usize = 72;
/// Transport-only field containing the Coder's proposed commit subject.
pub const CHANGE_SET_COMMIT_SUBJECT_FIELD: &str = "commit_subject";
/// Flow output carried alongside the proposed subject in the Coder report.
pub const CHANGE_SET_COMMIT_RESULT_FIELD: &str = "result";
/// Maximum optional textual patch bytes carried by one captured ChangeSet.
pub const MAX_CHANGE_SET_PATCH_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum changed paths authorized by one ChangeSet capture instruction.
pub const MAX_CHANGE_SET_CHANGED_PATHS: u32 = 4_096;
/// Maximum bytes in one changed regular file or symbolic-link target.
pub const MAX_CHANGE_SET_FILE_BYTES: u64 = 4 * 1024 * 1024;
/// Maximum aggregate bytes across changed candidate entries.
pub const MAX_CHANGE_SET_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
/// Maximum canonical JSON bytes in one captured ChangeSet manifest.
pub const MAX_CHANGE_SET_MANIFEST_BYTES: u64 =
  (2 * MAX_CHANGE_SET_CHANGED_PATHS as u64 * (MAX_FACTORY_PATH_BYTES as u64 + 256)) + (16 * 1024);
/// Maximum raw Git path-index bytes for every bounded changed path.
pub const MAX_CHANGE_SET_PATH_INDEX_BYTES: u64 =
  (MAX_CHANGE_SET_CHANGED_PATHS as u64 * (MAX_FACTORY_PATH_BYTES as u64 + 128)) + 1024;
/// Reserved logical Artifact name for the exact candidate Git bundle.
pub const CHANGE_SET_BUNDLE_OUTPUT: &str = "change-set.bundle";
/// Reserved logical Artifact name for the canonical capture manifest.
pub const CHANGE_SET_MANIFEST_OUTPUT: &str = "change-set-manifest.json";
/// Reserved logical Artifact name for optional bounded operator evidence.
pub const CHANGE_SET_PATCH_OUTPUT: &str = "change-set.patch";
/// Logical media type of a trusted ChangeSet bundle.
pub const CHANGE_SET_BUNDLE_MEDIA_TYPE: &str = "application/vnd.octacity.changeset-git-bundle.v1";
/// Logical media type of a trusted ChangeSet manifest.
pub const CHANGE_SET_MANIFEST_MEDIA_TYPE: &str = "application/vnd.octacity.changeset-manifest.v1+json";
/// Logical media type of an optional textual ChangeSet patch.
pub const CHANGE_SET_PATCH_MEDIA_TYPE: &str = "text/x-diff";
/// Reserved protected-input destination for an accepted candidate bundle.
pub const CHANGE_SET_BUNDLE_INPUT: &str = "/octacity/protected/change-set.bundle";
/// Reserved protected-input destination for an accepted capture manifest.
pub const CHANGE_SET_MANIFEST_INPUT: &str = "/octacity/protected/change-set-manifest.json";
/// Reserved producer identity used only by the trusted Agent capture boundary.
pub const CHANGE_SET_CAPTURE_PRODUCER_ID: u64 = u64::MAX;
/// Maximum exact arguments in one command permission.
pub const MAX_FACTORY_COMMAND_ARGUMENTS: usize = 64;
/// Maximum combined UTF-8 bytes in one concrete command invocation.
pub const MAX_FACTORY_COMMAND_ARGUMENT_BYTES: usize = 16 * 1024;
/// Reserved read-only root for server-owned v3 inputs.
pub const PROTECTED_INPUT_ROOT: &str = "/octacity/protected";
/// Read-only virtual anchor containing only explicit Source/Scratch/Output mounts.
pub const FACTORY_WORKSPACE_ROOT: &str = "/workspace";
/// Reserved writable root containing the exact materialized source revision.
pub const FACTORY_SOURCE_ROOT: &str = "/workspace/source";
/// Reserved writable root for disposable Factory task state.
pub const FACTORY_SCRATCH_ROOT: &str = "/workspace/scratch";
/// Reserved writable root for declared Factory outputs.
pub const FACTORY_OUTPUT_ROOT: &str = "/workspace/output";

/// Exact immutable file metadata recorded by trusted ChangeSet capture.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedChangeSetFileV1 {
  /// Portable file name relative to the private capture directory.
  pub name: String,
  /// Exact byte length.
  pub size_bytes: u64,
  /// Lowercase SHA-256 of the exact bytes.
  pub sha256: String,
}

/// One canonically ordered path transition in a captured candidate.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedChangeSetPathV1 {
  /// Git plumbing status such as `A`, `D`, or `M`.
  pub status: String,
  /// Portable repository-relative path.
  pub path: String,
  /// Six-digit mode in the exact base tree.
  pub old_mode: String,
  /// Six-digit mode in the candidate tree.
  pub new_mode: String,
  /// Raw SHA-256 of exact candidate blob bytes; absent for deletions or older captures.
  /// Contracts requiring deliverable validation reject missing non-deletion hashes.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub content_sha256: Option<String>,
}

/// Bounded cumulative changes from the original bundle prerequisite to the candidate.
/// This index preserves earlier updates across rework and excludes reverted additions.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedChangeSetChangesV1 {
  /// Original immutable source revision, independently checked during materialization.
  pub base_revision: String,
  /// Exact candidate transitions relative to that revision, ordered by portable path.
  pub changed_paths: Vec<CapturedChangeSetPathV1>,
}

/// Canonical manifest produced outside the coding harness by trusted capture.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedChangeSetManifestV1 {
  /// Manifest schema version; currently `1`.
  pub format_version: u16,
  /// Exact checked-out predecessor used as the candidate's direct parent.
  pub base_revision: String,
  /// Canonical candidate commit created by trusted capture.
  pub candidate_revision: String,
  /// Exact producing Node Attempt identity, independent of a stage role.
  pub node_attempt_id: String,
  /// Verified local capture-tool identity.
  pub capture_tool: FactoryImmutableReferenceV3,
  /// Canonically ordered changed paths and modes.
  pub changed_paths: Vec<CapturedChangeSetPathV1>,
  /// Cumulative Work observations; mandatory for public-deliverable qualification.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub cumulative_changes: Option<CapturedChangeSetChangesV1>,
  /// Regular files from a previous published candidate, checked again in this exact tree.
  /// A missing file, or a path that no longer names a regular file, has a null digest.
  #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
  pub retained_files: std::collections::BTreeMap<String, Option<String>>,
  /// Required candidate bundle metadata.
  pub bundle: CapturedChangeSetFileV1,
  /// Optional bounded textual patch metadata.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub patch: Option<CapturedChangeSetFileV1>,
}

impl CapturedChangeSetManifestV1 {
  /// Computes the stable candidate identity from this checked manifest and the
  /// independently verified SHA-256 of its actual retained canonical bytes.
  /// The identity binds revisions, bundle content and manifest content; Artifact
  /// IDs and provider-authored reports cannot select or replace these inputs.
  pub fn candidate_digest(&self, manifest_sha256: &str) -> Result<String, String> {
    use sha2::{Digest as _, Sha256};
    self.validate()?;
    crate::sha256("ChangeSet manifest", manifest_sha256)?;
    let decode = |value: &str| -> Result<Vec<u8>, String> {
      value
        .as_bytes()
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
          let pair = std::str::from_utf8(pair).map_err(|_| "invalid ChangeSet digest".to_owned())?;
          u8::from_str_radix(pair, 16).map_err(|_| "invalid ChangeSet digest".to_owned())
        })
        .collect()
    };
    let bundle = decode(&self.bundle.sha256)?;
    let manifest = decode(manifest_sha256)?;
    let mut hash = Sha256::new();
    for field in [
      b"octacity.factory.changeset.v1".as_slice(),
      self.base_revision.as_bytes(),
      self.candidate_revision.as_bytes(),
      bundle.as_slice(),
      manifest.as_slice(),
    ] {
      hash.update((field.len() as u64).to_be_bytes());
      hash.update(field);
    }
    Ok(hash.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
  }

  /// Encodes the canonical manifest within the aggregate bound shared by all readers.
  pub fn encode_canonical(&self) -> Result<Vec<u8>, String> {
    self.validate()?;
    let mut canonical = serde_json::to_vec(self).map_err(|_| "ChangeSet manifest is not serializable".to_owned())?;
    canonical.push(b'\n');
    validate_change_set_manifest_size(&canonical)?;
    Ok(canonical)
  }

  /// Decodes one bounded canonical manifest and validates its structural contract.
  pub fn decode_canonical(bytes: &[u8]) -> Result<Self, String> {
    validate_change_set_manifest_size(bytes)?;
    let manifest: Self =
      serde_json::from_slice(bytes).map_err(|_| "ChangeSet manifest is not valid JSON".to_owned())?;
    if manifest.encode_canonical()? != bytes {
      return Err("ChangeSet manifest is not canonical".to_owned());
    }
    Ok(manifest)
  }

  /// Validates provider-owned identities, file metadata, and canonical path order.
  pub fn validate(&self) -> Result<(), String> {
    if self.format_version != 1 {
      return Err("unsupported ChangeSet manifest version".to_owned());
    }
    validate_bounded_identity("base revision", &self.base_revision)?;
    validate_bounded_identity("candidate revision", &self.candidate_revision)?;
    validate_bounded_identity("node attempt identity", &self.node_attempt_id)?;
    self.capture_tool.validate_identity()?;
    self.bundle.validate(CHANGE_SET_BUNDLE_OUTPUT, None)?;
    if let Some(patch) = &self.patch {
      patch.validate(CHANGE_SET_PATCH_OUTPUT, Some(MAX_CHANGE_SET_PATCH_BYTES))?;
    }
    validate_changed_paths(&self.changed_paths)?;
    if let Some(changes) = &self.cumulative_changes {
      validate_bounded_identity("cumulative base revision", &changes.base_revision)?;
      validate_changed_paths(&changes.changed_paths)?;
    }
    if self.retained_files.len() > MAX_CHANGE_SET_CHANGED_PATHS as usize {
      return Err("retained ChangeSet file count is outside protocol bounds".to_owned());
    }
    for (path, digest) in &self.retained_files {
      validate_retained_path(path)?;
      if let Some(digest) = digest {
        crate::sha256("retained ChangeSet file", digest)?;
      }
    }
    Ok(())
  }
}
fn validate_change_set_manifest_size(bytes: &[u8]) -> Result<(), String> {
  if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_CHANGE_SET_MANIFEST_BYTES {
    return Err("ChangeSet manifest exceeds its byte bound".to_owned());
  }
  Ok(())
}
fn validate_changed_paths(paths: &[CapturedChangeSetPathV1]) -> Result<(), String> {
  if paths.len() > MAX_CHANGE_SET_CHANGED_PATHS as usize || !paths.windows(2).all(|pair| pair[0].path < pair[1].path) {
    return Err("ChangeSet paths are not uniquely ordered within their bound".to_owned());
  }
  for path in paths {
    path.validate()?;
  }
  Ok(())
}

impl CapturedChangeSetFileV1 {
  fn validate(&self, expected_name: &str, maximum_size: Option<u64>) -> Result<(), String> {
    if self.name != expected_name
      || self.sha256.len() != 64
      || !self
        .sha256
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
      || maximum_size.is_some_and(|maximum| self.size_bytes > maximum)
    {
      return Err("ChangeSet file metadata is invalid".to_owned());
    }
    Ok(())
  }
}

impl CapturedChangeSetPathV1 {
  /// Validates one portable changed-path transition.
  pub fn validate(&self) -> Result<(), String> {
    if !matches!(self.status.as_str(), "A" | "D" | "M" | "T")
      || !matches!(self.old_mode.as_str(), "000000" | "100644" | "100755" | "120000")
      || !matches!(self.new_mode.as_str(), "000000" | "100644" | "100755" | "120000")
      || self.path.is_empty()
      || self.path.len() > MAX_FACTORY_PATH_BYTES
      || self.path.starts_with('/')
      || self.path.ends_with('/')
      || self.path.contains(['\\', ':', '\0'])
      || self.path.chars().any(char::is_control)
      || self
        .path
        .split('/')
        .any(|component| component.is_empty() || matches!(component, "." | ".."))
      || self.content_sha256.as_ref().is_some_and(|digest| {
        self.status == "D"
          || digest.len() != 64
          || !digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
      })
    {
      return Err("ChangeSet path transition is invalid".to_owned());
    }
    Ok(())
  }
}

fn validate_bounded_identity(name: &str, value: &str) -> Result<(), String> {
  if value.is_empty() || value.len() > MAX_FACTORY_WIRE_IDENTITY_BYTES || value.chars().any(char::is_control) {
    return Err(format!("ChangeSet {name} is invalid"));
  }
  Ok(())
}

/// Logical Factory provenance attached to an otherwise ordinary Build Job.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryCausalityV3 {
  /// Factory Run identity.
  pub factory_run_id: String,
  /// Immutable Factory Configuration identity.
  pub factory_configuration_id: String,
  /// Positive immutable Factory Configuration version.
  pub factory_configuration_version: u64,
  /// Exact owning Flow execution.
  pub flow_run_id: String,
  /// Exact workflow cycle.
  pub workflow_cycle_id: String,
  /// Append-only Node Attempt identity, independent of its logical name.
  pub node_attempt_id: String,
  /// Digest of the complete frozen node input and selected context.
  pub input_digest: String,
  /// Digest of Work correlation; node resource identity is independent.
  pub subject_digest: String,
  /// Optional exact selected-source visibility, requiring explicit Agent enforcement.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub source_scope: Option<FactorySourceScopeV1>,
  /// Optional canonical disjoint directory roots writable beneath source.
  /// Narrows an explicit source read/write grant; absent retains its mount mode.
  /// This is independent of the ChangeSet filter, which may select files.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub source_write_paths: Option<Vec<String>>,
  /// Explicit trusted capture instruction for a node granted source write access.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub change_set_capture: Option<ChangeSetCaptureV3>,
  /// Explicit accepted candidate reconstructed before this configured operation starts.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub change_set_materialization: Option<ChangeSetMaterializationV3>,
}

impl FactoryCausalityV3 {
  /// Ordered capabilities required by optional fields in the signed Factory intent.
  pub fn enforcement_extensions(&self) -> impl Iterator<Item = FactoryEnforcementCapabilityV3> {
    [
      self
        .source_scope
        .is_some()
        .then_some(FactoryEnforcementCapabilityV3::SourceVisibilityV1),
      self
        .change_set_capture
        .as_ref()
        .and_then(|capture| capture.commit_style)
        .map(ChangeSetCommitStyleV3::required_enforcement),
      self
        .change_set_materialization
        .as_ref()
        .filter(|materialization| materialization.keep_base_head)
        .map(|_| FactoryEnforcementCapabilityV3::ChangeSetCaptureOnWorkBase),
      self
        .change_set_capture
        .as_ref()
        .filter(|capture| !capture.retained_paths.is_empty())
        .map(|_| FactoryEnforcementCapabilityV3::ChangeSetRetainedDeliverables),
    ]
    .into_iter()
    .flatten()
  }

  pub(crate) fn validate(&self, inputs: &ProtectedInputManifestV3) -> Result<(), String> {
    for (name, value) in [
      ("factory.factory_run_id", self.factory_run_id.as_str()),
      (
        "factory.factory_configuration_id",
        self.factory_configuration_id.as_str(),
      ),
      ("factory.flow_run_id", self.flow_run_id.as_str()),
      ("factory.workflow_cycle_id", self.workflow_cycle_id.as_str()),
      ("factory.node_attempt_id", self.node_attempt_id.as_str()),
    ] {
      bounded_identity(name, value)?;
    }
    if self.factory_configuration_version == 0 {
      return Err("factory configuration version must be greater than zero".to_owned());
    }
    digest("factory.input_digest", &self.input_digest)?;
    digest("factory.subject_digest", &self.subject_digest)?;
    if let Some(scope) = &self.source_scope {
      scope.validate()?;
    }
    if let Some(paths) = &self.source_write_paths {
      if paths.is_empty() || paths.len() > MAX_FACTORY_PERMISSION_ENTRIES {
        return Err("source write root count is outside protocol bounds".to_owned());
      }
      strictly_ordered("factory.source_write_paths", paths, |value| value)?;
      for (index, path) in paths.iter().enumerate() {
        portable_repository_path_prefix(path)?;
        if path == "."
          || paths
            .iter()
            .take(index)
            .any(|parent| path.strip_prefix(parent).is_some_and(|tail| tail.starts_with('/')))
        {
          return Err("source write roots must be disjoint strict descendants".to_owned());
        }
      }
    }
    if let Some(capture) = &self.change_set_capture {
      capture.validate()?;
    }
    if let Some(materialization) = &self.change_set_materialization {
      materialization.validate(inputs)?;
      if materialization.keep_base_head && self.change_set_capture.is_none() {
        return Err("recapture on the Work base requires a capture Job".into());
      }
    }
    Ok(())
  }
}

/// Qualified path/line visibility over one frozen node resource.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactorySourceScopeV1 {
  /// Digest of the exact selected node resource, independently of Work correlation.
  pub resource_digest: String,
  /// Canonically ordered, nonempty relative paths and optional inclusive line views.
  pub selections: Vec<FactorySourceSelectionV1>,
}

/// One visible file/subtree, or a read-only line interval within a file.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactorySourceSelectionV1 {
  /// Canonical strict repository-relative path; never the whole source root.
  pub path: String,
  /// Absent exposes the selected file/subtree; present exposes only these lines.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub lines: Option<FactorySourceLinesV1>,
}

/// Inclusive one-based line interval, preserving original line numbering.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactorySourceLinesV1 {
  /// First visible line.
  pub first: u32,
  /// Last visible line.
  pub last: u32,
}

impl FactorySourceScopeV1 {
  fn validate(&self) -> Result<(), String> {
    digest("factory.source_scope.resource_digest", &self.resource_digest)?;
    if self.selections.is_empty() || self.selections.len() > MAX_FACTORY_PERMISSION_ENTRIES {
      return Err("source visibility selection count is outside protocol bounds".to_owned());
    }
    if self.selections.windows(2).any(|pair| pair[0] >= pair[1]) {
      return Err("source visibility selections must be strictly ordered".to_owned());
    }
    for selected in &self.selections {
      portable_repository_path_prefix(&selected.path)?;
      if selected.path == "."
        || selected
          .lines
          .is_some_and(|lines| lines.first == 0 || lines.last < lines.first)
      {
        return Err("source visibility requires strict paths and valid inclusive lines".to_owned());
      }
    }
    Ok(())
  }
}

/// Exact protected inputs used to reconstruct one accepted candidate.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSetMaterializationV3 {
  /// Logical protected input containing the accepted Git bundle.
  pub bundle_input: String,
  /// Logical protected input containing the canonical capture manifest.
  pub manifest_input: String,
  /// Exact accepted candidate commit expected after reconstruction.
  pub candidate_revision: String,
  /// Keep the Work revision as the capture parent after restoring the verified candidate tree.
  #[serde(default, skip_serializing_if = "std::ops::Not::not")]
  pub keep_base_head: bool,
}

impl ChangeSetMaterializationV3 {
  /// Validates the exact signed candidate inputs before host reconstruction or projection.
  pub fn validate(&self, inputs: &ProtectedInputManifestV3) -> Result<(), String> {
    bounded_identity("factory.change_set_materialization.bundle_input", &self.bundle_input)?;
    bounded_identity(
      "factory.change_set_materialization.manifest_input",
      &self.manifest_input,
    )?;
    if self.bundle_input == self.manifest_input {
      return Err("ChangeSet materialization inputs must be distinct".to_owned());
    }
    if !(40..=64).contains(&self.candidate_revision.len())
      || !self
        .candidate_revision
        .bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
      return Err("ChangeSet candidate revision must be a lowercase Git object identity".to_owned());
    }
    let bundle = inputs
      .inputs
      .iter()
      .find(|input| input.artifact_id == self.bundle_input)
      .ok_or_else(|| "ChangeSet bundle is absent from protected inputs".to_owned())?;
    let manifest = inputs
      .inputs
      .iter()
      .find(|input| input.artifact_id == self.manifest_input)
      .ok_or_else(|| "ChangeSet manifest is absent from protected inputs".to_owned())?;
    if bundle.media_type != CHANGE_SET_BUNDLE_MEDIA_TYPE
      || bundle.destination != CHANGE_SET_BUNDLE_INPUT
      || manifest.media_type != CHANGE_SET_MANIFEST_MEDIA_TYPE
      || manifest.destination != CHANGE_SET_MANIFEST_INPUT
    {
      return Err("ChangeSet protected inputs use an invalid type or destination".to_owned());
    }
    Ok(())
  }
}

/// Server-selected deterministic Git commit identity for trusted ChangeSet capture.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSetCaptureV3 {
  /// Canonical author and committer display name.
  pub author_name: String,
  /// Canonical author and committer email address.
  pub author_email: String,
  /// Frozen Unix second. Installed templates with a commit style omit it until dispatch.
  #[serde(default)]
  pub committed_at: u64,
  /// Optional versioned Git message style. Absence preserves historical commits.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub commit_style: Option<ChangeSetCommitStyleV3>,
  /// Optional bounded textual patch. The bundle and manifest are always required.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub patch_max_bytes: Option<u64>,
  /// Immutable changed-path, content, and size policy enforced by the Agent.
  pub policy: ChangeSetCapturePolicyV3,
  /// Previously delivered paths to inspect in the newly captured Git tree.
  #[serde(default, skip_serializing_if = "Vec::is_empty")]
  pub retained_paths: Vec<String>,
  /// Optional trusted report emitted after capture, independent of model output.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub observation: Option<ChangeSetObservationOutputV3>,
}

/// Message format for an Agent-generated ChangeSet commit.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSetCommitStyleV3 {
  /// Conventional Commits subject derived from changed paths, with the attempt ID in the body.
  ConventionalV1,
  /// Conventional Commits subject from the Coder's bounded structured output.
  ConventionalV2,
}

impl ChangeSetCommitStyleV3 {
  /// Agent capability needed to execute this style, shared by readiness and signed placement.
  pub const fn required_enforcement(self) -> FactoryEnforcementCapabilityV3 {
    match self {
      Self::ConventionalV1 => FactoryEnforcementCapabilityV3::ChangeSetCommitStyleV1,
      Self::ConventionalV2 => FactoryEnforcementCapabilityV3::ChangeSetCommitStyleV2,
    }
  }
}

/// Signed logical publication identity; it never selects a filesystem path.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSetObservationOutputV3 {
  /// Arbitrary bounded logical report name selected by the operator.
  pub name: String,
  /// Immutable schema expected by the independently verifying consumer.
  pub schema: FactoryImmutableReferenceV3,
}

impl ChangeSetObservationOutputV3 {
  /// Validates an independent logical report name and immutable schema pin.
  pub fn validate(&self) -> Result<(), String> {
    bounded_key("factory.change_set_capture.observation.name", &self.name)?;
    if [
      CHANGE_SET_BUNDLE_OUTPUT,
      CHANGE_SET_MANIFEST_OUTPUT,
      CHANGE_SET_PATCH_OUTPUT,
    ]
    .contains(&self.name.as_str())
    {
      return Err("capture observation must have a distinct report identity".to_owned());
    }
    self.schema.validate_identity()
  }
}

/// Closed technical facts produced from trusted capture and signed causality.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CapturedChangeSetObservationV1 {
  /// Actual captured Git commit.
  pub candidate_revision: String,
  /// Common candidate identity derived from the exact captured manifest.
  pub candidate_digest: String,
  /// Frozen signed producer input, never supplied by the model.
  pub input_digest: String,
  /// Signed execution deadline; consumers additionally enforce actual retention.
  pub fresh_until: i64,
}

/// Handling of binary blobs during trusted ChangeSet capture.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSetBinaryPolicyV3 {
  /// Reject every changed blob detected as binary.
  Reject,
  /// Permit binary blobs within the same per-file and aggregate byte bounds.
  Allow,
}

/// Built-in secret detector selected by immutable capture policy.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSetSecretPatternV3 {
  /// PEM private-key material.
  PemPrivateKey,
  /// AWS access-key identifiers.
  AwsAccessKeyId,
  /// GitHub personal, OAuth, user, server, refresh, or fine-grained tokens.
  GitHubToken,
  /// OpenAI project and legacy API keys.
  OpenAiApiKey,
}

/// Signed fail-closed policy for one trusted ChangeSet capture.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSetCapturePolicyV3 {
  /// Canonically ordered repository-relative prefixes permitted to change.
  /// The single value `.` selects the complete repository tree.
  pub allowed_path_prefixes: Vec<String>,
  /// Canonically ordered repository control paths that remain immutable.
  pub forbidden_control_paths: Vec<String>,
  /// Positive maximum number of changed paths.
  pub max_changed_paths: u32,
  /// Positive maximum bytes in one changed candidate entry.
  pub max_file_bytes: u64,
  /// Positive maximum aggregate bytes across changed candidate entries.
  pub max_total_bytes: u64,
  /// Whether an unchanged workspace may produce a candidate commit.
  pub allow_empty: bool,
  /// Explicit handling of binary changed blobs.
  pub binary_policy: ChangeSetBinaryPolicyV3,
  /// Canonically ordered built-in secret detectors that fail capture closed.
  pub forbidden_secret_patterns: Vec<ChangeSetSecretPatternV3>,
}

impl ChangeSetCaptureV3 {
  /// Validates the bounded canonical commit instruction independently of Git.
  pub fn validate(&self) -> Result<(), String> {
    self.validate_fields(false)
  }

  /// Validates an installed template before the Server freezes its attempt time.
  pub fn validate_template(&self) -> Result<(), String> {
    self.validate_fields(self.commit_style.is_some())
  }

  fn validate_fields(&self, allow_unresolved_time: bool) -> Result<(), String> {
    bounded_capture_author("factory.change_set_capture.author_name", &self.author_name)?;
    bounded_capture_author("factory.change_set_capture.author_email", &self.author_email)?;
    if !self.author_email.contains('@') {
      return Err("ChangeSet capture author email must contain '@'".to_owned());
    }
    if self.committed_at == 0 && !allow_unresolved_time {
      return Err("ChangeSet capture time must be greater than zero".to_owned());
    }
    if self
      .patch_max_bytes
      .is_some_and(|bytes| bytes == 0 || bytes > MAX_CHANGE_SET_PATCH_BYTES)
    {
      return Err(format!(
        "ChangeSet patch byte bound must be between 1 and {MAX_CHANGE_SET_PATCH_BYTES}"
      ));
    }
    self.policy.validate()?;
    if self.retained_paths.len() > MAX_CHANGE_SET_CHANGED_PATHS as usize
      || !self.retained_paths.windows(2).all(|pair| pair[0] < pair[1])
    {
      return Err("retained ChangeSet paths are not uniquely ordered within their bound".to_owned());
    }
    for path in &self.retained_paths {
      validate_retained_path(path)?;
    }
    if let Some(observation) = &self.observation {
      observation.validate()?;
    }
    Ok(())
  }
}

impl ChangeSetCapturePolicyV3 {
  fn validate(&self) -> Result<(), String> {
    if self.allowed_path_prefixes.is_empty() || self.allowed_path_prefixes.len() > MAX_FACTORY_PERMISSION_ENTRIES {
      return Err("ChangeSet allowed path prefix count is outside protocol bounds".to_owned());
    }
    strictly_ordered(
      "factory.change_set_capture.policy.allowed_path_prefixes",
      &self.allowed_path_prefixes,
      |value| value,
    )?;
    strictly_ordered(
      "factory.change_set_capture.policy.forbidden_control_paths",
      &self.forbidden_control_paths,
      |value| value,
    )?;
    if self.forbidden_control_paths.len() > MAX_FACTORY_PERMISSION_ENTRIES {
      return Err("ChangeSet forbidden control path count is outside protocol bounds".to_owned());
    }
    for path in self.allowed_path_prefixes.iter().chain(&self.forbidden_control_paths) {
      portable_repository_path_prefix(path)?;
    }
    if self.max_changed_paths == 0 || self.max_changed_paths > MAX_CHANGE_SET_CHANGED_PATHS {
      return Err(format!(
        "ChangeSet changed path bound must be between 1 and {MAX_CHANGE_SET_CHANGED_PATHS}"
      ));
    }
    if self.max_file_bytes == 0 || self.max_file_bytes > MAX_CHANGE_SET_FILE_BYTES {
      return Err(format!(
        "ChangeSet file byte bound must be between 1 and {MAX_CHANGE_SET_FILE_BYTES}"
      ));
    }
    if self.max_total_bytes < self.max_file_bytes || self.max_total_bytes > MAX_CHANGE_SET_TOTAL_BYTES {
      return Err(format!(
        "ChangeSet total byte bound must be between max_file_bytes and {MAX_CHANGE_SET_TOTAL_BYTES}"
      ));
    }
    if self.forbidden_secret_patterns.is_empty()
      || self.forbidden_secret_patterns.len() > ChangeSetSecretPatternV3::ALL.len()
    {
      return Err("ChangeSet secret pattern selection is outside protocol bounds".to_owned());
    }
    strictly_ordered(
      "factory.change_set_capture.policy.forbidden_secret_patterns",
      &self.forbidden_secret_patterns,
      |value| value,
    )?;
    Ok(())
  }
}

impl ChangeSetSecretPatternV3 {
  /// Complete stable detector vocabulary for the v3 capture contract.
  pub const ALL: [Self; 4] = [
    Self::PemPrivateKey,
    Self::AwsAccessKeyId,
    Self::GitHubToken,
    Self::OpenAiApiKey,
  ];
}

fn validate_retained_path(path: &str) -> Result<(), String> {
  if path == "." {
    return Err("retained ChangeSet paths must name files".to_owned());
  }
  portable_repository_path_prefix(path)
}

fn portable_repository_path_prefix(value: &str) -> Result<(), String> {
  if value == "." {
    return Ok(());
  }
  if value.is_empty()
    || value.len() > MAX_FACTORY_PATH_BYTES
    || value.starts_with('/')
    || value.ends_with('/')
    || value.contains(['\\', ':', '\0'])
    || value.chars().any(char::is_control)
    || value
      .split('/')
      .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
  {
    Err("ChangeSet path prefix must be a canonical repository-relative portable path".to_owned())
  } else {
    Ok(())
  }
}

fn bounded_capture_author(name: &str, value: &str) -> Result<(), String> {
  if value.is_empty()
    || value.len() > MAX_CHANGE_SET_AUTHOR_BYTES
    || value.chars().any(|character| character.is_control())
  {
    return Err(format!(
      "{name} must contain 1 to {MAX_CHANGE_SET_AUTHOR_BYTES} bytes without control characters"
    ));
  }
  Ok(())
}

/// One immutable logical Artifact expected under the protected input root.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtectedInputV3 {
  /// Logical Artifact identity; no storage location or bearer capability.
  pub artifact_id: String,
  /// Exact expected byte count.
  pub size_bytes: u64,
  /// SHA-256 digest of the expected bytes.
  pub sha256: String,
  /// Bounded exact media type without parameters.
  pub media_type: String,
  /// Reserved absolute portable destination inside [`PROTECTED_INPUT_ROOT`].
  pub destination: String,
}

/// Canonically ordered immutable protected inputs for one v3 execution.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ProtectedInputManifestV3 {
  /// Inputs sorted by logical Artifact identity.
  pub inputs: Vec<ProtectedInputV3>,
}

impl ProtectedInputManifestV3 {
  /// Revalidates count, aggregate bytes, digests, media types, and destinations.
  pub fn validate(&self) -> Result<(), String> {
    if self.inputs.is_empty() || self.inputs.len() > MAX_PROTECTED_INPUTS {
      return Err("protected input count is outside protocol bounds".to_owned());
    }
    strictly_ordered("protected inputs", &self.inputs, |input| &input.artifact_id)?;
    let mut total = 0_u64;
    for input in &self.inputs {
      bounded_identity("protected_inputs.artifact_id", &input.artifact_id)?;
      digest("protected_inputs.sha256", &input.sha256)?;
      media_type(&input.media_type)?;
      total = total
        .checked_add(input.size_bytes)
        .ok_or_else(|| "protected input byte total overflowed".to_owned())?;
    }
    if total > MAX_PROTECTED_INPUT_BYTES {
      return Err("protected input bytes exceed the protocol bound".to_owned());
    }
    Self::validate_destinations(self.inputs.iter().map(|input| input.destination.as_str()))
  }

  /// Validates planned mount paths before producing or reading their artifact bytes.
  pub fn validate_destinations<'a>(destinations: impl IntoIterator<Item = &'a str>) -> Result<(), String> {
    let mut paths = std::collections::BTreeSet::new();
    let collision = || "protected input destinations must not collide".to_owned();
    for path in destinations {
      protected_destination(path)?;
      if !paths.insert(path) {
        return Err(collision());
      }
    }
    for path in &paths {
      if path.match_indices('/').any(|(index, _)| paths.contains(&path[..index])) {
        return Err(collision());
      }
    }
    Ok(())
  }

  pub(crate) fn contains(&self, artifact_id: &str) -> bool {
    self.inputs.iter().any(|input| input.artifact_id == artifact_id)
  }
}

/// Trusted managed Octa task selection for a protected v3 execution.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedOctaExecutionV3 {
  /// Optional fixed virtual workspace anchor; absence preserves legacy source
  /// workspace selection. This does not expose the host Job parent directory.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub workspace_root: Option<String>,
  /// Logical protected input containing the server-generated Octafile.
  pub octafile_input: String,
  /// Exact non-empty Octa task names, in execution order.
  pub tasks: Vec<String>,
  /// Single logical secret profile selected for a credentialed configured node.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub credential_profile: Option<String>,
  /// Independent read-only MCP credentials: compiler-owned private variable to
  /// local credential profile. Values are absent from signed execution intent.
  #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
  pub mcp_credentials: std::collections::BTreeMap<String, String>,
  /// Optional protected tool-control contract for tasks that may invoke tools.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub tool_control: Option<FactoryToolControlV3>,
}

/// Strength of protected tool control required by one managed task.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryToolControlModeV3 {
  /// Code-owned deterministic rules decide every in-envelope action.
  Deterministic,
  /// Ambiguous in-envelope actions may use a server-side Decision Signal.
  ToolRisk,
  /// Deterministic tool control with start/status for the admitted verification runner.
  ScopedValidation,
}

/// Maximum physical tool-response bytes produced by one controlled read call.
/// Shared with the controlled-reader dispatcher allocation and channel bound.
pub const MAX_FACTORY_TOOL_RESPONSE_BYTES: u64 = 4 * 1024 * 1024;

/// Explicit signed tool-response allocation, separate from Artifact/report
/// publication. All produced backend response bytes consume the Job total,
/// including repeated proposals and responses withheld after cancellation.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryToolResponseLimitsV3 {
  /// Positive response ceiling for each physical call, at most 4 MiB.
  pub per_call_bytes: u64,
  /// Positive aggregate ceiling across the complete controlled Job scope.
  pub total_bytes: u64,
}

impl FactoryToolResponseLimitsV3 {
  /// Rejects absent capacity, oversized calls and inverted allocations.
  /// Aggregate reservations must use checked arithmetic at the enforcing owner.
  pub fn validate(&self) -> Result<(), String> {
    if self.per_call_bytes == 0
      || self.per_call_bytes > MAX_FACTORY_TOOL_RESPONSE_BYTES
      || self.total_bytes < self.per_call_bytes
    {
      return Err("tool response limits require 1..=4 MiB per call and total bytes at least per-call bytes".to_owned());
    }
    Ok(())
  }
}

/// Exact blocking-hook capability required for one managed tool-using task.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryToolControlV3 {
  /// Plugin whose immutable executable installs the blocking hook.
  pub plugin: String,
  /// Exact semantic capability advertised by the pinned plugin release.
  pub capability: String,
  /// Maximum decision mechanism enabled for this task.
  pub mode: FactoryToolControlModeV3,
  /// Required independently configured physical response allocation.
  pub response_limits: FactoryToolResponseLimitsV3,
}

impl ManagedOctaExecutionV3 {
  /// Exact signed credential selection, with no cross-purpose profile reuse.
  /// The legacy node profile remains independent of each selected MCP profile.
  pub fn credential_profiles(&self) -> Result<std::collections::BTreeSet<&str>, String> {
    let mut profiles = std::collections::BTreeSet::new();
    if let Some(profile) = &self.credential_profile {
      bounded_key("execution.credential_profile", profile)?;
      profiles.insert(profile.as_str());
    }
    if self.mcp_credentials.len() > MAX_FACTORY_PERMISSION_ENTRIES
      || (!self.mcp_credentials.is_empty() && self.credential_profile.is_none())
    {
      return Err("invalid independent MCP credential selection".to_owned());
    }
    for (variable, profile) in &self.mcp_credentials {
      bounded_key("execution.mcp_credentials.profile", profile)?;
      if variable.len() > MAX_FACTORY_WIRE_IDENTITY_BYTES
        || !variable.starts_with("OCTACITY_MCP_")
        || !variable
          .bytes()
          .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
        || !profiles.insert(profile.as_str())
      {
        return Err("invalid independent MCP credential selection".to_owned());
      }
    }
    Ok(profiles)
  }

  pub(crate) fn validate(&self, inputs: &ProtectedInputManifestV3) -> Result<(), String> {
    if self
      .workspace_root
      .as_deref()
      .is_some_and(|root| root != FACTORY_WORKSPACE_ROOT)
    {
      return Err("managed workspace must select the fixed virtual anchor".to_owned());
    }
    bounded_identity("execution.octafile_input", &self.octafile_input)?;
    if !inputs.contains(&self.octafile_input) {
      return Err("managed Octafile is absent from protected inputs".to_owned());
    }
    if self.tasks.is_empty() || self.tasks.len() > MAX_FACTORY_PERMISSION_ENTRIES {
      return Err("managed task count is outside protocol bounds".to_owned());
    }
    let mut seen = std::collections::BTreeSet::new();
    for task in &self.tasks {
      bounded_identity("execution.tasks", task)?;
      if !seen.insert(task) {
        return Err("managed task names must not contain duplicates".to_owned());
      }
    }
    self.credential_profiles()?;
    if let Some(control) = &self.tool_control {
      bounded_key("execution.tool_control.plugin", &control.plugin)?;
      bounded_key("execution.tool_control.capability", &control.capability)?;
      control.response_limits.validate()?;
    }
    Ok(())
  }
}

/// Exact immutable plugin, executable, or tool identity.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryImmutableReferenceV3 {
  /// Provider-neutral logical identity.
  pub identity: String,
  /// Exact immutable version.
  pub version: String,
  /// SHA-256 digest of the immutable implementation.
  pub sha256: String,
}

impl FactoryImmutableReferenceV3 {
  /// Validates the bounded logical identity, exact version, and SHA-256 digest.
  pub fn validate_identity(&self) -> Result<(), String> {
    self.validate("immutable reference")
  }

  pub(crate) fn validate(&self, name: &str) -> Result<(), String> {
    bounded_key(name, &self.identity)?;
    bounded_identity(name, &self.version)?;
    digest(name, &self.sha256)
  }
}

/// One fixed-position argument constraint.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FactoryCommandArgumentV3 {
  /// Require one exact bounded value.
  Exact {
    /// Exact argument bytes.
    value: String,
  },
  /// Allow any one argument at this position up to an explicit UTF-8 byte ceiling.
  Any {
    /// Positive per-argument ceiling included in the aggregate pattern bound.
    max_bytes: u32,
  },
}

/// One allowed executable and fixed-length argument pattern.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryCommandPermissionV3 {
  /// Exact executable identity also present in `executables`.
  pub executable: FactoryImmutableReferenceV3,
  /// Fixed-length argument constraints.
  pub arguments: Vec<FactoryCommandArgumentV3>,
}

impl FactoryCommandPermissionV3 {
  /// Checks concrete arguments against the fixed-length bounded pattern.
  #[must_use]
  pub fn permits_arguments(&self, arguments: &[String]) -> bool {
    let aggregate_bytes = arguments
      .iter()
      .try_fold(0_usize, |total, argument| total.checked_add(argument.len()));
    self.arguments.len() == arguments.len()
      && aggregate_bytes.is_some_and(|bytes| bytes <= MAX_FACTORY_COMMAND_ARGUMENT_BYTES)
      && self
        .arguments
        .iter()
        .zip(arguments)
        .all(|(pattern, argument)| match pattern {
          FactoryCommandArgumentV3::Exact { value } => argument == value,
          FactoryCommandArgumentV3::Any { max_bytes } => {
            usize::try_from(*max_bytes).is_ok_and(|max_bytes| argument.len() <= max_bytes)
          }
        })
  }
}

/// Maximum access for one portable filesystem root.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryMountModeV3 {
  /// Read-only projection.
  ReadOnly,
  /// Read-write projection.
  ReadWrite,
}

/// One portable filesystem permission.
#[derive(Clone, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryMountPermissionV3 {
  /// Canonical absolute portable root.
  pub root: String,
  /// Maximum access granted at that root.
  pub mode: FactoryMountModeV3,
}

/// Independent resource ceilings for one managed execution.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryResourceLimitsV3 {
  /// CPU allocation in millicores.
  pub cpu_millis: u32,
  /// Memory ceiling in bytes.
  pub memory_bytes: u64,
  /// Writable-disk ceiling in bytes.
  pub disk_bytes: u64,
  /// Total process-count ceiling, including the primary process.
  pub process_count: u32,
  /// Elapsed-time ceiling in milliseconds.
  pub elapsed_millis: u64,
}

/// Output kinds and aggregate publication ceilings.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryOutputPermissionsV3 {
  /// Canonically ordered logical output kinds.
  pub kinds: Vec<String>,
  /// Maximum Artifact count.
  pub max_artifact_count: u32,
  /// Maximum aggregate Artifact bytes.
  pub max_artifact_bytes: u64,
  /// Maximum report count.
  pub max_report_count: u32,
  /// Maximum aggregate report bytes.
  pub max_report_bytes: u64,
}

/// Deny-by-default signed Factory execution authority.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryPermissionSetV3 {
  /// Exact permitted task-plugin identities in canonical order.
  pub plugins: Vec<FactoryImmutableReferenceV3>,
  /// Exact permitted executable identities in canonical order.
  pub executables: Vec<FactoryImmutableReferenceV3>,
  /// Exact permitted tool identities in canonical order.
  pub tools: Vec<FactoryImmutableReferenceV3>,
  /// Exact command patterns in canonical order.
  pub commands: Vec<FactoryCommandPermissionV3>,
  /// Maximum descendants of the primary process.
  pub max_descendants: u32,
  /// Non-overlapping portable mounts in canonical order.
  pub mounts: Vec<FactoryMountPermissionV3>,
  /// Exact permitted DNS names or IP addresses in canonical order.
  pub network_hosts: Vec<String>,
  /// Logical secret profiles in canonical order.
  pub secret_profiles: Vec<String>,
  /// Logical workload-identity profiles in canonical order.
  pub workload_identity_profiles: Vec<String>,
  /// Independent resource ceilings.
  pub resources: FactoryResourceLimitsV3,
  /// Bounded output authority.
  pub outputs: FactoryOutputPermissionsV3,
}

impl FactoryPermissionSetV3 {
  /// Revalidates canonical ordering, bounds, and internal references.
  pub fn validate(&self) -> Result<(), String> {
    for (name, references) in [
      ("permissions.plugins", self.plugins.as_slice()),
      ("permissions.executables", self.executables.as_slice()),
      ("permissions.tools", self.tools.as_slice()),
    ] {
      bounded_count(name, references.len())?;
      strictly_ordered(name, references, |reference| &reference.identity)?;
      for reference in references {
        reference.validate(name)?;
      }
    }
    bounded_count("permissions.commands", self.commands.len())?;
    strictly_ordered("permissions.commands", &self.commands, |command| command)?;
    for command in &self.commands {
      if !self.executables.contains(&command.executable) {
        return Err("command executable is absent from the executable allowlist".to_owned());
      }
      if command.arguments.len() > MAX_FACTORY_COMMAND_ARGUMENTS {
        return Err("command argument count exceeds the protocol bound".to_owned());
      }
      let bytes = command.arguments.iter().try_fold(0_usize, |total, argument| {
        let bytes = match argument {
          FactoryCommandArgumentV3::Exact { value } => value.len(),
          // Wildcard bounds apply independently to each argument. The concrete
          // invocation also passes the aggregate ceiling in permits_arguments;
          // adding all wildcard maxima would reject valid mixed patterns.
          FactoryCommandArgumentV3::Any { .. } => 0,
        };
        total.checked_add(bytes)
      });
      if bytes.is_none_or(|bytes| bytes > MAX_FACTORY_COMMAND_ARGUMENT_BYTES) {
        return Err("command argument bytes exceed the protocol bound".to_owned());
      }
      for argument in &command.arguments {
        match argument {
          FactoryCommandArgumentV3::Exact { value } => {
            bounded_text(
              "permissions.commands.arguments",
              value,
              MAX_FACTORY_COMMAND_ARGUMENT_BYTES,
            )?;
          }
          FactoryCommandArgumentV3::Any { max_bytes }
            if *max_bytes == 0
              || usize::try_from(*max_bytes).is_err()
              || usize::try_from(*max_bytes).is_ok_and(|value| value > MAX_FACTORY_COMMAND_ARGUMENT_BYTES) =>
          {
            return Err("wildcard command argument bound is outside the protocol limit".to_owned());
          }
          FactoryCommandArgumentV3::Any { .. } => {}
        }
      }
    }
    if self.resources.cpu_millis == 0
      || self.resources.memory_bytes == 0
      || self.resources.disk_bytes == 0
      || self.resources.process_count == 0
      || self.resources.elapsed_millis == 0
    {
      return Err("managed execution requires positive Factory resource ceilings".to_owned());
    }
    if self.max_descendants >= self.resources.process_count {
      return Err("descendant ceiling must leave capacity for the primary process".to_owned());
    }
    bounded_count("permissions.mounts", self.mounts.len())?;
    strictly_ordered("permissions.mounts", &self.mounts, |mount| &mount.root)?;
    for mount in &self.mounts {
      portable_absolute_path("permissions.mounts.root", &mount.root)?;
    }
    for (index, mount) in self.mounts.iter().enumerate() {
      if self
        .mounts
        .iter()
        .skip(index + 1)
        .any(|other| path_contains(&mount.root, &other.root) || path_contains(&other.root, &mount.root))
      {
        return Err("permission mount roots must not overlap".to_owned());
      }
    }
    validate_hosts(&self.network_hosts)?;
    validate_keys("permissions.secret_profiles", &self.secret_profiles)?;
    validate_keys(
      "permissions.workload_identity_profiles",
      &self.workload_identity_profiles,
    )?;
    self.outputs.validate()
  }
}

impl FactoryOutputPermissionsV3 {
  fn validate(&self) -> Result<(), String> {
    validate_keys("permissions.outputs.kinds", &self.kinds)?;
    if (self.max_artifact_count == 0) != (self.max_artifact_bytes == 0)
      || (self.max_report_count == 0) != (self.max_report_bytes == 0)
    {
      return Err("Factory output counts and bytes must be enabled together".to_owned());
    }
    let enabled = self.max_artifact_count > 0 || self.max_report_count > 0;
    if enabled != !self.kinds.is_empty() {
      return Err("Factory output kinds must be present exactly when outputs are enabled".to_owned());
    }
    Ok(())
  }
}

/// Provider-neutral enforcement vocabulary required by JobSpec v3.
#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryEnforcementCapabilityV3 {
  /// Exact plugin identity validation.
  PluginIdentity,
  /// Exact executable identity validation.
  ExecutableIdentity,
  /// Exact tool identity validation.
  ToolIdentity,
  /// Command and fixed-position argument enforcement.
  CommandArguments,
  /// Descendant-process control.
  DescendantProcesses,
  /// Portable filesystem boundary enforcement.
  FilesystemPaths,
  /// Read-only/read-write mount enforcement.
  MountModes,
  /// Exact network-host allowlisting.
  NetworkHosts,
  /// Secret-profile scoping.
  SecretProfiles,
  /// Workload-identity profile scoping.
  WorkloadIdentityProfiles,
  /// CPU enforcement.
  Cpu,
  /// Memory enforcement.
  Memory,
  /// Writable-disk enforcement.
  Disk,
  /// Process-count enforcement.
  ProcessCount,
  /// Elapsed-time enforcement.
  ElapsedTime,
  /// Output kind and quota enforcement.
  Outputs,
  /// Size, digest, and media verification for protected inputs.
  ProtectedInputIntegrity,
  /// Read-only protected-input publication.
  ReadOnlyProtectedInputs,
  /// Separate protected-input, source, scratch, and output roots.
  WorkspaceSeparation,
  /// Server-owned Octafile and task selection.
  ManagedOctaExecution,
  /// Exact selected path/line visibility, never an unrestricted checkout mount.
  SourceVisibilityV1,
  /// Trusted capture supports the signed `conventional_v1` commit message style.
  ChangeSetCommitStyleV1,
  /// Trusted capture supports the signed `conventional_v2` commit message style.
  ChangeSetCommitStyleV2,
  /// The Agent can restore a verified candidate tree onto the original Work revision for recapture.
  ChangeSetCaptureOnWorkBase,
  /// Trusted capture observes retained public files in the exact new candidate tree.
  ChangeSetRetainedDeliverables,
}

impl FactoryEnforcementCapabilityV3 {
  /// Ordered baseline enforcement for every v3 Job.
  pub const ALL: [Self; 20] = [
    Self::PluginIdentity,
    Self::ExecutableIdentity,
    Self::ToolIdentity,
    Self::CommandArguments,
    Self::DescendantProcesses,
    Self::FilesystemPaths,
    Self::MountModes,
    Self::NetworkHosts,
    Self::SecretProfiles,
    Self::WorkloadIdentityProfiles,
    Self::Cpu,
    Self::Memory,
    Self::Disk,
    Self::ProcessCount,
    Self::ElapsedTime,
    Self::Outputs,
    Self::ProtectedInputIntegrity,
    Self::ReadOnlyProtectedInputs,
    Self::WorkspaceSeparation,
    Self::ManagedOctaExecution,
  ];
}

pub(crate) fn validate_factory_execution(
  runtime: &RuntimeSpecV2,
  outputs: &OutputLimits,
  execution: &ManagedOctaExecutionV3,
  factory: Option<&FactoryCausalityV3>,
  permissions: &FactoryPermissionSetV3,
  required: &[FactoryEnforcementCapabilityV3],
) -> Result<(), String> {
  if runtime.target.mode == ExecutionMode::Host {
    return Err("JobSpec v3 requires an isolation or virtualization boundary".to_owned());
  }
  let scoped = factory.and_then(|value| value.source_scope.as_ref());
  let mut expected = FactoryEnforcementCapabilityV3::ALL.to_vec();
  expected.extend(factory.into_iter().flat_map(FactoryCausalityV3::enforcement_extensions));
  if required != expected {
    return Err("JobSpec v3 requires the complete ordered enforcement vocabulary".to_owned());
  }
  if required.contains(&FactoryEnforcementCapabilityV3::ChangeSetCommitStyleV2) && execution.workspace_root.is_none() {
    return Err("conventional_v2 ChangeSet capture requires execution.workspace_root".to_owned());
  }
  let source_mode = permissions
    .mounts
    .iter()
    .find(|mount| mount.root == FACTORY_SOURCE_ROOT)
    .map(|mount| mount.mode);
  if let Some(scope) = scoped {
    if factory
      .and_then(|factory| factory.source_write_paths.as_ref())
      .is_some_and(|paths| {
        paths.iter().any(|path| {
          !scope.selections.iter().any(|selected| {
            selected.lines.is_none()
              && (path == &selected.path
                || path
                  .strip_prefix(&selected.path)
                  .is_some_and(|tail| tail.starts_with('/')))
          })
        })
      })
    {
      return Err("source write overlays exceed selected visibility".to_owned());
    }
    if source_mode.is_none()
      || source_mode == Some(FactoryMountModeV3::ReadWrite)
        && scope.selections.iter().any(|selected| selected.lines.is_some())
    {
      return Err("selected source requires a mount and line views are read-only".to_owned());
    }
  }
  if factory.is_some_and(|factory| {
    factory.change_set_capture.is_some()
      || factory.source_write_paths.is_some()
      || factory.change_set_materialization.is_some()
  }) && source_mode.is_none()
  {
    return Err("source operations require explicit source mount authority".to_owned());
  }
  if factory.is_some_and(|factory| factory.change_set_capture.is_some() || factory.source_write_paths.is_some())
    && source_mode != Some(FactoryMountModeV3::ReadWrite)
  {
    return Err("ChangeSet capture and writable source roots require explicit source write authority".to_owned());
  }
  let mut required_mounts = vec![
    FactoryMountPermissionV3 {
      root: PROTECTED_INPUT_ROOT.to_owned(),
      mode: FactoryMountModeV3::ReadOnly,
    },
    FactoryMountPermissionV3 {
      root: FACTORY_OUTPUT_ROOT.to_owned(),
      mode: FactoryMountModeV3::ReadWrite,
    },
    FactoryMountPermissionV3 {
      root: FACTORY_SCRATCH_ROOT.to_owned(),
      mode: FactoryMountModeV3::ReadWrite,
    },
  ];
  if let Some(mode) = source_mode {
    required_mounts.push(FactoryMountPermissionV3 {
      root: FACTORY_SOURCE_ROOT.to_owned(),
      mode,
    });
  }
  if permissions.mounts.as_slice() != required_mounts.as_slice() {
    return Err("Factory permissions must exactly authorize the protected/source/scratch/output layout".to_owned());
  }
  let resources = permissions.resources;
  if resources.cpu_millis > runtime.cpu_millis
    || resources.memory_bytes > runtime.memory_bytes
    || resources.disk_bytes > runtime.writable_disk_bytes
    || resources.elapsed_millis > runtime.timeout_seconds.saturating_mul(1_000)
  {
    return Err("Factory permission resources exceed signed runtime limits".to_owned());
  }
  match &runtime.network {
    NetworkPolicy::Unrestricted => return Err("JobSpec v3 does not permit unrestricted network access".to_owned()),
    NetworkPolicy::Disabled if !permissions.network_hosts.is_empty() => {
      return Err("disabled runtime network cannot grant Factory hosts".to_owned());
    }
    NetworkPolicy::Restricted { allowed_hosts } if allowed_hosts != &permissions.network_hosts => {
      return Err("Factory runtime and permission network allowlists must match exactly".to_owned());
    }
    NetworkPolicy::Disabled | NetworkPolicy::Restricted { .. } => {}
  }
  if runtime
    .workload_identity_profile
    .as_ref()
    .is_some_and(|profile| !permissions.workload_identity_profiles.contains(profile))
  {
    return Err("runtime workload identity is absent from Factory permissions".to_owned());
  }
  if execution.credential_profiles()?.into_iter().collect::<Vec<_>>()
    != permissions
      .secret_profiles
      .iter()
      .map(String::as_str)
      .collect::<Vec<_>>()
  {
    return Err("managed execution must select exactly its node-scoped Factory credential profiles".to_owned());
  }
  let permitted = &permissions.outputs;
  if permitted.max_artifact_count > outputs.artifact_count
    || permitted.max_artifact_bytes > outputs.artifact_bytes
    || permitted.max_report_count > outputs.report_count
    || permitted.max_report_bytes > outputs.report_bytes
  {
    return Err("Factory output permissions exceed signed output limits".to_owned());
  }
  Ok(())
}

pub(crate) fn validate_factory_toolchain(
  octa: &OctaSpec,
  execution: &ManagedOctaExecutionV3,
  permissions: &FactoryPermissionSetV3,
) -> Result<(), String> {
  if octa.plugin_digests.len() != permissions.plugins.len()
    || octa.plugin_digests.iter().any(|(identity, digest)| {
      !permissions
        .plugins
        .iter()
        .any(|plugin| plugin.identity == *identity && plugin.sha256 == *digest)
    })
  {
    return Err("Factory plugin permissions do not match the signed Octa plugin set".to_owned());
  }
  match (&execution.tool_control, permissions.tools.is_empty()) {
    (None, true) => {}
    (Some(control), false)
      if permissions
        .plugins
        .iter()
        .any(|plugin| plugin.identity == control.plugin) => {}
    (None, false) => return Err("Factory tool authority requires blocking tool control".to_owned()),
    (Some(_), true) => return Err("Factory tool control is present without tool authority".to_owned()),
    (Some(_), false) => return Err("Factory tool-control plugin is absent from signed permissions".to_owned()),
  }
  Ok(())
}

fn bounded_count(name: &str, count: usize) -> Result<(), String> {
  if count > MAX_FACTORY_PERMISSION_ENTRIES {
    Err(format!("{name} exceeds the protocol entry bound"))
  } else {
    Ok(())
  }
}

fn bounded_identity(name: &str, value: &str) -> Result<(), String> {
  bounded_text(name, value, MAX_FACTORY_WIRE_IDENTITY_BYTES)
}

fn bounded_text(name: &str, value: &str, maximum: usize) -> Result<(), String> {
  if value.is_empty() || value.len() > maximum || value.trim() != value || value.chars().any(char::is_control) {
    Err(format!("{name} is empty, oversized, or diagnostic-unsafe"))
  } else {
    Ok(())
  }
}

pub(crate) fn bounded_key(name: &str, value: &str) -> Result<(), String> {
  bounded_identity(name, value)?;
  let mut bytes = value.bytes();
  if !bytes
    .next()
    .is_some_and(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
    || !bytes.all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'.' | b'_' | b'-'))
  {
    return Err(format!("{name} is not a canonical Factory key"));
  }
  Ok(())
}

fn validate_keys(name: &str, values: &[String]) -> Result<(), String> {
  bounded_count(name, values.len())?;
  strictly_ordered(name, values, |value| value)?;
  for value in values {
    bounded_key(name, value)?;
  }
  Ok(())
}

fn validate_hosts(hosts: &[String]) -> Result<(), String> {
  bounded_count("permissions.network_hosts", hosts.len())?;
  strictly_ordered("permissions.network_hosts", hosts, |host| host)?;
  for host in hosts {
    validate_host("permissions.network_hosts", host)?;
  }
  Ok(())
}

fn valid_dns_label(label: &str) -> bool {
  !label.is_empty()
    && label.len() <= 63
    && label
      .bytes()
      .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    && label.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric)
    && label.as_bytes().last().is_some_and(u8::is_ascii_alphanumeric)
}

fn digest(name: &str, value: &str) -> Result<(), String> {
  if value.len() == 64
    && value
      .bytes()
      .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
  {
    Ok(())
  } else {
    Err(format!("{name} must be a lowercase SHA-256 digest"))
  }
}

pub(crate) fn validate_host(name: &str, value: &str) -> Result<(), String> {
  let canonical_ip = value
    .parse::<IpAddr>()
    .is_ok_and(|address| address.to_string() == value);
  let canonical_dns = value.len() <= 253 && value.split('.').all(valid_dns_label);
  if !canonical_ip && !canonical_dns {
    Err(format!("{name} is not a canonical DNS name or IP address"))
  } else {
    Ok(())
  }
}

pub(crate) fn portable_absolute_path(name: &str, value: &str) -> Result<(), String> {
  if value.is_empty()
    || value.len() > MAX_FACTORY_PATH_BYTES
    || !value.starts_with('/')
    || (value.len() > 1 && value.ends_with('/'))
    || value.contains('\\')
    || value.contains(':')
    || value.chars().any(char::is_control)
    || value
      .split('/')
      .skip(1)
      .any(|segment| segment.is_empty() || matches!(segment, "." | ".."))
  {
    Err(format!("{name} must be a canonical absolute portable path"))
  } else {
    Ok(())
  }
}

fn protected_destination(value: &str) -> Result<(), String> {
  portable_absolute_path("protected_inputs.destination", value)?;
  if value == PROTECTED_INPUT_ROOT || !path_contains(PROTECTED_INPUT_ROOT, value) {
    return Err("protected input destination is outside the reserved root".to_owned());
  }
  Ok(())
}

pub(crate) fn path_contains(root: &str, candidate: &str) -> bool {
  candidate == root
    || candidate
      .strip_prefix(root)
      .is_some_and(|suffix| suffix.starts_with('/'))
}

fn media_type(value: &str) -> Result<(), String> {
  if value.len() > 127 || value.bytes().any(|byte| !byte.is_ascii() || byte.is_ascii_control()) {
    return Err("protected input media type is invalid".to_owned());
  }
  let Some((kind, subtype)) = value.split_once('/') else {
    return Err("protected input media type is invalid".to_owned());
  };
  if subtype.contains('/') || !media_token(kind) || !media_token(subtype) {
    return Err("protected input media type is invalid".to_owned());
  }
  Ok(())
}

fn media_token(value: &str) -> bool {
  !value.is_empty()
    && value.bytes().all(|byte| {
      byte.is_ascii_lowercase()
        || byte.is_ascii_digit()
        || matches!(byte, b'!' | b'#' | b'$' | b'&' | b'^' | b'_' | b'.' | b'+' | b'-')
    })
}

fn strictly_ordered<T, K: Ord + ?Sized>(name: &str, values: &[T], key: impl Fn(&T) -> &K) -> Result<(), String> {
  if values.windows(2).any(|pair| key(&pair[0]) >= key(&pair[1])) {
    Err(format!("{name} must be canonically ordered without duplicates"))
  } else {
    Ok(())
  }
}
