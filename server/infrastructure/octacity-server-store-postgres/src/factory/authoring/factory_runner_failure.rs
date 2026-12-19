use octacity_protocol::{RUNNER_FAILURE_EVENT_SCHEMA_VERSION, RuntimeTarget};
use octacity_server_domain::{AttemptId, JobId};
use octacity_server_job::JobRuntimePolicy;
use octacity_server_store::{FactoryRunnerFailure, JobEventReadVisibility, StoreError};
use serde_json::Value;
use sqlx::{PgPool, types::Json};

use crate::database::unavailable;

pub(crate) async fn read_job_image(
  pool: &PgPool,
  job: JobId,
  attempt: AttemptId,
  visibility: JobEventReadVisibility,
) -> Result<Option<String>, StoreError> {
  if !visibility.allows(&job) {
    return Ok(None);
  }
  let runtime: Option<Option<Json<JobRuntimePolicy>>> =
    sqlx::query_scalar("SELECT job_spec_template #> '{policy,runtime}' FROM jobs WHERE id = $1 AND attempt_id = $2")
      .bind(job.as_uuid())
      .bind(attempt.as_uuid())
      .fetch_optional(pool)
      .await
      .map_err(unavailable)?;
  Ok(match runtime.flatten().map(|runtime| runtime.0) {
    Some(JobRuntimePolicy::Current(runtime)) if runtime.target.validate().is_ok() => runtime.target.immutable_image,
    Some(JobRuntimePolicy::Legacy(runtime)) if runtime.validate().is_ok() => match runtime.target {
      RuntimeTarget::Oci { image, .. } => Some(image),
      RuntimeTarget::Native { .. } => None,
    },
    _ => None,
  })
}

pub(crate) async fn read_terminal_runner_failure(
  pool: &PgPool,
  job: JobId,
  attempt: AttemptId,
  visibility: JobEventReadVisibility,
) -> Result<Option<FactoryRunnerFailure>, StoreError> {
  if !visibility.allows(&job) {
    return Ok(None);
  }
  // The completing lease may be a reissue of the same Job. A single terminal
  // failed step provides the attribution; ignored errors have a success step.
  // Keep the candidate filter aligned with the partial index in migration 0137.
  // Schemas v4 and v5 contain exact historical messages. New events must have
  // a recognized code. Unclassified diagnostics cannot displace either one.
  let structured_codes = FactoryRunnerFailure::ALL
    .into_iter()
    .filter(|code| code.is_structured())
    .collect::<Vec<_>>();
  let code: Option<String> = sqlx::query_scalar(
    "WITH runner AS NOT MATERIALIZED (
       SELECT sequence, payload->'event'->>'schema_version' AS schema_version,
              payload->'event'->>'category' AS category, payload->'event'->'data' AS data
       FROM job_events AS event
       JOIN job_completions AS completion ON completion.job_id = event.job_id
         AND completion.lease_id = event.lease_id AND sequence <= completion.final_sequence
       JOIN jobs AS job ON job.id = event.job_id
       WHERE job.id = $1 AND job.attempt_id = $2 AND job.state = 'failed'
         AND completion.kind = 'failed' AND completion.failure_class IN ('execution', 'infrastructure')
         AND event_kind = 'runner' AND payload->>'source' = 'runner'
         AND (
           (payload #>> '{event,category}' = 'execution' AND (
             payload #>> '{event,data,type}' = 'run_finished' OR
             (payload #>> '{event,data,type}' = 'step_finished' AND payload #>> '{event,data,status}' = 'failed')
           )) OR (payload #>> '{event,category}' = 'diagnostic' AND payload #>> '{event,data,level}' = 'error')
         )
     ), terminal_run AS (
       SELECT sequence, data->>'run_id' AS run_id, data->>'status' AS status
       FROM runner WHERE category = 'execution' AND data->>'type' = 'run_finished'
       ORDER BY sequence DESC LIMIT 1
     ), failed_steps AS (
       SELECT runner.sequence, run_id, data->'step'->>'id' AS step_id
       FROM runner JOIN terminal_run ON data->>'run_id' = run_id AND runner.sequence < terminal_run.sequence
       WHERE status = 'failed' AND category = 'execution'
         AND data->>'type' = 'step_finished' AND data->>'status' = 'failed'
       LIMIT 2
     ), diagnostics AS (
       SELECT runner.sequence, schema_version,
              CASE
                WHEN schema_version = $3 AND $4::jsonb ? (data->>'failure_code') THEN data->>'failure_code'
                WHEN schema_version IN ('4', '5') THEN CASE data->>'message'
                  WHEN 'Command execution error: invalid Codex stdout stream' THEN 'codex_output_invalid'
                  WHEN 'Command execution error: invalid Codex stdout stream: Codex stream ended without a terminal event'
                    THEN 'codex_output_missing_terminal'
                END
              END AS failure_code
       FROM runner JOIN failed_steps ON data->>'run_id' = run_id AND data->>'step_id' = step_id
           AND runner.sequence < failed_steps.sequence
       WHERE (SELECT COUNT(*) FROM failed_steps) = 1 AND category = 'diagnostic' AND data->>'level' = 'error'
     )
     SELECT failure_code FROM diagnostics WHERE failure_code IS NOT NULL
     ORDER BY (schema_version = $3) DESC, sequence DESC LIMIT 1",
  )
  .bind(job.as_uuid())
  .bind(attempt.as_uuid())
  .bind(RUNNER_FAILURE_EVENT_SCHEMA_VERSION.to_string())
  .bind(Json(structured_codes))
  .fetch_optional(pool)
  .await
  .map_err(unavailable)?;
  Ok(code.and_then(|code| serde_json::from_value(Value::String(code)).ok()))
}
