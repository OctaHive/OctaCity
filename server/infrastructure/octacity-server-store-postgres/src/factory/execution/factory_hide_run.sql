-- Retention hides the Run and removes it from the visible PR history index
-- atomically. The admission receipt stays available for replay.
WITH hidden AS (
  UPDATE factory_runs SET visible = false,
    hidden_at = COALESCE(hidden_at, to_timestamp($1::double precision / 1000.0))
  WHERE id = ANY($2) AND visible
  RETURNING id
)
UPDATE delivery_pr_rework_intents intent SET run_visible = false
FROM hidden WHERE intent.run_id = hidden.id AND intent.run_visible
