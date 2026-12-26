-- Copy the immutable byte identity to the existing per-file queue row.
-- Historical imports keep their original documents, visibility and retry times.
ALTER TABLE project_skill_input_objects
  ADD COLUMN upload_id uuid,
  ADD COLUMN size_bytes bigint CHECK (size_bytes > 0),
  ADD COLUMN content_digest bytea CHECK (octet_length(content_digest) = 32);

WITH files AS (
  SELECT import.id AS import_id, (file.value->>'artifact_id')::uuid AS artifact_id,
    (import.document->'intent'->'uploads'->>(file.value->>'artifact_id'))::uuid AS upload_id,
    (file.value->>'encoded_size')::bigint AS size_bytes,
    decode(file.value->>'content_digest', 'hex') AS content_digest
  FROM project_skill_imports import
  CROSS JOIN LATERAL jsonb_each(import.document #> '{intent,bundle,files}') AS file
)
UPDATE project_skill_input_objects input
SET upload_id = files.upload_id, size_bytes = files.size_bytes, content_digest = files.content_digest
FROM files
WHERE input.import_id = files.import_id AND input.artifact_id = files.artifact_id;

ALTER TABLE project_skill_input_objects
  ALTER COLUMN upload_id SET NOT NULL,
  ALTER COLUMN size_bytes SET NOT NULL,
  ALTER COLUMN content_digest SET NOT NULL;
