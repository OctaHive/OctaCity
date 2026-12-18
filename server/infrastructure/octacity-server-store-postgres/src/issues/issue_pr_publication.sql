SELECT jsonb_build_object(
  'association', work.document,
  'commit', receipt.value -> 'candidate_revision',
  'verification', record.discovery_facts -> 'pr_update',
  'summary_pending', receipt.value #> '{external,summary_pending}',
  'summary_delivery', summary.state
) AS document
FROM factory_flow_records record
JOIN issue_work_associations work ON work.run_id = publication.run_id
  AND work.project_id = m.project_id AND work.issue_id = m.issue_id
JOIN factory_runs run ON run.id = publication.run_id AND run.visible
CROSS JOIN LATERAL (
  SELECT convert_from(record.document, 'UTF8')::jsonb #> '{payload,value}' AS value
) receipt
LEFT JOIN LATERAL (
  SELECT effect.state FROM factory_outbox_current current
  JOIN factory_outbox_records effect ON effect.id = current.record_id AND effect.input_digest = record.id
  WHERE current.run_id = publication.run_id
    AND CASE WHEN record.discovery_facts -> 'pr_update' IS NULL
      THEN current.kind LIKE 'delivery.review-summary.%'
      ELSE current.operation_id = decode(record.discovery_facts #>> '{pr_update,operation_id}', 'hex') END
  ORDER BY current.recorded_at DESC, current.record_id DESC LIMIT 1
) summary ON receipt.value #> '{external,summary_pending}' = 'true'::jsonb
WHERE record.node_attempt_id = publication.publication_attempt_id AND record.run_id = publication.run_id
  AND receipt.value #>> '{external,review_identity}' = m.native_pr
  AND jsonb_typeof(receipt.value #> '{external,summary_pending}') = 'boolean'
  AND receipt.value -> 'candidate_revision' = receipt.value #> '{external,remote_head}'
  AND receipt.value -> 'candidate_revision' = record.discovery_facts #> '{subject,candidate_revision}'
