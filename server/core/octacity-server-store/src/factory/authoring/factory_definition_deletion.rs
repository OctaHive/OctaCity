//! Removes authoring identities from new use while retaining immutable execution history.
use crate::{IdempotencyKey, ManagementMutation, MutationDisposition, ReplaceFactoryConfigurationError};
use octacity_server_domain::{ProjectId, Timestamp};
use serde::{Deserialize, Serialize};

/// The existing Factory authoring resources, not CI Pipeline definitions.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryDefinitionKind {
  /// An independently published Flow.
  Flow,
  /// A launchable Factory Configuration.
  Configuration,
}

/// Reviewed identity and current-version precondition; never deletes retained versions.
#[derive(Clone, Debug)]
pub struct DeleteFactoryDefinition {
  /// Owning authorized Project.
  pub project_id: ProjectId,
  /// Resource selected by the endpoint.
  pub kind: FactoryDefinitionKind,
  /// Stable authoring identity.
  pub id: uuid::Uuid,
  /// Last reviewed current publication.
  pub expected_current_version: u64,
  /// Security-scoped replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Trusted deletion time.
  pub deleted_at: Timestamp,
}

/// Durable deletion receipt, also returned after a lost acknowledgement.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct DeleteFactoryDefinitionOutcome {
  /// New mutation or original replay.
  pub disposition: MutationDisposition,
  /// Owning Project.
  pub project_id: ProjectId,
  /// Removed resource kind.
  pub kind: FactoryDefinitionKind,
  /// Removed identity.
  pub id: String,
  /// Original deletion time.
  pub deleted_at: Timestamp,
}

/// Atomic deletion, strong preconditions, security-scoped replay, audit and outbox.
#[async_trait::async_trait]
pub trait FactoryDefinitionStore: Send + Sync {
  /// Hides current discovery and prevents new use, preserving exact historical reads.
  async fn delete_factory_definition(
    &self,
    request: ManagementMutation<DeleteFactoryDefinition>,
  ) -> Result<DeleteFactoryDefinitionOutcome, ReplaceFactoryConfigurationError>;
}
