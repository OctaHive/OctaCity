-- A manual review refresh can share the journal but cannot replace monitor evidence.
ALTER TABLE delivery_pr_monitors
  ADD COLUMN last_observation_id BYTEA,
  ADD CONSTRAINT delivery_pr_monitor_last_observation
    FOREIGN KEY (project_id,issue_id,security_scope,association_id,last_observation_id)
    REFERENCES issue_code_review_observations(project_id,issue_id,security_scope,association_id,id);
