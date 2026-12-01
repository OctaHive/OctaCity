-- The publication contract checks canonical JSON bytes. JSONB text adds
-- formatting and is not the encoded document size. Use the same physical
-- safety ceiling as Flow publications for the retained JSONB representation.
ALTER TABLE factory_configuration_versions
  DROP CONSTRAINT factory_configuration_versions_definition_shape,
  ADD CONSTRAINT factory_configuration_versions_definition_shape CHECK (
    jsonb_typeof(definition) = 'object' AND pg_column_size(definition) <= 16777216
  );
