use super::super::{
  array, boolean, integer, non_empty_string, non_negative_integer, nullable, object, positive_integer, schema_ref,
};
use serde_json::{Map, Value, json};

mod bindings;
mod code;
mod constraints;
mod data;
mod diagnostics;
mod flow;
mod issue_fields;
mod issue_snapshot;
mod permissions;
mod presets;
mod project_policies;
mod readiness;
mod roles;
mod runtime_settings;

pub(super) fn key() -> Value {
  json!({"type":"string","minLength":1,"maxLength":octacity_server_application::factory_configuration_document_bounds().key_bytes,"pattern":"^[a-z0-9][a-z0-9._-]*$"})
}

fn bounded_integer(minimum: u64, maximum: u64) -> Value {
  json!({"type":"integer","minimum":minimum,"maximum":maximum})
}

pub(super) fn artifact_reference(minimum_size: u64) -> Value {
  object(
    [
      ("artifact_id", non_empty_string()),
      ("content_digest", schema_ref("FactoryDigest")),
      ("encoded_size", bounded_integer(minimum_size, 16 * 1024 * 1024)),
    ],
    &["artifact_id", "content_digest", "encoded_size"],
  )
}

pub(super) fn bounded_array(items: Value, maximum: usize) -> Value {
  json!({"type":"array","items":items,"maxItems":maximum})
}

fn run_command_status() -> Value {
  nullable(json!({"type":"string","enum":["environment_unavailable","needs_input"]}))
}

pub(super) fn command_preparation_failure() -> Value {
  json!({"type":"string","enum":octacity_server_application::CommandPreparationFailure::ALL})
}

pub(super) fn public_check_failures() -> Value {
  bounded_array(
    schema_ref("FactoryPublicCheckDiagnostic"),
    usize::from(octacity_server_application::FactoryPublicCheckDiagnostic::max_items()),
  )
}

pub(super) fn bounded_map(value: Value, maximum: usize) -> Value {
  json!({"type":"object","additionalProperties":value,"maxProperties":maximum,"propertyNames":key()})
}

pub(super) fn tagged<const N: usize>(
  tag: &str,
  variant: &str,
  properties: [(&str, Value); N],
  required: &[&str],
) -> Value {
  let properties = properties
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value))
    .chain([(tag.to_owned(), json!({"const":variant}))])
    .collect::<Map<_, _>>();
  let required = std::iter::once(tag).chain(required.iter().copied()).collect::<Vec<_>>();
  json!({"type":"object","additionalProperties":false,"properties":properties,"required":required})
}

pub(super) fn insert_factory_schemas(schemas: &mut Map<String, Value>) {
  let bounds = octacity_server_application::factory_configuration_document_bounds();
  schemas.insert(
    "DeleteFactoryDefinitionResponse".to_owned(),
    object(
      [
        ("disposition", schema_ref("MutationDisposition")),
        ("project_id", non_empty_string()),
        ("kind", json!({"type":"string","enum":["flow","configuration"]})),
        ("id", non_empty_string()),
        ("deleted_at", integer()),
      ],
      &["disposition", "project_id", "kind", "id", "deleted_at"],
    ),
  );
  diagnostics::insert(schemas);
  issue_fields::insert(schemas);
  roles::insert(schemas);
  project_policies::insert(schemas);
  presets::insert(schemas);
  readiness::insert(schemas);
  runtime_settings::insert(schemas);
  constraints::insert(schemas);
  schemas.insert(
    "FactoryFlowHumanGateBinding".to_owned(),
    json!({"oneOf":[
      tagged("operation", "escalation", [("outcomes", json!({"type":"object","minProperties":1,"maxProperties":3,
        "propertyNames":{"enum":["acknowledge","resume","abort"]},"additionalProperties":key()}))], &["outcomes"]),
      tagged("operation", "delivery", [("outcomes", object([("confirm", key())], &["confirm"]))], &["outcomes"]),
      tagged("operation", "promotion", [("outcomes", object([("confirm", key())], &["confirm"]))], &["outcomes"]),
    ]}),
  );
  schemas.insert("FactoryNodeOperationRequest".to_owned(), json!({"oneOf":[
    tagged("operation", "escalation", [
      ("disposition", json!({"type":"string","enum":["acknowledge","resume","abort"]})),
      ("reason", json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_FACTORY_OPERATOR_REASON_BYTES})),
    ], &["disposition","reason"]),
    tagged("operation", "delivery", [
      ("disposition", json!({"const":"confirm"})), ("reason", json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_FACTORY_OPERATOR_REASON_BYTES})),
    ], &["disposition","reason"]),
    tagged("operation", "promotion", [
      ("disposition", json!({"const":"confirm"})), ("reason", json!({"type":"string","minLength":1,"maxLength":octacity_server_application::MAX_FACTORY_OPERATOR_REASON_BYTES})),
    ], &["disposition","reason"]),
  ]}));
  schemas.insert("FactoryNodeResponseRequest".to_owned(), object([
    ("outcome", key()), ("value", json!({"description":"Bounded observations validated against the exact declared outcome schema; no lifecycle authority."})),
  ], &["outcome","value"]));
  schemas.insert("FactoryConfirmationRequest".to_owned(), object([], &[]));
  schemas.insert(
    "FactoryRunControlResponse".to_owned(),
    object(
      [
        ("disposition", schema_ref("MutationDisposition")),
        ("run_id", non_empty_string()),
        ("version", positive_integer()),
        ("state", schema_ref("FactoryRunState")),
        ("cancellation_requested", boolean()),
      ],
      &["disposition", "run_id", "version", "state", "cancellation_requested"],
    ),
  );
  schemas.insert(
    "FactoryConfigurationValidation".to_owned(),
    object(
      [
        ("configuration", schema_ref("FactoryConfigurationDocument")),
        ("diagnostics", schema_ref("FactoryValidationDiagnostics")),
      ],
      &["configuration", "diagnostics"],
    ),
  );
  schemas.insert(
    "FactoryAccessProfileConflict".to_owned(),
    object(
      [
        ("profile", schema_ref("FactoryAccessProfileRef")),
        ("name", non_empty_string()),
        (
          "category",
          json!({"type":"string","enum":["plugins","executables","commands"]}),
        ),
        ("required", schema_ref("FactoryImmutableReferenceResource")),
      ],
      &["profile", "name", "category", "required"],
    ),
  );
  schemas.insert("FactoryValidationDiagnostics".to_owned(), object([
    ("constraints",schema_ref("FactoryEffectiveConstraints")),
    ("errors", json!({"type":"array","maxItems":2,"items":object([
      ("field",non_empty_string()),("code",json!({"enum":["unavailable_reference","unmapped_legacy_policy","launch_policy_denied","invalid_contract","budget_exceeds_ceiling","concurrency_exceeds_ceiling","configuration_size_exceeds_ceiling","flow_size_exceeds_ceiling","permission_exceeds_ceiling","access_profile_conflict","ambiguous_issue_presentation_slot","verification_retention_unavailable","execution_contract_unavailable","retained_execution_unavailable","issue_snapshot_missing_value","issue_snapshot_incompatible_value","issue_snapshot_semantic_binding_changed","issue_snapshot_inapplicable","issue_snapshot_evidence_unavailable","issue_snapshot_policy_ineligible","issue_snapshot_encoding_limit_exceeded","issue_snapshot_material_limit_exceeded","issue_snapshot_material_unavailable"]})),
      ("ceiling",json!({"enum":["flow_definition","flow_admission","configuration","configuration_wip","configuration_document","flow_document","installation","installed_runtime_policy","project_policy"]})),
      ("access_conflict",schema_ref("FactoryAccessProfileConflict")),
      ("resource",json!({"enum":["attempts","elapsed_time","tokens","cost","output_bytes","active_nodes","document_bytes"]})),
      ("requested",non_negative_integer()),("maximum",non_negative_integer()),
      ("definition",schema_ref("FactoryFlowDefinitionReference")),("node",non_empty_string()),("issue_slot",non_empty_string()),("outcome",non_empty_string())
    ], &["field","code"])})),
    ("unavailable_references", json!({"type":"array","maxItems":1,"items":non_empty_string()})),
    ("required_node_capabilities",json!({"type":"array","items":schema_ref("FactoryImmutableReferenceResource")})),
    ("required_agent_capabilities",json!({"type":"array","items":schema_ref("FactoryImmutableReferenceResource")})),
    ("required_backend_capabilities",json!({"type":"array","items":non_empty_string()})),
    ("effective_permissions",json!({"type":"array","items":object([
      ("definition",schema_ref("FactoryFlowDefinitionReference")),("node",non_empty_string()),("permissions",schema_ref("FactoryPermissions")),
      ("requested",schema_ref("FactoryPermissions")),
      ("sources",bounded_array(json!({"enum":["flow_admission","flow_definition","node","project_policy"]}),4)),
      ("profiles",bounded_array(object([
        ("profile",schema_ref("FactoryRoleProfileReference")),("permissions",schema_ref("FactoryPermissions")),
        ("sources",bounded_array(json!({"enum":["role_profile","profile_budget","node","flow_definition","flow_admission","project_policy"]}),6)),
      ], &["profile","permissions","sources"]),bounds.role_entries)),
      ("unresolved_sources",bounded_array(json!({"enum":["project_policy","installed_runtime_policy","agent_local","backend_placement"]}),4)),
    ], &["definition","node","permissions"])})),
    ("warnings",json!({"type":"array","items":json!({"enum":["agent_local_permissions_resolved_at_dispatch"]})})),
  ], &["errors","unavailable_references","required_node_capabilities","required_agent_capabilities","required_backend_capabilities","effective_permissions","warnings"]));
  schemas.insert(
    "FactoryDecisionOutcome".to_owned(),
    json!({"type":"string","enum":octacity_server_application::factory_decision_outcomes().collect::<Vec<_>>()}),
  );
  schemas.insert(
    "FactoryDeliveryState".to_owned(),
    json!({"type":"string","enum":octacity_server_application::factory_delivery_states().collect::<Vec<_>>()}),
  );
  schemas.insert("FactoryArtifactReference".to_owned(), artifact_reference(1));
  schemas.insert(
    "FactoryWorkArtifacts".to_owned(),
    object(
      [
        ("task", schema_ref("FactoryArtifactReference")),
        ("acceptance", schema_ref("FactoryArtifactReference")),
        (
          "specifications",
          bounded_array(schema_ref("FactoryArtifactReference"), 64),
        ),
      ],
      &["task", "acceptance", "specifications"],
    ),
  );
  schemas.insert(
    "FactoryWorkClassification".to_owned(),
    object(
      [
        ("priority", bounded_integer(0, 100)),
        (
          "risk",
          json!({"type":"string","enum":["low","medium","high","critical"]}),
        ),
        (
          "metadata",
          bounded_map(
            json!({"type":"string","minLength":1,"maxLength":bounds.work_metadata_value_bytes}),
            bounds.work_metadata_entries,
          ),
        ),
      ],
      &["priority", "risk", "metadata"],
    ),
  );
  schemas.get_mut("FactoryWorkClassification").unwrap()["properties"]["metadata"]["propertyNames"]["maxLength"] =
    json!(bounds.work_metadata_key_bytes);
  schemas.insert(
    "AdmitManualFactoryWorkRequest".to_owned(),
    object(
      [
        ("configuration_id", non_empty_string()),
        ("configuration_version", positive_integer()),
        ("repository_id", non_empty_string()),
        ("repository_version", positive_integer()),
        (
          "external_identity",
          json!({"type":"string","minLength":1,"maxLength":bounds.external_work_identity_bytes}),
        ),
        ("source", schema_ref("FactoryWorkSourceSelection")),
        ("artifacts", schema_ref("FactoryWorkArtifacts")),
        ("classification", schema_ref("FactoryWorkClassification")),
        (
          "profile_overrides",
          bounded_array(schema_ref("FactoryProfileAdmissionOverride"), bounds.profile_overrides),
        ),
      ],
      &[
        "configuration_id",
        "configuration_version",
        "external_identity",
        "source",
        "artifacts",
        "classification",
      ],
    ),
  );
  schemas.insert(
    "FactoryRunState".to_owned(),
    json!({"type":"string","enum":["admitted","running","waiting","stopped","cancelled","completed"]}),
  );
  schemas.insert(
    "FactoryAdmissionResponse".to_owned(),
    object(
      [
        ("disposition", schema_ref("MutationDisposition")),
        ("work_envelope_id", non_empty_string()),
        ("factory_run_id", non_empty_string()),
        ("base_revision", non_empty_string()),
        ("state", schema_ref("FactoryRunState")),
        ("admitted_at_unix_ms", integer()),
      ],
      &[
        "disposition",
        "work_envelope_id",
        "factory_run_id",
        "state",
        "admitted_at_unix_ms",
      ],
    ),
  );
  schemas.insert(
    "FactoryExactSubject".to_owned(),
    object(
      [
        ("project_id", non_empty_string()),
        ("repository_id", non_empty_string()),
        ("base_revision", non_empty_string()),
      ],
      &["project_id", "repository_id", "base_revision"],
    ),
  );
  schemas.insert(
    "FactoryWorkSourceSelection".to_owned(),
    json!({"oneOf":[
      schema_ref("ManualSource"),
      object([("kind",json!({"type":"string","const":"project_input_v1"}))], &["kind"])
    ]}),
  );
  schemas.insert(
    "FactoryWorkSubject".to_owned(),
    json!({"oneOf":[
      schema_ref("FactoryExactSubject"),
      object([
        ("kind",json!({"type":"string","const":"project_input_v1"})),
        ("project_id",non_empty_string()), ("input_digest",schema_ref("FactoryDigest"))
      ], &["kind","project_id","input_digest"])
    ]}),
  );
  schemas.insert(
    "FactoryCandidateSubject".to_owned(),
    object(
      [
        ("exact", schema_ref("FactoryExactSubject")),
        ("candidate_revision", non_empty_string()),
        ("changeset_digest", schema_ref("FactoryDigest")),
      ],
      &["exact", "candidate_revision", "changeset_digest"],
    ),
  );
  schemas.insert(
    "FactoryBudgetCost".to_owned(),
    json!({"description":"Measured monetary amount, or an explicitly unknown total preserving its measured subtotal.",
    "oneOf":[bounded_integer(0, bounds.cost_micro_units), object(
      [("status", json!({"type":"string","enum":["unknown"]})),
       ("known_micro_units", bounded_integer(0, bounds.cost_micro_units))],
      &["status","known_micro_units"],
    )]}),
  );
  let reservation = object(
    [
      ("attempts", bounded_integer(0, u64::from(bounds.attempts))),
      ("elapsed_millis", bounded_integer(0, bounds.elapsed_millis)),
      ("tokens", bounded_integer(0, bounds.tokens)),
      ("cost_micro_units", bounded_integer(0, bounds.cost_micro_units)),
      ("output_bytes", bounded_integer(0, bounds.output_bytes)),
    ],
    &[
      "attempts",
      "elapsed_millis",
      "tokens",
      "cost_micro_units",
      "output_bytes",
    ],
  );
  schemas.insert("FactoryBudgetReservation".to_owned(), reservation.clone());
  let mut usage = reservation;
  usage["properties"]["cost_micro_units"] = schema_ref("FactoryBudgetCost");
  schemas.insert("FactoryBudgetUsage".to_owned(), usage);
  let node_summary = object(
    [
      ("id", non_empty_string()),
      ("flow_run_id", non_empty_string()),
      ("cycle_id", non_empty_string()),
      ("node", key()),
      ("node_kind", schema_ref("FactoryFlowNodeKind")),
      ("attempt", positive_integer()),
    ],
    &["id", "flow_run_id", "cycle_id", "node", "attempt"],
  );
  schemas.insert(
    "FactoryExecutionLimitSource".to_owned(),
    json!({"oneOf":[
      tagged("kind", "access_profile", [("name", non_empty_string()),
        ("reference", schema_ref("FactoryAccessProfileRef"))], &["name", "reference"]),
      tagged("kind", "role_profile", [("name", non_empty_string()),
        ("reference", schema_ref("FactoryRoleProfileReference"))], &["name", "reference"]),
      tagged("kind", "build_configuration", [("name", non_empty_string()),
        ("reference", schema_ref("FactoryBuildConfigurationReferenceResource"))], &["name", "reference"]),
    ]}),
  );
  schemas.insert(
    "FactoryBuildLimitConflict".to_owned(),
    object(
      [
        (
          "configuration",
          schema_ref("FactoryBuildConfigurationReferenceResource"),
        ),
        ("name", non_empty_string()),
        (
          "resource",
          json!({"type":"string","enum":octacity_server_application::FactoryBuildOutputLimit::ALL}),
        ),
        ("required", non_negative_integer()),
        ("available", non_negative_integer()),
      ],
      &["configuration", "name", "resource", "required", "available"],
    ),
  );
  schemas.insert(
    "FactoryExecutionFailureContext".to_owned(),
    object(
      [
        ("node_attempt_id", non_empty_string()),
        ("node", key()),
        ("build_id", nullable(non_empty_string())),
        ("definition", schema_ref("FactoryFlowDefinitionReference")),
        ("node_index", non_negative_integer()),
        (
          "limits",
          bounded_array(
            object(
              [
                (
                  "resource",
                  json!({"type":"string", "enum":["cpu_millis","memory_bytes","disk_bytes",
          "process_count","elapsed_millis","max_descendants","artifact_count","artifact_bytes","report_count","report_bytes"]}),
                ),
                ("requested", non_negative_integer()),
                ("effective", non_negative_integer()),
                ("sources", bounded_array(schema_ref("FactoryExecutionLimitSource"), 2)),
              ],
              &["resource", "requested", "effective", "sources"],
            ),
            7,
          ),
        ),
      ],
      &[
        "node_attempt_id",
        "node",
        "build_id",
        "definition",
        "node_index",
        "limits",
      ],
    ),
  );
  schemas.insert(
    "FactoryPublicationPhase".to_owned(),
    json!({"type":"string","enum":octacity_server_application::FactoryPublicationPhase::ALL}),
  );
  schemas.insert(
    "FactoryPublicationPreparationFailure".to_owned(),
    json!({"type":"string","enum":octacity_server_application::FactoryPublicationPreparationFailure::ALL}),
  );
  schemas.insert(
    "FactoryRunSummaryDiagnostics".to_owned(),
    object(
      [
        (
          "failure_context",
          nullable(schema_ref("FactoryExecutionFailureContext")),
        ),
        ("base_revision", nullable(non_empty_string())),
        ("candidate", nullable(schema_ref("FactoryCandidateSubject"))),
        (
          "current_nodes",
          bounded_array(
            node_summary.clone(),
            octacity_server_application::MAX_FACTORY_RUN_SUMMARY_NODES,
          ),
        ),
        ("execution_unavailable", nullable(node_summary)),
        ("publication_recovery", nullable(object([
          ("node_attempt_id", non_empty_string()),
          ("node", key()),
          ("phase", schema_ref("FactoryPublicationPhase")),
          ("preparation_failure", schema_ref("FactoryPublicationPreparationFailure")),
        ], &["node_attempt_id", "node"]))),
        (
          "input_rejection",
          nullable(object(
            [
              ("flow_run_id", non_empty_string()),
              ("cycle_id", non_empty_string()),
              ("node", key()),
              ("schema", schema_ref("FactoryImmutableReferenceResource")),
            ],
            &["flow_run_id", "cycle_id", "node", "schema"],
          )),
        ),
        ("flow_failure", nullable(object([
          ("flow_run_id", non_empty_string()),
          ("cycle_id", non_empty_string()),
          ("node", nullable(key())),
          ("phase", json!({"type":"string","enum":["control","input_preparation","context_preparation","node_execution"]})),
          ("reason", nullable(json!({"oneOf":[
            tagged("kind", "context_input_invalid", [("input", key())], &["input"]),
            tagged("kind", "profile_selection_timed_out", [], &[]),
            tagged("kind", "node_execution_timed_out", [("limit_millis", positive_integer())], &["limit_millis"]),
            tagged("kind", "execution_trace_invalid", [
              ("detail", json!({"type":"string","enum":octacity_server_application::FactoryExecutionTraceFailure::ALL})),
            ], &[]),
          ]}))),
        ], &["flow_run_id", "cycle_id", "node", "phase"]))),
        ("active_node_count", non_negative_integer()),
        (
          "completion",
          nullable(object(
            [
              ("terminal", key()),
              ("node_attempt_id", non_empty_string()),
              ("node", key()),
              ("outcome", key()),
              ("kind", json!({"type":"string","enum":["success","failure"]})),
              ("command_status", run_command_status()),
              ("public_check_failures", public_check_failures()),
              ("triage_review_reason", json!({"type":"string","enum":["search_failed","issue_read_failed","lookup_failed","coverage_unverified","search_skipped","assessment_uncertain","evidence_expired","needs_input"]})),
              ("publication_failure", json!({"type":"string","enum":octacity_server_application::FactoryPublicationRejection::ALL})),
              ("published_pr", boolean()),
              ("preparation_failure", nullable(command_preparation_failure())),
            ],
            &[
              "terminal",
              "node_attempt_id",
              "node",
              "outcome",
              "kind",
              "command_status",
            ],
          )),
        ),
        (
          "execution_failure",
          nullable(object(
            [
              ("preparation_failure", json!({"type":"string", "enum":octacity_server_application::FlowPreparationFailure::ALL})),
              ("execution_not_started", json!({"type":"boolean"})),
              ("execution_timed_out", json!({"type":"boolean"})),
              ("runner_failure", json!({"type":"string", "enum":octacity_server_application::FactoryRunnerFailure::ALL})),
              ("budget_exceeded", object([
                ("resource", json!({"type":"string", "enum":octacity_server_application::BudgetResource::ALL})),
                ("actual", non_negative_integer()),
                ("limit", non_negative_integer()),
              ], &["resource", "actual", "limit"])),
              ("access_conflict", schema_ref("FactoryAccessProfileConflict")),
              ("credential_check_failed", json!({"type":"boolean"})),
              (
                "credential_check_failure",
                json!({"type":"string", "enum":octacity_server_application::CredentialCheckFailure::ALL}),
              ),
              (
                "environment_failure",
                json!({"type":"string", "enum":octacity_server_application::EnvironmentPreparationFailure::ALL}),
              ),
              ("environment_image", non_empty_string()),
              ("node_attempt_id", non_empty_string()),
              ("node", key()),
              ("build_id", nullable(non_empty_string())),
              ("rejection", nullable(schema_ref("FactoryFlowResultRejection"))),
            ],
            &["node_attempt_id", "node", "build_id", "rejection"],
          )),
        ),
        ("human_actions", json!({"type":"array","maxItems":octacity_server_application::MAX_FACTORY_RUN_SUMMARY_NODES,"items":schema_ref("FactoryNodeActionDescription")})),
        (
          "budget",
          object(
            [
              ("usage_incomplete", json!({"type":"boolean"})),
              ("usage", schema_ref("FactoryBudgetUsage")),
              ("limit", schema_ref("FactoryBudget")),
            ],
            &["usage", "limit"],
          ),
        ),
        (
          "latest_decision",
          nullable(object(
            [
              ("id", non_empty_string()),
              ("subject", schema_ref("FactoryCandidateSubject")),
              ("outcome", schema_ref("FactoryDecisionOutcome")),
            ],
            &["id", "subject", "outcome"],
          )),
        ),
        (
          "delivery",
          nullable(object(
            [
              ("id", non_empty_string()),
              ("decision_id", non_empty_string()),
              ("subject", schema_ref("FactoryCandidateSubject")),
              ("state", schema_ref("FactoryDeliveryState")),
            ],
            &["id", "decision_id", "subject", "state"],
          )),
        ),
        ("escalation", nullable(non_empty_string())),
      ],
      &[
        "base_revision",
        "candidate",
        "current_nodes",
        "active_node_count",
        "budget",
        "latest_decision",
        "delivery",
        "escalation",
      ],
    ),
  );
  schemas.insert(
    "FactoryRunSummaryResource".to_owned(),
    object(
      [
        ("issue_association", nullable(schema_ref("IssueWorkAssociation"))),
        ("diagnostics", schema_ref("FactoryRunSummaryDiagnostics")),
        ("id", non_empty_string()),
        ("project_id", non_empty_string()),
        ("work_id", non_empty_string()),
        ("configuration_id", non_empty_string()),
        ("configuration_version", positive_integer()),
        ("source", key()),
        ("external_identity", non_empty_string()),
        ("state", schema_ref("FactoryRunState")),
        ("version", positive_integer()),
        ("admitted_at_unix_ms", integer()),
        ("updated_at_unix_ms", integer()),
      ],
      &[
        "diagnostics",
        "id",
        "project_id",
        "work_id",
        "configuration_id",
        "configuration_version",
        "source",
        "external_identity",
        "state",
        "version",
        "admitted_at_unix_ms",
        "updated_at_unix_ms",
      ],
    ),
  );
  schemas.insert(
    "FactoryRunSummaryPage".to_owned(),
    object(
      [
        ("total", non_negative_integer()),
        ("items", bounded_array(schema_ref("FactoryRunSummaryResource"), 200)),
        (
          "next_cursor",
          nullable(json!({"type":"string","minLength":1,"maxLength":128})),
        ),
      ],
      &["total", "items", "next_cursor"],
    ),
  );
  schemas.insert(
    "FactoryPhaseReadyResource".to_owned(),
    object(
      [
        ("id", schema_ref("FactoryDigest")),
        ("policy_digest", schema_ref("FactoryDigest")),
        ("work_id", non_empty_string()),
        ("project_id", non_empty_string()),
        ("run_id", non_empty_string()),
        ("run_version", positive_integer()),
        ("flow_run_id", non_empty_string()),
        ("cycle_id", non_empty_string()),
        ("node", key()),
        ("generation", non_negative_integer()),
        (
          "severity",
          json!({"type":"string","enum":octacity_server_application::factory_finding_severities().collect::<Vec<_>>()}),
        ),
        ("project_priority", integer()),
        ("admitted_at_unix_ms", integer()),
      ],
      &[
        "id",
        "policy_digest",
        "work_id",
        "project_id",
        "run_id",
        "run_version",
        "flow_run_id",
        "cycle_id",
        "node",
        "generation",
        "severity",
        "project_priority",
        "admitted_at_unix_ms",
      ],
    ),
  );
  schemas.insert(
    "FactoryPhaseReadyPage".to_owned(),
    object(
      [
        ("total", non_negative_integer()),
        ("items", bounded_array(schema_ref("FactoryPhaseReadyResource"), 200)),
        (
          "next_cursor",
          nullable(json!({"type":"string","minLength":1,"maxLength":512})),
        ),
      ],
      &["total", "items", "next_cursor"],
    ),
  );
  flow::insert(schemas);
  issue_snapshot::insert(schemas);
  code::insert(schemas);
  let mut validation = schemas["FactoryFlowConfiguration"].clone();
  validation["properties"]["diagnostics"] = schema_ref("FactoryValidationDiagnostics");
  schemas.insert("FactoryFlowDefinitionValidation".to_owned(), validation);
  let mut root = schemas["FactoryFlowDefinition"].clone();
  root["properties"].as_object_mut().unwrap().remove("reference");
  root["required"]
    .as_array_mut()
    .unwrap()
    .retain(|field| field != "reference");
  schemas.insert("FactoryFlowRootDraft".to_owned(), root);
  schemas.insert(
    "FactoryFlowDefinitionDraft".to_owned(),
    object(
      [
        (
          "schema_slots",
          bounded_array(schema_ref("FactoryImmutableReferenceResource"), bounds.data_schemas),
        ),
        (
          "execution_defaults",
          bounded_map(schema_ref("FactoryFlowExecutionDefaults"), bounds.nodes),
        ),
        ("root", schema_ref("FactoryFlowRootDraft")),
        ("accepted_predecessor", schema_ref("FactoryFlowAcceptedPredecessor")),
        ("issue_snapshot", schema_ref("FactoryFlowIssueSnapshotInput")),
        ("limits", schema_ref("FactoryFlowAdmissionLimits")),
        (
          "data_schemas",
          bounded_array(schema_ref("FactoryFlowDataSchema"), bounds.data_schemas),
        ),
        (
          "pools",
          bounded_map(schema_ref("FactoryFlowPoolSettings"), bounds.schema_entries),
        ),
      ],
      &["root", "limits", "data_schemas"],
    ),
  );
  schemas.insert(
    "CreateFactoryFlowDefinitionRequest".to_owned(),
    object(
      [
        ("id", non_empty_string()),
        ("project_id", non_empty_string()),
        ("definition", schema_ref("FactoryFlowDefinitionDraft")),
      ],
      &["id", "project_id", "definition"],
    ),
  );
  schemas.insert(
    "ReplaceFactoryFlowDefinitionRequest".to_owned(),
    object(
      [("definition", schema_ref("FactoryFlowDefinitionDraft"))],
      &["definition"],
    ),
  );
  schemas.insert(
    "FactoryFlowDefinitionDetails".to_owned(),
    object(
      [
        ("project_id", non_empty_string()),
        ("flow", schema_ref("FactoryFlowConfiguration")),
        ("published_at_unix_ms", integer()),
        (
          "native_gate_policies",
          bounded_array(
            schema_ref("FactoryImmutableReferenceResource"),
            bounds.nodes * bounds.definitions,
          ),
        ),
      ],
      &["project_id", "flow", "published_at_unix_ms"],
    ),
  );
  schemas.insert(
    "FactoryFlowDefinitionMutationResponse".to_owned(),
    super::super::mutation_response("FactoryFlowDefinitionDetails"),
  );
  schemas.insert(
    "FactoryFlowDefinitionPage".to_owned(),
    object(
      [
        ("total", non_negative_integer()),
        ("items", bounded_array(schema_ref("FactoryFlowDefinitionDetails"), 200)),
        (
          "next_cursor",
          nullable(json!({"type":"string","minLength":1,"maxLength":128})),
        ),
      ],
      &["total", "items", "next_cursor"],
    ),
  );
  data::insert(schemas);
  bindings::insert(schemas);
  schemas.insert(
    "FactoryFlowExecutionDefaults".to_owned(),
    object(
      [
        (
          "capture_write_paths",
          schemas["FactoryFlowBuildBinding"]["properties"]["capture_write_paths"].clone(),
        ),
        (
          "capture_deliverables",
          schemas["FactoryFlowBuildBinding"]["properties"]["capture_deliverables"].clone(),
        ),
      ],
      &["capture_write_paths", "capture_deliverables"],
    ),
  );
  permissions::insert(schemas);
  schemas.insert(
    "FactoryDigest".to_owned(),
    json!({"type":"string","minLength":64,"maxLength":64,"pattern":"^[a-f0-9]{64}$"}),
  );
  schemas.insert(
    "FactoryBudget".to_owned(),
    object(
      [
        ("max_attempts", bounded_integer(1, bounds.attempts.into())),
        ("max_elapsed_millis", bounded_integer(1, bounds.elapsed_millis)),
        ("max_tokens", bounded_integer(0, bounds.tokens)),
        ("max_cost_micro_units", bounded_integer(0, bounds.cost_micro_units)),
        ("max_output_bytes", bounded_integer(0, bounds.output_bytes)),
      ],
      &[
        "max_attempts",
        "max_elapsed_millis",
        "max_tokens",
        "max_cost_micro_units",
        "max_output_bytes",
      ],
    ),
  );
  schemas.insert(
    "FactoryWipLimits".to_owned(),
    object(
      [
        ("max_active_runs", bounded_integer(1, bounds.active_runs.into())),
        ("max_active_nodes", bounded_integer(1, bounds.active_nodes.into())),
      ],
      &["max_active_runs", "max_active_nodes"],
    ),
  );
  schemas.insert(
    "FactoryConfigurationReference".to_owned(),
    object(
      [
        ("id", non_empty_string()),
        ("version", positive_integer()),
        ("project_id", non_empty_string()),
        ("definition_digest", schema_ref("FactoryDigest")),
      ],
      &["id", "version", "project_id", "definition_digest"],
    ),
  );
  schemas.insert(
    "ReplaceFactoryConfigurationRequest".to_owned(),
    object(
      [("definition", schema_ref("FactoryConfigurationDefinition"))],
      &["definition"],
    ),
  );
  schemas.insert(
    "CreateFactoryConfigurationRequest".to_owned(),
    object(
      [
        ("id", non_empty_string()),
        ("project_id", non_empty_string()),
        ("definition", schema_ref("FactoryConfigurationDefinition")),
      ],
      &["id", "project_id", "definition"],
    ),
  );
  for (name, published) in [
    ("FactoryConfigurationDefinition", false),
    ("FactoryConfigurationDocument", true),
  ] {
    let variant = |project: bool| {
      let binding = |reference: &str| object([("project_policy", schema_ref(reference))], &["project_policy"]);
      let legacy = || {
        if published {
          schema_ref("FactoryImmutableReferenceResource")
        } else {
          key()
        }
      };
      let mut fields = vec![
        (
          "admission_policy",
          if project {
            binding("FactoryLaunchPolicyRef")
          } else {
            legacy()
          },
        ),
        ("flow", schema_ref("FactoryFlowConfiguration")),
        ("wip_limits", schema_ref("FactoryWipLimits")),
        ("hard_budget", schema_ref("FactoryBudget")),
        (
          "permission_ceiling",
          if project {
            binding("FactoryAccessProfileRef")
          } else {
            legacy()
          },
        ),
        ("enabled", boolean()),
      ];
      if published {
        fields.push(("reference", schema_ref("FactoryConfigurationReference")));
      }
      let required: Vec<_> = fields.iter().map(|(name, _)| *name).collect();
      object(fields, &required)
    };
    // Whole-pair variants reject ambiguous mixed legacy/Project requests.
    schemas.insert(name.into(), json!({"oneOf":[variant(false),variant(true)]}));
  }
  schemas.insert(
    "FactoryConfigurationMutationResponse".to_owned(),
    super::super::mutation_response("FactoryConfigurationDetails"),
  );
  let kinds = octacity_server_application::factory_configuration_choice_kinds().collect::<Vec<_>>();
  schemas.insert("FactoryChoiceKind".to_owned(), json!({"type":"string","enum":kinds}));
  schemas.insert(
    "FactoryImmutableReferenceResource".to_owned(),
    object(
      [
        ("identity", non_empty_string()),
        ("version", non_empty_string()),
        ("digest", non_empty_string()),
      ],
      &["identity", "version", "digest"],
    ),
  );
  schemas.insert(
    "FactoryBuildConfigurationReferenceResource".to_owned(),
    object(
      [
        ("id", non_empty_string()),
        ("version", positive_integer()),
        ("project_id", non_empty_string()),
        ("definition_digest", non_empty_string()),
      ],
      &["id", "version", "project_id", "definition_digest"],
    ),
  );
  schemas.insert("FactoryChoiceReferenceResource".to_owned(),json!({"oneOf":[
    object([("kind",json!({"const":"immutable"})),("reference",schema_ref("FactoryImmutableReferenceResource"))],&["kind","reference"]),
    object([("kind",json!({"const":"build_configuration"})),("reference",schema_ref("FactoryBuildConfigurationReferenceResource"))],&["kind","reference"]),
  ]}));
  schemas.insert(
    "FactoryConfigurationChoiceResource".to_owned(),
    object(
      [
        ("identity", non_empty_string()),
        ("kind", schema_ref("FactoryChoiceKind")),
        ("alias", non_empty_string()),
        ("reference", schema_ref("FactoryChoiceReferenceResource")),
        ("metadata", schema_ref("FactoryChoiceMetadata")),
      ],
      &["identity", "kind", "alias", "reference"],
    ),
  );
  schemas.insert("FactoryChoiceMetadata".to_owned(), object([
    ("permission_declarations", schema_ref("FactoryPermissions")),
    ("profile_selection", schema_ref("FactoryProfileSelectorMetadata")),
    ("command_output", schema_ref("FactoryFlowDataSchema")),
    ("node_kinds", bounded_array(schema_ref("FactoryFlowNodeKind"),octacity_server_application::factory_flow_node_kinds().count())),
    ("signal_purposes", bounded_array(json!({"type":"string","enum":octacity_server_application::factory_signal_purposes().collect::<Vec<_>>()}),octacity_server_application::factory_signal_purposes().count())),
    ("enforcement", bounded_array(json!({"type":"string","enum":octacity_server_application::factory_permission_categories().collect::<Vec<_>>()}),octacity_server_application::factory_permission_categories().count())),
    ("compatible_choices", bounded_array(object([
      ("kind",schema_ref("FactoryChoiceKind")),("alias",non_empty_string())
    ], &["kind","alias"]), bounds.choice_entries)),
  ], &["node_kinds","signal_purposes","enforcement","compatible_choices"]));
  schemas.insert(
    "FactoryProfileSelectorMetadata".to_owned(),
    object(
      [
        ("provider", schema_ref("FactoryImmutableReferenceResource")),
        ("adapter", schema_ref("FactoryImmutableReferenceResource")),
        ("model", schema_ref("FactoryImmutableReferenceResource")),
        ("question_set", schema_ref("FactoryImmutableReferenceResource")),
        ("calibration", schema_ref("FactoryImmutableReferenceResource")),
        ("probability_semantics", schema_ref("FactoryImmutableReferenceResource")),
        (
          "mode",
          json!({"type":"string","enum":octacity_server_application::factory_signal_modes().collect::<Vec<_>>()}),
        ),
        ("baseline", non_empty_string()),
        (
          "candidates",
          json!({"type":"array","items":key(),"minItems":2,"maxItems":bounds.signal_choices,"uniqueItems":true}),
        ),
        (
          "minimum_probability",
          bounded_integer(0, u64::from(bounds.signal_probability_scale)),
        ),
        (
          "minimum_margin",
          bounded_integer(0, u64::from(bounds.signal_probability_scale)),
        ),
      ],
      &[
        "provider",
        "adapter",
        "model",
        "question_set",
        "calibration",
        "probability_semantics",
        "mode",
        "baseline",
        "candidates",
        "minimum_probability",
        "minimum_margin",
      ],
    ),
  );
  schemas.insert(
    "FactoryConfigurationChoicePage".to_owned(),
    object(
      [
        ("project_policy_defaults", schema_ref("FactoryProjectPolicyDefaults")),
        ("total", non_negative_integer()),
        ("items", array(schema_ref("FactoryConfigurationChoiceResource"))),
        (
          "next_cursor",
          nullable(json!({"type":"string","minLength":1,"maxLength":super::super::MAX_CURSOR_BYTES})),
        ),
      ],
      &["total", "items", "next_cursor"],
    ),
  );
  schemas.insert(
    "FactoryConfigurationDetails".to_owned(),
    object(
      [
        ("configuration", schema_ref("FactoryConfigurationDocument")),
        ("published_at_unix_ms", integer()),
        (
          "pool_policy_digests",
          json!({"type":"object", "additionalProperties":schema_ref("FactoryDigest")}),
        ),
      ],
      &["configuration", "published_at_unix_ms"],
    ),
  );
  schemas.insert("ValidateFactoryFlowDataSchemaRequest".into(), json!({"oneOf":[
    object([("project_id",non_empty_string()),("identity",key()),("version",key()),("shape",schema_ref("FactoryFlowValueSchema"))], &["project_id","identity","version","shape"]),
    object([("project_id",non_empty_string()),("identity",key()),("version",key()),("issue_fields",schema_ref("FactoryIssueFieldForm"))], &["project_id","identity","version","issue_fields"])
  ]}));
  schemas.insert(
    "FactoryConfigurationSummaryResource".to_owned(),
    object(
      [
        ("id", non_empty_string()),
        ("project_id", non_empty_string()),
        ("version", positive_integer()),
        ("enabled", boolean()),
        ("flow_name", non_empty_string()),
        ("created_at_unix_ms", integer()),
        ("published_at_unix_ms", integer()),
      ],
      &[
        "id",
        "project_id",
        "version",
        "enabled",
        "created_at_unix_ms",
        "published_at_unix_ms",
      ],
    ),
  );
  schemas.insert(
    "FactoryConfigurationSummaryPage".to_owned(),
    object(
      [
        ("total", non_negative_integer()),
        ("items", array(schema_ref("FactoryConfigurationSummaryResource"))),
        (
          "next_cursor",
          nullable(json!({"type":"string", "minLength":1, "maxLength":super::super::MAX_CURSOR_BYTES})),
        ),
      ],
      &["total", "items", "next_cursor"],
    ),
  );
}
