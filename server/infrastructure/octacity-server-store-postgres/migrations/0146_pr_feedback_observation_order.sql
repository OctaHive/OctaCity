-- A recheck can replay its current snapshot after appending feedback from the
-- same millisecond. Keep the journal intact and use the known order for reads.
ALTER TABLE issue_code_review_observations
  ADD COLUMN preflight_feedback BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX issue_code_review_latest_with_feedback ON issue_code_review_observations
  (project_id, issue_id, security_scope, association_id, observed_at DESC, preflight_feedback, sequence DESC);
DROP INDEX issue_code_review_latest;
