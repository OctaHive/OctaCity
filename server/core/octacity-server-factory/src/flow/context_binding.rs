use crate::{
  ContextSourceKind, FactoryArtifactReference, FactoryContextReference, FactoryError, FactoryKey, FlowDataMapping,
  FlowNodeInput, FlowPayload, MAX_CONTEXT_MANIFEST_ENTRIES, MAX_FLOW_INPUT_BINDING_BYTES,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// One required immutable source in a node's closed context contract.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowContextSelection {
  /// RFC 6901 pointer whose presence requires this source. Absent guards omit
  /// the selection; present but invalid source values still reject the input.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub when_present: Option<String>,
  /// Declared semantic category, independent of node names.
  pub source_kind: ContextSourceKind,
  /// Explicit mapping from frozen input to an exact context reference.
  pub source: FlowDataMapping,
}

/// Input-independent metadata for one declared Context dependency.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FlowContextSourceObservation {
  /// Unguarded selections (including the root pointer) always contribute to readiness.
  pub required: bool,
  /// A literal exact reference, when the declaration does not require Work input.
  pub source: Option<FactoryContextReference>,
}

/// Closed context selection for any configured node; control edges grant no data.
/// Artifact references include content identity and size; repository references
/// pin their revision and range. Matching a logical name cannot substitute a source.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "BindingWire")]
pub struct FlowContextBinding {
  #[serde(skip_serializing_if = "Option::is_none")]
  work_task: Option<FactoryKey>,
  #[serde(skip_serializing_if = "Option::is_none")]
  work_acceptance: Option<FactoryKey>,
  candidate_revision: Option<FlowDataMapping>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  candidate_when_present: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  capture_on_work_base_when_present: Option<String>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  retained_deliverable_manifest_path: Option<String>,
  entries: BTreeMap<FactoryKey, FlowContextSelection>,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  artifact_collections: BTreeMap<FactoryKey, FlowContextSelection>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct BindingWire {
  #[serde(default)]
  work_task: Option<FactoryKey>,
  #[serde(default)]
  work_acceptance: Option<FactoryKey>,
  #[serde(default)]
  candidate_revision: Option<FlowDataMapping>,
  #[serde(default)]
  candidate_when_present: Option<String>,
  #[serde(default)]
  capture_on_work_base_when_present: Option<String>,
  #[serde(default)]
  retained_deliverable_manifest_path: Option<String>,
  entries: BTreeMap<FactoryKey, FlowContextSelection>,
  #[serde(default)]
  artifact_collections: BTreeMap<FactoryKey, FlowContextSelection>,
}
impl TryFrom<BindingWire> for FlowContextBinding {
  type Error = FactoryError;
  fn try_from(wire: BindingWire) -> Result<Self, Self::Error> {
    let binding = Self {
      work_task: wire.work_task,
      work_acceptance: wire.work_acceptance,
      candidate_revision: wire.candidate_revision,
      candidate_when_present: wire.candidate_when_present,
      capture_on_work_base_when_present: wire.capture_on_work_base_when_present,
      retained_deliverable_manifest_path: wire.retained_deliverable_manifest_path,
      entries: wire.entries,
      artifact_collections: wire.artifact_collections,
    };
    binding.validate()?;
    Ok(binding)
  }
}
impl FlowContextBinding {
  pub(super) fn replace_owned_entries(
    original: Option<&Self>,
    owned: &[FactoryKey],
    entries: BTreeMap<FactoryKey, FlowContextSelection>,
  ) -> Result<Option<Self>, FactoryError> {
    let mut binding = original.cloned().unwrap_or(Self {
      work_task: None,
      work_acceptance: None,
      candidate_revision: None,
      candidate_when_present: None,
      capture_on_work_base_when_present: None,
      retained_deliverable_manifest_path: None,
      entries: BTreeMap::new(),
      artifact_collections: BTreeMap::new(),
    });
    binding.entries.retain(|key, _| !owned.contains(key));
    binding.entries.extend(entries);
    if binding.entries.is_empty()
      && binding.artifact_collections.is_empty()
      && binding.candidate_revision.is_none()
      && binding.candidate_when_present.is_none()
      && binding.retained_deliverable_manifest_path.is_none()
      && binding.work_task.is_none()
    {
      return Ok(None);
    }
    binding.validate()?;
    Ok(Some(binding))
  }
  /// Freezes required context sources and a selected candidate revision.
  /// Absence of a candidate mapping requires the original exact Work subject.
  pub fn new(
    candidate_revision: Option<FlowDataMapping>,
    entries: BTreeMap<FactoryKey, FlowContextSelection>,
  ) -> Result<Self, FactoryError> {
    let binding = Self {
      work_task: None,
      work_acceptance: None,
      candidate_revision,
      candidate_when_present: None,
      capture_on_work_base_when_present: None,
      retained_deliverable_manifest_path: None,
      entries,
      artifact_collections: BTreeMap::new(),
    };
    binding.validate()?;
    Ok(binding)
  }
  /// Explicit logical key for the authoritative admitted task, never an implicit attachment.
  pub fn work_task(&self) -> Option<&FactoryKey> {
    self.work_task.as_ref()
  }
  /// Explicit logical key for the acceptance document from the same admitted Work.
  pub fn work_acceptance(&self) -> Option<&FactoryKey> {
    self.work_acceptance.as_ref()
  }
  fn work_document_keys(&self) -> impl Iterator<Item = &FactoryKey> {
    self.work_task.iter().chain(self.work_acceptance.iter())
  }
  pub(super) fn guarantees(&self, name: &FactoryKey) -> bool {
    self.work_document_keys().any(|key| key == name)
      || self
        .entries
        .get(name)
        .is_some_and(|selection| selection.when_present.is_none())
  }
  /// Checks that a named Artifact is selected unconditionally. Dynamic references
  /// are still resolved and verified against the frozen input at execution.
  pub fn guarantees_artifact(&self, name: &FactoryKey) -> bool {
    self.entries.get(name).is_some_and(|entry| {
      entry.when_present.as_ref().is_none_or(String::is_empty)
        && (!entry.source.is_input_independent()
          || entry
            .source
            .project_raw(&serde_json::Value::Null)
            .is_ok_and(|value| matches!(serde_json::from_value(value), Ok(FactoryContextReference::Artifact(_)))))
    })
  }
  /// Checks always-active Artifact mappings against a caller's input provenance rule.
  /// A guard on a guaranteed input path is always active. Other guarded
  /// references remain verified when the frozen input selects them.
  pub fn selects_required_artifact_reference(
    &self,
    input: Option<&crate::FlowValueSchema>,
    mut source: impl FnMut(&str) -> bool,
  ) -> bool {
    self.entries.values().any(|entry| {
      entry
        .when_present
        .as_deref()
        .is_none_or(|path| path.is_empty() || input.is_some_and(|shape| shape.guarantees_pointer(path)))
        && matches!(entry.source.value(), crate::FlowValueMapping::Object { fields }
        if fields.iter().any(|(key, kind)| key.as_str() == "kind"
          && matches!(kind, crate::FlowValueMapping::Constant { value } if value == "artifact")))
        && entry.source.selects_only("/value", &mut source)
    })
  }
  /// Whether the binding unconditionally selects a candidate revision from its input.
  pub fn selects_candidate(&self) -> bool {
    self.candidate_revision.is_some() && self.candidate_when_present.as_ref().is_none_or(String::is_empty)
  }
  /// Selects the original Work parent for a recapture with a retained candidate.
  pub fn with_capture_on_work_base(mut self, path: String) -> Result<Self, FactoryError> {
    self.capture_on_work_base_when_present = Some(path);
    self.validate()?;
    Ok(self)
  }

  /// Applies only when the exact binding also selects a candidate.
  pub fn capture_on_work_base(&self, input: &FlowPayload) -> bool {
    self
      .capture_on_work_base_when_present
      .as_deref()
      .is_some_and(|path| input.value().pointer(path).is_some())
      && self.selects_candidate_for(input)
  }

  /// A compatible Delivery Coder input can restore a PR correction on its Work base.
  pub fn captures_pr_correction(&self, input: &FlowPayload, schemas: &[super::FlowDataSchema]) -> bool {
    self.selects_candidate_for(input)
      && input
        .value()
        .get(super::PR_REWORK_CODER_FEEDBACK)
        .is_some_and(serde_json::Value::is_array)
      && schemas
        .iter()
        .any(|schema| schema.reference() == input.schema() && schema.is_pr_rework_coder_input())
  }

  fn selects_candidate_for(&self, input: &FlowPayload) -> bool {
    self.candidate_revision.is_some() && applies(self.candidate_when_present.as_deref(), input)
  }

  /// Selects a previous trusted capture manifest for public deliverable qualification.
  /// This optional input is used only by the capture owner, outside the model context.
  pub fn with_retained_deliverable_manifest(mut self, path: String) -> Result<Self, FactoryError> {
    self.retained_deliverable_manifest_path = Some(path);
    self.validate()?;
    Ok(self)
  }

  /// Returns the declared historical capture proof when the frozen input selects it.
  pub fn retained_deliverable_manifest(
    &self,
    input: &FlowPayload,
  ) -> Result<Option<FactoryArtifactReference>, FactoryError> {
    self
      .retained_deliverable_manifest_path
      .as_deref()
      .and_then(|path| input.value().pointer(path))
      .map(|value| FactoryArtifactReference::deserialize(value).map_err(|_| invalid()))
      .transpose()
  }

  fn validate(&self) -> Result<(), FactoryError> {
    if self.work_acceptance.is_some() && (self.work_task.is_none() || self.work_task == self.work_acceptance)
      || self
        .work_document_keys()
        .any(|key| self.entries.contains_key(key) || self.artifact_collections.contains_key(key))
    {
      return Err(invalid());
    }
    if (self.candidate_when_present.is_some() || self.capture_on_work_base_when_present.is_some())
      && self.candidate_revision.is_none()
    {
      return Err(invalid());
    }
    for path in self
      .candidate_when_present
      .iter()
      .chain(&self.capture_on_work_base_when_present)
      .chain(&self.retained_deliverable_manifest_path)
      .chain(
        self
          .entries
          .values()
          .chain(self.artifact_collections.values())
          .filter_map(|selection| selection.when_present.as_ref()),
      )
    {
      super::predicate::validate_pointer(path).map_err(|_| invalid())?;
    }
    if (self.entries.is_empty() && self.artifact_collections.is_empty() && self.work_task.is_none())
      || self.entries.len() + self.artifact_collections.len() + self.work_document_keys().count()
        > MAX_CONTEXT_MANIFEST_ENTRIES
      || serde_json::to_vec(self).map_err(|_| invalid())?.len() > MAX_FLOW_INPUT_BINDING_BYTES
    {
      return Err(invalid());
    }
    Ok(())
  }
  /// A native compiler requires an unconditional Task without assuming its alias.
  /// All static Task sources must be Artifact references; dynamic mappings remain input-validated.
  pub fn guarantees_task(&self) -> bool {
    let mut required = self.work_task.is_some();
    for entry in self
      .entries
      .values()
      .filter(|entry| entry.source_kind == ContextSourceKind::Task)
    {
      if entry.source.is_input_independent()
        && !entry
          .source
          .project_raw(&serde_json::Value::Null)
          .ok()
          .and_then(|value| serde_json::from_value::<FactoryContextReference>(value).ok())
          .is_some_and(|source| matches!(source, FactoryContextReference::Artifact(_)))
      {
        return false;
      }
      required |= entry.when_present.as_ref().is_none_or(String::is_empty);
    }
    required
  }
  /// Observes declarations without reading Context bytes or inventing input.
  /// Required dynamic and collection sources remain required but unobserved.
  pub fn static_sources(&self) -> Vec<(FactoryKey, FlowContextSourceObservation)> {
    self
      .entries
      .iter()
      .map(|(name, selection)| (name, selection, true))
      .chain(
        self
          .artifact_collections
          .iter()
          .map(|(name, selection)| (name, selection, false)),
      )
      .map(|(name, selection, literal)| {
        let required = selection.when_present.as_ref().is_none_or(String::is_empty);
        let source = if required && literal {
          selection
            .source
            .project_raw(&serde_json::Value::Null)
            .ok()
            .and_then(|value| serde_json::from_value(value).ok())
        } else {
          None
        };
        (name.clone(), FlowContextSourceObservation { required, source })
      })
      .chain(self.work_document_keys().map(|key| {
        (
          key.clone(),
          FlowContextSourceObservation {
            required: true,
            source: None,
          },
        )
      }))
      .collect()
  }
  /// Resolves only the declared immutable sources for a trusted context collector.
  /// The collector still verifies bytes, subject, size and any retrieval receipt;
  /// this pure projection performs no discovery or artifact access grant.
  pub fn selected_sources(
    &self,
    input: &FlowPayload,
  ) -> Result<BTreeMap<FactoryKey, (ContextSourceKind, FactoryContextReference)>, FactoryError> {
    self.selected_sources_with_work_task(input, None)
  }
  /// Resolves the declared Work task using its owner-frozen reference, independently of payload.
  pub fn selected_sources_with_work_task(
    &self,
    input: &FlowPayload,
    task: Option<&crate::FactoryArtifactReference>,
  ) -> Result<BTreeMap<FactoryKey, (ContextSourceKind, FactoryContextReference)>, FactoryError> {
    self.select(input, task, None)
  }
  /// Resolves the declared Context with the exact Work documents frozen by input preparation.
  pub fn selected_sources_for_input(
    &self,
    input: &FlowNodeInput,
  ) -> Result<BTreeMap<FactoryKey, (ContextSourceKind, FactoryContextReference)>, FactoryError> {
    // A legacy projected acceptance is already selected by its explicit payload mapping.
    let acceptance = self.work_acceptance.as_ref().and(input.work_acceptance());
    self.select(input.payload(), input.work_task(), acceptance)
  }
  fn select(
    &self,
    input: &FlowPayload,
    task: Option<&crate::FactoryArtifactReference>,
    acceptance: Option<&crate::FactoryArtifactReference>,
  ) -> Result<BTreeMap<FactoryKey, (ContextSourceKind, FactoryContextReference)>, FactoryError> {
    if self.work_task.is_some() != task.is_some() || self.work_acceptance.is_some() != acceptance.is_some() {
      return Err(invalid());
    }
    let mut selected = self
      .entries
      .iter()
      .filter(|(_, selection)| applies(selection.when_present.as_deref(), input))
      .map(|(name, selection)| {
        let source = serde_json::from_value(selection.source.project_raw(input.value())?).map_err(|_| invalid())?;
        Ok((name.clone(), (selection.source_kind, source)))
      })
      .collect::<Result<BTreeMap<_, _>, FactoryError>>()?;
    for (key, artifact) in self.work_document_keys().zip(task.into_iter().chain(acceptance)) {
      // Criteria accompany the primary task; they must not compete with it for that role.
      let kind = if self.work_acceptance.as_ref() == Some(key) {
        ContextSourceKind::Specification
      } else {
        ContextSourceKind::Task
      };
      selected.insert(key.clone(), (kind, FactoryContextReference::Artifact(artifact.clone())));
    }
    for (prefix, collection) in &self.artifact_collections {
      if !applies(collection.when_present.as_deref(), input) {
        continue;
      }
      // Collections select only immutable Artifact references. Repository access
      // and discovery still require separately declared receipt-bound selections.
      let artifacts: Vec<crate::FactoryArtifactReference> =
        serde_json::from_value(collection.source.project_raw(input.value())?).map_err(|_| invalid())?;
      if selected.len() + artifacts.len() > MAX_CONTEXT_MANIFEST_ENTRIES {
        return Err(invalid());
      }
      for (index, artifact) in artifacts.into_iter().enumerate() {
        let key = FactoryKey::new(format!("{prefix}.{index}")).map_err(|_| invalid())?;
        if selected
          .insert(
            key,
            (collection.source_kind, FactoryContextReference::Artifact(artifact)),
          )
          .is_some()
        {
          return Err(invalid());
        }
      }
    }
    if selected.is_empty() {
      return Err(invalid());
    }
    Ok(selected)
  }
  /// Resolves the explicitly selected candidate; absence selects the original Work base.
  pub fn candidate_revision(
    &self,
    input: &FlowPayload,
  ) -> Result<Option<octacity_server_domain::ImmutableRevision>, FactoryError> {
    if !applies(self.candidate_when_present.as_deref(), input) {
      return Ok(None);
    }
    self
      .candidate_revision
      .as_ref()
      .map(|mapping| {
        let value = mapping.project_raw(input.value())?;
        octacity_server_domain::ImmutableRevision::new(value.as_str().ok_or_else(invalid)?).map_err(|_| invalid())
      })
      .transpose()
  }
  pub(super) fn verify(&self, input: &FlowNodeInput, schemas: &[super::FlowDataSchema]) -> Result<(), FactoryError> {
    let context = input.context().ok_or_else(invalid)?;
    let requested = self.candidate_revision(input.payload())?;
    let actual = context
      .subject()
      .candidate()
      .map(|candidate| candidate.candidate_revision());
    let matches = if input.code().is_some() {
      context.subject() == &input.context_subject()?
        && requested.as_ref().is_none_or(|revision| Some(revision) == actual)
    } else {
      requested.as_ref() == actual
    };
    let configured_capture = self.capture_on_work_base(input.payload());
    // Frozen inputs from older Runs still verify under their published binding.
    // A verified PR correction may additionally keep the original Work parent.
    let allowed_capture = context.capture_on_work_base() == configured_capture
      || (context.capture_on_work_base() && self.captures_pr_correction(input.payload(), schemas));
    if !matches
      || !allowed_capture
      || context.retained_deliverable_manifest() != self.retained_deliverable_manifest(input.payload())?.as_ref()
    {
      return Err(invalid());
    }
    let selected = self.selected_sources_for_input(input)?;
    if context.entries().len() != selected.len() {
      return Err(invalid());
    }
    for entry in context.entries() {
      let (kind, source) = selected.get(entry.logical_identity()).ok_or_else(invalid)?;
      if entry.source_kind() != *kind || entry.source() != source {
        return Err(invalid());
      }
    }
    Ok(())
  }
}
fn applies(when_present: Option<&str>, input: &FlowPayload) -> bool {
  when_present.is_none_or(|path| input.value().pointer(path).is_some())
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Flow context binding",
  }
}
