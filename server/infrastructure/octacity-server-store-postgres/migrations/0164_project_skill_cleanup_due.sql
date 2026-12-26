-- Pending inputs are due at staging expiry or at their recorded later recheck.
-- Published inputs have no cleanup deadline and stay outside the partial index.
UPDATE project_skill_input_objects AS input
SET recheck_at_millis = GREATEST(input.recheck_at_millis, import.staging_until_millis)
FROM project_skill_imports AS import
WHERE input.import_id = import.id AND import.published_at_millis IS NULL
  AND input.recheck_at_millis IS DISTINCT FROM GREATEST(input.recheck_at_millis, import.staging_until_millis);

CREATE INDEX project_skill_input_cleanup_due
  ON project_skill_input_objects (recheck_at_millis, artifact_id)
  WHERE recheck_at_millis IS NOT NULL;
