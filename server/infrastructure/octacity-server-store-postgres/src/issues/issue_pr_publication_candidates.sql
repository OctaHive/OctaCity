-- A tuple bound keeps a deep cursor in the publication index condition.
-- Without a cursor, the maximum timestamp and infinite admission time cover the full index.
WITH boundary AS (
  SELECT COALESCE(previous.published_at_millis, 9223372036854775807::bigint) AS published_at_millis,
    COALESCE(previous.admitted_at, 'infinity'::timestamptz) AS admitted_at,
    COALESCE(previous.run_id, '00000000-0000-0000-0000-000000000000'::uuid) AS run_id
  FROM (SELECT bounds.before_publication AS id) anchor
  LEFT JOIN delivery_pr_rework_intents previous ON previous.run_id=anchor.id AND previous.monitor_id=m.id
  WHERE anchor.id IS NULL OR previous.publication_attempt_id IS NOT NULL
)
SELECT candidate.run_id, candidate.publication_attempt_id, candidate.published_at_millis, candidate.admitted_at
FROM boundary cursor
CROSS JOIN LATERAL (
  (
    SELECT i.run_id, i.publication_attempt_id, i.published_at_millis, i.admitted_at
    FROM delivery_pr_rework_intents i
    JOIN factory_runs run ON run.id=i.run_id AND run.visible
    WHERE bounds.visible_run_ids IS NULL AND i.monitor_id=m.id
      AND i.run_visible AND i.publication_attempt_id IS NOT NULL
      AND (i.published_at_millis,i.admitted_at,i.run_id) < (cursor.published_at_millis,cursor.admitted_at,cursor.run_id)
    ORDER BY i.published_at_millis DESC,i.admitted_at DESC,i.run_id DESC LIMIT bounds.publication_limit
  )
  UNION ALL (
    SELECT i.run_id, i.publication_attempt_id, i.published_at_millis, i.admitted_at
    FROM unnest(bounds.visible_run_ids) AS allowed(id)
    JOIN delivery_pr_rework_intents i ON i.run_id=allowed.id AND i.monitor_id=m.id
    JOIN factory_runs run ON run.id=i.run_id AND run.visible
    WHERE i.run_visible AND i.publication_attempt_id IS NOT NULL
      AND (i.published_at_millis,i.admitted_at,i.run_id) < (cursor.published_at_millis,cursor.admitted_at,cursor.run_id)
    ORDER BY i.published_at_millis DESC,i.admitted_at DESC,i.run_id DESC LIMIT bounds.publication_limit
  )
) candidate
ORDER BY candidate.published_at_millis DESC,candidate.admitted_at DESC,candidate.run_id DESC
