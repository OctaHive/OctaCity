-- Recognize retained environment publications from their original receipts,
-- including Runs published before the preparation cache existed.
CREATE INDEX factory_execution_inputs_operation_media
  ON factory_execution_inputs (operation_id, media_type);

-- A cache hint borrows a complete publication and owns no physical objects.
ALTER TABLE factory_execution_input_manifests
  ADD COLUMN dependency_cache_key BYTEA
    CHECK (dependency_cache_key IS NULL OR (
      octet_length(dependency_cache_key) = 32 AND published_at_millis IS NOT NULL
    ));

CREATE INDEX factory_execution_input_dependency_cache_lookup
  ON factory_execution_input_manifests (dependency_cache_key, published_at_millis DESC, operation_id DESC)
  WHERE dependency_cache_key IS NOT NULL;

CREATE INDEX factory_execution_input_dependency_cache_run
  ON factory_execution_input_manifests (run_id)
  WHERE dependency_cache_key IS NOT NULL;
