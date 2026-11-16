//! Tombstones share identity locks with publication/admission and retain all exact versions.
use crate::{
  PostgresStore,
  database::unavailable,
  mutation::{MutationFacts, MutationIdentity, MutationKind, MutationStart, decode_outcome, encode_outcome},
};
use octacity_server_domain::EntityKind;
use octacity_server_store::*;
use serde_json::json;

#[async_trait::async_trait]
impl FactoryDefinitionStore for PostgresStore {
  async fn delete_factory_definition(
    &self,
    request: ManagementMutation<DeleteFactoryDefinition>,
  ) -> Result<DeleteFactoryDefinitionOutcome, ReplaceFactoryConfigurationError> {
    let (request, audit) = request.into_parts();
    let (select, update, entity) = match request.kind {
      FactoryDefinitionKind::Flow => (
        "SELECT current_version FROM factory_flow_definitions WHERE id=$1 AND project_id=$2 AND NOT deleted FOR UPDATE",
        "UPDATE factory_flow_definitions SET deleted=TRUE WHERE id=$1",
        EntityKind::FlowDefinition,
      ),
      FactoryDefinitionKind::Configuration => (
        "SELECT current_version FROM factory_configurations WHERE id=$1 AND project_id=$2 AND NOT deleted FOR UPDATE",
        "UPDATE factory_configurations SET deleted=TRUE WHERE id=$1",
        EntityKind::FactoryConfiguration,
      ),
    };
    let identity = MutationIdentity::new_management(
      &audit,
      MutationKind::DeleteFactoryDefinition,
      request.idempotency_key.to_string(),
      request.deleted_at,
      entity,
      &(
        request.project_id,
        request.kind,
        request.id.to_string(),
        request.expected_current_version,
      ),
    )?;
    let mut tx = match crate::mutation::begin(self.pool(), &identity).await? {
      MutationStart::Fresh(tx) => tx,
      MutationStart::Replay(value) => {
        let mut outcome: DeleteFactoryDefinitionOutcome = decode_outcome(value)?;
        outcome.disposition = MutationDisposition::Replayed;
        return Ok(outcome);
      }
    };
    // Both statements come from the closed resource-kind enum above.
    let row: Option<i64> = sqlx::query_scalar(select)
      .bind(request.id)
      .bind(request.project_id.as_uuid())
      .fetch_optional(&mut *tx)
      .await
      .map_err(unavailable)?;
    let version = row.ok_or(StoreError::NotFound { entity })?;
    if u64::try_from(version).ok() != Some(request.expected_current_version) {
      return Err(ReplaceFactoryConfigurationError::PreconditionFailed);
    }
    if request.kind == FactoryDefinitionKind::Flow {
      let referenced: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM factory_configuration_flow_definitions pin JOIN factory_configurations configuration ON configuration.id=pin.factory_configuration_id AND configuration.current_version=pin.factory_configuration_version WHERE pin.flow_definition_id=$1 AND NOT configuration.deleted)")
        .bind(request.id).fetch_one(&mut *tx).await.map_err(unavailable)?;
      if referenced {
        return Err(StoreError::Conflict { entity }.into());
      }
    }
    sqlx::query(update)
      .bind(request.id)
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
    let outcome = DeleteFactoryDefinitionOutcome {
      disposition: MutationDisposition::Applied,
      project_id: request.project_id,
      kind: request.kind,
      id: request.id.to_string(),
      deleted_at: request.deleted_at,
    };
    let facts = json!({"project_id":request.project_id,"kind":request.kind,"id":request.id.to_string()});
    crate::mutation::commit(
      tx,
      &identity,
      MutationFacts::management(&audit, request.project_id.to_string(), facts.clone(), facts),
      encode_outcome(&outcome)?,
    )
    .await?;
    Ok(outcome)
  }
}

/// Prevents a new publication from reusing a removed catalog identity, while allowing
/// inline definitions and exact historical reads. The lock fences concurrent deletion.
pub(crate) async fn require_available(
  tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  project: octacity_server_domain::ProjectId,
  closure: &octacity_server_factory::PinnedFlowDefinitionClosure,
) -> Result<(), StoreError> {
  lock_available(tx, project, closure, false).await
}

/// Lock all known identities in stable order before updating a publication root.
/// Exclusive locks avoid cross-publication share-to-update upgrades on shared dependencies.
pub(crate) async fn require_publication_available(
  tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  project: octacity_server_domain::ProjectId,
  closure: &octacity_server_factory::PinnedFlowDefinitionClosure,
) -> Result<(), StoreError> {
  lock_available(tx, project, closure, true).await
}

async fn lock_available(
  tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  project: octacity_server_domain::ProjectId,
  closure: &octacity_server_factory::PinnedFlowDefinitionClosure,
  exclusive: bool,
) -> Result<(), StoreError> {
  let ids: Vec<_> = closure
    .definitions()
    .iter()
    .map(|flow| flow.reference().id().as_uuid())
    .collect();
  let statement = if exclusive {
    "SELECT project_id, deleted FROM factory_flow_definitions WHERE id=ANY($1) ORDER BY id FOR UPDATE"
  } else {
    "SELECT project_id, deleted FROM factory_flow_definitions WHERE id=ANY($1) ORDER BY id FOR SHARE"
  };
  let rows: Vec<(uuid::Uuid, bool)> = sqlx::query_as(statement)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(unavailable)?;
  if rows
    .iter()
    .any(|(owner, deleted)| *owner != project.as_uuid() || *deleted)
  {
    return Err(StoreError::Conflict {
      entity: EntityKind::FlowDefinition,
    });
  }
  Ok(())
}
