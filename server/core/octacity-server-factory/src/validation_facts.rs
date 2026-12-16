//! Typed evidence emitted by the selected protected verifier.

use crate::{CandidateSubject, FactoryArtifactReference, FactoryDigest, FactoryKey, FlowNodeRecord};
use octacity_server_domain::Timestamp;
use serde::Deserialize;

/// Bounded facts bound to one exact protected validation report.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationFacts {
  /// The verifier accepted the complete pinned check plan.
  pub accepted: bool,
  /// Exact verifier input.
  pub input_digest: FactoryDigest,
  /// Exact verification report bytes.
  pub report_digest: FactoryDigest,
  /// Exact verified commit.
  pub candidate_revision: octacity_server_domain::ImmutableRevision,
  /// Exact trusted capture identity.
  pub candidate_digest: FactoryDigest,
  /// Immutable private test inventory.
  pub protected_inventory: FactoryArtifactReference,
  /// Coverage required by the accepted contract.
  pub covered_classes: Vec<FactoryKey>,
  /// Publication deadline reported by the verifier.
  pub fresh_until: Timestamp,
}

impl ValidationFacts {
  /// Extracts the selected report output name from a Flow metadata projection.
  pub fn output_from_expiry_path(path: &str) -> Option<&str> {
    path
      .strip_prefix("/build/outputs/")?
      .strip_suffix("/data/payload/value/fresh_until")
  }

  /// Decodes the selected output from the trusted retained Build.
  pub fn from_record(record: &FlowNodeRecord, output: &str) -> Option<Self> {
    let data = record
      .build_provenance()?
      .outputs()
      .iter()
      .find(|evidence| evidence.name.as_str() == output)?
      .data
      .as_ref()?;
    Self::deserialize(data.payload().value()).ok()
  }

  /// Confirms acceptance of the exact candidate and retained report.
  pub fn accepts(
    &self,
    candidate: &CandidateSubject,
    report_digest: FactoryDigest,
    input_digest: FactoryDigest,
  ) -> bool {
    self.accepted
      && self.input_digest == input_digest
      && self.report_digest == report_digest
      && self.candidate_revision == *candidate.candidate_revision()
      && self.candidate_digest == candidate.changeset_digest()
  }
}
