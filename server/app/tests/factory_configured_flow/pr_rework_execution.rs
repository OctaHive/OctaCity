//! Bind the released Flow to qualified Build observations and a disposable Git capture.
use super::*;
use crate::factory_flow_tests::{Execution, FactoryTestOutputBuilder, Inputs};
use crate::factory_node_test_support::{Builds, document_kind};
use crate::requirements_contract::ticket_delivery::{
  TicketDeliveryChecks, baseline_report, bind_baseline_observation_schema, configure_delivery_development,
  delivery_publication_registry_with, publication_permissions,
};
use serde_json::Value;

/// Resolves the release template and binds qualified role fixtures to a local capture.
pub(super) fn delivery_v15_qualification_fixture(
  base: octacity_server_domain::ImmutableRevision,
  capture: impl Fn(&CreateFactoryBuild) -> octacity_server_domain::ImmutableRevision + Send + Sync + 'static,
) -> (PublishedFactoryAdmission, Arc<Execution>) {
  let original = octacity_server_store::testing::factory_node_journal_contract_fixture()
    .admission
    .work;
  let exact = original.subject().repository().unwrap();
  let work = WorkEnvelope::new(
    original.id(),
    original.configuration().clone(),
    original.external_identity().clone(),
    ExactSubject::new(exact.project_id(), exact.repository_id(), base),
    original.artifacts().clone(),
    WorkClassification::new(original.priority(), original.risk(), original.metadata().clone()),
  )
  .unwrap();
  let (mut template, _, _) = publication_permissions(delivery_v15_template_fixture());
  bind_baseline_observation_schema(&mut template);
  let (admission, execution) = configure_delivery_development(template, "small", work, false);
  let mut execution = Arc::into_inner(execution).unwrap_or_else(|| panic!("fixture owns its executor"));
  execution.output_builder = Some(Arc::new(LocalCapture {
    capture,
    checks: TicketDeliveryChecks::passing(),
  }));
  execution.reports.insert(
    key("tests_on_base"),
    baseline_report(admission.work.subject().repository().unwrap(), "completed", "matched"),
  );
  (admission, Arc::new(execution))
}

struct LocalCapture<C> {
  checks: TicketDeliveryChecks,
  capture: C,
}

impl<C> FactoryTestOutputBuilder for LocalCapture<C>
where
  C: Fn(&CreateFactoryBuild) -> octacity_server_domain::ImmutableRevision + Send + Sync,
{
  fn outputs(
    &self,
    request: &CreateFactoryBuild,
    builds: &Builds,
    schema: &ImmutableReference,
    requirements: &[EvidenceRequirement],
  ) -> Option<FactoryNodeBuildOutputs> {
    let mut outputs = self.checks.outputs(request, builds, schema, requirements)?;
    if let Some(requirement) = requirements.iter().find(|row| row.kind().as_str() == "candidate_facts") {
      let document = outputs
        .documents
        .iter_mut()
        .find(|doc| doc.record.identity().logical_name.as_str() == requirement.kind().as_str())
        .unwrap();
      let mut facts: Value = serde_json::from_slice(&document.bytes).unwrap();
      facts["candidate_revision"] = json!((self.capture)(request));
      *document = document_kind(
        builds,
        requirement.kind(),
        requirement.schema(),
        serde_json::to_vec(&facts).unwrap(),
        requirement.tool().clone(),
        requirement.output_kind(),
      );
      document.plugin = requirement.plugin().clone();
      outputs.usage.output_bytes = outputs
        .documents
        .iter()
        .map(|doc| doc.record.identity().size_bytes)
        .sum();
    }
    Some(outputs)
  }
}

/// Wires the same trusted publication and configured owner as the release contract fixtures.
pub(super) fn delivery_qualification_owner<S, P>(
  store: Arc<S>,
  admission: &PublishedFactoryAdmission,
  execution: &Arc<Execution>,
  publisher: Arc<P>,
  legacy_receipt: bool,
) -> FactoryFlowRunner<S, FactoryNodeExecutorRegistry, dyn FactoryFlowInputPreparer>
where
  S: FactoryRunStore + FactoryPhasePoolStore + 'static,
  P: FactoryCandidatePublisher + 'static,
{
  let registry = delivery_publication_registry_with(admission, execution, publisher, store.clone(), true, |plugin| {
    if legacy_receipt {
      Arc::new(LegacyReceipt(plugin))
    } else {
      plugin
    }
  });
  qualification_owner(store, admission, registry, Arc::new(Inputs))
}

pub(super) fn qualification_owner<S, E>(
  store: Arc<S>,
  admission: &PublishedFactoryAdmission,
  executor: Arc<E>,
  inputs: Arc<dyn FactoryFlowInputPreparer>,
) -> FactoryFlowRunner<S, E, dyn FactoryFlowInputPreparer>
where
  S: FactoryRunStore + FactoryPhasePoolStore + 'static,
  E: FactoryNodeExecutor + 'static,
{
  let profiles = Arc::new(octacity_server_store::testing::InMemoryFactoryConfigurationStore::new());
  profiles
    .seed_project(admission.work.configuration().project_id())
    .unwrap();
  profiles
    .enable_project(
      admission.work.configuration().project_id(),
      octacity_server_store::testing::factory_profile_selection_capabilities(&admission.flow),
    )
    .unwrap();
  FactoryFlowRunner::new(store, executor, inputs, crate::factory_node_test_support::clock())
    .with_profile_catalog(profiles)
}

/// Writes the canonical receipt emitted before compact verifier facts were added.
struct LegacyReceipt(Arc<dyn FactoryFlowActionPlugin>);

#[async_trait]
impl FactoryFlowActionPlugin for LegacyReceipt {
  fn identity(&self) -> ImmutableReference {
    self.0.identity()
  }

  fn validate(&self, binding: &FlowActionBinding, outcomes: &[FlowOutcomeDefinition]) -> Result<(), ApplicationError> {
    self.0.validate(binding, outcomes)
  }

  async fn cancel(
    &self,
    request: FactoryFlowActionRequest<'_>,
    at: Timestamp,
  ) -> Result<Option<BudgetUsage>, ApplicationError> {
    self.0.cancel(request, at).await
  }

  async fn execute(
    &self,
    request: FactoryFlowActionRequest<'_>,
  ) -> Result<FactoryFlowActionObservation, ApplicationError> {
    let mut observation = self.0.execute(request).await?;
    if let Some(discovery) = observation
      .discovery
      .as_ref()
      .filter(|facts| facts.pr_update().is_some())
    {
      let candidate = discovery.published_candidate().unwrap().clone();
      observation.discovery = Some(match discovery.confirmed_candidate_review() {
        Some((_, url)) => FlowDiscoveryFacts::candidate_with_review(candidate, url.to_owned()),
        None => FlowDiscoveryFacts::candidate(candidate),
      });
    }
    Ok(observation)
  }
}
