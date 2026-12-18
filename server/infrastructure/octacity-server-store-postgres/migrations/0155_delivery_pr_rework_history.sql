-- Retain the immutable Run order on the monitor's history for an indexed seek.
ALTER TABLE delivery_pr_rework_intents ADD COLUMN admitted_at timestamptz;

UPDATE delivery_pr_rework_intents AS intent
SET admitted_at = run.admitted_at
FROM factory_runs AS run
WHERE run.id = intent.run_id;

ALTER TABLE delivery_pr_rework_intents ALTER COLUMN admitted_at SET NOT NULL;
CREATE INDEX delivery_pr_rework_recent ON delivery_pr_rework_intents
  (monitor_id, admitted_at DESC, run_id DESC);

-- Existing writers can still insert the original columns. The Run is already
-- inserted in the same admission transaction.
CREATE FUNCTION delivery_pr_rework_set_admitted_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  SELECT admitted_at INTO NEW.admitted_at FROM factory_runs WHERE id = NEW.run_id;
  RETURN NEW;
END;
$$;

CREATE TRIGGER delivery_pr_rework_set_admitted_at
  BEFORE INSERT ON delivery_pr_rework_intents
  FOR EACH ROW EXECUTE FUNCTION delivery_pr_rework_set_admitted_at();
