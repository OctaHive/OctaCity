-- Point to the accepted branch receipt, independently of the recent Run list.
ALTER TABLE delivery_pr_rework_intents
  ADD COLUMN publication_attempt_id uuid,
  ADD COLUMN published_at_millis bigint CHECK (published_at_millis >= 0),
  ADD CHECK ((publication_attempt_id IS NULL) = (published_at_millis IS NULL));

-- Historical v14/v15 receipts did not carry the new compact verifier facts.
-- Find the exact terminal record of the pinned trusted publisher. Exact Run
-- reads can still recover the full verifier proof for these old receipts.
UPDATE delivery_pr_rework_intents AS intent
SET publication_attempt_id = record.node_attempt_id, published_at_millis = record.observed_at_millis
FROM factory_run_completion_discovery completion
JOIN factory_flow_records record
  ON record.run_id = completion.id
  AND record.node_attempt_id = (completion.source #>> '{summary,node_attempt_id}')::uuid
JOIN factory_node_attempts attempt ON attempt.id = record.node_attempt_id
JOIN factory_flow_runs flow ON flow.id = attempt.flow_run_id AND flow.factory_run_id = record.run_id
JOIN factory_flow_definition_versions definition
  ON definition.id = flow.flow_definition_id AND definition.version = flow.flow_definition_version
WHERE intent.run_id = record.run_id AND intent.run_visible
  AND record.observed_at_millis IS NOT NULL
  AND completion.source #>> '{summary,kind}' = 'success'
  AND record.discovery_facts ->> 'kind' = 'candidate'
  AND EXISTS (
    SELECT FROM jsonb_array_elements(definition.definition->'nodes') AS step(value)
    WHERE step.value->>'key' = attempt.node_key AND step.value->>'kind' = 'trusted_action'
      AND step.value #>> '{action,action}' = 'publish_candidate'
      AND step.value #>> '{action,parameters,rework_outcome}' = completion.source #>> '{summary,outcome}'
  );

CREATE INDEX delivery_pr_rework_publication ON delivery_pr_rework_intents
  (monitor_id, published_at_millis DESC, admitted_at DESC, run_id DESC)
  WHERE run_visible AND publication_attempt_id IS NOT NULL;
