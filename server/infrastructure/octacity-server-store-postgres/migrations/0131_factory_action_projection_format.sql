-- Legacy INSERTs use revision 1. A legacy conflict update must also invalidate
-- the revision even if a current worker published this same Run version first.
ALTER TABLE factory_action_projections ADD COLUMN format_revision SMALLINT NOT NULL DEFAULT 1;
-- Older readers deserialize description strictly. They may keep reading it
-- while newer readers merge these separately stored context fields.
ALTER TABLE factory_action_items ADD COLUMN context_diagnostics JSONB;

CREATE FUNCTION invalidate_factory_action_projection_format() RETURNS trigger LANGUAGE plpgsql AS $$
BEGIN
  NEW.format_revision := 1;
  RETURN NEW;
END;
$$;

CREATE TRIGGER invalidate_factory_action_projection_format
BEFORE UPDATE OF source_version, observed_at_millis ON factory_action_projections
FOR EACH ROW EXECUTE FUNCTION invalidate_factory_action_projection_format();
