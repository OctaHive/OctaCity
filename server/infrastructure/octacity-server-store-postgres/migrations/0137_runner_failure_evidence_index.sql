-- Limit Run-summary lookups to the completing lease's causal events.
-- Match the candidate filter in factory_runner_failure.rs.
CREATE INDEX job_events_runner_failure_evidence
  ON job_events (job_id, lease_id, sequence)
  WHERE event_kind = 'runner' AND payload->>'source' = 'runner'
    AND (
      (payload #>> '{event,category}' = 'execution' AND (
        payload #>> '{event,data,type}' = 'run_finished' OR
        (payload #>> '{event,data,type}' = 'step_finished' AND payload #>> '{event,data,status}' = 'failed')
      )) OR (payload #>> '{event,category}' = 'diagnostic' AND payload #>> '{event,data,level}' = 'error')
    );
