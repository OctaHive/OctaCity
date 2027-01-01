-- Take the final lock before the foreign key can take a weaker lock. A
-- selector that already read the table must be able to finish its write.
LOCK TABLE factory_phase_pool_selections IN ACCESS EXCLUSIVE MODE;
-- Installing the journal hooks needs write exclusion too. Retry the upgrade
-- if a writer has either journal open instead of waiting while holding receipts.
LOCK TABLE factory_runs, factory_node_attempts, factory_flow_build_intents IN SHARE ROW EXCLUSIVE MODE NOWAIT;

-- Keep the hot set physically separate from immutable selection receipts.
CREATE TABLE factory_phase_pool_active_reservations (
  entry_id BYTEA PRIMARY KEY REFERENCES factory_phase_pool_selections(entry_id),
  policy_id BYTEA NOT NULL,
  run_id UUID NOT NULL,
  profile_deadline_millis BIGINT,
  dispatched BOOLEAN NOT NULL DEFAULT FALSE,
  node_attempt_id UUID
);

-- Backfill attempt history.
-- Qualify each Run once and index its exact attempts for the receipt join.
-- The staging index keeps that join bounded even when most Runs are archived.
CREATE UNLOGGED TABLE factory_phase_pool_backfill_attempts AS
WITH reserved_runs AS MATERIALIZED (
  SELECT run.id
  FROM factory_runs run
  WHERE run.visible AND run.state NOT IN ('cancelled', 'completed')
    AND EXISTS (
      SELECT 1 FROM factory_phase_pool_selections receipt
      WHERE receipt.run_id = run.id AND receipt.dispatch_started IS DISTINCT FROM FALSE
    )
)
SELECT DISTINCT ON (node.run_id, node.flow_run_id, node.workflow_cycle_id, node.node_key, node.input_digest)
       node.run_id, node.flow_run_id, node.workflow_cycle_id, node.node_key, node.input_digest,
       node.id, frozen.generation,
       (completed.node_attempt_id IS NULL AND stopped.node_attempt_id IS NULL) AS is_open
FROM reserved_runs run
JOIN factory_node_attempts node ON node.run_id = run.id
LEFT JOIN factory_flow_inputs frozen ON frozen.run_id = node.run_id AND frozen.id = node.input_digest
LEFT JOIN factory_node_attempt_completions completed ON completed.node_attempt_id = node.id
LEFT JOIN factory_node_stops stopped ON stopped.run_id = node.run_id AND stopped.node_attempt_id = node.id
ORDER BY node.run_id, node.flow_run_id, node.workflow_cycle_id, node.node_key, node.input_digest,
         is_open DESC, node.attempt_number DESC;

CREATE UNIQUE INDEX ON factory_phase_pool_backfill_attempts
  (run_id, flow_run_id, workflow_cycle_id, node_key, input_digest);
ANALYZE factory_phase_pool_backfill_attempts;

-- Backfill active reservations.
INSERT INTO factory_phase_pool_active_reservations
  (entry_id, policy_id, run_id, profile_deadline_millis, dispatched, node_attempt_id)
SELECT receipt.entry_id, receipt.policy_id, receipt.run_id, receipt.profile_deadline_millis,
       attempt.id IS NOT NULL OR receipt.dispatch_started IS TRUE, attempt.id
FROM factory_phase_pool_selections receipt
JOIN factory_runs run ON run.id = receipt.run_id
LEFT JOIN factory_phase_pool_backfill_attempts attempt ON attempt.run_id = receipt.run_id
  AND attempt.flow_run_id = receipt.flow_run_id AND attempt.workflow_cycle_id = receipt.cycle_id
  AND attempt.node_key = receipt.node_key AND (attempt.generation = receipt.generation OR attempt.generation IS NULL)
  AND attempt.input_digest = decode(receipt.selection #>> '{entry,input,phase_input_digest}', 'hex')
WHERE run.visible AND run.state NOT IN ('cancelled', 'completed')
  AND receipt.dispatch_started IS DISTINCT FROM FALSE
  AND (attempt.is_open OR (attempt.id IS NULL AND receipt.cycle_id = (
    SELECT id FROM factory_workflow_cycles
    WHERE flow_run_id = receipt.flow_run_id ORDER BY cycle_number DESC LIMIT 1
  )));
DROP TABLE factory_phase_pool_backfill_attempts;

-- Older selectors still order retained receipts by policy and entry ID.
DROP INDEX factory_phase_pool_profile_deadlines_idx;
ALTER TABLE factory_phase_pool_selections DROP COLUMN dispatch_started, DROP COLUMN profile_deadline_millis;

CREATE INDEX factory_phase_pool_active_policy_idx
  ON factory_phase_pool_active_reservations (policy_id, entry_id);
CREATE INDEX factory_phase_pool_active_run_idx
  ON factory_phase_pool_active_reservations (run_id, entry_id);
CREATE INDEX factory_phase_pool_profile_deadlines_idx
  ON factory_phase_pool_active_reservations (policy_id, profile_deadline_millis, entry_id)
  WHERE NOT dispatched AND profile_deadline_millis IS NOT NULL;

-- The previous server writes only the receipt. Project it in the same commit
-- for both server versions, using the deadline of the exact frozen input.
CREATE FUNCTION factory_phase_pool_project_receipt() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
  INSERT INTO factory_phase_pool_active_reservations (entry_id, policy_id, run_id, profile_deadline_millis)
  SELECT NEW.entry_id, NEW.policy_id, NEW.run_id, MIN((convert_from(profile.document, 'UTF8')::jsonb ->> 'deadline')::bigint)
  FROM factory_flow_profile_selections profile
  WHERE profile.run_id = NEW.run_id
    AND profile.input_digest = decode(NEW.selection #>> '{entry,input,phase_input_digest}', 'hex');
  RETURN NEW;
END;
$$;

CREATE TRIGGER factory_phase_pool_project_receipt
AFTER INSERT ON factory_phase_pool_selections
FOR EACH ROW EXECUTE FUNCTION factory_phase_pool_project_receipt();

-- Old workers append an attempt without marking its admitted reservation. The
-- new worker already fences admission before writing the journal. Ordinary
-- attempts that have no matching phase receipt do not take a reservation lock.
CREATE FUNCTION factory_phase_pool_record_legacy_dispatch() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
DECLARE
  selected_entry BYTEA;
  reservation factory_phase_pool_active_reservations%ROWTYPE;
BEGIN
  SELECT selected.entry_id INTO selected_entry
  FROM factory_flow_inputs frozen
  JOIN factory_phase_pool_selections selected ON selected.run_id = NEW.run_id
    AND selected.flow_run_id = NEW.flow_run_id AND selected.cycle_id = NEW.workflow_cycle_id
    AND selected.node_key = NEW.node_key AND selected.generation = frozen.generation
    AND selected.selection #>> '{entry,input,phase_input_digest}' = encode(NEW.input_digest, 'hex')
  WHERE frozen.run_id = NEW.run_id AND frozen.id = NEW.input_digest;
  IF selected_entry IS NULL THEN
    RETURN NEW;
  END IF;

  SELECT * INTO reservation FROM factory_phase_pool_active_reservations
  WHERE entry_id = selected_entry FOR UPDATE;
  IF NOT FOUND OR (NOT reservation.dispatched AND reservation.profile_deadline_millis <=
    FLOOR(EXTRACT(EPOCH FROM GREATEST(clock_timestamp(), NEW.created_at)) * 1000)::BIGINT) THEN
    RAISE EXCEPTION 'phase pool reservation expired' USING ERRCODE = '23514';
  END IF;
  IF NOT reservation.dispatched THEN
    UPDATE factory_phase_pool_active_reservations SET dispatched = TRUE, node_attempt_id = NEW.id WHERE entry_id = selected_entry;
  END IF;
  RETURN NEW;
END;
$$;

CREATE TRIGGER factory_phase_pool_record_legacy_dispatch
BEFORE INSERT ON factory_node_attempts
FOR EACH ROW EXECUTE FUNCTION factory_phase_pool_record_legacy_dispatch();

-- Both binaries append this intent for a profiled attempt, with or without a
-- phase reservation. The retry's intent holds its own deadline.
CREATE FUNCTION factory_check_profile_commit_deadline() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
DECLARE
  -- JSONB cannot decode an escaped NUL. Substitute it only in the parsed
  -- copy: the fixed keys and numeric deadline below do not use input text.
  build_intent JSONB := replace(
    convert_from(NEW.document, 'UTF8'), $nul$\u0000$nul$, $replacement$\uFFFD$replacement$
  )::jsonb;
BEGIN
  IF jsonb_typeof(build_intent -> 'selection') = 'object'
    AND (build_intent #>> '{node,deadline}')::bigint <= FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT THEN
    RAISE EXCEPTION 'profiled attempt expired before commit'
      USING ERRCODE = '23514', CONSTRAINT = 'factory_profile_commit_deadline';
  END IF;
  RETURN NULL;
END;
$$;

CREATE CONSTRAINT TRIGGER factory_profile_commit_deadline
AFTER INSERT ON factory_flow_build_intents
DEFERRABLE INITIALLY DEFERRED
FOR EACH ROW EXECUTE FUNCTION factory_check_profile_commit_deadline();

-- Both binaries advance the Run after appending the journal. An admitted
-- hold follows its exact attempt; a pending hold follows its Flow cycle.
CREATE FUNCTION factory_phase_pool_release_closed() RETURNS trigger
LANGUAGE plpgsql SET search_path = pg_catalog, public AS $$
BEGIN
  DELETE FROM factory_phase_pool_active_reservations active
  WHERE active.run_id = NEW.id AND (NEW.state IN ('cancelled', 'completed') OR CASE
    WHEN active.node_attempt_id IS NOT NULL THEN
      EXISTS (SELECT 1 FROM factory_node_attempt_completions completed WHERE completed.node_attempt_id = active.node_attempt_id)
      OR EXISTS (SELECT 1 FROM factory_node_stops stopped WHERE stopped.node_attempt_id = active.node_attempt_id)
    ELSE (
      SELECT selected.cycle_id IS DISTINCT FROM (
        SELECT cycle.id FROM factory_workflow_cycles cycle
        WHERE cycle.flow_run_id = selected.flow_run_id ORDER BY cycle.cycle_number DESC LIMIT 1
      ) FROM factory_phase_pool_selections selected WHERE selected.entry_id = active.entry_id
    )
  END);
  RETURN NEW;
END;
$$;

CREATE TRIGGER factory_phase_pool_release_closed
AFTER UPDATE OF state, version ON factory_runs
FOR EACH ROW WHEN (OLD.state IS DISTINCT FROM NEW.state OR OLD.version IS DISTINCT FROM NEW.version)
EXECUTE FUNCTION factory_phase_pool_release_closed();
