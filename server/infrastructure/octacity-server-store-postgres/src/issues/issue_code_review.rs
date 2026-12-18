//! Optional review metadata uses the common scoped mutation transaction and existing Issue lock.
use crate::{
  PostgresStore,
  database::{number, unavailable},
  mutation::{MutationFacts, MutationIdentity, MutationKind, MutationStart, decode_outcome, encode_outcome},
};
use futures_util::TryStreamExt;
use octacity_server_domain::{EntityKind, IssueId, ProjectId, Timestamp};
use octacity_server_factory::FactoryDigest;
use octacity_server_store::*;
use sqlx::{PgConnection, types::Json};
// Shared ordering for the list and exact metadata reads. History uses append order.
macro_rules! review_rows_sql {
  ($selection:expr, $filter:expr) => {
    concat!(
      "SELECT ",
      $selection,
      " FROM issue_code_review_associations a \
       LEFT JOIN LATERAL (SELECT document FROM issue_code_review_observations \
       WHERE project_id=a.project_id AND issue_id=a.issue_id AND security_scope=a.security_scope \
         AND association_id=a.id ORDER BY observed_at DESC,preflight_feedback,sequence DESC LIMIT 1) o ON TRUE ",
      $filter
    )
  };
}

// Project only trigger categories, even when an admitted input retains remediation text.
macro_rules! rework_reasons_sql {
  ($intent:literal) => {
    concat!(
      "array_remove(ARRAY[CASE WHEN (",
      $intent,
      ")->'triggers' @> '[{\"kind\":\"human_review\"}]' THEN 'human_review' END, ",
      "CASE WHEN (",
      $intent,
      ")->'triggers' @> '[{\"kind\":\"required_check\"}]' THEN 'required_check' END],NULL)"
    )
  };
}

macro_rules! scoped_pr_history_sql {
  ($selected:expr, $joins:expr) => {
    concat!(
      "SELECT ",
      $selected,
      " FROM delivery_pr_monitors m ",
      $joins,
      " WHERE m.project_id=$1 AND m.issue_id=$2 AND m.security_scope=$3 AND m.association_id=$4 \
        AND ($5::bytea[] IS NULL OR m.repository_identity=ANY($5)) "
    )
  };
}

#[async_trait::async_trait]
impl IssueCodeReviewStore for PostgresStore {
  async fn issue_code_review_replay(
    &self,
    scope: &ManagementSecurityScope,
    intent: &AttachIssueCodeReviewIntent,
    key: &IdempotencyKey,
  ) -> Result<Option<IssueCodeReviewOutcome>, StoreError> {
    self.issue(intent.project_id, intent.issue_id, None).await?;
    let identity = MutationIdentity::new_management_replay(
      scope,
      MutationKind::AttachIssueCodeReview,
      key.to_string(),
      Timestamp::from_unix_millis(0).map_err(|_| StoreError::Unavailable)?,
      EntityKind::Issue,
      intent,
    )?;
    crate::mutation::probe(self.pool(), &identity)
      .await?
      .map(attach_replay)
      .transpose()
  }
  async fn attach_issue_code_review(
    &self,
    request: ManagementMutation<AttachIssueCodeReview>,
  ) -> Result<IssueCodeReviewOutcome, StoreError> {
    let (request, audit) = request.into_parts();
    let intent = &request.intent;
    self.issue(intent.project_id, intent.issue_id, None).await?;
    let identity = MutationIdentity::new_management(
      &audit,
      MutationKind::AttachIssueCodeReview,
      request.idempotency_key.to_string(),
      request.attached_at,
      EntityKind::Issue,
      intent,
    )?;
    let mut tx = match crate::mutation::begin(self.pool(), &identity).await? {
      MutationStart::Replay(value) => return attach_replay(value),
      MutationStart::Fresh(tx) => tx,
    };
    let issue = crate::issues::issue::lock(&mut tx, intent.project_id, intent.issue_id).await?;
    request.validate(&issue)?;
    let id = intent.selection.identity(intent.project_id, intent.issue_id);
    let existing = association(&mut tx, intent.project_id, intent.issue_id, audit.security_scope(), id).await?;
    let outcome = if let Some(association) = existing {
      if association.binding != intent.binding {
        return Err(conflict());
      }
      IssueCodeReviewOutcome {
        disposition: MutationDisposition::Replayed,
        association,
      }
    } else {
      let previous: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(sequence),0) FROM issue_code_review_associations WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3").bind(intent.project_id.as_uuid()).bind(intent.issue_id.as_uuid()).bind(audit.security_scope().as_str()).fetch_one(&mut *tx).await.map_err(unavailable)?;
      let sequence = previous.checked_add(1).ok_or(StoreError::Unavailable)?;
      let association = IssueCodeReviewAssociation {
        id,
        sequence: sequence as u64,
        project_id: intent.project_id,
        issue_id: intent.issue_id,
        selection: intent.selection.clone(),
        binding: intent.binding.clone(),
        provenance: request.provenance,
        attached_at: request.attached_at,
      };
      sqlx::query("INSERT INTO issue_code_review_associations (project_id,issue_id,security_scope,id,sequence,document,repository_identity) VALUES ($1,$2,$3,$4,$5,$6,$7)").bind(intent.project_id.as_uuid()).bind(intent.issue_id.as_uuid()).bind(audit.security_scope().as_str()).bind(id.as_bytes().as_slice()).bind(sequence).bind(Json(&association)).bind(association.selection.repository_identity().as_bytes().as_slice()).execute(&mut *tx).await.map_err(unavailable)?;
      insert_observation(
        &mut tx,
        audit.security_scope(),
        &association,
        &IssueCodeReviewObservationRecord::new(id, 1, request.observation)?,
      )
      .await?;
      IssueCodeReviewOutcome {
        disposition: MutationDisposition::Applied,
        association,
      }
    };
    // Safe reference only: original provider title/author/URLs stay out of generic audit/outbox.
    let facts = serde_json::json!({"association":outcome.association.id});
    crate::mutation::commit(
      tx,
      &identity,
      MutationFacts::management(&audit, intent.issue_id.to_string(), facts.clone(), facts),
      encode_outcome(&outcome)?,
    )
    .await?;
    Ok(outcome)
  }
  async fn issue_code_review(
    &self,
    project: ProjectId,
    issue: IssueId,
    scope: &ManagementSecurityScope,
    id: FactoryDigest,
  ) -> Result<IssueCodeReviewAssociation, StoreError> {
    self.issue(project, issue, None).await?;
    association(
      &mut *self.pool().acquire().await.map_err(unavailable)?,
      project,
      issue,
      scope,
      id,
    )
    .await?
    .ok_or(StoreError::NotFound {
      entity: EntityKind::Issue,
    })
  }
  async fn latest_issue_code_review_observation(
    &self,
    association: &IssueCodeReviewAssociation,
    scope: &ManagementSecurityScope,
  ) -> Result<Option<IssueCodeReviewObservation>, StoreError> {
    let observation: Option<Json<IssueCodeReviewObservationRecord>> = sqlx::query_scalar(review_rows_sql!(
      "o.document",
      "WHERE a.project_id=$1 AND a.issue_id=$2 AND a.security_scope=$3 AND a.id=$4"
    ))
    .bind(association.project_id.as_uuid())
    .bind(association.issue_id.as_uuid())
    .bind(scope.as_str())
    .bind(association.id.as_bytes().as_slice())
    .fetch_optional(self.pool())
    .await
    .map_err(unavailable)?
    .flatten();
    Ok(observation.map(|Json(record)| record.observation))
  }

  async fn issue_code_review_observation_replay(
    &self,
    scope: &ManagementSecurityScope,
    intent: &ObserveIssueCodeReviewIntent,
    key: &IdempotencyKey,
  ) -> Result<Option<IssueCodeReviewObservationOutcome>, StoreError> {
    self
      .issue_code_review(intent.project_id, intent.issue_id, scope, intent.association_id)
      .await?;
    let identity = MutationIdentity::new_management_replay(
      scope,
      MutationKind::ObserveIssueCodeReview,
      key.to_string(),
      Timestamp::from_unix_millis(0).map_err(|_| StoreError::Unavailable)?,
      EntityKind::Issue,
      intent,
    )?;
    crate::mutation::probe(self.pool(), &identity)
      .await?
      .map(observe_replay)
      .transpose()
  }
  async fn observe_issue_code_review(
    &self,
    request: ManagementMutation<ObserveIssueCodeReview>,
  ) -> Result<IssueCodeReviewObservationOutcome, StoreError> {
    let (request, audit) = request.into_parts();
    let intent = &request.intent;
    self
      .issue_code_review(
        intent.project_id,
        intent.issue_id,
        audit.security_scope(),
        intent.association_id,
      )
      .await?;
    let identity = MutationIdentity::new_management(
      &audit,
      MutationKind::ObserveIssueCodeReview,
      request.idempotency_key.to_string(),
      request.recorded_at,
      EntityKind::Issue,
      intent,
    )?;
    let mut tx = match crate::mutation::begin(self.pool(), &identity).await? {
      MutationStart::Replay(value) => return observe_replay(value),
      MutationStart::Fresh(tx) => tx,
    };
    crate::issues::issue::lock(&mut tx, intent.project_id, intent.issue_id).await?;
    let association = association(
      &mut tx,
      intent.project_id,
      intent.issue_id,
      audit.security_scope(),
      intent.association_id,
    )
    .await?
    .ok_or_else(conflict)?;
    request.validate(&association)?;
    let outcome = append_observation(&mut tx, audit.security_scope(), &association, request.observation).await?;
    let facts = serde_json::json!({"association":intent.association_id,"observation":outcome.observation.id});
    crate::mutation::commit(
      tx,
      &identity,
      MutationFacts::management(&audit, intent.issue_id.to_string(), facts.clone(), facts),
      encode_outcome(&outcome)?,
    )
    .await?;
    Ok(outcome)
  }
  async fn issue_code_reviews(&self, request: ReadIssueCodeReviews) -> Result<IssueCodeReviewStorePage, StoreError> {
    request.validate()?;
    self.issue(request.project_id, request.issue_id, None).await?;
    let repositories = repository_visibility(&request.visibility);
    let runs = run_visibility(&request.run_visibility);
    let maximum = sqlx::query_scalar::<_,i64>("SELECT COALESCE(MAX(sequence),0) FROM issue_code_review_associations WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND ($4::bytea[] IS NULL OR repository_identity=ANY($4))").bind(request.project_id.as_uuid()).bind(request.issue_id.as_uuid()).bind(request.scope.as_str()).bind(&repositories).fetch_one(self.pool()).await.map_err(unavailable)? as u64;
    let boundary = request.retained_boundary(maximum)?;
    let rows: Vec<(
      Json<IssueCodeReviewAssociation>,
      Option<Json<IssueCodeReviewObservationRecord>>,
      Option<Json<IssuePrMonitor>>,
    )> = sqlx::query_as(review_rows_sql!(
      concat!(
        "a.document,o.document, CASE WHEN m.id IS NOT NULL THEN jsonb_build_object(\
         'status',m.status,'origin_run_id',m.origin_run_id,'observation',mo.document->'observation', \
         'origin',origin.document,'current_run',rework.runs->0,'publication',receipt.document, \
         'runs', CASE WHEN selected_work.run_id IS NOT NULL THEN jsonb_build_array(jsonb_build_object(\
           'association',selected_work.document,'head',selected.intent->'head','reasons',",
        rework_reasons_sql!("selected.intent"),
        ")) ELSE COALESCE(rework.runs,'[]'::jsonb) END, \
         'pending',CASE WHEN m.pending_rework IS NOT NULL THEN jsonb_build_object(\
           'reason',m.pending_rework->'reason','admission_blocker',m.pending_rework->'admission_blocker','reasons',",
        rework_reasons_sql!("m.pending_rework->'intent'"),
        ") END) END"
      ),
      concat!(
        "LEFT JOIN delivery_pr_monitors m ON m.project_id=a.project_id AND m.issue_id=a.issue_id \
         AND m.security_scope=a.security_scope AND m.association_id=a.id \
         AND m.repository_identity=a.repository_identity AND m.native_pr=a.document#>>'{selection,item,item}' \
       LEFT JOIN issue_code_review_observations mo ON mo.project_id=m.project_id AND mo.issue_id=m.issue_id \
         AND mo.security_scope=m.security_scope AND mo.association_id=m.association_id AND mo.id=m.last_observation_id \
       LEFT JOIN factory_runs origin_run ON origin_run.id=m.origin_run_id AND origin_run.visible \
         AND (m.origin_run_id=$8 OR $10::uuid[] IS NULL OR m.origin_run_id=ANY($10)) \
       LEFT JOIN issue_work_associations origin ON origin.run_id=origin_run.id \
         AND origin.project_id=m.project_id AND origin.issue_id=m.issue_id \
       LEFT JOIN delivery_pr_rework_intents selected ON selected.run_id=$8 AND selected.monitor_id=m.id \
       LEFT JOIN factory_runs selected_run ON selected_run.id=selected.run_id AND selected_run.visible \
       LEFT JOIN issue_work_associations selected_work ON selected_work.run_id=selected_run.id \
         AND selected_work.project_id=m.project_id AND selected_work.issue_id=m.issue_id \
       CROSS JOIN LATERAL (SELECT CASE WHEN selected_work.run_id IS NULL THEN $9::bigint ELSE 1 END AS history_limit, \
         $10::uuid[] AS visible_run_ids, NULL::uuid AS before_history, NULL::uuid AS before_publication, \
         CASE WHEN selected_work.run_id IS NULL THEN 1 ELSE 0 END AS publication_limit) bounds \
       LEFT JOIN LATERAL (SELECT jsonb_agg(jsonb_build_object(\
           'association',recent.document,'head',recent.intent->'head','reasons',",
        rework_reasons_sql!("recent.intent"),
        ") \
           ORDER BY recent.active DESC,recent.admitted_at DESC,recent.run_id DESC) AS runs \
         FROM (",
        include_str!("issue_pr_recent_runs.sql"),
        ") recent) rework ON TRUE LEFT JOIN LATERAL (\
         SELECT selected_work.run_id,selected.publication_attempt_id WHERE selected_work.run_id IS NOT NULL \
         UNION ALL SELECT candidate.run_id,candidate.publication_attempt_id FROM LATERAL (",
        include_str!("issue_pr_publication_candidates.sql"),
        ") candidate) publication ON TRUE LEFT JOIN LATERAL (",
        include_str!("issue_pr_publication.sql"),
        ") receipt ON TRUE \
       WHERE a.project_id=$1 AND a.issue_id=$2 AND a.security_scope=$3 \
         AND ($7::bytea[] IS NULL OR a.repository_identity=ANY($7)) \
         AND ($8::uuid IS NULL OR m.origin_run_id=$8 OR selected_work.run_id IS NOT NULL) \
         AND a.sequence<=$4 AND ($5::bigint IS NULL OR a.sequence>$5) ORDER BY a.sequence LIMIT $6"
      )
    ))
    .bind(request.project_id.as_uuid())
    .bind(request.issue_id.as_uuid())
    .bind(request.scope.as_str())
    .bind(page_number(boundary)?)
    .bind(request.after.map(page_number).transpose()?)
    .bind(i64::from(request.limit) + 1)
    .bind(&repositories)
    .bind(request.run_id.map(|id| id.as_uuid()))
    .bind(i64::from(MAX_RECENT_PR_REWORK_RUNS))
    .bind(runs)
    .fetch_all(self.pool())
    .await
    .map_err(unavailable)?;
    let items = rows
      .into_iter()
      .map(|(Json(association), observation, monitor)| IssueCodeReviewRow {
        association,
        observation: observation.map(|Json(o)| o.observation),
        monitor: monitor.map(|Json(monitor)| monitor),
      })
      .collect();
    Ok(finish_page(
      items,
      boundary,
      request.limit,
      |row: &IssueCodeReviewRow| row.association.sequence,
    ))
  }
  async fn issue_pr_publication_candidates(
    &self,
    request: &ReadIssueCodeReviews,
    association: FactoryDigest,
    before: octacity_server_factory::FactoryRunId,
    limit: u16,
  ) -> Result<Vec<octacity_server_factory::FactoryRunId>, StoreError> {
    let rows: Vec<uuid::Uuid> = sqlx::query_scalar(concat!(scoped_pr_history_sql!("candidate.run_id", concat!(
      "CROSS JOIN (SELECT $6::uuid[] AS visible_run_ids,$7::uuid AS before_publication,$8::bigint AS publication_limit) bounds \
       CROSS JOIN LATERAL (", include_str!("issue_pr_publication_candidates.sql"), ") candidate"
    )), "ORDER BY candidate.published_at_millis DESC,candidate.admitted_at DESC,candidate.run_id DESC"))
    .bind(request.project_id.as_uuid())
    .bind(request.issue_id.as_uuid())
    .bind(request.scope.as_str())
    .bind(association.as_bytes().as_slice())
    .bind(repository_visibility(&request.visibility))
    .bind(run_visibility(&request.run_visibility))
    .bind(before.as_uuid())
    .bind(i64::from(limit))
    .fetch_all(self.pool()).await.map_err(unavailable)?;
    rows
      .into_iter()
      .map(|id| octacity_server_factory::FactoryRunId::from_uuid(id).map_err(|_| StoreError::Unavailable))
      .collect()
  }
  async fn issue_pr_publication(
    &self,
    request: &ReadIssueCodeReviews,
    association: FactoryDigest,
    selected: octacity_server_factory::FactoryRunId,
  ) -> Result<Option<octacity_server_store::IssuePrPublishedRun>, StoreError> {
    let row: Option<Json<octacity_server_store::IssuePrPublishedRun>> = sqlx::query_scalar(scoped_pr_history_sql!(
      "receipt.document",
      concat!(
        "JOIN delivery_pr_rework_intents publication ON publication.monitor_id=m.id AND publication.run_id=$7 \
       AND publication.run_visible AND ($6::uuid[] IS NULL OR publication.run_id=ANY($6)) \
       CROSS JOIN LATERAL (",
        include_str!("issue_pr_publication.sql"),
        ") receipt"
      )
    ))
    .bind(request.project_id.as_uuid())
    .bind(request.issue_id.as_uuid())
    .bind(request.scope.as_str())
    .bind(association.as_bytes().as_slice())
    .bind(repository_visibility(&request.visibility))
    .bind(run_visibility(&request.run_visibility))
    .bind(selected.as_uuid())
    .fetch_optional(self.pool())
    .await
    .map_err(unavailable)?;
    Ok(row.map(|Json(row)| row))
  }
  async fn issue_pr_recent_runs_before(
    &self,
    request: &ReadIssueCodeReviews,
    association: FactoryDigest,
    before: octacity_server_factory::FactoryRunId,
    limit: u16,
  ) -> Result<Vec<octacity_server_store::IssuePrReworkRun>, StoreError> {
    let rows: Vec<Json<octacity_server_store::IssuePrReworkRun>> = sqlx::query_scalar(concat!(
      scoped_pr_history_sql!(concat!("jsonb_build_object('association', recent.document, 'head',recent.intent->'head', 'reasons',",
        rework_reasons_sql!("recent.intent"), ")"),
        concat!("CROSS JOIN (SELECT $6::uuid[] AS visible_run_ids,$7::uuid AS before_history,$8::bigint AS history_limit) bounds \
          CROSS JOIN LATERAL (", include_str!("issue_pr_recent_runs.sql"), ") recent")),
      "ORDER BY recent.admitted_at DESC,recent.run_id DESC"
    ))
    .bind(request.project_id.as_uuid())
    .bind(request.issue_id.as_uuid())
    .bind(request.scope.as_str())
    .bind(association.as_bytes().as_slice())
    .bind(repository_visibility(&request.visibility))
    .bind(run_visibility(&request.run_visibility))
    .bind(before.as_uuid())
    .bind(i64::from(limit))
    .fetch_all(self.pool()).await.map_err(unavailable)?;
    Ok(rows.into_iter().map(|Json(row)| row).collect())
  }
  async fn issue_code_review_observations(
    &self,
    request: ReadIssueCodeReviews,
    id: FactoryDigest,
  ) -> Result<IssueCodeReviewStorePage<IssueCodeReviewObservationRecord>, StoreError> {
    request.validate()?;
    let selected = self
      .issue_code_review(request.project_id, request.issue_id, &request.scope, id)
      .await?;
    if !request.visibility.allows(&selected.selection.repository_identity()) {
      return Err(StoreError::NotFound {
        entity: EntityKind::Issue,
      });
    }
    let maximum = sqlx::query_scalar::<_,i64>("SELECT COALESCE(MAX(sequence),0) FROM issue_code_review_observations WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND association_id=$4").bind(request.project_id.as_uuid()).bind(request.issue_id.as_uuid()).bind(request.scope.as_str()).bind(id.as_bytes().as_slice()).fetch_one(self.pool()).await.map_err(unavailable)? as u64;
    let boundary = request.retained_boundary(maximum)?;
    let rows:Vec<Json<IssueCodeReviewObservationRecord>>=sqlx::query_scalar("SELECT document FROM issue_code_review_observations WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND association_id=$4 AND sequence<=$5 AND ($6::bigint IS NULL OR sequence>$6) ORDER BY sequence LIMIT $7").bind(request.project_id.as_uuid()).bind(request.issue_id.as_uuid()).bind(request.scope.as_str()).bind(id.as_bytes().as_slice()).bind(page_number(boundary)?).bind(request.after.map(page_number).transpose()?).bind(i64::from(request.limit)+1).fetch_all(self.pool()).await.map_err(unavailable)?;
    Ok(finish_page(
      rows.into_iter().map(|Json(row)| row).collect(),
      boundary,
      request.limit,
      |row: &IssueCodeReviewObservationRecord| row.sequence,
    ))
  }
}

fn run_visibility(visibility: &octacity_server_store::FactoryRunListVisibility) -> Option<Vec<uuid::Uuid>> {
  match visibility.view() {
    ReadVisibilityView::All => None,
    ReadVisibilityView::None => Some(Vec::new()),
    ReadVisibilityView::Restricted(ids) => Some(ids.iter().map(|id| id.as_uuid()).collect()),
  }
}
async fn association(
  connection: &mut PgConnection,
  project: ProjectId,
  issue: IssueId,
  scope: &ManagementSecurityScope,
  id: FactoryDigest,
) -> Result<Option<IssueCodeReviewAssociation>, StoreError> {
  let row:Option<Json<IssueCodeReviewAssociation>>=sqlx::query_scalar("SELECT document FROM issue_code_review_associations WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND id=$4").bind(project.as_uuid()).bind(issue.as_uuid()).bind(scope.as_str()).bind(id.as_bytes().as_slice()).fetch_optional(connection).await.map_err(unavailable)?;
  Ok(row.map(|Json(row)| row))
}
/// Appends or replays an observation while the caller holds the Issue row lock.
pub(super) async fn append_observation(
  connection: &mut PgConnection,
  scope: &ManagementSecurityScope,
  association: &IssueCodeReviewAssociation,
  observation: IssueCodeReviewObservation,
) -> Result<IssueCodeReviewObservationOutcome, StoreError> {
  let previous: i64 = sqlx::query_scalar(
    "SELECT COALESCE(MAX(sequence),0) FROM issue_code_review_observations \
     WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND association_id=$4",
  )
  .bind(association.project_id.as_uuid())
  .bind(association.issue_id.as_uuid())
  .bind(scope.as_str())
  .bind(association.id.as_bytes().as_slice())
  .fetch_one(&mut *connection)
  .await
  .map_err(unavailable)?;
  let record = IssueCodeReviewObservationRecord::new(
    association.id,
    previous.checked_add(1).ok_or(StoreError::Unavailable)? as u64,
    observation.clone(),
  )?;
  {
    let association_id = association.id.as_bytes();
    let proposed_id = record.id.as_bytes();
    let legacy_id = IssueCodeReviewObservationRecord::legacy_id(association.id, &observation)?.as_bytes();
    let mut candidates = sqlx::query_scalar::<_, Json<IssueCodeReviewObservationRecord>>(
      "SELECT document FROM issue_code_review_observations \
       WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND association_id=$4 \
         AND observed_at=$5 AND (id=$6 OR id=$7 OR $8) ORDER BY (id=$6) DESC, sequence",
    )
    .bind(association.project_id.as_uuid())
    .bind(association.issue_id.as_uuid())
    .bind(scope.as_str())
    .bind(association_id.as_slice())
    .bind(observation.observed_at.unix_millis())
    .bind(proposed_id.as_slice())
    .bind(legacy_id.as_slice())
    .bind(record.observation != observation)
    .fetch(&mut *connection);
    while let Some(Json(retained)) = candidates.try_next().await.map_err(unavailable)? {
      if retained.replays(&observation, &record)? {
        return Ok(IssueCodeReviewObservationOutcome {
          disposition: MutationDisposition::Replayed,
          observation: retained,
        });
      }
    }
  }
  insert_observation(connection, scope, association, &record).await?;
  Ok(IssueCodeReviewObservationOutcome {
    disposition: MutationDisposition::Applied,
    observation: record,
  })
}

/// Retains the earlier feedback for history while resolving a same-time
/// conflict with a replayed final observation.
pub(super) async fn mark_preflight_feedback(
  connection: &mut PgConnection,
  scope: &ManagementSecurityScope,
  association: &IssueCodeReviewAssociation,
  record: FactoryDigest,
) -> Result<(), StoreError> {
  sqlx::query(
    "UPDATE issue_code_review_observations SET preflight_feedback=TRUE \
    WHERE project_id=$1 AND issue_id=$2 AND security_scope=$3 AND association_id=$4 AND id=$5",
  )
  .bind(association.project_id.as_uuid())
  .bind(association.issue_id.as_uuid())
  .bind(scope.as_str())
  .bind(association.id.as_bytes().as_slice())
  .bind(record.as_bytes().as_slice())
  .execute(connection)
  .await
  .map_err(unavailable)?;
  Ok(())
}

async fn insert_observation(
  connection: &mut PgConnection,
  scope: &ManagementSecurityScope,
  association: &IssueCodeReviewAssociation,
  record: &IssueCodeReviewObservationRecord,
) -> Result<(), StoreError> {
  sqlx::query("INSERT INTO issue_code_review_observations (project_id,issue_id,security_scope,association_id,id,sequence,observed_at,document) VALUES ($1,$2,$3,$4,$5,$6,$7,$8)").bind(association.project_id.as_uuid()).bind(association.issue_id.as_uuid()).bind(scope.as_str()).bind(association.id.as_bytes().as_slice()).bind(record.id.as_bytes().as_slice()).bind(page_number(record.sequence)?).bind(record.observation.observed_at.unix_millis()).bind(Json(record)).execute(connection).await.map_err(unavailable)?;
  Ok(())
}
fn attach_replay(value: serde_json::Value) -> Result<IssueCodeReviewOutcome, StoreError> {
  let mut outcome: IssueCodeReviewOutcome = decode_outcome(value)?;
  outcome.disposition = MutationDisposition::Replayed;
  Ok(outcome)
}
fn observe_replay(value: serde_json::Value) -> Result<IssueCodeReviewObservationOutcome, StoreError> {
  let mut outcome: IssueCodeReviewObservationOutcome = decode_outcome(value)?;
  outcome.disposition = MutationDisposition::Replayed;
  Ok(outcome)
}
fn conflict() -> StoreError {
  StoreError::Conflict {
    entity: EntityKind::Issue,
  }
}
fn page_number(value: u64) -> Result<i64, StoreError> {
  number(value, StoreOperation::AttachIssueCodeReview)
}
fn finish_page<T>(
  mut items: Vec<T>,
  boundary: u64,
  limit: u16,
  sequence: impl Fn(&T) -> u64,
) -> IssueCodeReviewStorePage<T> {
  let more = items.len() > usize::from(limit);
  items.truncate(usize::from(limit));
  let next = more.then(|| sequence(items.last().unwrap()));
  IssueCodeReviewStorePage { items, boundary, next }
}

fn repository_visibility(visibility: &IssueCodeReviewRepositoryVisibility) -> Option<Vec<Vec<u8>>> {
  match visibility.view() {
    ReadVisibilityView::All => None,
    ReadVisibilityView::None => Some(vec![]),
    ReadVisibilityView::Restricted(ids) => Some(ids.iter().map(|id| id.as_bytes().to_vec()).collect()),
  }
}
