-- Bounded terminal read model for both historical and new completed Runs.
-- The owner already verified the root resolution before committing Completed.
-- In a resolved cycle every non-terminal completion has a later successor.
-- Thus its highest-numbered completion is the terminal source selected by
-- FlowInterpreter::progress, including repeat exhaustion and parallel exits.
-- Never reinterpret graph edges here or fall back to a nested/older result.
-- Rust applies the common closed diagnostic allowlist to the observation.
CREATE VIEW factory_run_completion_discovery AS
SELECT run.id, jsonb_build_object(
  'summary', jsonb_build_object(
    'terminal', lifecycle.lifecycle #> '{progress,FlowResolved,terminal}',
    'node_attempt_id', node.id, 'node', node.node_key,
    'outcome', node.completion -> 'outcome', 'kind', outcome.value -> 'kind',
    'command_status', NULL),
  'schema_identity', outcome.value #> '{schema,identity}',
  'observation', jsonb_build_object(
    'status', observation.value #> '{payload,value,status}',
    'preparation_failure', observation.value #> '{payload,value,preparation_failure}',
    'classes', observation.value #> '{payload,value,classes}')
) AS source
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
  ORDER BY attempt.attempt_number DESC LIMIT 1
) node ON TRUE
JOIN factory_flow_records record ON record.node_attempt_id = node.id
  AND encode(record.id, 'hex') = node.completion ->> 'output_digest'
JOIN LATERAL (SELECT convert_from(record.document, 'UTF8')::jsonb AS value) observation ON TRUE
JOIN LATERAL jsonb_array_elements(definition.definition -> 'nodes') step(value)
  ON step.value ->> 'key' = node.node_key
JOIN LATERAL jsonb_array_elements(step.value -> 'outcomes') outcome(value)
  ON outcome.value -> 'key' = node.completion -> 'outcome'
WHERE run.state = 'completed';
