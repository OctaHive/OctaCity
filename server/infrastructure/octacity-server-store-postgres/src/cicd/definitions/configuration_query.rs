use std::collections::BTreeMap;

use octacity_server_domain::{
  BuildConfigurationId, BuildConfigurationVersion, EntityKind, PipelineId, PipelineNodeId, ProjectId, RepositoryId,
  RepositoryVersion,
};
use octacity_server_factory::BuildConfigurationRef;
use octacity_server_store::{
  BuildEnvironmentSelection, FactoryBuildEnvironment, FactoryBuildEnvironmentPipeline, ProjectEnvironmentBindings,
  PublishedBuildConfiguration, PublishedRepository, StoreError, StoreOperation,
};
use sqlx::types::Json;

use crate::{
  cicd::definitions::configuration_row::{BuildConfigurationRow, RepositoryRow},
  database::{number, unavailable},
};

pub(crate) async fn repository<'e>(
  executor: impl sqlx::PgExecutor<'e>,
  repository_id: RepositoryId,
  version: RepositoryVersion,
) -> Result<PublishedRepository, StoreError> {
  let version = number(version.get(), StoreOperation::ReadRepositoryVersion)?;
  sqlx::query_as::<_, RepositoryRow>(
    "SELECT repository.id, repository.project_id, repository.name, version.version, \
       version.vcs_integration_id, version.repository_locator, version.selection_policy, \
       FLOOR(EXTRACT(EPOCH FROM version.published_at) * 1000)::BIGINT AS published_at_millis \
     FROM repositories AS repository \
     JOIN repository_versions AS version ON version.repository_id = repository.id \
     WHERE repository.id = $1 AND version.version = $2",
  )
  .bind(repository_id.as_uuid())
  .bind(version)
  .fetch_optional(executor)
  .await
  .map_err(unavailable)?
  .ok_or(StoreError::NotFound {
    entity: EntityKind::Repository,
  })?
  .try_into()
}

pub(crate) async fn build_configuration(
  pool: &sqlx::PgPool,
  configuration_id: BuildConfigurationId,
  version: BuildConfigurationVersion,
) -> Result<PublishedBuildConfiguration, StoreError> {
  let version = number(version.get(), StoreOperation::ReadBuildConfigurationVersion)?;
  sqlx::query_as::<_, BuildConfigurationRow>(
    "SELECT configuration.id, configuration.project_id, configuration.name, version.version, version.enabled, \
       version.repository_id, version.repository_version, version.pipeline_id, version.pipeline_version, \
       version.configuration_snapshot, \
       FLOOR(EXTRACT(EPOCH FROM version.published_at) * 1000)::BIGINT AS published_at_millis \
     FROM build_configurations AS configuration \
     JOIN build_configuration_versions AS version ON version.build_configuration_id = configuration.id \
     WHERE configuration.id = $1 AND version.version = $2",
  )
  .bind(configuration_id.as_uuid())
  .bind(version)
  .fetch_optional(pool)
  .await
  .map_err(unavailable)?
  .ok_or(StoreError::NotFound {
    entity: EntityKind::Configuration,
  })?
  .try_into()
}

/// Reads only the Project-local environment selections for the requested immutable Build versions.
pub(crate) async fn factory_build_environments(
  pool: &sqlx::PgPool,
  project: ProjectId,
  builds: &[&BuildConfigurationRef],
) -> Result<Vec<Option<FactoryBuildEnvironment>>, StoreError> {
  let operation = StoreOperation::ReadBuildConfigurationVersion;
  let ids = builds
    .iter()
    .map(|reference| reference.id().as_uuid())
    .collect::<Vec<_>>();
  let versions = builds
    .iter()
    .map(|reference| number(reference.version().get(), operation))
    .collect::<Result<Vec<_>, _>>()?;
  if builds.iter().any(|reference| reference.project_id() != project) {
    return Err(StoreError::InvalidInput {
      operation,
      source: octacity_server_store::StoreInputError::InvalidEnvironmentBinding,
    });
  }
  #[derive(sqlx::FromRow)]
  struct Selection {
    environment: Option<Json<BuildEnvironmentSelection>>,
    pipeline_id: Option<uuid::Uuid>,
    pipeline_nodes: Option<Json<Vec<PipelineNodeId>>>,
  }
  let selections: Vec<Selection> = sqlx::query_as(
    "SELECT NULLIF(version.configuration_snapshot -> 'environment', 'null'::jsonb) AS environment, \
         pipeline.pipeline_id, jsonb_path_query_array(pipeline.dag_snapshot, '$.nodes[*].id') AS pipeline_nodes \
     FROM unnest($2::uuid[], $3::bigint[]) WITH ORDINALITY AS requested(id, version, position) \
     LEFT JOIN build_configurations AS config ON config.id = requested.id AND config.project_id = $1 \
     LEFT JOIN build_configuration_versions AS version \
       ON version.build_configuration_id = config.id AND version.version = requested.version \
     LEFT JOIN pipeline_versions AS pipeline \
       ON pipeline.pipeline_id = version.pipeline_id AND pipeline.version = version.pipeline_version \
       AND NULLIF(version.configuration_snapshot -> 'environment', 'null'::jsonb) IS NOT NULL \
     ORDER BY requested.position",
  )
  .bind(project.as_uuid())
  .bind(ids)
  .bind(versions)
  .fetch_all(pool)
  .await
  .map_err(unavailable)?;
  let mut by_version: BTreeMap<_, Vec<_>> = BTreeMap::new();
  for (position, row) in selections.into_iter().enumerate() {
    if let Some(Json(selection)) = row.environment {
      let version = number(selection.project_policy_version.get(), operation)?;
      let id =
        PipelineId::from_uuid(row.pipeline_id.ok_or(StoreError::Unavailable)?).map_err(|_| StoreError::Unavailable)?;
      let Json(nodes) = row.pipeline_nodes.ok_or(StoreError::Unavailable)?;
      by_version
        .entry(version)
        .or_default()
        .push((position, selection, FactoryBuildEnvironmentPipeline { id, nodes }));
    }
  }
  let mut pins = vec![None; builds.len()];
  if by_version.is_empty() {
    return Ok(pins);
  }
  // Both publications are immutable. Fetch the policy bodies once, independently
  // of how many Build versions share one, then restore the request's order.
  let versions = by_version.keys().copied().collect::<Vec<_>>();
  let mut policies = project_environment_bindings(pool, project, &versions).await?;
  for (version, selections) in by_version {
    let policy = policies.remove(&version).ok_or(StoreError::Unavailable)?;
    let resolved = policy
      .resolve_builds(selections.iter().map(|(_, selection, _)| selection))
      .map_err(|source| StoreError::InvalidInput { operation, source })?;
    for ((position, _, pipeline), mut pin) in selections.into_iter().zip(resolved) {
      pin.pipeline = Some(pipeline);
      pins[position] = Some(pin);
    }
  }
  Ok(pins)
}

/// Reads the reviewed environment portion of each requested Project policy version.
pub(crate) async fn project_environment_bindings(
  pool: &sqlx::PgPool,
  project: ProjectId,
  versions: &[i64],
) -> Result<BTreeMap<i64, ProjectEnvironmentBindings>, StoreError> {
  let rows: Vec<(i64, Option<Json<ProjectEnvironmentBindings>>)> = sqlx::query_as(
    "SELECT version, NULLIF(policy -> 'environment_bindings', 'null'::jsonb) \
     FROM project_policy_versions WHERE project_id = $1 AND version = ANY($2)",
  )
  .bind(project.as_uuid())
  .bind(versions)
  .fetch_all(pool)
  .await
  .map_err(unavailable)?;
  Ok(
    rows
      .into_iter()
      .filter_map(|(version, bindings)| bindings.map(|Json(bindings)| (version, bindings)))
      .collect(),
  )
}
