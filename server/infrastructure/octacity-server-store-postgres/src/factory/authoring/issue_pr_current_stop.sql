-- Follow the latest cycle of each reachable Flow, as FlowRuntimeHistory does.
WITH RECURSIVE current_cycle(flow_id, cycle_id) AS (
  SELECT root.id, cycle.id
  FROM factory_flow_runs root
  CROSS JOIN LATERAL (
    SELECT id FROM factory_workflow_cycles
    WHERE flow_run_id=root.id ORDER BY cycle_number DESC LIMIT 1
  ) cycle
  WHERE run.state='stopped' AND root.factory_run_id=run.id AND root.parent_flow_run_id IS NULL
  UNION ALL
  SELECT child.id, cycle.id
  FROM current_cycle parent
  JOIN factory_node_attempts call ON call.flow_run_id=parent.flow_id AND call.workflow_cycle_id=parent.cycle_id
  JOIN factory_flow_runs child ON child.factory_run_id=run.id
    AND child.parent_flow_run_id=parent.flow_id AND child.parent_node_attempt_id=call.id
  CROSS JOIN LATERAL (
    SELECT id FROM factory_workflow_cycles
    WHERE flow_run_id=child.id ORDER BY cycle_number DESC LIMIT 1
  ) cycle
)
SELECT receipt.value AS failure
FROM factory_node_stops stop
JOIN factory_node_attempts attempt ON attempt.id=stop.node_attempt_id
JOIN current_cycle cycle ON cycle.flow_id=attempt.flow_run_id AND cycle.cycle_id=attempt.workflow_cycle_id
CROSS JOIN LATERAL (SELECT convert_from(stop.document, 'UTF8')::jsonb AS value) receipt
WHERE stop.run_id=run.id AND receipt.value #>> '{reason,kind}'='execution_failed'
  AND NOT EXISTS (
    SELECT FROM factory_node_attempts retry
    WHERE retry.run_id=run.id AND retry.flow_run_id=attempt.flow_run_id
      AND retry.workflow_cycle_id=attempt.workflow_cycle_id AND retry.node_key=attempt.node_key
      AND retry.node_attempt ->> 'retry_of'=attempt.id::text
  )
ORDER BY (receipt.value ->> 'observed_at')::bigint DESC, attempt.id DESC LIMIT 1
