use std::str::FromStr as _;

use octacity_server_domain::{EntityKind, ProjectId, Timestamp};
use octacity_server_factory::{
  ExternalWorkIdentity, FactoryConfigurationId, FactoryConfigurationVersion, FactoryKey, FactoryRunId, FactoryRunState,
  FactoryRunVersion, FlowGateBinding, ImmutableReference, WorkEnvelopeId,
};
use octacity_server_store::{
  CurrentFactoryConfigurationPage, CurrentFactoryConfigurationSummary, FactoryFlowFailureReason,
  FactoryRunListVisibility, FactoryRunPage, FactoryRunPublicationRecovery, FactoryRunSummary, IssuePrExecutionStop,
  IssuePrRunStatus, ListFactoryRuns, ListProjectFactoryConfigurations, ReadVisibilityKind, StoreError,
};
use sqlx::{FromRow, PgPool, Postgres, Transaction, types::Json};

use crate::{
  database::unavailable,
  discovery::{positive, requested_row_limit, require_project, timestamp},
  read_visibility::sql_read_visibility,
};

#[derive(FromRow)]
struct ConfigurationSummaryRow {
  id: uuid::Uuid,
  project_id: uuid::Uuid,
  version: i64,
  enabled: bool,
  flow_name: Option<String>,
  created_at_millis: i64,
  published_at_millis: i64,
}

/// Narrow observation fragment from the exact verified terminal source. This is
/// private adapter input; the shared domain projector exposes only typed causes.
#[derive(serde::Deserialize)]
struct CompletionProjection {
  summary: octacity_server_store::FactoryRunCompletionSummary,
  schema: ImmutableReference,
  #[serde(default)]
  public_result: bool,
  observation: serde_json::Value,
  eligibility: Option<octacity_server_store::FactoryEligibilityObservation>,
}

impl CompletionProjection {
  fn into_summary(self) -> octacity_server_store::FactoryRunCompletionSummary {
    self.summary.with_observation(
      &self.schema,
      &self.observation,
      self.public_result,
      self.eligibility.as_ref(),
    )
  }
}

#[derive(FromRow)]
struct IssuePrRunRow {
  id: uuid::Uuid,
  work_id: uuid::Uuid,
  state: String,
  version: i64,
  completion: Option<Json<CompletionProjection>>,
  failure: Option<Json<IssuePrExecutionStop>>,
  flow_failure: Option<Json<FactoryFlowFailureReason>>,
  input_rejected: bool,
}

#[derive(FromRow)]
struct RunSummaryRow {
  completion: Option<sqlx::types::Json<CompletionProjection>>,
  diagnostics: sqlx::types::Json<octacity_server_store::FactoryRunSummaryDiagnostics>,
  id: uuid::Uuid,
  project_id: uuid::Uuid,
  work_id: uuid::Uuid,
  configuration_id: uuid::Uuid,
  configuration_version: i64,
  source_kind: String,
  external_identity: String,
  state: String,
  version: i64,
  admitted_at_millis: i64,
  updated_at_millis: i64,
}

#[derive(FromRow)]
struct RunDetailsRow {
  #[sqlx(flatten)]
  summary: RunSummaryRow,
  publication_recovery: Option<Json<PublicationRecoveryRow>>,
  legacy_gate: Option<Json<FlowGateBinding>>,
  legacy_record: Option<Vec<u8>>,
}

#[derive(serde::Deserialize)]
struct PublicationRecoveryRow {
  node_attempt_id: octacity_server_factory::NodeAttemptId,
  node: FactoryKey,
  recovery: octacity_server_store::FactoryActionRecovery,
}

#[derive(serde::Deserialize)]
struct ArchivedEligibilityRecord {
  input: ArchivedEligibilityInput,
  observed_at: Timestamp,
}

#[derive(serde::Deserialize)]
struct ArchivedEligibilityInput {
  payload: ArchivedEligibilityPayload,
}

#[derive(serde::Deserialize)]
struct ArchivedEligibilityPayload {
  schema: ImmutableReference,
  value: serde_json::Value,
}

pub(crate) async fn list_configurations(
  pool: &PgPool,
  request: ListProjectFactoryConfigurations,
) -> Result<CurrentFactoryConfigurationPage, StoreError> {
  if request.visibility().kind() == ReadVisibilityKind::None {
    return Ok(CurrentFactoryConfigurationPage {
      total: 0,
      items: Vec::new(),
      next_cursor: None,
    });
  }
  require_project(pool, request.project_id()).await?;
  let mut transaction = repeatable_read(pool).await?;
  let visibility = sql_read_visibility(request.visibility().view(), |id| id.as_uuid());
  let total: i64 = sqlx::query_scalar(
    "SELECT COUNT(*) FROM factory_configurations \
     WHERE project_id = $1 AND NOT deleted AND ($2 OR id = ANY($3::uuid[]))",
  )
  .bind(request.project_id().as_uuid())
  .bind(visibility.all)
  .bind(&visibility.identities)
  .fetch_one(&mut *transaction)
  .await
  .map_err(unavailable)?;
  let after = request.after();
  let rows = sqlx::query_as::<_, ConfigurationSummaryRow>(
    "SELECT configuration.id, configuration.project_id, version.version, version.enabled, \
            root_flow.definition ->> 'name' AS flow_name, \
            FLOOR(EXTRACT(EPOCH FROM configuration.created_at) * 1000)::BIGINT AS created_at_millis, \
            FLOOR(EXTRACT(EPOCH FROM version.published_at) * 1000)::BIGINT AS published_at_millis \
     FROM factory_configurations AS configuration \
     JOIN factory_configuration_versions AS version \
       ON version.factory_configuration_id = configuration.id \
      AND version.version = configuration.current_version \
     LEFT JOIN factory_configuration_flow_definitions AS root_pin \
       ON root_pin.factory_configuration_id = configuration.id \
      AND root_pin.factory_configuration_version = version.version AND root_pin.is_root \
     LEFT JOIN factory_flow_definition_versions AS root_flow \
       ON root_flow.id = root_pin.flow_definition_id AND root_flow.version = root_pin.flow_definition_version \
     WHERE configuration.project_id = $1 AND NOT configuration.deleted \
       AND ($2 OR configuration.id = ANY($3::uuid[])) \
       AND ($4::bigint IS NULL OR (configuration.created_at, configuration.id) < \
         (to_timestamp($4::double precision / 1000.0), $5::uuid)) \
     ORDER BY configuration.created_at DESC, configuration.id DESC LIMIT $6",
  )
  .bind(request.project_id().as_uuid())
  .bind(visibility.all)
  .bind(&visibility.identities)
  .bind(after.map(|position| position.created_at.unix_millis()))
  .bind(after.map(|position| position.configuration_id.as_uuid()))
  .bind(requested_row_limit(request.limit().get()))
  .fetch_all(&mut *transaction)
  .await
  .map_err(unavailable)?;
  transaction.commit().await.map_err(unavailable)?;
  let (items, next_cursor) = crate::discovery::decode_page(
    rows,
    request.limit().get(),
    decode_configuration,
    CurrentFactoryConfigurationSummary::page_position,
  )?;
  Ok(CurrentFactoryConfigurationPage {
    total: u64::try_from(total).map_err(|_| StoreError::Unavailable)?,
    items,
    next_cursor,
  })
}

pub(crate) async fn list_runs(pool: &PgPool, request: ListFactoryRuns) -> Result<FactoryRunPage, StoreError> {
  if request.visibility().kind() == ReadVisibilityKind::None {
    return Ok(FactoryRunPage {
      total: 0,
      items: Vec::new(),
      next_cursor: None,
    });
  }
  if let Some(project_id) = request.project_id() {
    require_project(pool, project_id).await?;
  }
  let mut transaction = repeatable_read(pool).await?;
  let visibility = sql_read_visibility(request.visibility().view(), |id| id.as_uuid());
  let filter = request.filter();
  let total: i64 = sqlx::query_scalar(
    "SELECT COUNT(*) FROM factory_runs AS run \
     JOIN factory_work_envelopes AS work ON work.id = run.work_envelope_id \
     JOIN factory_run_discovery discovery ON discovery.id = run.id \
     WHERE run.visible AND ($1::uuid IS NULL OR run.project_id = $1) \
       AND ($2 OR run.id = ANY($3::uuid[])) \
       AND ($4::uuid IS NULL OR run.factory_configuration_id = $4) \
       AND ($5::text IS NULL OR work.source_kind = $5) \
       AND ($6::text IS NULL OR run.state = $6) \
       AND ($7::bigint IS NULL OR run.admitted_at >= to_timestamp($7::double precision / 1000.0)) \
       AND ($8::bigint IS NULL OR run.admitted_at < to_timestamp($8::double precision / 1000.0)) \
       AND ($9::text IS NULL OR discovery.decision_outcome = $9) \
       AND ($10::text IS NULL OR discovery.delivery_state = $10)",
  )
  .bind(request.project_id().map(ProjectId::as_uuid))
  .bind(visibility.all)
  .bind(&visibility.identities)
  .bind(filter.configuration_id.map(FactoryConfigurationId::as_uuid))
  .bind(filter.source.as_ref().map(FactoryKey::as_str))
  .bind(filter.state.map(FactoryRunState::as_str))
  .bind(filter.admitted_from.map(|time| time.unix_millis()))
  .bind(filter.admitted_before.map(|time| time.unix_millis()))
  .bind(filter.decision.map(|outcome| outcome.as_str()))
  .bind(filter.delivery_state.map(|state| state.as_str()))
  .fetch_one(&mut *transaction)
  .await
  .map_err(unavailable)?;
  let after = request.after();
  let rows = sqlx::query_as::<_, RunSummaryRow>(
    "SELECT run.id, run.project_id, run.work_envelope_id AS work_id, \
            run.factory_configuration_id AS configuration_id, \
            run.factory_configuration_version AS configuration_version, \
            work.source_kind, work.external_identity, run.state, run.version, discovery.diagnostics, completion.source AS completion, \
            FLOOR(EXTRACT(EPOCH FROM run.admitted_at) * 1000)::BIGINT AS admitted_at_millis, \
            FLOOR(EXTRACT(EPOCH FROM run.updated_at) * 1000)::BIGINT AS updated_at_millis \
     FROM factory_runs AS run \
     JOIN factory_work_envelopes AS work ON work.id = run.work_envelope_id \
     JOIN factory_run_discovery discovery ON discovery.id = run.id \
     LEFT JOIN factory_run_completion_discovery completion ON completion.id = run.id \
     WHERE run.visible AND ($1::uuid IS NULL OR run.project_id = $1) \
       AND ($2 OR run.id = ANY($3::uuid[])) \
       AND ($4::uuid IS NULL OR run.factory_configuration_id = $4) \
       AND ($5::text IS NULL OR work.source_kind = $5) \
       AND ($6::text IS NULL OR run.state = $6) \
       AND ($7::bigint IS NULL OR run.admitted_at >= to_timestamp($7::double precision / 1000.0)) \
       AND ($8::bigint IS NULL OR run.admitted_at < to_timestamp($8::double precision / 1000.0)) \
       AND ($9::text IS NULL OR discovery.decision_outcome = $9) \
       AND ($10::text IS NULL OR discovery.delivery_state = $10) \
       AND ($11::bigint IS NULL OR (run.admitted_at, run.id) < \
         (to_timestamp($11::double precision / 1000.0), $12::uuid)) \
     ORDER BY run.admitted_at DESC, run.id DESC LIMIT $13",
  )
  .bind(request.project_id().map(ProjectId::as_uuid))
  .bind(visibility.all)
  .bind(&visibility.identities)
  .bind(filter.configuration_id.map(FactoryConfigurationId::as_uuid))
  .bind(filter.source.as_ref().map(FactoryKey::as_str))
  .bind(filter.state.map(FactoryRunState::as_str))
  .bind(filter.admitted_from.map(|time| time.unix_millis()))
  .bind(filter.admitted_before.map(|time| time.unix_millis()))
  .bind(filter.decision.map(|outcome| outcome.as_str()))
  .bind(filter.delivery_state.map(|state| state.as_str()))
  .bind(after.map(|position| position.admitted_at.unix_millis()))
  .bind(after.map(|position| position.run_id.as_uuid()))
  .bind(requested_row_limit(request.limit().get()))
  .fetch_all(&mut *transaction)
  .await
  .map_err(unavailable)?;
  transaction.commit().await.map_err(unavailable)?;
  let (items, next_cursor) = crate::discovery::decode_page(
    rows,
    request.limit().get(),
    decode_run,
    FactoryRunSummary::page_position,
  )?;
  Ok(FactoryRunPage {
    total: u64::try_from(total).map_err(|_| StoreError::Unavailable)?,
    items,
    next_cursor,
  })
}

pub(crate) async fn read_run(
  pool: &PgPool,
  run_id: FactoryRunId,
  visibility: FactoryRunListVisibility,
) -> Result<FactoryRunSummary, StoreError> {
  if !visibility.allows(&run_id) {
    return Err(not_found(EntityKind::FactoryRun));
  }
  sqlx::query_as::<_, RunDetailsRow>(
    "SELECT run.id, run.project_id, run.work_envelope_id AS work_id, \
            run.factory_configuration_id AS configuration_id, \
            run.factory_configuration_version AS configuration_version, \
            work.source_kind, work.external_identity, run.state, run.version, discovery.diagnostics, completion.source AS completion, \
            FLOOR(EXTRACT(EPOCH FROM run.admitted_at) * 1000)::BIGINT AS admitted_at_millis, \
            FLOOR(EXTRACT(EPOCH FROM run.updated_at) * 1000)::BIGINT AS updated_at_millis, \
            completion.legacy_eligibility_gate AS legacy_gate, legacy.document AS legacy_record, \
            publication.item AS publication_recovery \
     FROM factory_runs AS run \
     JOIN factory_work_envelopes AS work ON work.id = run.work_envelope_id \
     JOIN factory_run_discovery discovery ON discovery.id = run.id \
     JOIN factory_run_current current ON current.run_id = run.id \
     JOIN factory_lifecycle_checkpoints lifecycle ON lifecycle.id = current.lifecycle_checkpoint_id \
     LEFT JOIN factory_run_completion_discovery completion ON completion.id = run.id \
     LEFT JOIN factory_flow_records legacy ON legacy.node_attempt_id = completion.legacy_eligibility_attempt_id \
     LEFT JOIN LATERAL ( \
       SELECT jsonb_build_object('node_attempt_id', node.id, 'node', node.node_key, 'recovery', reason.value) AS item \
       FROM jsonb_each(lifecycle.lifecycle -> 'recovering_actions') AS reason \
       JOIN factory_node_attempts node ON node.id = reason.key::uuid AND node.run_id = run.id \
       WHERE run.state NOT IN ('cancelled', 'completed') \
         AND reason.value ->> 'kind' IN ('publication_timed_out', 'publication_unconfirmed', 'publication_preparation_failed') \
       ORDER BY node.flow_run_id, node.workflow_cycle_id, node.node_key, node.attempt_number LIMIT 1 \
     ) publication ON TRUE \
     WHERE run.id = $1 AND run.visible",
  )
  .bind(run_id.as_uuid())
  .fetch_optional(pool)
  .await
  .map_err(unavailable)?
  .map(decode_run_details)
  .transpose()?
  .ok_or_else(|| not_found(EntityKind::FactoryRun))
}

pub(crate) async fn read_issue_pr_run_statuses(
  pool: &PgPool,
  project: ProjectId,
  runs: &[FactoryRunId],
) -> Result<Vec<IssuePrRunStatus>, StoreError> {
  if runs.is_empty() {
    return Ok(Vec::new());
  }
  let rows = sqlx::query_as::<_, IssuePrRunRow>(concat!(
    "SELECT run.id, run.work_envelope_id AS work_id, run.state, run.version, completion.source AS completion, stop.failure, \
       NULLIF(lifecycle.lifecycle #> '{flow_failure,reason}', 'null'::jsonb) AS flow_failure, \
       COALESCE(jsonb_typeof(lifecycle.lifecycle -> 'input_rejection') = 'object', false) AS input_rejected \
     FROM factory_runs run LEFT JOIN factory_run_completion_discovery completion ON completion.id=run.id \
     LEFT JOIN factory_run_current current ON current.run_id=run.id AND run.state='stopped' \
     LEFT JOIN factory_lifecycle_checkpoints lifecycle ON lifecycle.id=current.lifecycle_checkpoint_id \
     LEFT JOIN LATERAL (", include_str!("issue_pr_current_stop.sql"), ") stop ON TRUE \
     WHERE run.project_id=$1 AND run.id=ANY($2) AND run.visible"
  ))
  .bind(project.as_uuid())
  .bind(runs.iter().map(|run| run.as_uuid()).collect::<Vec<_>>())
  .fetch_all(pool)
  .await
  .map_err(unavailable)?;
  rows
    .into_iter()
    .map(|row| {
      Ok(IssuePrRunStatus {
        run_id: FactoryRunId::from_uuid(row.id).map_err(|_| StoreError::Unavailable)?,
        work_id: WorkEnvelopeId::from_uuid(row.work_id).map_err(|_| StoreError::Unavailable)?,
        state: FactoryRunState::from_str(&row.state).map_err(|_| StoreError::Unavailable)?,
        version: FactoryRunVersion::new(positive(row.version)?).map_err(|_| StoreError::Unavailable)?,
        completion: row.completion.map(|Json(row)| row.into_summary()),
        failure: row.failure.map(|Json(row)| row),
        flow_failure: row.flow_failure.map(|Json(row)| row),
        input_rejected: row.input_rejected,
      })
    })
    .collect()
}

fn decode_run_details(mut row: RunDetailsRow) -> Result<FactoryRunSummary, StoreError> {
  row.summary.diagnostics.0.publication_recovery = row
    .publication_recovery
    .and_then(|Json(row)| FactoryRunPublicationRecovery::from_action(row.node_attempt_id, row.node, &row.recovery));
  if let (Some(Json(completion)), Some(Json(gate)), Some(document)) =
    (&mut row.summary.completion, row.legacy_gate, row.legacy_record)
    && let Some(eligibility) = &mut completion.eligibility
  {
    // Decode the original bytes so JSONB normalization cannot change gate operands.
    let record: ArchivedEligibilityRecord = serde_json::from_slice(&document).map_err(|_| StoreError::Unavailable)?;
    eligibility.replay_deadline(
      &gate,
      &completion.summary.outcome,
      &record.input.payload.schema,
      &record.input.payload.value,
      &completion.schema,
      record.observed_at,
    );
  }
  decode_run(row.summary)
}

fn decode_configuration(row: ConfigurationSummaryRow) -> Result<CurrentFactoryConfigurationSummary, StoreError> {
  Ok(CurrentFactoryConfigurationSummary {
    id: FactoryConfigurationId::from_uuid(row.id).map_err(|_| StoreError::Unavailable)?,
    project_id: ProjectId::from_uuid(row.project_id).map_err(|_| StoreError::Unavailable)?,
    version: FactoryConfigurationVersion::new(positive(row.version)?).map_err(|_| StoreError::Unavailable)?,
    enabled: row.enabled,
    flow_name: row.flow_name,
    created_at: timestamp(row.created_at_millis)?,
    published_at: timestamp(row.published_at_millis)?,
  })
}

fn decode_run(row: RunSummaryRow) -> Result<FactoryRunSummary, StoreError> {
  let mut diagnostics = row.diagnostics.0;
  diagnostics.completion = row.completion.map(|Json(row)| row.into_summary());
  Ok(FactoryRunSummary {
    issue_association: None,
    diagnostics,
    id: FactoryRunId::from_uuid(row.id).map_err(|_| StoreError::Unavailable)?,
    project_id: ProjectId::from_uuid(row.project_id).map_err(|_| StoreError::Unavailable)?,
    work_id: WorkEnvelopeId::from_uuid(row.work_id).map_err(|_| StoreError::Unavailable)?,
    configuration_id: FactoryConfigurationId::from_uuid(row.configuration_id).map_err(|_| StoreError::Unavailable)?,
    configuration_version: FactoryConfigurationVersion::new(positive(row.configuration_version)?)
      .map_err(|_| StoreError::Unavailable)?,
    source: FactoryKey::new(row.source_kind).map_err(|_| StoreError::Unavailable)?,
    external_identity: ExternalWorkIdentity::new(row.external_identity).map_err(|_| StoreError::Unavailable)?,
    state: FactoryRunState::from_str(&row.state).map_err(|_| StoreError::Unavailable)?,
    version: FactoryRunVersion::new(positive(row.version)?).map_err(|_| StoreError::Unavailable)?,
    admitted_at: timestamp(row.admitted_at_millis)?,
    updated_at: timestamp(row.updated_at_millis)?,
  })
}

async fn repeatable_read(pool: &PgPool) -> Result<Transaction<'_, Postgres>, StoreError> {
  let mut transaction = pool.begin().await.map_err(unavailable)?;
  sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
    .execute(&mut *transaction)
    .await
    .map_err(unavailable)?;
  Ok(transaction)
}

const fn not_found(entity: EntityKind) -> StoreError {
  StoreError::NotFound { entity }
}
