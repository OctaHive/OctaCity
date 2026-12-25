use super::*;

pub(super) fn insert_repository_schemas(schemas: &mut Map<String, Value>) {
  schemas.insert(
    "RepositorySelectionPolicy".to_owned(),
    object(
      [
        ("allowed_references", unique_array(non_empty_string())),
        ("default_reference", nullable(non_empty_string())),
        ("allow_exact_revision", boolean()),
      ],
      &["allowed_references", "default_reference", "allow_exact_revision"],
    ),
  );
  schemas.insert(
    "RepositoryDefinition".to_owned(),
    object(
      [
        ("vcs_integration_id", non_empty_string()),
        ("repository_locator", non_empty_string()),
        ("selection", schema_ref("RepositorySelectionPolicy")),
      ],
      &["vcs_integration_id", "repository_locator", "selection"],
    ),
  );
  schemas.insert(
    "CreateRepositoryRequest".to_owned(),
    object(
      [
        ("project_id", non_empty_string()),
        ("name", non_empty_string()),
        ("definition", schema_ref("RepositoryDefinition")),
      ],
      &["project_id", "name", "definition"],
    ),
  );
  schemas.insert(
    "PublishRepositoryVersionRequest".to_owned(),
    object([("definition", schema_ref("RepositoryDefinition"))], &["definition"]),
  );
  let mut repository = versioned_resource("RepositoryDefinition");
  repository["properties"]["definition_digest"] = schema_ref("FactoryDigest");
  schemas.insert("RepositoryResource".to_owned(), repository);
  schemas.insert(
    "RepositoryMutationResponse".to_owned(),
    mutation_response("RepositoryResource"),
  );
}

pub(super) fn insert_configuration_schemas(schemas: &mut Map<String, Value>) {
  insert_environment_schemas(schemas);
  schemas.insert(
    "ParameterType".to_owned(),
    string_enum(&["string", "integer", "boolean"]),
  );
  schemas.insert(
    "ParameterDefinition".to_owned(),
    object(
      [
        ("value_type", schema_ref("ParameterType")),
        ("required", boolean()),
        ("default", nullable(json!({}))),
      ],
      &["value_type", "required", "default"],
    ),
  );
  schemas.insert(
    "ParameterSchema".to_owned(),
    object(
      [
        (
          "parameters",
          json!({"type": "object", "additionalProperties": schema_ref("ParameterDefinition")}),
        ),
        ("deny_unknown", boolean()),
      ],
      &["parameters", "deny_unknown"],
    ),
  );
  schemas.insert(
    "TriggerKind".to_owned(),
    string_enum(&["manual", "scheduled", "external", "internal"]),
  );
  schemas.insert(
    "AgentRequirements".to_owned(),
    object(
      [
        ("capabilities", unique_array(non_empty_string())),
        ("labels", string_map()),
        ("minimum_cpu_millis", non_negative_integer()),
        ("minimum_memory_bytes", non_negative_integer()),
        ("minimum_disk_bytes", non_negative_integer()),
      ],
      &[
        "capabilities",
        "labels",
        "minimum_cpu_millis",
        "minimum_memory_bytes",
        "minimum_disk_bytes",
      ],
    ),
  );
  schemas.insert(
    "RuntimeClass".to_owned(),
    string_enum(&[
      "native",
      "oci_process",
      "oci_hypervisor",
      "host",
      "isolation",
      "virtualization",
    ]),
  );
  schemas.insert("PlatformOs".to_owned(), string_enum(&["linux", "windows", "macos"]));
  schemas.insert("PlatformArchitecture".to_owned(), string_enum(&["amd64", "arm64"]));
  schemas.insert(
    "Platform".to_owned(),
    object(
      [
        ("os", schema_ref("PlatformOs")),
        ("architecture", schema_ref("PlatformArchitecture")),
      ],
      &["os", "architecture"],
    ),
  );
  schemas.insert(
    "ExecutionGuarantee".to_owned(),
    string_enum(&[
      "filesystem_isolation",
      "process_isolation",
      "network_isolation",
      "resource_isolation",
      "hardware_virtualization",
    ]),
  );
  schemas.insert(
    "NetworkPolicy".to_owned(),
    json!({
      "oneOf": [
        object([("mode", json!({"const": "disabled"}))], &["mode"]),
        object([("mode", json!({"const": "unrestricted"}))], &["mode"]),
        object(
          [
            ("mode", json!({"const": "restricted"})),
            ("allowed_hosts", unique_array(non_empty_string()))
          ],
          &["mode", "allowed_hosts"]
        )
      ],
      "discriminator": {"propertyName": "mode"}
    }),
  );
  schemas.insert(
    "RuntimePolicy".to_owned(),
    object(
      [
        ("class", schema_ref("RuntimeClass")),
        ("operating_system", schema_ref("PlatformOs")),
        ("architecture", schema_ref("PlatformArchitecture")),
        ("host_platform", schema_ref("Platform")),
        ("required_guarantees", unique_array(schema_ref("ExecutionGuarantee"))),
        ("immutable_image", nullable(non_empty_string())),
        ("cpu_millis", non_negative_integer()),
        ("memory_bytes", non_negative_integer()),
        ("writable_disk_bytes", non_negative_integer()),
        ("timeout_seconds", non_negative_integer()),
        ("network", schema_ref("NetworkPolicy")),
        ("workload_identity_profile", nullable(non_empty_string())),
      ],
      &[
        "class",
        "operating_system",
        "architecture",
        "immutable_image",
        "cpu_millis",
        "memory_bytes",
        "writable_disk_bytes",
        "timeout_seconds",
        "network",
        "workload_identity_profile",
      ],
    ),
  );
  schemas.insert(
    "CachePolicy".to_owned(),
    object(
      [
        ("namespace", nullable(non_empty_string())),
        ("read", boolean()),
        ("write", boolean()),
      ],
      &["namespace", "read", "write"],
    ),
  );
  schemas.insert(
    "ArtifactPolicy".to_owned(),
    object(
      [
        ("artifact_count", non_negative_integer()),
        ("artifact_bytes", non_negative_integer()),
        ("report_count", non_negative_integer()),
        ("report_bytes", non_negative_integer()),
        ("single_output_bytes", non_negative_integer()),
      ],
      &[
        "artifact_count",
        "artifact_bytes",
        "report_count",
        "report_bytes",
        "single_output_bytes",
      ],
    ),
  );
  schemas.insert(
    "RetryClass".to_owned(),
    string_enum(&["execution_failure", "infrastructure_failure"]),
  );
  schemas.insert(
    "RetryPolicy".to_owned(),
    object(
      [
        ("max_attempts", positive_integer()),
        ("retry_on", unique_array(schema_ref("RetryClass"))),
      ],
      &["max_attempts", "retry_on"],
    ),
  );
  let mut repository_definition = object(
    [
      ("enabled", boolean()),
      (
        "job_concurrency_limit",
        json!({"type": "integer", "minimum": 1, "maximum": 10000}),
      ),
      ("repository_id", non_empty_string()),
      ("repository_version", positive_integer()),
      ("pipeline_id", non_empty_string()),
      ("pipeline_version", positive_integer()),
      ("parameters", schema_ref("ParameterSchema")),
      ("triggers", unique_array(schema_ref("TriggerKind"))),
      ("agent_requirements", schema_ref("AgentRequirements")),
      ("allowed_pools", unique_array(non_empty_string())),
      ("runtime", schema_ref("RuntimePolicy")),
      ("environment", nullable(schema_ref("BuildEnvironmentSelection"))),
      ("secrets_profile", nullable(non_empty_string())),
      ("cache", schema_ref("CachePolicy")),
      ("artifacts", schema_ref("ArtifactPolicy")),
      ("retry", schema_ref("RetryPolicy")),
    ],
    &[
      "enabled",
      "job_concurrency_limit",
      "repository_id",
      "repository_version",
      "pipeline_id",
      "pipeline_version",
      "parameters",
      "triggers",
      "agent_requirements",
      "allowed_pools",
      "runtime",
      "cache",
      "artifacts",
      "retry",
    ],
  );
  repository_definition["properties"]["source"] = json!({"type":"null"});
  let mut source_free_definition = repository_definition.clone();
  source_free_definition["properties"]["repository_id"] = json!({"type":"null"});
  source_free_definition["properties"]["repository_version"] = json!({"type":"null"});
  source_free_definition["properties"]["source"] = schema_ref("BuildSourceMode");
  let required = source_free_definition["required"].as_array_mut().unwrap();
  required.retain(|field| field != "repository_id" && field != "repository_version");
  required.push(json!("source"));
  schemas.insert(
    "BuildSourceMode".to_owned(),
    object(
      [("kind", json!({"type":"string", "const":"source_free_v1"}))],
      &["kind"],
    ),
  );
  schemas.insert(
    "BuildConfigurationDefinition".to_owned(),
    json!({
      "oneOf":[repository_definition, source_free_definition],
    }),
  );
  schemas.insert(
    "CreateBuildConfigurationRequest".to_owned(),
    object(
      [
        ("project_id", non_empty_string()),
        ("name", non_empty_string()),
        ("definition", schema_ref("BuildConfigurationDefinition")),
      ],
      &["project_id", "name", "definition"],
    ),
  );
  schemas.insert(
    "PublishBuildConfigurationVersionRequest".to_owned(),
    object(
      [("definition", schema_ref("BuildConfigurationDefinition"))],
      &["definition"],
    ),
  );
  schemas.insert(
    "BuildConfigurationResource".to_owned(),
    versioned_resource("BuildConfigurationDefinition"),
  );
  schemas.insert(
    "BuildConfigurationMutationResponse".to_owned(),
    mutation_response("BuildConfigurationResource"),
  );
}

fn insert_environment_schemas(schemas: &mut Map<String, Value>) {
  use octacity_server_application::{MAX_ENVIRONMENT_BINDINGS, MAX_PREPARATION_INPUTS, MAX_PREPARATION_SOURCES};

  let mut selection = object(
    [
      ("project_policy_version", positive_integer()),
      (
        "nodes",
        json!({
          "type": "object", "minProperties": 1, "maxProperties": MAX_ENVIRONMENT_BINDINGS,
          "additionalProperties": non_empty_string()
        }),
      ),
    ],
    &["project_policy_version", "nodes"],
  );
  selection["description"] = json!(
    "Reviewed Project environment selection for managed Factory Runs. Ordinary triggers reject Build Configurations with this selection."
  );
  schemas.insert("BuildEnvironmentSelection".to_owned(), selection);
  schemas.insert(
    "EnvironmentPreparationContract".to_owned(),
    object(
      [
        ("version", json!({"type":"string","const":"v1"})),
        ("execution", schema_ref("JobExecution")),
        (
          "managed_task_digest",
          json!({"type":"string","pattern":"^[0-9a-f]{64}$"}),
        ),
        ("platform", schema_ref("Platform")),
        ("base_image", non_empty_string()),
        ("adapter", nullable(schema_ref("FactoryImmutableReferenceResource"))),
        (
          "dependency_inputs",
          json!({
            "type": "array", "maxItems": MAX_PREPARATION_INPUTS,
            "items": object([("path", non_empty_string()), ("source", non_empty_string())], &["path", "source"])
          }),
        ),
        (
          "allowed_sources",
          json!({
            "type": "array", "maxItems": MAX_PREPARATION_SOURCES, "uniqueItems": true,
            "items": non_empty_string()
          }),
        ),
        (
          "limits",
          object(
            [
              ("cpu_millis", positive_integer()),
              ("memory_bytes", positive_integer()),
              ("disk_bytes", positive_integer()),
              ("elapsed_millis", positive_integer()),
            ],
            &["cpu_millis", "memory_bytes", "disk_bytes", "elapsed_millis"],
          ),
        ),
      ],
      &[
        "version",
        "execution",
        "platform",
        "base_image",
        "dependency_inputs",
        "allowed_sources",
        "limits",
      ],
    ),
  );
  schemas.insert(
    "ProjectEnvironmentBindings".to_owned(),
    json!({
      "type": "object", "maxProperties": MAX_ENVIRONMENT_BINDINGS,
      "additionalProperties": schema_ref("EnvironmentPreparationContract")
    }),
  );
}
