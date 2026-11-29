//! Reqwest adapter for the versioned outbound coordinator protocol.

use std::{
  fs,
  io::{Read as _, Write as _},
  path::{Path, PathBuf},
  sync::RwLock,
  time::Duration,
};

use async_trait::async_trait;
use octacity_private_fs::{
  open_regular_file_no_follow, read_bounded_regular_file, validate_private_access, validate_trusted_directory_chain,
  validate_trusted_owner,
};
use octacity_protocol::{
  AcquireLeaseRequest, AcquireLeaseResponse, AgentCredentialToken, AgentInventory, AgentTelemetrySample,
  AppendEventsRequest, AppendEventsResponse, AttemptEventEnvelope, AuthorizeToolActionRequest,
  AuthorizeToolActionResponse, BeginCacheSessionRequest, BeginCacheSessionResponse, BeginOutputUploadRequest,
  BeginOutputUploadResponse, COORDINATOR_PROTOCOL_VERSION, CompleteLeaseRequest, CompleteLeaseResponse,
  CompleteOutputUploadRequest, CompleteOutputUploadResponse, CoordinatorErrorResponse, HeartbeatDirective,
  HeartbeatRequest, HeartbeatResponse, HostCapacity, HostSnapshot, IngestAgentTelemetryRequest,
  IngestAgentTelemetryResponse, LeaseAssignment, MAX_AGENT_REQUEST_BODY_BYTES, RegisterAgentRequest,
  RegisterAgentResponse, RevokeCacheSessionRequest, RevokeCacheSessionResponse, ScopedValidationRequest,
  ScopedValidationResponse,
};
use reqwest::{StatusCode, Url, header};
use serde::{Serialize, de::DeserializeOwned};
use tokio::time::{Instant, sleep, timeout_at};
use tokio_util::sync::CancellationToken;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::{
  AgentTelemetryCoordinator, CacheSessionCoordinator, CoordinatorClient, CoordinatorError, OutputUploadCoordinator,
  Registration, RetryPolicy, ToolActionCoordinator, invalid, unix_now,
};

const MAX_CREDENTIAL_BYTES: u64 = 64 * 1024;
const IDEMPOTENCY_KEY: &str = "idempotency-key";

/// Explicit transport, credential, memory, timeout, and retry configuration.
#[derive(Clone, Debug)]
pub struct HttpCoordinatorConfig {
  /// HTTPS coordinator origin, or loopback HTTP for local integration tests.
  pub server_url: String,
  /// Permissions-restricted bearer enrollment credential file.
  pub credential_file: PathBuf,
  /// Optional PEM CA bundle added to the normal platform trust roots.
  pub ca_certificate_file: Option<PathBuf>,
  /// Timeout for non-long-poll coordinator requests.
  pub request_timeout: Duration,
  /// Maximum serialized bytes in one request or response body.
  pub max_body_bytes: usize,
  /// Retry policy for protocol-defined idempotent calls.
  pub retry: RetryPolicy,
}

/// Bounded HTTPS implementation of [`CoordinatorClient`].
pub struct HttpCoordinatorClient {
  base_url: Url,
  credential_file: PathBuf,
  authorization: RwLock<header::HeaderValue>,
  client: reqwest::Client,
  request_timeout: Duration,
  max_body_bytes: usize,
  retry: RetryPolicy,
}

struct PostCall<'a> {
  operation: &'static str,
  path: &'a [&'a str],
  request_id: &'a str,
  operation_timeout: Duration,
  server_max_retry: Duration,
  cancellation: CancellationToken,
}

impl HttpCoordinatorClient {
  /// Validates configuration, reads the credential once, and builds the TLS client.
  pub fn new(config: HttpCoordinatorConfig) -> Result<Self, CoordinatorError> {
    if config.request_timeout.is_zero() || config.max_body_bytes == 0 {
      return Err(invalid("request timeout and body limit must be greater than zero"));
    }
    config.retry.validate()?;
    let base_url =
      Url::parse(&config.server_url).map_err(|error| invalid(format!("server_url is invalid: {error}")))?;
    let loopback_http = base_url.scheme() == "http" && base_url.host_str().is_some_and(is_loopback_host);
    if base_url.scheme() != "https" && !loopback_http {
      return Err(invalid(
        "server_url must use HTTPS, except for loopback integration testing",
      ));
    }
    if base_url.cannot_be_a_base()
      || base_url.username() != ""
      || base_url.password().is_some()
      || base_url.query().is_some()
      || base_url.fragment().is_some()
      || base_url.path() != "/"
    {
      return Err(invalid(
        "server_url must be an origin without credentials, path, query, or fragment",
      ));
    }
    let credential = read_credential(&config.credential_file)?;
    let mut authorization = header::HeaderValue::from_str(&format!("Bearer {credential}"))
      .map_err(|_| invalid("credential cannot be represented as an HTTP bearer token"))?;
    authorization.set_sensitive(true);
    let mut client = reqwest::Client::builder()
      .connect_timeout(config.request_timeout)
      .user_agent(concat!("octacity-agent/", env!("CARGO_PKG_VERSION")));
    for certificate in load_additional_root_certificates(config.ca_certificate_file.as_deref())? {
      client = client.add_root_certificate(certificate);
    }
    let client = client.build().map_err(|source| CoordinatorError::Transport {
      operation: "build HTTP client",
      source: Box::new(source),
    })?;
    Ok(Self {
      base_url,
      credential_file: config.credential_file,
      authorization: RwLock::new(authorization),
      client,
      request_timeout: config.request_timeout,
      max_body_bytes: config.max_body_bytes,
      retry: config.retry,
    })
  }

  async fn post<TRequest, TResponse>(&self, call: PostCall<'_>, body: &TRequest) -> Result<TResponse, CoordinatorError>
  where
    TRequest: Serialize + Sync,
    TResponse: DeserializeOwned,
  {
    let PostCall {
      operation,
      path,
      request_id,
      operation_timeout,
      server_max_retry,
      cancellation,
    } = call;
    let url = self.endpoint(path)?;
    let encoded = serde_json::to_vec(body).map_err(|source| CoordinatorError::Encode {
      operation,
      source: Box::new(source),
    })?;
    if encoded.len() > self.max_body_bytes {
      return Err(CoordinatorError::RequestTooLarge {
        operation,
        maximum: self.max_body_bytes,
      });
    }
    let idempotency = header::HeaderValue::from_str(request_id)
      .map_err(|_| invalid("request_id cannot be represented as an idempotency header"))?;
    let mut last = None;
    for attempt in 1..=self.retry.max_attempts {
      debug!(operation, request_id, attempt, "sending coordinator request");
      let deadline = Instant::now()
        .checked_add(operation_timeout)
        .ok_or_else(|| invalid("coordinator operation timeout is too large"))?;
      let result = tokio::select! {
        () = cancellation.cancelled() => return Err(CoordinatorError::Cancelled),
        result = timeout_at(deadline, self.client
          .post(url.clone())
          .header(header::AUTHORIZATION, self.authorization()?)
          .header(header::CONTENT_TYPE, "application/json")
          .header(IDEMPOTENCY_KEY, idempotency.clone())
          .body(encoded.clone())
          .send()) => result,
      };
      let response = match result {
        Err(_) => {
          last = Some(CoordinatorError::TimedOut { operation });
          None
        }
        Ok(Err(source)) => {
          last = Some(CoordinatorError::Transport {
            operation,
            source: Box::new(source),
          });
          None
        }
        Ok(Ok(response)) => Some(response),
      };

      let mut server_suggestion = None;
      if let Some(mut response) = response {
        let status = response.status();
        let header_delay = retry_after(response.headers());
        match read_bounded(operation, &mut response, self.max_body_bytes, deadline, &cancellation).await {
          Ok(bytes) if status.is_success() => {
            return serde_json::from_slice(&bytes).map_err(|source| CoordinatorError::Json {
              operation,
              source: Box::new(source),
            });
          }
          Ok(bytes) => {
            let (code, message, retryable, suggestion) =
              match serde_json::from_slice::<CoordinatorErrorResponse>(&bytes) {
                Ok(error) => {
                  error.validate(request_id)?;
                  (
                    error.code,
                    error.message,
                    error.retryable && retryable_status(status),
                    error.retry_after_ms.map(Duration::from_millis).or(header_delay),
                  )
                }
                // A reverse proxy can answer before the coordinator is available.
                // Keep its bounded transient HTTP status retryable without trusting
                // or logging its body as a protocol response.
                Err(_) if retryable_status(status) => (
                  "transient_http_response".to_owned(),
                  "coordinator gateway returned a transient non-protocol response".to_owned(),
                  true,
                  header_delay,
                ),
                Err(source) => {
                  return Err(CoordinatorError::Json {
                    operation,
                    source: Box::new(source),
                  });
                }
              };
            server_suggestion = suggestion;
            last = Some(CoordinatorError::Rejected {
              operation,
              status: status.as_u16(),
              code,
              message,
              retryable,
            });
            if !retryable {
              return Err(last.expect("rejection was recorded"));
            }
          }
          Err(error @ (CoordinatorError::TimedOut { .. } | CoordinatorError::Transport { .. })) => {
            last = Some(error);
          }
          Err(error) => return Err(error),
        }
      }

      if attempt == self.retry.max_attempts {
        break;
      }
      let mut delay = self.retry.delay(request_id, attempt, server_max_retry);
      if let Some(suggested) = server_suggestion {
        delay = delay.max(suggested.min(server_max_retry).min(self.retry.max_delay));
      }
      warn!(
        operation,
        request_id,
        attempt,
        ?delay,
        "retrying idempotent coordinator request"
      );
      tokio::select! {
        () = cancellation.cancelled() => return Err(CoordinatorError::Cancelled),
        () = sleep(delay) => {}
      }
    }
    Err(CoordinatorError::RetriesExhausted {
      operation,
      attempts: self.retry.max_attempts,
      last: Box::new(last.unwrap_or_else(|| invalid("retry loop completed without an error"))),
    })
  }

  fn endpoint(&self, path: &[&str]) -> Result<Url, CoordinatorError> {
    let mut url = self.base_url.clone();
    let mut segments = url
      .path_segments_mut()
      .map_err(|_| invalid("server_url cannot contain path segments"))?;
    segments.pop_if_empty();
    for segment in path {
      segments.push(segment);
    }
    drop(segments);
    Ok(url)
  }

  fn authorization(&self) -> Result<header::HeaderValue, CoordinatorError> {
    self
      .authorization
      .read()
      .map(|authorization| authorization.clone())
      .map_err(|_| invalid("coordinator credential state is unavailable"))
  }

  fn promote_registration_credential(&self, registration_id: &str) -> Result<(), CoordinatorError> {
    let current = self.authorization()?;
    let token = current
      .to_str()
      .map_err(|_| invalid("coordinator credential state is invalid"))?
      .strip_prefix("Bearer ")
      .ok_or_else(|| invalid("coordinator credential state is invalid"))?;
    let credential = match AgentCredentialToken::parse(token) {
      Ok(credential) => credential,
      Err(_) => return Ok(()),
    };
    let promoted = credential
      .promote(registration_id)
      .map_err(|_| invalid("registration credential identity is invalid"))?;
    let encoded = promoted.encode();
    persist_credential(&self.credential_file, encoded.as_str())?;
    let mut promoted = header::HeaderValue::from_str(&format!("Bearer {}", encoded.as_str()))
      .map_err(|_| invalid("registration credential cannot be represented as an HTTP bearer token"))?;
    promoted.set_sensitive(true);
    *self
      .authorization
      .write()
      .map_err(|_| invalid("coordinator credential state is unavailable"))? = promoted;
    Ok(())
  }
}

fn persist_credential(path: &Path, credential: &str) -> Result<(), CoordinatorError> {
  let parent = path
    .parent()
    .ok_or_else(|| invalid("credential file has no parent directory"))?;
  open_regular_file_no_follow(path).map_err(|source| CoordinatorError::Credential {
    path: path.to_owned(),
    source,
  })?;
  for protected in [parent, path] {
    validate_private_access(protected).map_err(|source| CoordinatorError::Credential {
      path: protected.to_owned(),
      source,
    })?;
    validate_trusted_owner(protected).map_err(|source| CoordinatorError::Credential {
      path: protected.to_owned(),
      source,
    })?;
  }
  validate_trusted_directory_chain(parent).map_err(|source| CoordinatorError::Credential {
    path: parent.to_owned(),
    source,
  })?;

  let mut staged = tempfile::NamedTempFile::new_in(parent).map_err(|source| CoordinatorError::Credential {
    path: parent.to_owned(),
    source,
  })?;
  validate_private_access(staged.path()).map_err(|source| CoordinatorError::Credential {
    path: staged.path().to_owned(),
    source,
  })?;
  validate_trusted_owner(staged.path()).map_err(|source| CoordinatorError::Credential {
    path: staged.path().to_owned(),
    source,
  })?;
  staged
    .write_all(credential.as_bytes())
    .and_then(|()| staged.write_all(b"\n"))
    .and_then(|()| staged.as_file_mut().sync_all())
    .map_err(|source| CoordinatorError::Credential {
      path: path.to_owned(),
      source,
    })?;
  staged.persist(path).map_err(|error| CoordinatorError::Credential {
    path: path.to_owned(),
    source: error.error,
  })?;
  open_regular_file_no_follow(path).map_err(|source| CoordinatorError::Credential {
    path: path.to_owned(),
    source,
  })?;
  validate_private_access(path).map_err(|source| CoordinatorError::Credential {
    path: path.to_owned(),
    source,
  })?;
  validate_trusted_owner(path).map_err(|source| CoordinatorError::Credential {
    path: path.to_owned(),
    source,
  })?;
  Ok(())
}

/// Loads a bounded no-follow PEM bundle for coordinator-adjacent HTTPS clients.
pub fn load_additional_root_certificates(path: Option<&Path>) -> Result<Vec<reqwest::Certificate>, CoordinatorError> {
  let Some(path) = path else {
    return Ok(Vec::new());
  };
  let pem = read_bounded_regular_file(path, crate::MAX_ADDITIONAL_CA_CERTIFICATE_BYTES)
    .map_err(|error| invalid(format!("TLS CA file cannot be read safely: {error}")))?;
  if pem.is_empty() {
    return Err(invalid("TLS CA file must be non-empty"));
  }
  let certificates = reqwest::Certificate::from_pem_bundle(&pem)
    .map_err(|_| invalid("TLS CA file is not a valid PEM certificate bundle"))?;
  if certificates.is_empty() {
    return Err(invalid("TLS CA file is not a valid PEM certificate bundle"));
  }
  Ok(certificates)
}

#[async_trait]
impl CoordinatorClient for HttpCoordinatorClient {
  async fn register(
    &self,
    inventory: &AgentInventory,
    cancellation: CancellationToken,
  ) -> Result<Registration, CoordinatorError> {
    inventory.validate()?;
    let request_id = request_id();
    let request = RegisterAgentRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.clone(),
      inventory: inventory.clone(),
    };
    request.validate()?;
    let response: RegisterAgentResponse = self
      .post(
        PostCall {
          operation: "register agent",
          path: &["api", "v1", "agents", "register"],
          request_id: &request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: self.retry.max_delay,
          cancellation,
        },
        &request,
      )
      .await?;
    response.validate(&request_id, inventory.execution_contract)?;
    let execution_contract_version = response
      .execution_contract_version
      .unwrap_or(octacity_protocol::EXECUTION_CONTRACT_V1);
    self.promote_registration_credential(&response.registration_id)?;
    Ok(Registration {
      agent_id: inventory.agent_id.clone(),
      registration_id: response.registration_id,
      execution_contract_version,
      max_retry_delay: Duration::from_millis(response.max_retry_delay_ms).min(self.retry.max_delay),
    })
  }

  async fn acquire_lease(
    &self,
    registration: &Registration,
    wait: Duration,
    lease_safety_margin: Duration,
    accept_jobs: bool,
    snapshot: &octacity_protocol::HostSnapshot,
    cancellation: CancellationToken,
  ) -> Result<AcquireLeaseResponse, CoordinatorError> {
    registration.validate()?;
    if wait.is_zero() || wait.as_secs() == 0 {
      return Err(invalid("lease poll wait must be at least one second"));
    }
    let request_id = request_id();
    let request = AcquireLeaseRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.clone(),
      registration_id: registration.registration_id.clone(),
      wait_seconds: wait.as_secs(),
      accept_jobs,
      snapshot: snapshot.clone(),
    };
    request.validate()?;
    let operation_timeout = wait
      .checked_add(self.request_timeout)
      .ok_or_else(|| invalid("lease poll timeout is too large"))?;
    let response: AcquireLeaseResponse = self
      .post(
        PostCall {
          operation: "acquire lease",
          path: &["api", "v1", "agents", &registration.agent_id, "leases:acquire"],
          request_id: &request_id,
          operation_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        &request,
      )
      .await?;
    if let Err(error) = response.validate(&request_id, unix_now()?, lease_safety_margin.as_secs())
      && !matches!(
        &error,
        octacity_protocol::CoordinatorProtocolError::AssignmentExpired(_)
      )
    {
      return Err(error.into());
    }
    // An expired but well-formed response must still reach the signature owner
    // so it can authenticate the intent and explicitly decline execution.
    Ok(response)
  }

  async fn heartbeat(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    snapshot: &HostSnapshot,
    capacity: &HostCapacity,
    lease_safety_margin: Duration,
    cancellation: CancellationToken,
  ) -> Result<HeartbeatDirective, CoordinatorError> {
    registration.validate()?;
    snapshot.validate(capacity)?;
    let request_id = request_id();
    let request = HeartbeatRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.clone(),
      registration_id: registration.registration_id.clone(),
      lease: lease.into(),
      snapshot: snapshot.clone(),
    };
    request.validate(capacity)?;
    let response: HeartbeatResponse = self
      .post(
        PostCall {
          operation: "heartbeat lease",
          path: &["api", "v1", "leases", &lease.lease_id, "heartbeat"],
          request_id: &request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        &request,
      )
      .await?;
    response.validate(&request_id, unix_now()?, lease_safety_margin.as_secs())?;
    Ok(response.directive)
  }

  async fn append_events(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    events: &[AttemptEventEnvelope],
    cancellation: CancellationToken,
  ) -> Result<AppendEventsResponse, CoordinatorError> {
    registration.validate()?;
    let request_id = request_id();
    let mut request = AppendEventsRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.clone(),
      registration_id: registration.registration_id.clone(),
      lease: lease.into(),
      events: events.to_vec(),
    };
    request.validate()?;
    // The durable spool may retain a larger batch (including from an older
    // installation). Send only a contiguous prefix that fits the actual API
    // ingress, leaving the remainder unacknowledged for the next delivery pass.
    let maximum = self.max_body_bytes.min(MAX_AGENT_REQUEST_BODY_BYTES);
    let pending = std::mem::take(&mut request.events);
    let mut bytes = serde_json::to_vec(&request)
      .map_err(|source| CoordinatorError::Encode {
        operation: "append job events",
        source: Box::new(source),
      })?
      .len();
    for event in pending {
      let encoded = serde_json::to_vec(&event).map_err(|source| CoordinatorError::Encode {
        operation: "append job events",
        source: Box::new(source),
      })?;
      bytes = bytes
        .saturating_add(encoded.len())
        .saturating_add(usize::from(!request.events.is_empty()));
      if bytes > maximum {
        break;
      }
      request.events.push(event);
    }
    if request.events.is_empty() {
      return Err(CoordinatorError::RequestTooLarge {
        operation: "append job events",
        maximum,
      });
    }
    let first = request
      .events
      .first()
      .expect("validated non-empty batch")
      .stream_sequence;
    let last = request
      .events
      .last()
      .expect("validated non-empty batch")
      .stream_sequence;
    let response: AppendEventsResponse = self
      .post(
        PostCall {
          operation: "append job events",
          path: &["api", "v1", "leases", &lease.lease_id, "events:append"],
          request_id: &request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        &request,
      )
      .await?;
    response.validate(&request_id, first, last)?;
    Ok(response)
  }

  async fn complete_lease(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    completion: &CompleteLeaseRequest,
    cancellation: CancellationToken,
  ) -> Result<(), CoordinatorError> {
    registration.validate()?;
    completion.validate()?;
    if completion.registration_id != registration.registration_id || completion.lease != lease.into() {
      return Err(invalid("completion does not match its registration and lease"));
    }
    let response: CompleteLeaseResponse = self
      .post(
        PostCall {
          operation: "complete lease",
          path: &["api", "v1", "leases", &lease.lease_id, "complete"],
          request_id: &completion.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        completion,
      )
      .await?;
    response.validate(&completion.request_id, &completion.completion_id)?;
    Ok(())
  }
}

#[async_trait]
impl ToolActionCoordinator for HttpCoordinatorClient {
  async fn scoped_validation(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    request: &ScopedValidationRequest,
    cancellation: CancellationToken,
  ) -> Result<ScopedValidationResponse, CoordinatorError> {
    registration.validate()?;
    request.validate()?;
    if request.registration_id != registration.registration_id || request.lease != lease.into() {
      return Err(invalid(
        "scoped validation request does not match its registration and lease",
      ));
    }
    let response: ScopedValidationResponse = self
      .post(
        PostCall {
          operation: "scoped validation",
          path: &["api", "v1", "leases", &lease.lease_id, "scoped-validation"],
          request_id: &request.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        request,
      )
      .await?;
    response.validate(&request.request_id)?;
    Ok(response)
  }

  async fn authorize_tool_action(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    request: &AuthorizeToolActionRequest,
    cancellation: CancellationToken,
  ) -> Result<AuthorizeToolActionResponse, CoordinatorError> {
    registration.validate()?;
    request.validate()?;
    if request.registration_id != registration.registration_id || request.lease != lease.into() {
      return Err(invalid("tool-action request does not match its registration and lease"));
    }
    let response: AuthorizeToolActionResponse = self
      .post(
        PostCall {
          operation: "authorize tool action",
          path: &["api", "v1", "leases", &lease.lease_id, "tool-actions:authorize"],
          request_id: &request.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        request,
      )
      .await?;
    response.validate(request)?;
    Ok(response)
  }
}

#[async_trait]
impl OutputUploadCoordinator for HttpCoordinatorClient {
  async fn begin_output_upload(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    request: &BeginOutputUploadRequest,
    cancellation: CancellationToken,
  ) -> Result<BeginOutputUploadResponse, CoordinatorError> {
    registration.validate()?;
    request.validate()?;
    if request.registration_id != registration.registration_id || request.lease != lease.into() {
      return Err(invalid("output upload does not match its registration and lease"));
    }
    let response: BeginOutputUploadResponse = self
      .post(
        PostCall {
          operation: "begin output upload",
          path: &["api", "v1", "leases", &lease.lease_id, "artifacts:begin"],
          request_id: &request.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        request,
      )
      .await?;
    response.validate(&request.request_id, unix_now()?)?;
    Ok(response)
  }

  async fn complete_output_upload(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    request: &CompleteOutputUploadRequest,
    cancellation: CancellationToken,
  ) -> Result<(), CoordinatorError> {
    registration.validate()?;
    request.validate()?;
    if request.registration_id != registration.registration_id || request.lease != lease.into() {
      return Err(invalid("output completion does not match its registration and lease"));
    }
    let response: CompleteOutputUploadResponse = self
      .post(
        PostCall {
          operation: "complete output upload",
          path: &["api", "v1", "leases", &lease.lease_id, "artifacts:complete"],
          request_id: &request.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        request,
      )
      .await?;
    response.validate(&request.request_id, &request.upload_id)?;
    Ok(())
  }
}

#[async_trait]
impl CacheSessionCoordinator for HttpCoordinatorClient {
  async fn begin_cache_session(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    request: &BeginCacheSessionRequest,
    cancellation: CancellationToken,
  ) -> Result<BeginCacheSessionResponse, CoordinatorError> {
    registration.validate()?;
    request.validate()?;
    if request.registration_id != registration.registration_id || request.lease != lease.into() {
      return Err(invalid("cache session does not match its registration and lease"));
    }
    let response: BeginCacheSessionResponse = self
      .post(
        PostCall {
          operation: "begin cache session",
          path: &["api", "v1", "leases", &lease.lease_id, "cache:begin"],
          request_id: &request.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        request,
      )
      .await?;
    response.validate(&request.request_id, unix_now()?)?;
    Ok(response)
  }

  async fn revoke_cache_session(
    &self,
    registration: &Registration,
    lease: &LeaseAssignment,
    request: &RevokeCacheSessionRequest,
    cancellation: CancellationToken,
  ) -> Result<(), CoordinatorError> {
    registration.validate()?;
    request.validate()?;
    if request.registration_id != registration.registration_id || request.lease != lease.into() {
      return Err(invalid("cache revocation does not match its registration and lease"));
    }
    let response: RevokeCacheSessionResponse = self
      .post(
        PostCall {
          operation: "revoke cache session",
          path: &["api", "v1", "leases", &lease.lease_id, "cache:revoke"],
          request_id: &request.request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        request,
      )
      .await?;
    response.validate(&request.request_id, &request.session_id)?;
    Ok(())
  }
}

#[async_trait]
impl AgentTelemetryCoordinator for HttpCoordinatorClient {
  async fn ingest_agent_telemetry(
    &self,
    registration: &Registration,
    samples: &[AgentTelemetrySample],
    cancellation: CancellationToken,
  ) -> Result<IngestAgentTelemetryResponse, CoordinatorError> {
    registration.validate()?;
    let request_id = request_id();
    let request = IngestAgentTelemetryRequest {
      protocol_version: COORDINATOR_PROTOCOL_VERSION,
      request_id: request_id.clone(),
      registration_id: registration.registration_id.clone(),
      samples: samples.to_vec(),
    };
    request.validate()?;
    let response: IngestAgentTelemetryResponse = self
      .post(
        PostCall {
          operation: "ingest agent telemetry",
          path: &["api", "v1", "agents", "telemetry:ingest"],
          request_id: &request_id,
          operation_timeout: self.request_timeout,
          server_max_retry: registration.max_retry_delay,
          cancellation,
        },
        &request,
      )
      .await?;
    response.validate(&request_id, request.samples.len())?;
    Ok(response)
  }
}

async fn read_bounded(
  operation: &'static str,
  response: &mut reqwest::Response,
  maximum: usize,
  deadline: Instant,
  cancellation: &CancellationToken,
) -> Result<Vec<u8>, CoordinatorError> {
  if response.content_length().is_some_and(|length| length > maximum as u64) {
    return Err(CoordinatorError::ResponseTooLarge { operation, maximum });
  }
  let mut bytes = Vec::new();
  loop {
    let chunk = tokio::select! {
      () = cancellation.cancelled() => return Err(CoordinatorError::Cancelled),
      result = timeout_at(deadline, response.chunk()) => match result {
        Err(_) => return Err(CoordinatorError::TimedOut { operation }),
        Ok(result) => result.map_err(|source| CoordinatorError::Transport {
          operation,
          source: Box::new(source),
        })?,
      },
    };
    let Some(chunk) = chunk else {
      return Ok(bytes);
    };
    if bytes.len().saturating_add(chunk.len()) > maximum {
      return Err(CoordinatorError::ResponseTooLarge { operation, maximum });
    }
    bytes.extend_from_slice(&chunk);
  }
}

fn read_credential(path: &std::path::Path) -> Result<String, CoordinatorError> {
  let file = fs::File::open(path).map_err(|source| CoordinatorError::Credential {
    path: path.to_owned(),
    source,
  })?;
  let mut credential = String::new();
  file
    .take(MAX_CREDENTIAL_BYTES + 1)
    .read_to_string(&mut credential)
    .map_err(|source| CoordinatorError::Credential {
      path: path.to_owned(),
      source,
    })?;
  if credential.len() as u64 > MAX_CREDENTIAL_BYTES {
    return Err(invalid(format!(
      "credential file exceeds the {MAX_CREDENTIAL_BYTES}-byte limit"
    )));
  }
  let credential = credential.trim_end_matches(['\r', '\n']);
  if credential.is_empty() || credential.chars().any(char::is_whitespace) {
    return Err(invalid("credential must not be empty or contain whitespace"));
  }
  Ok(credential.to_owned())
}

fn request_id() -> String {
  Uuid::new_v4().simple().to_string()
}

fn retryable_status(status: StatusCode) -> bool {
  matches!(
    status,
    StatusCode::REQUEST_TIMEOUT
      | StatusCode::TOO_EARLY
      | StatusCode::TOO_MANY_REQUESTS
      | StatusCode::INTERNAL_SERVER_ERROR
      | StatusCode::BAD_GATEWAY
      | StatusCode::SERVICE_UNAVAILABLE
      | StatusCode::GATEWAY_TIMEOUT
  )
}

fn retry_after(headers: &header::HeaderMap) -> Option<Duration> {
  headers
    .get(header::RETRY_AFTER)
    .and_then(|value| value.to_str().ok())
    .and_then(|value| value.parse::<u64>().ok())
    .map(Duration::from_secs)
}

fn is_loopback_host(host: &str) -> bool {
  matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1")
}
