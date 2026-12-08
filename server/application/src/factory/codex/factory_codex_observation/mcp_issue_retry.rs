//! Captured Issue search pages and the coverage they establish.
use super::{FactoryMcpCallObservation, FactoryMcpCallStatus};
use crate::management_security::normalize_issue_title_query;
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub(super) const COVERAGE_POINTER: &str = "/coverage/has_more";
pub(super) const COVERAGE_CONTENT_INDEX: usize = 0;

pub(super) fn is_issue_search(connection: &str, tool: &str) -> bool {
  connection == "issues" && tool == "search_issues"
}

type PageKey = (String, Option<String>);

fn issue_search_page(call: &FactoryMcpCallObservation) -> Option<PageKey> {
  if !is_issue_search(call.connection(), call.tool()) {
    return None;
  }
  let arguments = call.arguments().as_object()?;
  if arguments
    .keys()
    .any(|key| !matches!(key.as_str(), "query" | "cursor" | "limit"))
  {
    return None;
  }
  let query = normalize_issue_title_query(arguments.get("query")?.as_str()?)?;
  let cursor = match arguments.get("cursor") {
    None | Some(Value::Null) => None,
    Some(value) => Some(value.as_str()?.to_owned()),
  };
  Some((query, cursor))
}

#[derive(Clone, Copy, Eq, PartialEq, Serialize)]
pub(super) enum LookupFailure {
  #[serde(rename = "search_failed")]
  Search,
  #[serde(rename = "issue_read_failed")]
  IssueRead,
  #[serde(rename = "lookup_failed")]
  Other,
}

pub(super) struct IssueSearch<'a> {
  replies: BTreeMap<u64, Value>,
  complete_pages: BTreeMap<PageKey, &'a FactoryMcpCallObservation>,
  terminal_pages: BTreeSet<u64>,
  saw_search: bool,
}

impl<'a> IssueSearch<'a> {
  pub(super) fn from_calls(calls: &'a [FactoryMcpCallObservation]) -> Self {
    let mut latest = BTreeMap::<PageKey, &FactoryMcpCallObservation>::new();
    let mut replies = BTreeMap::new();
    let mut saw_search = false;
    for call in calls
      .iter()
      .filter(|call| is_issue_search(call.connection(), call.tool()))
    {
      saw_search = true;
      if let Some(reply) = call.json_text(COVERAGE_CONTENT_INDEX) {
        replies.insert(call.started_sequence(), reply);
      }
      // Replies may finish out of start order. An interrupted call has only its start.
      if let Some(page) = issue_search_page(call) {
        let current = latest.entry(page).or_insert(call);
        if observation_sequence(call) > observation_sequence(current) {
          *current = call;
        }
      }
    }

    let mut complete_pages = BTreeMap::new();
    let mut terminal_pages = BTreeSet::new();
    for root in latest.keys().filter(|(_, cursor)| cursor.is_none()) {
      let mut path = Vec::new();
      let mut page = root.clone();
      while let Some((captured_page, &call)) = latest.get_key_value(&page) {
        let Some(end) = call
          .completed_sequence()
          .filter(|_| call.status() == FactoryMcpCallStatus::Completed)
        else {
          break;
        };
        let Some(reply) = replies.get(&call.started_sequence()) else {
          break;
        };
        path.push((captured_page.clone(), call));
        match reply.pointer(COVERAGE_POINTER).and_then(Value::as_bool) {
          Some(false) if reply["next_cursor"].is_null() => {
            complete_pages.extend(path);
            terminal_pages.insert(call.started_sequence());
            break;
          }
          Some(true) => {
            let Some(cursor) = reply["next_cursor"].as_str() else {
              break;
            };
            page.1 = Some(cursor.to_owned());
            if latest.get(&page).is_none_or(|next| next.started_sequence() <= end) {
              break;
            }
          }
          _ => break,
        }
      }
    }
    Self {
      replies,
      complete_pages,
      terminal_pages,
      saw_search,
    }
  }

  pub(super) fn reply(&self, call: &FactoryMcpCallObservation) -> Option<&Value> {
    self.replies.get(&call.started_sequence())
  }

  pub(super) fn failure(&self, calls: &[FactoryMcpCallObservation]) -> Option<LookupFailure> {
    let mut failure = None;
    for failed in calls
      .iter()
      .filter(|call| call.status() != FactoryMcpCallStatus::Completed)
    {
      if is_issue_search(failed.connection(), failed.tool()) {
        if let (FactoryMcpCallStatus::Failed | FactoryMcpCallStatus::Malformed, Some(sequence), Some(page)) =
          (failed.status(), failed.completed_sequence(), issue_search_page(failed))
          && self
            .complete_pages
            .get(&page)
            .is_some_and(|retry| observation_sequence(retry) > sequence)
        {
          continue;
        }
        return Some(LookupFailure::Search);
      }
      if failed.connection() == "issues" && failed.tool() == "read_issue" {
        failure = Some(LookupFailure::IssueRead);
      } else {
        failure.get_or_insert(LookupFailure::Other);
      }
    }
    failure
  }

  pub(super) fn is_terminal(&self, call: &FactoryMcpCallObservation) -> bool {
    self.terminal_pages.contains(&call.started_sequence())
  }

  pub(super) fn saw_search(&self) -> bool {
    self.saw_search
  }
}

pub(super) fn observation_sequence(call: &FactoryMcpCallObservation) -> u64 {
  call.completed_sequence().unwrap_or(call.started_sequence())
}
