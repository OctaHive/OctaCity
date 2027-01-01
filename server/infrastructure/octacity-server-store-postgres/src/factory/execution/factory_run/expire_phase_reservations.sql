WITH expired AS (
  SELECT entry_id
  FROM factory_phase_pool_active_reservations
  WHERE policy_id = $1 AND NOT dispatched AND profile_deadline_millis <= $2
  ORDER BY profile_deadline_millis, entry_id
  LIMIT $3
  FOR UPDATE SKIP LOCKED
)
DELETE FROM factory_phase_pool_active_reservations active
USING expired
WHERE active.entry_id = expired.entry_id
