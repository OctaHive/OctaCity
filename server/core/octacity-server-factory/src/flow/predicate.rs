use crate::{
  FactoryDigest, FactoryError, FactoryKey, FlowDataMapping, FlowDataSchema, FlowDefinition, FlowGateBinding,
  FlowNodeDefinition, FlowNodeInput, FlowNodeKind, FlowNodeRecord, FlowPayload, FlowRecordObservation,
  ImmutableReference, MAX_FLOW_GATE_PARAMETER_BYTES, NodeAttempt, NodeExecutionIdentity,
};
use octacity_server_domain::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

const MAX_RULES: usize = 64;
const MAX_DEPTH: usize = 16;
const MAX_PREDICATES: usize = 128;
/// Maximum UTF-8 bytes in an RFC 6901 pointer shared by Flow predicates and data mappings.
pub const MAX_FLOW_POINTER_BYTES: usize = 256;
// Hard CPU ceiling across every rule, including nested rescans of root arrays.
pub(super) const MAX_EVALUATION_STEPS: usize = 16_384;
const POLICY: &str = "factory.declarative-gate";

/// Safe failure of a bounded typed predicate, without retaining criterion values.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowPredicateFailure {
  /// A referenced observation or enclosing item is absent.
  MissingInput,
  /// Observed values do not support the declared operation; no coercion is applied.
  InvalidType,
  /// The shared finite computation allowance has been consumed.
  EvaluationBoundExceeded,
}

/// Bounded array or boolean collection aggregation; missing facts stay unknown.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowQuantifier {
  /// At least one known true observation, with no unknown operands.
  Any,
  /// Every observation is known true; empty collections remain unknown.
  Every,
}
impl FlowQuantifier {
  fn aggregate(
    self,
    values: impl Iterator<Item = Result<bool, FlowPredicateFailure>>,
  ) -> Result<bool, FlowPredicateFailure> {
    let mut seen = false;
    let mut result = self == Self::Every;
    for value in values {
      let value = value?;
      seen = true;
      match self {
        Self::Any => result |= value,
        Self::Every => result &= value,
      }
    }
    seen.then_some(result).ok_or(FlowPredicateFailure::InvalidType)
  }
}

/// One typed comparison, without string/number coercion.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FlowComparison {
  /// Exact scalar equality.
  Equal,
  /// Exact bounded JSON equality, including all fields and ordered collection members.
  /// Inputs and literals have already passed their schema and encoded size ceilings.
  ExactValue,
  /// Structural membership of a named field in an object. Missing fields are known false;
  /// missing operands and non-object observations remain unknown.
  HasKey,
  /// Portable repository path equality or descendant membership, by components.
  /// This comparison grants no filesystem authority.
  RepositoryPathWithin,
  /// Membership in an explicitly selected list of portable repository roots.
  /// Invalid roots remain unknown; every root consumes the shared evaluation budget.
  RepositoryPathWithinAny,
  /// Signed integer ordering.
  Greater,
  /// Signed integer ordering including equality.
  LessOrEqual,
}

/// An observation in the projected input or a frozen configuration literal.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "source", deny_unknown_fields)]
pub enum FlowOperand {
  /// Authoritative owner observation time in Unix milliseconds; unavailable provider input cannot supply it.
  ObservationTime,
  /// RFC 6901 pointer into the schema-validated input.
  Path {
    /// Pointer into the root projected document.
    path: String,
  },
  /// RFC 6901 pointer into the item of the enclosing array quantifier.
  Item {
    /// Pointer relative to the current item, without parent access.
    path: String,
  },
  /// Operator-owned scalar constant.
  Literal {
    /// Exact configured value.
    value: Value,
  },
}

/// Bounded declarative condition; it cannot execute code or grant permissions.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case", tag = "operation", deny_unknown_fields)]
pub enum FlowPredicate {
  /// Explicit absence of an optional field in the schema-validated root input.
  /// Unlike negating an unknown observation, this tests the document's structure.
  Absent {
    /// RFC 6901 pointer whose optional value must be absent.
    path: String,
  },
  /// Typed comparison between two operands.
  Compare {
    /// Left observation or constant.
    left: FlowOperand,
    /// Operation without coercion.
    comparison: FlowComparison,
    /// Right observation or constant.
    right: FlowOperand,
  },
  /// Requires every configured child condition.
  All {
    /// Non-empty ordered child conditions.
    predicates: Vec<FlowPredicate>,
  },
  /// Requires at least one true child, with no missing operands.
  Any {
    /// Non-empty ordered child conditions.
    predicates: Vec<FlowPredicate>,
  },
  /// Aggregates one configured condition over a bounded projected array.
  ForEach {
    /// Array observation in the projected document or enclosing item.
    collection: FlowOperand,
    /// Finite aggregation rule.
    quantifier: FlowQuantifier,
    /// Condition with access to each item.
    predicate: Box<FlowPredicate>,
  },
  /// Negates a known condition; missing or mistyped operands remain unknown.
  Not {
    /// Condition whose known result is inverted.
    predicate: Box<FlowPredicate>,
  },
  /// Confirms an operand is present; absence remains unknown under negation.
  Exists {
    /// Projected observation or configured constant.
    operand: FlowOperand,
  },
}

/// Ordered condition and one finite outcome declared by the containing node.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FlowGateRule {
  /// Condition evaluated on the explicitly projected input.
  pub when: FlowPredicate,
  /// Declared outcome selected when the condition holds.
  pub outcome: FactoryKey,
}

/// Frozen finite rules evaluated in order, with an explicit fallback.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(try_from = "ProgramWire")]
pub struct FlowGateProgram {
  #[serde(default, skip_serializing_if = "Option::is_none")]
  precondition: Option<FlowPredicate>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  precondition_failure_output: Option<FlowDataMapping>,
  rules: Vec<FlowGateRule>,
  fallback: FactoryKey,
  #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
  outputs: BTreeMap<FactoryKey, FlowDataMapping>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  default_output: Option<FlowDataMapping>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgramWire {
  #[serde(default)]
  precondition: Option<FlowPredicate>,
  #[serde(default)]
  precondition_failure_output: Option<FlowDataMapping>,
  rules: Vec<FlowGateRule>,
  fallback: FactoryKey,
  #[serde(default)]
  outputs: BTreeMap<FactoryKey, FlowDataMapping>,
  #[serde(default)]
  default_output: Option<FlowDataMapping>,
}
impl TryFrom<ProgramWire> for FlowGateProgram {
  type Error = FactoryError;
  fn try_from(wire: ProgramWire) -> Result<Self, Self::Error> {
    let mut program = Self::new(wire.rules, wire.fallback)?;
    if let Some(precondition) = wire.precondition {
      program = program.with_precondition(precondition)?;
    }
    program.precondition_failure_output = wire.precondition_failure_output;
    program.validate_bytes()?;
    if let Some(mapping) = wire.default_output {
      program = program.with_default_output_mapping(mapping)?;
    }
    for (outcome, mapping) in wire.outputs {
      program = program.with_output_mapping(outcome, mapping)?;
    }
    Ok(program)
  }
}
impl FlowGateProgram {
  /// Declared rules in their configured evaluation order.
  #[must_use]
  pub fn rules(&self) -> &[FlowGateRule] {
    &self.rules
  }
  /// Adds higher-priority rules while retaining every mapped outcome of the shared program.
  pub(super) fn with_priority_rules(mut self, mut rules: Vec<FlowGateRule>) -> Result<Self, FactoryError> {
    if rules.len().saturating_add(self.rules.len()) > MAX_RULES {
      return Err(invalid());
    }
    rules.append(&mut self.rules);
    self.rules = rules;
    self.validate_bytes()?;
    Ok(self)
  }
  pub(super) fn has_precondition(&self) -> bool {
    self.precondition.is_some() || self.precondition_failure_output.is_some()
  }
  /// Requires one shared bounded predicate before selecting any routing rule.
  /// A false or unknown condition selects the explicit fallback; total predicate
  /// and evaluation ceilings include both this condition and every rule.
  pub fn with_precondition(mut self, precondition: FlowPredicate) -> Result<Self, FactoryError> {
    self.precondition = Some(precondition);
    self.validate_bytes()?;
    Ok(self)
  }
  /// Selects the record to retain when the bound precondition cannot be verified.
  pub(super) fn with_precondition_failure_output(mut self, mapping: FlowDataMapping) -> Result<Self, FactoryError> {
    self.precondition_failure_output = Some(mapping);
    self.validate_bytes()?;
    Ok(self)
  }
  /// Shares one bounded mapping across declared outcomes without an explicit override.
  /// Output shape is still checked against the selected outcome's exact schema.
  pub fn with_default_output_mapping(mut self, mapping: FlowDataMapping) -> Result<Self, FactoryError> {
    self.default_output = Some(mapping);
    self.validate_bytes()?;
    Ok(self)
  }
  /// Freezes explicit output fields for one rule or fallback outcome.
  pub fn with_output_mapping(mut self, outcome: FactoryKey, mapping: FlowDataMapping) -> Result<Self, FactoryError> {
    if outcome != self.fallback && !self.rules.iter().any(|rule| rule.outcome == outcome) {
      return Err(invalid());
    }
    self.outputs.insert(outcome, mapping);
    self.validate_bytes()?;
    Ok(self)
  }
  /// Reports whether every reachable outcome explicitly selects its result data.
  /// Predicate-only programs remain valid for selection; execution needs a record mapping.
  pub fn has_complete_output_mapping(&self) -> bool {
    self.default_output.is_some()
      || self
        .rules
        .iter()
        .map(|rule| &rule.outcome)
        .chain(std::iter::once(&self.fallback))
        .all(|outcome| self.outputs.contains_key(outcome))
  }
  /// Executes the exact declared program and mapping into a common immutable record.
  ///
  /// The caller commits the returned record with its ordinary fenced completion;
  /// this pure operation grants no readiness and performs no external action.
  pub fn record(
    &self,
    input: &FlowNodeInput,
    attempt: &NodeAttempt,
    definition: &FlowDefinition,
    schema: &FlowDataSchema,
    at: Timestamp,
  ) -> Result<FlowNodeRecord, FactoryError> {
    let node = definition.node(input.node()).ok_or_else(invalid)?;
    if &Self::from_node(node)? != self {
      return Err(invalid());
    }
    let (outcome, precondition_passed) = self.select_with_time(input.payload(), Some(Value::from(at.unix_millis())))?;
    if node
      .outcome(outcome)
      .is_none_or(|declared| declared.schema() != schema.reference())
    {
      return Err(invalid());
    }
    let payload = self
      .output_mapping(outcome, precondition_passed)
      .ok_or_else(invalid)?
      .project(input.payload(), schema)?;
    FlowNodeRecord::new(
      input,
      attempt,
      definition,
      FlowRecordObservation {
        outcome: outcome.clone(),
        payload,
        producer: NodeExecutionIdentity::BuiltIn,
        observed_at: at,
      },
    )
  }
  /// Binds the finite program to this exact built-in evaluator contract.
  pub fn binding(&self) -> Result<FlowGateBinding, FactoryError> {
    FlowGateBinding::new(policy_reference()?, serde_json::to_value(self).map_err(|_| invalid())?)
  }
  /// Validates the pinned evaluator and every declared rule/fallback outcome.
  pub fn from_node(node: &FlowNodeDefinition) -> Result<Self, FactoryError> {
    if node.kind() != FlowNodeKind::DeterministicGate {
      return Err(invalid());
    }
    let program = Self::from_binding(node.gate().ok_or_else(invalid)?)?;
    program.validate_outcomes(node)?;
    Ok(program)
  }

  /// Explains a recorded fallback when the deadline was the blocking precondition.
  /// Replay uses the same input, time and budget. Only ordering comparisons of
  /// the named deadline against observation time receive a hypothetical fresh value.
  #[must_use]
  pub fn expired_deadline_blocks(
    binding: &FlowGateBinding,
    outcome: &FactoryKey,
    input: &Value,
    path: &str,
    observed_at: Timestamp,
  ) -> bool {
    let now = observed_at.unix_millis();
    let Some(expires_at) = input.pointer(path).and_then(Value::as_i64) else {
      return false;
    };
    if expires_at > now {
      return false;
    }
    let Ok(program) = Self::from_binding(binding) else {
      return false;
    };
    let Some(precondition) = program.precondition.filter(|_| &program.fallback == outcome) else {
      return false;
    };
    let Some(fresh_until) = now.checked_add(1).map(Value::from) else {
      return false;
    };
    let time = Value::from(now);
    let inputs = PredicateInput {
      root: input,
      at: Some(&time),
      fresh_deadline: None,
    };
    let mut original_budget = MAX_EVALUATION_STEPS;
    let mut diagnostic_budget = MAX_EVALUATION_STEPS;
    precondition.evaluate_with_inputs(inputs, None, &mut original_budget) == Ok(false)
      && precondition.evaluate_with_inputs(
        PredicateInput {
          fresh_deadline: Some((path, &fresh_until)),
          ..inputs
        },
        None,
        &mut diagnostic_budget,
      ) == Ok(true)
  }

  fn from_binding(binding: &FlowGateBinding) -> Result<Self, FactoryError> {
    if binding.policy() != &policy_reference()? {
      return Err(invalid());
    }
    serde_json::from_value(binding.parameters().clone()).map_err(|_| invalid())
  }

  /// Checks every mapping that can produce a field of the declared outcome.
  pub fn outcome_selects_only(&self, outcome: &FactoryKey, path: &str, check: &mut impl FnMut(&str) -> bool) -> bool {
    let output = self.outputs.get(outcome).or(self.default_output.as_ref());
    let failed = (outcome == &self.fallback)
      .then_some(self.precondition_failure_output.as_ref())
      .flatten();
    output.is_some_and(|mapping| mapping.selects_only(path, check))
      && failed.is_none_or(|mapping| mapping.selects_only(path, check))
  }

  /// Resolves the selected output field through the gate's frozen input and observation time.
  pub fn recorded_output_sources(&self, record: &FlowNodeRecord, path: &str) -> Result<Vec<String>, FactoryError> {
    let input = record.input().payload();
    let at = Value::from(record.observed_at().unix_millis());
    let (outcome, precondition_passed) = self.select_with_time(input, Some(at))?;
    if outcome != record.outcome() {
      return Err(invalid());
    }
    self
      .output_mapping(outcome, precondition_passed)
      .map(|mapping| mapping.selected_source_paths(input.value(), path))
      .ok_or_else(invalid)
  }

  fn output_mapping(&self, outcome: &FactoryKey, precondition_passed: bool) -> Option<&FlowDataMapping> {
    let failure_output = if precondition_passed {
      None
    } else {
      self.precondition_failure_output.as_ref()
    };
    failure_output
      .or_else(|| self.outputs.get(outcome))
      .or(self.default_output.as_ref())
  }

  pub(crate) fn validate_outcomes(&self, node: &FlowNodeDefinition) -> Result<(), FactoryError> {
    if node.outcome(&self.fallback).is_none() || self.rules.iter().any(|rule| node.outcome(&rule.outcome).is_none()) {
      return Err(invalid());
    }
    Ok(())
  }
  /// Validates and freezes rules; thresholds and logical names come from configuration.
  pub fn new(rules: Vec<FlowGateRule>, fallback: FactoryKey) -> Result<Self, FactoryError> {
    if rules.len() > MAX_RULES {
      return Err(invalid());
    }
    let program = Self {
      precondition: None,
      precondition_failure_output: None,
      rules,
      fallback,
      outputs: BTreeMap::new(),
      default_output: None,
    };
    program.validate_bytes()?;
    Ok(program)
  }
  fn validate_bytes(&self) -> Result<(), FactoryError> {
    if self.precondition.is_none() && self.precondition_failure_output.is_some() {
      return Err(invalid());
    }
    validate_predicates(self.precondition.iter().chain(self.rules.iter().map(|rule| &rule.when)))?;
    if serde_json::to_vec(self).map_err(|_| invalid())?.len() > MAX_FLOW_GATE_PARAMETER_BYTES {
      return Err(invalid());
    }
    Ok(())
  }
  /// Selects the first matching rule or the explicit fallback, without lifecycle authority.
  pub fn select(&self, input: &FlowPayload) -> Result<FactoryKey, FactoryError> {
    self.select_with_time(input, None).map(|(outcome, _)| outcome.clone())
  }
  /// Evaluates configured temporal rules against the authoritative owner observation time.
  pub fn select_at(&self, input: &FlowPayload, at: Timestamp) -> Result<FactoryKey, FactoryError> {
    self
      .select_with_time(input, Some(Value::from(at.unix_millis())))
      .map(|(outcome, _)| outcome.clone())
  }
  // The fallback can be reached with or without a verified precondition.
  fn select_with_time(&self, input: &FlowPayload, at: Option<Value>) -> Result<(&FactoryKey, bool), FactoryError> {
    let mut remaining = MAX_EVALUATION_STEPS;
    if let Some(precondition) = &self.precondition {
      let matched = precondition
        .evaluate(input.value(), None, at.as_ref(), &mut remaining)
        .ok();
      if remaining == 0 {
        return Err(invalid());
      }
      if matched != Some(true) {
        return Ok((&self.fallback, false));
      }
    }
    for rule in &self.rules {
      let matched = rule
        .when
        .evaluate(input.value(), None, at.as_ref(), &mut remaining)
        .ok();
      if remaining == 0 {
        return Err(invalid());
      }
      if matched == Some(true) {
        return Ok((&rule.outcome, true));
      }
    }
    Ok((&self.fallback, true))
  }
}
pub(super) fn validate_binding(node: &FlowNodeDefinition) -> Result<(), FactoryError> {
  configured_program(node).map(|_| ())
}
pub(super) fn configured_program(node: &FlowNodeDefinition) -> Result<Option<FlowGateProgram>, FactoryError> {
  if node
    .gate()
    .is_some_and(|binding| binding.policy().identity().as_str() == POLICY)
  {
    return FlowGateProgram::from_node(node).map(Some);
  }
  Ok(None)
}
fn policy_reference() -> Result<ImmutableReference, FactoryError> {
  Ok(ImmutableReference::new(
    FactoryKey::new(POLICY)?,
    FactoryKey::new("v1")?,
    FactoryDigest::sha256(
      "octacity.factory.declarative-gate-contract.v1",
      &[b"ordered-rules;typed-scalars;missing-unknown;bounded-quantifiers;explicit-fallback;owner-observation-time;default-output-with-exact-overrides;portable-repository-path-containment;bounded-repository-root-list;fail-closed-shared-precondition;16384-steps"],
    ),
  ))
}
impl FlowOperand {
  fn validate(&self, in_item: bool) -> Result<(), FactoryError> {
    if matches!(self, Self::Item { .. }) && !in_item {
      return Err(invalid());
    }
    match self {
      Self::Path { path } | Self::Item { path } => validate_pointer(path)?,
      Self::Literal { value } if !scalar_literal(value) => return Err(invalid()),
      Self::Literal { .. } | Self::ObservationTime => (),
    }
    Ok(())
  }
  fn resolve<'a>(
    &'a self,
    root: &'a Value,
    item: Option<&'a Value>,
    at: Option<&'a Value>,
  ) -> Result<&'a Value, FlowPredicateFailure> {
    match self {
      Self::ObservationTime => at,
      Self::Path { path } => root.pointer(path),
      Self::Item { path } => item.and_then(|item| item.pointer(path)),
      Self::Literal { value } => Some(value),
    }
    .ok_or(FlowPredicateFailure::MissingInput)
  }
}
fn scalar_literal(value: &Value) -> bool {
  !value.is_object() && !value.is_array() && (!value.is_number() || value.as_i64().is_some())
}
pub(super) fn validate_pointer(path: &str) -> Result<(), FactoryError> {
  if path.len() > MAX_FLOW_POINTER_BYTES || (!path.is_empty() && !path.starts_with('/')) {
    return Err(invalid());
  }
  let mut bytes = path.bytes();
  while let Some(byte) = bytes.next() {
    if byte == b'~' && !matches!(bytes.next(), Some(b'0' | b'1')) {
      return Err(invalid());
    }
  }
  Ok(())
}
// Shared structural bounds; consumers retain their own result and missing-data semantics.
pub(super) fn validate_predicates<'a>(
  predicates: impl IntoIterator<Item = &'a FlowPredicate>,
) -> Result<(), FactoryError> {
  let mut count = 0;
  for predicate in predicates {
    predicate.validate(0, &mut count, false)?;
  }
  Ok(())
}
#[derive(Clone, Copy)]
struct PredicateInput<'a> {
  root: &'a Value,
  at: Option<&'a Value>,
  fresh_deadline: Option<(&'a str, &'a Value)>,
}

impl FlowPredicate {
  fn validate(&self, depth: usize, count: &mut usize, in_item: bool) -> Result<(), FactoryError> {
    *count += 1;
    if depth > MAX_DEPTH || *count > MAX_PREDICATES {
      return Err(invalid());
    }
    match self {
      Self::All { predicates } | Self::Any { predicates } => {
        if predicates.is_empty() {
          return Err(invalid());
        }
        for predicate in predicates {
          predicate.validate(depth + 1, count, in_item)?;
        }
      }
      Self::ForEach {
        collection, predicate, ..
      } => {
        if let FlowOperand::Literal {
          value: Value::Array(values),
        } = collection
        {
          if values.is_empty()
            || values.len() > usize::from(crate::MAX_FLOW_SCHEMA_ITEMS)
            || !values.iter().all(scalar_literal)
          {
            return Err(invalid());
          }
        } else {
          collection.validate(in_item)?;
        }
        predicate.validate(depth + 1, count, true)?;
      }
      Self::Not { predicate } => predicate.validate(depth + 1, count, in_item)?,
      Self::Exists { operand } => operand.validate(in_item)?,
      Self::Absent { path } => validate_pointer(path)?,
      Self::Compare { left, right, .. } => {
        left.validate(in_item)?;
        right.validate(in_item)?;
      }
    }
    Ok(())
  }
  pub(super) fn evaluate(
    &self,
    root: &Value,
    item: Option<&Value>,
    at: Option<&Value>,
    remaining: &mut usize,
  ) -> Result<bool, FlowPredicateFailure> {
    self.evaluate_with_inputs(
      PredicateInput {
        root,
        at,
        fresh_deadline: None,
      },
      item,
      remaining,
    )
  }

  fn evaluate_with_inputs(
    &self,
    inputs: PredicateInput<'_>,
    item: Option<&Value>,
    remaining: &mut usize,
  ) -> Result<bool, FlowPredicateFailure> {
    let PredicateInput { root, at, .. } = inputs;
    *remaining = remaining
      .checked_sub(1)
      .ok_or(FlowPredicateFailure::EvaluationBoundExceeded)?;
    match self {
      Self::All { predicates } => FlowQuantifier::Every.aggregate(
        predicates
          .iter()
          .map(|predicate| predicate.evaluate_with_inputs(inputs, item, remaining)),
      ),
      Self::Any { predicates } => FlowQuantifier::Any.aggregate(
        predicates
          .iter()
          .map(|predicate| predicate.evaluate_with_inputs(inputs, item, remaining)),
      ),
      Self::ForEach {
        collection,
        quantifier,
        predicate,
      } => {
        let values = collection
          .resolve(root, item, at)?
          .as_array()
          .ok_or(FlowPredicateFailure::InvalidType)?;
        quantifier.aggregate(
          values
            .iter()
            .map(|value| predicate.evaluate_with_inputs(inputs, Some(value), remaining)),
        )
      }
      Self::Not { predicate } => predicate
        .evaluate_with_inputs(inputs, item, remaining)
        .map(|known| !known),
      Self::Exists { operand } => operand.resolve(root, item, at).map(|_| true),
      Self::Absent { path } => Ok(root.pointer(path).is_none()),
      Self::Compare {
        left,
        comparison,
        right,
      } => {
        let (left_value, right_value) = (left.resolve(root, item, at)?, right.resolve(root, item, at)?);
        let (left, right) = match (inputs.fresh_deadline, left, right, comparison) {
          (
            Some((deadline, fresh)),
            FlowOperand::Path { path },
            FlowOperand::ObservationTime,
            FlowComparison::Greater | FlowComparison::LessOrEqual,
          ) if path == deadline => (fresh, right_value),
          (
            Some((deadline, fresh)),
            FlowOperand::ObservationTime,
            FlowOperand::Path { path },
            FlowComparison::Greater | FlowComparison::LessOrEqual,
          ) if path == deadline => (left_value, fresh),
          _ => (left_value, right_value),
        };
        match comparison {
          FlowComparison::ExactValue => Ok(left == right),
          FlowComparison::HasKey => Ok(
            left
              .as_object()
              .ok_or(FlowPredicateFailure::InvalidType)?
              .contains_key(right.as_str().ok_or(FlowPredicateFailure::InvalidType)?),
          ),
          FlowComparison::Equal => {
            let same_type = matches!(
              (left, right),
              (Value::Null, Value::Null) | (Value::Bool(_), Value::Bool(_)) | (Value::String(_), Value::String(_))
            ) || (left.as_i64().is_some() && right.as_i64().is_some());
            same_type
              .then_some(left == right)
              .ok_or(FlowPredicateFailure::InvalidType)
          }
          FlowComparison::RepositoryPathWithin => {
            let path = crate::FactoryRepositoryPath::new(left.as_str().ok_or(FlowPredicateFailure::InvalidType)?)
              .map_err(|_| FlowPredicateFailure::InvalidType)?;
            let prefix = crate::FactoryRepositoryPath::new(right.as_str().ok_or(FlowPredicateFailure::InvalidType)?)
              .map_err(|_| FlowPredicateFailure::InvalidType)?;
            Ok(path.is_within(&prefix))
          }
          FlowComparison::RepositoryPathWithinAny => {
            let path = crate::FactoryRepositoryPath::new(left.as_str().ok_or(FlowPredicateFailure::InvalidType)?)
              .map_err(|_| FlowPredicateFailure::InvalidType)?;
            let mut matched = false;
            for prefix in right.as_array().ok_or(FlowPredicateFailure::InvalidType)? {
              *remaining = remaining
                .checked_sub(1)
                .ok_or(FlowPredicateFailure::EvaluationBoundExceeded)?;
              let prefix = crate::FactoryRepositoryPath::new(prefix.as_str().ok_or(FlowPredicateFailure::InvalidType)?)
                .map_err(|_| FlowPredicateFailure::InvalidType)?;
              matched |= path.is_within(&prefix);
            }
            Ok(matched)
          }
          FlowComparison::Greater | FlowComparison::LessOrEqual => {
            let (left, right) = (
              left.as_i64().ok_or(FlowPredicateFailure::InvalidType)?,
              right.as_i64().ok_or(FlowPredicateFailure::InvalidType)?,
            );
            Ok(match comparison {
              FlowComparison::Greater => left > right,
              _ => left <= right,
            })
          }
        }
      }
    }
  }
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "Flow gate program",
  }
}
