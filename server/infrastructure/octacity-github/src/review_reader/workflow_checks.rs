//! Bounded Actions job pages for a suite under the installed repository grant.
use super::{
  ApiSettings, Credential, Page, PaginationMode, ReviewRead, WorkApiFailure, api, native_id, page_cursor, review_head,
  review_number, text,
};
use octacity_work_source_protocol::{FailureClass, review};
use serde_json::Value;
use std::num::{NonZeroU32, NonZeroU64};

pub(crate) async fn workflow_jobs(
  settings: &ApiSettings,
  owner: &str,
  name: &str,
  credential: &Credential,
  intent: &review::WorkflowJobsIntent,
) -> Result<review::WorkflowJobsPage, WorkApiFailure> {
  let read = &intent.read;
  let suite = review_number(&intent.suite_id)?;
  let number = review_number(&read.item_id)?;
  let head = review_head(read)?;
  let (page, context) = page_cursor(read, head, Some(&format!("workflow-jobs/{suite}")))?;
  let connection = ReviewRead::connect(settings, owner, name, credential, read).await?;
  let pull = connection.current_head(number, head).await?;
  let run = suite_run(&connection, head, pull, &intent.suite_id).await?;
  let (total_count, items, next) = if let Some(run) = &run {
    jobs_page(&connection, head, run.id, page).await?
  } else {
    if read.cursor.is_some() {
      return Err(FailureClass::Conflict.into());
    }
    (0, Vec::new(), None)
  };
  if connection.current_head(number, head).await? != pull {
    return Err(FailureClass::Conflict.into());
  }
  Ok(review::WorkflowJobsPage {
    subject: read.subject(),
    head: head.to_owned(),
    suite_id: intent.suite_id.clone(),
    run,
    items,
    coverage: review::CheckCoverage {
      page: NonZeroU32::new(page.number).ok_or(FailureClass::InvalidRequest)?,
      total_count,
    },
    next_cursor: crate::issue_pagination::continuation(next, context)?,
  })
}

async fn suite_run(
  connection: &ReviewRead<'_>,
  head: &str,
  pull: u64,
  suite: &str,
) -> Result<Option<review::CheckWorkflowRun>, WorkApiFailure> {
  let mut url = connection.url(&["actions", "runs"])?;
  url
    .query_pairs_mut()
    .append_pair("head_sha", head)
    .append_pair("check_suite_id", suite);
  let (value, next) = connection.page(url, Page::first(PaginationMode::Strict), 1).await?;
  let (total, runs) = records(&value, "workflow_runs")?;
  if total != 1 || next.is_some() {
    return Ok(None);
  }
  let [run] = runs else {
    return Err(FailureClass::ProtocolFault.into());
  };
  if native_id(run.get("check_suite_id")).is_none_or(|id| id.to_string() != suite)
    || run.get("head_sha").and_then(Value::as_str) != Some(head)
    || !connection.is_repository(run.pointer("/repository/id"))
    || !connection.is_repository(run.pointer("/head_repository/id"))
  {
    return Ok(None);
  }
  let (Some(id), Some(workflow_id), Some(event), Some(number)) = (
    nonzero(run.get("id")),
    native_id(run.get("workflow_id")),
    text(run.get("event")),
    nonzero(run.get("run_number")),
  ) else {
    return Ok(None);
  };
  Ok(Some(review::CheckWorkflowRun {
    id,
    workflow_id: workflow_id.to_string(),
    event,
    review: association(run, pull),
    number,
  }))
}

fn association(run: &Value, pull: u64) -> review::WorkflowReview {
  use review::WorkflowReview::{Current, Other, Unknown};
  let Some(reviews) = run
    .get("pull_requests")
    .and_then(Value::as_array)
    .filter(|reviews| !reviews.is_empty())
  else {
    return Unknown;
  };
  let ids = || reviews.iter().map(|review| native_id(review.get("id")));
  if ids().any(|id| id == Some(pull)) {
    Current
  } else if ids().all(|id| id.is_some()) {
    Other
  } else {
    Unknown
  }
}

async fn jobs_page(
  connection: &ReviewRead<'_>,
  head: &str,
  run: NonZeroU64,
  page: Page,
) -> Result<(u64, Vec<review::WorkflowJob>, Option<Page>), WorkApiFailure> {
  let mut url = connection.url(&["actions", "runs", &run.to_string(), "jobs"])?;
  url.query_pairs_mut().append_pair("filter", "all");
  let (value, next) = connection.page(url, page, connection.intent.max_items).await?;
  let (total, jobs) = records(&value, "jobs")?;
  if jobs.len() > usize::from(connection.intent.max_items) {
    return Err(FailureClass::ProtocolFault.into());
  }
  let items = jobs
    .iter()
    .map(|job| {
      let id = nonzero(job.get("id")).ok_or(FailureClass::ProtocolFault)?;
      if native_id(job.get("run_id")) != Some(run.get()) || job.get("head_sha").and_then(Value::as_str) != Some(head) {
        return Err(FailureClass::Conflict);
      }
      Ok(review::WorkflowJob {
        id,
        check: job_check(connection, job),
      })
    })
    .collect::<Result<Vec<_>, _>>()?;
  Ok((total, items, next))
}

fn job_check(connection: &ReviewRead<'_>, job: &Value) -> Option<review::WorkflowJobCheck> {
  let link = url::Url::parse(job.get("check_run_url")?.as_str()?).ok()?;
  let id = link.path_segments()?.next_back()?;
  review_number(id).ok()?;
  let expected = connection.url(&["check-runs", id]).ok()?;
  if !api::same_api_origin(&expected, &link)
    || link.query().is_some()
    || !connection.matches_repository_path(expected.path(), link.path())
  {
    return None;
  }
  let attempt = native_id(job.get("run_attempt"))
    .and_then(|attempt| u32::try_from(attempt).ok())
    .and_then(NonZeroU32::new);
  Some(review::WorkflowJobCheck {
    id: id.into(),
    name: text(job.get("name"))?,
    attempt,
  })
}

fn nonzero(value: Option<&Value>) -> Option<NonZeroU64> {
  value?.as_u64().and_then(NonZeroU64::new)
}

fn records<'a>(value: &'a Value, key: &str) -> Result<(u64, &'a [Value]), FailureClass> {
  let count = value
    .get("total_count")
    .and_then(Value::as_u64)
    .ok_or(FailureClass::ProtocolFault)?;
  let records = value
    .get(key)
    .and_then(Value::as_array)
    .ok_or(FailureClass::ProtocolFault)?;
  Ok((count, records))
}
