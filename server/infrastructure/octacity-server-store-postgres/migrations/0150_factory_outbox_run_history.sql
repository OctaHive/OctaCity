-- Scope snapshot counts and state reads to one Run.
CREATE INDEX factory_outbox_run_history_idx
  ON factory_outbox_records (run_id, operation_id) WHERE run_id IS NOT NULL;
