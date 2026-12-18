WITH boundary AS (
  SELECT COALESCE(previous.admitted_at, 'infinity'::timestamptz) AS admitted_at,
    COALESCE(previous.run_id, '00000000-0000-0000-0000-000000000000'::uuid) AS run_id
  FROM (SELECT bounds.before_history AS id) anchor
  LEFT JOIN delivery_pr_rework_intents previous ON previous.run_id=anchor.id AND previous.monitor_id=m.id
  WHERE anchor.id IS NULL OR previous.run_id IS NOT NULL
), active_run AS MATERIALIZED (
  SELECT w.document, i.intent, true AS active, i.admitted_at, i.run_id
  FROM delivery_pr_rework_intents i
  JOIN factory_runs r ON r.id = i.run_id AND r.visible AND r.state NOT IN ('cancelled', 'completed')
  JOIN issue_work_associations w ON w.run_id = i.run_id
    AND w.project_id = m.project_id AND w.issue_id = m.issue_id
  WHERE bounds.before_history IS NULL AND i.monitor_id = m.id AND i.active AND i.run_visible
    AND (bounds.visible_run_ids IS NULL OR i.run_id = ANY(bounds.visible_run_ids))
)
SELECT * FROM active_run
UNION ALL
SELECT w.document, history.intent, false AS active, history.admitted_at, history.run_id
FROM boundary cursor
CROSS JOIN LATERAL (
  (
    SELECT i.run_id, i.intent, i.admitted_at
    FROM delivery_pr_rework_intents i
    JOIN factory_runs r ON r.id=i.run_id AND r.visible
    WHERE bounds.visible_run_ids IS NULL AND i.monitor_id=m.id AND i.run_visible
      AND NOT (i.active AND r.state NOT IN ('cancelled', 'completed'))
      AND (i.admitted_at,i.run_id) < (cursor.admitted_at,cursor.run_id)
    ORDER BY i.admitted_at DESC,i.run_id DESC LIMIT bounds.history_limit - (SELECT count(*) FROM active_run)
  )
  UNION ALL (
    SELECT i.run_id, i.intent, i.admitted_at
    FROM unnest(bounds.visible_run_ids) AS allowed(id)
    JOIN delivery_pr_rework_intents i ON i.run_id=allowed.id AND i.monitor_id=m.id
    JOIN factory_runs r ON r.id=i.run_id AND r.visible
    WHERE i.run_visible AND NOT (i.active AND r.state NOT IN ('cancelled', 'completed'))
      AND (i.admitted_at,i.run_id) < (cursor.admitted_at,cursor.run_id)
    ORDER BY i.admitted_at DESC,i.run_id DESC LIMIT bounds.history_limit - (SELECT count(*) FROM active_run)
  )
) history
JOIN issue_work_associations w ON w.run_id=history.run_id AND w.project_id=m.project_id AND w.issue_id=m.issue_id
