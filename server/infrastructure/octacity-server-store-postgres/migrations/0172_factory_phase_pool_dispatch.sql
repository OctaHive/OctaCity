-- Coordinate expiry and node admission on the selection row, independently
-- of the Run lock. NULL retains the original history-based lookup for old rows.
-- TRUE records attempt admission; FALSE fences a released reservation.
ALTER TABLE factory_phase_pool_selections ADD COLUMN dispatch_started BOOLEAN;

CREATE INDEX factory_phase_pool_pending_dispatch_idx
  ON factory_phase_pool_selections (policy_id, entry_id) WHERE dispatch_started IS NULL;
