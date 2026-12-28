WITH active_runs AS (
  SELECT id FROM factory_runs WHERE state NOT IN ('completed', 'cancelled')
  UNION SELECT origin_run_id FROM delivery_pr_monitors WHERE status <> 'finished'
  UNION SELECT run_id FROM delivery_pr_rework_intents WHERE active
), protected_configurations AS (
  SELECT id, current_version AS version FROM factory_configurations
  UNION
  SELECT r.factory_configuration_id, r.factory_configuration_version
  FROM factory_runs r JOIN active_runs a USING (id)
), protected_flows AS (
  SELECT f.flow_definition_id AS id, f.flow_definition_version AS version
  FROM factory_configuration_flow_definitions f
  JOIN protected_configurations c
    ON (c.id, c.version) = (f.factory_configuration_id, f.factory_configuration_version)
  UNION SELECT id, current_version FROM factory_flow_definitions
  UNION
  SELECT f.flow_definition_id, f.flow_definition_version
  FROM factory_flow_runs f JOIN active_runs a ON a.id = f.factory_run_id
), documents AS (
  SELECT c.definition AS document
  FROM factory_configuration_versions c
  JOIN protected_configurations p ON (p.id,p.version) = (c.factory_configuration_id,c.version)
  UNION ALL SELECT f.definition FROM factory_flow_definition_versions f JOIN protected_flows USING (id, version)
  UNION ALL SELECT f.publication FROM factory_flow_publications f JOIN protected_flows USING (id, version)
  UNION ALL SELECT to_jsonb(r) FROM factory_runs r JOIN active_runs USING (id)
  UNION ALL
  SELECT e.envelope FROM factory_work_envelopes e
  JOIN factory_runs r ON r.work_envelope_id = e.id JOIN active_runs a ON a.id = r.id
  UNION ALL
  SELECT to_jsonb(t) FROM (SELECT DISTINCT ON (id) * FROM triggers ORDER BY id, version DESC) t WHERE t.enabled
  UNION ALL
  SELECT to_jsonb(b) FROM builds b WHERE state NOT IN ('succeeded','failed','cancelled')
  UNION ALL
  SELECT v.definition FROM issue_workflow_defaults d JOIN issue_workflow_versions v
    ON (v.project_id,v.workflow_id,v.version) = (d.project_id,d.workflow_id,d.workflow_version)
  UNION ALL SELECT to_jsonb(m) FROM delivery_pr_monitors m WHERE m.status <> 'finished'
  UNION ALL SELECT intent FROM delivery_pr_rework_intents WHERE active
), frozen AS (
  SELECT f.document FROM factory_flow_inputs f JOIN active_runs a ON a.id = f.run_id
  UNION ALL SELECT f.document FROM factory_flow_build_intents f JOIN active_runs a ON a.id = f.run_id
  UNION ALL SELECT f.document FROM factory_flow_profile_selections f JOIN active_runs a ON a.id = f.run_id
), job_images AS (
  SELECT j.id, j.job_spec_template::text || ' ' ||
    coalesce(encode(decode(j.signed_job_spec->>'payload','base64'),'escape'),'') AS images,
    count(r.id) > 0 AND bool_and(
      r.id IS NOT NULL AND r.state IN ('completed','cancelled') AND ar.id IS NULL
      AND (c.current_version IS NULL OR c.current_version <> r.factory_configuration_version)
      AND j.state IN ('succeeded','failed','cancelled','skipped')
      AND a.state IN ('succeeded','failed','cancelled')
      AND b.state IN ('succeeded','failed','cancelled')
    ) AS terminal
  FROM jobs j JOIN attempts a ON a.id = j.attempt_id JOIN builds b ON b.id = a.build_id
  LEFT JOIN LATERAL (
    SELECT run_id FROM factory_flow_build_executions WHERE build_id = b.id
    UNION SELECT (to_jsonb(b)->'factory_origin'->>'run_id')::uuid
      WHERE to_jsonb(b)->'factory_origin'->>'run_id' IS NOT NULL
  ) origin ON true
  LEFT JOIN factory_runs r ON r.id = origin.run_id
  LEFT JOIN active_runs ar ON ar.id = r.id
  LEFT JOIN factory_configurations c ON c.id = r.factory_configuration_id
  GROUP BY j.id
), sources AS (
  SELECT 'protected' AS kind, NULL::text AS id, NULL::bigint AS version, document FROM documents
  UNION ALL SELECT 'protected', NULL, NULL, convert_from(document, 'UTF8')::jsonb FROM frozen
  UNION ALL SELECT 'build', build_configuration_id::text, version, configuration_snapshot FROM build_configuration_versions
  UNION ALL SELECT 'profile', id::text, version, definition FROM factory_role_profile_versions
  UNION ALL SELECT 'configuration', v.factory_configuration_id::text, v.version,
    jsonb_build_array(v.definition, ARRAY(
      SELECT f.definition FROM factory_configuration_flow_definitions c
      JOIN factory_flow_definition_versions f ON (f.id,f.version) = (c.flow_definition_id,c.flow_definition_version)
      WHERE (c.factory_configuration_id,c.factory_configuration_version) = (v.factory_configuration_id,v.version)
    )) FROM factory_configuration_versions v
), pins AS MATERIALIZED (
  -- The launcher only needs exact reference coordinates and digests. Keep
  -- instructions, task documents and other private catalog content in PostgreSQL.
  SELECT kind, id, version, jsonb_build_array(
    ARRAY(SELECT DISTINCT m[1] FROM regexp_matches(document::text, '([a-f0-9]{64})', 'g') m),
    ARRAY(SELECT DISTINCT jsonb_strip_nulls(jsonb_build_object(
      'id', v->'id', 'version', v->'version',
      'build_configuration_id', v->'build_configuration_id',
      'build_configuration_version', v->'build_configuration_version',
      'build_configuration', CASE WHEN jsonb_typeof(v->'build_configuration') = 'object'
        THEN jsonb_build_object('id',v#>'{build_configuration,id}','version',v#>'{build_configuration,version}')
      END
    )) FROM jsonb_path_query(document,
      'strict $.** ? (@.type() == "object" && (exists(@.build_configuration) || exists(@.build_configuration_id) || (exists(@.id) && exists(@.version))))'
    ) v)
  ) AS document FROM sources
)
SELECT json_build_object(
  'schema', (SELECT max(version) FROM _sqlx_migrations),
  'documents', ARRAY(SELECT document FROM pins WHERE kind = 'protected'),
  'builds', ARRAY(SELECT json_build_array(id,version,document) FROM pins WHERE kind = 'build'),
  'profiles', ARRAY(SELECT json_build_array(id,version,document) FROM pins WHERE kind = 'profile'),
  'configurations', ARRAY(SELECT json_build_array(id,version,document) FROM pins WHERE kind = 'configuration'),
  'jobs', ARRAY(SELECT json_build_object('images', (
    SELECT string_agg(DISTINCT m[1], ' ') FROM regexp_matches(images,
      'local[.]octacity/factory-delivery(?::[a-zA-Z0-9._-]+)?@sha256:([a-f0-9]{64})', 'g') m
  ), 'terminal', terminal) FROM job_images WHERE images LIKE '%local.octacity/factory-delivery%')
);
