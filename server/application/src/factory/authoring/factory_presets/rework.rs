//! Composes the executable continuation with the existing Delivery stages.
use super::*;
use octacity_server_factory::PR_REWORK_CODER_FEEDBACK;
use octacity_server_store::PrReworkIntent;
use std::collections::BTreeMap;

const REWORK: &str = "rework";
const MATERIAL: &str = "/rework/material";
const RETAINED_MANIFEST: &str = "retained_deliverable_manifest";
const RETAINED_POINTER: &str = "/retained_deliverable_manifest";
const READY: &str = "pr_rework";
const UNAVAILABLE: &str = "pr_rework_inputs_unavailable";
const HEAD_MISMATCH: &str = "pr_rework_head_mismatch";
const VERIFIED: &str = "pr_rework_verified";

pub(super) fn bind_execution(template: &mut FlowDefinitionTemplate, publish: bool) -> Result<(), FactoryError> {
  let incoming = install_execution_schema(template, publish)?;
  let reference = incoming.reference();
  let initial = key("initial_delivery");
  let waiting = key("pr_rework_pending_execution");
  let entry = node(template, "pr_rework_entry")?;
  let entry_key = entry.key.clone();
  let route_schema = entry.input_schema.clone();
  let mut sources = BTreeMap::from([(key(REWORK), incoming_source(reference, ""))]);
  for (alias, path) in [
    ("base", "/subject/base_revision"),
    ("task", "/artifacts/task"),
    ("acceptance", "/artifacts/acceptance"),
  ] {
    sources.insert(key(alias), FlowInputSource::Work { path: path.into() });
  }
  entry.input_binding = FlowInputBinding::new(sources, mapping(pointer(""))?)?;
  entry.outcomes = vec![
    outcome(initial.clone(), FlowOutcomeKind::Success, route_schema.clone()),
    outcome(key(READY), FlowOutcomeKind::Success, key("implementation_input")),
    outcome(key(UNAVAILABLE), FlowOutcomeKind::Failure, route_schema.clone()),
    outcome(key(HEAD_MISMATCH), FlowOutcomeKind::Failure, route_schema.clone()),
  ];
  entry.gate = Some(entry_gate(initial)?);
  template
    .transitions
    .retain(|route| route.predecessor() != &entry_key || route.outcome() != &waiting);
  template.terminals.remove(&waiting);
  template.transitions.push(FlowTransition::new(
    entry_key.clone(),
    key(READY),
    FlowTransitionTarget::Node(key("implementation")),
  ));
  for reason in [UNAVAILABLE, HEAD_MISMATCH].map(key) {
    template.transitions.push(FlowTransition::new(
      entry_key.clone(),
      reason.clone(),
      FlowTransitionTarget::Terminal(reason.clone()),
    ));
    template.terminals.insert(reason, route_schema.clone());
  }
  bind_verifier_inputs(template, reference)?;
  if publish {
    bind_publication(template, &incoming)?;
  } else {
    bind_verified_terminal(template, &incoming)?;
  }
  bind_coder_corrections(template, &incoming)
}

fn entry_gate(initial: FactoryKey) -> Result<FlowGateProgram, FactoryError> {
  let head_matches = FlowPredicate::Compare {
    left: operand("/rework/head"),
    comparison: FlowComparison::Equal,
    right: operand("/base"),
  };
  let rules = vec![
    FlowGateRule {
      when: FlowPredicate::Absent { path: "/rework".into() },
      outcome: initial,
    },
    FlowGateRule {
      when: FlowPredicate::Not {
        predicate: Box::new(head_matches),
      },
      outcome: key(HEAD_MISMATCH),
    },
    FlowGateRule {
      when: exists(MATERIAL),
      outcome: key(READY),
    },
  ];
  let default_output = mapping(object([
    ("base", pointer("/base")),
    ("task", pointer("/task")),
    ("acceptance", pointer("/acceptance")),
  ]))?;
  let remediation = when_present(
    "/rework/remediation/0",
    pointer("/rework/remediation"),
    FlowValueMapping::Constant {
      value: serde_json::json!([
        "Address the authorized change request on the exact Work revision and run the project's required public checks."
      ]),
    },
  );
  let ready = object([
    ("accepted", pointer("/rework/material/accepted")),
    ("task", pointer("/task")),
    ("accepted_contract", pointer("/rework/material/accepted_contract")),
    ("test_scope", pointer("/rework/material/classes")),
    ("original_acceptance", pointer("/acceptance")),
    ("remediation", remediation),
  ]);
  let manifest = "/rework/material/retained_manifest";
  let ready = mapping(with_retained_manifest(ready, manifest, pointer(manifest))?)?;
  FlowGateProgram::new(rules, key(UNAVAILABLE))?
    .with_default_output_mapping(default_output)?
    .with_output_mapping(key(READY), ready)
}

fn install_execution_schema(
  template: &mut FlowDefinitionTemplate,
  publish: bool,
) -> Result<FlowDataSchema, FactoryError> {
  let schemas = template.data_schemas()?;
  let shape = |name| {
    schemas
      .get(&key(name))
      .map(|schema| schema.shape().clone())
      .ok_or_else(invalid)
  };
  let mut incoming = PrReworkIntent::execution_schema(
    shape("summary")?,
    shape("artifact_reference")?,
    shape("protected_test_scope")?,
  )?;
  if publish {
    let FlowValueSchema::Object { mut fields } = incoming.shape().clone() else {
      return Err(invalid());
    };
    fields.insert(
      key("native_repository"),
      FlowFieldSchema::required(FlowValueSchema::String {
        min_bytes: 1,
        max_bytes: octacity_server_factory::MAX_EXTERNAL_WORK_IDENTITY_BYTES,
      }),
    );
    incoming = FlowDataSchema::new(
      incoming.reference().identity().clone(),
      incoming.reference().version().clone(),
      FlowValueSchema::Object { fields },
    )?;
  }
  let reference = incoming.reference();
  template.schemas.insert(
    reference.identity().clone(),
    FlowTemplateSchema {
      identity: reference.identity().clone(),
      version: reference.version().clone(),
      shape: incoming.shape().clone(),
    },
  );
  let entry_schema = template.schemas.get_mut(&key("pr_rework_route")).ok_or_else(invalid)?;
  let FlowValueSchema::Object { fields } = &mut entry_schema.shape else {
    return Err(invalid());
  };
  fields.insert(
    key(REWORK),
    FlowFieldSchema::optional(FlowValueSchema::Reference {
      schema: reference.identity().clone(),
    }),
  );
  fields.insert(key("base"), FlowFieldSchema::required(shape_from(&incoming, "head")?));
  for field in ["task", "acceptance"] {
    fields.insert(key(field), FlowFieldSchema::required(shape("artifact_reference")?));
  }
  entry_schema.version = reference.version().clone();
  Ok(incoming)
}

/// Rebind exact incoming references after the Issue editor specializes Summary.
pub(super) fn bind_issue_schema(template: &mut FlowDefinitionTemplate) -> Result<(), FactoryError> {
  let alias = key(octacity_server_store::PR_REWORK_SOURCE);
  let Some(existing) = template.schemas.get(&alias) else {
    return Ok(());
  };
  if existing.version.as_str() != octacity_server_store::PR_REWORK_EXECUTION_VERSION {
    return Ok(());
  }
  let old = FlowDataSchema::new(
    existing.identity.clone(),
    existing.version.clone(),
    existing.shape.clone(),
  )?;
  let incoming = install_execution_schema(template, PrReworkIntent::publishes_branch(&old))?;
  let reference = incoming.reference();
  if old.reference() != reference {
    for node in &mut template.nodes {
      let mut sources = node.input_binding.sources().clone();
      for source in sources.values_mut() {
        match source {
          FlowInputSource::Incoming { schema, .. }
          | FlowInputSource::OptionalIncoming { schema, .. }
          | FlowInputSource::RecordUnlessIncoming { schema, .. }
            if schema == old.reference() =>
          {
            *schema = reference.clone();
          }
          _ => {}
        }
      }
      node.input_binding = FlowInputBinding::new(sources, node.input_binding.mapping().clone())?;
    }
  }
  Ok(())
}

fn bind_publication(template: &mut FlowDefinitionTemplate, incoming: &FlowDataSchema) -> Result<(), FactoryError> {
  let alias = key("pull_request_update_receipt");
  let receipt = crate::factory::artifacts::factory_candidate_publication::review_branch_receipt_shape(
    template
      .schemas
      .get(&key("pull_request_receipt"))
      .ok_or_else(invalid)?
      .shape
      .clone(),
  )?;
  template.schemas.insert(
    alias.clone(),
    FlowTemplateSchema {
      identity: key("factory.ticket-delivery.pull-request-update-receipt"),
      version: key("v1"),
      shape: receipt,
    },
  );
  let input_alias = node(template, "publish_pull_request")?.input_schema.clone();
  let input = template.schemas.get_mut(&input_alias).ok_or_else(invalid)?;
  let FlowValueSchema::Object { fields } = &mut input.shape else {
    return Err(invalid());
  };
  fields.insert(
    key("pr_publication"),
    FlowFieldSchema::optional(shape_from(incoming, "publication")?),
  );
  input.version = key("pr-rework-v1");
  let publisher = node(template, "publish_pull_request")?;
  let mut sources = publisher.input_binding.sources().clone();
  let mut selected = object_fields(publisher.input_binding.mapping().value())?;
  sources.insert(
    key("pr_publication"),
    incoming_source(incoming.reference(), "/publication"),
  );
  selected.insert(key("pr_publication"), pointer("/pr_publication"));
  publisher.input_binding = FlowInputBinding::new(
    sources,
    mapping(when_present(
      "/pr_publication",
      FlowValueMapping::Object { fields: selected },
      publisher.input_binding.mapping().value().clone(),
    ))?,
  )?;
  let action = publisher.action.as_ref().ok_or_else(invalid)?;
  let mut parameters = action.parameters().clone();
  let result = key("reworked");
  parameters["rework_outcome"] = serde_json::json!(result);
  publisher.action = Some(FlowActionBinding::new(
    action.plugin().clone(),
    action.action().clone(),
    parameters,
  )?);
  publisher
    .outcomes
    .push(outcome(result.clone(), FlowOutcomeKind::Success, alias.clone()));
  let publisher_key = publisher.key.clone();
  let terminal = key("pull_request_updated");
  template.transitions.push(FlowTransition::new(
    publisher_key,
    result,
    FlowTransitionTarget::Terminal(terminal.clone()),
  ));
  template.terminals.insert(terminal, alias);
  Ok(())
}

fn bind_verifier_inputs(
  template: &mut FlowDefinitionTemplate,
  reference: &ImmutableReference,
) -> Result<(), FactoryError> {
  let validation = node(template, "protected_validation")?;
  let mut sources = validation.input_binding.sources().clone();
  let mut fields = object_fields(validation.input_binding.mapping().value())?;
  sources.insert(key(REWORK), incoming_source(reference, ""));
  for (alias, field, alternate) in [
    ("tests", "protected_inventory", "/rework/material/inventory"),
    ("coverage", "classes", "/rework/material/classes"),
    (
      "accepted_contract",
      "accepted_contract",
      "/rework/material/accepted_contract",
    ),
  ] {
    let source = sources.get_mut(&key(alias)).ok_or_else(invalid)?;
    let FlowInputSource::Record {
      node,
      outcome,
      view,
      path,
    } = source.clone()
    else {
      return Err(invalid());
    };
    *source = FlowInputSource::RecordUnlessIncoming {
      schema: reference.clone(),
      unless_path: "/material".into(),
      node,
      outcome,
      view,
      path,
    };
    let field = fields.get_mut(&key(field)).ok_or_else(invalid)?;
    *field = when_present(MATERIAL, pointer(alternate), field.clone());
  }
  validation.input_binding = FlowInputBinding::new(sources, mapping(FlowValueMapping::Object { fields })?)?;
  Ok(())
}

fn bind_verified_terminal(
  template: &mut FlowDefinitionTemplate,
  incoming: &FlowDataSchema,
) -> Result<(), FactoryError> {
  let validation = node(template, "protected_validation_gate")?;
  let mut sources = validation.input_binding.sources().clone();
  let mut with_head = object_fields(validation.input_binding.mapping().value())?;
  sources.insert(key("pr_head"), incoming_source(incoming.reference(), "/head"));
  with_head.insert(key("pr_head"), pointer("/pr_head"));
  validation.input_binding = FlowInputBinding::new(
    sources,
    mapping(when_present(
      "/pr_head",
      FlowValueMapping::Object { fields: with_head },
      validation.input_binding.mapping().value().clone(),
    ))?,
  )?;
  let program = validation.gate.take().ok_or_else(invalid)?;
  let passed = program
    .rules()
    .iter()
    .find(|rule| rule.outcome == key("passed"))
    .ok_or_else(invalid)?
    .when
    .clone();
  let passed_schema = validation
    .outcomes
    .iter()
    .find(|outcome| outcome.key == key("passed"))
    .ok_or_else(invalid)?
    .schema
    .clone();
  validation.outcomes.push(outcome(
    key("rework_verified"),
    FlowOutcomeKind::Success,
    passed_schema.clone(),
  ));
  validation.gate = Some(program.with_priority_rules(vec![FlowGateRule {
    when: FlowPredicate::All {
      predicates: vec![exists("/pr_head"), passed],
    },
    outcome: key("rework_verified"),
  }])?);
  let schema = template
    .schemas
    .get_mut(&key("protected_validation_gate_input"))
    .ok_or_else(invalid)?;
  let FlowValueSchema::Object { fields } = &mut schema.shape else {
    return Err(invalid());
  };
  fields.insert(key("pr_head"), FlowFieldSchema::optional(shape_from(incoming, "head")?));
  schema.version = key("pr-rework-v1");
  template.transitions.push(FlowTransition::new(
    key("protected_validation_gate"),
    key("rework_verified"),
    FlowTransitionTarget::Terminal(key(VERIFIED)),
  ));
  template.terminals.insert(key(VERIFIED), passed_schema);
  Ok(())
}

fn bind_coder_corrections(
  template: &mut FlowDefinitionTemplate,
  incoming: &FlowDataSchema,
) -> Result<(), FactoryError> {
  let schema = template
    .schemas
    .get_mut(&key("implementation_input"))
    .ok_or_else(invalid)?;
  let FlowValueSchema::Object { fields } = &mut schema.shape else {
    return Err(invalid());
  };
  fields.insert(
    key(PR_REWORK_CODER_FEEDBACK),
    FlowFieldSchema::optional(shape_from(incoming, "remediation")?),
  );
  let FlowValueSchema::Object { fields } = shape_from(incoming, "material")? else {
    return Err(invalid());
  };
  let manifest = fields
    .get(&key("retained_manifest"))
    .ok_or_else(invalid)?
    .value()
    .clone();
  let FlowValueSchema::Object { fields } = &mut schema.shape else {
    return Err(invalid());
  };
  fields.insert(key(RETAINED_MANIFEST), FlowFieldSchema::optional(manifest));
  schema.version = key("pr-rework-v1");
  let feedback_path = format!("/{PR_REWORK_CODER_FEEDBACK}");
  let coder = node(template, "implementation")?;
  coder.context_binding = Some(
    coder
      .context_binding
      .take()
      .ok_or_else(invalid)?
      .with_capture_on_work_base(feedback_path.clone())?
      .with_retained_deliverable_manifest(RETAINED_POINTER.into())?,
  );
  let correction = node(template, "implementation_rework_entry")?;
  let mut sources = correction.input_binding.sources().clone();
  let mut with_pr_remediation = object_fields(correction.input_binding.mapping().value())?;
  with_pr_remediation.insert(key(PR_REWORK_CODER_FEEDBACK), pointer(&feedback_path));
  sources.insert(
    key(PR_REWORK_CODER_FEEDBACK),
    incoming_source(incoming.reference(), "/remediation"),
  );
  correction.input_binding = FlowInputBinding::new(
    sources,
    mapping(when_present(
      &feedback_path,
      with_retained_manifest(
        FlowValueMapping::Object {
          fields: with_pr_remediation,
        },
        "/original/retained_deliverable_manifest",
        pointer("/original/retained_deliverable_manifest"),
      )?,
      correction.input_binding.mapping().value().clone(),
    ))?,
  )?;
  Ok(())
}

fn with_retained_manifest(
  base: FlowValueMapping,
  path: &str,
  reference: FlowValueMapping,
) -> Result<FlowValueMapping, FactoryError> {
  let mut fields = object_fields(&base)?;
  fields.insert(key(RETAINED_MANIFEST), reference);
  Ok(when_present(path, FlowValueMapping::Object { fields }, base))
}

fn node<'a>(template: &'a mut FlowDefinitionTemplate, name: &str) -> Result<&'a mut FlowTemplateNode, FactoryError> {
  template
    .nodes
    .iter_mut()
    .find(|node| node.key.as_str() == name)
    .ok_or_else(invalid)
}

fn incoming_source(reference: &ImmutableReference, path: &str) -> FlowInputSource {
  FlowInputSource::OptionalIncoming {
    schema: reference.clone(),
    path: path.into(),
  }
}

fn pointer(path: &str) -> FlowValueMapping {
  FlowValueMapping::Pointer { path: path.into() }
}

fn operand(path: &str) -> FlowOperand {
  FlowOperand::Path { path: path.into() }
}

fn exists(path: &str) -> FlowPredicate {
  FlowPredicate::Exists { operand: operand(path) }
}

fn object<const N: usize>(fields: [(&str, FlowValueMapping); N]) -> FlowValueMapping {
  FlowValueMapping::Object {
    fields: fields.into_iter().map(|(name, value)| (key(name), value)).collect(),
  }
}

fn object_fields(value: &FlowValueMapping) -> Result<BTreeMap<FactoryKey, FlowValueMapping>, FactoryError> {
  let FlowValueMapping::Object { fields } = value else {
    return Err(invalid());
  };
  Ok(fields.clone())
}

fn mapping(value: FlowValueMapping) -> Result<FlowDataMapping, FactoryError> {
  FlowDataMapping::new(value)
}

fn when_present(path: &str, then: FlowValueMapping, otherwise: FlowValueMapping) -> FlowValueMapping {
  FlowValueMapping::IfPresent {
    path: path.into(),
    then: Box::new(then),
    otherwise: Box::new(otherwise),
  }
}

fn outcome(key: FactoryKey, kind: FlowOutcomeKind, schema: FactoryKey) -> FlowTemplateOutcome {
  FlowTemplateOutcome {
    key,
    kind,
    schema,
    public_result: false,
    issue_presentation: None,
    issue_fields: None,
  }
}

fn shape_from(schema: &FlowDataSchema, field: &str) -> Result<FlowValueSchema, FactoryError> {
  let FlowValueSchema::Object { fields } = schema.shape() else {
    return Err(invalid());
  };
  fields
    .get(&key(field))
    .map(|shape| shape.value().clone())
    .ok_or_else(invalid)
}

fn key(name: &str) -> FactoryKey {
  FactoryKey::new(name).expect("bundled rework contract key")
}

fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Delivery rework preset",
  }
}
