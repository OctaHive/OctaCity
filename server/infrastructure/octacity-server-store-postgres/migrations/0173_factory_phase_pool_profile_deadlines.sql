-- Only pending selections with a frozen profile deadline enter the due index.
-- Recover that deadline once for existing selections. Profile revisions retain
-- the original deadline, and a retained attempt is already past admission.
ALTER TABLE factory_phase_pool_selections ADD COLUMN profile_deadline_millis BIGINT;

WITH pending AS (
  SELECT selected.entry_id, MIN((convert_from(profile.document, 'UTF8')::jsonb ->> 'deadline')::bigint) AS deadline
  FROM factory_phase_pool_selections selected
  JOIN factory_runs run ON run.id = selected.run_id
  JOIN factory_flow_profile_selections profile ON profile.run_id = selected.run_id
    AND profile.input_digest = decode(selected.selection #>> '{entry,input,phase_input_digest}', 'hex')
  WHERE selected.dispatch_started IS NULL
    AND run.visible AND run.state NOT IN ('cancelled', 'completed')
    AND selected.cycle_id = (
      SELECT id FROM factory_workflow_cycles
      WHERE flow_run_id = selected.flow_run_id ORDER BY cycle_number DESC LIMIT 1
    )
    AND NOT EXISTS (
      SELECT 1 FROM factory_node_attempts node
      LEFT JOIN factory_flow_inputs frozen ON frozen.run_id = node.run_id AND frozen.id = node.input_digest
      WHERE node.run_id = selected.run_id AND node.workflow_cycle_id = selected.cycle_id
        AND node.node_key = selected.node_key AND (frozen.generation = selected.generation OR frozen.id IS NULL)
    )
  GROUP BY selected.entry_id
)
UPDATE factory_phase_pool_selections selected
SET profile_deadline_millis = pending.deadline
FROM pending
WHERE selected.entry_id = pending.entry_id;

DROP INDEX factory_phase_pool_pending_dispatch_idx;
CREATE INDEX factory_phase_pool_profile_deadlines_idx
  ON factory_phase_pool_selections (policy_id, profile_deadline_millis, entry_id)
  WHERE dispatch_started IS NULL AND profile_deadline_millis IS NOT NULL;
