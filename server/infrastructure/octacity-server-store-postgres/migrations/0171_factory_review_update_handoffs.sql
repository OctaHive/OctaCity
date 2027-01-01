CREATE TABLE factory_review_update_handoffs (
  run_id UUID PRIMARY KEY REFERENCES factory_runs(id),
  handoff_id BYTEA NOT NULL CHECK (octet_length(handoff_id) = 32),
  expires_at TIMESTAMPTZ NOT NULL
);
