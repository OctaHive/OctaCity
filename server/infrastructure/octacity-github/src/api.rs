//! Shared GitHub HTTP translation; provider representations stay in this plugin.
use crate::config::{Config, Credential, Repository};
use crate::issue_pagination::{Page, PaginationMode, next_page};
use http_body_util::BodyExt;
use octacity_delivery_protocol::{
  DeliveryIntent, DeliveryReceipt, Failure, FailureClass, PublicationPhase, ReviewBranchObservation,
  ReviewBranchReconciliation, ReviewBranchUpdateIntent, ReviewBranchUpdateReceipt, ReviewReference, ReviewState,
  ReviewSummaryStatus,
};
use reqwest::{
  Client, Method, StatusCode,
  header::{AUTHORIZATION, HeaderMap, HeaderValue},
};
use serde_json::Value;
use std::{future::Future, time::Duration};
use zeroize::Zeroizing;

const MAX_API_BODY_BYTES: usize = 1024 * 1024;
const MAX_SUMMARY_COMMENT_PAGES: u32 = 10;
pub(crate) struct GithubApi {
  client: octocrab::Octocrab,
  base: url::Url,
  owner: String,
  repository: String,
  version: String,
}
pub(crate) struct Observation {
  pub(crate) receipt: DeliveryReceipt,
  pub(crate) metadata_matches: bool,
}
struct ManagedReviewComment {
  url: url::Url,
  marker: String,
  body: String,
}

impl GithubApi {
  pub(crate) async fn require_open_review(
    &self,
    intent: &ReviewBranchUpdateIntent,
    number: u64,
    repository_id: u64,
  ) -> Result<(), Failure> {
    let (state, head) = self.review_branch(intent, number, repository_id).await?;
    match (state, head.as_str()) {
      (ReviewState::Open, head) if head == intent.expected_head => Ok(()),
      (ReviewState::Open, head) if head == intent.candidate_revision => Err(FailureClass::Transient.into()),
      _ => Err(FailureClass::Conflict.into()),
    }
  }

  async fn review_branch(
    &self,
    intent: &ReviewBranchUpdateIntent,
    number: u64,
    repository_id: u64,
  ) -> Result<(ReviewState, String), Failure> {
    let review = self
      .request(Method::GET, self.url(&["pulls", &intent.review_identity])?, None)
      .await?
      .ok_or(FailureClass::Conflict)?;
    let full_name = format!("{}/{}", self.owner, self.repository);
    if review.get("number").and_then(Value::as_u64) != Some(number)
      || text(&review, "/head/ref")? != branch(&intent.target.candidate_reference)?
      || text(&review, "/base/ref")? != branch(&intent.target.base_reference)?
    {
      return Err(FailureClass::Conflict.into());
    }
    for (id, name) in [
      ("/head/repo/id", "/head/repo/full_name"),
      ("/base/repo/id", "/base/repo/full_name"),
    ] {
      if review.pointer(id).and_then(Value::as_u64) != Some(repository_id)
        || !text(&review, name)?.eq_ignore_ascii_case(&full_name)
      {
        return Err(FailureClass::Conflict.into());
      }
    }
    let state = match (
      review.get("state").and_then(Value::as_str),
      review.get("merged").and_then(Value::as_bool),
    ) {
      (Some("open"), Some(false)) => ReviewState::Open,
      (Some("closed"), Some(false)) => ReviewState::Closed,
      (Some("closed"), Some(true)) => ReviewState::MergedExternally,
      _ => return Err(FailureClass::Conflict.into()),
    };
    let head = text(&review, "/head/sha")?;
    if !object_id(head) {
      return Err(FailureClass::ProtocolFault.into());
    }
    Ok((state, head.to_owned()))
  }

  pub(crate) async fn observe_review_branch(
    &self,
    update: &ReviewBranchUpdateIntent,
    number: u64,
    repository_id: u64,
  ) -> Result<Option<ReviewBranchObservation>, Failure> {
    let (state, head) = self.review_branch(update, number, repository_id).await?;
    if state == ReviewState::Open {
      let actual = self.reference(&update.target.candidate_reference).await?;
      if head == update.expected_head && actual.as_deref() == Some(&update.expected_head) {
        return Ok(None);
      }
      if (head == update.expected_head && actual.as_deref() == Some(&update.candidate_revision))
        || (head == update.candidate_revision && actual.as_deref() == Some(&update.expected_head))
      {
        // Either endpoint can lag after the ref transaction. Only observe again.
        return Err(FailureClass::Transient.into());
      }
      if actual.as_deref() != Some(&update.candidate_revision) {
        return Err(FailureClass::Conflict.into());
      }
    }
    if head != update.candidate_revision {
      return Err(FailureClass::Conflict.into());
    }
    Ok(Some(branch_observation(update, state, None)))
  }

  pub(crate) async fn observe_review_summary(
    &self,
    intent: &ReviewBranchReconciliation,
    number: u64,
    repository_id: u64,
  ) -> Result<ReviewBranchObservation, Failure> {
    let update = &intent.update;
    // The branch receipt has already been accepted. A comment for that commit
    // remains observable on the pinned PR after subsequent changes to its head.
    let (state, head) = self.review_branch(update, number, repository_id).await?;
    let comment = self.managed_comment(intent)?;
    let found = self.review_summary(&comment, update).await?;
    let status = if found || state != ReviewState::Open {
      summary_status(found)
    } else if head == update.candidate_revision
      && self.reference(&update.target.candidate_reference).await?.as_deref() == Some(&update.candidate_revision)
    {
      ReviewSummaryStatus::Missing
    } else {
      // Keep observing a possible late comment. A stale or changed head cannot
      // authorize consuming the single write reservation.
      ReviewSummaryStatus::Unavailable
    };
    Ok(branch_observation(update, state, Some(status)))
  }

  pub(crate) async fn reconcile_review_branch(
    &self,
    intent: &ReviewBranchReconciliation,
    number: u64,
    repository_id: u64,
    writer: Option<impl FnOnce() -> Result<(), FailureClass>>,
  ) -> Result<Option<ReviewBranchObservation>, Failure> {
    let update = &intent.update;
    let Some(observed) = self.observe_review_branch(update, number, repository_id).await? else {
      return Ok(None);
    };
    let mut state = observed.state;
    let comment = self.managed_comment(intent)?;
    let mut status = summary_result(self.review_summary(&comment, update).await)?;
    if status == ReviewSummaryStatus::Missing
      && state == ReviewState::Open
      && let Some(authorize) = writer
    {
      status = match self.observe_review_branch(update, number, repository_id).await {
        Ok(Some(current)) => {
          state = current.state;
          if state == ReviewState::Open {
            match authorize() {
              Ok(()) => self.post_review_summary(&comment, update).await?,
              Err(error) => summary_failure(error),
            }
          } else {
            ReviewSummaryStatus::Conflict
          }
        }
        Ok(None) => ReviewSummaryStatus::Conflict,
        Err(error) if error.retry_after_millis.is_some() => return Err(error),
        Err(error) => summary_failure(error.class),
      };
    }
    Ok(Some(branch_observation(update, state, Some(status))))
  }

  fn managed_comment(&self, intent: &ReviewBranchReconciliation) -> Result<ManagedReviewComment, Failure> {
    let update = &intent.update;
    let url = self.url(&["issues", &update.review_identity, "comments"])?;
    let marker = format!("<!-- octacity-delivery-rework:v2 {} -->", update.delivery_id);
    let body = format!(
      "Verified commit `{}`\n\n{}\n\n{marker}",
      update.candidate_revision, intent.summary
    );
    Ok(ManagedReviewComment { url, marker, body })
  }

  async fn post_review_summary(
    &self,
    comment: &ManagedReviewComment,
    update: &ReviewBranchUpdateIntent,
  ) -> Result<ReviewSummaryStatus, Failure> {
    let result = self
      .request(
        Method::POST,
        comment.url.clone(),
        Some(serde_json::json!({"body":comment.body})),
      )
      .await;
    match result {
      Ok(Some(reply))
        if reply.get("id").and_then(Value::as_u64).is_some_and(|id| id > 0)
          && reply.get("body").and_then(Value::as_str) == Some(&comment.body) =>
      {
        Ok(ReviewSummaryStatus::Confirmed)
      }
      Err(error) if error.retry_after_millis.is_some() => Err(error),
      Err(error) if matches!(error.class, FailureClass::Permanent | FailureClass::Conflict) => {
        Ok(summary_failure(error.class))
      }
      _ => summary_result(self.review_summary(comment, update).await),
    }
  }

  async fn review_summary(
    &self,
    comment: &ManagedReviewComment,
    intent: &ReviewBranchUpdateIntent,
  ) -> Result<bool, Failure> {
    let path_by_id = self
      .base
      .join(&format!(
        "repositories/{}/issues/{}/comments",
        intent.native_repository_id, intent.review_identity
      ))
      .map_err(|_| FailureClass::Permanent)?;
    let mut page = Page::first(PaginationMode::Strict);
    for _ in 0..MAX_SUMMARY_COMMENT_PAGES {
      let mut endpoint = comment.url.clone();
      endpoint
        .query_pairs_mut()
        .append_pair("per_page", "100")
        .append_pair("page", &page.number.to_string());
      let (comments, headers) = crate::work_api::read(&self.client, &endpoint, &self.version)
        .await
        .map_err(|failure| Failure {
          class: match failure.class {
            octacity_work_source_protocol::FailureClass::Permanent => FailureClass::Permanent,
            octacity_work_source_protocol::FailureClass::Conflict => FailureClass::Conflict,
            _ => FailureClass::Transient,
          },
          retry_after_millis: failure.retry_after_millis.map(u64::from),
        })?;
      let comments = comments
        .as_array()
        .filter(|values| values.len() <= 100)
        .ok_or(FailureClass::ProtocolFault)?;
      for entry in comments {
        let actual = text(entry, "/body")?;
        if actual.lines().any(|line| line == comment.marker) {
          return if actual == comment.body {
            Ok(true)
          } else {
            Err(FailureClass::Conflict.into())
          };
        }
      }
      let next = next_page(&headers, &endpoint, page, |path| {
        path == comment.url.path() || path == path_by_id.path()
      })
      .map_err(|_| FailureClass::ProtocolFault)?;
      let Some(next) = next else {
        return Ok(false);
      };
      page = next;
    }
    Err(FailureClass::Transient.into())
  }

  pub(crate) async fn repair_review(&self, intent: &DeliveryIntent, identity: &str) -> Result<(), Failure> {
    let body = serde_json::json!({"title":intent.review.title,"body":review_body(intent)});
    self
      .write_review(Method::PATCH, self.url(&["pulls", identity])?, body)
      .await
      .map(drop)
  }
  pub(crate) async fn create_review(
    &self,
    intent: &DeliveryIntent,
  ) -> Result<impl Future<Output = Option<String>>, Failure> {
    let body = serde_json::json!({"title":intent.review.title,
      "body":review_body(intent),
      "head":branch(&intent.target.candidate_reference)?,"base":branch(&intent.target.base_reference)?,"draft":intent.review.draft});
    let response = self.write_review(Method::POST, self.url(&["pulls"])?, body).await?;
    // The status already confirms the write. Only the optional number needs the body.
    Ok(async move {
      read_response_json(response)
        .await
        .ok()?
        .get("number")?
        .as_u64()
        .filter(|number| *number > 0)
        .map(|number| number.to_string())
    })
  }
  async fn write_review(
    &self,
    method: Method,
    url: url::Url,
    body: Value,
  ) -> Result<http::Response<impl BodyExt<Data: AsRef<[u8]>> + Unpin>, Failure> {
    // The caller confirms the exact PR with a separate read after this acknowledgment.
    self
      .send_request(method, url, Some(body))
      .await?
      .ok_or_else(|| FailureClass::ProtocolFault.into())
  }
  pub(crate) fn new(
    config: &Config,
    repo: &Repository,
    credential: &Credential,
    timeout: Option<Duration>,
  ) -> Result<Self, FailureClass> {
    Ok(Self {
      client: client_with_timeout(
        &config.api_base,
        &config.api_version,
        &config.api_root_certificates,
        credential,
        timeout,
      )
      .map_err(|_| FailureClass::Permanent)?,
      base: config.api_base.clone(),
      owner: repo.owner.clone(),
      repository: repo.name.clone(),
      version: config.api_version.clone(),
    })
  }
  pub(crate) async fn inspect(
    &self,
    intent: &DeliveryIntent,
    review_identity: Option<&str>,
    phase: &mut Option<PublicationPhase>,
  ) -> Result<Option<Observation>, Failure> {
    let review_number = review_identity
      .map(|identity| crate::native_id(identity).ok_or(FailureClass::InvalidRequest))
      .transpose()?;
    *phase = Some(PublicationPhase::ReadBaseRef);
    let base = self.reference(&intent.target.base_reference).await?;
    let original_base = base.as_deref() == Some(intent.base_revision.as_str());
    if base.is_none() && review_number.is_none() {
      return Err(FailureClass::Conflict.into());
    }
    *phase = Some(PublicationPhase::ReadCandidateRef);
    let head = self.reference(&intent.target.candidate_reference).await?;
    if head.is_none() && review_number.is_none() {
      return if original_base {
        Ok(None)
      } else {
        Err(FailureClass::Conflict.into())
      };
    }
    let head_changed = head.as_ref().is_some_and(|head| head != &intent.candidate_revision);
    if review_number.is_none() && head_changed {
      return Err(FailureClass::Conflict.into());
    }
    let head_ref = branch(&intent.target.candidate_reference)?;
    let base_ref = branch(&intent.target.base_reference)?;
    let url = if let Some(number) = review_number {
      self.url(&["pulls", &number.to_string()])?
    } else {
      let mut url = self.url(&["pulls"])?;
      url
        .query_pairs_mut()
        .append_pair("state", "all")
        .append_pair("head", &format!("{}:{head_ref}", self.owner))
        .append_pair("base", base_ref)
        .append_pair("per_page", "100");
      url
    };
    *phase = Some(PublicationPhase::ReadPullRequest);
    let response = self.request(Method::GET, url, None).await?;
    let reviews = if review_number.is_some() {
      let Some(review) = response.as_ref() else {
        // A live ref cannot determine the state of a numbered PR during a missing read.
        return Ok(None);
      };
      std::slice::from_ref(review)
    } else {
      response
        .as_ref()
        .and_then(Value::as_array)
        .ok_or(FailureClass::ProtocolFault)?
    };
    if reviews.len() > 100 {
      return Err(FailureClass::ProtocolFault.into());
    }
    let mut selected = None;
    let mut metadata_matches = false;
    let expected_repo = format!("{}/{}", self.owner, self.repository);
    for review in reviews {
      if text(review, "/head/sha")? != intent.candidate_revision
        || text(review, "/head/ref")? != head_ref
        || text(review, "/base/ref")? != base_ref
        || !text(review, "/head/repo/full_name")?.eq_ignore_ascii_case(&expected_repo)
        || !text(review, "/base/repo/full_name")?.eq_ignore_ascii_case(&expected_repo)
      {
        return Err(FailureClass::Conflict.into());
      }
      if selected.is_some() {
        return Err(FailureClass::Conflict.into());
      }
      let number = review
        .get("number")
        .and_then(Value::as_u64)
        .filter(|number| *number > 0)
        .ok_or(FailureClass::ProtocolFault)?;
      if let Some(expected) = review_number {
        if expected != number {
          return Err(FailureClass::Conflict.into());
        }
      } else {
        let body = text(review, "/body")?;
        if !body.lines().any(|line| line == marker(intent)) {
          return Err(FailureClass::Conflict.into());
        }
        metadata_matches = review.get("title").and_then(Value::as_str) == Some(intent.review.title.as_str())
          && body == review_body(intent);
      }
      let state = if review.get("merged_at").is_some_and(|at| !at.is_null()) {
        ReviewState::MergedExternally
      } else {
        match text(review, "/state")? {
          "open" => ReviewState::Open,
          "closed" => ReviewState::Closed,
          _ => return Err(FailureClass::ProtocolFault.into()),
        }
      };
      let review_base = text(review, "/base/sha")?;
      if !object_id(review_base)
        || (state != ReviewState::MergedExternally
          && (head_changed || !original_base || review_base != intent.base_revision))
        || (state == ReviewState::Closed && head.is_none())
      {
        return Err(FailureClass::Conflict.into());
      }
      selected = Some(ReviewReference {
        identity: number.to_string(),
        state,
        head: intent.candidate_revision.clone(),
        base: review_base.to_owned(),
      });
    }
    if !original_base
      && selected
        .as_ref()
        .is_none_or(|review| review.state != ReviewState::MergedExternally)
    {
      return Err(FailureClass::Conflict.into());
    }
    let head = if selected
      .as_ref()
      .is_some_and(|review| review.state == ReviewState::MergedExternally)
    {
      // The verified merge records the candidate even if its old branch name is reused.
      intent.candidate_revision.clone()
    } else if let Some(head) = head {
      head
    } else {
      return Ok(None);
    };
    let receipt = DeliveryReceipt {
      delivery_id: intent.delivery_id.clone(),
      repository_id: intent.repository.repository_id.clone(),
      base_revision: intent.base_revision.clone(),
      candidate_revision: intent.candidate_revision.clone(),
      changeset_digest: intent.changeset_digest.clone(),
      decision_digest: intent.decision_digest.clone(),
      configuration_digest: intent.configuration_digest.clone(),
      target: intent.target.clone(),
      branch_reference: intent.target.candidate_reference.clone(),
      remote_head: head,
      review: selected,
    };
    receipt.validate_for(intent).map_err(|_| FailureClass::ProtocolFault)?;
    Ok(Some(Observation {
      receipt,
      metadata_matches,
    }))
  }
  async fn reference(&self, reference: &str) -> Result<Option<String>, Failure> {
    branch(reference)?;
    let mut parts = vec!["git", "ref"];
    parts.extend(
      reference
        .strip_prefix("refs/")
        .ok_or(FailureClass::InvalidRequest)?
        .split('/'),
    );
    let Some(value) = self.request(Method::GET, self.url(&parts)?, None).await? else {
      return Ok(None);
    };
    if text(&value, "/ref")? != reference || text(&value, "/object/type")? != "commit" {
      return Err(FailureClass::ProtocolFault.into());
    }
    let sha = text(&value, "/object/sha")?;
    if !object_id(sha) {
      return Err(FailureClass::ProtocolFault.into());
    }
    Ok(Some(sha.to_owned()))
  }
  pub(crate) fn url(&self, suffix: &[&str]) -> Result<url::Url, FailureClass> {
    let mut url = self.base.clone();
    {
      let mut segments = url.path_segments_mut().map_err(|_| FailureClass::Permanent)?;
      segments
        .pop_if_empty()
        .push("repos")
        .push(&self.owner)
        .push(&self.repository);
      for part in suffix {
        segments.push(part);
      }
    }
    Ok(url)
  }
  async fn request(&self, method: Method, url: url::Url, body: Option<Value>) -> Result<Option<Value>, Failure> {
    let Some(response) = self.send_request(method, url, body).await? else {
      return Ok(None);
    };
    // Never qualify a partial list while another page could contain a conflicting review.
    if response
      .headers()
      .get("link")
      .and_then(|header| header.to_str().ok())
      .is_some_and(|links| links.contains("rel=\"next\""))
    {
      return Err(FailureClass::ProtocolFault.into());
    }
    read_response_json(response).await.map(Some)
  }

  async fn send_request(
    &self,
    method: Method,
    url: url::Url,
    body: Option<Value>,
  ) -> Result<Option<http::Response<impl BodyExt<Data: AsRef<[u8]>>>>, Failure> {
    // Raw SDK responses retain status/pagination and let us bound the body
    // before deserializing. The SDK's convenience JSON methods buffer freely.
    if !matches!(method, Method::GET | Method::POST | Method::PATCH) {
      return Err(FailureClass::InvalidRequest.into());
    }
    let request = self
      .client
      .build_request(http::Request::builder().method(method).uri(url.as_str()), body.as_ref())
      .map_err(|_| FailureClass::Permanent)?;
    let request = pin_version(request, &self.version).map_err(|_| FailureClass::Permanent)?;
    let response = self
      .client
      .execute(request)
      .await
      .map_err(|_| FailureClass::Transient)?;
    let status = response.status();
    let headers = response.headers();
    if crate::work_api::is_throttled(status, headers)
      || (status == StatusCode::SERVICE_UNAVAILABLE && headers.contains_key(http::header::RETRY_AFTER))
    {
      let retry_after_millis = crate::work_api::retry_delay_millis(headers);
      return Err(Failure {
        class: if retry_after_millis.is_some() || status == StatusCode::SERVICE_UNAVAILABLE {
          FailureClass::Transient
        } else {
          FailureClass::Permanent
        },
        retry_after_millis,
      });
    }
    match status {
      StatusCode::NOT_FOUND => Ok(None),
      StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(FailureClass::Permanent.into()),
      StatusCode::CONFLICT | StatusCode::UNPROCESSABLE_ENTITY => Err(FailureClass::Conflict.into()),
      status if status.is_server_error() => Err(FailureClass::Transient.into()),
      status if !status.is_success() => Err(FailureClass::ProtocolFault.into()),
      _ => Ok(Some(response)),
    }
  }
}

async fn read_response_json(
  response: http::Response<impl BodyExt<Data: AsRef<[u8]>> + Unpin>,
) -> Result<Value, Failure> {
  if response
    .headers()
    .get("content-length")
    .and_then(|header| header.to_str().ok())
    .and_then(|value| value.parse::<u64>().ok())
    .is_some_and(|bytes| bytes > MAX_API_BODY_BYTES as u64)
  {
    return Err(FailureClass::ProtocolFault.into());
  }
  let mut bytes = Vec::new();
  let mut body = response.into_body();
  while let Some(frame) = body.frame().await {
    let frame = frame.map_err(|_| FailureClass::Transient)?;
    let Ok(chunk) = frame.into_data() else { continue };
    let chunk = chunk.as_ref();
    if bytes.len().saturating_add(chunk.len()) > MAX_API_BODY_BYTES {
      return Err(FailureClass::ProtocolFault.into());
    }
    bytes.extend_from_slice(chunk);
  }
  serde_json::from_slice(&bytes).map_err(|_| FailureClass::ProtocolFault.into())
}

fn branch_observation(
  update: &ReviewBranchUpdateIntent,
  state: ReviewState,
  summary_status: Option<ReviewSummaryStatus>,
) -> ReviewBranchObservation {
  ReviewBranchObservation {
    receipt: ReviewBranchUpdateReceipt::acknowledged(update),
    state,
    summary_confirmed: summary_status == Some(ReviewSummaryStatus::Confirmed),
    summary_status,
  }
}

fn summary_status(found: bool) -> ReviewSummaryStatus {
  if found {
    ReviewSummaryStatus::Confirmed
  } else {
    ReviewSummaryStatus::Missing
  }
}

fn summary_result(result: Result<bool, Failure>) -> Result<ReviewSummaryStatus, Failure> {
  match result {
    Ok(found) => Ok(summary_status(found)),
    Err(error) if error.retry_after_millis.is_some() => Err(error),
    Err(error) => Ok(summary_failure(error.class)),
  }
}

fn summary_failure(error: FailureClass) -> ReviewSummaryStatus {
  match error {
    FailureClass::Permanent => ReviewSummaryStatus::Forbidden,
    FailureClass::Conflict => ReviewSummaryStatus::Conflict,
    _ => ReviewSummaryStatus::Unavailable,
  }
}
pub(crate) fn marker(intent: &DeliveryIntent) -> String {
  format!(
    "<!-- octacity-delivery:v1 {} {} {} -->",
    intent.delivery_id, intent.decision_digest, intent.changeset_digest
  )
}
fn review_body(intent: &DeliveryIntent) -> String {
  format!("{}\n\n{}", intent.review.summary, marker(intent))
}
fn text<'a>(value: &'a Value, path: &str) -> Result<&'a str, FailureClass> {
  value
    .pointer(path)
    .and_then(Value::as_str)
    .ok_or(FailureClass::ProtocolFault)
}
pub(crate) fn same_api_origin(expected: &url::Url, target: &url::Url) -> bool {
  target.origin() == expected.origin()
    && target.username().is_empty()
    && target.password().is_none()
    && target.fragment().is_none()
}
pub(crate) fn object_id(value: &str) -> bool {
  value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
pub(crate) fn branch(reference: &str) -> Result<&str, FailureClass> {
  let name = reference
    .strip_prefix("refs/heads/")
    .ok_or(FailureClass::InvalidRequest)?;
  if name.is_empty()
    || name.starts_with('-')
    || name.contains("..")
    || name.contains("@{")
    || name
      .split('/')
      .any(|part| part.is_empty() || part.starts_with('.') || part.ends_with('.') || part.ends_with(".lock"))
    || name
      .bytes()
      .any(|b| b.is_ascii_whitespace() || b.is_ascii_control() || b"~^:?*[\\".contains(&b))
  {
    return Err(FailureClass::InvalidRequest);
  }
  Ok(name)
}

/// Shared pinned SDK transport; role-specific authorization precedes construction.
pub(crate) fn client(
  base: &url::Url,
  version: &str,
  roots: &[reqwest::Certificate],
  credential: &Credential,
) -> Result<octocrab::Octocrab, crate::GithubConfigError> {
  client_with_timeout(base, version, roots, credential, Some(crate::DEFAULT_REQUEST_TIMEOUT))
}

fn client_with_timeout(
  base: &url::Url,
  version: &str,
  roots: &[reqwest::Certificate],
  credential: &Credential,
  timeout: Option<Duration>,
) -> Result<octocrab::Octocrab, crate::GithubConfigError> {
  let mut bearer = Zeroizing::new(String::from("Bearer "));
  bearer.push_str(&credential.token);
  let mut authorization = HeaderValue::from_str(&bearer).map_err(|_| crate::GithubConfigError)?;
  authorization.set_sensitive(true);
  let mut headers = HeaderMap::new();
  headers.insert(AUTHORIZATION, authorization);
  headers.insert("accept", HeaderValue::from_static("application/vnd.github+json"));
  headers.insert(
    "x-github-api-version",
    HeaderValue::from_str(version).map_err(|_| crate::GithubConfigError)?,
  );
  let mut builder = Client::builder()
    .tls_certs_merge(roots.iter().cloned())
    .default_headers(headers)
    .user_agent("octacity-github")
    .redirect(reqwest::redirect::Policy::none())
    .retry(reqwest::retry::never());
  if let Some(timeout) = timeout {
    builder = builder.timeout(timeout);
  }
  let client = builder.build().map_err(|_| crate::GithubConfigError)?;
  // No SDK retry, redirect or tracing features: the Delivery contract owns
  // observe-before-retry and prevents token/URL exposure in diagnostics.
  let client = octocrab::Octocrab::builder()
    .base_uri(base.as_str())
    .map_err(|_| crate::GithubConfigError)?
    .build_with_reqwest(client)
    .map_err(|_| crate::GithubConfigError)?;
  Ok(client)
}

pub(crate) fn pin_version<B>(
  mut request: http::Request<B>,
  version: &str,
) -> Result<http::Request<B>, crate::GithubConfigError> {
  // The SDK appends its compiled-in version during build_request. Replace it,
  // rather than append another version or rely on reqwest's fallback headers.
  request.headers_mut().insert(
    "x-github-api-version",
    HeaderValue::from_str(version).map_err(|_| crate::GithubConfigError)?,
  );
  Ok(request)
}
