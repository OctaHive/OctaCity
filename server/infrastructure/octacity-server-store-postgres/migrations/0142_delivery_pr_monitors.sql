-- Waiting for reviews retains only a read-side association and scheduling state.
CREATE TABLE delivery_pr_monitors (
  id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
  project_id UUID NOT NULL,
  issue_id UUID NOT NULL,
  security_scope TEXT NOT NULL,
  association_id BYTEA NOT NULL,
  origin_run_id UUID NOT NULL,
  repository_identity BYTEA NOT NULL CHECK (octet_length(repository_identity) = 32),
  native_pr TEXT NOT NULL,
  policy BYTEA NOT NULL CHECK (octet_length(policy) = 32),
  head_branch TEXT NOT NULL CHECK (octet_length(head_branch) BETWEEN 1 AND 1024),
  due_at BIGINT,
  status TEXT NOT NULL DEFAULT 'waiting' CHECK (status IN ('waiting','unavailable','blocked','finished')),
  failures INTEGER NOT NULL DEFAULT 0 CHECK (failures BETWEEN 0 AND 65535),
  fence UUID,
  lease_until BIGINT,
  UNIQUE (project_id,repository_identity,native_pr),
  FOREIGN KEY (project_id,issue_id,security_scope,association_id)
    REFERENCES issue_code_review_associations(project_id,issue_id,security_scope,id),
  CHECK ((status = 'finished') = (due_at IS NULL)),
  CHECK ((fence IS NULL) = (lease_until IS NULL))
);
CREATE INDEX delivery_pr_monitors_due ON delivery_pr_monitors (security_scope,due_at,id) WHERE due_at IS NOT NULL;
CREATE INDEX delivery_pr_monitors_origin ON delivery_pr_monitors (origin_run_id);
CREATE INDEX factory_runs_pr_monitor_candidates
  ON factory_runs (project_id,factory_configuration_id,factory_configuration_version,id)
  WHERE state='completed' AND visible;
