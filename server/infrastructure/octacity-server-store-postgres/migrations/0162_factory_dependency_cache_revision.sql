CREATE SEQUENCE factory_dependency_cache_revision_seq AS BIGINT;

ALTER TABLE factory_execution_input_manifests ADD COLUMN dependency_cache_revision BIGINT;

-- Preserve the existing lookup order for hints already published.
WITH prior AS MATERIALIZED (
  SELECT operation_id FROM factory_execution_input_manifests
  WHERE dependency_cache_key IS NOT NULL
  ORDER BY published_at_millis, operation_id
), numbered AS MATERIALIZED (
  SELECT operation_id, nextval('factory_dependency_cache_revision_seq') AS revision FROM prior
)
UPDATE factory_execution_input_manifests manifest SET dependency_cache_revision = numbered.revision
FROM numbered WHERE manifest.operation_id = numbered.operation_id;

ALTER TABLE factory_execution_input_manifests
  ADD CONSTRAINT factory_dependency_cache_revision_required CHECK (
    dependency_cache_key IS NULL OR (dependency_cache_revision IS NOT NULL AND dependency_cache_revision > 0)
  );

DROP INDEX factory_execution_input_dependency_cache_lookup;
CREATE INDEX factory_execution_input_dependency_cache_lookup
  ON factory_execution_input_manifests (dependency_cache_key, dependency_cache_revision)
  WHERE dependency_cache_key IS NOT NULL;
