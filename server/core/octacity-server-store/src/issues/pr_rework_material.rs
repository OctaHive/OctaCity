//! Private verifier inputs traced from the original trusted publication.
use crate::{FactoryRunSnapshot, StoreError};
use octacity_server_factory::{
  FactoryArtifactReference, FactoryDigest, FactoryKey, FlowDataMapping, FlowDataSchema, FlowNodeRecord,
  FlowValueSchema, ValidationFacts,
};
use serde::{Deserialize, Serialize};

/// References needed to repeat verification on a different commit of the same repository.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct PrReworkMaterial {
  /// Historical accepted Delivery summary used by Coder.
  pub accepted: serde_json::Value,
  /// Private protected inventory, selected only by the verifier.
  pub inventory: FactoryArtifactReference,
  /// Required coverage of the original protected test contract.
  pub classes: Vec<FactoryKey>,
  /// Immutable requirements accepted by the original protected test author.
  pub accepted_contract: FactoryDigest,
  /// Original capture proof used to carry forward public deliverables.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub retained_manifest: Option<FactoryArtifactReference>,
  /// Original successful publication's exact validation record.
  pub verification: FactoryDigest,
}

impl PrReworkMaterial {
  /// Projects material to the exact admitted schema, including early v2 without a capture reference.
  /// Admission and historical verification must use the same projection.
  #[must_use]
  pub fn for_schema(mut self, schema: &FlowDataSchema) -> Self {
    let declares_reference = matches!(schema.shape(), FlowValueSchema::Object { fields } if fields.iter()
      .find(|(name, _)| name.as_str() == "material")
      .is_some_and(|(_, field)| matches!(field.value(), FlowValueSchema::Object { fields }
        if fields.keys().any(|name| name.as_str() == "retained_manifest"))));
    if !declares_reference {
      self.retained_manifest = None;
    }
    self
  }

  /// Follows the original publication's exact input sources, including after correction cycles.
  /// A newer validation or an unrelated inventory is never substituted.
  pub fn from_publication(
    origin: &FactoryRunSnapshot,
    receipt: FactoryDigest,
  ) -> Result<Option<(Self, &FlowNodeRecord)>, StoreError> {
    let Some((_, publication)) = origin.resolved_terminal_result()? else {
      return Ok(None);
    };
    let Some(candidate) = publication.discovery().and_then(|facts| facts.published_candidate()) else {
      return Ok(None);
    };
    if publication.payload().value().get("receipt") != Some(&serde_json::json!(receipt)) {
      return Ok(None);
    }
    Ok(selected_verifier(origin, publication, candidate))
  }
}

fn selected_verifier<'a>(
  origin: &'a FactoryRunSnapshot,
  publication: &'a FlowNodeRecord,
  candidate: &octacity_server_factory::CandidateSubject,
) -> Option<(PrReworkMaterial, &'a FlowNodeRecord)> {
  let definition = origin
    .admitted_flow
    .closure()
    .definition(publication.input().definition())?;
  let action = definition.node(publication.input().node())?.action()?;
  let mapping = FlowDataMapping::deserialize(action.parameters().get("valid_until")?).ok()?;
  let source = origin.selected_record_source_for_mapping(definition, publication.input(), &mapping)?;
  let record = source.record;
  let facts = ValidationFacts::from_record(record, ValidationFacts::output_from_expiry_path(&source.path)?)?;
  let input = record.input().payload().value();
  let inventory = FactoryArtifactReference::deserialize(input.get("protected_inventory")?).ok()?;
  if facts.protected_inventory != inventory
    || !facts.accepts(
      candidate,
      record.primary_build_output()?.artifact.content_digest(),
      record.input().digest().ok()?,
    )
  {
    return None;
  }
  Some((
    PrReworkMaterial {
      accepted: input.get("summary")?.clone(),
      inventory,
      classes: Vec::deserialize(input.get("classes")?).ok()?,
      accepted_contract: FactoryDigest::deserialize(input.get("accepted_contract")?).ok()?,
      retained_manifest: retained_manifest(publication.input(), action.parameters()),
      verification: record.digest().ok()?,
    },
    record,
  ))
}

fn retained_manifest(
  input: &octacity_server_factory::FlowNodeInput,
  parameters: &serde_json::Value,
) -> Option<FactoryArtifactReference> {
  let alias = parameters.get("manifest")?.as_str()?;
  let entry = input
    .context()?
    .entries()
    .iter()
    .find(|entry| entry.logical_identity().as_str() == alias)?;
  match entry.source() {
    octacity_server_factory::FactoryContextReference::Artifact(reference) => Some(reference.clone()),
    _ => None,
  }
}
