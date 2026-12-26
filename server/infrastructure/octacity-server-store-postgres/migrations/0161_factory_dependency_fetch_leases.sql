CREATE TABLE factory_dependency_fetch_leases (
  project_id UUID NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
  cache_key BYTEA NOT NULL CHECK (octet_length(cache_key) = 32),
  owner UUID NOT NULL,
  expires_at TIMESTAMPTZ NOT NULL,
  PRIMARY KEY (project_id, cache_key)
);

CREATE INDEX factory_dependency_fetch_expiry
  ON factory_dependency_fetch_leases (expires_at, project_id, cache_key);
