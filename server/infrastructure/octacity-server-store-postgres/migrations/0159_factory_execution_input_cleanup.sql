-- Once cleanup claims a manifest, its stable artifact keys cannot be republished.
ALTER TABLE factory_execution_input_manifests
  ADD COLUMN cleanup_started BOOLEAN NOT NULL DEFAULT false;

UPDATE factory_execution_input_manifests manifest SET cleanup_started = true
WHERE manifest.published_at_millis IS NULL
  AND EXISTS (SELECT 1 FROM factory_execution_inputs input
    WHERE input.operation_id = manifest.operation_id AND input.deleted_at_millis IS NOT NULL);
