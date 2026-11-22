-- Coordinator-owned proof; a missing Agent report does not imply zero usage.
ALTER TABLE job_completions
  ADD COLUMN assignment_not_delivered BOOLEAN NOT NULL DEFAULT FALSE,
  ADD CONSTRAINT job_completions_undelivered_assignment CHECK (
    NOT assignment_not_delivered OR (
      kind = 'failed' AND failure_class IS NOT DISTINCT FROM 'infrastructure'
      AND final_sequence = 0 AND execution IS NULL
    )
  );
