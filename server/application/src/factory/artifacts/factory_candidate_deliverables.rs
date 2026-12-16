//! Trusted repository deliverables over exact capture bytes, without Flow names.
use super::factory_node_capture::verify_factory_node_change_set_manifest;
use crate::{FactoryChangeSetError, FactoryNodeBuildOutputs};
use octacity_protocol::CapturedChangeSetManifestV1;
use octacity_server_domain::Timestamp;
use octacity_server_factory::{
  CandidateDeliverableContract, CandidateFileObservation, ChangeSet, FactoryArtifactReference, FactoryRepositoryPath,
  FlowBuildExecution, FlowBuildIntent, ImmutableReference, ProtectedTestBundle,
};

/// Checked public deliverables for one exact candidate, retained independently of model results.
/// Only trusted capture verification can construct this value. Private tests are
/// inspected later inside validation; this object conveys no protected Artifact grant.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedFactoryCandidateDeliverables {
  candidate: ChangeSet,
  manifest: FactoryArtifactReference,
  contract: CandidateDeliverableContract,
  files: CandidateFileIndices,
  changes: Vec<CandidateFileObservation>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
struct CandidateFileIndices {
  cumulative: Vec<CandidateFileObservation>,
  retained: Vec<CandidateFileObservation>,
}

impl VerifiedFactoryCandidateDeliverables {
  /// Returns the exact accepted Work, input and policy contract.
  #[must_use]
  pub const fn contract(&self) -> &CandidateDeliverableContract {
    &self.contract
  }
  /// Rejects protected source copied to any candidate path, including permitted public paths.
  /// The caller supplies only the already qualified bundle explicitly selected by validation.
  pub fn verify_protected(&self, tests: &ProtectedTestBundle) -> Result<(), crate::ApplicationError> {
    self.verify_selected_protected(tests, self.candidate.subject().exact())
  }

  pub(crate) fn verify_selected_protected(
    &self,
    tests: &ProtectedTestBundle,
    test_subject: &octacity_server_factory::ExactSubject,
  ) -> Result<(), crate::ApplicationError> {
    if self.contract.accepted_contract() != tests.plan().accepted_contract()
      || test_subject
        != tests
          .plan()
          .subject()
          .exact()
          .map_err(|_| crate::ApplicationError::invalid())?
    {
      return Err(crate::ApplicationError::invalid());
    }
    self
      .contract()
      .verify_candidate_with_retained(
        &self.changes,
        &self.files.cumulative,
        &self.files.retained,
        &tests
          .files()
          .iter()
          .map(|file| file.artifact.content_digest())
          .collect::<Vec<_>>(),
      )
      .map_err(|_| crate::ApplicationError::invalid())
  }
  pub(crate) fn verify_selection(
    &self,
    intent: &FlowBuildIntent,
    candidate: &ChangeSet,
    manifest: &octacity_server_artifacts::ArtifactRecord,
  ) -> Result<(), crate::ApplicationError> {
    let invalid = crate::ApplicationError::invalid;
    let expected = intent
      .profile()
      .capture_deliverables
      .as_ref()
      .ok_or_else(invalid)?
      .freeze(intent.input())
      .map_err(|_| invalid())?;
    if &self.candidate != candidate
      || self.manifest.artifact_id() != manifest.identity().artifact_id
      || self.manifest.content_digest().as_bytes() != manifest.identity().digest.as_bytes()
      || self.manifest.encoded_size() != manifest.identity().size_bytes
      || self.contract.accepted_contract() != expected.accepted_contract()
      || self.contract.policy() != expected.policy()
    {
      return Err(invalid());
    }
    Ok(())
  }
}
/// Qualifies mandatory public changes from actual trusted-capture output bytes.
/// Artifact/producer provenance, exact execution, capture identity and scope are
/// checked before the deliverable proof is available to a validator.
pub fn verify_factory_node_candidate_deliverables(
  intent: &FlowBuildIntent,
  execution: &FlowBuildExecution,
  outputs: &FactoryNodeBuildOutputs,
  capture_tool: &ImmutableReference,
  at: Timestamp,
) -> Result<VerifiedFactoryCandidateDeliverables, FactoryChangeSetError> {
  verify_factory_node_change_set_manifest(intent, execution, outputs, capture_tool, at)?
    .deliverables
    .ok_or(FactoryChangeSetError::InvalidEvidence)
}

pub(crate) fn candidate_files(
  paths: &[octacity_protocol::CapturedChangeSetPathV1],
) -> Result<Vec<CandidateFileObservation>, FactoryChangeSetError> {
  let invalid = || FactoryChangeSetError::InvalidEvidence;
  paths
    .iter()
    .map(|file| {
      Ok(CandidateFileObservation {
        path: FactoryRepositoryPath::new(&file.path).map_err(|_| invalid())?,
        content_digest: if file.status == "D" {
          None
        } else {
          Some(
            file
              .content_sha256
              .as_ref()
              .ok_or_else(invalid)?
              .parse()
              .map_err(|_| invalid())?,
          )
        },
      })
    })
    .collect()
}
pub(super) fn qualify_deliverables(
  intent: &FlowBuildIntent,
  manifest: &CapturedChangeSetManifestV1,
  candidate: &ChangeSet,
  manifest_reference: FactoryArtifactReference,
) -> Result<Option<VerifiedFactoryCandidateDeliverables>, FactoryChangeSetError> {
  let Some(binding) = &intent.profile().capture_deliverables else {
    return Ok(None);
  };
  let contract = binding
    .freeze(intent.input())
    .map_err(|_| FactoryChangeSetError::InvalidEvidence)?;
  let files = cumulative_files(intent, manifest)?;
  let changes = candidate_files(&manifest.changed_paths)?;
  contract
    .verify_candidate_with_retained(&changes, &files.cumulative, &files.retained, &[])
    .map_err(|_| FactoryChangeSetError::InvalidEvidence)?;
  Ok(Some(VerifiedFactoryCandidateDeliverables {
    candidate: candidate.clone(),
    manifest: manifest_reference,
    contract,
    files,
    changes,
  }))
}

fn cumulative_files(
  intent: &FlowBuildIntent,
  manifest: &CapturedChangeSetManifestV1,
) -> Result<CandidateFileIndices, FactoryChangeSetError> {
  let changes = manifest
    .cumulative_changes
    .as_ref()
    .ok_or(FactoryChangeSetError::InvalidEvidence)?;
  if changes.base_revision
    != intent
      .input()
      .exact_resource()
      .map_err(|_| FactoryChangeSetError::InvalidEvidence)?
      .base_revision()
      .as_str()
  {
    return Err(FactoryChangeSetError::InvalidEvidence);
  }
  let paths = intent
    .input()
    .context()
    .ok_or(FactoryChangeSetError::InvalidEvidence)?
    .retained_deliverable_paths();
  if !manifest
    .retained_files
    .keys()
    .map(String::as_str)
    .eq(paths.iter().map(FactoryRepositoryPath::as_str))
  {
    return Err(FactoryChangeSetError::InvalidEvidence);
  }
  let mut cumulative = candidate_files(&changes.changed_paths)?;
  let mut retained = Vec::new();
  for (path, digest) in paths.iter().zip(manifest.retained_files.values()) {
    for index in [&manifest.changed_paths, &changes.changed_paths] {
      if let Ok(position) = index.binary_search_by(|row| row.path.as_str().cmp(path.as_str())) {
        let row = &index[position];
        let regular_digest = match row.new_mode.as_str() {
          "100644" | "100755" => row.content_sha256.as_ref(),
          _ => None,
        };
        if regular_digest != digest.as_ref() {
          return Err(FactoryChangeSetError::InvalidEvidence);
        }
      }
    }
    let content_digest = digest
      .as_deref()
      .map(str::parse)
      .transpose()
      .map_err(|_| FactoryChangeSetError::InvalidEvidence)?;
    match cumulative.binary_search_by(|file| file.path.cmp(path)) {
      Ok(index) => cumulative[index].content_digest = content_digest,
      Err(_) if content_digest.is_some() => retained.push(CandidateFileObservation {
        path: path.clone(),
        content_digest,
      }),
      Err(_) => (),
    }
  }
  Ok(CandidateFileIndices { cumulative, retained })
}
