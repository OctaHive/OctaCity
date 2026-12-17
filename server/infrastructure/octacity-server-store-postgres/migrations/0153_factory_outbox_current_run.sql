-- Run snapshots and diagnostic pages read one current row per operation.
CREATE INDEX factory_outbox_current_run_idx
  ON factory_outbox_current (run_id, operation_id) WHERE run_id IS NOT NULL;
