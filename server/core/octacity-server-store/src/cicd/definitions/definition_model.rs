use octacity_server_domain::{
  BuildConfigurationId, BuildConfigurationVersion, ProjectId, ProjectPolicyVersion, Timestamp, TriggerId,
  TriggerVersion,
};
use octacity_server_trigger::TriggerKind;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{
  IdempotencyKey, MutationDisposition, ProjectEnvironmentBindings, StoreError, StoreInputError, StoreOperation,
  cicd::model::require_bounded_json_object,
};

/// Publishes the next immutable policy document for one Project.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PublishProjectPolicy {
  /// Project that owns the policy lineage.
  pub project_id: ProjectId,
  /// Current version expected by the caller, or `None` for the initial policy.
  pub expected_current_version: Option<ProjectPolicyVersion>,
  /// Application-validated policy-directive document.
  pub policy: Value,
  /// Stable replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Authoritative publication time.
  pub published_at: Timestamp,
}

impl PublishProjectPolicy {
  /// Revalidates the generic persistence bounds at the adapter seam.
  pub fn validate(&self) -> Result<(), StoreError> {
    let invalid = |source| StoreError::InvalidInput {
      operation: StoreOperation::PublishProjectPolicy,
      source,
    };
    require_bounded_json_object(&self.policy).map_err(invalid)?;
    if let Some(bindings) = self.policy.get("environment_bindings") {
      let bindings = ProjectEnvironmentBindings::deserialize(bindings)
        .map_err(|_| invalid(StoreInputError::InvalidEnvironmentBinding))?;
      bindings.validate().map_err(invalid)?;
    }
    Ok(())
  }
}

/// Durable result of publishing one Project policy version.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct ProjectPolicyMutationOutcome {
  /// Whether the mutation was applied or replayed.
  pub disposition: MutationDisposition,
  /// Project that owns the published policy.
  pub project_id: ProjectId,
  /// Exact immutable version selected by the server.
  pub version: ProjectPolicyVersion,
}

/// Creates one immutable Trigger definition.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateTriggerDefinition {
  /// Stable Trigger identity selected once by the caller.
  pub id: TriggerId,
  /// Initial Trigger version. Creation currently accepts version one only.
  pub version: TriggerVersion,
  /// Build Configuration selected by this Trigger.
  pub configuration_id: BuildConfigurationId,
  /// Exact immutable Build Configuration version.
  pub configuration_version: BuildConfigurationVersion,
  /// Normalized Trigger origin.
  pub kind: TriggerKind,
  /// Whether new occurrences may be accepted.
  pub enabled: bool,
  /// Kind-specific bounded definition document.
  pub definition: Value,
  /// Stable replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Authoritative creation time.
  pub created_at: Timestamp,
}

/// Exact immutable manual Trigger definition returned to management queries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ManualTriggerDefinitionRecord {
  /// Stable Trigger identity.
  pub id: TriggerId,
  /// Exact immutable Trigger version.
  pub version: TriggerVersion,
  /// Target Build Configuration identity.
  pub configuration_id: BuildConfigurationId,
  /// Exact immutable Build Configuration version.
  pub configuration_version: BuildConfigurationVersion,
  /// Whether new occurrences may be accepted.
  pub enabled: bool,
  /// Bounded, credential-free manual Trigger definition document.
  pub definition: Value,
  /// Authoritative creation time.
  pub created_at: Timestamp,
}

impl CreateTriggerDefinition {
  /// Revalidates invariants at the persistence seam.
  pub fn validate(&self) -> Result<(), StoreError> {
    if self.version != TriggerVersion::INITIAL {
      return Err(StoreError::Conflict {
        entity: octacity_server_domain::EntityKind::Trigger,
      });
    }
    require_bounded_json_object(&self.definition).map_err(|source| StoreError::InvalidInput {
      operation: StoreOperation::CreateTriggerDefinition,
      source,
    })
  }
}

/// Durable result of creating one Trigger definition.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct TriggerDefinitionMutationOutcome {
  /// Whether the mutation was applied or replayed.
  pub disposition: MutationDisposition,
  /// Stable Trigger identity.
  pub trigger_id: TriggerId,
  /// Exact immutable Trigger version.
  pub version: TriggerVersion,
}

#[cfg(test)]
mod environment_policy_tests {
  use super::*;
  use serde_json::json;

  #[test]
  fn project_publication_requires_declared_inputs_and_approved_sources() {
    let mut request = PublishProjectPolicy {
      project_id: ProjectId::generate(),
      expected_current_version: None,
      policy: json!({
        "environment_bindings": {
          "unit-checks": {
            "version": "v1",
            "execution": {"commands": ["test"]},
            "platform": {"os": "linux", "architecture": "arm64"},
            "base_image": format!("registry.example/toolchain@sha256:{}", "a".repeat(64)),
            "dependency_inputs": [],
            "allowed_sources": [],
            "limits": {"cpu_millis": 500, "memory_bytes": 1024, "disk_bytes": 1024, "elapsed_millis": 1000}
          }
        }
      }),
      idempotency_key: "review-environment".parse().unwrap(),
      published_at: Timestamp::from_unix_millis(1000).unwrap(),
    };
    assert!(request.validate().is_ok(), "a prebuilt image may have no dependencies");
    let original = request.policy.clone();
    let binding = &mut request.policy["environment_bindings"]["unit-checks"];
    binding["dependency_inputs"] = json!([{"path":"Cargo.lock","source":"packages.example"}]);
    binding["allowed_sources"] = json!(["approved.example"]);
    binding["adapter"] = json!({"identity":"prepare.cargo","version":"v1","digest":"b".repeat(64)});
    assert!(
      request.validate().is_err(),
      "a dependency source must be on the reviewed allowlist"
    );
    request.policy["environment_bindings"]["unit-checks"]["allowed_sources"] = json!(["packages.example"]);
    assert!(
      request.validate().is_ok(),
      "a reviewed source and adapter qualify the declared input"
    );
    request.policy = original.clone();
    request.policy["environment_bindings"]["unit-checks"]["base_image"] =
      json!(format!("registry.example/bad image@sha256:{}", "a".repeat(64)));
    assert!(request.validate().is_err(), "the pinned image must be an OCI reference");
    request.policy = original;
    request.policy["environment_bindings"]["unit-checks"]
      .as_object_mut()
      .unwrap()
      .remove("dependency_inputs");
    assert!(
      request.validate().is_err(),
      "an endpoint must explicitly declare an empty dependency set"
    );
  }
}
