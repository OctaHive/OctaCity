-- JSON field extraction cannot decode NUL. Escape the temporary marker before
-- substituting NUL in a working copy. JSON keeps escape spelling in the fields
-- selected below, which lets the projection undo both substitutions losslessly.
SELECT node.node_attempt, intent.operation_id,
  CASE WHEN intent.operation_id IS NOT NULL THEN
    replace(replace(
      json_build_object(
        'profile', fields.profile,
        'context', fields.input -> 'context',
        'permissions', fields.permissions,
        'selected_profile', fields.selection -> 'profile'
      )::text,
      $encoded_nul$\u0001n$encoded_nul$, $nul$\u0000$nul$
    ), $encoded_marker$\u0001e$encoded_marker$, $marker$\u0001$marker$)
  END AS metadata
FROM (
  SELECT id, run_id, node_attempt
  FROM factory_node_attempts
  WHERE run_id = $1 AND ($2::uuid IS NULL OR id > $2)
    AND node_attempt -> 'execution' ->> 'kind' = 'external'
  ORDER BY id
  LIMIT $3
) node
LEFT JOIN factory_flow_build_intents intent ON intent.run_id = node.run_id AND intent.node_attempt_id = node.id
LEFT JOIN LATERAL json_to_record(
  replace(replace(
    convert_from(intent.document, 'UTF8'), $marker$\u0001$marker$, $encoded_marker$\u0001e$encoded_marker$
  ), $nul$\u0000$nul$, $encoded_nul$\u0001n$encoded_nul$)::json
) AS fields(profile json, input json, permissions json, selection json) ON TRUE
ORDER BY node.id
