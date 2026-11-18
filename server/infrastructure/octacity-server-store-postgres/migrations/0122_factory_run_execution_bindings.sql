-- Resolved implementations are part of the existing atomic Run admission.
-- NULL leaves exact ordinary Build selections unchanged; no current catalog is
-- consulted while restoring a Run or its admission receipt.
ALTER TABLE factory_runs ADD COLUMN flow_execution_bindings JSONB;
ALTER TABLE factory_runs ADD CONSTRAINT factory_runs_execution_bindings_bounded CHECK (
  flow_execution_bindings IS NULL OR (
    jsonb_typeof(flow_execution_bindings) = 'array'
    AND octet_length(flow_execution_bindings::text) <= 16777216
  )
);
