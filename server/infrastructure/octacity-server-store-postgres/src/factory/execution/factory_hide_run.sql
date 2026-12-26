-- Retention hides the Run and removes it from the visible PR history index
-- atomically. The admission receipt stays available for replay.
WITH hidden AS (
  UPDATE factory_runs SET visible = false,
    hidden_at = COALESCE(hidden_at, to_timestamp($1::double precision / 1000.0))
  WHERE id = ANY($2) AND visible
  RETURNING id
), forgotten_dependencies AS (
  UPDATE factory_execution_input_manifests manifest
  SET dependency_cache_key = NULL,
      cleanup_due_at_millis = CASE
        WHEN manifest.cleanup_due_at_millis IS NULL AND NOT manifest.cleanup_started
          AND EXISTS (SELECT 1 FROM factory_execution_inputs input
            WHERE input.operation_id = manifest.operation_id AND input.deleted_at_millis IS NULL)
          THEN manifest.expires_at_millis
        ELSE manifest.cleanup_due_at_millis
      END
  FROM hidden WHERE manifest.run_id = hidden.id
    AND (manifest.dependency_cache_key IS NOT NULL OR (manifest.cleanup_due_at_millis IS NULL AND NOT manifest.cleanup_started))
)
UPDATE delivery_pr_rework_intents intent SET run_visible = false
FROM hidden WHERE intent.run_id = hidden.id AND intent.run_visible
