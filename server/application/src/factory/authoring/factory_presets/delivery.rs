//! Compiles declared example dependencies using ordinary Flow inputs, commands and actions.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

const BASELINE_COMMAND: &str = "tests_on_base";
const CANDIDATE_VERIFIER_COMMAND: &str = "protected.validation";

fn is_verifier_alias(alias: &FactoryKey) -> bool {
  matches!(alias.as_str(), BASELINE_COMMAND | CANDIDATE_VERIFIER_COMMAND)
}

/// Carries the release's requirement into the editable and published node.
pub(super) fn require_project_environments(template: &mut FlowDefinitionTemplate) {
  for node in &mut template.nodes {
    if node.build_profile.as_ref().is_some_and(is_verifier_alias) {
      node.requires_project_environment = true;
    }
  }
}

/// Loads each immutable Build environment once. The reproduction pack keeps
/// its own Build, outside the two verifier commands selected here.
pub(super) async fn incompatible_project_environment<'a>(
  catalog: &dyn FactoryConfigurationStore,
  policy: &dyn ManagementAuthorizationPolicy,
  context: &ManagementRequestContext,
  project: ProjectId,
  commands: &'a BTreeMap<FactoryKey, FactoryPresetCommandSelection>,
  choices: &FactoryConfigurationChoices,
) -> Result<Option<&'a FactoryKey>, ApplicationError> {
  use crate::factory::authoring::factory_configuration_choices::require_visible_reference;
  use crate::factory::execution::factory_dependency_preparation::qualifies_project_verifier_environment;

  let verifiers: Vec<_> = commands.iter().filter(|(alias, _)| is_verifier_alias(alias)).collect();
  let builds: BTreeSet<_> = verifiers
    .iter()
    .map(|(_, selected)| &selected.build.build_configuration)
    .collect();
  let builds: Vec<_> = builds.into_iter().collect();
  let environments = catalog.factory_build_environments(project, &builds).await?;
  if environments.len() != builds.len() {
    return Err(octacity_server_store::StoreError::Unavailable.into());
  }
  let environments: BTreeMap<_, _> = builds.into_iter().zip(environments).collect();
  let mut visible_pipelines = BTreeSet::new();
  for (alias, selected) in verifiers {
    let Some(native) = choices.build_pipeline_contract(&selected.build) else {
      return Ok(Some(alias));
    };
    let Some(command) = &native.command else {
      return Ok(Some(alias));
    };
    let Some(environment) = environments
      .get(&selected.build.build_configuration)
      .and_then(Option::as_ref)
    else {
      return Ok(Some(alias));
    };
    let Some(pipeline) = &environment.pipeline else {
      return Ok(Some(alias));
    };
    if visible_pipelines.insert(pipeline.id)
      && require_visible_reference(policy, context, ManagementResourceKind::Pipeline, pipeline.id)
        .await
        .is_err()
    {
      return Ok(Some(alias));
    }
    if !qualifies_project_verifier_environment(
      environment.verifier_contract(&native.pipeline_node),
      command.task_digest,
      &command.tasks,
      |host| catalog.factory_dependency_source(host),
    ) {
      return Ok(Some(alias));
    }
  }
  Ok(None)
}

/// Uses the existing validation report and rework routes with a Project-selected
/// plan in place of the repository-specific example's fixed commands.
pub(super) fn configure_project_checks(template: &mut FlowDefinitionTemplate) -> Result<(), ApplicationError> {
  let key = |name| FactoryKey::new(name).expect("preset field");
  let schema = template
    .schemas
    .get_mut(&key("protected_validation_input"))
    .ok_or_else(ApplicationError::invalid)?;
  let FlowValueSchema::Object { fields } = &mut schema.shape else {
    return Err(ApplicationError::invalid());
  };
  fields.remove(&key("repository_check_source"));
  schema.version = key("v4");
  let baseline = template
    .nodes
    .iter_mut()
    .find(|node| node.key == key("tests_on_base"))
    .ok_or_else(ApplicationError::invalid)?;
  let baseline_schema = template
    .schemas
    .get(&baseline.input_schema)
    .ok_or_else(ApplicationError::invalid)?;
  let alias = key("project_baseline_input");
  template.schemas.insert(
    alias.clone(),
    FlowTemplateSchema {
      identity: key(crate::factory::execution::factory_code_sources::PROJECT_BASELINE_INPUT),
      version: key("v1"),
      shape: baseline_schema.shape.clone(),
    },
  );
  baseline.input_schema = alias;
  let classes = template
    .schemas
    .get_mut(&key("validation_class_result"))
    .ok_or_else(ApplicationError::invalid)?;
  let FlowValueSchema::Object { fields } = &mut classes.shape else {
    return Err(ApplicationError::invalid());
  };
  let reason = fields
    .get_mut(&key("preparation_failure"))
    .ok_or_else(ApplicationError::invalid)?;
  let FlowValueSchema::Enum { mut values } = reason.value().clone() else {
    return Err(ApplicationError::invalid());
  };
  values.push(serde_json::json!(CommandPreparationFailure::SourcePreparationRejected));
  *reason = FlowFieldSchema::optional(FlowValueSchema::Enum { values });
  classes.version = key("v5");
  template
    .schemas
    .get_mut(&key("protected_validation_report"))
    .ok_or_else(ApplicationError::invalid)?
    .version = key("v5");
  let verifier = template
    .nodes
    .iter_mut()
    .find(|node| node.key == key("protected_validation"))
    .ok_or_else(ApplicationError::invalid)?;
  let FlowValueMapping::Object { mut fields } = verifier.input_binding.mapping().value().clone() else {
    return Err(ApplicationError::invalid());
  };
  fields.remove(&key("repository_check_source"));
  fields.insert(
    key("repository_checks"),
    FlowValueMapping::Constant {
      value: serde_json::json!([]),
    },
  );
  verifier.input_binding = FlowInputBinding::new(
    verifier.input_binding.sources().clone(),
    FlowDataMapping::new(FlowValueMapping::Object { fields }).map_err(|_| ApplicationError::invalid())?,
  )
  .map_err(|_| ApplicationError::invalid())?;
  let publisher = template
    .nodes
    .iter_mut()
    .find(|node| node.key == key("publish_pull_request"))
    .ok_or_else(ApplicationError::invalid)?;
  let action = publisher.action.as_ref().ok_or_else(ApplicationError::invalid)?;
  let mut parameters = action.parameters().clone();
  parameters["require_project_checks"] = true.into();
  publisher.action = Some(
    FlowActionBinding::new(action.plugin().clone(), action.action().clone(), parameters)
      .map_err(|_| ApplicationError::invalid())?,
  );
  // A preflight rejection can identify a defect before any checks could run.
  // Preserve the indeterminate check outcomes when routing that rejection.
  for (node, outcome, classes, classification) in [
    ("validation_failure_gate", "classify", "/classes", None),
    (
      "validation_classification_gate",
      "implementation_rework",
      "/request/classes",
      Some(FlowPredicate::Compare {
        left: FlowOperand::Path {
          path: "/classification/classification".into(),
        },
        comparison: FlowComparison::Equal,
        right: FlowOperand::Literal {
          value: "implementation_defect".into(),
        },
      }),
    ),
  ] {
    let preflight = FlowPredicate::ForEach {
      collection: FlowOperand::Path { path: classes.into() },
      quantifier: FlowQuantifier::Every,
      predicate: Box::new(FlowPredicate::Compare {
        left: FlowOperand::Item {
          path: "/preparation_failure".into(),
        },
        comparison: FlowComparison::Equal,
        right: FlowOperand::Literal {
          value: serde_json::json!(CommandPreparationFailure::SourcePreparationRejected),
        },
      }),
    };
    let rules = [preflight, confirmed_project_failure(classes)]
      .into_iter()
      .map(|predicate| {
        let when = if let Some(classification) = &classification {
          FlowPredicate::All {
            predicates: vec![classification.clone(), predicate],
          }
        } else {
          predicate
        };
        FlowGateRule {
          when,
          outcome: key(outcome),
        }
      })
      .collect();
    let gate = template
      .nodes
      .iter_mut()
      .find(|candidate| candidate.key == key(node))
      .and_then(|node| node.gate.as_mut())
      .ok_or_else(ApplicationError::invalid)?;
    *gate = gate
      .clone()
      .with_priority_rules(rules)
      .map_err(|_| ApplicationError::invalid())?;
  }
  Ok(())
}

fn confirmed_project_failure(classes: &str) -> FlowPredicate {
  let any_with_field = |field: &str| FlowPredicate::ForEach {
    collection: FlowOperand::Path { path: classes.into() },
    quantifier: FlowQuantifier::Any,
    predicate: Box::new(FlowPredicate::Compare {
      left: FlowOperand::Item { path: String::new() },
      comparison: FlowComparison::HasKey,
      right: FlowOperand::Literal { value: field.into() },
    }),
  };
  FlowPredicate::All {
    predicates: vec![
      any_with_field("repository_failure"),
      FlowPredicate::Not {
        predicate: Box::new(any_with_field("preparation_failure")),
      },
    ],
  }
}

pub(super) fn bind_project_check_plan(
  template: &mut FlowDefinitionTemplate,
  commands: &BTreeMap<FactoryKey, FactoryPresetCommandSelection>,
  choices: &FactoryConfigurationChoices,
) -> Result<(), String> {
  let plan = |alias: &str, baseline| {
    let path = || format!("/commands/{alias}/checks");
    let (_, command) = commands
      .iter()
      .find(|(key, _)| key.as_str() == alias)
      .ok_or_else(path)?;
    let native = choices.build_pipeline_contract(&command.build).ok_or_else(path)?;
    let plan = native
      .command
      .as_ref()
      .and_then(|command| command.project_verification.as_ref())
      .filter(|plan| plan.baseline == baseline && plan.supports_current_report)
      .ok_or_else(path)?;
    Ok::<_, String>((plan, native))
  };
  let (candidate, candidate_build) = plan(CANDIDATE_VERIFIER_COMMAND, false)?;
  let (_, baseline_build) = plan(BASELINE_COMMAND, true)?;
  let pair_key = candidate_build.project_verifier_pair_key();
  if pair_key.is_none() || pair_key != baseline_build.project_verifier_pair_key() {
    return Err("/commands/tests_on_base/checks".into());
  }
  let path = || "/commands/protected.validation/checks".to_owned();
  let verifier = template
    .nodes
    .iter_mut()
    .find(|node| node.key.as_str() == "protected_validation")
    .ok_or_else(path)?;
  let FlowValueMapping::Object { mut fields } = verifier.input_binding.mapping().value().clone() else {
    return Err(path());
  };
  fields.insert(
    "repository_checks".parse().expect("preset field"),
    FlowValueMapping::Constant {
      value: candidate.checks.clone(),
    },
  );
  verifier.input_binding = FlowInputBinding::new(
    verifier.input_binding.sources().clone(),
    FlowDataMapping::new(FlowValueMapping::Object { fields }).map_err(|_| path())?,
  )
  .map_err(|_| path())?;
  Ok(())
}

/// Adds the optional exact PR input ahead of the unchanged initial Delivery route.
pub(super) fn add_rework_entry(template: &mut FlowDefinitionTemplate, bytes: &[u8]) -> Result<(), ApplicationError> {
  let mut node: FlowTemplateNode = serde_json::from_slice(bytes).map_err(|_| ApplicationError::invalid())?;
  let input = octacity_server_store::PrReworkIntent::schema();
  let reference = input.reference();
  let rework = FactoryKey::new("rework").expect("static input alias");
  node.input_binding = FlowInputBinding::new(
    BTreeMap::from([(
      rework.clone(),
      FlowInputSource::OptionalIncoming {
        schema: reference.clone(),
        path: String::new(),
      },
    )]),
    node.input_binding.mapping().clone(),
  )
  .map_err(|_| ApplicationError::invalid())?;
  template.schemas.insert(
    reference.identity().clone(),
    FlowTemplateSchema {
      identity: reference.identity().clone(),
      version: reference.version().clone(),
      shape: input.shape().clone(),
    },
  );
  template.schemas.insert(
    node.input_schema.clone(),
    FlowTemplateSchema {
      identity: node.input_schema.clone(),
      version: reference.version().clone(),
      shape: FlowValueSchema::Object {
        fields: BTreeMap::from([(rework, FlowFieldSchema::optional(input.shape().clone()))]),
      },
    },
  );
  let [initial, rework] = node.outcomes.as_slice() else {
    return Err(ApplicationError::invalid());
  };
  template.transitions.extend([
    FlowTransition::new(
      node.key.clone(),
      initial.key.clone(),
      FlowTransitionTarget::Node(template.entry.clone()),
    ),
    FlowTransition::new(
      node.key.clone(),
      rework.key.clone(),
      FlowTransitionTarget::Terminal(rework.key.clone()),
    ),
  ]);
  template.terminals.insert(rework.key.clone(), rework.schema.clone());
  template.entry = node.key.clone();
  template.input_schema = node.input_schema.clone();
  template.nodes.insert(0, node);
  Ok(())
}

pub(super) fn without_command(template: &mut FlowDefinitionTemplate, optional: &release::OptionalCommand) {
  template.nodes.retain(|node| !optional.nodes.contains(&node.key));
  template
    .transitions
    .retain(|route| !optional.nodes.contains(route.predecessor()));
  for route in &mut template.transitions {
    if route.predecessor() == optional.route.predecessor() && route.outcome() == optional.route.outcome() {
      *route = optional.route.clone();
    }
  }
  template.terminals.remove(&optional.terminal);
}

/// Exact external inputs use declared projections, not a producer name or result vocabulary.
pub(super) fn bind_predecessor(
  template: &mut FlowDefinitionTemplate,
  predecessor: &FlowDataSchema,
  parameters: &release::Incoming,
) -> Result<(), FactoryError> {
  let invalid = || FactoryError::InvalidConfiguration {
    field: "preset incoming contract",
  };
  let schemas = template.data_schemas()?;
  for (name, mapping) in &parameters.inputs {
    let node = template
      .nodes
      .iter_mut()
      .find(|node| &node.key == name)
      .ok_or_else(invalid)?;
    let target = schemas.get(&node.input_schema).ok_or_else(invalid)?;
    let binding = FlowInputBinding::new(
      [(
        parameters.source_alias.clone(),
        FlowInputSource::Incoming {
          schema: predecessor.reference().clone(),
          path: String::new(),
        },
      )]
      .into(),
      mapping.clone(),
    )?;
    if !binding.fits_incoming(predecessor.reference(), predecessor.shape(), target) {
      return Err(invalid());
    }
    node.input_binding = binding;
  }
  for (name, predicate) in &parameters.preconditions {
    let node = template
      .nodes
      .iter_mut()
      .find(|node| &node.key == name)
      .ok_or_else(invalid)?;
    node.gate = Some(
      node
        .gate
        .take()
        .ok_or_else(invalid)?
        .with_precondition(predicate.clone())?,
    );
  }
  template.schemas.insert(
    parameters.schema_alias.clone(),
    FlowTemplateSchema {
      identity: predecessor.reference().identity().clone(),
      version: predecessor.reference().version().clone(),
      shape: predecessor.shape().clone(),
    },
  );
  Ok(())
}

/// Resolves release-local aliases; the resulting graph uses only ordinary node contracts.
pub(super) fn bind_installed_steps(
  template: &mut FlowDefinitionTemplate,
  commands: &BTreeMap<FactoryKey, FactoryPresetCommandSelection>,
  publication: &FactoryPresetPublicationSelection,
  publisher: &FactoryCandidatePublicationChoice,
  publication_node: &FactoryKey,
) -> Result<BTreeMap<FactoryKey, FlowBuildBinding>, String> {
  let schemas = template.data_schemas().map_err(|_| "/commands".to_owned())?;
  let mut builds = BTreeMap::new();
  for node in template
    .nodes
    .iter_mut()
    .filter(|node| node.kind == FlowNodeKind::BuildCommand)
  {
    let alias = node.build_profile.as_ref().ok_or_else(|| "/commands".to_owned())?;
    let path = || format!("/commands/{alias}");
    let command = commands.get(alias).ok_or_else(path)?;
    let [outcome] = node.outcomes.as_slice() else {
      return Err(path());
    };
    if command.build.result_outcome != outcome.key || command.build.result_output_kind != EvidenceOutputKind::Report {
      return Err(path());
    }
    match schemas.get(&outcome.schema) {
      Some(schema) if schema != &command.result => return Err(format!("{}/result", path())),
      Some(_) => (),
      None => {
        let reference = command.result.reference();
        template.schemas.insert(
          outcome.schema.clone(),
          FlowTemplateSchema {
            identity: reference.identity().clone(),
            version: reference.version().clone(),
            shape: command.result.shape().clone(),
          },
        );
      }
    }
    node.permissions = command.permissions.clone();
    // A selected command with an elapsed allowance sets the initial budget.
    // A denied resource has no positive allowance to use as a node budget.
    let elapsed = std::num::NonZeroU64::new(command.permissions.resources().elapsed_millis())
      .map_or(node.budget.max_elapsed_millis(), std::num::NonZeroU64::get);
    let output_bytes = command
      .permissions
      .outputs()
      .max_artifact_bytes()
      .checked_add(command.permissions.outputs().max_report_bytes())
      .ok_or_else(path)?;
    node.budget = BudgetLimit::new(
      node.budget.max_attempts(),
      elapsed,
      node.budget.max_tokens(),
      node.budget.max_cost_micro_units(),
      node.budget.max_output_bytes().max(output_bytes),
    )
    .map_err(|_| path())?;
    builds.insert(alias.clone(), command.build.clone());
  }
  let node = template
    .nodes
    .iter_mut()
    .find(|node| &node.key == publication_node)
    .ok_or_else(|| "/publication".to_owned())?;
  let original = node.action.as_ref().ok_or_else(|| "/publication".to_owned())?;
  if crate::factory::artifacts::factory_candidate_publication::updates_review_branch(original)
    && !publisher.review_branch_update
  {
    return Err("/publication/target".to_owned());
  }
  let result = node
    .outcomes
    .iter()
    .find(|outcome| outcome.kind == FlowOutcomeKind::Success)
    .ok_or_else(|| "/publication".to_owned())?;
  if publisher.outcome.key() != &result.key
    || publisher.outcome.kind() != result.kind
    || !publisher.receipt_schema.as_ref().is_some_and(|receipt| {
      schemas.get(&result.schema) == Some(receipt) && publisher.outcome.schema() == receipt.reference()
    })
  {
    return Err("/publication/result".to_owned());
  }
  if !publication
    .permissions
    .plugins()
    .any(|plugin| plugin == &publication.plugin)
    || !publisher.permissions.is_no_broader_than(&publication.permissions)
  {
    return Err("/publication/permissions".to_owned());
  }
  let mut parameters = original.parameters().clone();
  parameters["target"] = serde_json::to_value(&publication.target).map_err(|_| "/publication/target".to_owned())?;
  node.action = Some(
    FlowActionBinding::new(publication.plugin.clone(), original.action().clone(), parameters)
      .map_err(|_| "/publication".to_owned())?,
  );
  node.permissions = publication.permissions.clone();
  Ok(builds)
}
