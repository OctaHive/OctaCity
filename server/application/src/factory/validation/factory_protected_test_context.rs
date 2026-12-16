//! Retained private test selection over the common journal and ordinary Artifacts.
use crate::factory::artifacts::factory_artifact_reader::retained_read_end;
use crate::*;
use async_trait::async_trait;
use octacity_artifact_store::{ArtifactByteReader, MAX_ARTIFACT_READ_BYTES};
use octacity_protocol::ProtectedInputV3;
use octacity_server_domain::Timestamp;
use octacity_server_factory::*;
use octacity_server_store::{
  ArtifactRecord, ArtifactRecordStore, BuildQueryStore, FactoryRunSnapshot, FactoryRunStore, PrReworkIntent,
  PrReworkMaterial,
};
use std::sync::Arc;

/// Verified inventory and private file publications selected by one frozen context.
/// File bytes remain private signed Job inputs and are not rendered for a model.
pub struct FactoryProtectedTestContext {
  bundle: ProtectedTestBundle,
  manifest: ArtifactRecord,
  files: Vec<ArtifactRecord>,
  job_inputs: Vec<ProtectedInputV3>,
  retained_until: Option<Timestamp>,
  historical: bool,
}
impl FactoryProtectedTestContext {
  /// Original immutable coverage, subject and retention proof.
  pub const fn bundle(&self) -> &ProtectedTestBundle {
    &self.bundle
  }
  /// Exact independently retained inventory publication.
  pub const fn manifest(&self) -> &ArtifactRecord {
    &self.manifest
  }
  /// Exact file publications. Historical file bytes are checked and discarded.
  pub fn files(&self) -> &[ArtifactRecord] {
    &self.files
  }
  pub(super) fn is_historical(&self) -> bool {
    self.historical
  }
  pub(super) fn verify_retention_at(&self, at: Timestamp) -> Result<(), ApplicationError> {
    verify_protected_test_retention(self.retained_until, self.historical, at)
  }
}
/// Private signed-Job inputs for one exact observation of the original Work revision.
pub struct FactoryProtectedTestObservationInputs {
  input_digest: FactoryDigest,
  inputs: Vec<ProtectedInputV3>,
  retained_until: Option<Timestamp>,
  reserved_inputs: u16,
  classes: Vec<FactoryKey>,
}

impl FactoryProtectedTestObservationInputs {
  #[cfg(test)]
  pub(crate) fn new(
    input: &FlowNodeInput,
    bundle: &ProtectedTestBundle,
    manifest: &ArtifactRecord,
    files: &[ArtifactRecord],
    at: Timestamp,
  ) -> Result<Self, ApplicationError> {
    let job_inputs = factory_protected_test_materialization(input, bundle, manifest, files, at)?;
    Self::from_verified(
      input,
      bundle,
      job_inputs,
      super::factory_protected_tests::protected_test_retention(manifest, files),
    )
  }

  fn from_verified(
    input: &FlowNodeInput,
    bundle: &ProtectedTestBundle,
    job_inputs: Vec<ProtectedInputV3>,
    retained_until: Option<Timestamp>,
  ) -> Result<Self, ApplicationError> {
    if !matches!(
      input.context().map(|context| context.subject()),
      Some(FactoryTaskSubject::Exact(_))
    ) {
      return Err(ApplicationError::invalid());
    }
    Ok(Self {
      input_digest: input.digest().map_err(|_| ApplicationError::invalid())?,
      inputs: job_inputs,
      retained_until,
      reserved_inputs: bundle.plan().reserved_inputs(),
      classes: bundle.plan().classes().to_vec(),
    })
  }
  pub(crate) fn classes(&self) -> &[FactoryKey] {
    &self.classes
  }
  pub(crate) fn matches(&self, input: &FlowNodeInput) -> Result<bool, ApplicationError> {
    Ok(self.input_digest == input.digest().map_err(|_| ApplicationError::invalid())?)
  }
  pub(crate) fn inputs(&self) -> &[ProtectedInputV3] {
    &self.inputs
  }
  pub(crate) fn retained_until(&self) -> Option<Timestamp> {
    self.retained_until
  }
  pub(crate) fn reserved_inputs(&self) -> u16 {
    self.reserved_inputs
  }
}

/// Restores the selected private inputs for a qualified command observing the Work base.
#[async_trait]
pub trait FactoryProtectedTestObservationInputSource: Send + Sync {
  /// Resolves the exact persisted bundle and returns its read-only signed-Job inputs.
  async fn observation_inputs(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<FactoryProtectedTestObservationInputs, ApplicationError>;
}

/// Restores only explicitly selected private metadata from an installed capture contract.
/// No latest pointer, process cache, logical node name or model producer assertion is used.
pub struct FactoryStoredProtectedTestContextSource<R, A, Q, B, P> {
  runs: Arc<R>,
  reader: Arc<FactoryArtifactReader<A, Q, B>>,
  plans: Arc<P>,
  inventory: EvidenceRequirement,
  accepts_supplement: bool,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<
  R: FactoryRunStore,
  A: ArtifactRecordStore,
  Q: BuildQueryStore,
  B: ArtifactByteReader,
  P: FactoryProtectedTestPlanSource,
> FactoryStoredProtectedTestContextSource<R, A, Q, B, P>
{
  /// Installs authoritative history, bounded Artifact reads and the frozen authoring policy.
  pub fn new(
    runs: Arc<R>,
    reader: Arc<FactoryArtifactReader<A, Q, B>>,
    plans: Arc<P>,
    inventory: EvidenceRequirement,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Self {
    Self {
      runs,
      reader,
      plans,
      inventory,
      accepts_supplement: false,
      clock,
    }
  }
  /// Enables supplemental inputs only for verifier programs installed with that capability.
  #[must_use]
  pub fn with_verification_supplement(mut self, supported: bool) -> Self {
    self.accepts_supplement = supported;
    self
  }
  /// Revalidates the exact selected inventory against actual publication retention.
  /// The original plan remains immutable; its minimum guarantee is not a deletion policy.
  pub async fn read(
    &self,
    input: &FlowNodeInput,
    observed_at: Timestamp,
    required_until: Timestamp,
  ) -> Result<FactoryProtectedTestContext, ApplicationError> {
    self.read_selected(input, None, observed_at, required_until).await
  }

  pub(super) async fn read_for_validation(
    &self,
    intent: &FlowBuildIntent,
    observed_at: Timestamp,
    required_until: Timestamp,
  ) -> Result<FactoryProtectedTestContext, ApplicationError> {
    self
      .read_selected(intent.input(), Some(intent.profile()), observed_at, required_until)
      .await
  }

  async fn read_selected(
    &self,
    input: &FlowNodeInput,
    verifier: Option<&FlowBuildProfile>,
    observed_at: Timestamp,
    required_until: Timestamp,
  ) -> Result<FactoryProtectedTestContext, ApplicationError> {
    let invalid = ApplicationError::invalid;
    let at = self.clock.now()?.max(observed_at);
    let snapshot = self.runs.factory_run_snapshot(input.factory_run_id()).await?;
    if self.inventory.output_kind() != EvidenceOutputKind::Artifact
      || required_until <= observed_at
      || snapshot.work.subject() != input.subject()
      || snapshot.work.id() != input.work_id()
      || snapshot.run.state() == FactoryRunState::Cancelled
    {
      return Err(invalid());
    }
    let rework = if let Some(verifier) = verifier {
      self.rework_history(&snapshot, input, verifier).await?
    } else {
      None
    };
    let historical = rework.is_some();
    let invalid = || {
      if historical {
        rework_mismatch()
      } else {
        ApplicationError::invalid()
      }
    };
    let history = rework.as_ref().map_or(&snapshot, |(history, _)| history);
    let test_subject = if history.run.id() == snapshot.run.id() {
      input.exact_resource().map_err(|_| invalid())?
    } else {
      history.work.subject().repository().map_err(|_| invalid())?
    };
    let context = input.context().ok_or_else(invalid)?;
    let selected = |artifact: &FactoryArtifactReference| {
      rework.as_ref().is_none_or(|(_, inventory)| artifact == inventory)
        && context
          .entries()
          .iter()
          .any(|entry| matches!(entry.source(), FactoryContextReference::Artifact(reference) if reference == artifact))
    };
    let mut producers = history.flow.data.records.iter().filter_map(|record| {
      let proof = record.build_provenance()?.outputs().iter().find(|output| {
        output.name == *self.inventory.kind()
          && output.output_kind == self.inventory.output_kind()
          && output.schema == *self.inventory.schema()
          && output.producer.tool() == self.inventory.tool()
          && output.producer.plugin() == self.inventory.plugin()
          && selected(&output.artifact)
      })?;
      Some((record, proof))
    });
    let (record, proof) = producers.next().ok_or_else(invalid)?;
    if producers.next().is_some() {
      return Err(invalid());
    }
    let intent = history
      .flow
      .data
      .build_intents
      .iter()
      .find(|row| row.node().id() == record.node_attempt_id())
      .ok_or_else(invalid)?;
    let execution = history
      .flow
      .data
      .build_executions
      .iter()
      .find(|row| {
        row.node_attempt_id() == record.node_attempt_id()
          && row.build_id() == proof.producer.build_id()
          && row.attempt_id() == proof.producer.attempt_id()
      })
      .ok_or_else(invalid)?;
    if !history
      .flow
      .completions
      .iter()
      .any(|row| row.node_attempt_id() == record.node_attempt_id())
    {
      return Err(invalid());
    }
    let plan = self.plans.frozen_plan(intent).await?;
    if plan.subject().exact().map_err(|_| invalid())? != test_subject
      || plan.supplement().is_some() && !self.accepts_supplement
    {
      return Err(invalid());
    }
    // The completed verifier can reach this reader after its original read
    // window. Require coverage at the reader's clock without renewing retention.
    let required_until = required_until.max(plan.retain_until()).max(retained_read_end(at)?);
    let read = |artifact: FactoryArtifactReference| ReadFactoryArtifact {
      project_id: input.subject().project_id(),
      artifact,
      maximum_bytes: MAX_ARTIFACT_READ_BYTES,
      observed_at: at,
      required_until,
    };
    let inventory = read(proof.artifact.clone());
    let retained = if historical {
      self
        .reader
        .read_retained_evidence(inventory)
        .await
        .map_err(historical_input_error)?
    } else {
      self.reader.read(inventory).await?
    };
    let document = FactoryNodeBuildOutputDocument {
      record: retained.record().clone(),
      bytes: retained.bytes().to_vec(),
      data: None,
      schema: self.inventory.schema().clone(),
      tool: self.inventory.tool().clone(),
      plugin: self.inventory.plugin().clone(),
    };
    let bundle =
      restore_factory_protected_test_bundle(record, intent, execution, &document, &plan, &self.inventory, at)?;
    let mut files = Vec::with_capacity(bundle.files().len());
    for file in bundle.files() {
      files.push(read_protected_test_file(&self.reader, read(file.artifact.clone()), historical).await?);
    }
    let finished = self.clock.now()?.max(at);
    let retained_until = super::factory_protected_tests::protected_test_retention(retained.record(), &files);
    verify_protected_test_retention(retained_until, historical, finished)?;
    let job_inputs = super::factory_protected_tests::materialize_selected_tests(
      input,
      test_subject,
      &bundle,
      retained.record(),
      &files,
      finished,
    )?;
    Ok(FactoryProtectedTestContext {
      bundle,
      manifest: document.record,
      files,
      job_inputs,
      retained_until,
      historical,
    })
  }

  /// Follow-up validation can reuse only the inventory selected by the original publication.
  async fn rework_history(
    &self,
    snapshot: &FactoryRunSnapshot,
    input: &FlowNodeInput,
    verifier: &FlowBuildProfile,
  ) -> Result<Option<(FactoryRunSnapshot, FactoryArtifactReference)>, ApplicationError> {
    let Some(schema) = PrReworkIntent::execution_input(&snapshot.admitted_flow) else {
      return Ok(None);
    };
    let Some(incoming) = snapshot
      .flow
      .data
      .incoming
      .iter()
      .find(|row| row.payload().schema() == schema.reference())
    else {
      return Ok(None);
    };
    let invalid = rework_mismatch;
    incoming
      .verify(&snapshot.work, &snapshot.admitted_flow)
      .map_err(|_| invalid())?;
    if input.incoming_digest() != Some(incoming.digest().map_err(|_| invalid())?) {
      return Err(invalid());
    }
    let data = incoming.payload().value();
    let material: PrReworkMaterial = serde_json::from_value(data["material"].clone()).map_err(|_| invalid())?;
    let origin: FactoryRunId = serde_json::from_value(data["origin_run"].clone()).map_err(|_| invalid())?;
    let receipt: FactoryDigest = serde_json::from_value(data["publication"].clone()).map_err(|_| invalid())?;
    let history = self.runs.factory_run_snapshot(origin).await.map_err(|error| {
      if matches!(error, octacity_server_store::StoreError::NotFound { .. }) {
        rework_unavailable()
      } else {
        error.into()
      }
    })?;
    let Some((original, verification)) = PrReworkMaterial::from_publication(&history, receipt)? else {
      return Err(rework_unavailable());
    };
    let current = input.exact_resource().map_err(|_| invalid())?;
    let base = history.work.subject().repository().map_err(|_| invalid())?;
    let payload = input.payload().value();
    if original.for_schema(schema) != material
      || verification
        .build_provenance()
        .is_none_or(|proof| proof.profile() != verifier)
      || history.work.id() == snapshot.work.id()
      || history.work.configuration() != snapshot.work.configuration()
      || history.work.artifacts() != snapshot.work.artifacts()
      || base.project_id() != current.project_id()
      || base.repository_id() != current.repository_id()
      || data["head"] != serde_json::json!(current.base_revision())
      || payload["protected_inventory"] != serde_json::json!(material.inventory)
      || payload["accepted_contract"] != serde_json::json!(material.accepted_contract)
      || payload["classes"] != serde_json::json!(material.classes)
    {
      return Err(invalid());
    }
    Ok(Some((history, material.inventory)))
  }
}

pub(super) async fn read_protected_test_file<A: ArtifactRecordStore, Q: BuildQueryStore, B: ArtifactByteReader>(
  reader: &FactoryArtifactReader<A, Q, B>,
  request: ReadFactoryArtifact,
  historical: bool,
) -> Result<ArtifactRecord, ApplicationError> {
  if historical {
    // The publication row alone cannot prove that the private file survived.
    // Validate one bounded body at a time without returning any file bytes.
    return reader
      .read_retained_evidence(request)
      .await
      .map(|retained| retained.record().clone())
      .map_err(historical_input_error);
  }
  reader.read_record(request).await
}

fn historical_input_error(error: ApplicationError) -> ApplicationError {
  use crate::ApplicationFailure::{CapabilityUnavailable, Invalid, NotFound};
  if matches!(error.classification(), CapabilityUnavailable | Invalid | NotFound) {
    rework_unavailable()
  } else {
    error
  }
}

pub(super) fn verify_protected_test_retention(
  retained_until: Option<Timestamp>,
  historical: bool,
  at: Timestamp,
) -> Result<(), ApplicationError> {
  if retained_until.is_some_and(|until| at >= until) {
    return Err(if historical {
      rework_unavailable()
    } else {
      ApplicationError::invalid()
    });
  }
  Ok(())
}

fn rework_unavailable() -> ApplicationError {
  ApplicationError::FactoryPreparationRejected(FlowPreparationFailure::PrReworkVerificationUnavailable)
}

fn rework_mismatch() -> ApplicationError {
  ApplicationError::FactoryPreparationRejected(FlowPreparationFailure::PrReworkVerificationMismatch)
}

#[async_trait]
impl<
  R: FactoryRunStore,
  A: ArtifactRecordStore,
  Q: BuildQueryStore,
  B: ArtifactByteReader,
  P: FactoryProtectedTestPlanSource,
> FactoryProtectedTestObservationInputSource for FactoryStoredProtectedTestContextSource<R, A, Q, B, P>
{
  async fn observation_inputs(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<FactoryProtectedTestObservationInputs, ApplicationError> {
    use crate::factory::artifacts::factory_stored_candidate_context::verify_retained_consumer;
    let input = intent.input();
    let invalid = ApplicationError::invalid;
    if intent.node().node_kind() != FlowNodeKind::BuildCommand
      || intent.profile().capture_deliverables.is_some()
      || !super::factory_protected_validation::readonly_test_mounts(intent)
      || !matches!(
        input.context().map(|context| context.subject()),
        Some(FactoryTaskSubject::Exact(_))
      )
    {
      return Err(invalid());
    }
    let at = self.clock.now()?.max(intent.node().started_at());
    let snapshot = self.runs.factory_run_snapshot(input.factory_run_id()).await?;
    verify_retained_consumer(&snapshot, intent)?;
    let (until, completed) = observation_window(&snapshot, intent, at)?;
    let selected = self.read(input, at, until).await?;
    let finished = self.clock.now()?.max(at);
    let current = self.runs.factory_run_snapshot(input.factory_run_id()).await?;
    verify_retained_consumer(&current, intent)?;
    if !completed && finished >= until {
      return Err(invalid());
    }
    selected.verify_retention_at(finished)?;
    FactoryProtectedTestObservationInputs::from_verified(
      input,
      &selected.bundle,
      selected.job_inputs,
      selected.retained_until,
    )
  }
}

pub(super) fn observation_window(
  snapshot: &octacity_server_store::FactoryRunSnapshot,
  intent: &FlowBuildIntent,
  at: Timestamp,
) -> Result<(Timestamp, bool), ApplicationError> {
  let completed = snapshot
    .flow
    .completions
    .iter()
    .any(|row| row.node_attempt_id() == intent.node().id());
  let until = if completed {
    retained_read_end(at)?
  } else {
    intent.node().deadline()
  };
  if at >= until {
    return Err(ApplicationError::invalid());
  }
  Ok((until, completed))
}
