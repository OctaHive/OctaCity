use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use octacity_artifact_store::LogChunkStore;
use octacity_observability::{ErrorClass, Operation, ServerOperationMetric};
use octacity_protocol::{AgentCredentialToken, AppendEventsRequest, CompleteLeaseRequest, JobCompletionStatus};
use octacity_server_domain::EntityKind;
use octacity_server_job::JobFailureClass;
use octacity_server_store::{
  AppendJobEvents, DurableJobEvent, EventSequence, IdempotencyKey, JobCompletion, JobCompletionKind, JobEventKind,
  JobExecutionStore, OrphanLogChunkStore, StageOrphanLogChunk, StoreError,
};
use thiserror::Error;

use crate::operations::log_archive::{LogRedactor, durable_event_kind, map_log_store_error, prepare_log_archive};
use crate::{AgentOperation, AgentRegistrationError, AgentRegistrationUseCases, agents::agent_lease};

/// Complete transport-independent input for one event append.
#[derive(Clone, Debug)]
pub struct AppendAgentEventsInput {
  /// Lease identity selected by the route.
  pub route_lease_id: String,
  /// Shared protocol request body.
  pub request: AppendEventsRequest,
  /// Current registration bearer.
  pub credential: AgentCredentialToken,
  /// Server-observed request arrival time.
  pub observed_at_unix_ms: i64,
}

/// Complete transport-independent input for one terminal completion.
#[derive(Clone, Debug)]
pub struct CompleteAgentLeaseInput {
  /// Lease identity selected by the route.
  pub route_lease_id: String,
  /// Shared protocol request body.
  pub request: CompleteLeaseRequest,
  /// Current registration bearer.
  pub credential: AgentCredentialToken,
  /// Server-observed request arrival time.
  pub observed_at_unix_ms: i64,
}

/// Application boundary used by durable Agent event and completion routes.
#[async_trait]
pub trait AgentExecutionUseCases: Send + Sync {
  /// Appends one contiguous fenced event batch and returns its durable cursor.
  async fn append_events(&self, input: AppendAgentEventsInput) -> Result<u64, AgentExecutionError>;

  /// Commits terminal state after the declared event cursor is durable.
  async fn complete_lease(&self, input: CompleteAgentLeaseInput) -> Result<(), AgentExecutionError>;
}

/// Authenticated completion context for server-owned output derivation.
/// Publication must still validate the current Lease fence in the authoritative
/// store before each effect; registration authentication alone grants no writes.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentOutputFinalization {
  /// Exact Agent, registration epoch and Lease authority from this request.
  pub lease: octacity_server_store::LeaseAccess,
  /// Leased Job whose installed output policy must be resolved independently.
  pub job_id: octacity_server_domain::JobId,
  /// Attempt echoed by the authenticated Lease request.
  pub attempt: octacity_server_domain::AttemptNumber,
  /// Server-observed completion arrival time, never an Agent timestamp.
  pub observed_at: octacity_server_domain::Timestamp,
}

/// Optional server-owned publication before a Job can become successful.
/// Implementations select only installed immutable policies, remain idempotent
/// across completion retries, and leave unrelated ordinary Jobs unchanged.
#[async_trait]
pub trait AgentOutputFinalizer: Send + Sync {
  /// Derives and publishes required outputs under the still-current Lease.
  async fn finalize(&self, input: AgentOutputFinalization) -> Result<(), AgentExecutionError>;
}

/// Store-backed event ingestion and terminal completion service.
pub struct AgentExecutionService<S> {
  registrations: Arc<dyn AgentRegistrationUseCases>,
  store: Arc<S>,
  log_objects: Option<Arc<dyn LogChunkStore>>,
  log_redactor: LogRedactor,
  orphan_cleanup_grace: Duration,
  output_finalizer: Option<Arc<dyn AgentOutputFinalizer>>,
}

impl<S> AgentExecutionService<S> {
  /// Creates a service from current-registration authority and the atomic Job store.
  pub fn new(registrations: Arc<dyn AgentRegistrationUseCases>, store: Arc<S>) -> Self {
    Self {
      registrations,
      store,
      log_objects: None,
      log_redactor: LogRedactor::default(),
      orphan_cleanup_grace: Duration::ZERO,
      output_finalizer: None,
    }
  }

  /// Creates a service that archives and verifies stdout/stderr before acknowledgement.
  pub fn with_log_archive(
    registrations: Arc<dyn AgentRegistrationUseCases>,
    store: Arc<S>,
    log_objects: Arc<dyn LogChunkStore>,
    log_redactor: LogRedactor,
    orphan_cleanup_grace: Duration,
  ) -> Self {
    Self {
      registrations,
      store,
      log_objects: Some(log_objects),
      log_redactor,
      orphan_cleanup_grace,
      output_finalizer: None,
    }
  }

  /// Installs output derivation before successful completion. Failed execution
  /// bypasses publication so a storage outage cannot prevent failure settlement.
  #[must_use]
  pub fn with_output_finalizer(mut self, finalizer: Arc<dyn AgentOutputFinalizer>) -> Self {
    self.output_finalizer = Some(finalizer);
    self
  }
}

#[async_trait]
impl<S> AgentExecutionUseCases for AgentExecutionService<S>
where
  S: JobExecutionStore + OrphanLogChunkStore + 'static,
{
  async fn append_events(&self, input: AppendAgentEventsInput) -> Result<u64, AgentExecutionError> {
    input
      .request
      .validate()
      .map_err(|_| AgentExecutionError::InvalidRequest)?;
    let context = agent_lease::authorize_operation(
      self.registrations.as_ref(),
      AgentOperation::AppendEvents,
      &input.route_lease_id,
      &input.request.lease,
      &input.request.registration_id,
      input.credential,
      input.observed_at_unix_ms,
    )
    .await
    .map_err(AgentExecutionError::from)?;
    let accepted_at = context.observed_at;
    let lease = context.lease;
    let has_log_output = input.request.events.iter().any(|envelope| {
      matches!(
        &envelope.kind,
        octacity_protocol::AttemptEventKind::Runner { event }
          if event.data.get("type").and_then(serde_json::Value::as_str) == Some("output")
      )
    });
    let durable_through = if has_log_output {
      self
        .store
        .prepare_job_event_append(lease.access, accepted_at)
        .await?
        .durable_through
    } else {
      0
    };
    let prepared = prepare_log_archive(input.request.events, durable_through, lease.job_id, &self.log_redactor)?;
    if !prepared.chunks.is_empty() {
      let objects = self.log_objects.as_ref().ok_or(AgentExecutionError::Unavailable)?;
      let cleanup_after = accepted_at
        .unix_millis()
        .checked_add(
          i64::try_from(self.orphan_cleanup_grace.as_millis()).map_err(|_| AgentExecutionError::Unavailable)?,
        )
        .and_then(|value| octacity_server_domain::Timestamp::from_unix_millis(value).ok())
        .ok_or(AgentExecutionError::Unavailable)?;
      for (manifest, _) in &prepared.chunks {
        self
          .store
          .stage_orphan_log_chunk(StageOrphanLogChunk {
            job_id: lease.job_id,
            manifest: manifest.clone(),
            cleanup_after,
          })
          .await?;
      }
      for (manifest, bytes) in &prepared.chunks {
        objects
          .put_verified(manifest, bytes.clone())
          .await
          .map_err(map_log_store_error)?;
      }
    }
    let log_chunks: Vec<_> = prepared.chunks.iter().map(|(manifest, _)| manifest.clone()).collect();
    let events = prepared
      .events
      .into_iter()
      .map(|event| {
        let sequence = EventSequence::new(event.stream_sequence).map_err(|_| AgentExecutionError::InvalidRequest)?;
        let occurred_at =
          agent_lease::timestamp(event.occurred_at_unix_ms).map_err(|()| AgentExecutionError::InvalidRequest)?;
        let kind = durable_event_kind(&event);
        let kind = JobEventKind::new(kind).map_err(|_| AgentExecutionError::InvalidRequest)?;
        let payload = serde_json::to_value(event.kind).map_err(|_| AgentExecutionError::InvalidRequest)?;
        DurableJobEvent::new(sequence, kind, occurred_at, payload).map_err(|_| AgentExecutionError::InvalidRequest)
      })
      .collect::<Result<Vec<_>, _>>()?;
    let submitted_through = events
      .last()
      .expect("the shared protocol validates a non-empty event batch")
      .sequence()
      .get();
    let request = AppendJobEvents::new(lease.access, events, accepted_at)?.with_log_chunks(log_chunks)?;
    let outcome = self.store.append_job_events(request).await?;
    Ok(outcome.acknowledged_through.get().min(submitted_through))
  }

  async fn complete_lease(&self, input: CompleteAgentLeaseInput) -> Result<(), AgentExecutionError> {
    crate::operations::telemetry::observe(
      ServerOperationMetric::Orchestration,
      Operation::Complete,
      async {
        input
          .request
          .validate()
          .map_err(|_| AgentExecutionError::InvalidRequest)?;
        let context = agent_lease::authorize_operation(
          self.registrations.as_ref(),
          AgentOperation::Complete,
          &input.route_lease_id,
          &input.request.lease,
          &input.request.registration_id,
          input.credential,
          input.observed_at_unix_ms,
        )
        .await
        .map_err(AgentExecutionError::from)?;
        let completed_at = context.observed_at;
        let lease = context.lease;
        let not_started = input.request.status == JobCompletionStatus::NotStarted;
        let final_sequence = if not_started {
          None
        } else {
          Some(EventSequence::new(input.request.last_event_sequence).map_err(|_| AgentExecutionError::InvalidRequest)?)
        };
        let completion_id =
          IdempotencyKey::new(input.request.completion_id).map_err(|_| AgentExecutionError::InvalidRequest)?;
        let kind = match input.request.status {
          JobCompletionStatus::Succeeded => JobCompletionKind::Succeeded,
          JobCompletionStatus::Failed => JobCompletionKind::Failed(JobFailureClass::Execution),
          JobCompletionStatus::TimedOut => JobCompletionKind::TimedOut,
          JobCompletionStatus::InfrastructureFailed | JobCompletionStatus::NotStarted => {
            JobCompletionKind::Failed(JobFailureClass::Infrastructure)
          }
          JobCompletionStatus::Cancelled => JobCompletionKind::Cancelled,
        };
        if input.request.status == JobCompletionStatus::Succeeded
          && let Some(finalizer) = &self.output_finalizer
        {
          finalizer
            .finalize(AgentOutputFinalization {
              lease: lease.access,
              job_id: lease.job_id,
              attempt: lease.attempt,
              observed_at: completed_at,
            })
            .await?;
        }
        let completion = JobCompletion {
          completion_id,
          lease: lease.access,
          final_sequence,
          kind,
          execution: input.request.execution,
          completed_at,
        };
        if not_started {
          self.store.fail_lease_assignment(completion).await?;
        } else {
          self.store.complete_job(completion).await?;
        }
        Ok(())
      },
      |error| match error {
        AgentExecutionError::InvalidRequest
        | AgentExecutionError::CredentialRejected
        | AgentExecutionError::EventGap { .. }
        | AgentExecutionError::EventsMissing { .. } => crate::operations::telemetry::rejected(ErrorClass::Invalid),
        AgentExecutionError::Fenced => crate::operations::telemetry::rejected(ErrorClass::Fenced),
        AgentExecutionError::Expired => crate::operations::telemetry::rejected(ErrorClass::Expired),
        AgentExecutionError::Conflict => crate::operations::telemetry::rejected(ErrorClass::Conflict),
        AgentExecutionError::Unavailable => crate::operations::telemetry::failed(ErrorClass::Unavailable),
      },
    )
    .await
  }
}

/// Stable failures understood by the Agent event and completion adapter.
#[derive(Clone, Debug, Eq, Error, PartialEq)]
pub enum AgentExecutionError {
  /// The route, shared DTO, event content, or timestamp is invalid.
  #[error("invalid Agent execution request")]
  InvalidRequest,
  /// The registration bearer was rejected.
  #[error("agent credential rejected")]
  CredentialRejected,
  /// The registration or Lease no longer owns the Job.
  #[error("lease is fenced")]
  Fenced,
  /// The current Lease reached its authoritative deadline.
  #[error("lease is expired")]
  Expired,
  /// An event range begins after the next required sequence.
  #[error("event gap: expected {expected}, received {actual}")]
  EventGap {
    /// Next durable sequence required by the server.
    expected: u64,
    /// First new sequence supplied by the Agent.
    actual: u64,
  },
  /// Completion raced ahead of the declared durable event cursor.
  #[error("events missing: durable through {durable_through}, required {required}")]
  EventsMissing {
    /// Greatest sequence durable at the completion transaction.
    durable_through: u64,
    /// Final sequence required by the Agent.
    required: u64,
  },
  /// Durable state conflicts with an earlier append or completion.
  #[error("Agent execution request conflicts with durable state")]
  Conflict,
  /// The authoritative operation could not safely complete.
  #[error("Agent execution service unavailable")]
  Unavailable,
}

impl From<AgentRegistrationError> for AgentExecutionError {
  fn from(value: AgentRegistrationError) -> Self {
    match value {
      AgentRegistrationError::InvalidRequest => Self::InvalidRequest,
      AgentRegistrationError::CredentialRejected => Self::CredentialRejected,
      AgentRegistrationError::Fenced => Self::Fenced,
      AgentRegistrationError::Unavailable => Self::Unavailable,
    }
  }
}

impl From<agent_lease::AuthorizationError> for AgentExecutionError {
  fn from(value: agent_lease::AuthorizationError) -> Self {
    match value {
      agent_lease::AuthorizationError::InvalidRequest => Self::InvalidRequest,
      agent_lease::AuthorizationError::Registration(error) => error.into(),
    }
  }
}

impl From<StoreError> for AgentExecutionError {
  fn from(value: StoreError) -> Self {
    match value {
      StoreError::InvalidInput { .. } => Self::InvalidRequest,
      StoreError::CredentialRejected => Self::CredentialRejected,
      StoreError::Fenced { .. } => Self::Fenced,
      StoreError::Expired { .. } => Self::Expired,
      StoreError::EventGap { expected, actual, .. } => Self::EventGap { expected, actual },
      StoreError::EventsMissing {
        durable_through,
        required,
        ..
      } => Self::EventsMissing {
        durable_through,
        required,
      },
      StoreError::Conflict {
        entity: EntityKind::Job,
      }
      | StoreError::Duplicate {
        entity: EntityKind::Job,
      } => Self::Conflict,
      StoreError::NotFound { .. }
      | StoreError::Conflict { .. }
      | StoreError::Duplicate { .. }
      | StoreError::Unavailable
      | StoreError::CapacityUnavailable
      | StoreError::FactoryRunLimitReached { .. }
      | StoreError::ProjectTextInProgress => Self::Unavailable,
    }
  }
}

#[cfg(test)]
mod tests {
  use std::{
    collections::BTreeMap,
    future::Future,
    sync::{
      Mutex,
      atomic::{AtomicBool, Ordering},
    },
    task::{Context, Poll, Waker},
  };

  use base64::{Engine as _, engine::general_purpose::STANDARD};
  use octacity_artifact_store::{LogChunkStoreError, LogChunkWrite};
  use octacity_protocol::{
    AgentLifecycleEvent, AttemptEventEnvelope, AttemptEventKind, COORDINATOR_PROTOCOL_VERSION, ExecutionEvidenceV2,
    ExecutionMode, ExecutionProviderId, ExecutionTargetV2, JobLifecycleState, LeaseFence as ProtocolLeaseFence,
    PlatformArchitecture, PlatformOs, PlatformSpec, RunnerEventPayload, guarantees_for,
  };
  use octacity_server_domain::{AgentId, JobId, LeaseId, LogChunkId, PoolId};
  use octacity_server_orchestrator::{AttemptState, BuildState};
  use octacity_server_store::{
    AppendJobEventsOutcome, CompletionDisposition, JobClaim, JobClaimOutcome, JobEventAppendPreparation, LeaseAccess,
    LogChunkManifest, MutationDisposition, RegistrationEpoch,
  };
  use uuid::Uuid;

  use super::*;
  use crate::AuthorizeAgentInput;

  struct RegistrationStub {
    operations: Mutex<Vec<AgentOperation>>,
  }

  #[async_trait]
  impl AgentRegistrationUseCases for RegistrationStub {
    async fn register(
      &self,
      _input: crate::AgentRegistrationInput,
    ) -> Result<crate::AgentRegistrationOutcome, AgentRegistrationError> {
      unreachable!("execution routes do not register Agents")
    }

    async fn authorize(&self, input: AuthorizeAgentInput) -> Result<crate::AuthorizedAgent, AgentRegistrationError> {
      self.operations.lock().unwrap().push(input.operation);
      Ok(crate::AuthorizedAgent::for_test(
        AgentId::from_uuid(Uuid::from_u128(1)).unwrap(),
        RegistrationEpoch::new(7).unwrap(),
        PoolId::from_uuid(Uuid::from_u128(2)).unwrap(),
        octacity_protocol::HostCapacity {
          logical_cpu_count: 1,
          total_memory_bytes: 1,
          work_disk_total_bytes: 1,
          state_disk_total_bytes: 1,
          virtualization_available: false,
        },
        false,
        input.operation,
      ))
    }
  }

  #[derive(Default)]
  struct RecordingStore {
    appends: Mutex<Vec<AppendJobEvents>>,
    completions: Mutex<Vec<JobCompletion>>,
    staged_orphans: Mutex<Vec<StageOrphanLogChunk>>,
    fail_append: AtomicBool,
    rejected_assignment: AtomicBool,
  }

  #[async_trait]
  impl JobExecutionStore for RecordingStore {
    async fn claim_ready_job(&self, _request: JobClaim) -> Result<JobClaimOutcome, StoreError> {
      unreachable!("execution routes do not place Jobs")
    }

    async fn append_job_events(&self, request: AppendJobEvents) -> Result<AppendJobEventsOutcome, StoreError> {
      if self.fail_append.load(Ordering::Acquire) {
        return Err(StoreError::Unavailable);
      }
      let mut appends = self.appends.lock().unwrap();
      let inserted = usize::from(appends.is_empty());
      let acknowledged_through = if appends.is_empty() {
        request.events.last().unwrap().sequence()
      } else {
        EventSequence::new(3).unwrap()
      };
      appends.push(request);
      Ok(AppendJobEventsOutcome {
        acknowledged_through,
        inserted,
      })
    }

    async fn prepare_job_event_append(
      &self,
      _lease: LeaseAccess,
      _accepted_at: octacity_server_domain::Timestamp,
    ) -> Result<JobEventAppendPreparation, StoreError> {
      let durable_through = self
        .appends
        .lock()
        .unwrap()
        .last()
        .map_or(0, |request| request.events.last().unwrap().sequence().get());
      Ok(JobEventAppendPreparation { durable_through })
    }

    async fn complete_job(&self, request: JobCompletion) -> Result<CompletionDisposition, StoreError> {
      let failure_class = request.kind.failure_class();
      self.completions.lock().unwrap().push(request);
      Ok(CompletionDisposition {
        disposition: MutationDisposition::Applied,
        job_id: request_lease_job(),
        failure_class,
        ready_jobs: vec![JobId::from_uuid(Uuid::from_u128(6)).unwrap()],
        ready_pools: std::collections::BTreeSet::from([PoolId::from_uuid(Uuid::from_u128(7)).unwrap()]),
        skipped_jobs: Vec::new(),
        attempt_state: AttemptState::Succeeded,
        build_state: BuildState::Succeeded,
      })
    }

    async fn fail_lease_assignment(&self, request: JobCompletion) -> Result<CompletionDisposition, StoreError> {
      request.validate_assignment_failure()?;
      self.rejected_assignment.store(true, Ordering::Release);
      self.complete_job(request).await
    }
  }

  #[async_trait]
  impl OrphanLogChunkStore for RecordingStore {
    async fn stage_orphan_log_chunk(&self, request: StageOrphanLogChunk) -> Result<(), StoreError> {
      self.staged_orphans.lock().unwrap().push(request);
      Ok(())
    }

    async fn claim_orphan_log_chunks(
      &self,
      _request: octacity_server_store::ClaimOrphanLogChunks,
    ) -> Result<Vec<octacity_server_store::OrphanLogChunkClaim>, StoreError> {
      unreachable!("execution routes do not run orphan cleanup")
    }

    async fn complete_orphan_log_chunk(
      &self,
      _request: octacity_server_store::CompleteOrphanLogChunk,
    ) -> Result<(), StoreError> {
      unreachable!("execution routes do not run orphan cleanup")
    }

    async fn fail_orphan_log_chunk(
      &self,
      _request: octacity_server_store::FailOrphanLogChunk,
    ) -> Result<(), StoreError> {
      unreachable!("execution routes do not run orphan cleanup")
    }
  }

  #[derive(Default)]
  struct MemoryLogObjects {
    unavailable: AtomicBool,
    objects: Mutex<BTreeMap<LogChunkId, (LogChunkManifest, Vec<u8>)>>,
  }

  #[async_trait]
  impl LogChunkStore for MemoryLogObjects {
    async fn put_verified(
      &self,
      manifest: &LogChunkManifest,
      bytes: Vec<u8>,
    ) -> Result<LogChunkWrite, LogChunkStoreError> {
      if self.unavailable.load(Ordering::Acquire) {
        return Err(LogChunkStoreError::Unavailable);
      }
      manifest.verify(&bytes).map_err(|_| LogChunkStoreError::Integrity)?;
      let mut objects = self.objects.lock().unwrap();
      match objects.get(&manifest.chunk_id()) {
        Some((existing_manifest, existing_bytes)) if existing_manifest == manifest && existing_bytes == &bytes => {
          Ok(LogChunkWrite::AlreadyPresent)
        }
        Some(_) => Err(LogChunkStoreError::Integrity),
        None => {
          objects.insert(manifest.chunk_id(), (manifest.clone(), bytes));
          Ok(LogChunkWrite::Written)
        }
      }
    }

    async fn read_verified(&self, manifest: &LogChunkManifest) -> Result<Vec<u8>, LogChunkStoreError> {
      let objects = self.objects.lock().unwrap();
      let (_, bytes) = objects.get(&manifest.chunk_id()).ok_or(LogChunkStoreError::NotFound)?;
      manifest.verify(bytes).map_err(|_| LogChunkStoreError::Integrity)?;
      Ok(bytes.clone())
    }

    async fn delete_chunk(&self, manifest: &LogChunkManifest) -> Result<(), LogChunkStoreError> {
      self.objects.lock().unwrap().remove(&manifest.chunk_id());
      Ok(())
    }
  }

  #[test]
  fn lost_append_ack_rebuilds_the_same_durable_event_identity() {
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let service = AgentExecutionService::new(registrations.clone(), store.clone());
    let first = run_ready(service.append_events(append_input(2_000))).unwrap();
    let replay = run_ready(service.append_events(append_input(9_000))).unwrap();

    assert_eq!((first, replay), (1, 1));
    let appends = store.appends.lock().unwrap();
    assert_ne!(appends[0].accepted_at, appends[1].accepted_at);
    assert_eq!(appends[0].events, appends[1].events);
    assert_eq!(
      *registrations.operations.lock().unwrap(),
      [AgentOperation::AppendEvents, AgentOperation::AppendEvents]
    );
  }

  #[test]
  fn public_operation_replay_keeps_the_original_fenced_stream_and_observation_times() {
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let service = AgentExecutionService::new(registrations.clone(), store.clone());
    let mut input = append_input(2_000);
    input.request.events[0].kind = AttemptEventKind::Runner { event: octacity_protocol::RunnerEventPayload {
      schema_version:4, sequence:3, timestamp:"2026-10-20T08:00:00Z".to_owned(), category:"execution".to_owned(),
      data: serde_json::json!({"type":"progress", "run_id":2,"step_id":9,"command_id":"command-1",
        "progress":{"message":"Reported operation","observation":{"operation_id":"ab".repeat(32),"phase":"completed","observed_at_unix_ms":123,
          "operation":{"kind":"file","path":"src/lib.rs","change":"modified","failed":false}}}
      }).as_object().unwrap().clone(),
    }};
    let mut wrong_attempt = input.clone();
    wrong_attempt.request.events[0].attempt += 1;
    assert_eq!(
      run_ready(service.append_events(wrong_attempt)),
      Err(AgentExecutionError::InvalidRequest)
    );
    assert!(store.appends.lock().unwrap().is_empty());
    assert!(registrations.operations.lock().unwrap().is_empty());
    assert_eq!(run_ready(service.append_events(input.clone())), Ok(1));
    input.observed_at_unix_ms = 9_000;
    assert_eq!(run_ready(service.append_events(input)), Ok(1));
    let appends = store.appends.lock().unwrap();
    assert_eq!(appends[0].lease, appends[1].lease);
    assert_eq!(appends[0].events, appends[1].events);
    assert_eq!(appends[0].events[0].sequence().get(), 1);
    assert_eq!(appends[0].events[0].occurred_at().unix_millis(), 1_234);
    let retained: AttemptEventKind = serde_json::from_value(appends[0].events[0].payload().clone()).unwrap();
    let AttemptEventKind::Runner { event } = retained else {
      panic!("original runner observation lost");
    };
    assert_eq!(event.sequence, 3);
    assert_eq!(event.timestamp, "2026-10-20T08:00:00Z");
    assert_eq!(event.public_operation_observation().unwrap().observed_at_unix_ms, 123);
    assert!(
      appends.iter().all(|append| append.log_chunks.is_empty()),
      "metadata cannot fabricate a log body or chunk"
    );
  }

  #[test]
  fn stdout_is_redacted_and_verified_before_the_atomic_acknowledgement() {
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let objects = Arc::new(MemoryLogObjects::default());
    let service = AgentExecutionService::with_log_archive(
      registrations,
      store.clone(),
      objects.clone(),
      LogRedactor::new([b"private-token".to_vec()]).unwrap(),
      Duration::from_secs(60),
    );

    assert_eq!(run_ready(service.append_events(output_input())), Ok(2));
    let appends = store.appends.lock().unwrap();
    assert_eq!(appends[0].log_chunks.len(), 1);
    assert_eq!(appends[0].log_chunks[0].first_sequence(), 1);
    assert_eq!(appends[0].log_chunks[0].last_sequence(), 2);
    let payload = serde_json::to_string(appends[0].events[0].payload()).unwrap();
    assert!(!payload.contains("private-token"));
    let archived = objects.objects.lock().unwrap();
    let (_, bytes) = archived.get(&appends[0].log_chunks[0].chunk_id()).unwrap();
    assert!(!String::from_utf8_lossy(bytes).contains("private-token"));
  }

  #[test]
  fn object_outage_and_database_rollback_never_acknowledge_output() {
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let objects = Arc::new(MemoryLogObjects::default());
    let service = AgentExecutionService::with_log_archive(
      registrations,
      store.clone(),
      objects.clone(),
      LogRedactor::default(),
      Duration::from_secs(60),
    );

    objects.unavailable.store(true, Ordering::Release);
    assert_eq!(
      run_ready(service.append_events(output_input())),
      Err(AgentExecutionError::Unavailable)
    );
    assert!(store.appends.lock().unwrap().is_empty());
    objects.unavailable.store(false, Ordering::Release);
    store.fail_append.store(true, Ordering::Release);
    assert_eq!(
      run_ready(service.append_events(output_input())),
      Err(AgentExecutionError::Unavailable)
    );
    assert_eq!(objects.objects.lock().unwrap().len(), 1);
    assert!(
      !store.staged_orphans.lock().unwrap().is_empty(),
      "a rejected transaction must leave durable cleanup work"
    );
    assert!(store.appends.lock().unwrap().is_empty());
  }

  #[test]
  fn successful_completion_waits_for_fenced_output_finalization_and_can_retry() {
    struct Finalizer {
      fail: AtomicBool,
      calls: Mutex<Vec<AgentOutputFinalization>>,
      registrations: Arc<RegistrationStub>,
      store: Arc<RecordingStore>,
    }
    #[async_trait]
    impl AgentOutputFinalizer for Finalizer {
      async fn finalize(&self, input: AgentOutputFinalization) -> Result<(), AgentExecutionError> {
        assert_eq!(
          self.registrations.operations.lock().unwrap().last(),
          Some(&AgentOperation::Complete),
          "registration must be authenticated before publication"
        );
        assert!(self.store.completions.lock().unwrap().is_empty());
        self.calls.lock().unwrap().push(input);
        if self.fail.load(Ordering::Acquire) {
          Err(AgentExecutionError::Unavailable)
        } else {
          Ok(())
        }
      }
    }
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let finalizer = Arc::new(Finalizer {
      fail: AtomicBool::new(true),
      calls: Mutex::new(Vec::new()),
      registrations: registrations.clone(),
      store: store.clone(),
    });
    let service = AgentExecutionService::new(registrations, store.clone()).with_output_finalizer(finalizer.clone());
    let mut input = completion_input();
    input.request.status = JobCompletionStatus::Succeeded;
    assert_eq!(
      run_ready(service.complete_lease(input.clone())),
      Err(AgentExecutionError::Unavailable)
    );
    assert!(store.completions.lock().unwrap().is_empty());
    finalizer.fail.store(false, Ordering::Release);
    assert_eq!(run_ready(service.complete_lease(input)), Ok(()));
    assert_eq!(store.completions.lock().unwrap().len(), 1);
    let calls = finalizer.calls.lock().unwrap();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0], calls[1]);
    assert_eq!(calls[0].job_id, request_lease_job());
    assert_eq!(calls[0].attempt.get(), 1);
    assert_eq!(calls[0].lease.lease_id.to_string(), protocol_lease().lease_id);
    assert_eq!(calls[0].lease.agent_id, AgentId::from_uuid(Uuid::from_u128(1)).unwrap());
    assert_eq!(calls[0].lease.registration_epoch.get(), 7);
    assert_eq!(calls[0].observed_at.unix_millis(), 2_000);
  }

  #[test]
  fn rejected_assignment_without_events_uses_fenced_assignment_compensation() {
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let service = AgentExecutionService::new(registrations.clone(), store.clone());
    let mut input = completion_input();
    input.request.status = serde_json::from_value(serde_json::json!("not_started")).unwrap();
    input.request.last_event_sequence = 0;
    input.request.execution = None;
    assert_eq!(run_ready(service.complete_lease(input)), Ok(()));
    assert!(store.rejected_assignment.load(Ordering::Acquire));
    let completions = store.completions.lock().unwrap();
    assert_eq!(completions.len(), 1);
    assert_eq!(
      completions[0].kind,
      JobCompletionKind::Failed(JobFailureClass::Infrastructure)
    );
    assert_eq!(completions[0].final_sequence, None);
    assert_eq!(
      registrations.operations.lock().unwrap().as_slice(),
      &[AgentOperation::Complete]
    );
  }

  #[test]
  fn completion_preserves_the_typed_timeout_cause() {
    let registrations = Arc::new(RegistrationStub {
      operations: Mutex::new(Vec::new()),
    });
    let store = Arc::new(RecordingStore::default());
    let service = AgentExecutionService::new(registrations.clone(), store.clone());

    run_ready(service.complete_lease(completion_input())).unwrap();

    let completions = store.completions.lock().unwrap();
    assert_eq!(completions.len(), 1);
    assert_eq!(completions[0].kind, JobCompletionKind::TimedOut);
    assert_eq!(completions[0].final_sequence.unwrap().get(), 1);
    assert_eq!(
      completions[0]
        .execution
        .as_ref()
        .expect("provider evidence must reach the durable completion")
        .provider
        .as_str(),
      "host"
    );
    assert_eq!(*registrations.operations.lock().unwrap(), [AgentOperation::Complete]);
  }

  #[test]
  fn sequencing_and_completion_race_failures_keep_stable_meaning() {
    let job = request_lease_job();
    assert_eq!(
      AgentExecutionError::from(StoreError::EventGap {
        job,
        expected: 2,
        actual: 4,
      }),
      AgentExecutionError::EventGap { expected: 2, actual: 4 }
    );
    assert_eq!(
      AgentExecutionError::from(StoreError::EventsMissing {
        job,
        durable_through: 2,
        required: 3,
      }),
      AgentExecutionError::EventsMissing {
        durable_through: 2,
        required: 3,
      }
    );
    assert_eq!(
      AgentExecutionError::from(StoreError::Conflict {
        entity: EntityKind::Job,
      }),
      AgentExecutionError::Conflict
    );
  }

  fn append_input(observed_at_unix_ms: i64) -> AppendAgentEventsInput {
    let lease = protocol_lease();
    AppendAgentEventsInput {
      route_lease_id: lease.lease_id.clone(),
      request: AppendEventsRequest {
        protocol_version: COORDINATOR_PROTOCOL_VERSION,
        request_id: "append-1".to_owned(),
        registration_id: "registration-7".to_owned(),
        lease: lease.clone(),
        events: vec![AttemptEventEnvelope {
          job_id: lease.job_id,
          attempt: lease.attempt,
          lease_id: lease.lease_id,
          fencing_token: lease.fencing_token,
          stream_sequence: 1,
          occurred_at_unix_ms: 1_234,
          kind: AttemptEventKind::Agent {
            event: AgentLifecycleEvent::StateChanged {
              state: JobLifecycleState::Preparing,
            },
          },
        }],
      },
      credential: credential(),
      observed_at_unix_ms,
    }
  }

  fn completion_input() -> CompleteAgentLeaseInput {
    let lease = protocol_lease();
    CompleteAgentLeaseInput {
      route_lease_id: lease.lease_id.clone(),
      request: CompleteLeaseRequest {
        protocol_version: COORDINATOR_PROTOCOL_VERSION,
        request_id: "complete-1".to_owned(),
        registration_id: "registration-7".to_owned(),
        lease,
        completion_id: "completion-1".to_owned(),
        last_event_sequence: 1,
        status: JobCompletionStatus::TimedOut,
        final_usage: None,
        execution: Some(host_execution_evidence()),
        results: Vec::new(),
      },
      credential: credential(),
      observed_at_unix_ms: 2_000,
    }
  }

  fn host_execution_evidence() -> ExecutionEvidenceV2 {
    let platform = PlatformSpec {
      os: PlatformOs::Linux,
      architecture: PlatformArchitecture::Amd64,
    };
    ExecutionEvidenceV2 {
      provider: ExecutionProviderId::new("host").unwrap(),
      target: ExecutionTargetV2 {
        mode: ExecutionMode::Host,
        host_platform: platform,
        target_platform: platform,
        required_guarantees: guarantees_for(ExecutionMode::Host),
        immutable_image: None,
      },
    }
  }

  fn output_input() -> AppendAgentEventsInput {
    let lease = protocol_lease();
    let output = |sequence, bytes: &[u8]| AttemptEventEnvelope {
      job_id: lease.job_id.clone(),
      attempt: lease.attempt,
      lease_id: lease.lease_id.clone(),
      fencing_token: lease.fencing_token.clone(),
      stream_sequence: sequence,
      occurred_at_unix_ms: 1_000 + sequence as i64,
      kind: AttemptEventKind::Runner {
        event: RunnerEventPayload {
          schema_version: 4,
          sequence,
          timestamp: "2026-09-24T00:00:00Z".to_owned(),
          category: "execution".to_owned(),
          data: serde_json::json!({
            "type": "output",
            "stream": "stdout",
            "payload": {"format": "bytes", "data": STANDARD.encode(bytes)}
          })
          .as_object()
          .unwrap()
          .clone(),
        },
      },
    };
    let events = vec![output(1, b"private-"), output(2, b"token\n")];
    AppendAgentEventsInput {
      route_lease_id: lease.lease_id.clone(),
      request: AppendEventsRequest {
        protocol_version: COORDINATOR_PROTOCOL_VERSION,
        request_id: "append-output".to_owned(),
        registration_id: "registration-7".to_owned(),
        lease,
        events,
      },
      credential: credential(),
      observed_at_unix_ms: 2_000,
    }
  }

  fn protocol_lease() -> ProtocolLeaseFence {
    ProtocolLeaseFence {
      lease_id: LeaseId::from_uuid(Uuid::from_u128(3)).unwrap().to_string(),
      job_id: request_lease_job().to_string(),
      attempt: 1,
      fencing_token: "07".repeat(32),
    }
  }

  fn request_lease_job() -> JobId {
    JobId::from_uuid(Uuid::from_u128(5)).unwrap()
  }

  fn credential() -> AgentCredentialToken {
    AgentCredentialToken::parse(
      "registration.00000000-0000-0000-0000-000000000004.BwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwcHBwc",
    )
    .unwrap()
  }

  fn run_ready<T>(future: impl Future<Output = T>) -> T {
    let mut future = std::pin::pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    match future.as_mut().poll(&mut context) {
      Poll::Ready(value) => value,
      Poll::Pending => panic!("in-memory execution test unexpectedly waited for external I/O"),
    }
  }
}
