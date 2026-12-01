-- Configuration and standalone Flow publications share this version table.
-- Bound the stored JSONB as in factory_flow_publications, independent of
-- whitespace introduced by PostgreSQL's text representation.
ALTER TABLE factory_flow_definition_versions
  DROP CONSTRAINT factory_flow_definition_versions_document_shape,
  ADD CONSTRAINT factory_flow_definition_versions_document_shape CHECK (
    jsonb_typeof(definition) = 'object' AND pg_column_size(definition) <= 16777216
  );
