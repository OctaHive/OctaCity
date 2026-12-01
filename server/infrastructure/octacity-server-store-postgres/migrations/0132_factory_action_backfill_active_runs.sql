-- Terminal Runs have empty action coverage without a derived row.
CREATE INDEX factory_runs_active_action_backfill_idx
  ON factory_runs(updated_at, id)
  WHERE visible AND state NOT IN ('completed', 'cancelled');

DROP INDEX factory_runs_action_backfill_idx;
