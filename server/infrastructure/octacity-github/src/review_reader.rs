//! Read-only PR and check observations. Only normalized facts and bounded review findings cross the adapter boundary.
use crate::{
  api,
  config::{ApiSettings, Credential},
  issue_pagination::{Page, PaginationMode},
  work_api::{WorkApiFailure, read},
};
use octacity_work_source_protocol::{FailureClass, review};
use serde_json::Value;
use std::{collections::BTreeSet, num::NonZeroU32};

mod feedback;
mod workflow_checks;
pub(crate) use feedback::reviews;
pub(crate) use workflow_checks::workflow_jobs;

pub(crate) async fn observe(
  settings: &ApiSettings,
  owner: &str,
  name: &str,
  credential: &Credential,
  intent: &review::Intent,
) -> Result<review::Observation, WorkApiFailure> {
  let number = review_number(&intent.item_id)?;
  let connection = ReviewRead::connect(settings, owner, name, credential, intent).await?;
  let (_, value) = connection.pull(number).await?;
  Ok(review::Observation {
    subject: intent.subject(),
    facts: review::Facts {
      title: text(value.get("title")),
      number: Some(number.to_string()),
      url: navigation(value.get("html_url")),
      author: text(value.pointer("/user/login")),
      state: match (
        value.get("state").and_then(Value::as_str),
        value.get("merged").and_then(Value::as_bool),
      ) {
        (Some("closed"), Some(true)) => Some(review::State::Merged),
        (Some("closed"), Some(false)) => Some(review::State::Closed),
        (Some("open"), _) => Some(review::State::Open),
        _ => None,
      },
      draft: value.get("draft").and_then(Value::as_bool),
      head: revision(value.pointer("/head/sha")),
      base: revision(value.pointer("/base/sha")),
      changed_files: value.get("changed_files").and_then(Value::as_u64),
      additions: value.get("additions").and_then(Value::as_u64),
      deletions: value.get("deletions").and_then(Value::as_u64),
      review: None,
      checks: None,
    },
  })
}

struct ReviewRead<'a> {
  client: octocrab::Octocrab,
  repository: url::Url,
  settings: &'a ApiSettings,
  intent: &'a review::Intent,
}

impl<'a> ReviewRead<'a> {
  async fn connect(
    settings: &'a ApiSettings,
    owner: &str,
    name: &str,
    credential: &Credential,
    intent: &'a review::Intent,
  ) -> Result<Self, WorkApiFailure> {
    let client = api::client(
      &settings.base,
      &settings.version,
      &settings.root_certificates,
      credential,
    )
    .map_err(|_| FailureClass::Permanent)?;
    let repository = crate::work_api::repository(&client, settings, owner, name, &intent.resource.resource_id).await?;
    Ok(Self {
      client,
      repository,
      settings,
      intent,
    })
  }

  fn url(&self, path: &[&str]) -> Result<url::Url, FailureClass> {
    let mut url = self.repository.clone();
    url
      .path_segments_mut()
      .map_err(|_| FailureClass::Permanent)?
      .extend(path);
    Ok(url)
  }

  async fn pull(&self, number: u64) -> Result<(u64, Value), WorkApiFailure> {
    let url = self.url(&["pulls", &number.to_string()])?;
    let (value, _) = read(&self.client, &url, &self.settings.version).await?;
    let id = native_id(value.get("id")).ok_or(FailureClass::Conflict)?;
    if value.get("number").and_then(Value::as_u64) != Some(number)
      || !self.is_repository(value.pointer("/base/repo/id"))
    {
      return Err(FailureClass::Conflict.into());
    }
    Ok((id, value))
  }

  async fn current_head(&self, number: u64, head: &str) -> Result<u64, WorkApiFailure> {
    let (id, value) = self.pull(number).await?;
    if value.pointer("/head/sha").and_then(Value::as_str) != Some(head)
      || !self.is_repository(value.pointer("/head/repo/id"))
      || value.get("state").and_then(Value::as_str) != Some("open")
      || value.get("merged").and_then(Value::as_bool) != Some(false)
    {
      return Err(FailureClass::Conflict.into());
    }
    Ok(id)
  }

  fn is_repository(&self, value: Option<&Value>) -> bool {
    native_id(value).is_some_and(|id| id.to_string() == self.intent.resource.resource_id)
  }

  fn matches_repository_path(&self, expected: &str, actual: &str) -> bool {
    let repository = self.repository.path();
    let Some(suffix) = expected
      .strip_prefix(repository)
      .filter(|suffix| suffix.starts_with('/'))
    else {
      return false;
    };
    let Some(actual_repository) = actual.strip_suffix(suffix) else {
      return false;
    };
    let base = self.settings.base.path().trim_end_matches('/');
    let id_prefix = format!("{base}/repositories/");
    if let Some(id) = actual_repository.strip_prefix(&id_prefix) {
      return id == self.intent.resource.resource_id;
    }
    // GitHub treats owner and repository names as case-insensitive.
    let slug_prefix = format!("{base}/repos/");
    actual_repository
      .strip_prefix(&slug_prefix)
      .zip(repository.strip_prefix(&slug_prefix))
      .is_some_and(|(actual, expected)| actual.eq_ignore_ascii_case(expected))
  }

  async fn page(&self, mut url: url::Url, page: Page, per_page: u16) -> Result<(Value, Option<Page>), WorkApiFailure> {
    url
      .query_pairs_mut()
      .append_pair("per_page", &per_page.to_string())
      .append_pair("page", &page.number.to_string());
    let (value, headers) = read(&self.client, &url, &self.settings.version).await?;
    let next = crate::issue_pagination::next_page(&headers, &url, page, |path| {
      path == url.path() || (page.is_strict() && self.matches_repository_path(url.path(), path))
    })?;
    Ok((value, next))
  }
}

fn native_id(value: Option<&Value>) -> Option<u64> {
  value.and_then(Value::as_u64).filter(|id| *id > 0)
}

fn timestamp_micros(value: Option<&Value>) -> Result<Option<u64>, FailureClass> {
  match value {
    None | Some(Value::Null) => Ok(None),
    Some(value) => value
      .as_str()
      .and_then(|value| chrono::DateTime::parse_from_rfc3339(value).ok())
      .and_then(|value| u64::try_from(value.timestamp_micros()).ok())
      .map(Some)
      .ok_or(FailureClass::ProtocolFault),
  }
}
fn text(value: Option<&Value>) -> Option<String> {
  value
    .and_then(Value::as_str)
    .filter(|value| {
      !value.is_empty()
        && value.len() <= octacity_work_source_protocol::MAX_FIELD_BYTES
        && !value.chars().any(char::is_control)
    })
    .map(str::to_owned)
}
fn revision(value: Option<&Value>) -> Option<String> {
  text(value).filter(|value| api::object_id(value))
}
fn navigation(value: Option<&Value>) -> Option<String> {
  let value = text(value)?;
  let url = url::Url::parse(&value).ok()?;
  (url.scheme() == "https"
    && url.host_str().is_some()
    && url.username().is_empty()
    && url.password().is_none()
    && url.query().is_none()
    && url.fragment().is_none())
  .then_some(value)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheckScope {
  Display,
  ExactHead,
  Workflow,
}

impl CheckScope {
  pub(crate) fn for_request(request: &review::Request) -> Self {
    if matches!(request.command, review::Command::WorkflowChecks(_)) {
      Self::Workflow
    } else if request.protocol_version == review::HEAD_SCOPED_PROTOCOL_VERSION {
      Self::ExactHead
    } else {
      Self::Display
    }
  }

  fn cursor_operation(self) -> Option<&'static str> {
    match self {
      Self::Display => None,
      Self::ExactHead => Some("head-checks"),
      Self::Workflow => Some("workflow-checks"),
    }
  }
}

pub(crate) async fn checks(
  settings: &ApiSettings,
  owner: &str,
  name: &str,
  credential: &Credential,
  intent: &review::Intent,
  scope: CheckScope,
) -> Result<review::CheckPage, WorkApiFailure> {
  let number = review_number(&intent.item_id)?;
  let head = review_head(intent)?;
  let (page, context) = page_cursor(intent, head, scope.cursor_operation())?;
  let head_scoped = scope != CheckScope::Display;
  let connection = ReviewRead::connect(settings, owner, name, credential, intent).await?;
  let mut url = connection.url(&["commits", head, "check-runs"])?;
  let pull = if head_scoped {
    url.query_pairs_mut().append_pair("filter", "all");
    Some(connection.current_head(number, head).await?)
  } else {
    None
  };
  let (value, next) = connection.page(url, page, intent.max_items).await?;
  let runs = value
    .get("check_runs")
    .and_then(Value::as_array)
    .filter(|runs| runs.len() <= usize::from(intent.max_items))
    .ok_or(FailureClass::ProtocolFault)?;
  let coverage = if head_scoped {
    Some(review::CheckCoverage {
      page: NonZeroU32::new(page.number).ok_or(FailureClass::InvalidRequest)?,
      total_count: value
        .get("total_count")
        .and_then(Value::as_u64)
        .ok_or(FailureClass::ProtocolFault)?,
    })
  } else {
    None
  };
  let mut items = Vec::new();
  for run in runs {
    if run.get("head_sha").and_then(Value::as_str) != Some(head) {
      return Err(FailureClass::Conflict.into());
    }
    let id = native_id(run.get("id")).ok_or(FailureClass::ProtocolFault)?.to_string();
    let name = text(run.get("name")).ok_or(FailureClass::ProtocolFault)?;
    let state = match run.get("status").and_then(Value::as_str) {
      Some("queued" | "waiting" | "pending" | "requested") => review::CheckState::Pending,
      Some("in_progress") => review::CheckState::Running,
      Some("completed") => review::CheckState::Completed,
      _ => review::CheckState::Unknown,
    };
    let conclusion = if state == review::CheckState::Completed {
      match run.get("conclusion").and_then(Value::as_str) {
        Some("success") => Some(review::Conclusion::Success),
        Some("failure") => Some(review::Conclusion::Failure),
        Some("cancelled") => Some(review::Conclusion::Cancelled),
        Some("skipped") => Some(review::Conclusion::Skipped),
        Some("neutral") => Some(review::Conclusion::Neutral),
        Some("timed_out") => Some(review::Conclusion::TimedOut),
        Some("action_required") => Some(review::Conclusion::ActionRequired),
        Some("stale") => Some(review::Conclusion::Stale),
        _ => None,
      }
    } else {
      None
    };
    items.push(review::Check {
      id,
      name,
      producer: text(run.pointer("/app/slug")),
      producer_id: head_scoped
        .then(|| native_id(run.pointer("/app/id")))
        .flatten()
        .map(|id| id.to_string()),
      attempt: if head_scoped {
        let times = (
          timestamp_micros(run.get("started_at"))?,
          timestamp_micros(run.get("completed_at"))?,
        );
        // GitHub can report reversed times for a skipped job.
        let (started_at_micros, completed_at_micros) = match times {
          (Some(started), Some(completed)) if completed < started => (None, None),
          _ => times,
        };
        Some(review::CheckAttempt {
          suite_id: native_id(run.pointer("/check_suite/id")).map(|id| id.to_string()),
          started_at_micros,
          completed_at_micros,
        })
      } else {
        None
      },
      state,
      conclusion,
      url: navigation(run.get("html_url")),
    });
  }
  if let (Some(pull), Some(coverage)) = (pull, &coverage) {
    verify_uncapped_check_suites(&connection, head, coverage.total_count, &items).await?;
    if connection.current_head(number, head).await? != pull {
      return Err(FailureClass::Conflict.into());
    }
  }
  Ok(review::CheckPage {
    subject: intent.subject(),
    head: head.to_owned(),
    items,
    coverage,
    next_cursor: crate::issue_pagination::continuation(next, context)?,
  })
}

async fn verify_uncapped_check_suites(
  connection: &ReviewRead<'_>,
  head: &str,
  check_count: u64,
  items: &[review::Check],
) -> Result<(), WorkApiFailure> {
  // GitHub caps commit check-run results to this many suites even with filter=all.
  // https://docs.github.com/en/rest/checks/runs#list-check-runs-for-a-git-reference
  const MAX_COMMIT_CHECK_SUITES: u64 = 1000;
  let url = connection.url(&["commits", head, "check-suites"])?;
  let (value, next) = connection.page(url, Page::first(PaginationMode::Strict), 1).await?;
  let total = value
    .get("total_count")
    .and_then(Value::as_u64)
    .ok_or(FailureClass::ProtocolFault)?;
  let suites = value
    .get("check_suites")
    .and_then(Value::as_array)
    .filter(|items| items.len() == usize::from(total > 0))
    .ok_or(FailureClass::ProtocolFault)?;
  let sampled_suite = if let Some(suite) = suites.first() {
    if suite.get("head_sha").and_then(Value::as_str) != Some(head) {
      return Err(FailureClass::Conflict.into());
    }
    Some(
      native_id(suite.get("id"))
        .ok_or(FailureClass::ProtocolFault)?
        .to_string(),
    )
  } else {
    None
  };
  if total > MAX_COMMIT_CHECK_SUITES {
    return Err(FailureClass::Unsupported.into());
  }
  // The probe samples one suite per page, so a known last page equals the suite count.
  if (total > 1) != next.is_some() || next.and_then(Page::last).is_some_and(|last| u64::from(last) != total) {
    return Err(FailureClass::ProtocolFault.into());
  }
  let known_suites: BTreeSet<_> = items
    .iter()
    .filter_map(|check| check.attempt.as_ref()?.suite_id.as_deref())
    .chain(sampled_suite.as_deref())
    .collect();
  if (total == 0 && check_count > 0) || known_suites.len() as u64 > total {
    return Err(FailureClass::ProtocolFault.into());
  }
  Ok(())
}

fn page_cursor(intent: &review::Intent, head: &str, operation: Option<&str>) -> Result<(Page, String), FailureClass> {
  let mut context = serde_json::to_vec(&(
    &intent.read_id,
    &intent.configuration_digest,
    &intent.resource.resource_id,
    &intent.resource.resource_locator,
    &intent.item_id,
    head,
    intent.max_items,
    intent.max_page_bytes,
  ))
  .map_err(|_| FailureClass::InvalidRequest)?;
  let mode = if let Some(operation) = operation {
    context.extend_from_slice(operation.as_bytes());
    PaginationMode::Strict
  } else {
    PaginationMode::Legacy
  };
  crate::issue_pagination::current_for(intent.cursor.as_deref(), &context, mode)
}

fn review_number(value: &str) -> Result<u64, FailureClass> {
  value
    .parse::<u64>()
    .ok()
    .filter(|number| *number > 0 && number.to_string() == value)
    .ok_or(FailureClass::InvalidRequest)
}

fn review_head(intent: &review::Intent) -> Result<&str, FailureClass> {
  intent
    .head
    .as_deref()
    .filter(|head| api::object_id(head))
    .ok_or(FailureClass::InvalidRequest)
}
