-- Limit index checks to visible Runs and share them between coverage and eligibility.
WITH visible_runs AS MATERIALIZED (
  SELECT r.id, r.version, w.project_id
  FROM factory_runs r
  JOIN factory_work_envelopes w ON w.id = r.work_envelope_id
  LEFT JOIN issue_work_associations a ON a.run_id = r.id
  WHERE r.visible AND r.state NOT IN ('completed', 'cancelled')
    AND ($3::uuid IS NULL OR w.project_id = $3)
    AND ($4::uuid IS NULL OR a.issue_id = $4)
    AND ($5 OR r.id = ANY($6::uuid[]))
    AND ($7 OR w.project_id = ANY($8::uuid[]))
    AND (a.issue_id IS NULL OR $9 OR a.issue_id = ANY($10::uuid[]))
), visible AS MATERIALIZED (
  SELECT r.id, r.project_id, current.run_id IS NOT NULL AS indexed
  FROM visible_runs r
  LEFT JOIN LATERAL (
    SELECT p.run_id FROM factory_current_action_projections p
    WHERE p.run_id = r.id AND p.source_version = r.version
      AND p.format_revision = $1 AND p.observed_at_millis <= $2
    LIMIT 1
  ) current ON TRUE
), eligible AS MATERIALIZED (
  SELECT v.project_id, i.run_id, i.node_attempt_id
  FROM visible v JOIN factory_action_items i ON i.run_id = v.id
  WHERE v.indexed AND (i.deadline_millis IS NULL OR i.deadline_millis >= $2)
), page AS (
  SELECT * FROM eligible
  WHERE $11::uuid IS NULL OR (run_id, node_attempt_id) > ($11, $12::uuid)
  ORDER BY run_id, node_attempt_id LIMIT $13
)
-- Return statistics for empty pages too. Fetch JSON only for page entries.
SELECT stats.total, NOT EXISTS (SELECT 1 FROM visible WHERE NOT indexed) AS complete,
  page.project_id, page.run_id, page.node_attempt_id,
  a.document AS association, i.description, i.context_diagnostics
FROM (SELECT COUNT(*) AS total FROM eligible) stats
LEFT JOIN page ON TRUE
LEFT JOIN factory_action_items i USING (run_id, node_attempt_id)
LEFT JOIN issue_work_associations a ON a.run_id = page.run_id
ORDER BY page.run_id, page.node_attempt_id
