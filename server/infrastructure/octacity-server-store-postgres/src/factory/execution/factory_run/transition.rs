use std::collections::BTreeSet;

use octacity_server_domain::Timestamp;
use octacity_server_factory::{AdmittedFlow, NodeAttempt, NodeAttemptId};
use octacity_server_store::{
  CommitFactoryRunTransition, CommitFactoryRunTransitionOutcome, FactoryBudgetRecord, FactoryFlowFailurePhase,
  FactoryLifecycleCheckpoint, FactoryRunClaimRecord, FactoryTransitionBaseline, PhasePoolSelection, StoreError,
  validate_factory_transition,
};
use sqlx::{PgPool, Postgres, Transaction, types::Json};

use super::{
  LifecycleDocument, append_history, conflict, insert_audit, insert_outbox, lock_run, locked_observation_time,
  read_claim_with_mode, version_number,
};
use crate::database::{CancellationSafeCheckout, begin_factory_run, settle_cancellable_transaction, unavailable};

pub(crate) async fn commit_transition(
  pool: &PgPool,
  request: CommitFactoryRunTransition,
) -> Result<CommitFactoryRunTransitionOutcome, StoreError> {
  let mut checkout = CancellationSafeCheckout::acquire(pool).await?;
  let result = async {
    let mut transaction = begin_factory_run(checkout.connection(), false).await?;
    let outcome = apply_transition(&mut transaction, request).await;
    settle_cancellable_transaction(transaction, outcome).await
  }
  .await;
  checkout.finish(result)?
}

async fn apply_transition(
  transaction: &mut Transaction<'_, Postgres>,
  request: CommitFactoryRunTransition,
) -> Result<CommitFactoryRunTransitionOutcome, StoreError> {
  // Serialize configuration capacity before locking any Run. Every node append
  // observes the committed usage of earlier owners of this exact configuration.
  let capacity: Option<i32> = sqlx::query_scalar(
    "SELECT 1 FROM factory_configuration_versions AS configuration \
     JOIN factory_runs AS run ON run.factory_configuration_id = configuration.factory_configuration_id \
       AND run.factory_configuration_version = configuration.version \
     WHERE run.id = $1 FOR UPDATE OF configuration",
  )
  .bind(request.run_id.as_uuid())
  .fetch_optional(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if capacity.is_none() {
    return Err(StoreError::NotFound {
      entity: octacity_server_domain::EntityKind::FactoryRun,
    });
  }
  let projection_scope = if request
    .outbox
    .iter()
    .any(|record| record.kind.as_str() == "work.status.projection")
  {
    crate::factory::sources::factory_source_projection::lock_for_run(transaction, request.run_id).await?
  } else {
    None
  };
  let locked = lock_run(transaction, request.run_id).await?;
  if super::publication_checkpoint::review_handoff_active(transaction, request.run_id).await? {
    return Err(conflict());
  }
  let claim_id = locked
    .claim_id
    .filter(|id| *id == request.claim_id)
    .ok_or_else(conflict)?;
  let (claim, confirmation) = read_claim_with_mode(transaction, claim_id, locked.has_publication_ack())
    .await?
    .ok_or(StoreError::Unavailable)?;
  let settlement = confirmation_settlement(transaction, &locked, &request, &claim).await?;
  let attempt_deadline = settlement.as_ref().and_then(|settlement| settlement.attempt_deadline);
  if confirmation || settlement.is_some() {
    verify_transition_lease(transaction, &claim, &request, attempt_deadline).await?;
  }
  let (admitted_flow, pool_selection) = validate_transition(transaction, &locked, &request, &claim).await?;
  let profiled_intents = request
    .append
    .flow
    .data
    .build_intents
    .iter()
    .filter(|intent| intent.selected_profile().is_some());
  if let Some(selection) = pool_selection
    && let Some(attempt) = request
      .append
      .flow
      .attempts
      .iter()
      .find(|attempt| attempt.input_digest() == selection.entry.input.phase_input_digest)
  {
    let profile_deadline = profiled_intents
      .clone()
      .find(|intent| intent.node().id() == attempt.id())
      .map(|intent| intent.node().deadline());
    super::phase_pool::record_dispatch(
      transaction,
      selection.entry.id,
      attempt.id(),
      profile_deadline,
      request.committed_at,
    )
    .await?;
  }

  if let Some(release) = request.release_publication_write {
    // Authorize removal while the exact attempt is still open. The transaction
    // commits the deletion and the rejection or recovery together.
    super::publication_checkpoint::remove_reservation(
      transaction,
      &locked,
      octacity_server_store::FactoryPublicationWriteClaim {
        observed_at: release.observed_at.max(request.committed_at),
        ..release
      },
    )
    .await?;
  }
  insert_budget(transaction, request.run_id, &request.budget).await?;
  insert_lifecycle(transaction, &request.lifecycle_checkpoint).await?;
  append_history(transaction, &admitted_flow, request.committed_at, &request.append).await?;
  insert_audit(transaction, &request.audit).await?;
  for record in &request.outbox {
    insert_outbox(transaction, record).await?;
  }
  let yield_claim = confirmation || request.yields_recovering_claim(&locked.lifecycle);
  update_projection(transaction, &request, yield_claim).await?;
  update_run(transaction, &request).await?;
  crate::factory::sources::factory_source_projection::record_publications(
    transaction,
    projection_scope.as_ref(),
    request.run_id,
    &request.outbox,
  )
  .await?;
  schedule_retention(transaction, &request).await?;
  let profile_deadline = profiled_intents.map(|intent| intent.node().deadline()).min();
  if confirmation || settlement.is_some() || request.release_publication_write.is_some() || profile_deadline.is_some() {
    // History and budget writes can still wait after the reservation is locked.
    let deadline = attempt_deadline.into_iter().chain(profile_deadline).min();
    verify_transition_lease(transaction, &claim, &request, deadline).await?;
  }
  Ok(CommitFactoryRunTransitionOutcome {
    version: request.next_run.version(),
    current: request.current,
  })
}

async fn verify_transition_lease(
  transaction: &mut Transaction<'_, Postgres>,
  claim: &FactoryRunClaimRecord,
  request: &CommitFactoryRunTransition,
  deadline: Option<Timestamp>,
) -> Result<(), StoreError> {
  let at = locked_observation_time(transaction, request.committed_at).await?;
  if deadline.is_some_and(|deadline| at >= deadline) {
    return Err(conflict());
  }
  claim.claim.verify_fence(request.fence, at).map_err(|_| conflict())
}

/// Settling an acknowledged write always needs a live lease. Observations started
/// before attempt expiry must also fit that attempt's original deadline.
struct ConfirmationSettlement {
  attempt_deadline: Option<Timestamp>,
}

async fn confirmation_settlement(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &super::LockedRun,
  request: &CommitFactoryRunTransition,
  claim: &FactoryRunClaimRecord,
) -> Result<Option<ConfirmationSettlement>, StoreError> {
  let acknowledged: BTreeSet<NodeAttemptId> = locked.lifecycle.acknowledged_publications().collect();
  if acknowledged.is_empty() {
    return Ok(None);
  }
  let receipts: BTreeSet<_> = request
    .append
    .flow
    .completions
    .iter()
    .map(|completion| completion.node_attempt_id())
    .filter(|id| acknowledged.contains(id))
    .collect();
  let stopped = request
    .append
    .flow
    .data
    .stops
    .iter()
    .any(|stop| acknowledged.contains(&stop.node_attempt_id()));
  let failure = request.lifecycle_checkpoint.flow_failure.as_ref().filter(|failure| {
    locked.lifecycle.flow_failure.is_none()
      && failure.phase == FactoryFlowFailurePhase::NodeExecution
      && failure.node.is_some()
  });
  let ids = if failure.is_some() { &acknowledged } else { &receipts };
  if ids.is_empty() {
    return Ok(stopped.then_some(ConfirmationSettlement { attempt_deadline: None }));
  }
  verify_transition_lease(transaction, claim, request, None).await?;
  // Resolve only the exact acknowledgments before the history scan. A normal
  // worker replacing a read-only claimant inherits the original attempt deadline.
  let attempts: Vec<Json<NodeAttempt>> =
    sqlx::query_scalar("SELECT node_attempt FROM factory_node_attempts WHERE id = ANY($1) AND run_id = $2")
      .bind(ids.iter().map(|id| id.as_uuid()).collect::<Vec<_>>())
      .bind(request.run_id.as_uuid())
      .fetch_all(&mut **transaction)
      .await
      .map_err(unavailable)?;
  let receipt_deadline = attempts
    .iter()
    .filter(|Json(attempt)| receipts.contains(&attempt.id()))
    .map(|Json(attempt)| attempt.deadline())
    .min();
  let failure_deadline = failure.and_then(|failure| {
    attempts
      .iter()
      .filter(|Json(attempt)| {
        attempt.flow_run_id() == failure.flow_run_id
          && attempt.workflow_cycle_id() == failure.cycle_id
          && failure.node.as_ref() == Some(attempt.node_key())
      })
      .map(|Json(attempt)| attempt.deadline())
      .min()
  });
  Ok(
    (receipt_deadline.is_some() || failure_deadline.is_some() || stopped).then_some(ConfirmationSettlement {
      attempt_deadline: receipt_deadline
        .into_iter()
        .chain(failure_deadline.filter(|deadline| request.committed_at < *deadline))
        .min(),
    }),
  )
}

async fn validate_transition(
  transaction: &mut Transaction<'_, Postgres>,
  locked: &super::LockedRun,
  request: &CommitFactoryRunTransition,
  claim: &FactoryRunClaimRecord,
) -> Result<(AdmittedFlow, Option<PhasePoolSelection>), StoreError> {
  let record_count = super::snapshot::snapshot_record_count(transaction, request.run_id).await?;
  let (node_attempts, node_completions) = super::history::node_history(transaction, request.run_id).await?;
  let admitted_flow = super::snapshot::read_admitted_flow(transaction, locked).await?;
  let pool_selection = if request.append.flow.attempts.is_empty() || admitted_flow.pool_settings().is_empty() {
    None
  } else {
    super::selection_for_claim(transaction, request.run_id, claim.id).await?
  };
  let flow_run_records = super::snapshot::read_flow_runs(transaction, request.run_id, &admitted_flow).await?;
  let workflow_cycles: std::collections::BTreeMap<_, _> =
    super::snapshot::read_workflow_cycles(transaction, request.run_id, &flow_run_records)
      .await?
      .into_iter()
      .map(|record| (record.id(), record))
      .collect();
  let flow_runs: std::collections::BTreeMap<_, _> = flow_run_records
    .into_iter()
    .map(|record| (record.id(), record))
    .collect();
  let data = super::data::read(
    transaction,
    &locked.work,
    &admitted_flow,
    octacity_server_factory::FlowRuntimeHistory {
      stops: &[],
      flow_runs: &flow_runs.values().cloned().collect::<Vec<_>>(),
      cycles: &workflow_cycles.values().cloned().collect::<Vec<_>>(),
      attempts: &node_attempts.values().cloned().collect::<Vec<_>>(),
      completions: &node_completions.values().cloned().collect::<Vec<_>>(),
    },
  )
  .await?;
  let controls = super::control::read_controls(
    transaction,
    &locked.run,
    &admitted_flow,
    &node_attempts.values().cloned().collect::<Vec<_>>(),
    &flow_runs.values().cloned().collect::<Vec<_>>(),
    &data.stops,
  )
  .await?;
  let retry_requests = controls
    .iter()
    .filter_map(|row| match row.intent {
      octacity_server_store::FactoryRunControlIntent::RetryNode { node_attempt_id } => {
        Some((node_attempt_id, row.recorded_at))
      }
      _ => None,
    })
    .collect();
  validate_factory_transition(
    &FactoryTransitionBaseline {
      configuration_wip_usage: super::claim::wip_usage(transaction, locked).await?,
      run: &locked.run,
      pool_selection: pool_selection.as_ref(),
      budget: &locked.budget,
      cancellation_requested_at: sqlx::query_scalar::<_, Option<i64>>("SELECT FLOOR(EXTRACT(EPOCH FROM MIN(recorded_at)) * 1000)::BIGINT FROM factory_run_controls WHERE run_id=$1 AND control_kind='cancel-factory-run'")
        .bind(request.run_id.as_uuid()).fetch_one(&mut **transaction).await.map_err(unavailable)?.map(octacity_server_domain::Timestamp::from_unix_millis).transpose().map_err(|_| StoreError::Unavailable)?,
      lifecycle: &locked.lifecycle,
      controls: &controls,
      retry_requests: &retry_requests,
      current: &locked.current,
      claim,
      admitted_flow: &admitted_flow,
      work: &locked.work,
      data: &data,
      node_attempts: &node_attempts,
      node_completions: &node_completions,
      flow_runs: &flow_runs,
      workflow_cycles: &workflow_cycles,
      record_count,
    },
    request,
  )?;
  let roles = octacity_server_store::factory_profile_selection_roles(&admitted_flow, &data.inputs, &request.append)?;
  crate::factory::authoring::factory_role_deletion::require_roles_available(
    transaction,
    locked.work.subject().project_id(),
    &roles,
  )
  .await?;
  Ok((admitted_flow, pool_selection))
}

pub(super) async fn insert_budget(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  run_id: octacity_server_factory::FactoryRunId,
  budget: &FactoryBudgetRecord,
) -> Result<(), StoreError> {
  sqlx::query(
    "INSERT INTO factory_run_budgets (id, run_id, run_version, usage, recorded_at) \
     VALUES ($1, $2, $3, $4, to_timestamp($5::double precision / 1000.0))",
  )
  .bind(budget.id.as_bytes().as_slice())
  .bind(run_id.as_uuid())
  .bind(version_number(budget.run_version)?)
  .bind(Json(budget.usage))
  .bind(budget.recorded_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(())
}

pub(super) async fn insert_lifecycle(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  lifecycle: &FactoryLifecycleCheckpoint,
) -> Result<(), StoreError> {
  sqlx::query(
    "INSERT INTO factory_lifecycle_checkpoints \
       (id, run_id, run_version, lifecycle, cancellation_requested, recorded_at) \
     VALUES ($1, $2, $3, $4, $5, to_timestamp($6::double precision / 1000.0))",
  )
  .bind(lifecycle.id.as_bytes().as_slice())
  .bind(lifecycle.run_id.as_uuid())
  .bind(version_number(lifecycle.run_version)?)
  .bind(Json(LifecycleDocument {
    progress: lifecycle.progress.clone(),
    awaiting_terminal_usage: lifecycle.awaiting_terminal_usage,
    unavailable_executions: lifecycle.unavailable_executions.clone(),
    recovering_actions: lifecycle.recovering_actions.clone(),
    input_rejection: lifecycle.input_rejection.clone(),
    flow_failure: lifecycle.flow_failure.clone(),
  }))
  .bind(lifecycle.cancellation_requested)
  .bind(lifecycle.recorded_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(())
}

async fn update_projection(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  request: &CommitFactoryRunTransition,
  yield_claim: bool,
) -> Result<(), StoreError> {
  let updated = sqlx::query(
    "UPDATE factory_run_current SET run_version = $1, budget_id = $2, lifecycle_checkpoint_id = $3, \
       claim_id = CASE WHEN $7 THEN NULL ELSE claim_id END \
     WHERE run_id = $4 AND run_version = $5 AND claim_id = $6",
  )
  .bind(version_number(request.next_run.version())?)
  .bind(request.current.budget_id.as_bytes().as_slice())
  .bind(request.current.lifecycle_checkpoint_id.as_bytes().as_slice())
  .bind(request.run_id.as_uuid())
  .bind(version_number(request.expected_version)?)
  .bind(request.claim_id.as_bytes().as_slice())
  .bind(yield_claim)
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if updated.rows_affected() != 1 {
    return Err(conflict());
  }
  Ok(())
}

async fn update_run(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  request: &CommitFactoryRunTransition,
) -> Result<(), StoreError> {
  let updated = sqlx::query(
    "UPDATE factory_runs SET state = $1, version = $2, \
       updated_at = to_timestamp($3::double precision / 1000.0) \
     WHERE id = $4 AND version = $5",
  )
  .bind(request.next_run.state().as_str())
  .bind(version_number(request.next_run.version())?)
  .bind(request.committed_at.unix_millis())
  .bind(request.run_id.as_uuid())
  .bind(version_number(request.expected_version)?)
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  if updated.rows_affected() != 1 {
    return Err(conflict());
  }
  Ok(())
}

async fn schedule_retention(
  transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
  request: &CommitFactoryRunTransition,
) -> Result<(), StoreError> {
  if request.next_run.state().is_active() {
    return Ok(());
  }
  sqlx::query(
    "INSERT INTO factory_retention_work (run_id, available_at) \
     SELECT $1, GREATEST(\
       to_timestamp($2::double precision / 1000.0), \
       COALESCE((\
         SELECT MAX(work.deadline_at) FROM factory_run_builds AS link \
         JOIN retention_work AS work ON work.build_id = link.build_id WHERE link.run_id = $1\
       ), to_timestamp($2::double precision / 1000.0))\
     ) ON CONFLICT (run_id) DO NOTHING",
  )
  .bind(request.run_id.as_uuid())
  .bind(request.committed_at.unix_millis())
  .execute(&mut **transaction)
  .await
  .map_err(unavailable)?;
  Ok(())
}
