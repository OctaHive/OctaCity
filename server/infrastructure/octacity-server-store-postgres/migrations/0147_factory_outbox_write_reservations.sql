-- Reserve a write before calling a provider that cannot deduplicate a POST.
-- Subsequent claims can still observe the effect under the same operation ID.
CREATE TABLE factory_outbox_write_reservations (
    operation_id bytea PRIMARY KEY CHECK (octet_length(operation_id) = 32),
    run_id uuid NOT NULL REFERENCES factory_runs(id),
    claim_id bytea NOT NULL CHECK (octet_length(claim_id) = 32)
);
CREATE INDEX factory_outbox_write_reservations_run ON factory_outbox_write_reservations (run_id);
