//! Scoped durable leases over confirmed Issue review associations.
use crate::{PostgresStore, database::unavailable};
use octacity_server_domain::{EntityKind, Timestamp};
use octacity_server_factory::{FactoryConfigurationRef, FactoryDigest, FactoryRunId, FactorySafeText};
use octacity_server_store::{
  IssueCodeReviewAssociation, IssueCodeReviewProvenance, IssueCodeReviewState, IssueCodeReviewStore,
  IssueWorkAssociation, ManagementSecurityScope, PrMonitorClaim, PrMonitorPoll, StoreError,
};
use sqlx::{PgConnection, types::Json};
use uuid::Uuid;

impl PostgresStore {
  /// Finds one bounded page of completed Issue Runs to verify against the exact admitted Flow and receipt.
  pub async fn pr_monitor_sources(
    &self,
    scope: &ManagementSecurityScope,
    configuration: &FactoryConfigurationRef,
    policy: FactoryDigest,
    after: Option<FactoryRunId>,
    limit: u16,
  ) -> Result<Vec<IssueWorkAssociation>, StoreError> {
    if limit == 0 || limit > MAX_PR_MONITOR_BATCH {
      return Err(conflict());
    }
    let rows = sqlx::query_scalar::<_, Json<IssueWorkAssociation>>(
      "SELECT w.document FROM factory_runs r JOIN issue_work_associations w ON w.run_id=r.id \
       WHERE r.project_id=$1 AND r.factory_configuration_id=$2 AND r.factory_configuration_version=$3 \
         AND r.state='completed' AND r.visible AND ($4::uuid IS NULL OR r.id>$4) \
         AND NOT EXISTS (SELECT 1 FROM delivery_pr_monitors m WHERE m.origin_run_id=r.id AND m.security_scope=$5) \
         AND NOT EXISTS (SELECT 1 FROM delivery_pr_monitor_ineligible i \
           WHERE i.origin_run_id=r.id AND i.security_scope=$5 AND i.policy=$7) \
       ORDER BY r.id LIMIT $6",
    )
    .bind(configuration.project_id().as_uuid())
    .bind(configuration.id().as_uuid())
    .bind(i64::try_from(configuration.version().get()).map_err(|_| conflict())?)
    .bind(after.map(|id| id.as_uuid()))
    .bind(scope.as_str())
    .bind(i64::from(limit))
    .bind(policy.as_bytes().as_slice())
    .fetch_all(self.pool())
    .await
    .map_err(unavailable)?;
    Ok(rows.into_iter().map(|Json(association)| association).collect())
  }

  /// Remembers an immutable completed Run that cannot enroll for this policy.
  pub async fn record_pr_monitor_ineligible(
    &self,
    scope: &ManagementSecurityScope,
    policy: FactoryDigest,
    run: FactoryRunId,
  ) -> Result<(), StoreError> {
    sqlx::query(
      "INSERT INTO delivery_pr_monitor_ineligible(origin_run_id,security_scope,policy) \
       SELECT id,$2,$3 FROM factory_runs WHERE id=$1 AND state='completed' AND visible ON CONFLICT DO NOTHING",
    )
    .bind(run.as_uuid())
    .bind(scope.as_str())
    .bind(policy.as_bytes().as_slice())
    .execute(self.pool())
    .await
    .map_err(unavailable)?;
    Ok(())
  }

  /// Replaces a recognized legacy fingerprint under the same live lease.
  pub async fn rekey_pr_monitor_policy(
    &self,
    scope: &ManagementSecurityScope,
    claim: &PrMonitorClaim,
    canonical: FactoryDigest,
    at: Timestamp,
  ) -> Result<bool, StoreError> {
    let mut tx = self.pool().begin().await.map_err(unavailable)?;
    let Some(monitor) = lock_pr_monitor(&mut tx, scope, claim).await? else {
      return Ok(false);
    };
    if !monitor.held_at(at) {
      return Ok(false);
    }
    sqlx::query("UPDATE delivery_pr_monitors SET policy=$2 WHERE id=$1")
      .bind(claim.id)
      .bind(canonical.as_bytes().as_slice())
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
    if monitor.checked_at(&mut tx, at).await?.is_none() {
      return Ok(false);
    }
    tx.commit().await.map_err(unavailable)?;
    Ok(true)
  }

  /// Enrolls one native PR from an immutable, scoped Delivery association. Replays preserve its schedule and policy.
  pub async fn enroll_pr_monitor(
    &self,
    scope: &ManagementSecurityScope,
    association: &IssueCodeReviewAssociation,
    policy: FactoryDigest,
    branch: &FactorySafeText,
    max_rework_rounds: Option<std::num::NonZeroU16>,
    at: Timestamp,
  ) -> Result<(), StoreError> {
    let Some(binding) = &association.binding else {
      return Err(conflict());
    };
    if !matches!(association.provenance, IssueCodeReviewProvenance::Delivery { .. })
      || binding.association.project_id != association.project_id
      || binding.association.issue_id != association.issue_id
      || association
        .selection
        .identity(association.project_id, association.issue_id)
        != association.id
    {
      return Err(conflict());
    }
    let retained = self
      .issue_code_review(association.project_id, association.issue_id, scope, association.id)
      .await?;
    let publication = if &retained == association {
      None
    } else if matches!(retained.provenance, IssueCodeReviewProvenance::Explicit { .. })
      && retained.sequence == association.sequence
      && retained.attached_at == association.attached_at
    {
      Some(Json(association))
    } else {
      return Err(conflict());
    };
    sqlx::query(
      "INSERT INTO delivery_pr_monitors (project_id,issue_id,security_scope,association_id,origin_run_id, \
       repository_identity,native_pr,policy,head_branch,due_at,max_rework_rounds,publication)
       VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12) \
       ON CONFLICT (project_id,repository_identity,native_pr) DO NOTHING",
    )
    .bind(association.project_id.as_uuid())
    .bind(association.issue_id.as_uuid())
    .bind(scope.as_str())
    .bind(association.id.as_bytes().as_slice())
    .bind(binding.association.run_id.as_uuid())
    .bind(association.selection.repository_identity().as_bytes().as_slice())
    .bind(association.selection.item.item.as_str())
    .bind(policy.as_bytes().as_slice())
    .bind(branch.as_str())
    .bind(at.unix_millis())
    .bind(max_rework_rounds.map(|rounds| i32::from(rounds.get())))
    .bind(publication)
    .execute(self.pool())
    .await
    .map_err(unavailable)?;
    Ok(())
  }

  /// Claims due monitors in one bounded batch. A restart can reclaim an expired lease.
  pub async fn claim_pr_monitors(
    &self,
    scope: &ManagementSecurityScope,
    at: Timestamp,
    until: Timestamp,
    limit: u16,
  ) -> Result<Vec<PrMonitorClaim>, StoreError> {
    if until <= at || limit == 0 || limit > MAX_PR_MONITOR_BATCH {
      return Err(conflict());
    }
    let fence = Uuid::new_v4();
    let rows = sqlx::query_as::<_, (i64, Vec<u8>, String, i32, Json<IssueCodeReviewAssociation>)>(
      "WITH due AS (SELECT id FROM delivery_pr_monitors \
       WHERE security_scope=$1 AND due_at <= $2 AND (lease_until IS NULL OR lease_until <= $2) \
       ORDER BY due_at,id LIMIT $3 FOR UPDATE SKIP LOCKED), \
       claimed AS (UPDATE delivery_pr_monitors m SET fence=$4,lease_until=$5 FROM due WHERE m.id=due.id RETURNING m.*) \
       SELECT m.id,m.policy,m.head_branch,m.failures,COALESCE(m.publication,a.document) FROM claimed m JOIN issue_code_review_associations a \
       ON (a.project_id,a.issue_id,a.security_scope,a.id)=(m.project_id,m.issue_id,m.security_scope,m.association_id) \
       ORDER BY m.due_at,m.id",
    )
    .bind(scope.as_str())
    .bind(at.unix_millis())
    .bind(i64::from(limit))
    .bind(fence)
    .bind(until.unix_millis())
    .fetch_all(self.pool())
    .await
    .map_err(unavailable)?;
    rows
      .into_iter()
      .map(|(id, policy, branch, failures, Json(association))| {
        Ok(PrMonitorClaim {
          id,
          fence,
          claimed_at: at,
          policy: FactoryDigest::from_bytes(policy.try_into().map_err(|_| StoreError::Unavailable)?),
          branch: branch.parse().map_err(|_| StoreError::Unavailable)?,
          association,
          failures: u16::try_from(failures).map_err(|_| StoreError::Unavailable)?,
        })
      })
      .collect()
  }

  /// Renews a live lease under the same policy with the new recovery deadline.
  pub async fn renew_pr_monitor_lease(
    &self,
    scope: &ManagementSecurityScope,
    claim: &PrMonitorClaim,
    at: Timestamp,
    until: Timestamp,
  ) -> Result<bool, StoreError> {
    if until <= at {
      return Err(conflict());
    }
    let mut tx = self.pool().begin().await.map_err(unavailable)?;
    let Some(monitor) = lock_pr_monitor(&mut tx, scope, claim).await? else {
      return Ok(false);
    };
    if !monitor.held_at(at) {
      return Ok(false);
    }
    sqlx::query("UPDATE delivery_pr_monitors SET lease_until=$2 WHERE id=$1")
      .bind(claim.id)
      .bind(until.unix_millis())
      .execute(&mut *tx)
      .await
      .map_err(unavailable)?;
    if monitor
      .checked_at(&mut tx, at)
      .await?
      .is_none_or(|now| until.unix_millis() <= now)
    {
      return Ok(false);
    }
    tx.commit().await.map_err(unavailable)?;
    Ok(true)
  }

  /// Atomically records the next due time and, on success, appends the safe Issue observation.
  /// An expired or superseded lease cannot change history or reschedule the monitor.
  pub async fn finish_pr_monitor(
    &self,
    scope: &ManagementSecurityScope,
    claim: &PrMonitorClaim,
    at: Timestamp,
    next: Timestamp,
    poll: PrMonitorPoll,
  ) -> Result<bool, StoreError> {
    if next <= at {
      return Err(conflict());
    }
    let replaced = matches!(poll, PrMonitorPoll::Rechecked { .. });
    let admission_blocker = match &poll {
      PrMonitorPoll::AdmissionBlocked(blocker) => Some(Json(*blocker)),
      _ => None,
    };
    let observed = |earlier, current: Box<octacity_server_store::IssueCodeReviewObservation>| {
      let (status, due) = match current.state {
        Some(IssueCodeReviewState::Closed | IssueCodeReviewState::Merged) => ("finished", None),
        _ => ("waiting", Some(next.unix_millis())),
      };
      (status, due, 0, [earlier, Some(current)])
    };
    let (status, due, failures, observations) = match poll {
      PrMonitorPoll::Observed(current) => observed(None, current),
      PrMonitorPoll::Rechecked { earlier, current } => {
        if earlier.observed_at > current.observed_at {
          return Err(conflict());
        }
        observed(Some(earlier), current)
      }
      PrMonitorPoll::Retained | PrMonitorPoll::AdmissionBlocked(_) => {
        ("waiting", Some(next.unix_millis()), 0, [None, None])
      }
      PrMonitorPoll::Unavailable => (
        "unavailable",
        Some(next.unix_millis()),
        claim.failures.saturating_add(1),
        [None, None],
      ),
      PrMonitorPoll::Blocked => (
        "blocked",
        Some(next.unix_millis()),
        claim.failures.saturating_add(1),
        [None, None],
      ),
    };
    let association = &claim.association;
    let mut tx = self.pool().begin().await.map_err(unavailable)?;
    let Some(monitor) = lock_pr_monitor(&mut tx, scope, claim).await? else {
      return Ok(false);
    };
    if !monitor.held_at(at) {
      return Ok(false);
    }
    if observations
      .iter()
      .flatten()
      .any(|observation| observation.selection != association.selection || observation.observed_at > at)
    {
      return Err(conflict());
    }
    let [earlier, current] = observations;
    let mut observation_id = None;
    if let Some(current) = current {
      use super::issue_code_review::{append_observation, mark_preflight_feedback};
      crate::issues::issue::lock(&mut tx, association.project_id, association.issue_id).await?;
      let earlier = match earlier {
        Some(earlier) => Some(
          append_observation(&mut tx, scope, association, *earlier)
            .await?
            .observation,
        ),
        None => None,
      };
      let current = append_observation(&mut tx, scope, association, *current)
        .await?
        .observation;
      observation_id = Some(current.id);
      if let Some(earlier) = earlier
        && earlier.observation.observed_at == current.observation.observed_at
        && earlier.sequence > current.sequence
      {
        mark_preflight_feedback(&mut tx, scope, association, earlier.id).await?;
      }
    }
    sqlx::query(
      "UPDATE delivery_pr_monitors SET due_at=$2,status=$3,failures=$4,fence=NULL,lease_until=NULL, \
      pending_rework=CASE WHEN $3='finished' OR $5 THEN NULL \
        WHEN $7::jsonb IS NOT NULL AND pending_rework->>'reason'='ready' \
        THEN jsonb_set(pending_rework,'{admission_blocker}',$7) ELSE pending_rework END, \
      last_observation_id=COALESCE($6,last_observation_id) \
       WHERE id=$1",
    )
    .bind(claim.id)
    .bind(due)
    .bind(status)
    .bind(i32::from(failures))
    .bind(replaced)
    .bind(observation_id.map(|id| id.as_bytes().to_vec()))
    .bind(admission_blocker)
    .execute(&mut *tx)
    .await
    .map_err(unavailable)?;
    if monitor.checked_at(&mut tx, at).await?.is_none() {
      return Ok(false);
    }
    tx.commit().await.map_err(unavailable)?;
    Ok(true)
  }
}

pub(crate) struct LockedPrMonitor {
  lease_until: Option<i64>,
  pub(super) max_rounds: Option<i32>,
  pub(super) ready_digest: Option<String>,
}

impl LockedPrMonitor {
  pub(super) fn held_at(&self, at: Timestamp) -> bool {
    self.lease_until.is_some_and(|until| at.unix_millis() < until)
  }

  /// Samples PostgreSQL time against the original deadline, even when the
  /// transaction has staged a renewal or cleared the lease. Check again
  /// after any other wait before making the transaction durable.
  pub(crate) async fn checked_at(
    &self,
    connection: &mut PgConnection,
    at: Timestamp,
  ) -> Result<Option<i64>, StoreError> {
    let Some(until) = self.lease_until.filter(|until| at.unix_millis() < *until) else {
      return Ok(None);
    };
    let now: i64 = sqlx::query_scalar("SELECT FLOOR(EXTRACT(EPOCH FROM clock_timestamp()) * 1000)::BIGINT")
      .fetch_one(connection)
      .await
      .map_err(unavailable)?;
    let now = now.max(at.unix_millis());
    Ok((now < until).then_some(now))
  }
}

// Keep the row available for receipt replay even when the claim no longer
// grants a lease. Only a matching fence and policy can authorize a write.
pub(super) async fn lock_pr_monitor(
  connection: &mut PgConnection,
  scope: &ManagementSecurityScope,
  claim: &PrMonitorClaim,
) -> Result<Option<LockedPrMonitor>, StoreError> {
  let monitor = sqlx::query_as::<
    _,
    (
      Json<IssueCodeReviewAssociation>,
      Option<i64>,
      Option<i32>,
      Option<String>,
    ),
  >(
    "SELECT COALESCE(m.publication,a.document) AS association, \
     CASE WHEN m.fence=$3 AND m.policy=$4 AND m.status<>'finished' THEN m.lease_until END AS lease_until, \
     m.max_rework_rounds AS max_rounds, \
     CASE WHEN m.pending_rework->>'reason'='ready' THEN m.pending_rework->>'digest' END AS ready_digest \
     FROM delivery_pr_monitors m JOIN issue_code_review_associations a \
     ON (a.project_id,a.issue_id,a.security_scope,a.id)=(m.project_id,m.issue_id,m.security_scope,m.association_id) \
     WHERE m.id=$1 AND m.security_scope=$2 AND m.head_branch=$5 FOR UPDATE OF m",
  )
  .bind(claim.id)
  .bind(scope.as_str())
  .bind(claim.fence)
  .bind(claim.policy.as_bytes().as_slice())
  .bind(claim.branch.as_str())
  .fetch_optional(connection)
  .await
  .map_err(unavailable)?;
  Ok(
    monitor
      .filter(|(association, ..)| association.0 == claim.association)
      .map(|(_, lease_until, max_rounds, ready_digest)| LockedPrMonitor {
        lease_until,
        max_rounds,
        ready_digest,
      }),
  )
}

const MAX_PR_MONITOR_BATCH: u16 = octacity_server_store::MAX_ISSUE_HISTORY_PAGE_SIZE;

fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::Issue,
  }
}
