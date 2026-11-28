//! Freeze selection in the fenced node journal and revalidate its current pre-dispatch capability.
use crate::{ApplicationError, FactoryNodeTarget, prepare_factory_flow_input};
use octacity_server_domain::Timestamp;
use octacity_server_factory::{FlowNodeInput, FlowProfileSelectionRecord};
use octacity_server_store::{FactoryRunHistoryAppend, FactoryRunSnapshot};

/// Classifies a refused wait consistently at Flow entry and after asynchronous store reads.
/// Budget and clock refusals are not evidence that the retained deadline expired.
pub(crate) fn verify_wait(
  snapshot: &FactoryRunSnapshot,
  input: &FlowNodeInput,
  at: Timestamp,
) -> Result<(), ApplicationError> {
  if octacity_server_store::factory_profile_wait_is_open(snapshot, input, at) {
    return Ok(());
  }
  let digest = input.digest().map_err(|_| ApplicationError::invalid())?;
  if snapshot
    .flow
    .data
    .current_profile_selection(digest)
    .is_some_and(|selection| at >= selection.deadline())
  {
    Err(ApplicationError::FactoryProfileSelectionTimedOut)
  } else {
    Err(ApplicationError::invalid())
  }
}

pub(crate) async fn prepare(
  snapshot: &FactoryRunSnapshot,
  target: &FactoryNodeTarget,
  supplied: Option<FlowNodeInput>,
  at: Timestamp,
  catalog: Option<&dyn octacity_server_store::FactoryConfigurationStore>,
) -> Result<Option<FactoryRunHistoryAppend>, ApplicationError> {
  let generation = next_generation(snapshot, target)?;
  let frozen = frozen_input(snapshot, target)?;
  if frozen.is_some_and(|input| supplied.as_ref().is_some_and(|supplied| supplied != input)) {
    return Err(ApplicationError::invalid());
  }
  let input = match frozen.cloned().or(supplied) {
    Some(input) => input,
    None => prepare_factory_flow_input(snapshot, target)?,
  };
  if input.flow_run_id() != target.flow_run_id
    || input.cycle_id() != target.cycle_id
    || input.node() != &target.node
    || input.generation() != generation
  {
    return Err(ApplicationError::invalid());
  }
  let binding = snapshot
    .admitted_flow
    .closure()
    .definition(input.definition())
    .and_then(|definition| definition.node(input.node()))
    .and_then(|node| node.profile_selection())
    .ok_or_else(ApplicationError::invalid)?;
  let reserve_uses_catalog = match &binding.failure {
    octacity_server_factory::FlowProfileSelectionFailure::ReserveProfile { candidate } => binding
      .candidates
      .get(candidate)
      .is_some_and(|reserve| reserve.build.execution_contract.is_none()),
    _ => false,
  };
  verify_wait(snapshot, &input, at)?;
  let digest = input.digest().map_err(|_| ApplicationError::invalid())?;
  if let Some(selection) = snapshot.flow.data.current_profile_selection(digest) {
    if let Some(control) = octacity_server_store::latest_factory_profile_control(&snapshot.controls, digest)
      && selection.manual_control() != Some(control.id)
      && let octacity_server_store::FactoryRunControlIntent::SelectProfile { profile, .. } = &control.intent
    {
      let candidate = binding
        .candidates
        .values()
        .find(|c| c.profile.reference() == profile)
        .ok_or_else(ApplicationError::invalid)?;
      validate_candidate(snapshot, catalog, candidate).await?;
      let chosen = selection
        .choose(&input, &snapshot.admitted_flow, profile, control.id, at)
        .map_err(|_| ApplicationError::invalid())?;
      let mut append = FactoryRunHistoryAppend::default();
      append.flow.data.profile_selections.push(chosen);
      return Ok(Some(append));
    }
    if selection.needs_recovery() {
      let choices = if reserve_uses_catalog {
        current_choices(snapshot, catalog).await?
      } else {
        None
      };
      let recovered = selection
        .recover_pending(&input, &snapshot.admitted_flow, choices.as_ref(), at)
        .map_err(|_| ApplicationError::invalid())?;
      let mut append = FactoryRunHistoryAppend::default();
      append.flow.data.profile_selections.push(recovered);
      return Ok(Some(append));
    }
    if let Some(candidate) = selection.candidate() {
      let candidate = binding
        .candidates
        .get(candidate)
        .ok_or_else(ApplicationError::invalid)?;
      validate_candidate(snapshot, catalog, candidate).await?;
    }
    return Ok(None);
  }
  let selection =
    FlowProfileSelectionRecord::select(&input, &snapshot.admitted_flow, at).map_err(|_| ApplicationError::invalid())?;
  let needs_catalog = selection.needs_recovery() && reserve_uses_catalog;
  let choices = if needs_catalog {
    current_choices(snapshot, catalog).await?
  } else {
    None
  };
  let selection = selection
    .recover(&input, &snapshot.admitted_flow, choices.as_ref())
    .map_err(|_| ApplicationError::invalid())?;
  let mut append = FactoryRunHistoryAppend::default();
  if frozen.is_none() {
    append.flow.data.inputs.push(input);
  }
  append.flow.data.profile_selections.push(selection);
  Ok(Some(append))
}

/// Reuses retained logical qualification; ordinary exact profiles still require the current catalog.
pub(crate) async fn validate_candidate(
  snapshot: &FactoryRunSnapshot,
  catalog: Option<&dyn octacity_server_store::FactoryConfigurationStore>,
  candidate: &octacity_server_factory::FlowProfileCandidate,
) -> Result<(), ApplicationError> {
  let choices = if candidate.build.execution_contract.is_none() {
    current_choices(snapshot, catalog).await?
  } else {
    None
  };
  qualify_candidate(snapshot, choices.as_ref(), candidate)
}

/// Runtime and discovery use one qualification rule; neither changes the admitted candidate set.
pub(crate) fn qualify_candidate(
  snapshot: &FactoryRunSnapshot,
  choices: Option<&octacity_server_factory::FactoryConfigurationChoices>,
  candidate: &octacity_server_factory::FlowProfileCandidate,
) -> Result<(), ApplicationError> {
  if candidate.build.execution_contract.is_some() {
    return snapshot
      .admitted_flow
      .resolved_candidate(candidate)
      .map(|_| ())
      .ok_or_else(|| {
        crate::FactoryValidationDiagnostics::unavailable_with_code(
          "/execution_contracts",
          "retained_execution_unavailable",
        )
      });
  }
  candidate
    .validate_capabilities(choices.ok_or_else(ApplicationError::capability_unavailable)?)
    .map_err(|_| ApplicationError::capability_unavailable())
}

pub(crate) async fn current_choices(
  snapshot: &FactoryRunSnapshot,
  catalog: Option<&dyn octacity_server_store::FactoryConfigurationStore>,
) -> Result<Option<octacity_server_factory::FactoryConfigurationChoices>, ApplicationError> {
  let Some(catalog) = catalog else {
    return Ok(None);
  };
  Ok(
    match catalog
      .factory_configuration_availability(snapshot.work.subject().project_id())
      .await?
    {
      octacity_server_store::FactoryConfigurationAvailability::Available(choices) => Some(choices),
      octacity_server_store::FactoryConfigurationAvailability::Disabled => None,
    },
  )
}

fn next_generation(snapshot: &FactoryRunSnapshot, target: &FactoryNodeTarget) -> Result<u32, ApplicationError> {
  u32::try_from(
    snapshot
      .flow
      .attempts
      .iter()
      .filter(|attempt| {
        attempt.flow_run_id() == target.flow_run_id
          && attempt.workflow_cycle_id() == target.cycle_id
          && attempt.node_key() == &target.node
      })
      .count(),
  )
  .map_err(|_| ApplicationError::invalid())
}
pub(crate) fn frozen_input<'a>(
  snapshot: &'a FactoryRunSnapshot,
  target: &FactoryNodeTarget,
) -> Result<Option<&'a FlowNodeInput>, ApplicationError> {
  let generation = next_generation(snapshot, target)?;
  Ok(snapshot.flow.data.inputs.iter().find(|input| {
    input.flow_run_id() == target.flow_run_id
      && input.cycle_id() == target.cycle_id
      && input.node() == &target.node
      && input.generation() == generation
  }))
}
