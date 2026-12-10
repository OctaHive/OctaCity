//! Submitted review decisions and bounded findings under current repository authority.
use super::{
  ApiSettings, Credential, Page, PaginationMode, ReviewRead, WorkApiFailure, native_id, page_cursor, read, review_head,
  review_number, text, timestamp_micros,
};
use octacity_work_source_protocol::{FailureClass, review};
use serde_json::Value;
use std::{
  collections::{BTreeMap, BTreeSet},
  num::NonZeroU64,
};

pub(crate) async fn reviews(
  settings: &ApiSettings,
  owner: &str,
  name: &str,
  credential: &Credential,
  intent: &review::Intent,
) -> Result<review::ReviewPage, WorkApiFailure> {
  let number = review_number(&intent.item_id)?;
  let head = review_head(intent)?;
  let (page, context) = page_cursor(intent, head, Some("reviews"))?;
  let connection = ReviewRead::connect(settings, owner, name, credential, intent).await?;
  let pull = connection.current_head(number, head).await?;
  let pull_url = connection.url(&["pulls", &intent.item_id])?;
  let url = connection.url(&["pulls", &intent.item_id, "reviews"])?;
  let (value, next) = connection.page(url, page, intent.max_items).await?;
  let records = records(&value, intent.max_items, next.is_some())?;
  let mut ids = BTreeSet::new();
  let mut permissions = BTreeMap::new();
  let mut items = Vec::new();
  let mut remaining = usize::from(review::MAX_REVIEW_FINDINGS);
  for record in records {
    let id = native_id(record.get("id")).ok_or(FailureClass::ProtocolFault)?;
    if !ids.insert(id) {
      return Err(FailureClass::ProtocolFault.into());
    }
    if !matches_pull(&connection, &pull_url, record) {
      return Err(FailureClass::Conflict.into());
    }
    let state = match record.get("state").and_then(Value::as_str) {
      Some("CHANGES_REQUESTED") => review::ReviewState::ChangesRequested,
      Some("APPROVED") => review::ReviewState::Approved,
      Some("DISMISSED") => review::ReviewState::Dismissed,
      Some("PENDING" | "COMMENTED") => continue,
      _ => return Err(FailureClass::ProtocolFault.into()),
    };
    let revision = record
      .get("commit_id")
      .and_then(Value::as_str)
      .filter(|value| super::api::object_id(value))
      .ok_or(FailureClass::ProtocolFault)?;
    if revision != head {
      continue;
    }
    let Some(reviewer) = human_account(record.get("user"))? else {
      continue;
    };
    let submitted_at_micros = timestamp_micros(record.get("submitted_at"))?.ok_or(FailureClass::ProtocolFault)?;
    let login = record
      .pointer("/user/login")
      .and_then(Value::as_str)
      .filter(|value| {
        !value.is_empty()
          && value.len() <= octacity_work_source_protocol::MAX_FIELD_BYTES
          && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
      })
      .ok_or(FailureClass::ProtocolFault)?;
    let permission = match permissions.entry(reviewer) {
      std::collections::btree_map::Entry::Occupied(entry) => *entry.get(),
      std::collections::btree_map::Entry::Vacant(entry) => {
        *entry.insert(permission(&connection, login, reviewer).await?)
      }
    };
    let Some(permission) = permission else { continue };
    let (body, findings) = if state == review::ReviewState::ChangesRequested {
      (
        body(record.get("body"))?,
        inline_findings(&connection, &pull_url, id, reviewer, head, &mut remaining).await?,
      )
    } else {
      (None, Vec::new())
    };
    items.push(review::HumanReview {
      id: id.to_string(),
      reviewer_id: reviewer.to_string(),
      permission,
      state,
      submitted_at_micros,
      body,
      findings,
    });
  }
  if connection.current_head(number, head).await? != pull {
    return Err(FailureClass::Conflict.into());
  }
  Ok(review::ReviewPage {
    subject: intent.subject(),
    head: head.to_owned(),
    items,
    next_cursor: crate::issue_pagination::continuation(next, context)?,
  })
}

fn human_account(user: Option<&Value>) -> Result<Option<u64>, FailureClass> {
  let user = user.ok_or(FailureClass::ProtocolFault)?;
  if user.is_null() {
    return Ok(None);
  }
  match user.get("type").and_then(Value::as_str) {
    Some("User") => native_id(user.get("id")).map(Some).ok_or(FailureClass::ProtocolFault),
    Some("Bot" | "Organization") => Ok(None),
    _ => Err(FailureClass::ProtocolFault),
  }
}

fn matches_pull(connection: &ReviewRead<'_>, expected: &url::Url, record: &Value) -> bool {
  record
    .get("pull_request_url")
    .and_then(Value::as_str)
    .and_then(|url| url::Url::parse(url).ok())
    .is_some_and(|url| {
      super::api::same_api_origin(expected, &url)
        && url.query().is_none()
        && connection.matches_repository_path(expected.path(), url.path())
    })
}

fn records(value: &Value, page_items: u16, has_next: bool) -> Result<&[Value], FailureClass> {
  let limit = usize::from(page_items);
  value
    .as_array()
    .map(Vec::as_slice)
    .filter(|records| records.len() <= limit && (!has_next || records.len() == limit))
    .ok_or(FailureClass::ProtocolFault)
}

async fn inline_findings(
  connection: &ReviewRead<'_>,
  pull_url: &url::Url,
  review_id: u64,
  reviewer: u64,
  head: &str,
  remaining: &mut usize,
) -> Result<Vec<review::ReviewFinding>, WorkApiFailure> {
  let url = connection.url(&[
    "pulls",
    &connection.intent.item_id,
    "reviews",
    &review_id.to_string(),
    "comments",
  ])?;
  let limit = review::MAX_REVIEW_FINDINGS;
  let (value, next) = connection.page(url, Page::first(PaginationMode::Strict), limit).await?;
  // Another page would exceed the inline comment budget for the entire response.
  if next.is_some() {
    return Err(FailureClass::ProtocolFault.into());
  }
  let comments = records(&value, limit, false)?;
  *remaining = remaining
    .checked_sub(comments.len())
    .ok_or(FailureClass::ProtocolFault)?;
  let mut findings = Vec::new();
  let mut ids = BTreeSet::new();
  for comment in comments {
    let id = native_id(comment.get("id")).ok_or(FailureClass::ProtocolFault)?;
    if !ids.insert(id) {
      return Err(FailureClass::ProtocolFault.into());
    }
    if comment.get("in_reply_to_id").is_some_and(|reply| !reply.is_null()) {
      continue;
    }
    if native_id(comment.get("pull_request_review_id")) != Some(review_id)
      || !matches_pull(connection, pull_url, comment)
    {
      return Err(FailureClass::Conflict.into());
    }
    if human_account(comment.get("user"))? != Some(reviewer) {
      continue;
    }
    let original = comment
      .get("original_commit_id")
      .and_then(Value::as_str)
      .filter(|value| super::api::object_id(value))
      .ok_or(FailureClass::ProtocolFault)?;
    let commit = comment
      .get("commit_id")
      .and_then(Value::as_str)
      .filter(|value| super::api::object_id(value))
      .ok_or(FailureClass::ProtocolFault)?;
    if original != head || commit != head {
      continue;
    }
    findings.push(finding(comment, id)?);
  }
  Ok(findings)
}

fn finding(comment: &Value, id: u64) -> Result<review::ReviewFinding, FailureClass> {
  let line = match comment.get("line") {
    None | Some(Value::Null) => None,
    Some(value) => Some(
      value
        .as_u64()
        .and_then(NonZeroU64::new)
        .ok_or(FailureClass::ProtocolFault)?,
    ),
  };
  let side = match (line, comment.get("side")) {
    (None, _) | (_, None | Some(Value::Null)) => None,
    (_, Some(value)) => match value.as_str() {
      Some("LEFT") => Some(review::ReviewSide::Left),
      Some("RIGHT") => Some(review::ReviewSide::Right),
      _ => return Err(FailureClass::ProtocolFault),
    },
  };
  Ok(review::ReviewFinding {
    id: id.to_string(),
    path: text(comment.get("path")).ok_or(FailureClass::ProtocolFault)?,
    line,
    side,
    body: body(comment.get("body"))?.ok_or(FailureClass::ProtocolFault)?,
  })
}

async fn permission(
  connection: &ReviewRead<'_>,
  login: &str,
  reviewer: u64,
) -> Result<Option<review::ReviewPermission>, WorkApiFailure> {
  let url = connection.url(&["collaborators", login, "permission"])?;
  let (value, _) = read(&connection.client, &url, &connection.settings.version).await?;
  match value.get("permission").and_then(Value::as_str) {
    Some("none") => Ok(None),
    Some(level) => {
      if native_id(value.pointer("/user/id")) != Some(reviewer)
        || value.pointer("/user/type").and_then(Value::as_str) != Some("User")
      {
        return Err(FailureClass::Conflict.into());
      }
      use review::ReviewPermission;
      match level {
        "read" => Ok(Some(ReviewPermission::Read)),
        "write" => Ok(Some(ReviewPermission::Write)),
        "admin" => Ok(Some(ReviewPermission::Admin)),
        _ => Err(FailureClass::ProtocolFault.into()),
      }
    }
    None => Err(FailureClass::ProtocolFault.into()),
  }
}

fn body(value: Option<&Value>) -> Result<Option<String>, FailureClass> {
  match value {
    None | Some(Value::Null) => Ok(None),
    Some(Value::String(body)) if body.trim().is_empty() => Ok(None),
    Some(Value::String(body)) => {
      let body = body.replace("\r\n", "\n");
      review::validate_review_body(&body).map_err(|_| FailureClass::ProtocolFault)?;
      Ok(Some(body))
    }
    _ => Err(FailureClass::ProtocolFault),
  }
}
