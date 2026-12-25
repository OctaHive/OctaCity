//! Bounded composition of editable documents before immutable publication.
use crate::{
  FactoryError, FactoryInstructions, FactoryKey, FactoryRepositoryPath, FlowContextProjection, FlowDataProjection,
  FlowDefinitionTemplate, FlowExecutionPolicy, FlowGateProgram, FlowGateRule, FlowPredicate, FlowTemplateNode,
  FlowTemplateSchema, FlowTransition, FlowTransitionTarget, MAX_FLOW_DATA_BYTES, MAX_FLOW_DATA_SCHEMAS,
  MAX_FLOW_DEFINITION_EDGES, MAX_FLOW_DEFINITION_NODES, MAX_FLOW_SCHEMA_ENTRIES,
};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
  input_schema: FactoryKey,
  entry: FactoryKey,
  execution: FlowExecutionPolicy,
  parts: Vec<FactoryRepositoryPath>,
  #[serde(default)]
  terminal_routes: BTreeMap<FactoryKey, Option<FactoryKey>>,
  #[serde(default)]
  without_pools: BTreeSet<FactoryKey>,
}
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Part {
  schemas: BTreeMap<FactoryKey, FlowTemplateSchema>,
  schema_revisions: BTreeMap<FactoryKey, SchemaRevision>,
  deliverable_policies: BTreeMap<FactoryKey, crate::CandidateDeliverablePolicy>,
  nodes: Vec<FlowTemplateNode>,
  gate_programs: BTreeMap<FactoryKey, FlowGateProgram>,
  gate_bindings: BTreeMap<FactoryKey, GateBinding>,
  gate_precondition_checks: BTreeMap<FactoryKey, GatePreconditionCheck>,
  gate_priority_rules: BTreeMap<FactoryKey, Vec<FlowGateRule>>,
  node_input_constants: BTreeMap<FactoryKey, BTreeMap<FactoryKey, serde_json::Value>>,
  assignments: BTreeMap<FactoryKey, FactoryInstructions>,
  transitions: Vec<FlowTransition>,
  terminals: BTreeMap<FactoryKey, FactoryKey>,
  context_projections: Vec<FlowContextProjection>,
  data_projections: Vec<FlowDataProjection>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GateBinding {
  program: FactoryKey,
  precondition: FlowPredicate,
  #[serde(default)]
  precondition_after_checks: Vec<FlowPredicate>,
  #[serde(default)]
  precondition_failure_output: Option<crate::FlowDataMapping>,
  #[serde(default)]
  outputs: BTreeMap<FactoryKey, crate::FlowDataMapping>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct GatePreconditionCheck {
  predicates: Vec<FlowPredicate>,
  #[serde(default)]
  failure_fields: BTreeMap<FactoryKey, crate::FlowValueMapping>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SchemaRevision {
  version: FactoryKey,
  #[serde(default)]
  fields: BTreeMap<FactoryKey, crate::FlowFieldSchema>,
}
impl FlowDefinitionTemplate {
  /// Assembles explicitly listed, flat configuration parts into the same editable
  /// template consumed by `instantiate`. File and node names carry no semantics.
  ///
  /// The caller resolves portable relative paths from its chosen configuration
  /// root; the domain performs no filesystem or network access. Resolve all parts
  /// before publication: admitted runs retain only the immutable compiled closure,
  /// never mutable file references. Nested imports and silent overrides are rejected.
  /// A manifest may explicitly connect a part's terminal to a node (or remove it
  /// with `null`) and remove a named node's queue. Parts may supply missing step assignments.
  /// A named binding's `all` precondition is followed by its supplied checks.
  /// A binding with `precondition_after_checks` requires a nonempty check part.
  /// A part can replace named failure fields.
  /// A named gate binding may try additional rules before its shared program.
  /// A schema revision supplies
  /// its new version and any revised fields before schema references are expanded.
  /// Input constants add literal fields to a node's object projection without replacing its sources.
  pub fn from_manifest(
    bytes: &[u8],
    mut resolve: impl FnMut(&FactoryRepositoryPath) -> Result<Vec<u8>, FactoryError>,
  ) -> Result<Self, FactoryError> {
    if bytes.len() > MAX_FLOW_DATA_BYTES {
      return Err(invalid());
    }
    let manifest: Manifest = serde_json::from_slice(bytes).map_err(|_| invalid())?;
    if manifest.parts.is_empty() || manifest.parts.len() > MAX_FLOW_DEFINITION_NODES {
      return Err(invalid());
    }
    let mut template = Self {
      input_schema: manifest.input_schema,
      entry: manifest.entry,
      execution: manifest.execution,
      schemas: BTreeMap::new(),
      deliverable_policies: BTreeMap::new(),
      nodes: vec![],
      transitions: vec![],
      terminals: BTreeMap::new(),
      context_projections: vec![],
      data_projections: vec![],
    };
    let mut total = bytes.len();
    let mut programs = BTreeMap::new();
    let mut schema_revisions = BTreeMap::new();
    let mut gate_bindings = BTreeMap::new();
    let mut gate_precondition_checks = BTreeMap::new();
    let mut gate_priority_rules = BTreeMap::new();
    let mut node_input_constants = BTreeMap::new();
    let mut assignments = BTreeMap::new();
    let mut paths = BTreeSet::new();
    for path in manifest.parts {
      if !paths.insert(path.clone()) {
        return Err(invalid());
      }
      let bytes = resolve(&path)?;
      total = total.checked_add(bytes.len()).ok_or_else(invalid)?;
      if total > MAX_FLOW_DATA_BYTES {
        return Err(invalid());
      }
      let part: Part = serde_json::from_slice(&bytes).map_err(|_| invalid())?;
      for (key, schema) in part.schemas {
        if template.schemas.insert(key, schema).is_some() {
          return Err(invalid());
        }
      }
      for (key, revision) in part.schema_revisions {
        if schema_revisions.insert(key, revision).is_some() {
          return Err(invalid());
        }
      }
      for (key, policy) in part.deliverable_policies {
        if template.deliverable_policies.insert(key, policy).is_some() {
          return Err(invalid());
        }
      }
      for (key, program) in part.gate_programs {
        if program.has_precondition() || programs.insert(key, program).is_some() {
          return Err(invalid());
        }
      }
      for (node, binding) in part.gate_bindings {
        if gate_bindings.insert(node, binding).is_some() {
          return Err(invalid());
        }
      }
      for (node, check) in part.gate_precondition_checks {
        if gate_precondition_checks.insert(node, check).is_some() {
          return Err(invalid());
        }
      }
      for (node, rules) in part.gate_priority_rules {
        if rules.is_empty() || gate_priority_rules.insert(node, rules).is_some() {
          return Err(invalid());
        }
      }
      for (node, fields) in part.node_input_constants {
        if fields.is_empty() || node_input_constants.insert(node, fields).is_some() {
          return Err(invalid());
        }
      }
      for (node, task) in part.assignments {
        if assignments.insert(node, task).is_some() {
          return Err(invalid());
        }
      }
      for (key, schema) in part.terminals {
        if template.terminals.insert(key, schema).is_some() {
          return Err(invalid());
        }
      }
      for node in part.nodes {
        if template.nodes.iter().any(|selected| selected.key == node.key) {
          return Err(invalid());
        }
        template.nodes.push(node);
      }
      template.transitions.extend(part.transitions);
      template.context_projections.extend(part.context_projections);
      template.data_projections.extend(part.data_projections);
      if template.schemas.len() > MAX_FLOW_DATA_SCHEMAS
        || schema_revisions.len() > MAX_FLOW_DATA_SCHEMAS
        || template.deliverable_policies.len() > MAX_FLOW_SCHEMA_ENTRIES
        || programs.len() > MAX_FLOW_DEFINITION_NODES
        || gate_bindings.len() > MAX_FLOW_DEFINITION_NODES
        || gate_precondition_checks.len() > MAX_FLOW_DEFINITION_NODES
        || gate_priority_rules.len() > MAX_FLOW_DEFINITION_NODES
        || node_input_constants.len() > MAX_FLOW_DEFINITION_NODES
        || assignments.len() > MAX_FLOW_DEFINITION_NODES
        || template.nodes.len() > MAX_FLOW_DEFINITION_NODES
        || template.transitions.len() > MAX_FLOW_DEFINITION_EDGES
      {
        return Err(invalid());
      }
    }
    for (key, revision) in schema_revisions {
      let schema = template.schemas.get_mut(&key).ok_or_else(invalid)?;
      if schema.version == revision.version {
        return Err(invalid());
      }
      if !revision.fields.is_empty() {
        let crate::FlowValueSchema::Object { fields } = &mut schema.shape else {
          return Err(invalid());
        };
        fields.extend(revision.fields);
      }
      schema.version = revision.version;
    }
    for (key, mut binding) in gate_bindings {
      let node = template
        .nodes
        .iter_mut()
        .find(|node| node.key == key)
        .ok_or_else(invalid)?;
      if node.gate.is_some() || node.kind != crate::FlowNodeKind::DeterministicGate {
        return Err(invalid());
      }
      let check = gate_precondition_checks.remove(&key);
      if check.as_ref().is_some_and(|check| check.predicates.is_empty())
        || (check.is_none() && !binding.precondition_after_checks.is_empty())
      {
        return Err(FactoryError::InvalidConfiguration {
          field: "Flow gate precondition checks",
        });
      }
      if let Some(check) = check {
        let FlowPredicate::All { predicates } = &mut binding.precondition else {
          return Err(invalid());
        };
        predicates.extend(check.predicates);
        predicates.append(&mut binding.precondition_after_checks);
        if !check.failure_fields.is_empty() {
          let mut value = binding.precondition_failure_output.ok_or_else(invalid)?.value().clone();
          let crate::FlowValueMapping::Object { fields } = &mut value else {
            return Err(invalid());
          };
          for (field, mapping) in check.failure_fields {
            *fields.get_mut(&field).ok_or_else(invalid)? = mapping;
          }
          binding.precondition_failure_output = Some(crate::FlowDataMapping::new(value)?);
        }
      }
      let program = programs.get(&binding.program).ok_or_else(invalid)?;
      let mut program = program.clone().with_precondition(binding.precondition)?;
      if let Some(rules) = gate_priority_rules.remove(&key) {
        program = program.with_priority_rules(rules)?;
      }
      if let Some(mapping) = binding.precondition_failure_output {
        program = program.with_precondition_failure_output(mapping)?;
      }
      for (outcome, mapping) in binding.outputs {
        program = program.with_output_mapping(outcome, mapping)?;
      }
      node.gate = Some(program);
    }
    if !gate_precondition_checks.is_empty() || !gate_priority_rules.is_empty() {
      return Err(invalid());
    }
    for node in &mut template.nodes {
      if let Some(constants) = node_input_constants.remove(&node.key) {
        node.input_binding = node.input_binding.clone().with_constants(constants)?;
      }
      if let Some(task) = assignments.remove(&node.key) {
        if node.task.is_some() || node.kind != crate::FlowNodeKind::Reasoning {
          return Err(invalid());
        }
        node.task = Some(task);
      }
    }
    if !assignments.is_empty() || !node_input_constants.is_empty() {
      return Err(invalid());
    }
    for key in manifest.without_pools {
      template
        .nodes
        .iter_mut()
        .find(|node| node.key == key)
        .and_then(|node| node.pool.take())
        .ok_or_else(invalid)?;
    }
    for (terminal, next) in manifest.terminal_routes {
      if template.terminals.remove(&terminal).is_none()
        || next
          .as_ref()
          .is_some_and(|next| !template.nodes.iter().any(|node| &node.key == next))
        || template.transitions.iter().any(|edge| {
          edge.exhausted_terminal() == Some(&terminal)
            || (edge.target() == &FlowTransitionTarget::Terminal(terminal.clone())
              && (edge.max_repeats() != 0 || edge.starts_cycle()))
        })
      {
        return Err(invalid());
      }
      template.transitions.retain_mut(|edge| {
        if !matches!(edge.target(), FlowTransitionTarget::Terminal(key) if key == &terminal) {
          return true;
        }
        let Some(next) = &next else { return false };
        *edge = FlowTransition::new(
          edge.predecessor().clone(),
          edge.outcome().clone(),
          FlowTransitionTarget::Node(next.clone()),
        );
        true
      });
    }
    Ok(template)
  }
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Flow template manifest",
  }
}
