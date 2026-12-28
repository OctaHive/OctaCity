use serde_json::{Map, Value, json};

use octacity_server_application::{
  MAX_AGENT_LIST_PAGE_SIZE, MAX_AGENT_POOL_LIST_PAGE_SIZE, MAX_ARTIFACT_LIST_PAGE_SIZE,
  MAX_INTERNAL_TRIGGER_LIST_PAGE_SIZE, MAX_JOB_EVENT_PAGE_SIZE, MAX_JOB_EVENT_WAIT, MAX_PROJECT_LIST_PAGE_SIZE,
  MAX_SCHEDULE_CATCH_UP, MAX_SCHEDULE_EXPRESSION_BYTES, MAX_SCHEDULE_TIMEZONE_BYTES, MAX_WEBHOOK_VERIFICATION_HEADERS,
};

use super::{API_PREFIX, MANAGEMENT_FORBIDDEN_MESSAGE, MAX_CURSOR_BYTES, MAX_IDEMPOTENCY_KEY_BYTES};

pub(super) use operations::ParameterProfile;
pub use operations::{MANAGEMENT_OPERATIONS, ManagementOperation};

/// Builds the OpenAPI 3.1 document served by the running v1 adapter.
#[must_use]
pub fn openapi_document() -> Value {
  let mut paths = Map::new();
  paths.insert(
    format!("{API_PREFIX}/openapi.json"),
    json!({
      "get": {
        "operationId": "getOpenApiDocument",
        "summary": "Get this OpenAPI document",
        "tags": ["Discovery"],
        "security": [],
        "responses": {
          "200": {
            "description": "OpenAPI 3.1 document",
            "content": {"application/json": {"schema": {"type": "object"}}}
          },
          "429": {"$ref": "#/components/responses/ManagementRateLimited"}
        }
      }
    }),
  );
  for operation in MANAGEMENT_OPERATIONS {
    let path = paths
      .entry(operation.path.to_owned())
      .or_insert_with(|| Value::Object(Map::new()));
    path
      .as_object_mut()
      .expect("OpenAPI path item is an object")
      .insert(operation.method.to_ascii_lowercase(), operation_document(operation));
  }

  json!({
    "openapi": "3.1.0",
    "info": {
      "title": "OctaCity Management API",
      "version": "1.0.0",
      "description": "Trusted-network management API. This deployment mode intentionally performs no operator authentication; network isolation is required. Agent and webhook authentication are separate contracts."
    },
    "servers": [{"url": "/", "description": "Current OctaCity server"}],
    "security": [],
    "x-octacity-management-security": {
      "mode": "trusted_network_unauthenticated",
      "operator_authentication": false,
      "network_isolation_required": true,
      "agent_and_webhook_authentication_unchanged": true
    },
    "paths": paths,
    "components": {
      "schemas": component_schemas(),
      "securitySchemes": {"ProtectedManagementIngress":{"type":"http","scheme":"bearer",
        "description":"Requires an explicitly configured identity verifier over TLS or an authenticated local proxy channel. Headers alone are not accepted by the server."}},
      "responses": {
        "ManagementError": {
          "description": "Stable management API error",
          "content": {
            "application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}
          }
        },
        "ManagementForbidden": {
          "description": "Management authorization denied without disclosing policy or resource details",
          "content": {
            "application/json": {
              "schema": {"$ref": "#/components/schemas/ForbiddenErrorResponse"},
              "example": {
                "code": "forbidden",
                "message": MANAGEMENT_FORBIDDEN_MESSAGE,
                "request_id": "33333333-3333-4333-8333-333333333333"
              }
            }
          }
        },
        "ManagementRateLimited": {
          "description": "Per-client request rate exceeded",
          "headers": {
            "Retry-After": {
              "description": "Minimum retry delay in whole seconds",
              "schema": {"type": "integer", "minimum": 1}
            }
          },
          "content": {
            "application/json": {"schema": {"$ref": "#/components/schemas/ErrorResponse"}}
          }
        }
      }
    }
  })
}

fn operation_document(operation: &ManagementOperation) -> Value {
  let mut document = Map::from_iter([
    ("operationId".to_owned(), json!(operation.operation_id)),
    ("summary".to_owned(), json!(operation.summary)),
    ("tags".to_owned(), json!([operation.tag])),
    (
      "security".to_owned(),
      if operation.protected_ingress {
        json!([{"ProtectedManagementIngress":[]}])
      } else {
        json!([])
      },
    ),
    ("responses".to_owned(), responses(operation)),
  ]);
  if let Some(migration) = operation.deprecation {
    document.insert("deprecated".to_owned(), json!(true));
    document.insert("description".to_owned(), json!(migration));
  }
  let parameters = parameters(operation);
  if !parameters.is_empty() {
    document.insert("parameters".to_owned(), Value::Array(parameters));
  }
  if let Some(schema) = operation.request_schema {
    document.insert(
      "requestBody".to_owned(),
      json!({
        "required": true,
        "content": {"application/json": {"schema": schema_ref(schema)}}
      }),
    );
  }
  Value::Object(document)
}

fn responses(operation: &ManagementOperation) -> Value {
  let mut responses = Map::new();
  let mut success = json!({
    "description":"Successful operation",
    "content":{"application/json":{"schema":schema_ref(operation.response_schema)}}
  });
  if operation.no_store_response {
    success["headers"] = json!({
      "Cache-Control":{"description":"Task content must not be cached","schema":{"type":"string","const":"no-store"}},
      "ETag":{"description":"Strong exact Issue revision when this response describes one Issue","schema":{"type":"string"}}
    });
  }
  if operation.binary_response {
    success["content"] = json!({"application/octet-stream":{"schema":schema_ref(operation.response_schema)},"text/plain":{"schema":schema_ref(operation.response_schema)},"image/png":{"schema":schema_ref(operation.response_schema)}});
    success["headers"]["Content-Disposition"] = json!({"schema":{"type":"string","enum":["inline","attachment"]}});
    success["headers"]["X-Content-Type-Options"] = json!({"schema":{"type":"string","const":"nosniff"}});
    success["headers"]["Content-Security-Policy"] =
      json!({"schema":{"type":"string","const":"default-src 'none'; sandbox"}});
  }
  if operation.pending_response {
    success["headers"]["Location"] = json!({
      "description":"Exact retained request status URL; repeat the original POST to resume",
      "schema":{"type":"string","format":"uri-reference"}
    });
  }
  responses.insert(operation.success_status.to_owned(), success.clone());
  if operation.replay_success_response {
    responses.insert("200".to_owned(), success.clone());
  }
  if operation.pending_response {
    success["description"] = json!("Request retained; repeat the exact POST to resume publication");
    responses.insert("202".to_owned(), success);
  }
  for (status, description) in [
    ("400", "Invalid request"),
    ("404", "Resource not found"),
    ("409", "Durable state conflict"),
    ("500", "Internal server error"),
    ("503", "Required dependency unavailable"),
  ] {
    responses.insert(status.to_owned(), error_response(description));
  }
  responses.insert(
    "403".to_owned(),
    json!({"$ref": "#/components/responses/ManagementForbidden"}),
  );
  responses.insert("429".to_owned(), rate_limit_response());
  if operation.request_schema.is_some() {
    responses.insert("413".to_owned(), error_response("Request body too large"));
    responses.insert("415".to_owned(), error_response("Unsupported request media type"));
  }
  if operation.optimistic_precondition {
    responses.insert("428".to_owned(), error_response("Optimistic precondition required"));
  }
  if operation.precondition_failed_response {
    responses.insert("412".to_owned(), error_response("Optimistic precondition failed"));
  }
  if operation.capability_unavailable_response {
    responses.insert(
      "422".to_owned(),
      error_response("Selected adapter capability unavailable"),
    );
  }
  Value::Object(responses)
}

fn error_response(description: &str) -> Value {
  json!({"description": description, "$ref": "#/components/responses/ManagementError"})
}

fn rate_limit_response() -> Value {
  json!({"$ref": "#/components/responses/ManagementRateLimited"})
}

mod operations;
mod parameters;
mod schema;

use parameters::parameters;
use schema::component_schemas;

fn versioned_resource(definition_schema: &str) -> Value {
  object(
    [
      ("id", non_empty_string()),
      ("project_id", non_empty_string()),
      ("name", non_empty_string()),
      ("version", positive_integer()),
      ("definition", schema_ref(definition_schema)),
      ("published_at_unix_ms", integer()),
    ],
    &[
      "id",
      "project_id",
      "name",
      "version",
      "definition",
      "published_at_unix_ms",
    ],
  )
}

fn mutation_response(resource_schema: &str) -> Value {
  object(
    [
      ("disposition", schema_ref("MutationDisposition")),
      ("resource", schema_ref(resource_schema)),
    ],
    &["disposition", "resource"],
  )
}

fn object<'a>(properties: impl IntoIterator<Item = (&'a str, Value)>, required: &[&str]) -> Value {
  let properties = Map::from_iter(properties.into_iter().map(|(name, schema)| (name.to_owned(), schema)));
  json!({
    "type": "object",
    "properties": properties,
    "required": required,
    "additionalProperties": false
  })
}

fn schema_ref(name: &str) -> Value {
  json!({"$ref": format!("#/components/schemas/{name}")})
}

fn nullable(schema: Value) -> Value {
  json!({"anyOf": [schema, {"type": "null"}]})
}

fn string_enum(values: &[&str]) -> Value {
  json!({"type": "string", "enum": values})
}

fn non_empty_string() -> Value {
  json!({"type": "string", "minLength": 1})
}

fn integer() -> Value {
  json!({"type": "integer", "format": "int64"})
}

fn non_negative_integer() -> Value {
  json!({"type": "integer", "minimum": 0})
}

fn positive_integer() -> Value {
  json!({"type": "integer", "minimum": 1})
}

fn boolean() -> Value {
  json!({"type": "boolean"})
}

fn array(items: Value) -> Value {
  json!({"type": "array", "items": items})
}

fn unique_array(items: Value) -> Value {
  json!({"type": "array", "items": items, "uniqueItems": true})
}

fn string_map() -> Value {
  json!({"type": "object", "additionalProperties": {"type": "string"}})
}

#[cfg(test)]
mod preparation_failure_contract_tests {
  #[test]
  fn current_project_policy_read_exposes_the_version_definition_and_effective_limits() {
    let document = super::openapi_document();
    let operation = &document["paths"]["/api/v1/projects/{project_id}/policy"]["get"];
    assert_eq!(operation["operationId"], "getProjectPolicy");
    assert_eq!(
      operation["responses"]["200"]["content"]["application/json"]["schema"]["$ref"],
      "#/components/schemas/ProjectPolicySnapshot"
    );
    assert_eq!(
      document["components"]["schemas"]["ProjectPolicySnapshot"]["required"],
      serde_json::json!(["project_id", "version", "definition", "effective"])
    );
  }

  #[test]
  fn openapi_exposes_pinned_build_limit_evidence_without_requiring_it_on_legacy_stops() {
    let document = super::openapi_document();
    let schemas = &document["components"]["schemas"];
    assert_eq!(
      schemas["FactoryBuildLimitConflict"]["properties"]["resource"]["enum"],
      serde_json::json!(["artifact_count", "artifact_bytes", "report_count", "report_bytes"])
    );
    assert_eq!(
      schemas["FactoryNodeStopDiagnostic"]["properties"]["build_limit_conflict"]["$ref"],
      "#/components/schemas/FactoryBuildLimitConflict"
    );
    assert!(
      !schemas["FactoryNodeStopDiagnostic"]["required"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("build_limit_conflict"))
    );
    let sources = schemas["FactoryExecutionLimitSource"]["oneOf"].as_array().unwrap();
    assert!(
      sources
        .iter()
        .any(|source| source["properties"]["kind"]["const"] == "build_configuration")
    );
  }

  #[test]
  fn openapi_exposes_optional_measured_budget_overruns_without_changing_old_receipts() {
    let document = super::openapi_document();
    let failure =
      &document["components"]["schemas"]["FactoryRunSummaryDiagnostics"]["properties"]["execution_failure"]["anyOf"][0];
    let excess = &failure["properties"]["budget_exceeded"];
    assert_eq!(excess["required"], serde_json::json!(["resource", "actual", "limit"]));
    assert_eq!(
      excess["properties"]["resource"]["enum"],
      serde_json::json!(["attempts", "elapsed_time", "tokens", "cost", "output_bytes"])
    );
    assert_eq!(excess["properties"]["actual"]["minimum"], 0);
    assert!(
      !failure["required"]
        .as_array()
        .unwrap()
        .contains(&serde_json::json!("budget_exceeded"))
    );
  }

  #[test]
  fn openapi_retains_closed_pre_build_failure_codes_without_requiring_them_on_old_receipts() {
    let document = super::openapi_document();
    let schemas = &document["components"]["schemas"];
    let expected = serde_json::json!([
      "build_request_invalid",
      "build_configuration_invalid",
      "permissions_mismatch",
      "dispatch_deadline_exceeded",
      "repository_verifier_isolation_required",
      "protected_verifier_output_mismatch",
      "pr_rework_verification_unavailable",
      "pr_rework_verification_mismatch",
      "dependency_adapter_unavailable",
      "dependency_manifest_invalid",
      "dependency_candidate_invalid",
      "dependency_source_denied",
      "dependency_integrity_mismatch",
      "dependency_preparation_timeout",
      "dependency_download_interrupted",
      "dependency_resource_limit",
      "dependency_download_unavailable",
      "dependency_invocation_mismatch"
    ]);
    let execution_failure = &schemas["FactoryRunSummaryDiagnostics"]["properties"]["execution_failure"]["anyOf"][0];
    let node_stop = &schemas["FactoryNodeStopDiagnostic"];
    for (name, schema) in [("Run summary", execution_failure), ("node stop", node_stop)] {
      assert_eq!(schema["properties"]["preparation_failure"]["enum"], expected, "{name}");
      assert!(
        !schema["required"]
          .as_array()
          .unwrap()
          .contains(&serde_json::json!("preparation_failure")),
        "{name} must allow older records without a preparation failure"
      );
    }
  }
}
