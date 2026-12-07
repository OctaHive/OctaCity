//! Retained review material roles, separate from Artifact authorization and paging.
use octacity_protocol::{CHANGE_SET_BUNDLE_OUTPUT, CHANGE_SET_MANIFEST_OUTPUT, CHANGE_SET_PATCH_OUTPUT};
use octacity_server_factory::{
  EvidenceOutputKind, FactoryArtifactReference, FactoryDigest, FactoryError, FlowBuildProvenance, FlowNodeKind,
  FlowNodeRecord, FlowOutcomeKind, FlowVerifiedBuildOutput,
};
use octacity_server_store::FactoryRunSnapshot;
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct CapturedCandidateMaterials<'a> {
  pub bundle: &'a FlowVerifiedBuildOutput,
  pub patch: Option<&'a FlowVerifiedBuildOutput>,
}

/// Identifies outputs of a verified candidate producer. A consumer's candidate
/// context or an output MIME type does not establish capture provenance.
pub(crate) fn captured_candidate_materials<'a>(
  record: &FlowNodeRecord,
  provenance: &'a FlowBuildProvenance,
) -> Option<CapturedCandidateMaterials<'a>> {
  record.discovery()?.published_candidate()?;
  let output = |name: &str| {
    provenance
      .outputs()
      .iter()
      .find(|part| part.name.as_str() == name && part.output_kind == EvidenceOutputKind::Artifact)
  };
  let manifest = output(CHANGE_SET_MANIFEST_OUTPUT)?;
  let bundle = output(CHANGE_SET_BUNDLE_OUTPUT).filter(|part| part.producer == manifest.producer)?;
  let patch = output(CHANGE_SET_PATCH_OUTPUT).filter(|part| part.producer == manifest.producer);
  Some(CapturedCandidateMaterials { bundle, patch })
}

#[derive(Deserialize)]
struct ApprovedSpecification {
  manifest: FactoryArtifactReference,
  bundle: FactoryArtifactReference,
}

/// Resolves approval ancestry only for exact artifact references on this page.
pub(crate) fn specification_approvals<'a>(
  snapshot: &FactoryRunSnapshot,
  page: impl Iterator<Item = &'a FactoryArtifactReference>,
) -> Result<BTreeMap<FactoryArtifactReference, BTreeSet<FactoryDigest>>, FactoryError> {
  let mut approvals: BTreeMap<_, BTreeSet<_>> = page.cloned().map(|artifact| (artifact, BTreeSet::new())).collect();
  if approvals.is_empty() {
    return Ok(approvals);
  }
  for record in &snapshot.flow.data.records {
    let payload = record.payload();
    if payload.schema().identity().as_str() != "factory.ticket-delivery.specification-result"
      || payload.schema().version().as_str() != "v1"
      || record.input().node().as_str() != "specification_accepted"
      || record.outcome().as_str() != "accepted"
    {
      continue;
    }
    let node = snapshot
      .admitted_flow
      .closure()
      .definition(record.input().definition())
      .and_then(|definition| definition.node(record.input().node()));
    if !node.is_some_and(|node| {
      node.kind() == FlowNodeKind::DeterministicGate
        && node
          .outcome(record.outcome())
          .is_some_and(|outcome| outcome.kind() == FlowOutcomeKind::Success && outcome.schema() == payload.schema())
    }) {
      continue;
    }
    let Ok(specification) = ApprovedSpecification::deserialize(payload.value()) else {
      continue;
    };
    let artifacts = [specification.manifest, specification.bundle];
    if artifacts.iter().any(|artifact| approvals.contains_key(artifact)) {
      let digest = record.digest()?;
      for artifact in artifacts {
        if let Some(approvals) = approvals.get_mut(&artifact) {
          approvals.insert(digest);
        }
      }
    }
  }
  Ok(approvals)
}
