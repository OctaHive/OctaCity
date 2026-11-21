//! Issue-specific review feeds the single Project text intake; it never publishes bytes itself.
use crate::*;
use octacity_artifact_store::{ArtifactBytePublisher, ArtifactByteReader};
use octacity_server_domain::{IssueExecutionRequestId, IssueId, ProjectId};
use octacity_server_factory::{FactoryDigest, FactoryKey, WorkClassification};
use octacity_server_store::{
  AssociateIssueWork, FactoryRunStore, IssueExecutionStore, IssueStore, ProjectTextInputStore,
  ReadFactoryAdmissionContext,
};
use std::sync::Arc;
/// Maximum execution time for publication, independent of HTTP acknowledgement.
/// The original retained preparation deadline and lease remain authoritative.
pub const ISSUE_EXECUTION_PUBLICATION_DEADLINE: std::time::Duration =
  std::time::Duration::from_millis(octacity_server_store::PROJECT_INPUT_PREPARATION_DEADLINE_MILLIS as u64);

/// Processes an already reviewed request using its sealed policy result or legacy explicit classification.
#[derive(Clone, Debug)]
pub struct PublishIssueExecutionCommand {
  preparation: crate::management::project_text_intake::ProjectTextPublicationAttempt,
  /// Original owning Project.
  pub project_id: ProjectId,
  /// Original visible Issue.
  pub issue_id: IssueId,
  /// Exact retained request; current text is never silently selected.
  pub request_id: IssueExecutionRequestId,
  /// Legacy explicit classification. A snapshot admission policy supplies its own retained result.
  pub classification: WorkClassification,
}
impl PublishIssueExecutionCommand {
  /// Starts one publication invocation. Clones share its observation and subsequent ownership.
  pub fn new(
    project_id: octacity_server_domain::ProjectId,
    issue_id: octacity_server_domain::IssueId,
    request_id: octacity_server_domain::IssueExecutionRequestId,
    classification: octacity_server_factory::WorkClassification,
  ) -> Self {
    Self {
      project_id,
      issue_id,
      request_id,
      classification,
      preparation: Default::default(),
    }
  }
  /// Binds the trusted journal read completed before starting background authorization.
  pub fn with_preparation_observation(mut self, generation: Option<u64>) -> Self {
    self.preparation = crate::management::project_text_intake::ProjectTextPublicationAttempt::observed(generation);
    self
  }
  pub(crate) fn preparation_fence(
    &self,
  ) -> Result<octacity_server_store::ProjectTextPreparationFence, ApplicationError> {
    self.preparation.fence()
  }
}
impl Command for PublishIssueExecutionCommand {
  type Outcome = IssueExecutionRequest;
}
impl ManagementAuthorizationTarget for PublishIssueExecutionCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping = RequestIssueExecutionCommand::AUTHORIZATION;
  fn management_resource(&self) -> ManagementResourceResult {
    crate::management_security::instance_resource(ManagementResourceKind::Issue, self.issue_id)
  }
}
/// Narrow Issue adapter over shared text publication and original Work association.
pub struct IssueExecutionPublisher<S, F, B> {
  issues: Arc<S>,
  factory: Arc<F>,
  intake: ProjectTextIntake<F, B>,
  policy: Arc<dyn ManagementAuthorizationPolicy>,
  clock: Arc<dyn FactoryExecutionClock>,
  materials: Option<Arc<IssueSnapshotMaterialReaders>>,
  observations: Option<Arc<IssueSnapshotObservations>>,
}
impl<S, F: ProjectTextInputStore + 'static, B: ArtifactBytePublisher + ArtifactByteReader>
  IssueExecutionPublisher<S, F, B>
{
  /// Uses exactly the same publication operation available to quickstart ingress.
  pub fn new(
    issues: Arc<S>,
    factory: Arc<F>,
    bytes: Arc<B>,
    revisions: Arc<dyn RevisionResolver>,
    policy: Arc<dyn ManagementAuthorizationPolicy>,
    clock: Arc<dyn FactoryExecutionClock>,
  ) -> Self {
    let intake = ProjectTextIntake::new(factory.clone(), bytes, revisions, policy.clone(), clock.clone());
    Self {
      issues,
      factory,
      intake,
      policy,
      clock,
      materials: None,
      observations: None,
    }
  }
  /// Shares exact observation qualification with review and the final admission owner.
  pub fn with_observations(mut self, observations: Arc<IssueSnapshotObservations>) -> Self {
    self.intake = self.intake.with_issue_observations(observations.clone());
    self.observations = Some(observations);
    self
  }
  /// Uses the same independent source readers as the request reviewer.
  pub fn with_materials(mut self, readers: Arc<IssueSnapshotMaterialReaders>) -> Self {
    self.intake = self.intake.with_issue_materials(readers.clone());
    self.materials = Some(readers);
    self
  }
  /// Installs Project Repository resolution on the shared intake.
  pub fn with_repositories(mut self, repositories: Arc<dyn octacity_server_store::ConfigurationStore>) -> Self {
    self.intake = self.intake.with_repositories(repositories);
    self
  }
  /// Supplies installed implementations to the shared admission owner, including Issue launches.
  pub fn with_execution_catalog(mut self, catalog: Arc<dyn octacity_server_store::FactoryConfigurationStore>) -> Self {
    self.intake = self.intake.with_execution_catalog(catalog);
    self
  }
}
#[async_trait::async_trait]
impl<
  S: IssueStore + IssueExecutionStore + octacity_server_store::IssuePropertyStore,
  F: ProjectTextInputStore + FactoryRunStore + 'static,
  B: ArtifactBytePublisher + ArtifactByteReader,
> ManagementCommandUseCase<PublishIssueExecutionCommand> for IssueExecutionPublisher<S, F, B>
{
  type Error = ApplicationError;
  async fn execute_management_command(
    &self,
    context: &ManagementRequestContext,
    grant: &ManagementAuthorizationGrant,
    command: PublishIssueExecutionCommand,
  ) -> Result<IssueExecutionRequest, ApplicationError> {
    crate::issues::issue::visible_issue(grant, command.issue_id)?;
    crate::factory::authoring::factory_configuration_choices::require_visible_reference(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::Issue,
      command.issue_id,
    )
    .await?;
    let request = self
      .issues
      .issue_execution_for_admission(
        command.project_id,
        command.issue_id,
        command.request_id,
        &context.security_scope().to_store(),
      )
      .await?;
    let classification = request
      .admission_classification
      .clone()
      .unwrap_or(command.classification);
    if request
      .effective_classification()
      .is_some_and(|reviewed| reviewed != &classification)
    {
      return Err(
        octacity_server_store::StoreError::Conflict {
          entity: octacity_server_domain::EntityKind::Issue,
        }
        .into(),
      );
    }
    let target = &request.intent.target;
    let selected = ReadFactoryAdmissionContext {
      project_id: command.project_id,
      configuration_id: target.configuration_id,
      configuration_version: target.configuration_version,
      repository_id: Some(target.repository_id),

      repository_version: Some(target.repository_version),
    };
    crate::management::project_text_intake::authorize_project_text(self.policy.as_ref(), context, &selected).await?;
    let original = self
      .factory
      .project_text_preparation(
        command.project_id,
        &context.security_scope().to_store(),
        &request.admission_key(),
      )
      .await?;
    command
      .preparation
      .observe(original.as_ref().map(|record| record.generation))?;
    let admission = if let Some(admission) = original.as_ref().and_then(|p| p.admission.as_ref()) {
      if original
        .as_ref()
        .is_none_or(|p| p.intent.classification != classification)
      {
        return Err(
          octacity_server_store::StoreError::Conflict {
            entity: octacity_server_domain::EntityKind::Issue,
          }
          .into(),
        );
      }
      // Both completed replay and interrupted linkage use retained metadata after body retirement.
      admission.clone()
    } else {
      let predecessor = if target.predecessor_run.is_some() {
        let configuration = self.factory.factory_admission_context(selected).await?;
        crate::issues::issue_execution::resolve_issue_predecessor(
          self.issues.as_ref(),
          self.factory.as_ref(),
          self.policy.as_ref(),
          context,
          &request.intent,
          configuration.configuration.configuration.flow(),
        )
        .await?
      } else {
        None
      };
      let predecessor_digest = predecessor
        .as_ref()
        .map(|handoff| handoff.record.digest())
        .transpose()
        .map_err(|_| ApplicationError::invalid())?;
      let documents = if original.is_some() {
        self
          .factory
          .project_text_documents(
            command.project_id,
            &context.security_scope().to_store(),
            &request.admission_key(),
          )
          .await?
          .ok_or_else(ApplicationError::unavailable)?
      } else {
        let revision = self
          .issues
          .issue(
            command.project_id,
            command.issue_id,
            Some(request.intent.expected_version),
          )
          .await?;
        let documents = crate::issues::issue_execution::issue_execution_documents(&revision.content, &target.mapping)?;
        if let Some(expected) = request.snapshot_digest {
          let configuration = self.factory.factory_admission_context(selected).await?;
          let snapshot = crate::issues::issue_execution_snapshot::select(
            self.issues.as_ref(),
            crate::issues::issue_execution_snapshot::IssueSnapshotReadContext {
              policy: self.policy.as_ref(),
              context,
              materials: self.materials.as_deref(),
              observations: self.observations.as_deref(),
            },
            &revision,
            target,
            configuration.configuration.configuration.flow(),
            Some(expected),
          )
          .await?;
          documents.with_issue_snapshot(snapshot)?
        } else {
          documents
        }
      };
      if FactoryDigest::content_sha256(documents.task()) != request.task_digest
        || documents.task().len() as u64 != request.task_size
        || FactoryDigest::content_sha256(documents.acceptance()) != request.acceptance_digest
        || documents.acceptance().len() as u64 != request.acceptance_size
        || documents.snapshot_digest()? != request.snapshot_digest
      {
        return Err(
          octacity_server_store::StoreError::Conflict {
            entity: octacity_server_domain::EntityKind::Issue,
          }
          .into(),
        );
      }
      let submitted = self
        .intake
        .submit_issue_input(
          context,
          ProjectTextSubmission {
            intent: ProjectTextIntent {
              snapshot_digest: request.snapshot_digest,
              predecessor_digest,
              target: selected,
              external_identity: request.external_identity(),
              source: target.source.clone(),
              classification,
              mapping: FactoryKey::new("issue.title-description-acceptance.v1")
                .map_err(|_| ApplicationError::invalid())?,
              idempotency_key: request.admission_key(),
            },
            documents,
          },
          predecessor.as_ref().map(|handoff| &handoff.record),
          &command.preparation,
        )
        .await;
      match submitted {
        Ok(submitted) => submitted.admission,
        Err(ApplicationError::Store(octacity_server_store::StoreError::ProjectTextInProgress)) => {
          // The original owner may complete concurrently; return its current receipt without
          // recording an error or attempting another admission.
          return Ok(
            self
              .issues
              .issue_execution_for_admission(
                command.project_id,
                command.issue_id,
                request.id,
                &context.security_scope().to_store(),
              )
              .await?,
          );
        }
        Err(ApplicationError::Store(octacity_server_store::StoreError::FactoryRunLimitReached {
          active_runs,
          max_active_runs,
        })) => {
          return Ok(
            self
              .issues
              .record_issue_execution_blocker(crate::management_security::audited_mutation(
                context,
                octacity_server_store::RecordIssueExecutionBlocker {
                  project_id: command.project_id,
                  issue_id: command.issue_id,
                  request_id: request.id,
                  preparation_fence: command.preparation.fence()?,
                  blocker: octacity_server_store::IssueExecutionPreparationBlocker::RunLimit {
                    active_runs,
                    max_active_runs,
                    observed_at: self.clock.now()?.max(request.requested_at),
                  },
                },
              )?)
              .await?
              .request,
          );
        }
        Err(error) => return Err(error),
      }
    };
    let linked = self
      .issues
      .associate_issue_work(crate::management_security::audited_mutation(
        context,
        AssociateIssueWork {
          project_id: command.project_id,
          issue_id: command.issue_id,
          request_id: Some(request.id),
          admission,
        },
      )?)
      .await?;
    Ok(IssueExecutionRequest {
      preparation_blocker: None,
      association: Some(linked.association),
      ..request
    })
  }
}
