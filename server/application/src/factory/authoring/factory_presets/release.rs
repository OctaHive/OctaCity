//! Immutable bundled release assets; no caller-supplied path or new registry.
use crate::*;
use octacity_server_factory::*;
use std::collections::BTreeMap;

macro_rules! asset {
  ($path:literal) => {
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../config/factory/", $path))
  };
}

macro_rules! named_asset {
  ($path:literal) => {
    ($path, asset!($path))
  };
}

// Compile only reviewed release assets. A manifest may not read operator-owned files.
macro_rules! bundled_parts {
  ($($path:literal),* $(,)?) => {
    fn bundled_part(path: &str) -> Option<&'static [u8]> {
      match path {
        $($path => Some(asset!($path)),)*
        _ => None,
      }
    }
  };
}

bundled_parts!(
  "presets/triage/inputs-v2.json",
  "presets/triage/inputs-v3.json",
  "presets/triage/eligibility-results-v3.json",
  "flows/base-flow/schemas/artifact_reference.json",
  "presets/triage/classification-results-v2.json",
  "flows/base-flow/schemas/work.json",
  "presets/triage/eligibility-v1.json",
  "presets/triage/eligibility-gate-v3.json",
  "presets/triage/eligibility-binding.json",
  "presets/triage/eligibility-strict-capture.json",
  "presets/triage/eligibility-issue-search.json",
  "presets/triage/classification-v2.json",
  "presets/triage/classification-gate-v2.json",
  "presets/triage/routing-v1.json",
  "presets/triage/direct-classification-v1.json",
  "presets/triage/selected-fields-v1.json",
  "presets/triage/assignments-v4.json",
  "flows/base-flow/schemas/declared_requirements.json",
  "flows/base-flow/schemas/public_check_results.json",
  "flows/base-flow/schemas/review_preparation_failure.json",
  "flows/base-flow/schemas/summary.json",
  "flows/base-flow/schemas/summary_public_checks.json",
  "flows/base-flow/schemas/spec_manifest.json",
  "flows/base-flow/schemas/spec_handoff.json",
  "flows/base-flow/schemas/spec_facts.json",
  "flows/base-flow/schemas/spec_result.json",
  "flows/base-flow/schemas/spec_author_input.json",
  "flows/base-flow/schemas/spec_gate_input.json",
  "flows/base-flow/nodes/specification_author.json",
  "flows/base-flow/nodes/specification_gate.json",
  "presets/ticket-delivery/assignments-v1.json",
  "presets/ticket-delivery/assignments-v2.json",
  "presets/ticket-delivery/assignments-v3.json",
  "presets/ticket-delivery/public-check-plan-v1.json",
  "presets/ticket-delivery/issue-summary-v2.json",
  "presets/ticket-delivery/issue-summary-v4.json",
  "presets/ticket-delivery/issue-summary-check-blocker.json",
  "presets/ticket-delivery/requirements-branch-v2.json",
  "presets/ticket-delivery/specification-accepted-v2.json",
  "presets/ticket-delivery/specification-accepted-v4.json",
  "presets/ticket-delivery/requirements-approval-v2.json",
  "presets/ticket-delivery/requirements-branch-v1.json",
  "presets/ticket-delivery/requirements-approval-v1.json",
  "flows/base-flow/schemas/test_correction_input.json",
  "flows/base-flow/schemas/protected_author_input.json",
  "flows/base-flow/schemas/protected_test_handoff.json",
  "flows/base-flow/schemas/implementation_entry_input.json",
  "flows/base-flow/schemas/implementation_input.json",
  "flows/base-flow/schemas/execution_facts.json",
  "flows/base-flow/schemas/candidate_capture_facts.json",
  "flows/base-flow/schemas/candidate_subject.json",
  "flows/base-flow/schemas/code_review.json",
  "flows/base-flow/schemas/code_review_diagnostics.json",
  "flows/base-flow/schemas/code_review_input.json",
  "flows/base-flow/schemas/spec_review_facts.json",
  "flows/base-flow/schemas/execution_gate_input.json",
  "flows/base-flow/schemas/protected_validation_input.json",
  "flows/base-flow/schemas/assertion_failure.json",
  "flows/base-flow/schemas/validation_class_result.json",
  "flows/base-flow/schemas/validation_class_result_v2.json",
  "flows/base-flow/schemas/repository_target_result.json",
  "flows/base-flow/schemas/validation_class_results.json",
  "flows/base-flow/schemas/validation_feedback.json",
  "flows/base-flow/schemas/protected_validation_report.json",
  "flows/base-flow/schemas/protected_validation_facts.json",
  "flows/base-flow/schemas/protected_validation_gate_input.json",
  "flows/base-flow/schemas/validation_diagnostic_input.json",
  "flows/base-flow/schemas/validation_classification.json",
  "flows/base-flow/schemas/validation_classification_input.json",
  "flows/base-flow/nodes/protected_tests.json",
  "flows/base-flow/nodes/implementation_entry.json",
  "flows/base-flow/nodes/implementation.json",
  "flows/base-flow/nodes/implementation_rework_entry.json",
  "flows/base-flow/nodes/review.json",
  "flows/base-flow/nodes/protected_validation.json",
  "flows/base-flow/nodes/protected_validation_gate.json",
  "flows/base-flow/nodes/validation_classification.json",
  "flows/base-flow/policies/public-deliverables.json",
  "flows/base-flow/gate-programs.json",
  "presets/ticket-delivery/reproduction-branch-v1.json",
  "presets/ticket-delivery/predecessor-route-v1.json",
  "presets/ticket-delivery/issue-route-v1.json",
  "presets/ticket-delivery/protected-preparation-v1.json",
  "presets/ticket-delivery/implementation-capture-gate-v1.json",
  "presets/ticket-delivery/implementation-capture-gate-v2.json",
  "presets/ticket-delivery/implementation-capture-gate-v3.json",
  "presets/ticket-delivery/agent-result-gates-v1.json",
  "presets/ticket-delivery/agent-result-gates-v2.json",
  "presets/ticket-delivery/development-v1.json",
  "presets/ticket-delivery/pull-request-v1.json",
);

pub(super) const TRIAGE: Release = Release {
  identity: "triage",
  version: "v4",
  manifest: named_asset!("presets/triage/v4.json"),
  completion: asset!("presets/triage/completion-v3.json"),
  name: Some("Triage"),
  issue_snapshot: false,
  parameters: Some(asset!("presets/triage/parameters-v1.json")),
  elapsed_limit: None,
  rework_entry: None,
  execute_rework: false,
  publish_rework: false,
  require_project_environments: false,
  require_project_checks: false,
};
const TRIAGE_RETRY_SEARCH: Release = Release {
  version: "v5",
  manifest: named_asset!("presets/triage/v5.json"),
  ..TRIAGE
};
pub(super) const TICKET_DELIVERY: Release = Release {
  identity: "ticket-delivery",
  version: "v1",
  manifest: named_asset!("presets/ticket-delivery/v1.json"),
  completion: asset!("presets/ticket-delivery/completion-v1.json"),
  name: Some("Ticket delivery"),
  issue_snapshot: false,
  parameters: Some(asset!("presets/ticket-delivery/setup-v1.json")),
  elapsed_limit: None,
  rework_entry: None,
  execute_rework: false,
  publish_rework: false,
  require_project_environments: false,
  require_project_checks: false,
};

const ISSUE_DELIVERY: Release = Release {
  identity: "ticket-delivery",
  version: "v2",
  manifest: named_asset!("presets/ticket-delivery/v2.json"),
  completion: asset!("presets/ticket-delivery/completion-v1.json"),
  name: Some("Ticket delivery"),
  issue_snapshot: true,
  parameters: Some(asset!("presets/ticket-delivery/setup-v1.json")),
  elapsed_limit: None,
  rework_entry: None,
  execute_rework: false,
  publish_rework: false,
  require_project_environments: false,
  require_project_checks: false,
};

const PREDECESSOR_DELIVERY_DIAGNOSTICS: Release = Release {
  version: "v3",
  manifest: named_asset!("presets/ticket-delivery/v3.json"),
  ..TICKET_DELIVERY
};

const ISSUE_DELIVERY_DIAGNOSTICS: Release = Release {
  version: "v4",
  manifest: named_asset!("presets/ticket-delivery/v4.json"),
  ..ISSUE_DELIVERY
};

const ISSUE_DELIVERY_VALIDATION_DIAGNOSTICS: Release = Release {
  version: "v5",
  manifest: named_asset!("presets/ticket-delivery/v5.json"),
  ..ISSUE_DELIVERY_DIAGNOSTICS
};

const ISSUE_DELIVERY_CHECK_BLOCKERS: Release = Release {
  version: "v6",
  manifest: named_asset!("presets/ticket-delivery/v6.json"),
  ..ISSUE_DELIVERY_VALIDATION_DIAGNOSTICS
};

pub(super) const ISSUE_DELIVERY_CHECK_PLAN: Release = Release {
  version: "v7",
  manifest: named_asset!("presets/ticket-delivery/v7.json"),
  name: Some("Ticket delivery · OctaCity"),
  ..ISSUE_DELIVERY_CHECK_BLOCKERS
};

const ISSUE_DELIVERY_BASELINE_BUDGET: Release = Release {
  version: "v8",
  elapsed_limit: Some(named_asset!("presets/ticket-delivery/baseline-result-budget-v1.json")),
  ..ISSUE_DELIVERY_CHECK_PLAN
};

const SERVER_GATE_BUDGET: (&str, &[u8]) = named_asset!("presets/ticket-delivery/server-gate-budget-v1.json");

const ISSUE_DELIVERY_GATE_BUDGET: Release = Release {
  version: "v9",
  elapsed_limit: Some(SERVER_GATE_BUDGET),
  ..ISSUE_DELIVERY_CHECK_PLAN
};

pub(super) const REPOSITORY_NEUTRAL_DELIVERY_GATE_BUDGET: Release = Release {
  version: "v10",
  elapsed_limit: Some(SERVER_GATE_BUDGET),
  ..ISSUE_DELIVERY_CHECK_BLOCKERS
};

const PR_REWORK_ENTRY: (&str, &[u8]) = named_asset!("presets/ticket-delivery/pr-rework-entry-v1.json");

const REPOSITORY_NEUTRAL_DELIVERY_REWORK: Release = Release {
  version: "v11",
  name: Some("Ticket delivery · PR rework"),
  rework_entry: Some(PR_REWORK_ENTRY),
  ..REPOSITORY_NEUTRAL_DELIVERY_GATE_BUDGET
};

const REPOSITORY_NEUTRAL_DELIVERY_REWORK_EXECUTION: Release = Release {
  version: "v12",
  execute_rework: true,
  ..REPOSITORY_NEUTRAL_DELIVERY_REWORK
};

pub(super) const OCTACITY_DELIVERY_REWORK_EXECUTION: Release = Release {
  version: "v13",
  name: Some("Ticket delivery · OctaCity PR rework"),
  rework_entry: Some(PR_REWORK_ENTRY),
  execute_rework: true,
  ..ISSUE_DELIVERY_GATE_BUDGET
};

const REPOSITORY_NEUTRAL_DELIVERY_REWORK_PUBLICATION: Release = Release {
  version: "v14",
  name: Some("Ticket delivery · PR updates"),
  publish_rework: true,
  ..REPOSITORY_NEUTRAL_DELIVERY_REWORK_EXECUTION
};

pub(super) const OCTACITY_DELIVERY_REWORK_PUBLICATION: Release = Release {
  version: "v15",
  name: Some("Ticket delivery · OctaCity PR updates"),
  publish_rework: true,
  ..OCTACITY_DELIVERY_REWORK_EXECUTION
};

const PROJECT_ENVIRONMENT_DELIVERY: Release = Release {
  version: "v16",
  name: Some("Ticket delivery · Project environments"),
  require_project_environments: true,
  ..REPOSITORY_NEUTRAL_DELIVERY_REWORK_PUBLICATION
};

pub(super) const PROJECT_CHECK_DELIVERY: Release = Release {
  version: "v17",
  name: Some("Ticket delivery · Project checks"),
  require_project_environments: true,
  require_project_checks: true,
  ..OCTACITY_DELIVERY_REWORK_PUBLICATION
};

#[derive(Clone, Copy)]
pub(super) struct Release {
  identity: &'static str,
  version: &'static str,
  manifest: (&'static str, &'static [u8]),
  pub(super) completion: &'static [u8],
  pub(super) name: Option<&'static str>,
  pub(super) issue_snapshot: bool,
  parameters: Option<&'static [u8]>,
  elapsed_limit: Option<(&'static str, &'static [u8])>,
  rework_entry: Option<(&'static str, &'static [u8])>,
  execute_rework: bool,
  publish_rework: bool,
  pub(super) require_project_environments: bool,
  pub(super) require_project_checks: bool,
}

#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
enum ElapsedLimit {
  Node {
    node: FactoryKey,
    max_elapsed_millis: u64,
  },
  GateDefault {
    previous_max_elapsed_millis: u64,
    max_elapsed_millis: u64,
  },
}

impl ElapsedLimit {
  fn elapsed_for(&self, node: &FlowTemplateNode) -> Option<u64> {
    match self {
      Self::Node {
        node: key,
        max_elapsed_millis,
      } if key == &node.key => Some(*max_elapsed_millis),
      Self::GateDefault {
        previous_max_elapsed_millis,
        max_elapsed_millis,
      } if node.kind == FlowNodeKind::DeterministicGate
        && node.budget.max_elapsed_millis() == *previous_max_elapsed_millis =>
      {
        Some(*max_elapsed_millis)
      }
      _ => None,
    }
  }
}

#[derive(Default, serde::Deserialize, serde::Serialize)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Parameters {
  pub field_forms: std::collections::BTreeMap<FactoryKey, Vec<IssueFormField>>,
  pub publication: Option<FactoryKey>,
  pub optional_command: Option<OptionalCommand>,
  pub incoming: Option<Incoming>,
}
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct OptionalCommand {
  pub alias: FactoryKey,
  pub nodes: std::collections::BTreeSet<FactoryKey>,
  pub terminal: FactoryKey,
  pub route: FlowTransition,
}
#[derive(serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Incoming {
  pub source_alias: FactoryKey,
  pub schema_alias: FactoryKey,
  pub inputs: std::collections::BTreeMap<FactoryKey, FlowDataMapping>,
  pub preconditions: std::collections::BTreeMap<FactoryKey, FlowPredicate>,
}

// Two explicit consumer input modes and one selected-field producer example.
pub(super) const RELEASES: [Release; 19] = [
  TICKET_DELIVERY,
  ISSUE_DELIVERY,
  PREDECESSOR_DELIVERY_DIAGNOSTICS,
  ISSUE_DELIVERY_DIAGNOSTICS,
  ISSUE_DELIVERY_VALIDATION_DIAGNOSTICS,
  ISSUE_DELIVERY_CHECK_BLOCKERS,
  ISSUE_DELIVERY_CHECK_PLAN,
  ISSUE_DELIVERY_BASELINE_BUDGET,
  ISSUE_DELIVERY_GATE_BUDGET,
  REPOSITORY_NEUTRAL_DELIVERY_GATE_BUDGET,
  REPOSITORY_NEUTRAL_DELIVERY_REWORK,
  REPOSITORY_NEUTRAL_DELIVERY_REWORK_EXECUTION,
  OCTACITY_DELIVERY_REWORK_EXECUTION,
  REPOSITORY_NEUTRAL_DELIVERY_REWORK_PUBLICATION,
  OCTACITY_DELIVERY_REWORK_PUBLICATION,
  PROJECT_ENVIRONMENT_DELIVERY,
  PROJECT_CHECK_DELIVERY,
  TRIAGE,
  TRIAGE_RETRY_SEARCH,
];

/// Resolves installation contracts with the same manifest expansion and digest as preset authoring.
/// Each published report shape keeps its exact schema and digest across installations.
pub fn delivery_installation_schemas() -> Result<BTreeMap<&'static str, FlowDataSchema>, ApplicationError> {
  let load = |release: Release| {
    let (template, _) = release.load()?;
    template.data_schemas().map_err(|_| ApplicationError::invalid())
  };
  let legacy = load(TICKET_DELIVERY)?;
  let diagnostics = load(ISSUE_DELIVERY_VALIDATION_DIAGNOSTICS)?;
  let current = load(ISSUE_DELIVERY_GATE_BUDGET)?;
  let project_checks = load(PROJECT_CHECK_DELIVERY)?;
  let key = |value| FactoryKey::new(value).map_err(|_| ApplicationError::invalid());
  let mut schemas = [
    ("candidate_capture_facts", "candidate_capture_facts", &current),
    ("protected_test_handoff", "protected_test_handoff", &current),
    ("protected_validation_facts", "protected_validation_facts", &current),
    ("protected_validation_report", "protected_validation_report", &legacy),
    (
      "protected_validation_diagnostics",
      "protected_validation_report",
      &diagnostics,
    ),
    ("repository_check_report", "protected_validation_report", &current),
    ("project_check_report", "protected_validation_report", &project_checks),
    ("pull_request_receipt", "pull_request_receipt", &current),
  ]
  .into_iter()
  .map(|(name, alias, schemas)| {
    let schema = schemas
      .get(&key(alias)?)
      .cloned()
      .ok_or_else(ApplicationError::invalid)?;
    Ok((name, schema))
  })
  .collect::<Result<BTreeMap<_, _>, ApplicationError>>()?;
  // Local verifier bindings shared by the default checks and operator-reviewed packs.
  for (name, identity, fields) in [
    (
      "test_observation",
      "delivery-test-observation",
      BTreeMap::from([(key("failed")?, FlowFieldSchema::required(FlowValueSchema::Boolean))]),
    ),
    ("command_parameters", "factory.command.parameters", BTreeMap::new()),
  ] {
    let schema = FlowDataSchema::new(key(identity)?, key("v1")?, FlowValueSchema::Object { fields })
      .map_err(|_| ApplicationError::invalid())?;
    schemas.insert(name, schema);
  }
  Ok(schemas)
}

impl Release {
  pub(super) fn cursor(self) -> FactoryKey {
    FactoryKey::new(format!("{}.{}", self.identity, self.version)).expect("bundled release cursor")
  }

  pub(super) fn load(self) -> Result<(FlowDefinitionTemplate, ImmutableReference), ApplicationError> {
    let mut template = FlowDefinitionTemplate::from_manifest(self.manifest.1, |path| {
      bundled_part(path.as_str())
        .map(<[u8]>::to_vec)
        .ok_or(FactoryError::InvalidConfiguration {
          field: "preset release part",
        })
    })
    .map_err(|_| ApplicationError::invalid())?;
    if let Some((_, entry)) = self.rework_entry {
      super::delivery::add_rework_entry(&mut template, entry)?;
    }
    if self.execute_rework {
      super::rework::bind_execution(&mut template, self.publish_rework).map_err(|_| ApplicationError::invalid())?;
    }
    if self.require_project_checks {
      super::delivery::configure_project_checks(&mut template)?;
    }
    if let Some((_, bytes)) = self.elapsed_limit {
      // Apply the release's elapsed-time adjustment before hashing the expanded template.
      let limit: ElapsedLimit = serde_json::from_slice(bytes).map_err(|_| ApplicationError::invalid())?;
      let mut nodes = template
        .nodes
        .iter_mut()
        .filter_map(|node| limit.elapsed_for(node).map(|elapsed| (node, elapsed)))
        .peekable();
      if nodes.peek().is_none() {
        return Err(ApplicationError::invalid());
      }
      for (node, elapsed) in nodes {
        let budget = node.budget;
        node.budget = BudgetLimit::new(
          budget.max_attempts(),
          elapsed,
          budget.max_tokens(),
          budget.max_cost_micro_units(),
          budget.max_output_bytes(),
        )
        .map_err(|_| ApplicationError::invalid())?;
      }
    }
    let completion: serde_json::Value =
      serde_json::from_slice(self.completion).map_err(|_| ApplicationError::invalid())?;
    let mut content = serde_json::json!({"template":template,"completion":completion});
    content["parameters"] = serde_json::to_value(self.parameters()?).map_err(|_| ApplicationError::invalid())?;
    if self.issue_snapshot {
      content["input"] = "issue_snapshot".into();
      content["snapshot_parameters"] = super::issue_delivery::content();
    }
    if let Some(name) = self.name {
      content["name"] = name.into();
    }
    if self.require_project_environments {
      content["require_project_environments"] = true.into();
    }
    let bytes = serde_json::to_vec(&content).map_err(|_| ApplicationError::invalid())?;
    let reference = ImmutableReference::new(
      self.identity.parse().map_err(|_| ApplicationError::invalid())?,
      self.version.parse().map_err(|_| ApplicationError::invalid())?,
      FactoryDigest::content_sha256(&bytes),
    );
    if self.require_project_environments && !self.require_project_checks {
      // The release digest already covers the requirement. Carry it into the
      // v16 graph without changing the preset reference saved by operators.
      super::delivery::require_project_environments(&mut template);
    }
    Ok((template, reference))
  }

  pub(super) fn matches(self, reference: &ImmutableReference) -> bool {
    reference.identity().as_str() == self.identity && reference.version().as_str() == self.version
  }

  pub(super) fn parameters(self) -> Result<Parameters, ApplicationError> {
    self
      .parameters
      .map(|bytes| serde_json::from_slice(bytes).map_err(|_| ApplicationError::invalid()))
      .transpose()
      .map(Option::unwrap_or_default)
  }

  #[cfg(test)]
  pub(super) fn predecessor_fixture(self) -> Result<FlowDefinitionTemplate, ApplicationError> {
    FlowDefinitionTemplate::from_manifest(asset!("presets/triage/v3.json"), |path| {
      Ok(bundled_part(path.as_str()).unwrap().to_vec())
    })
    .map_err(|_| ApplicationError::invalid())
  }
}

#[cfg(test)]
mod tests;
