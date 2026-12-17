-- Keep the append-only journal for replay. Poll only the latest state of an
-- operation. Terminal state still guards against late insertion of old rows.
LOCK TABLE factory_outbox_records IN SHARE ROW EXCLUSIVE MODE;

CREATE TABLE factory_outbox_current (
    operation_id bytea PRIMARY KEY,
    record_id bytea NOT NULL REFERENCES factory_outbox_records(id),
    run_id uuid,
    kind text NOT NULL,
    attempt integer NOT NULL,
    state_rank smallint NOT NULL,
    recorded_at timestamptz NOT NULL,
    available_at timestamptz NOT NULL,
    due_at timestamptz
);

-- The rank follows FactoryOutboxRecord::order_key.
CREATE FUNCTION factory_outbox_state_rank(state text) RETURNS smallint
LANGUAGE sql IMMUTABLE STRICT AS $$
    SELECT CASE state WHEN 'pending' THEN 0 WHEN 'claimed' THEN 1 ELSE 2 END::smallint
$$;

INSERT INTO factory_outbox_current
    (operation_id, record_id, run_id, kind, attempt, state_rank, recorded_at, available_at, due_at)
SELECT DISTINCT ON (operation_id)
    operation_id, id, run_id, kind, attempt, factory_outbox_state_rank(state), recorded_at, available_at,
    CASE state WHEN 'pending' THEN available_at WHEN 'claimed' THEN claim_expires_at END
FROM factory_outbox_records
ORDER BY operation_id, attempt DESC, factory_outbox_state_rank(state) DESC, recorded_at DESC, id DESC;

CREATE INDEX factory_outbox_current_due_idx ON factory_outbox_current (due_at) WHERE due_at IS NOT NULL;
CREATE INDEX factory_outbox_current_kind_due_idx ON factory_outbox_current (kind, due_at) WHERE due_at IS NOT NULL;
CREATE INDEX factory_outbox_current_record_idx ON factory_outbox_current (record_id);
