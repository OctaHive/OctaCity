mod diagnostics;
mod issue_fields;
pub use issue_fields::{FactoryIssueFieldApplication, FactoryIssueFieldApplicationStatus};
mod profile_selections;
mod runner_failure;
use crate::{
  ApplicationError, ManagementAction, ManagementAuthorizationMapping, ManagementAuthorizationTarget,
  ManagementResourceKind, ManagementResourceResult, Query, management_security::owned_collection_resource,
};
use async_trait::async_trait;
pub use diagnostics::{
  FactoryAuditProjection, FactoryCallProjection, FactoryDiagnosticCollection, FactoryDiagnosticPage,
  FactoryDiagnosticRecord, FactoryNodeAttemptProjection, FactoryNodeCompletionProjection, FactoryNodeStopProjection,
  FactoryWorkProjection, ListFactoryDiagnosticsQuery, MAX_FACTORY_DIAGNOSTIC_PAGE_SIZE,
};
use octacity_server_domain::ProjectId;
use octacity_server_store::{
  FactoryActionProjectionCoverage, FactoryActionProjectionQuery, FactoryActionProjectionStore, FactoryDiscoveryStore,
  FactoryNodeActionKind, FactoryRunFilter, FactoryRunListVisibility, FactoryRunPagePosition, ListFactoryRuns,
  MAX_FACTORY_RUN_SUMMARY_NODES,
};
pub use profile_selections::{
  FactoryProfileBuildProjection, FactoryProfileCandidateProjection, FactoryProfileControlProjection,
  FactoryProfileSelectionProjection, FactoryProfileSignalProjection,
};
use std::sync::Arc;
/// Bounded Project-scoped or global Factory Run collection.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListFactoryRunsQuery {
  page: ListFactoryRuns,
}
impl ListFactoryRunsQuery {
  /// Validates filters and limits without observing any persisted resource.
  pub fn try_new(
    project: Option<ProjectId>,
    filter: FactoryRunFilter,
    after: Option<FactoryRunPagePosition>,
    limit: u16,
  ) -> Result<Self, ApplicationError> {
    Ok(Self {
      page: ListFactoryRuns::new(project, filter, after, limit, FactoryRunListVisibility::none())?,
    })
  }
  /// Borrows the validated page intent; the handler supplies policy visibility.
  #[must_use]
  pub const fn page(&self) -> &ListFactoryRuns {
    &self.page
  }
}
impl Query for ListFactoryRunsQuery {
  type Outcome = octacity_server_store::FactoryRunPage;
}
impl ManagementAuthorizationTarget for ListFactoryRunsQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::collection_or_owned_collection(
    ManagementAction::View,
    ManagementResourceKind::FactoryRun,
    ManagementResourceKind::Project,
  );
  fn management_resource(&self) -> ManagementResourceResult {
    match self.page.project_id() {
      Some(project) => owned_collection_resource(
        ManagementResourceKind::FactoryRun,
        ManagementResourceKind::Project,
        project,
      ),
      None => crate::ManagementResource::collection(ManagementResourceKind::FactoryRun),
    }
  }
}
/// Authorization-aware discovery over the same authoritative store used by admission.
pub struct FactoryDiscoveryHandlers<S> {
  profile_catalog: Option<Arc<dyn octacity_server_store::FactoryConfigurationStore>>,
  profile_packages: Option<Arc<dyn octacity_server_store::FactoryRoleInvocationStore>>,
  issue_associations: Option<Arc<dyn octacity_server_store::IssueExecutionStore>>,
  runner_diagnostics: Option<Arc<dyn octacity_server_store::FactoryRunnerFailureReadStore>>,
  action_projection: Option<(
    Arc<dyn FactoryActionProjectionStore>,
    Arc<dyn crate::FactoryExecutionClock>,
  )>,
  store: Arc<S>,
  policy: Arc<dyn crate::ManagementAuthorizationPolicy>,
}
impl<S> FactoryDiscoveryHandlers<S> {
  /// Creates transport-independent discovery handlers.
  #[must_use]
  pub fn new(store: Arc<S>) -> Self {
    Self::with_policy(store, Arc::new(crate::TrustedNetworkManagementPolicy))
  }
  /// Uses the same policy for the immutable owning Project before returning diagnostics.
  pub fn with_policy(store: Arc<S>, policy: Arc<dyn crate::ManagementAuthorizationPolicy>) -> Self {
    Self {
      store,
      policy,
      issue_associations: None,
      runner_diagnostics: None,
      action_projection: None,
      profile_catalog: None,
      profile_packages: None,
    }
  }
  /// Uses existing capability and retained-input readers for safe profile diagnostics.
  pub fn with_profile_diagnostics<P>(mut self, store: Arc<P>) -> Self
  where
    P: octacity_server_store::FactoryConfigurationStore + octacity_server_store::FactoryRoleInvocationStore + 'static,
  {
    self.profile_catalog = Some(store.clone());
    self.profile_packages = Some(store);
    self
  }
  /// Adds optional task navigation without making Run discovery depend on Issue availability.
  pub fn with_issue_associations(mut self, store: Arc<dyn octacity_server_store::IssueExecutionStore>) -> Self {
    self.issue_associations = Some(store);
    self
  }
  /// Recovers safe failure reasons from authorized ordinary Job events.
  pub fn with_runner_diagnostics(
    mut self,
    events: Arc<dyn octacity_server_store::FactoryRunnerFailureReadStore>,
  ) -> Self {
    self.runner_diagnostics = Some(events);
    self
  }
  /// Reads ready human actions from the existing version-fenced index.
  pub fn with_action_projection(
    mut self,
    store: Arc<dyn FactoryActionProjectionStore>,
    clock: Arc<dyn crate::FactoryExecutionClock>,
  ) -> Self {
    self.action_projection = Some((store, clock));
    self
  }
}
#[async_trait]
impl<S: FactoryDiscoveryStore + 'static> crate::ManagementQueryUseCase<ListFactoryRunsQuery>
  for FactoryDiscoveryHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: ListFactoryRunsQuery,
  ) -> Result<octacity_server_store::FactoryRunPage, ApplicationError> {
    let page = query.page();
    let visibility = grant
      .visibility_for::<ListFactoryRunsQuery>()
      .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?;
    Ok(
      self
        .store
        .list_factory_runs(ListFactoryRuns::new(
          page.project_id(),
          page.filter().clone(),
          page.after(),
          page.limit().get(),
          visibility,
        )?)
        .await?,
    )
  }
}

/// Bounded visible current entries of an exact immutable phase policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListFactoryPhaseReadyQuery {
  page: octacity_server_store::ListPhaseReadyEntries,
}
impl ListFactoryPhaseReadyQuery {
  /// Validates page bounds and a continuation bound to the same exact policy.
  pub fn try_new(
    project: Option<ProjectId>,
    policy: octacity_server_factory::FactoryDigest,
    after: Option<octacity_server_store::PhaseReadyPagePosition>,
    limit: u16,
  ) -> Result<Self, ApplicationError> {
    Ok(Self {
      page: octacity_server_store::ListPhaseReadyEntries::new(
        project,
        policy,
        after,
        limit,
        FactoryRunListVisibility::none(),
      )?,
    })
  }
  /// Borrows the validated intent before handler-selected visibility.
  #[must_use]
  pub const fn page(&self) -> &octacity_server_store::ListPhaseReadyEntries {
    &self.page
  }
}
impl Query for ListFactoryPhaseReadyQuery {
  type Outcome = octacity_server_store::PhaseReadyPage;
}
impl ManagementAuthorizationTarget for ListFactoryPhaseReadyQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ListFactoryRunsQuery::AUTHORIZATION;
  fn management_resource(&self) -> ManagementResourceResult {
    match self.page.project_id() {
      Some(project) => owned_collection_resource(
        ManagementResourceKind::FactoryRun,
        ManagementResourceKind::Project,
        project,
      ),
      None => crate::ManagementResource::collection(ManagementResourceKind::FactoryRun),
    }
  }
}
#[async_trait]
impl<S: FactoryDiscoveryStore + 'static> crate::ManagementQueryUseCase<ListFactoryPhaseReadyQuery>
  for FactoryDiscoveryHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: ListFactoryPhaseReadyQuery,
  ) -> Result<octacity_server_store::PhaseReadyPage, ApplicationError> {
    let page = query.page();
    let visibility = grant
      .visibility_for::<ListFactoryPhaseReadyQuery>()
      .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?;
    Ok(
      self
        .store
        .list_phase_ready_entries(octacity_server_store::ListPhaseReadyEntries::new(
          page.project_id(),
          page.policy(),
          page.after().cloned(),
          page.limit(),
          visibility,
        )?)
        .await?,
    )
  }
}

/// Reads safe current facts for one visible Factory Run.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GetFactoryRunQuery {
  /// Stable Run identity, independent of logical Flow names.
  pub run_id: octacity_server_factory::FactoryRunId,
}
impl Query for GetFactoryRunQuery {
  type Outcome = octacity_server_store::FactoryRunSummary;
}
impl ManagementAuthorizationTarget for GetFactoryRunQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::View, ManagementResourceKind::FactoryRun);
  fn management_resource(&self) -> ManagementResourceResult {
    crate::management_security::instance_resource(ManagementResourceKind::FactoryRun, self.run_id)
  }
}
impl crate::ManagementVisibilityTarget for GetFactoryRunQuery {
  type Visibility = FactoryRunListVisibility;
  const RESTRICTED_RESOURCE_KINDS: &'static [ManagementResourceKind] =
    <ListFactoryRunsQuery as crate::ManagementVisibilityTarget>::RESTRICTED_RESOURCE_KINDS;
  fn visibility_from(
    grant: &crate::ManagementAuthorizationGrant,
  ) -> Result<Self::Visibility, crate::ManagementVisibilityError> {
    <ListFactoryRunsQuery as crate::ManagementVisibilityTarget>::visibility_from(grant)
  }
}

/// Reads visible Run identity and version without restoring diagnostic history.
/// Controls and Issue coverage checks use this bounded projection; the detail
/// query below may additionally read the retained journal for presentation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GetFactoryRunSummaryQuery {
  /// Stable Run identity.
  pub run_id: octacity_server_factory::FactoryRunId,
}
impl Query for GetFactoryRunSummaryQuery {
  type Outcome = octacity_server_store::FactoryRunSummary;
}
impl ManagementAuthorizationTarget for GetFactoryRunSummaryQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = GetFactoryRunQuery::AUTHORIZATION;
  fn management_resource(&self) -> ManagementResourceResult {
    GetFactoryRunQuery { run_id: self.run_id }.management_resource()
  }
}
impl crate::ManagementVisibilityTarget for GetFactoryRunSummaryQuery {
  type Visibility = FactoryRunListVisibility;
  const RESTRICTED_RESOURCE_KINDS: &'static [ManagementResourceKind] =
    <GetFactoryRunQuery as crate::ManagementVisibilityTarget>::RESTRICTED_RESOURCE_KINDS;
  fn visibility_from(
    grant: &crate::ManagementAuthorizationGrant,
  ) -> Result<Self::Visibility, crate::ManagementVisibilityError> {
    <GetFactoryRunQuery as crate::ManagementVisibilityTarget>::visibility_from(grant)
  }
}
#[async_trait]
impl<S: FactoryDiscoveryStore + 'static> crate::ManagementQueryUseCase<GetFactoryRunSummaryQuery>
  for FactoryDiscoveryHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: GetFactoryRunSummaryQuery,
  ) -> Result<octacity_server_store::FactoryRunSummary, ApplicationError> {
    let visibility = grant
      .visibility_for::<GetFactoryRunSummaryQuery>()
      .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?;
    self.visible_run_summary(context, query.run_id, visibility).await
  }
}
#[async_trait]
impl<S: FactoryDiscoveryStore + octacity_server_store::FactoryRunStore + 'static>
  crate::ManagementQueryUseCase<GetFactoryRunQuery> for FactoryDiscoveryHandlers<S>
{
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: GetFactoryRunQuery,
  ) -> Result<octacity_server_store::FactoryRunSummary, ApplicationError> {
    let visibility = grant
      .visibility_for::<GetFactoryRunQuery>()
      .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?;
    let mut summary = self.visible_run_summary(context, query.run_id, visibility).await?;
    // List pages remain bounded SQL projections. Only an authorized detail read
    // loads the retained journal; neither catalog changes nor a newer Run version
    // may rewrite the historical explanation shown here. Unavailable optional
    // history must not hide an otherwise readable summary.
    let failed = summary.state == octacity_server_factory::FactoryRunState::Stopped
      || summary
        .diagnostics
        .completion
        .as_ref()
        .is_some_and(|row| row.kind == octacity_server_factory::FlowOutcomeKind::Failure);
    if summary.state == octacity_server_factory::FactoryRunState::Waiting
      && summary.diagnostics.active_node_count > 0
      && summary.diagnostics.human_actions.is_empty()
      && let Some((reader, clock)) = &self.action_projection
      && let Ok(at) = clock.now()
      && let Ok(query) = FactoryActionProjectionQuery::new(query.run_id, at, None, MAX_FACTORY_RUN_SUMMARY_NODES as u16)
      && let Ok(page) = reader.read_factory_action_projection(query).await
      && page.run_version == summary.version
      && page.coverage == FactoryActionProjectionCoverage::Complete
    {
      summary.diagnostics.human_actions = page
        .items
        .into_iter()
        .filter(|action| matches!(action.kind, FactoryNodeActionKind::Respond { .. }))
        .collect();
    }
    if failed
      && let Ok(snapshot) = self.store.factory_run_snapshot(query.run_id).await
      && snapshot.run.version() == summary.version
      && let Ok(mut diagnostics) = octacity_server_store::FactoryRunSummaryDiagnostics::from_snapshot(&snapshot)
    {
      if let Some(reader) = &self.runner_diagnostics
        && let Some(failure) = &mut diagnostics.execution_failure
      {
        failure.runner_failure =
          runner_failure::read(reader.as_ref(), self.policy.as_ref(), context, &snapshot, failure).await;
      }
      summary.diagnostics = diagnostics;
    }
    Ok(summary)
  }
}

impl<S: FactoryDiscoveryStore> FactoryDiscoveryHandlers<S> {
  pub(crate) async fn visible_run_summary(
    &self,
    context: &crate::ManagementRequestContext,
    run_id: octacity_server_factory::FactoryRunId,
    visibility: FactoryRunListVisibility,
  ) -> Result<octacity_server_store::FactoryRunSummary, ApplicationError> {
    let mut summary = self.store.factory_run_summary(run_id, visibility).await?;
    let not_found = || {
      ApplicationError::Store(octacity_server_store::StoreError::NotFound {
        entity: octacity_server_domain::EntityKind::FactoryRun,
      })
    };
    let project = crate::management_security::instance_resource(ManagementResourceKind::Project, summary.project_id)
      .map_err(|_| ApplicationError::invalid())?;
    let grant = self
      .policy
      .authorize(context, ManagementAction::View, &project)
      .await
      .map_err(|_| not_found())?;
    match grant.visibility().view() {
      crate::ManagementVisibilityView::All => {}
      crate::ManagementVisibilityView::Restricted(resources) if resources.contains(&project) => {}
      _ => return Err(not_found()),
    }
    if let Some(reader) = &self.issue_associations
      && let Ok(Some(association)) = reader.issue_work_association(summary.project_id, summary.work_id).await
      && association.project_id == summary.project_id
      && association.work_id == summary.work_id
      && association.run_id == summary.id
    {
      let resource = crate::management_security::instance_resource(ManagementResourceKind::Issue, association.issue_id)
        .map_err(|_| ApplicationError::invalid())?;
      if let Ok(grant) = self.policy.authorize(context, ManagementAction::View, &resource).await
        && (matches!(grant.visibility().view(), crate::ManagementVisibilityView::All)
          || matches!(grant.visibility().view(),crate::ManagementVisibilityView::Restricted(resources) if resources.contains(&resource)))
      {
        summary.issue_association = Some(association);
      }
    }
    Ok(summary)
  }
}

#[cfg(any(test, feature = "test-support"))]
#[path = "discovery_execution_tests.rs"]
pub(crate) mod execution_tests;
