-- An unfinished publication from before this upgrade may already have sent POST.
-- A historical reservation has no dispatch owner and can only be observed.
ALTER TABLE factory_publication_write_reservations
  ALTER COLUMN fence DROP NOT NULL,
  ALTER COLUMN reservation_id DROP NOT NULL,
  ADD CONSTRAINT factory_publication_write_reservations_owner_pair
    CHECK ((fence IS NULL) = (reservation_id IS NULL));

INSERT INTO factory_publication_write_reservations (attempt_id)
SELECT attempt.id
FROM factory_runs AS run
JOIN factory_node_attempts AS attempt ON attempt.run_id = run.id
JOIN factory_flow_runs AS flow ON flow.id = attempt.flow_run_id
JOIN factory_flow_definition_versions AS definition
  ON definition.id = flow.flow_definition_id AND definition.version = flow.flow_definition_version
WHERE run.visible
  AND run.state NOT IN ('cancelled', 'completed')
  AND attempt.node_kind = 'trusted_action'
  AND attempt.workflow_cycle_id = (
    SELECT cycle.id FROM factory_workflow_cycles AS cycle
    WHERE cycle.flow_run_id = flow.id
    ORDER BY cycle.cycle_number DESC LIMIT 1
  )
  AND NOT EXISTS (
    SELECT 1 FROM factory_node_attempt_completions AS completion WHERE completion.node_attempt_id = attempt.id
  )
  AND NOT EXISTS (
    SELECT 1 FROM factory_node_stops AS stop WHERE stop.node_attempt_id = attempt.id
  )
  AND EXISTS (
    SELECT 1 FROM jsonb_array_elements(definition.definition -> 'nodes') AS node
    WHERE node ->> 'key' = attempt.node_key AND node #>> '{action,action}' = 'publish_candidate'
  )
ON CONFLICT (attempt_id) DO NOTHING;
