//! Current fenced selection, retained preparation and ordinary source admission.
use super::process::execute_source;
use super::*;
pub(super) struct SourceCandidateBridge<S, B> {
  pub(super) predecessors: Option<Arc<dyn FactorySourcePredecessors>>,
  pub(super) issue_snapshots: Option<Arc<dyn FactorySourceIssueSnapshots>>,
  pub(super) repositories: Option<Arc<dyn ConfigurationStore>>,
  pub(super) execution_catalog: Option<Arc<dyn octacity_server_store::FactoryConfigurationStore>>,
  pub(super) verification_inputs: Option<Arc<dyn octacity_server_store::ProjectInputQueryStore>>,
  pub(super) managed_connections: Option<ManagedIntegrationConnections>,
  pub(super) store: Arc<S>,
  pub(super) bytes: Arc<B>,
  pub(super) project_inputs: Option<Arc<FactoryProjectInputReader>>,
  pub(super) revisions: Arc<dyn RevisionResolver>,
  pub(super) authorization: Arc<dyn ManagementAuthorizationPolicy>,
  pub(super) registry: Arc<WorkAdapterRegistry>,
  pub(super) profiles: Vec<FactorySourceProfile>,
  pub(super) clock: Arc<dyn FactoryExecutionClock>,
  pub(super) cancellation: CancellationToken,
  pub(super) settings: FactorySourceWorkerSettings,
}
#[async_trait::async_trait]
impl<S: WorkSourceArtifactStore + 'static, B: ArtifactBytePublisher + 'static> FactorySourceCandidateProcessor
  for SourceCandidateBridge<S, B>
{
  async fn settle(&self, claim: WorkSourceScanClaim, snapshot: WorkSourceSnapshot) -> Result<(), ApplicationError> {
    require_running(&self.cancellation)?;
    let members = self.store.source_scan_members(claim.clone(), self.clock.now()?).await?;
    let profiles = profiles_for(&self.profiles, &members, self.managed_connections.as_ref())?;
    let mut matches = Vec::new();
    for input in members.iter().filter(|v| v.definition().enabled) {
      let profile = profiles
        .iter()
        .find(|p| p.read.project_id == input.project_id() && p.read.binding == input.definition().source)
        .ok_or_else(ApplicationError::capability_unavailable)?;
      let provider_matches = snapshot
        .selection_matches
        .contains(&selection_digest(&profile.read.selection)?)
        || (members.len() == 1 && snapshot.selection_matches.is_empty());
      if provider_matches
        && input
          .definition()
          .predicate
          .as_ref()
          .is_none_or(|predicate| predicate.mismatches(&snapshot.state, &snapshot.labels).is_empty())
      {
        matches.push(input.id());
      }
    }
    let selected = self
      .store
      .select_source_input(claim.clone(), self.clock.now()?, snapshot.item.clone(), matches)
      .await?;
    let WorkSourceSelection::Selected(input) = selected else {
      return Ok(());
    };
    let authorizer = self.authority(claim.clone(), &input)?;
    let scope = self
      .admission(authorizer.clone())
      .source_reservation_scope(RecoverSourceFactoryWorkCommand {
        input_id: input.id(),
        input_version: input.version(),
        item: snapshot.item.clone(),
      })
      .await?;
    let Some(scope) = scope else {
      return Ok(());
    };
    require_running(&self.cancellation)?;
    let retained = self
      .store
      .reserve_scoped_source_preparation(
        ReserveWorkSourcePreparation {
          claim: claim.clone(),
          input_id: input.id(),
          item: snapshot.item.clone(),
          snapshot: serde_json::to_vec(&snapshot).map_err(|_| ApplicationError::invalid())?,
          now: self.clock.now()?,
        },
        Some((
          &scope,
          WorkSourceIssueText {
            title: &snapshot.title,
            description: snapshot.body.as_deref().unwrap_or_default(),
          },
        )),
        Some(serde_json::to_vec(&authorizer.profile.preparation).map_err(|_| ApplicationError::invalid())?),
      )
      .await?;
    // The same native item can reappear under a different installed resource reference.
    // Keep its existing reservation without letting it interrupt this page.
    if retained.matches_selected_input(&input) && retained.waiting.is_none() {
      self.settle_preparation(claim, &input, retained).await?;
    }
    Ok(())
  }
}
impl<S: WorkSourceArtifactStore + 'static, B: ArtifactBytePublisher + 'static> SourceCandidateBridge<S, B> {
  fn authority(
    &self,
    claim: WorkSourceScanClaim,
    input: &WorkSourceInput,
  ) -> Result<Arc<SourceAuthority<S>>, ApplicationError> {
    let profile = self
      .profiles
      .iter()
      .find(|p| p.read.project_id == input.project_id() && p.read.binding == input.definition().source)
      .ok_or_else(ApplicationError::capability_unavailable)?;
    Ok(Arc::new(SourceAuthority {
      store: self.store.clone(),
      registry: self.registry.clone(),
      profile: profile
        .clone()
        .for_definition(input.definition(), self.managed_connections.as_ref())?,
      claim: claim.clone(),
      clock: self.clock.clone(),
      settings: self.settings,
      cancellation: self.cancellation.clone(),
    }))
  }

  fn admission(&self, authorizer: Arc<SourceAuthority<S>>) -> FactorySourceAdmissionHandlers<S> {
    let mut admission = FactorySourceAdmissionHandlers::new(
      self.store.clone(),
      self.revisions.clone(),
      self.authorization.clone(),
      authorizer,
    )
    .with_clock(self.clock.clone());
    if let Some(catalog) = &self.execution_catalog {
      admission = admission.with_execution_catalog(catalog.clone());
    }
    if let Some(reader) = &self.issue_snapshots {
      admission = admission.with_issue_snapshots(reader.clone());
    }
    if let Some(reader) = &self.predecessors {
      admission = admission.with_predecessors(reader.clone());
    }
    if let Some(repositories) = &self.repositories {
      admission = admission.with_repositories(repositories.clone());
    }
    if let Some(inputs) = &self.verification_inputs {
      admission = admission.with_verification_inputs(inputs.clone());
    }
    admission
  }

  /// Returns whether recovery consumed an ordinary preparation slot.
  pub(super) async fn settle_preparation(
    &self,
    claim: WorkSourceScanClaim,
    input: &WorkSourceInput,
    retained: WorkSourcePreparation,
  ) -> Result<bool, ApplicationError> {
    let preparation_id = retained.id;
    match self.finish_preparation(claim.clone(), input, &retained).await {
      Ok(()) => Ok(true),
      Err(error) => {
        let Some((reason, cursor)) = source_input_wait(&error) else {
          return Err(error);
        };
        let policy = if retained.intent.is_none() && retained.policy.is_none() && retained.initial_policy.is_none() {
          Some(serde_json::to_vec(self.original_settings(&retained)?).map_err(|_| ApplicationError::invalid())?)
        } else {
          None
        };
        let wait = self
          .store
          .defer_source_preparation(DeferSourcePreparation {
            claim,
            preparation_id,
            now: self.clock.now()?,
            reason,
            cursor,
            policy,
          })
          .await?;
        tracing::info!(project_id = %input.project_id(), %preparation_id, reason = ?wait.reason, "automatic admission awaiting input");
        Ok(false)
      }
    }
  }

  fn original_settings(
    &self,
    retained: &WorkSourcePreparation,
  ) -> Result<&SourcePreparationSettings, ApplicationError> {
    self
      .profiles
      .iter()
      .find(|profile| {
        profile.read.project_id == retained.input.project_id()
          && profile.read.binding == retained.input.definition().source
      })
      .map(|profile| &profile.preparation)
      .ok_or_else(ApplicationError::capability_unavailable)
  }

  async fn finish_preparation(
    &self,
    claim: WorkSourceScanClaim,
    input: &WorkSourceInput,
    retained: &WorkSourcePreparation,
  ) -> Result<(), ApplicationError> {
    require_running(&self.cancellation)?;
    let materialization = self
      .store
      .source_materialization(input.project_id(), retained.id)
      .await?;
    // Expiry is a retained disposition, never permission to renew or remap the original item.
    if retained.snapshot.is_empty()
      || materialization
        .as_ref()
        .is_some_and(|m| m.cleaned_at.is_some() || m.rejection.is_some())
    {
      return Ok(());
    }
    let now = self.clock.now()?;
    if now >= retained.snapshot_expires_at || materialization.as_ref().is_some_and(|m| now >= m.expires_at) {
      return Err(ApplicationError::SourceDependency {
        class: WorkSourceFailure::RetentionPending,
        retry_after_millis: None,
      });
    }
    let authorizer = self.authority(claim.clone(), input)?;
    let admission = self.admission(authorizer.clone());
    let handoff = if retained.intent.is_none() || (retained.issue_input.is_some() && retained.admission.is_none()) {
      let authorized = authorizer.authorize(input.id(), input.version()).await?;
      let settings = match retained.policy.as_ref().or(retained.initial_policy.as_ref()) {
        Some(bytes) => serde_json::from_slice(bytes).map_err(|_| ApplicationError::invalid())?,
        None => self.original_settings(retained)?.clone(),
      };
      let original_input = admission
        .prepared_source_input(
          &authorized,
          &claim,
          retained,
          &settings.source,
          settings.predecessor_digest,
        )
        .await?;
      let mut preparer = FactoryWorkSourcePreparer::new(self.store.clone(), self.bytes.clone(), self.clock.clone())
        .with_authorization(self.authorization.clone(), authorized.context);
      if let Some(reader) = &self.project_inputs {
        preparer = preparer.with_project_inputs(reader.clone());
      }
      let prepared = match &original_input {
        FactorySourcePreparedInput::Issue(documents) => {
          preparer
            .prepare_issue_input(claim.clone(), retained.id, settings, documents)
            .await?
        }
        FactorySourcePreparedInput::Predecessor(handoff) => {
          preparer
            .prepare_handoff(claim.clone(), retained.id, settings, handoff)
            .await?
        }
        FactorySourcePreparedInput::Provider => preparer.prepare(claim.clone(), retained.id, settings).await?,
      };
      if matches!(prepared, SourcePreparationOutcome::Rejected(_)) {
        return Ok(());
      }
      match original_input {
        FactorySourcePreparedInput::Predecessor(handoff) => Some(*handoff),
        _ => None,
      }
    } else {
      None
    };
    require_running(&self.cancellation)?;
    admission
      .admit_prepared_with_handoff(
        AdmitPreparedSourceFactoryWorkCommand {
          input_id: input.id(),
          input_version: input.version(),
          guard: AdmitPreparedWorkSource {
            claim,
            preparation_id: retained.id,
            now: self.clock.now()?,
          },
        },
        handoff,
      )
      .await?;
    Ok(())
  }
}

struct SourceAuthority<S> {
  store: Arc<S>,
  registry: Arc<WorkAdapterRegistry>,
  profile: FactorySourceProfile,
  claim: WorkSourceScanClaim,
  clock: Arc<dyn FactoryExecutionClock>,
  settings: FactorySourceWorkerSettings,
  cancellation: CancellationToken,
}
#[async_trait::async_trait]
impl<S: FactorySourceStore> FactorySourceAuthorizer for SourceAuthority<S> {
  async fn authorize(
    &self,
    id: WorkSourceInputId,
    version: WorkSourceInputVersion,
  ) -> Result<FactorySourceAuthorization, ApplicationError> {
    let members = self
      .store
      .source_scan_members(self.claim.clone(), self.clock.now()?)
      .await?;
    let input = members
      .into_iter()
      .find(|v| {
        v.id() == id
          && v.version() == version
          && v.definition().enabled
          && v.project_id() == self.profile.read.project_id
          && v.definition().source == self.profile.read.binding
      })
      .ok_or_else(ApplicationError::invalid)?;
    self.profile.read.authorize_access().await?;
    use octacity_work_source_protocol::{Request, source};
    require_running(&self.cancellation)?;
    let wire = Request::Source(source::Request {
      protocol_version: source::PROTOCOL_VERSION,
      request_id: format!("source-access-{}", uuid::Uuid::new_v4()),
      command: source::Command::Authorize(source::AccessIntent {
        scan_id: FactoryDigest::sha256("octacity.source-access.v1", &[self.claim.owner.as_str().as_bytes()])
          .to_string(),
        configuration_digest: self.profile.read.provider_configuration.to_string(),
        resource: self.profile.read.resource.clone(),
        network_hosts: self.profile.read.network_hosts.clone(),
      }),
    });
    let source::Outcome::Authorized(_) = execute_source(
      &self.registry,
      &self.profile.read,
      wire,
      self.settings.operation_timeout,
      self.settings.cancellation_grace,
      self.cancellation.clone(),
    )
    .await?
    else {
      return Err(ApplicationError::capability_unavailable());
    };
    Ok(FactorySourceAuthorization {
      input,
      capability: WorkSourceCapability {
        project_id: self.profile.read.project_id,
        role: WorkSourceCapabilityRole::Source,
        binding: self.profile.read.binding.clone(),
      },
      resource_identity: ExternalWorkIdentity::new(self.profile.read.resource.resource_id.clone())
        .map_err(|_| ApplicationError::invalid())?,
      context: self.profile.read.context.clone(),
    })
  }
}
