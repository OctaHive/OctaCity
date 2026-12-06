SELECT r.id, r.version
FROM factory_runs r
-- Keep the publication check tied to one Run, even when the work batch is empty.
LEFT JOIN LATERAL (
  SELECT p.run_id FROM factory_current_action_projections p
  WHERE p.run_id = r.id AND p.source_version = r.version AND p.format_revision = $2
  LIMIT 1
) current ON TRUE
WHERE r.visible AND r.state NOT IN ('completed', 'cancelled') AND current.run_id IS NULL
ORDER BY r.updated_at, r.id LIMIT $1
