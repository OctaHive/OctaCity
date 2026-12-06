-- The item schema change has already committed. Creating the view only
-- requires a read lock on items, which does not block retention or publishers.
ALTER TABLE factory_action_projections
  ADD COLUMN published_source_version BIGINT,
  ADD COLUMN published_observed_at_millis BIGINT,
  ADD COLUMN published_item_count BIGINT CHECK (published_item_count >= 0);

DROP TRIGGER invalidate_factory_action_projection_format ON factory_action_projections;
DROP FUNCTION invalidate_factory_action_projection_format();

-- A legacy publisher can overwrite the header with the same coordinates.
-- Its replacement rows have the legacy default, and an empty replacement
-- cannot stand in for the recorded nonempty publication.
CREATE VIEW factory_current_action_projections AS
SELECT p.run_id, p.source_version, p.observed_at_millis, p.format_revision
FROM factory_action_projections p
WHERE p.source_version = p.published_source_version
  AND p.observed_at_millis = p.published_observed_at_millis
  AND p.published_item_count = (
    SELECT count(*) FROM factory_action_items i WHERE i.run_id = p.run_id
    HAVING count(*) FILTER (WHERE i.format_revision = p.format_revision) = count(*)
  );
