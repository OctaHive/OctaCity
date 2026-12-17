-- The preceding CTE returns the immutable rows appended in this transaction.
INSERT INTO factory_outbox_current AS current
    (operation_id, record_id, run_id, kind, attempt, state_rank, recorded_at, available_at, due_at)
SELECT DISTINCT ON (operation_id)
    operation_id, id, run_id, kind, attempt, factory_outbox_state_rank(state), recorded_at, available_at,
    CASE state WHEN 'pending' THEN available_at WHEN 'claimed' THEN claim_expires_at END
FROM appended
ORDER BY operation_id, attempt DESC, factory_outbox_state_rank(state) DESC, recorded_at DESC, id DESC
ON CONFLICT (operation_id) DO UPDATE SET
    record_id = EXCLUDED.record_id,
    run_id = EXCLUDED.run_id,
    kind = EXCLUDED.kind,
    attempt = EXCLUDED.attempt,
    state_rank = EXCLUDED.state_rank,
    recorded_at = EXCLUDED.recorded_at,
    available_at = EXCLUDED.available_at,
    due_at = EXCLUDED.due_at
WHERE (EXCLUDED.attempt, EXCLUDED.state_rank, EXCLUDED.recorded_at, EXCLUDED.record_id)
    > (current.attempt, current.state_rank, current.recorded_at, current.record_id)
