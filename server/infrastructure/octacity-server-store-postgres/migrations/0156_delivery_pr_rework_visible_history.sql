-- Backfill the index predicate without taking a write lock on factory_runs.
ALTER TABLE delivery_pr_rework_intents ADD COLUMN run_visible boolean;
UPDATE delivery_pr_rework_intents AS intent
SET run_visible = run.visible FROM factory_runs AS run WHERE run.id = intent.run_id;
ALTER TABLE delivery_pr_rework_intents ALTER COLUMN run_visible SET NOT NULL;

CREATE OR REPLACE FUNCTION delivery_pr_rework_set_admitted_at() RETURNS trigger
LANGUAGE plpgsql AS $$
BEGIN
  SELECT admitted_at, visible INTO NEW.admitted_at, NEW.run_visible
  FROM factory_runs WHERE id = NEW.run_id;
  RETURN NEW;
END;
$$;

DROP INDEX delivery_pr_rework_recent;
CREATE INDEX delivery_pr_rework_visible_recent ON delivery_pr_rework_intents
  (monitor_id, admitted_at DESC, run_id DESC) WHERE run_visible;
