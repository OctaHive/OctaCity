//! Exact original validation inputs composed from retained candidate and private-test proofs.
use crate::factory::artifacts::factory_artifact_reader::retained_read_end;
use crate::*;
use async_trait::async_trait;
use octacity_artifact_store::ArtifactByteReader;
use octacity_server_factory::*;
use octacity_server_store::{ArtifactRecordStore, BuildQueryStore, FactoryRunStore};
use std::sync::Arc;

/// Original immutable compiler selection; this source grants no fresh execution authority.
pub struct FactoryStoredProtectedValidationInputSource<R, A, Q, B, C, P> {
  runs: Arc<R>,
  candidates: Arc<C>,
  tests: Arc<FactoryStoredProtectedTestContextSource<R, A, Q, B, P>>,
  clock: Arc<dyn FactoryExecutionClock>,
}
impl<R, A, Q, B, C, P> FactoryStoredProtectedValidationInputSource<R, A, Q, B, C, P> {
  /// Installs the authoritative retained candidate and protected test readers.
  pub fn new(
    runs: Arc<R>,
    candidates: Arc<C>,
    tests: Arc<FactoryStoredProtectedTestContextSource<R, A, Q, B, P>>,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Self {
    Self {
      runs,
      candidates,
      tests,
      clock,
    }
  }
}
#[async_trait]
impl<
  R: FactoryRunStore,
  A: ArtifactRecordStore,
  Q: BuildQueryStore,
  B: ArtifactByteReader,
  C: FactoryRetainedCandidateContextSource,
  P: FactoryProtectedTestPlanSource,
> FactoryProtectedValidationInputSource for FactoryStoredProtectedValidationInputSource<R, A, Q, B, C, P>
{
  async fn materialization(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
    self.read(intent, None, false).await
  }

  async fn retained_materialization(
    &self,
    intent: &FlowBuildIntent,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
    self.read(intent, None, true).await
  }

  async fn materialization_with_candidate(
    &self,
    intent: &FlowBuildIntent,
    candidate: &FactoryCandidateContext,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
    self.read(intent, Some(candidate), false).await
  }
}

impl<
  R: FactoryRunStore,
  A: ArtifactRecordStore,
  Q: BuildQueryStore,
  B: ArtifactByteReader,
  C: FactoryRetainedCandidateContextSource,
  P: FactoryProtectedTestPlanSource,
> FactoryStoredProtectedValidationInputSource<R, A, Q, B, C, P>
{
  async fn read(
    &self,
    intent: &FlowBuildIntent,
    candidate: Option<&FactoryCandidateContext>,
    accepted: bool,
  ) -> Result<FactoryProtectedValidationMaterialization, ApplicationError> {
    let invalid = ApplicationError::invalid;
    let at = self.clock.now()?.max(intent.node().started_at());
    let snapshot = self.runs.factory_run_snapshot(intent.input().factory_run_id()).await?;
    crate::factory::artifacts::factory_stored_candidate_context::verify_retained_consumer(&snapshot, intent)?;
    if intent.node().node_kind() != FlowNodeKind::BuildCommand {
      return Err(invalid());
    }
    let (until, read_only) = if accepted {
      (retained_read_end(at)?, true)
    } else {
      super::factory_protected_test_context::observation_window(&snapshot, intent, at)?
    };
    let recovered;
    let candidate = if let Some(candidate) = candidate {
      candidate
    } else {
      recovered = self
        .candidates
        .read_retained_candidate_context(intent, at, until)
        .await?;
      &recovered
    };
    if candidate.input_digest() != intent.input().digest().map_err(|_| invalid())? {
      return Err(invalid());
    }
    let tests = self.tests.read_for_validation(intent, at, until).await?;
    let deliverables = if intent.profile().capture_deliverables.is_some() {
      candidate.deliverables()
    } else {
      None
    };
    let current = self.runs.factory_run_snapshot(intent.input().factory_run_id()).await?;
    crate::factory::artifacts::factory_stored_candidate_context::verify_retained_consumer(&current, intent)?;
    let finished = self.clock.now()?.max(at);
    tests.verify_retention_at(finished)?;
    if (!read_only && finished >= until) || !candidate.is_retained_at(finished) {
      return Err(invalid());
    }
    super::factory_protected_validation::materialize_with_verified_tests(
      FactoryProtectedValidationRequest {
        deliverables,
        intent,
        candidate: candidate.candidate().changeset(),
        candidate_bundle: candidate.bundle(),
        candidate_manifest: candidate.manifest(),
        tests: tests.bundle(),
        test_manifest: tests.manifest(),
        test_files: tests.files(),
        observed_at: finished,
      },
      tests.bundle().plan().subject().exact().map_err(|_| invalid())?,
      tests.is_historical(),
    )
  }
}
