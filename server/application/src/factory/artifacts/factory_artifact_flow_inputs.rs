//! Context collection for deployments that install retained Artifact inputs.
use crate::{
  ApplicationError, FactoryArtifactReader, FactoryExecutionClock, FactoryFlowInputPreparer, FactoryNodeTarget,
  ReadFactoryArtifact, prepare_factory_flow_input,
};
use async_trait::async_trait;
use octacity_artifact_store::{ArtifactByteReader, MAX_ARTIFACT_READ_BYTES};
use octacity_server_domain::Timestamp;
use octacity_server_factory::*;
use octacity_server_store::{
  ArtifactRecordStore, BuildQueryStore, FactoryRunSnapshot, PrReworkIntent, PrReworkMaterial,
};
use std::sync::Arc;

/// Resolves explicit Artifact projections; repository retrieval is a separately installed capability.
/// This owner adds no task, predecessor or stage context implicitly.
pub struct FactoryArtifactFlowInputs<A, S, B> {
  reader: Arc<FactoryArtifactReader<A, S, B>>,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<A, S, B> FactoryArtifactFlowInputs<A, S, B> {
  /// Installs qualified ordinary Artifact reads and trusted time.
  pub fn new(reader: Arc<FactoryArtifactReader<A, S, B>>, clock: Arc<dyn FactoryExecutionClock>) -> Self {
    Self { reader, clock }
  }
}
#[async_trait]
impl<A: ArtifactRecordStore, S: BuildQueryStore, B: ArtifactByteReader> FactoryFlowInputPreparer
  for FactoryArtifactFlowInputs<A, S, B>
{
  async fn prepare(
    &self,
    snapshot: &FactoryRunSnapshot,
    target: &FactoryNodeTarget,
  ) -> Result<FlowNodeInput, ApplicationError> {
    let input = prepare_factory_flow_input(snapshot, target)?;
    let node = snapshot
      .admitted_flow
      .closure()
      .definition(input.definition())
      .and_then(|definition| definition.node(input.node()))
      .ok_or_else(ApplicationError::invalid)?;
    let Some(binding) = node.context_binding() else {
      // Every ordinary Build needs a frozen manifest, including one selected via a Profile.
      if node.build_bindings().next().is_none() {
        return Ok(input);
      }
      let subject = input.task_subject().map_err(|_| ApplicationError::invalid())?;
      let policy = FactoryDigest::sha256("octacity.factory.artifact-context-policy.v1", &[b"null"]);
      return freeze_context(input, subject, policy, vec![], false, None);
    };
    let retained = binding
      .retained_deliverable_manifest(input.payload())
      .map_err(|_| retained_manifest_error(ApplicationError::invalid()))?;
    let rework = frozen_rework_material(snapshot)?;
    if let Some(selected) = &retained
      && rework.as_ref().and_then(|material| material.retained_manifest.as_ref()) != Some(selected)
    {
      return Err(retained_manifest_error(ApplicationError::invalid()));
    }
    let subject = match binding
      .candidate_revision(input.payload())
      .map_err(|_| ApplicationError::invalid())?
    {
      None => input.task_subject().map_err(|_| ApplicationError::invalid())?,
      Some(revision) => FactoryTaskSubject::Candidate(
        input
          .select_context_candidate(&snapshot.flow.data.records, &snapshot.flow.data.inputs, &revision)
          .map_err(|_| ApplicationError::invalid())?,
      ),
    };
    let selected = binding
      .selected_sources_for_input(&input)
      .map_err(|_| ApplicationError::invalid())?;
    if let Some(material) = &rework
      && let Some(inventory) = input.payload().value().get("protected_inventory")
      && (serde_json::to_value(&material.inventory).map_err(|_| ApplicationError::invalid())? != *inventory
        || !selected.values().any(|(_, source)| {
          matches!(source, FactoryContextReference::Artifact(reference) if reference == &material.inventory)
        }))
    {
      return Err(ApplicationError::context_input(
        "protected_inventory".parse().expect("static inventory input identity"),
        &ApplicationError::invalid(),
      ));
    }
    // Qualify the complete selection before reading any protected bytes.
    if selected
      .values()
      .any(|(_, source)| !matches!(source, FactoryContextReference::Artifact(_)))
    {
      return Err(ApplicationError::invalid());
    }
    let policy_bytes = serde_json::to_vec(binding).map_err(|_| ApplicationError::invalid())?;
    let policy = FactoryDigest::sha256("octacity.factory.artifact-context-policy.v1", &[&policy_bytes]);
    let observed_at = self.clock.now()?;
    let required_until = Timestamp::from_unix_millis(
      observed_at
        .unix_millis()
        .checked_add(i64::try_from(node.budget().max_elapsed_millis()).map_err(|_| ApplicationError::invalid())?)
        .ok_or_else(ApplicationError::invalid)?,
    )
    .map_err(|_| ApplicationError::invalid())?;
    let mut remaining = MAX_CONTEXT_MANIFEST_BYTES;
    let mut entries = vec![];
    for (alias, (kind, source)) in selected {
      let FactoryContextReference::Artifact(artifact) = &source else {
        return Err(ApplicationError::invalid());
      };
      let request = ReadFactoryArtifact {
        project_id: snapshot.work.subject().project_id(),
        artifact: artifact.clone(),
        maximum_bytes: remaining.min(MAX_ARTIFACT_READ_BYTES),
        observed_at: self.clock.now()?,
        required_until,
      };
      let retained = if rework.as_ref().is_some_and(|material| &material.inventory == artifact) {
        self.reader.read_retained_build_input(request).await
      } else {
        self.reader.read_input(request).await
      }
      .map_err(|error| ApplicationError::context_input(alias.clone(), &error))?;
      remaining = remaining
        .checked_sub(artifact.encoded_size())
        .ok_or_else(ApplicationError::invalid)?;
      entries.push(
        ContextManifestEntry::new(
          kind,
          alias,
          subject.clone(),
          source.clone(),
          artifact.content_digest(),
          artifact.encoded_size(),
          FactorySafeText::new("Explicit immutable context selection").map_err(|_| ApplicationError::invalid())?,
          retained.provenance_digest(),
        )
        .map_err(|_| ApplicationError::invalid())?,
      );
    }
    let capture_on_work_base = capture_on_work_base(snapshot, binding, &input, rework.is_some());
    let retained_deliverables = if let Some(artifact) = retained {
      let manifest = self
        .reader
        .read_capture_manifest(ReadFactoryArtifact {
          project_id: snapshot.work.subject().project_id(),
          artifact: artifact.clone(),
          maximum_bytes: remaining
            .min(MAX_ARTIFACT_READ_BYTES)
            .min(octacity_protocol::MAX_CHANGE_SET_MANIFEST_BYTES),
          observed_at: self.clock.now()?,
          required_until,
        })
        .await
        .map_err(retained_manifest_error)?;
      let mut paths = std::collections::BTreeSet::new();
      for row in manifest
        .cumulative_changes
        .iter()
        .flat_map(|changes| &changes.changed_paths)
      {
        if matches!(row.new_mode.as_str(), "100644" | "100755") && row.content_sha256.is_some() {
          paths.insert(FactoryRepositoryPath::new(&row.path).map_err(|_| ApplicationError::invalid())?);
        }
      }
      for (path, digest) in manifest.retained_files {
        if digest.is_some() {
          paths.insert(FactoryRepositoryPath::new(&path).map_err(|_| ApplicationError::invalid())?);
        }
      }
      Some((artifact, paths.into_iter().collect()))
    } else {
      None
    };
    freeze_context(
      input,
      subject,
      policy,
      entries,
      capture_on_work_base,
      retained_deliverables,
    )
  }
}

fn retained_manifest_error(error: ApplicationError) -> ApplicationError {
  ApplicationError::context_input(
    "retained_deliverable_manifest"
      .parse()
      .expect("static capture input identity"),
    &error,
  )
}

fn frozen_rework_material(snapshot: &FactoryRunSnapshot) -> Result<Option<PrReworkMaterial>, ApplicationError> {
  let invalid = ApplicationError::invalid;
  let Some(schema) = PrReworkIntent::execution_input(&snapshot.admitted_flow) else {
    return Ok(None);
  };
  let Some(incoming) = snapshot
    .flow
    .data
    .incoming
    .first()
    .filter(|input| input.payload().schema() == schema.reference())
  else {
    return Ok(None);
  };
  incoming
    .verify(&snapshot.work, &snapshot.admitted_flow)
    .map_err(|_| invalid())?;
  // Only rework admission can supply this schema in the journal. It resolves
  // material from the original publication before committing the new Run.
  incoming
    .payload()
    .value()
    .get("material")
    .map(|material| serde_json::from_value(material.clone()).map_err(|_| invalid()))
    .transpose()
}

/// PR corrections restore the previous tree while keeping the admitted PR head as the capture parent.
fn capture_on_work_base(
  snapshot: &FactoryRunSnapshot,
  binding: &octacity_server_factory::FlowContextBinding,
  input: &FlowNodeInput,
  verified_rework: bool,
) -> bool {
  binding.capture_on_work_base(input.payload())
    || (verified_rework && binding.captures_pr_correction(input.payload(), snapshot.admitted_flow.data_schemas()))
}

/// Exposes the production capture policy to configured scenarios using fixture Artifact bytes.
#[cfg(any(test, feature = "test-support"))]
pub fn prepared_capture_on_work_base(
  snapshot: &FactoryRunSnapshot,
  binding: &FlowContextBinding,
  input: &FlowNodeInput,
) -> Result<bool, ApplicationError> {
  Ok(capture_on_work_base(
    snapshot,
    binding,
    input,
    frozen_rework_material(snapshot)?.is_some(),
  ))
}

fn freeze_context(
  input: FlowNodeInput,
  subject: FactoryTaskSubject,
  policy: FactoryDigest,
  entries: Vec<ContextManifestEntry>,
  capture_on_work_base: bool,
  retained_deliverables: Option<(FactoryArtifactReference, Vec<FactoryRepositoryPath>)>,
) -> Result<FlowNodeInput, ApplicationError> {
  let bytes = serde_json::to_vec(&(
    input.digest().map_err(|_| ApplicationError::invalid())?,
    &subject,
    policy,
    &entries,
  ))
  .map_err(|_| ApplicationError::invalid())?;
  let id = ContextManifestId::from_uuid(uuid::Uuid::new_v5(&input.flow_run_id().as_uuid(), &bytes))
    .map_err(|_| ApplicationError::invalid())?;
  let mut context = ContextManifest::new(id, subject, policy, entries)
    .and_then(|manifest| manifest.with_capture_on_work_base(capture_on_work_base))
    .map_err(|_| ApplicationError::invalid())?;
  if let Some((manifest, paths)) = retained_deliverables {
    context = context
      .with_retained_deliverables(manifest, paths)
      .map_err(|_| ApplicationError::invalid())?;
  }
  input
    .with_context(context, vec![])
    .map_err(|_| ApplicationError::invalid())
}
