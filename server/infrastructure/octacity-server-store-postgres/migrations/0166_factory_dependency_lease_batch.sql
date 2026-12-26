-- The sweeper holds this tuple lock in the calling transaction. Keep a scalar
-- TID lookup for each deletion even when an entire page is sent in one query.
CREATE FUNCTION factory_delete_expired_dependency_fetch_lease(text) RETURNS void
LANGUAGE sql VOLATILE AS $$
  DELETE FROM factory_dependency_fetch_leases
  WHERE ctid = $1::text::tid AND expires_at <= statement_timestamp()
$$;
