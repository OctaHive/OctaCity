-- Project only closed eligibility facts from the exact, publicly disclosed terminal result.
ALTER TABLE factory_flow_records
  ADD COLUMN review_observation jsonb CHECK (
    jsonb_typeof(review_observation) = 'object' AND pg_column_size(review_observation) <= 1048576
  );

CREATE FUNCTION factory_completion_observation(
  payload jsonb, public_result boolean, eligibility_result boolean, deadline_expired boolean
) RETURNS jsonb
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
  SELECT jsonb_build_object(
    'eligibility', CASE WHEN eligibility_result THEN jsonb_build_object(
      'decision', left(payload ->> 'decision', 64),
      'duplicate_coverage', left(payload ->> 'duplicate_coverage', 64),
      'lookup_failure', left(payload #>> '{lookup,failure}', 64),
      'legacy_search_failed', COALESCE(jsonb_path_exists(payload,
        'strict $.lookup.observations[*] ? (@.connection == "issues" && @.tool == "search_issues" && @.status == "failed")',
        '{}'::jsonb, true), false),
      'deadline_expired', deadline_expired
    ) END,
    'observation', jsonb_build_object(
      'status', payload -> 'status',
      'preparation_failure', payload -> 'preparation_failure',
      'public_check_failures', CASE WHEN public_result THEN payload -> 'public_check_failures' END,
      'classes', payload -> 'classes'
    )
  )
$$;

CREATE OR REPLACE VIEW factory_run_completion_discovery AS
SELECT run.id, jsonb_build_object(
  'summary', jsonb_build_object(
    'terminal', lifecycle.lifecycle #> '{progress,FlowResolved,terminal}',
    'node_attempt_id', node.id, 'node', node.node_key,
    'outcome', node.completion -> 'outcome', 'kind', outcome.value -> 'kind',
    'command_status', NULL),
  'schema', outcome.value -> 'schema',
  'public_result', COALESCE(outcome.value -> 'public_result', 'false'::jsonb),
  'schema_identity', outcome.value #> '{schema,identity}'
) || COALESCE(record.review_observation, factory_completion_observation(
  (archive.value #> '{payload,value}')::jsonb,
  outcome.value -> 'public_result' = 'true'::jsonb, triage.public_result, NULL
)) AS source,
CASE WHEN legacy.gate IS NOT NULL THEN node.id END AS legacy_eligibility_attempt_id,
legacy.gate AS legacy_eligibility_gate
FROM factory_runs run
JOIN factory_run_current current ON current.run_id = run.id
JOIN factory_lifecycle_checkpoints lifecycle ON lifecycle.id = current.lifecycle_checkpoint_id
JOIN factory_flow_runs root ON root.id = (lifecycle.lifecycle #>> '{progress,FlowResolved,root}')::uuid
  AND root.factory_run_id = run.id AND root.parent_flow_run_id IS NULL
JOIN factory_flow_definition_versions definition
  ON definition.id = root.flow_definition_id AND definition.version = root.flow_definition_version
JOIN LATERAL (
  SELECT cycle.id FROM factory_workflow_cycles cycle WHERE cycle.flow_run_id = root.id
  ORDER BY cycle.cycle_number DESC LIMIT 1
) cycle ON TRUE
JOIN LATERAL (
  SELECT attempt.id, attempt.node_key, result.completion
  FROM factory_node_attempts attempt
  JOIN factory_node_attempt_completions result ON result.node_attempt_id = attempt.id
  WHERE attempt.run_id = run.id AND attempt.flow_run_id = root.id AND attempt.workflow_cycle_id = cycle.id
    AND EXISTS (
      SELECT FROM jsonb_array_elements(definition.definition -> 'transitions') AS transition(edge)
      WHERE edge ->> 'predecessor' = attempt.node_key AND edge ->> 'outcome' = result.outcome
        AND CASE
          WHEN (edge ->> 'max_repeats')::integer > 0 AND (
            SELECT count(*)
            FROM factory_node_attempts traversal
            JOIN factory_node_attempt_completions completed ON completed.node_attempt_id = traversal.id
            WHERE traversal.run_id = run.id AND traversal.flow_run_id = root.id
              AND traversal.node_key = attempt.node_key AND completed.outcome = result.outcome
          ) > (edge ->> 'max_repeats')::integer
            THEN edge ->> 'exhausted_terminal'
          WHEN edge #>> '{target,kind}' = 'terminal' THEN edge #>> '{target,key}'
        END = lifecycle.lifecycle #>> '{progress,FlowResolved,terminal}'
    )
  ORDER BY attempt.attempt_number DESC, attempt.created_at, attempt.id LIMIT 1
) node ON TRUE
JOIN factory_flow_records record ON record.node_attempt_id = node.id
  AND encode(record.id, 'hex') = node.completion ->> 'output_digest'
JOIN LATERAL jsonb_array_elements(definition.definition -> 'nodes') step(value)
  ON step.value ->> 'key' = node.node_key
CROSS JOIN LATERAL (
  SELECT CASE WHEN record.review_observation IS NULL THEN convert_from(record.document, 'UTF8')::json END AS value
) archive
JOIN LATERAL jsonb_array_elements(step.value -> 'outcomes') outcome(value)
  ON outcome.value -> 'key' = node.completion -> 'outcome'
  AND outcome.value -> 'schema' = CASE WHEN record.review_observation IS NOT NULL THEN record.schema_reference
    ELSE (archive.value #> '{payload,schema}')::jsonb END
CROSS JOIN LATERAL (
  SELECT outcome.value -> 'public_result' = 'true'::jsonb
      AND outcome.value #>> '{schema,identity}' = 'factory.triage.eligibility_accepted'
      AND outcome.value #>> '{schema,version}' IN ('v3', 'v4') AS public_result
) triage
CROSS JOIN LATERAL (
  SELECT CASE WHEN record.review_observation IS NULL AND triage.public_result
    AND node.completion ->> 'outcome' = 'review'
    AND step.value ->> 'kind' = 'deterministic_gate'
    AND jsonb_typeof(step.value -> 'gate') = 'object'
    THEN step.value -> 'gate' END AS gate
) legacy
WHERE run.state = 'completed';
