-- This transaction changes only items. Publishers and retention take locks on
-- items and headers in opposite orders, so do not lock headers here.
ALTER TABLE factory_action_items ADD COLUMN format_revision SMALLINT NOT NULL DEFAULT 1;

-- Only derived diagnostics can be discarded. Keep valid diagnostics and the old descriptor.
UPDATE factory_action_items SET context_diagnostics = NULL
WHERE jsonb_typeof(context_diagnostics) <> 'object'
   OR octet_length(context_diagnostics::text) > 1048576;

ALTER TABLE factory_action_items ADD CONSTRAINT factory_action_items_context_diagnostics_bounded
  CHECK (jsonb_typeof(context_diagnostics) = 'object'
     AND octet_length(context_diagnostics::text) <= 1048576);
