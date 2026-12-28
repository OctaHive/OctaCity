CREATE FUNCTION job_event_runner_failure_evidence(payload JSON) RETURNS JSON
LANGUAGE SQL IMMUTABLE STRICT PARALLEL SAFE
RETURN (
  -- JSON operators cannot decode NUL into PostgreSQL text. Double decoded
  -- backslashes before encoding NUL as \0 so IDs and messages containing
  -- either NUL or the literal text "\0" remain distinct in this projection.
  WITH readable AS MATERIALIZED (
    SELECT replace(
      regexp_replace(payload::text, $pattern$\\\\|\\u005[cC]$pattern$, $replacement$\\u005c\\u005c$replacement$, 'g'),
      $nul$\u0000$nul$, $escaped$\u005c0$escaped$
    )::JSON AS value
  )
  SELECT runner_event
  FROM readable
  CROSS JOIN LATERAL (SELECT value->'event' AS runner_event) AS event
  CROSS JOIN LATERAL (SELECT runner_event->>'category' AS category, runner_event->'data' AS event_data) AS fields
  WHERE value->>'source' = 'runner' AND (
    (category = 'execution' AND (
      event_data->>'type' = 'run_finished' OR
      (event_data->>'type' = 'step_finished' AND event_data->>'status' = 'failed')
    )) OR (category = 'diagnostic' AND event_data->>'level' = 'error')
  )
);

DROP INDEX IF EXISTS job_events_runner_failure_evidence;
CREATE INDEX job_events_runner_failure_evidence
  ON job_events (job_id, lease_id, sequence)
  WHERE event_kind = 'runner' AND job_event_runner_failure_evidence(payload) IS NOT NULL;
