-- Carry the small reason field through the existing terminal projection. The
-- application recognizes it only for the publication failure schema and enum.
CREATE OR REPLACE FUNCTION factory_completion_observation(
  payload jsonb, public_result boolean, eligibility_result boolean, deadline_expired boolean
) RETURNS jsonb
LANGUAGE sql IMMUTABLE PARALLEL SAFE AS $$
  SELECT jsonb_build_object(
    'eligibility', CASE WHEN eligibility_result THEN jsonb_build_object(
      'decision', left(payload ->> 'decision', 64),
      'duplicate_coverage', left(payload ->> 'duplicate_coverage', 64),
      'lookup_failure', left(payload #>> '{lookup,failure}', 64),
      'legacy_search_failed', COALESCE(jsonb_path_exists(payload,
        'strict $.lookup.observations[*] ? (@.connection == "issues" && @.tool == "search_issues" && @.status == "failed")',
        '{}'::jsonb, true), false),
      'deadline_expired', deadline_expired
    ) END,
    'observation', jsonb_build_object(
      'status', payload -> 'status',
      'preparation_failure', payload -> 'preparation_failure',
      'public_check_failures', CASE WHEN public_result THEN payload -> 'public_check_failures' END,
      'classes', payload -> 'classes',
      'reason', CASE WHEN jsonb_typeof(payload -> 'reason') = 'string'
        AND length(payload ->> 'reason') <= 32 THEN payload -> 'reason' END
    )
  )
$$;
