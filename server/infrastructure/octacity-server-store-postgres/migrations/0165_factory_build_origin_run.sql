-- Find Builds accepted for a Run before the execution journal records them.
CREATE INDEX builds_factory_origin_run_idx
  ON builds (((factory_origin->>'run_id')::uuid), id)
  WHERE factory_origin IS NOT NULL;
