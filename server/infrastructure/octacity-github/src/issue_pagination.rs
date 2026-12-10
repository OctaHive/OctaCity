//! Provider continuations carry page numbers, never network authority from Link or caller data.
use octacity_work_source_protocol::{FailureClass, source::ScanIntent};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Cursor {
  page: u32,
  context: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct StrictCursor {
  page: u32,
  context: String,
  last: Option<u32>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum PaginationMode {
  Legacy,
  Strict,
}

#[derive(Clone, Copy)]
pub(super) struct Page {
  pub(super) number: u32,
  mode: PaginationMode,
  last: Option<u32>,
}

impl Page {
  pub(super) fn first(mode: PaginationMode) -> Self {
    Self {
      number: 1,
      mode,
      last: None,
    }
  }

  pub(super) fn is_strict(self) -> bool {
    self.mode == PaginationMode::Strict
  }

  pub(super) fn last(self) -> Option<u32> {
    self.last
  }
}

pub(super) fn current(intent: &ScanIntent) -> Result<(u32, String), FailureClass> {
  let mut context = serde_json::to_vec(&(
    &intent.scan_id,
    &intent.configuration_digest,
    &intent.resource.resource_id,
    &intent.resource.resource_locator,
    &intent.selection,
    &intent.window,
    intent.max_items,
  ))
  .map_err(|_| FailureClass::InvalidRequest)?;
  if !intent.additional_selections.is_empty() {
    context.extend(serde_json::to_vec(&intent.additional_selections).map_err(|_| FailureClass::InvalidRequest)?);
  }
  let (page, context) = current_for(intent.cursor.as_deref(), &context, PaginationMode::Legacy)?;
  Ok((page.number, context))
}

/// Shared logical continuation validation; context contains only the original operation scope.
pub(super) fn current_for(
  cursor: Option<&str>,
  context: &[u8],
  mode: PaginationMode,
) -> Result<(Page, String), FailureClass> {
  let context = hex::encode(Sha256::digest(context));
  let Some(cursor) = cursor else {
    return Ok((Page::first(mode), context));
  };
  let (number, original_context, last) = match mode {
    PaginationMode::Legacy => {
      let cursor: Cursor = serde_json::from_str(cursor).map_err(|_| FailureClass::InvalidRequest)?;
      (cursor.page, cursor.context, None)
    }
    PaginationMode::Strict => {
      let cursor: StrictCursor = serde_json::from_str(cursor).map_err(|_| FailureClass::InvalidRequest)?;
      (cursor.page, cursor.context, cursor.last)
    }
  };
  if number < 2 || original_context != context || last.is_some_and(|last| last < number) {
    return Err(FailureClass::InvalidRequest);
  }
  Ok((Page { number, mode, last }, context))
}
pub(super) fn next(
  headers: &http::HeaderMap,
  requested: &url::Url,
  page: u32,
  context: String,
) -> Result<Option<String>, FailureClass> {
  let page = Page {
    number: page,
    mode: PaginationMode::Legacy,
    last: None,
  };
  continuation(
    next_page(headers, requested, page, |path| path == requested.path())?,
    context,
  )
}

/// Verify continuation and retain the established last page in strict mode.
pub(super) fn next_page(
  headers: &http::HeaderMap,
  requested: &url::Url,
  page: Page,
  matches_path: impl Fn(&str) -> bool,
) -> Result<Option<Page>, FailureClass> {
  let mut next = None;
  let mut last = None;
  let mut bytes = 0_usize;
  for header in headers.get_all("link") {
    bytes = bytes.saturating_add(header.as_bytes().len());
    if bytes > 8192 {
      return Err(FailureClass::ProtocolFault);
    }
    let header = header.to_str().map_err(|_| FailureClass::ProtocolFault)?;
    for link in header.split(',') {
      let (href, parameters) = link.trim().split_once('>').ok_or(FailureClass::ProtocolFault)?;
      let href = href.strip_prefix('<').ok_or(FailureClass::ProtocolFault)?;
      let mut relation = None;
      for parameter in parameters.split(';').filter(|part| !part.trim().is_empty()) {
        let (name, value) = parameter.trim().split_once('=').ok_or(FailureClass::ProtocolFault)?;
        if name.trim() == "rel" {
          if relation.is_some() {
            return Err(FailureClass::ProtocolFault);
          }
          relation = Some(value.trim().trim_matches('"'));
        }
      }
      let relation = relation.ok_or(FailureClass::ProtocolFault)?;
      let is_next = relation.split_whitespace().any(|rel| rel == "next");
      let is_last = page.is_strict() && relation.split_whitespace().any(|rel| rel == "last");
      if !is_next && !is_last {
        continue;
      }
      let target = url::Url::parse(href).map_err(|_| FailureClass::ProtocolFault)?;
      let mut actual = query(&target)?;
      let page_text = actual.remove("page").ok_or(FailureClass::ProtocolFault)?;
      let target_page = page_text
        .parse::<u32>()
        .ok()
        .filter(|number| number.to_string() == page_text)
        .ok_or(FailureClass::ProtocolFault)?;
      let mut expected = query(requested)?;
      expected.remove("page");
      if !crate::api::same_api_origin(requested, &target) || !matches_path(target.path()) || actual != expected {
        return Err(FailureClass::ProtocolFault);
      }
      if is_next && (Some(target_page) != page.number.checked_add(1) || next.replace(target_page).is_some()) {
        return Err(FailureClass::ProtocolFault);
      }
      if is_last && (target_page < page.number || last.replace(target_page).is_some()) {
        return Err(FailureClass::ProtocolFault);
      }
    }
  }
  if page
    .last
    .zip(last)
    .is_some_and(|(known, advertised)| known != advertised)
  {
    return Err(FailureClass::ProtocolFault);
  }
  let last = page.last.or(last);
  if last.is_some_and(|last| (last > page.number) != next.is_some()) {
    return Err(FailureClass::ProtocolFault);
  }
  Ok(next.map(|number| Page { number, last, ..page }))
}

pub(super) fn continuation(page: Option<Page>, context: String) -> Result<Option<String>, FailureClass> {
  page
    .map(|page| {
      match page.mode {
        PaginationMode::Legacy => serde_json::to_string(&Cursor {
          page: page.number,
          context,
        }),
        PaginationMode::Strict => serde_json::to_string(&StrictCursor {
          page: page.number,
          context,
          last: page.last,
        }),
      }
      .map_err(|_| FailureClass::ProtocolFault)
    })
    .transpose()
}
fn query(url: &url::Url) -> Result<BTreeMap<String, String>, FailureClass> {
  let mut values = BTreeMap::new();
  for (key, value) in url.query_pairs() {
    if values.insert(key.into_owned(), value.into_owned()).is_some() {
      return Err(FailureClass::ProtocolFault);
    }
  }
  Ok(values)
}

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn strict_pagination_checks_last_even_without_an_alternate_path() {
    let url = url::Url::parse("https://api.example.test/repos/owner/repo/pulls/23/reviews?per_page=2&page=1").unwrap();
    let mut headers = http::HeaderMap::new();
    headers.insert(
      "link",
      "<https://api.example.test/repos/owner/repo/pulls/23/reviews?per_page=2&page=3>; rel=\"last\""
        .parse()
        .unwrap(),
    );
    assert!(matches!(
      next_page(&headers, &url, Page::first(PaginationMode::Strict), |path| path
        == url.path()),
      Err(FailureClass::ProtocolFault)
    ));
    assert_eq!(next(&headers, &url, 1, "original".to_owned()).unwrap(), None);

    headers.insert(
      "link",
      "<https://api.example.test/repos/owner/repo/pulls/23/reviews?per_page=2&page=2>; rel=\"next last\""
        .parse()
        .unwrap(),
    );
    assert_eq!(
      next(&headers, &url, 1, "original".to_owned()).unwrap().as_deref(),
      Some(r#"{"page":2,"context":"original"}"#)
    );
  }
}
