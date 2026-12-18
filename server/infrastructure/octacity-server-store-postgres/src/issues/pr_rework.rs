//! PR ownership and event consumption inside the ordinary Work admission transaction.
use octacity_server_domain::{EntityKind, RepositoryVersion, Timestamp};
use octacity_server_factory::{FactoryConfiguration, FactoryRunId, WorkEnvelope};
use octacity_server_store::{
  AdmitFactoryWork, FactoryAdmissionMutationOutcome, IssueCodeReviewObservation, IssueCodeReviewState,
  MAX_REWORK_TRIGGERS, ManagementMutation, ManagementSecurityScope, PrMonitorClaim, PrReworkDecision, PrReworkFeedback,
  PrReworkIntent, PrReworkMaterial, PrReworkTrigger, StoreError,
};
use sqlx::{PgConnection, types::Json};

use super::pr_monitor::{LockedPrMonitor, lock_pr_monitor};
use crate::{PostgresStore, database::unavailable, factory::execution::factory_admission};

impl PostgresStore {
  /// Retains the observation together with any change to pending signals under the live monitor lease.
  /// A later poll must establish fresh eligibility before it can admit this Work.
  pub async fn reconcile_pr_rework(
    &self,
    scope: &ManagementSecurityScope,
    claim: &PrMonitorClaim,
    observation: &IssueCodeReviewObservation,
    signals: &[PrReworkTrigger],
    at: Timestamp,
  ) -> Result<PrReworkDecision, StoreError> {
    self
      .reconcile_pr_rework_with_feedback(scope, claim, observation, signals, &PrReworkFeedback::new(), at)
      .await
  }

  /// Retains only authorized notes from the exact observation that supplied the fresh events.
  pub async fn reconcile_pr_rework_with_feedback(
    &self,
    scope: &ManagementSecurityScope,
    claim: &PrMonitorClaim,
    observation: &IssueCodeReviewObservation,
    signals: &[PrReworkTrigger],
    feedback: &PrReworkFeedback,
    at: Timestamp,
  ) -> Result<PrReworkDecision, StoreError> {
    observation.validate()?;
    if observation.selection != claim.association.selection
      || !(claim.claimed_at..=at).contains(&observation.observed_at)
      || signals.len() > usize::from(MAX_REWORK_TRIGGERS)
    {
      return Err(conflict());
    }
    let mut tx = self.pool().begin().await.map_err(unavailable)?;
    let monitor = lock_pr_monitor(&mut tx, scope, claim).await?.ok_or_else(conflict)?;
    if monitor.checked_at(&mut tx, at).await?.is_none() {
      return Err(conflict());
    }
    let mut pending = None;
    let mut decision = PrReworkDecision::Idle;
    if let Some(max_rounds) = monitor.max_rounds
      && observation.state == Some(IssueCodeReviewState::Open)
      && observation.draft == Some(false)
      && !signals.is_empty()
    {
      let keys = signals
        .iter()
        .map(|signal| signal.digest().as_bytes().to_vec())
        .collect::<Vec<_>>();
      let processed: std::collections::BTreeSet<Vec<u8>> =
        sqlx::query_scalar("SELECT digest FROM delivery_pr_rework_triggers WHERE monitor_id=$1 AND digest=ANY($2)")
          .bind(claim.id)
          .bind(keys)
          .fetch_all(&mut *tx)
          .await
          .map_err(unavailable)?
          .into_iter()
          .collect();
      let fresh = signals
        .iter()
        .filter(|signal| !processed.contains(signal.digest().as_bytes().as_slice()))
        .cloned()
        .collect::<Vec<_>>();
      if !fresh.is_empty() {
        let intent = PrReworkIntent::new(claim, observation, fresh)?;
        // Read the immutable version pinned by the original Run. No lock or
        // latest configuration lookup is needed to choose the input contract.
        let Json(configuration): Json<FactoryConfiguration> = sqlx::query_scalar(
          "SELECT version.definition FROM factory_runs AS origin \
           JOIN factory_configuration_versions AS version \
             ON version.factory_configuration_id=origin.factory_configuration_id \
            AND version.version=origin.factory_configuration_version \
           WHERE origin.id=$1 AND origin.work_envelope_id=$2 AND origin.visible",
        )
        .bind(intent.origin().run_id.as_uuid())
        .bind(intent.origin().work_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(unavailable)?
        .ok_or_else(conflict)?;
        let flow = configuration.flow();
        let executable = PrReworkIntent::input_contract(&flow.closure, &flow.data_schemas).is_some_and(|schema| {
          schema.reference().version().as_str() == octacity_server_store::PR_REWORK_EXECUTION_VERSION
        });
        let intent = if executable {
          intent.with_execution_feedback(feedback)
        } else {
          intent
        };
        let (rounds, active): (i64, bool) = sqlx::query_as(
          "SELECT count(*), COALESCE(bool_or(i.active AND r.state NOT IN ('cancelled','completed')),FALSE) \
           FROM delivery_pr_rework_intents i JOIN factory_runs r ON r.id=i.run_id WHERE i.monitor_id=$1",
        )
        .bind(claim.id)
        .fetch_one(&mut *tx)
        .await
        .map_err(unavailable)?;
        let reason = if rounds >= i64::from(max_rounds) {
          "round_limit"
        } else if active {
          "active_run"
        } else {
          "ready"
        };
        pending = Some(serde_json::json!({
          "reason": reason,
          "digest": intent.probe(scope)?.intent_digest,
          "observed_at": observation.observed_at,
          "intent": intent,
        }));
        decision = match reason {
          "round_limit" => PrReworkDecision::LimitReached,
          "active_run" => PrReworkDecision::Pending,
          _ => PrReworkDecision::Ready(Box::new(intent)),
        };
      }
    }
    let association = &claim.association;
    super::issue::lock(&mut tx, association.project_id, association.issue_id).await?;
    let retained =
      super::issue_code_review::append_observation(&mut tx, scope, association, observation.clone()).await?;
    sqlx::query(
      "UPDATE delivery_pr_monitors SET pending_rework=CASE \
      WHEN pending_rework ? 'admission_blocker' AND pending_rework->'digest'=$2::jsonb->'digest' \
        AND $2->>'reason'='ready' THEN jsonb_set($2,'{admission_blocker}',pending_rework->'admission_blocker') \
      ELSE $2 END,last_observation_id=$3 WHERE id=$1",
    )
    .bind(claim.id)
    .bind(pending.map(Json))
    .bind(retained.observation.id.as_bytes().as_slice())
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    if monitor.checked_at(&mut tx, at).await?.is_none() {
      return Err(conflict());
    }
    tx.commit().await.map_err(unavailable)?;
    Ok(decision)
  }

  /// Reads the exact original Work and repository for ordinary admission preparation.
  pub async fn pr_rework_origin(
    &self,
    intent: &PrReworkIntent,
  ) -> Result<(WorkEnvelope, RepositoryVersion), StoreError> {
    read_origin(self.pool(), intent).await
  }

  /// Admits and links Work under a live PR lease, or returns its durable receipt.
  pub async fn admit_pr_rework(
    &self,
    claim: &PrMonitorClaim,
    intent: &PrReworkIntent,
    at: Timestamp,
    request: ManagementMutation<AdmitFactoryWork>,
  ) -> Result<FactoryAdmissionMutationOutcome, StoreError> {
    let (mut request, audit) = request.into_parts();
    if !intent.matches_monitor(claim)
      || request.probe != intent.probe(audit.security_scope())?
      || request.incoming.is_some()
      || request.admitted_at > at
    {
      return Err(conflict());
    }
    request.incoming = Some(intent.incoming(&request)?);
    factory_admission::admit_pr_rework(
      self.pool(),
      ManagementMutation::new(request, audit),
      Guard { claim, intent, at },
    )
    .await
  }
}

pub(crate) struct Guard<'a> {
  pub(crate) claim: &'a PrMonitorClaim,
  pub(crate) intent: &'a PrReworkIntent,
  pub(crate) at: Timestamp,
}

pub(crate) enum LockedReworkAdmission {
  Replay(FactoryRunId),
  Fresh(LockedPrMonitor),
}

impl Guard<'_> {
  /// Complete a fresh execution input only after receipt recovery has been checked.
  pub(crate) async fn freeze_material(
    &self,
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    request: &mut AdmitFactoryWork,
  ) -> Result<(), StoreError> {
    if PrReworkIntent::execution_input(&request.flow).is_some() {
      let original = Box::pin(crate::factory::execution::factory_run::read_snapshot_in_transaction(
        transaction,
        self.intent.origin().run_id,
      ))
      .await?;
      let material =
        PrReworkMaterial::from_publication(&original, self.intent.publication())?.map(|(material, _)| material);
      request.incoming = Some(self.intent.incoming_with_material(request, material.as_ref())?);
    }
    Ok(())
  }

  /// Follow-up Work keeps the original Issue revision even if the live Issue has changed.
  pub(crate) async fn require_pinned_issue(&self, connection: &mut PgConnection) -> Result<(), StoreError> {
    let origin = self.intent.origin();
    if super::issue_execution::read_association(connection, origin.project_id, origin.work_id)
      .await?
      .as_ref()
      != Some(origin)
    {
      return Err(conflict());
    }
    Ok(())
  }

  // Lock the native PR before admission resolves the active slot or accepts events.
  pub(crate) async fn lock(
    &self,
    connection: &mut PgConnection,
    request: &AdmitFactoryWork,
  ) -> Result<LockedReworkAdmission, StoreError> {
    let monitor = lock_pr_monitor(connection, &request.probe.source_scope.security_scope, self.claim)
      .await?
      .ok_or_else(conflict)?;
    if let Some(run) = self.receipt(&mut *connection, request).await? {
      return Ok(LockedReworkAdmission::Replay(run));
    }
    if !self.intent.observed_under(self.claim, request.admitted_at)
      || monitor.ready_digest.as_deref() != Some(&request.probe.intent_digest.to_string())
      || monitor.checked_at(&mut *connection, self.at).await?.is_none()
    {
      return Err(conflict());
    }
    let (original, repository_version) = read_origin(&mut *connection, self.intent).await?;
    let subject = request.work.subject().repository().map_err(|_| conflict())?;
    if request.repository_version != Some(repository_version)
      || original.configuration() != request.work.configuration()
      || original.artifacts() != request.work.artifacts()
      || original.subject().repository().map_err(|_| conflict())?.repository_id() != subject.repository_id()
      || subject.base_revision() != self.intent.head()
    {
      return Err(conflict());
    }
    sqlx::query(
      "UPDATE delivery_pr_rework_intents i SET active=FALSE FROM factory_runs r \
       WHERE i.run_id=r.id AND i.monitor_id=$1 AND i.active AND r.state IN ('cancelled','completed')",
    )
    .bind(self.claim.id)
    .execute(&mut *connection)
    .await
    .map_err(unavailable)?;
    let triggers = self
      .intent
      .trigger_digests()
      .map(|digest| digest.as_bytes().to_vec())
      .collect::<Vec<_>>();
    let busy: bool = sqlx::query_scalar(
      "SELECT EXISTS(SELECT 1 FROM delivery_pr_rework_intents WHERE monitor_id=$1 AND active) \
       OR EXISTS(SELECT 1 FROM delivery_pr_rework_triggers WHERE monitor_id=$1 AND digest=ANY($2))",
    )
    .bind(self.claim.id)
    .bind(triggers)
    .fetch_one(&mut *connection)
    .await
    .map_err(unavailable)?;
    if busy {
      return Err(conflict());
    }
    Ok(LockedReworkAdmission::Fresh(monitor))
  }

  pub(crate) async fn receipt<'e>(
    &self,
    executor: impl sqlx::PgExecutor<'e>,
    request: &AdmitFactoryWork,
  ) -> Result<Option<FactoryRunId>, StoreError> {
    let run: Option<uuid::Uuid> = sqlx::query_scalar(
      "SELECT i.run_id FROM delivery_pr_rework_intents i JOIN delivery_pr_monitors m ON m.id=i.monitor_id \
       WHERE i.monitor_id=$1 AND i.digest=$2 AND m.security_scope=$3 AND m.association_id=$4",
    )
    .bind(self.claim.id)
    .bind(request.probe.intent_digest.as_bytes().as_slice())
    .bind(request.probe.source_scope.security_scope.as_str())
    .bind(self.claim.association.id.as_bytes().as_slice())
    .fetch_optional(executor)
    .await
    .map_err(unavailable)?;
    run
      .map(FactoryRunId::from_uuid)
      .transpose()
      .map_err(|_| StoreError::Unavailable)
  }

  pub(crate) async fn insert(
    &self,
    connection: &mut PgConnection,
    run: FactoryRunId,
    work: &WorkEnvelope,
    digest: octacity_server_factory::FactoryDigest,
  ) -> Result<(), StoreError> {
    sqlx::query("INSERT INTO delivery_pr_rework_intents(monitor_id,digest,run_id,intent) VALUES ($1,$2,$3,$4)")
      .bind(self.claim.id)
      .bind(digest.as_bytes().as_slice())
      .bind(run.as_uuid())
      .bind(Json(self.intent))
      .execute(&mut *connection)
      .await
      .map_err(unavailable)?;
    let triggers = self
      .intent
      .trigger_digests()
      .map(|digest| digest.as_bytes().to_vec())
      .collect::<Vec<_>>();
    sqlx::query(
      "INSERT INTO delivery_pr_rework_triggers(monitor_id,digest,intent_digest) SELECT $1,digest,$2 FROM unnest($3::bytea[]) AS digest",
    )
    .bind(self.claim.id)
    .bind(digest.as_bytes().as_slice())
    .bind(triggers)
    .execute(&mut *connection)
    .await
    .map_err(unavailable)?;
    sqlx::query("UPDATE delivery_pr_monitors SET pending_rework=NULL WHERE id=$1")
      .bind(self.claim.id)
      .execute(&mut *connection)
      .await
      .map_err(unavailable)?;
    let origin = self.intent.origin();
    super::issue_execution::insert_association(
      connection,
      &octacity_server_store::IssueWorkAssociation {
        project_id: origin.project_id,
        issue_id: origin.issue_id,
        request_id: None,
        requirements_version: origin.requirements_version,
        work_id: work.id(),
        run_id: run,
      },
    )
    .await
  }
}

async fn read_origin<'e>(
  executor: impl sqlx::PgExecutor<'e>,
  intent: &PrReworkIntent,
) -> Result<(WorkEnvelope, RepositoryVersion), StoreError> {
  let origin = intent.origin();
  let (Json(work), version): (Json<WorkEnvelope>, i64) = sqlx::query_as(
    "SELECT w.envelope,w.repository_version FROM factory_work_envelopes w JOIN factory_runs r ON r.work_envelope_id=w.id \
     WHERE r.id=$1 AND w.id=$2 AND w.repository_version IS NOT NULL AND r.visible",
  )
  .bind(origin.run_id.as_uuid())
  .bind(origin.work_id.as_uuid())
  .fetch_optional(executor)
  .await
  .map_err(unavailable)?
  .ok_or_else(conflict)?;
  let version = u64::try_from(version).map_err(|_| conflict())?;
  Ok((work, RepositoryVersion::new(version).map_err(|_| conflict())?))
}

pub(crate) const fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::FactoryRun,
  }
}
