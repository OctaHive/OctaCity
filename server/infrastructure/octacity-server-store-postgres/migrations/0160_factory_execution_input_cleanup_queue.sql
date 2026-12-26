-- An expired deadline is a grant boundary. Only manifests eligible for physical
-- deletion are indexed by the cleanup worker.
ALTER TABLE factory_execution_input_manifests ADD COLUMN cleanup_due_at_millis BIGINT;

UPDATE factory_execution_input_manifests manifest
SET cleanup_due_at_millis = manifest.expires_at_millis
FROM factory_runs run
WHERE run.id = manifest.run_id
  AND EXISTS (SELECT 1 FROM factory_execution_inputs input
    WHERE input.operation_id = manifest.operation_id AND input.deleted_at_millis IS NULL)
  AND NOT (manifest.published_at_millis IS NOT NULL AND run.visible AND (
    EXISTS (SELECT 1 FROM factory_role_execution_packages package WHERE package.operation_id = manifest.operation_id)
    OR EXISTS (SELECT 1 FROM factory_execution_inputs receipt
      WHERE receipt.operation_id = manifest.operation_id
        AND receipt.media_type = 'application/vnd.octacity.environment-inputs.v1+json')));

CREATE INDEX factory_execution_input_cleanup_due
  ON factory_execution_input_manifests (cleanup_due_at_millis, operation_id)
  WHERE cleanup_due_at_millis IS NOT NULL;
CREATE INDEX factory_execution_input_cleanup_retained_run
  ON factory_execution_input_manifests (run_id)
  WHERE cleanup_due_at_millis IS NULL AND NOT cleanup_started;
CREATE INDEX factory_execution_input_cleanup_remaining
  ON factory_execution_inputs (operation_id, artifact_id)
  WHERE deleted_at_millis IS NULL;

DROP INDEX factory_execution_inputs_expiry;
