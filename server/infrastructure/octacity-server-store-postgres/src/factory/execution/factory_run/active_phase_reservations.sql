SELECT (SELECT selected.selection FROM factory_phase_pool_selections selected WHERE selected.entry_id = active.entry_id),
       active.dispatched, active.profile_deadline_millis
FROM factory_phase_pool_active_reservations active
WHERE active.policy_id = $1
  AND (SELECT run.visible AND run.state NOT IN ('cancelled', 'completed')
       FROM factory_runs run WHERE run.id = active.run_id)
ORDER BY active.entry_id
LIMIT $2
FOR SHARE OF active NOWAIT
