//! One access-ceiling check for publication, admission and retained execution recovery.
use crate::{ApplicationError, FactoryValidationDiagnostics, FactoryValidationIssue};
use octacity_server_factory::*;

pub(crate) fn validate_configuration(
  configuration: &FactoryConfiguration,
  profile: &FactoryAccessProfile,
) -> Result<(), ApplicationError> {
  validate_closure(&configuration.flow().closure, profile)
}

pub(crate) fn validate_admitted(flow: &AdmittedFlow) -> Result<(), ApplicationError> {
  flow
    .access_profile()
    .map_or(Ok(()), |profile| validate_closure(flow.closure(), profile))
}

fn validate_closure(
  closure: &PinnedFlowDefinitionClosure,
  profile: &FactoryAccessProfile,
) -> Result<(), ApplicationError> {
  for definition in closure.definitions() {
    for node in definition.nodes() {
      for candidate in node.build().map(|_| None).into_iter().chain(
        node
          .profile_selection()
          .into_iter()
          .flat_map(|selection| selection.candidates.values().map(Some)),
      ) {
        if let Some(conflict) = node_conflict(profile, node, candidate) {
          return Err(ApplicationError::FactoryValidation(Box::new(
            FactoryValidationDiagnostics {
              errors: vec![FactoryValidationIssue {
                field: "/permission_ceiling".into(),
                code: "access_profile_conflict",
                ceiling: Some("project_policy"),
                definition: Some(definition.reference()),
                node: Some(node.key().clone()),
                access_conflict: Some(conflict),
                ..Default::default()
              }],
              ..Default::default()
            },
          )));
        }
      }
    }
  }
  Ok(())
}

pub(crate) fn for_intent(flow: &AdmittedFlow, intent: &FlowBuildIntent) -> Option<FactoryAccessProfileConflict> {
  let profile = flow.access_profile()?;
  let node = flow
    .closure()
    .definition(intent.profile().definition)?
    .node(&intent.profile().node)?;
  let candidate = match intent.selected_profile() {
    Some(selected) => Some(
      node
        .profile_selection()?
        .candidates
        .values()
        .find(|candidate| candidate.profile.reference() == selected)?,
    ),
    None => None,
  };
  node_conflict(profile, node, candidate)
}

fn node_conflict(
  profile: &FactoryAccessProfile,
  node: &FlowNodeDefinition,
  candidate: Option<&FlowProfileCandidate>,
) -> Option<FactoryAccessProfileConflict> {
  let binding = candidate.map(|candidate| &candidate.build).or_else(|| node.build())?;
  let requested = candidate.map_or_else(
    || node.permissions().clone(),
    |candidate| {
      candidate
        .profile
        .definition()
        .execution_permissions_for_step(node.permissions())
    },
  );
  // Compare before compatible executable projection, exactly where the immutable
  // Project ceiling narrows the request during FlowBuildIntent construction.
  profile.execution_conflict(&binding.plugin, &binding.tool, &requested)
}
