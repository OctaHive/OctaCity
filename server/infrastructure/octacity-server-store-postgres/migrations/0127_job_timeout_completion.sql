-- A timeout is an execution failure in the Job state machine, but remains a
-- distinct completion reason for diagnostics and exact idempotent replay.
ALTER TABLE job_completions
  DROP CONSTRAINT job_completions_kind,
  DROP CONSTRAINT job_completions_failure_class,
  ADD CONSTRAINT job_completions_kind
    CHECK (kind IN ('succeeded', 'failed', 'timed_out', 'cancelled')),
  ADD CONSTRAINT job_completions_failure_class
    CHECK (
      (kind = 'failed' AND failure_class IN ('execution', 'infrastructure'))
      OR (kind = 'timed_out' AND failure_class IS NOT NULL AND failure_class = 'execution')
      OR (kind IN ('succeeded', 'cancelled') AND failure_class IS NULL)
    );
