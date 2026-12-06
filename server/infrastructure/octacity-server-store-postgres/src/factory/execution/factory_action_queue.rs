//! Current source/visibility join; collection counts and pages share one observation.
use super::factory_action_projection::{ACTION_PROJECTION_FORMAT, decode_action};
use crate::{PostgresStore, database::unavailable, read_visibility::sql_read_visibility};
use octacity_server_domain::EntityKind;
use octacity_server_store::{
  FactoryActionProjectionCoverage, FactoryActionQueueItem, FactoryActionQueuePage, FactoryActionQueueStore,
  ReadFactoryActionQueue, StoreError,
};
use sqlx::{Row, types::Json};

#[async_trait::async_trait]
impl FactoryActionQueueStore for PostgresStore {
  async fn read_factory_action_queue(
    &self,
    request: ReadFactoryActionQueue,
  ) -> Result<FactoryActionQueuePage, StoreError> {
    request.validate()?;
    if let Some(issue) = request.issue_id {
      if !request.issues.allows(&issue) {
        return Err(StoreError::NotFound {
          entity: EntityKind::Issue,
        });
      }
      let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM issues WHERE project_id=$1 AND id=$2)")
        .bind(request.project_id.map(|id| id.as_uuid()))
        .bind(issue.as_uuid())
        .fetch_one(self.pool())
        .await
        .map_err(unavailable)?;
      if !exists {
        return Err(StoreError::NotFound {
          entity: EntityKind::Issue,
        });
      }
    }
    let runs = sql_read_visibility(request.runs.view(), |id| id.as_uuid());
    let issues = sql_read_visibility(request.issues.view(), |id| id.as_uuid());
    let projects = sql_read_visibility(request.projects.view(), |id| id.as_uuid());
    let rows = sqlx::query(include_str!("factory_action_queue.sql"))
      .bind(ACTION_PROJECTION_FORMAT)
      .bind(request.observed_at.unix_millis())
      .bind(request.project_id.map(|id| id.as_uuid()))
      .bind(request.issue_id.map(|id| id.as_uuid()))
      .bind(runs.all)
      .bind(runs.identities)
      .bind(projects.all)
      .bind(projects.identities)
      .bind(issues.all)
      .bind(issues.identities)
      .bind(request.after.map(|p| p.run_id.as_uuid()))
      .bind(request.after.map(|p| p.node_attempt_id.as_uuid()))
      .bind(i64::from(request.limit) + 1)
      .fetch_all(self.pool())
      .await
      .map_err(unavailable)?;
    // The statistics row is present even when the requested page is empty.
    let stats = rows.first().ok_or(StoreError::Unavailable)?;
    let complete: bool = stats.try_get("complete").map_err(unavailable)?;
    let total: i64 = stats.try_get("total").map_err(unavailable)?;
    let mut items = Vec::new();
    for row in rows {
      let Some(run) = row.try_get::<Option<uuid::Uuid>, _>("run_id").map_err(unavailable)? else {
        continue;
      };
      let action = decode_action(&row)?;
      let association: Option<Json<octacity_server_store::IssueWorkAssociation>> =
        row.try_get("association").map_err(unavailable)?;
      let item = FactoryActionQueueItem {
        project_id: octacity_server_domain::ProjectId::from_uuid(row.try_get("project_id").map_err(unavailable)?)
          .map_err(|_| StoreError::Unavailable)?,
        association: association.map(|a| a.0),
        action,
      };
      let attempt: uuid::Uuid = row.try_get("node_attempt_id").map_err(unavailable)?;
      if item.action.run_id.as_uuid() != run || item.action.node_attempt_id.as_uuid() != attempt {
        return Err(StoreError::Unavailable);
      }
      items.push(item);
    }
    let has_more = items.len() > usize::from(request.limit);
    items.truncate(usize::from(request.limit));
    let next = has_more.then(|| items.last().expect("positive bounded page").position());
    Ok(FactoryActionQueuePage {
      total: u64::try_from(total).map_err(|_| StoreError::Unavailable)?,
      coverage: if complete {
        FactoryActionProjectionCoverage::Complete
      } else {
        FactoryActionProjectionCoverage::Incomplete
      },
      items,
      next,
    })
  }
}
