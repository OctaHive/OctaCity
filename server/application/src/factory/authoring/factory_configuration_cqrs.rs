use std::sync::Arc;

use async_trait::async_trait;
use octacity_server_domain::{ProjectId, Timestamp};
use octacity_server_factory::{
  FactoryConfiguration, FactoryConfigurationDraft, FactoryConfigurationId, FactoryConfigurationRef,
  FactoryConfigurationVersion, FactoryDigest, FactoryFlowConfiguration,
};
use octacity_server_store::{
  CreateFactoryConfiguration, FactoryConfigurationAvailability, FactoryConfigurationMutationIntent,
  FactoryConfigurationStore, FactoryFlowDefinitionStore, IdempotencyKey, ReplaceFactoryConfiguration,
  ReplayFactoryConfigurationMutation,
};

pub use octacity_server_store::{
  CurrentFactoryConfigurationPage as FactoryConfigurationPageProjection, FactoryConfigurationPagePosition,
};

use crate::{
  ApplicationError, Command, ManagementAction, ManagementAuthorizationMapping, ManagementAuthorizationTarget,
  ManagementResourceKind, ManagementResourceResult, MutationDisposition, Query,
  management_security::{audited_mutation, instance_resource, owned_collection_resource},
};

/// Lists visible current configurations in newest-first composite order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ListProjectFactoryConfigurationsQuery {
  page: octacity_server_store::ListProjectFactoryConfigurations,
}

impl ListProjectFactoryConfigurationsQuery {
  /// Validates pagination before authorization and store dispatch.
  pub fn try_new(
    project_id: ProjectId,
    after: Option<FactoryConfigurationPagePosition>,
    limit: u16,
  ) -> Result<Self, ApplicationError> {
    Ok(Self {
      page: octacity_server_store::ListProjectFactoryConfigurations::new(
        project_id,
        after,
        limit,
        octacity_server_store::FactoryConfigurationListVisibility::none(),
      )?,
    })
  }

  /// Borrows the validated page input; the handler supplies authorization visibility.
  #[must_use]
  pub const fn page(&self) -> &octacity_server_store::ListProjectFactoryConfigurations {
    &self.page
  }
}

impl Query for ListProjectFactoryConfigurationsQuery {
  type Outcome = FactoryConfigurationPageProjection;
}

impl ManagementAuthorizationTarget for ListProjectFactoryConfigurationsQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::View,
    ManagementResourceKind::FactoryConfiguration,
    ManagementResourceKind::Project,
  );

  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FactoryConfiguration,
      ManagementResourceKind::Project,
      self.page.project_id(),
    )
  }
}

/// Creates one immutable Factory Configuration identity and version one.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CreateFactoryConfigurationCommand {
  /// Stable Factory Configuration identity.
  pub id: FactoryConfigurationId,
  /// Existing owning Project.
  pub project_id: ProjectId,
  /// Digest of the canonical submitted definition.
  pub definition_digest: FactoryDigest,
  /// Complete unresolved initial definition.
  pub draft: FactoryConfigurationDraft,
  /// Stable replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Authoritative publication time.
  pub published_at: Timestamp,
}

impl Command for CreateFactoryConfigurationCommand {
  type Outcome = FactoryConfigurationCommandOutcome;
}

impl ManagementAuthorizationTarget for CreateFactoryConfigurationCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::Create,
    ManagementResourceKind::FactoryConfiguration,
    ManagementResourceKind::Project,
  );

  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FactoryConfiguration,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}

/// Publishes the immediately following immutable Factory Configuration version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ReplaceFactoryConfigurationCommand {
  /// Existing Factory Configuration identity.
  pub id: FactoryConfigurationId,
  /// Version that must still be current.
  pub expected_current_version: FactoryConfigurationVersion,
  /// Digest of the canonical submitted definition.
  pub definition_digest: FactoryDigest,
  /// Complete unresolved replacement definition.
  pub draft: FactoryConfigurationDraft,
  /// Stable replay identity.
  pub idempotency_key: IdempotencyKey,
  /// Authoritative publication time.
  pub published_at: Timestamp,
}

impl Command for ReplaceFactoryConfigurationCommand {
  type Outcome = FactoryConfigurationCommandOutcome;
}

impl ManagementAuthorizationTarget for ReplaceFactoryConfigurationCommand {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::Publish, ManagementResourceKind::FactoryConfiguration);

  fn management_resource(&self) -> ManagementResourceResult {
    instance_resource(ManagementResourceKind::FactoryConfiguration, self.id)
  }
}

/// Resolves the next visible publication without allocating or publishing a version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ValidateFactoryConfigurationQuery {
  /// Current version the caller intends to replace, when supplied.
  pub expected_current_version: Option<FactoryConfigurationVersion>,
  /// Prospective stable Factory Configuration identity.
  pub id: FactoryConfigurationId,
  /// Existing owning Project.
  pub project_id: ProjectId,
  /// Digest of the canonical candidate definition.
  pub definition_digest: FactoryDigest,
  /// Complete unresolved candidate.
  pub draft: FactoryConfigurationDraft,
}

impl Query for ValidateFactoryConfigurationQuery {
  type Outcome = FactoryConfigurationValidation;
}

impl ManagementAuthorizationTarget for ValidateFactoryConfigurationQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping = ManagementAuthorizationMapping::owned_collection(
    ManagementAction::Create,
    ManagementResourceKind::FactoryConfiguration,
    ManagementResourceKind::Project,
  );

  fn management_resource(&self) -> ManagementResourceResult {
    owned_collection_resource(
      ManagementResourceKind::FactoryConfiguration,
      ManagementResourceKind::Project,
      self.project_id,
    )
  }
}

/// Reads one exact immutable Factory Configuration version.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GetFactoryConfigurationQuery {
  /// Stable Factory Configuration identity.
  pub id: FactoryConfigurationId,
  /// Exact immutable version.
  pub version: FactoryConfigurationVersion,
}

impl Query for GetFactoryConfigurationQuery {
  type Outcome = FactoryConfigurationProjection;
}

impl ManagementAuthorizationTarget for GetFactoryConfigurationQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::View, ManagementResourceKind::FactoryConfiguration);

  fn management_resource(&self) -> ManagementResourceResult {
    instance_resource(ManagementResourceKind::FactoryConfiguration, self.id)
  }
}

/// Discovers the current immutable version of one Factory Configuration.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GetCurrentFactoryConfigurationQuery {
  /// Stable Factory Configuration identity.
  pub id: FactoryConfigurationId,
}

impl Query for GetCurrentFactoryConfigurationQuery {
  type Outcome = FactoryConfigurationProjection;
}

impl ManagementAuthorizationTarget for GetCurrentFactoryConfigurationQuery {
  const AUTHORIZATION: ManagementAuthorizationMapping =
    ManagementAuthorizationMapping::instance(ManagementAction::View, ManagementResourceKind::FactoryConfiguration);

  fn management_resource(&self) -> ManagementResourceResult {
    instance_resource(ManagementResourceKind::FactoryConfiguration, self.id)
  }
}

/// Safe application projection of one immutable Factory Configuration version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryConfigurationProjection {
  /// Fully resolved immutable configuration.
  pub configuration: FactoryConfiguration,
  /// Authoritative publication time.
  pub published_at: Timestamp,
}

/// Safe validation diagnostics shared by previews and rejected publications.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub struct FactoryValidationDiagnostics {
  /// Existing owner scopes and ceilings; absent when the submitted graph is not valid.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub constraints: Option<crate::FactoryEffectiveConstraints>,
  /// Normalized field errors; values and hidden catalogue identities are omitted.
  pub errors: Vec<FactoryValidationIssue>,
  /// Fields whose references cannot be selected under the current grant.
  pub unavailable_references: Vec<String>,
  /// Exact required execution contracts selected from visible choices.
  pub required_node_capabilities: Vec<octacity_server_factory::ImmutableReference>,
  /// Exact tool/plugin contracts needed by ordinary Build execution.
  pub required_agent_capabilities: Vec<octacity_server_factory::ImmutableReference>,
  /// Semantic categories the backend must enforce, including denied categories.
  pub required_backend_capabilities: Vec<octacity_server_factory::PermissionCategory>,
  /// Definition/node ceilings after intersecting the enclosing Flow permissions.
  pub effective_permissions: Vec<FactoryEffectiveNodePermissions>,
  /// Stable warnings that contain no provider data or credential identities.
  pub warnings: Vec<&'static str>,
}
/// Effective authoring ceiling; Agent-local grants can narrow it again at dispatch.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FactoryEffectiveNodePermissions {
  /// Exact immutable definition owning the node.
  pub definition: octacity_server_factory::FlowDefinitionRef,
  /// Arbitrary caller-selected logical node key.
  pub node: octacity_server_factory::FactoryKey,
  /// Effective Flow/definition/node permission intersection.
  pub permissions: octacity_server_factory::FactoryPermissionSet,
  /// Original operator request, without silent clamping.
  pub requested: octacity_server_factory::FactoryPermissionSet,
  /// Existing immutable owners contributing this authoring ceiling.
  pub sources: Vec<&'static str>,
  /// Candidate-specific execution ceilings; selection does not grant an Agent or backend.
  pub profiles: Vec<FactoryEffectiveProfilePermissions>,
  /// Current placement/local enforcement cannot be inferred from an editable Flow.
  pub unresolved_sources: Vec<&'static str>,
}
/// Exact candidate execution policy, projected by the same helper as ordinary dispatch.
#[derive(Clone, Debug, Eq, PartialEq, serde::Serialize)]
pub struct FactoryEffectiveProfilePermissions {
  /// Exact selected declaration, never an inferred latest profile.
  pub profile: octacity_server_factory::FactoryRoleProfileRef,
  /// Profile request narrowed by its immutable watchdog.
  pub permissions: octacity_server_factory::FactoryPermissionSet,
  /// Policy lineage; this is a ceiling explanation, not an execution grant.
  pub sources: Vec<&'static str>,
}
/// One stable field-associated validation failure.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize)]
pub struct FactoryValidationIssue {
  /// Public immutable policy and execution identity explaining a startup denial.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub access_conflict: Option<octacity_server_factory::FactoryAccessProfileConflict>,
  /// Offending budget dimension, omitted on unrelated historical diagnostics.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub resource: Option<&'static str>,
  /// Exact request in the offending dimension's unit.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub requested: Option<u64>,
  /// Existing owner's maximum; never a silently substituted request.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub maximum: Option<u64>,
  /// Existing owner that limits this field; never an inferred permission grant.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub ceiling: Option<&'static str>,
  /// JSON pointer into the submitted draft, or relative to the exact binding below.
  pub field: String,
  /// Stable safe classification, without provider errors or submitted values.
  pub code: &'static str,
  /// Stable enclosing definition; node fields use paths relative to this binding.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub definition: Option<octacity_server_factory::FlowDefinitionRef>,
  /// Stable caller node key, independent of canonical ordering.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub node: Option<octacity_server_factory::FactoryKey>,
  /// Stable slot named by both conflicting outcome declarations.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub issue_slot: Option<String>,
  /// Named outcome in the declaring step, for Issue slot conflicts.
  #[serde(skip_serializing_if = "Option::is_none")]
  pub outcome: Option<octacity_server_factory::FactoryKey>,
}
impl FactoryValidationIssue {
  fn exceeded(
    field: &'static str,
    code: &'static str,
    ceiling: &'static str,
    resource: &'static str,
    requested: u64,
    maximum: u64,
  ) -> Self {
    Self {
      field: field.into(),
      code,
      ceiling: Some(ceiling),
      resource: Some(resource),
      requested: Some(requested),
      maximum: Some(maximum),
      ..Self::default()
    }
  }
}
impl FactoryValidationDiagnostics {
  /// Constructs a complete field issue without depending on an existing error's layout.
  pub(crate) fn single_issue(field: impl Into<String>, code: &'static str, ceiling: Option<&'static str>) -> Self {
    Self {
      errors: vec![FactoryValidationIssue {
        field: field.into(),
        code,
        ceiling,
        ..FactoryValidationIssue::default()
      }],
      ..Self::default()
    }
  }

  pub(crate) fn constraint_ceiling_error(error: &octacity_server_factory::FactoryError) -> Option<ApplicationError> {
    use octacity_server_factory::{FactoryError, FlowBudgetCeiling};
    let issue = match error {
      FactoryError::FlowDocumentTooLarge { actual, maximum } => FactoryValidationIssue::exceeded(
        "/",
        "flow_size_exceeds_ceiling",
        "flow_document",
        "document_bytes",
        *actual as u64,
        *maximum as u64,
      ),
      FactoryError::ConfigurationDocumentTooLarge { actual, maximum } => FactoryValidationIssue::exceeded(
        "/",
        "configuration_size_exceeds_ceiling",
        "configuration_document",
        "document_bytes",
        *actual as u64,
        *maximum as u64,
      ),
      FactoryError::ConfigurationNodeCapacityExceeded { requested, maximum } => FactoryValidationIssue::exceeded(
        "/flow/limits/max_wip",
        "concurrency_exceeds_ceiling",
        "configuration_wip",
        "active_nodes",
        (*requested).into(),
        (*maximum).into(),
      ),
      FactoryError::FlowNodeCapacityExceeded {
        definition,
        requested,
        maximum,
      } => {
        let mut issue = FactoryValidationIssue::exceeded(
          "/execution/max_active_nodes",
          "concurrency_exceeds_ceiling",
          "flow_admission",
          "active_nodes",
          (*requested).into(),
          (*maximum).into(),
        );
        issue.definition = Some(*definition);
        issue
      }
      FactoryError::BudgetCeilingExceeded { context } => {
        let field = match context.ceiling {
          FlowBudgetCeiling::Definition => "/budget",
          FlowBudgetCeiling::Admission => "/execution/budget",
          FlowBudgetCeiling::Configuration => "/flow/limits/budget",
        };
        let mut issue = FactoryValidationIssue::exceeded(
          field,
          "budget_exceeds_ceiling",
          context.ceiling.as_str(),
          context.violation.resource.as_str(),
          context.violation.requested,
          context.violation.maximum,
        );
        issue.definition = (context.ceiling != FlowBudgetCeiling::Configuration).then_some(context.definition);
        issue.node = context.node.clone();
        issue
      }
      _ => return None,
    };
    Some(ApplicationError::FactoryValidation(Box::new(Self {
      errors: vec![issue],
      ..Self::default()
    })))
  }
  /// Explains the distinct Configuration-wide and admitted-Run ceilings after validation.
  #[must_use]
  pub fn for_configuration(configuration: &FactoryConfiguration) -> Self {
    let mut diagnostics = Self::for_flow(configuration.flow());
    if let Some(constraints) = &mut diagnostics.constraints {
      constraints.include_configuration(configuration);
    }
    diagnostics
  }
  /// Builds safe diagnostics from an already resolved and validated graph.
  #[must_use]
  pub fn for_flow(flow: &octacity_server_factory::FactoryFlowConfiguration) -> Self {
    let mut nodes = std::collections::BTreeSet::new();
    let mut agents = std::collections::BTreeSet::new();
    let mut effective_permissions = vec![];
    for definition in flow.closure.definitions() {
      let ceiling = flow
        .limits
        .permissions()
        .intersection(definition.execution().permissions());
      for node in definition.nodes() {
        effective_permissions.push(FactoryEffectiveNodePermissions {
          definition: definition.reference(),
          node: node.key().clone(),
          permissions: ceiling.intersection(node.permissions()),
          requested: node.permissions().clone(),
          sources: vec!["flow_admission", "flow_definition", "node"],
          profiles: node
            .profile_selection()
            .into_iter()
            .flat_map(|selection| selection.candidates.values())
            .map(|candidate| FactoryEffectiveProfilePermissions {
              profile: candidate.profile.reference().clone(),
              permissions: candidate
                .profile
                .definition()
                .execution_permissions_for_step(&ceiling.intersection(node.permissions())),
              sources: vec![
                "role_profile",
                "profile_budget",
                "node",
                "flow_definition",
                "flow_admission",
              ],
            })
            .collect(),
          unresolved_sources: if node.build_bindings().next().is_some() {
            vec![
              "project_policy",
              "installed_runtime_policy",
              "agent_local",
              "backend_placement",
            ]
          } else {
            vec![]
          },
        });
        nodes.extend(
          node
            .permissions()
            .plugins()
            .chain(node.permissions().executables())
            .chain(node.permissions().tools())
            .cloned(),
        );
        if let Some(action) = node.action() {
          nodes.insert(action.plugin().clone());
        }
        for build in node.build_bindings() {
          agents.extend([build.tool.clone(), build.plugin.clone(), build.model_or_tool.clone()]);
          agents.insert(build.result_tool().clone());
          for evidence in &build.evidence {
            agents.extend([evidence.tool().clone(), evidence.plugin().clone()]);
          }
        }
      }
    }
    nodes.extend(agents.iter().cloned());
    Self {
      constraints: Some(crate::FactoryEffectiveConstraints::for_flow(flow)),
      required_node_capabilities: nodes.into_iter().collect(),
      required_agent_capabilities: agents.into_iter().collect(),
      required_backend_capabilities: octacity_server_factory::PermissionCategory::ALL.to_vec(),
      effective_permissions,
      warnings: vec!["agent_local_permissions_resolved_at_dispatch"],
      ..Self::default()
    }
  }
  pub(crate) fn invalid(field: impl Into<String>) -> ApplicationError {
    ApplicationError::FactoryValidation(Box::new(Self::single_issue(field, "invalid_contract", None)))
  }
  pub(crate) fn issue_presentation_error(error: &octacity_server_factory::FactoryError) -> Option<ApplicationError> {
    use octacity_server_factory::FactoryError;
    match error {
      FactoryError::InvalidIssuePresentation { context } => Some(Self::invalid_binding(
        context.definition,
        &context.node,
        &format!("/outcomes/{}/{}", context.outcome_index, context.field),
      )),
      FactoryError::AmbiguousIssuePresentationSlot { context } => {
        let slot = context.slot.to_string();
        Some(ApplicationError::FactoryValidation(Box::new(Self {
          errors: context
            .producers
            .iter()
            .map(|producer| FactoryValidationIssue {
              definition: Some(producer.definition),
              node: Some(producer.node.clone()),
              field: format!("/outcomes/{}/issue_presentation", producer.outcome_index),
              code: "ambiguous_issue_presentation_slot",
              issue_slot: Some(slot.clone()),
              outcome: Some(producer.outcome.clone()),
              ..FactoryValidationIssue::default()
            })
            .collect(),
          ..Self::default()
        })))
      }
      _ => None,
    }
  }
  pub(crate) fn flow_validation_error(error: &octacity_server_factory::FactoryError) -> Option<ApplicationError> {
    Self::constraint_ceiling_error(error)
      .or_else(|| Self::issue_presentation_error(error))
      .or_else(|| match error {
        octacity_server_factory::FactoryError::InvalidConfiguration {
          field: "Flow terminal schema compatibility",
        } => Some(ApplicationError::FactoryValidation(Box::new(Self::single_issue(
          "/root/terminals",
          "invalid_contract",
          None,
        )))),
        octacity_server_factory::FactoryError::InvalidConfiguration { field }
          if field.starts_with("issue_snapshot") =>
        {
          Some(Self::invalid(format!("/{field}")))
        }
        _ => None,
      })
  }
  pub(crate) fn invalid_binding(
    definition: octacity_server_factory::FlowDefinitionRef,
    node: &octacity_server_factory::FactoryKey,
    field: &str,
  ) -> ApplicationError {
    let ApplicationError::FactoryValidation(mut report) = Self::invalid(field) else {
      unreachable!()
    };
    report.errors[0].definition = Some(definition);
    report.errors[0].node = Some(node.clone());
    ApplicationError::FactoryValidation(report)
  }
  pub(crate) fn unavailable_binding(
    definition: octacity_server_factory::FlowDefinitionRef,
    node: Option<&octacity_server_factory::FactoryKey>,
    field: &str,
  ) -> ApplicationError {
    let ApplicationError::FactoryValidation(mut report) = Self::unavailable(field) else {
      unreachable!()
    };
    report.errors[0].definition = Some(definition);
    report.errors[0].node = node.cloned();
    ApplicationError::FactoryValidation(report)
  }
  pub(crate) fn unavailable(field: impl Into<String>) -> ApplicationError {
    Self::unavailable_with_code(field, "unavailable_reference")
  }
  /// Retains an unavailable-reference marker alongside its specific safe prerequisite code.
  pub(crate) fn unavailable_with_code(field: impl Into<String>, code: &'static str) -> ApplicationError {
    let field = field.into();
    ApplicationError::FactoryValidation(Box::new(Self {
      unavailable_references: vec![field.clone()],
      ..Self::single_issue(field, code, None)
    }))
  }
  pub(crate) fn from_factory_error(error: octacity_server_factory::FactoryError) -> ApplicationError {
    if let Some(diagnostics) = Self::flow_validation_error(&error) {
      return diagnostics;
    }
    use octacity_server_factory::{FactoryChoiceKind, FactoryError};
    if let FactoryError::InvalidFlowSchemaChoice { choice } = &error {
      return Self::invalid(format!("/flow/data_schemas/{choice}"));
    }
    if let FactoryError::UnknownChoiceAlias { kind } = error {
      let field = match kind {
        FactoryChoiceKind::AdmissionPolicy => "/admission_policy",
        FactoryChoiceKind::PermissionCeiling => "/permission_ceiling",
        _ => "/flow",
      };
      return Self::unavailable(field);
    }
    ApplicationError::FactoryValidation(Box::new(Self {
      errors: vec![FactoryValidationIssue {
        field: "/flow".to_owned(),
        code: "invalid_contract",
        ..FactoryValidationIssue::default()
      }],
      ..Self::default()
    }))
  }
}

/// Successful non-mutating validation and exact alias-resolution preview.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryConfigurationValidation {
  /// Prospective resolved configuration; it has not been persisted.
  pub configuration: FactoryConfiguration,
  /// Safe field diagnostics, effective ceilings and required capabilities.
  pub diagnostics: FactoryValidationDiagnostics,
}

/// Result of creating or replacing one Factory Configuration version.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryConfigurationCommandOutcome {
  /// Whether the mutation was newly applied or exactly replayed.
  pub disposition: MutationDisposition,
  /// Immutable configuration committed by the original command.
  pub configuration: FactoryConfigurationProjection,
}

// Only legacy report validation needs the previous Flow. Replacement already
// has it, while a preview can defer loading the exact version.
enum PreviousConfigurationFlow<'a> {
  Loaded(&'a FactoryFlowConfiguration),
  Version(FactoryConfigurationVersion),
}

/// Typed Factory Configuration command and query handlers backed by one narrow port.
pub struct FactoryConfigurationHandlers<S> {
  store: Arc<S>,
  project_policies: Option<Arc<dyn octacity_server_store::FactoryProjectPolicyStore>>,
  repositories: Option<Arc<dyn octacity_server_store::ConfigurationStore>>,
  verification_inputs: Option<Arc<dyn octacity_server_store::ProjectInputQueryStore>>,
  published_flows: Option<Arc<dyn FactoryFlowDefinitionStore>>,
  policy: Arc<dyn crate::ManagementAuthorizationPolicy>,
  source_actions: Option<Arc<dyn crate::FactoryStageSourceAuthorizer>>,
  issue_status_actions: Option<Arc<dyn crate::FactoryIssueStatusAuthorizer>>,
  issue_properties: Option<Arc<dyn octacity_server_store::IssuePropertyStore>>,
}

impl<S> FactoryConfigurationHandlers<S> {
  /// Shares the management policy for dependency visibility before alias resolution.
  #[must_use]
  pub fn with_policy(store: Arc<S>, policy: Arc<dyn crate::ManagementAuthorizationPolicy>) -> Self {
    Self {
      store,
      project_policies: None,
      repositories: None,
      verification_inputs: None,
      published_flows: None,
      policy,
      source_actions: None,
      issue_status_actions: None,
      issue_properties: None,
    }
  }

  /// Resolves exact Project policy pins through their existing durable owner.
  #[must_use]
  pub fn with_project_policies(mut self, owner: Arc<dyn octacity_server_store::FactoryProjectPolicyStore>) -> Self {
    self.project_policies = Some(owner);
    self
  }

  /// Revalidates exact code declarations through the existing Project Repository owner.
  #[must_use]
  pub fn with_repositories(mut self, repositories: Arc<dyn octacity_server_store::ConfigurationStore>) -> Self {
    self.repositories = Some(repositories);
    self
  }

  /// Resolves explicit protected verification selections through the private Project input owner.
  #[must_use]
  pub fn with_verification_inputs(mut self, inputs: Arc<dyn octacity_server_store::ProjectInputQueryStore>) -> Self {
    self.verification_inputs = Some(inputs);
    self
  }

  /// Reads exact predecessor contracts from the existing published Flow owner.
  #[must_use]
  pub fn with_published_flows(mut self, flows: Arc<dyn FactoryFlowDefinitionStore>) -> Self {
    self.published_flows = Some(flows);
    self
  }

  /// Creates handlers from a backend-neutral Factory Configuration port.
  #[must_use]
  pub fn new(store: Arc<S>) -> Self {
    Self::with_policy(store, Arc::new(crate::TrustedNetworkManagementPolicy))
  }
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<ListProjectFactoryConfigurationsQuery> for FactoryConfigurationHandlers<S>
where
  S: octacity_server_store::FactoryDiscoveryStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: ListProjectFactoryConfigurationsQuery,
  ) -> Result<FactoryConfigurationPageProjection, Self::Error> {
    Ok(
      self
        .store
        .list_project_factory_configurations(octacity_server_store::ListProjectFactoryConfigurations::new(
          query.page.project_id(),
          query.page.after(),
          query.page.limit().get(),
          grant
            .visibility_for::<ListProjectFactoryConfigurationsQuery>()
            .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?,
        )?)
        .await?,
    )
  }
}

impl<S> FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore,
{
  /// Enables typed stage effects using current installed Source/Reporter authorization.
  #[must_use]
  pub fn with_source_actions(mut self, authorizer: Arc<dyn crate::FactoryStageSourceAuthorizer>) -> Self {
    self.source_actions = Some(authorizer);
    self
  }
  /// Reviews installed classification mappings against the existing Project catalog.
  #[must_use]
  pub fn with_issue_properties(mut self, properties: Arc<dyn octacity_server_store::IssuePropertyStore>) -> Self {
    self.issue_properties = Some(properties);
    self
  }
  /// Enables local status actions using exact visible Project workflow versions.
  #[must_use]
  pub fn with_issue_status_actions(mut self, authorizer: Arc<dyn crate::FactoryIssueStatusAuthorizer>) -> Self {
    self.issue_status_actions = Some(authorizer);
    self
  }
  async fn resolve(
    &self,
    context: &crate::ManagementRequestContext,
    reference: FactoryConfigurationRef,
    draft: FactoryConfigurationDraft,
    previous: Option<PreviousConfigurationFlow<'_>>,
  ) -> Result<FactoryConfigurationValidation, ApplicationError> {
    let project_id = reference.project_id();
    for (field, owner) in [
      (
        "/admission_policy",
        draft.admission_policy.project_policy().map(|r| r.project_id),
      ),
      (
        "/permission_ceiling",
        draft.permission_ceiling.project_policy().map(|r| r.project_id),
      ),
    ] {
      if owner.is_some_and(|owner| owner != project_id) {
        return Err(FactoryValidationDiagnostics::unavailable(field));
      }
    }
    let choices = crate::factory::authoring::factory_configuration_choices::visible_factory_choices(
      self.store.as_ref(),
      self.policy.as_ref(),
      context,
      project_id,
    )
    .await?;
    if let Some(flow) = &draft.flow {
      use super::factory_configuration_choices::FlowChoiceValidation;
      let verifier_builds = crate::factory::authoring::factory_configuration_choices::validate_flow_choices(
        flow,
        &choices,
        "/flow",
        FlowChoiceValidation::RetainedFlow,
      )?;
      if let Some(error) = verifier_builds
        .iter()
        .find_map(crate::factory::execution::factory_code_sources::ProjectVerifierBuild::legacy_report_error)
      {
        let retains_flow = match previous {
          Some(PreviousConfigurationFlow::Loaded(prior)) => prior.closure == flow.closure,
          Some(PreviousConfigurationFlow::Version(version)) => {
            let prior = self
              .store
              .factory_configuration_version(reference.id(), version)
              .await?;
            prior.configuration.flow().closure == flow.closure
          }
          None => false,
        };
        if !retains_flow && !self.is_published_project_flow(context, project_id, flow).await? {
          return Err(error);
        }
      }
      crate::factory::execution::factory_code_sources::validate_project_verifier_environments(
        self.store.as_ref(),
        project_id,
        &verifier_builds,
      )
      .await?;
      let _ = crate::factory::issue_snapshot::resolve(
        flow,
        project_id,
        self.issue_properties.as_deref(),
        self.policy.as_ref(),
        context,
      )
      .await?;
      super::factory_flow_definition::validate_accepted_predecessor(
        flow,
        project_id,
        self.published_flows.as_deref(),
        self.policy.as_ref(),
        context,
      )
      .await?;
      crate::factory::validation::factory_verification_supplement::validate_verification_selections(
        flow,
        project_id,
        self.verification_inputs.as_deref(),
        crate::FactoryExecutionClock::now(&crate::SystemFactoryExecutionClock)?,
        Some((self.policy.as_ref(), context)),
        Default::default(),
      )
      .await?;
      crate::factory::execution::factory_code_sources::validate_sources(
        &flow.closure,
        project_id,
        self.repositories.as_deref(),
        self.policy.as_ref(),
        context,
        Default::default(),
      )
      .await?;
      crate::factory::sources::factory_stage_source_update::validate_flow_source_updates(
        flow,
        self.source_actions.as_deref(),
        context,
        project_id,
      )
      .await?;
      crate::factory::reporting::factory_issue_status_authoring::validate_flow_issue_status_actions(
        flow,
        self.issue_status_actions.as_deref(),
        context,
        project_id,
      )
      .await?;
      crate::factory::reporting::factory_issue_classification_authoring::validate_publication(
        flow,
        &choices,
        self.issue_properties.as_deref(),
        self.policy.as_ref(),
        context,
        project_id,
      )
      .await?;
    }
    let mut draft = draft;
    let policies = super::factory_configuration_policies::resolve_for_publication(
      self.project_policies.as_deref(),
      self.policy.as_ref(),
      context,
      project_id,
      &mut draft,
      &choices,
    )
    .await?;
    let configuration = FactoryConfiguration::publish(
      reference.id(),
      reference.version(),
      project_id,
      reference.definition_digest(),
      draft,
      &choices,
    )
    .map_err(FactoryValidationDiagnostics::from_factory_error)?;
    super::factory_configuration_policies::validate(configuration, policies.as_deref())
  }

  async fn is_published_project_flow(
    &self,
    context: &crate::ManagementRequestContext,
    project: ProjectId,
    flow: &FactoryFlowConfiguration,
  ) -> Result<bool, ApplicationError> {
    let Some(store) = self.published_flows.as_deref() else {
      return Ok(false);
    };
    let root = flow.closure.root();
    if super::factory_configuration_choices::require_visible_reference(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::FlowDefinition,
      root.id(),
    )
    .await
    .is_err()
    {
      return Ok(false);
    }
    match store.factory_flow_definition(root.id(), Some(root.version())).await {
      Ok(published) => Ok(published.project_id == project && published.flow.closure == flow.closure),
      Err(octacity_server_store::StoreError::NotFound { .. }) => Ok(false),
      Err(error) => Err(error.into()),
    }
  }
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<crate::ListFactoryConfigurationChoicesQuery> for FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    grant: &crate::ManagementAuthorizationGrant,
    query: crate::ListFactoryConfigurationChoicesQuery,
  ) -> Result<crate::FactoryConfigurationChoicePageProjection, Self::Error> {
    use crate::{
      FactoryChoiceIdentity, FactoryChoiceReferenceProjection, FactoryConfigurationChoicePageProjection,
      FactoryConfigurationChoiceProjection,
    };
    let visibility = grant
      .visibility_for::<crate::ListFactoryConfigurationChoicesQuery>()
      .map_err(|_| ApplicationError::InvalidAuthorizationVisibility)?;
    if visibility.kind() == octacity_server_store::ReadVisibilityKind::None {
      return Ok(FactoryConfigurationChoicePageProjection::default());
    }
    let FactoryConfigurationAvailability::Available(choices) = self
      .store
      .factory_configuration_availability(query.project_id())
      .await?
    else {
      return Err(ApplicationError::capability_unavailable());
    };
    let entries = choices.entries();
    let visible_references = entries
      .references
      .iter()
      .filter(|entry| {
        visibility.allows(&FactoryChoiceIdentity {
          project_id: query.project_id(),
          kind: entry.kind,
          alias: entry.alias.clone(),
        })
      })
      .cloned()
      .collect::<Vec<_>>();

    let mut items = entries
      .references
      .into_iter()
      .map(|entry| FactoryConfigurationChoiceProjection {
        metadata: choices.choice_metadata(entry.kind, &entry.alias).cloned(),
        identity: FactoryChoiceIdentity {
          project_id: query.project_id(),
          kind: entry.kind,
          alias: entry.alias,
        },
        reference: FactoryChoiceReferenceProjection::Immutable(entry.reference),
      })
      .chain(
        entries
          .build_configurations
          .into_iter()
          .filter(|(_, reference)| reference.project_id() == query.project_id())
          .map(|(alias, reference)| FactoryConfigurationChoiceProjection {
            metadata: choices
              .choice_metadata(octacity_server_factory::FactoryChoiceKind::BuildConfiguration, &alias)
              .cloned(),
            identity: FactoryChoiceIdentity {
              project_id: query.project_id(),
              kind: octacity_server_factory::FactoryChoiceKind::BuildConfiguration,
              alias,
            },
            reference: FactoryChoiceReferenceProjection::BuildConfiguration(reference),
          }),
      )
      .filter(|item| visibility.allows(&item.identity))
      .filter(|item| query.kind().is_none_or(|kind| item.identity.kind == kind))
      .collect::<Vec<_>>();
    for item in &mut items {
      if let Some(metadata) = &mut item.metadata {
        // Resolve planning choices only through the authorized current Issue catalog.
        metadata.issue_classification = None;
        metadata.decision_signal = None;
        if metadata.permission_declarations.as_ref().is_some_and(|permissions| {
          !crate::factory::authoring::factory_configuration_choices::permissions_selectable(
            permissions,
            &visible_references,
          )
        }) {
          metadata.permission_declarations = None;
        }

        if visibility.kind() == octacity_server_store::ReadVisibilityKind::Restricted
          && metadata.profile_selection.as_ref().is_some_and(|selector| {
            use octacity_server_factory::FactoryChoiceKind as Kind;
            [
              (Kind::DecisionSignalProvider, &selector.provider),
              (Kind::DecisionSignalAdapter, &selector.adapter),
              (Kind::DecisionSignalModel, &selector.model),
              (Kind::DecisionSignalQuestionSet, &selector.question_set),
            ]
            .iter()
            .any(|(kind, reference)| {
              !visible_references
                .iter()
                .any(|entry| entry.kind == *kind && &entry.reference == *reference)
            })
          })
        {
          metadata.profile_selection = None;
        }

        metadata.compatible_choices.retain(|choice| {
          (choice.kind != octacity_server_factory::FactoryChoiceKind::BuildConfiguration
            || choices
              .resolve_build_configuration(&choice.alias)
              .is_ok_and(|reference| reference.project_id() == query.project_id()))
            && visibility.allows(&FactoryChoiceIdentity {
              project_id: query.project_id(),
              kind: choice.kind,
              alias: choice.alias.clone(),
            })
        });
      }
    }
    let total = items.len() as u64;
    items.sort_by(|left, right| left.identity.cmp(&right.identity));
    items.retain(|item| query.after().is_none_or(|after| &item.identity > after));
    let has_more = items.len() > usize::from(query.limit());
    items.truncate(usize::from(query.limit()));
    let next_cursor = has_more
      .then(|| items.last().map(|item| item.identity.clone()))
      .flatten();
    let project_policy_defaults = match &self.project_policies {
      Some(owner)
        if crate::factory::authoring::factory_configuration_choices::require_visible_reference(
          self.policy.as_ref(),
          _context,
          ManagementResourceKind::Project,
          query.project_id(),
        )
        .await
        .is_ok() =>
      {
        owner.factory_project_policy_defaults(query.project_id()).await?
      }
      _ => None,
    };
    Ok(FactoryConfigurationChoicePageProjection {
      project_policy_defaults,
      total,
      items,
      next_cursor,
    })
  }
}

#[async_trait]
impl<S> crate::ManagementCommandUseCase<CreateFactoryConfigurationCommand> for FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_command(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    command: CreateFactoryConfigurationCommand,
  ) -> Result<FactoryConfigurationCommandOutcome, Self::Error> {
    let intent = FactoryConfigurationMutationIntent::Create {
      id: command.id,
      project_id: command.project_id,
      definition_digest: command.definition_digest,
      draft: command.draft.clone(),
    };
    if let Some(outcome) = self
      .store
      .replay_factory_configuration_mutation(audited_mutation(
        context,
        ReplayFactoryConfigurationMutation {
          idempotency_key: command.idempotency_key.clone(),
          intent: intent.clone(),
        },
      )?)
      .await?
    {
      return Ok(outcome.into());
    }
    let configuration = self
      .resolve(
        context,
        FactoryConfigurationRef::new(
          command.id,
          FactoryConfigurationVersion::INITIAL,
          command.project_id,
          command.definition_digest,
        ),
        command.draft,
        None,
      )
      .await?
      .configuration;
    let outcome = self
      .store
      .create_factory_configuration(audited_mutation(
        context,
        CreateFactoryConfiguration {
          configuration,
          idempotency_key: command.idempotency_key,
          published_at: command.published_at,
          intent,
        },
      )?)
      .await?;
    Ok(outcome.into())
  }
}

#[async_trait]
impl<S> crate::ManagementCommandUseCase<ReplaceFactoryConfigurationCommand> for FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_command(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    command: ReplaceFactoryConfigurationCommand,
  ) -> Result<FactoryConfigurationCommandOutcome, Self::Error> {
    let intent = FactoryConfigurationMutationIntent::Replace {
      id: command.id,
      expected_current_version: command.expected_current_version,
      definition_digest: command.definition_digest,
      draft: command.draft.clone(),
    };
    if let Some(outcome) = self
      .store
      .replay_factory_configuration_mutation(audited_mutation(
        context,
        ReplayFactoryConfigurationMutation {
          idempotency_key: command.idempotency_key.clone(),
          intent: intent.clone(),
        },
      )?)
      .await?
    {
      return Ok(outcome.into());
    }
    let current = self.store.current_factory_configuration(command.id).await?;
    if current.configuration.reference().version() != command.expected_current_version {
      return Err(ApplicationError::PreconditionFailed);
    }

    let next_version = next_configuration_version(command.expected_current_version)?;
    let configuration = self
      .resolve(
        context,
        FactoryConfigurationRef::new(
          command.id,
          next_version,
          current.configuration.reference().project_id(),
          command.definition_digest,
        ),
        command.draft,
        Some(PreviousConfigurationFlow::Loaded(current.configuration.flow())),
      )
      .await?
      .configuration;
    let outcome = self
      .store
      .replace_factory_configuration(audited_mutation(
        context,
        ReplaceFactoryConfiguration {
          expected_current_version: command.expected_current_version,
          configuration,
          idempotency_key: command.idempotency_key,
          published_at: command.published_at,
          intent,
        },
      )?)
      .await?;
    Ok(outcome.into())
  }
}

fn next_configuration_version(
  current: FactoryConfigurationVersion,
) -> Result<FactoryConfigurationVersion, ApplicationError> {
  current
    .get()
    .checked_add(1)
    .and_then(|next| FactoryConfigurationVersion::new(next).ok())
    .ok_or_else(ApplicationError::unavailable)
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<ValidateFactoryConfigurationQuery> for FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: ValidateFactoryConfigurationQuery,
  ) -> Result<FactoryConfigurationValidation, Self::Error> {
    let baseline = super::publication_preview_baseline(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::FactoryConfiguration,
      query.id,
      query.expected_current_version,
      self
        .store
        .current_factory_configuration_version(query.project_id, query.id),
    )
    .await?;
    let version = baseline
      .map(next_configuration_version)
      .transpose()?
      .unwrap_or(FactoryConfigurationVersion::INITIAL);
    self
      .resolve(
        context,
        FactoryConfigurationRef::new(query.id, version, query.project_id, query.definition_digest),
        query.draft,
        baseline.map(PreviousConfigurationFlow::Version),
      )
      .await
  }
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<GetFactoryConfigurationQuery> for FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: GetFactoryConfigurationQuery,
  ) -> Result<FactoryConfigurationProjection, Self::Error> {
    self
      .store
      .factory_configuration_version(query.id, query.version)
      .await
      .map(Into::into)
      .map_err(Into::into)
  }
}

#[async_trait]
impl<S> crate::ManagementQueryUseCase<GetCurrentFactoryConfigurationQuery> for FactoryConfigurationHandlers<S>
where
  S: FactoryConfigurationStore + 'static,
{
  type Error = ApplicationError;

  async fn execute_management_query(
    &self,
    _context: &crate::ManagementRequestContext,
    _grant: &crate::ManagementAuthorizationGrant,
    query: GetCurrentFactoryConfigurationQuery,
  ) -> Result<FactoryConfigurationProjection, Self::Error> {
    self
      .store
      .current_factory_configuration(query.id)
      .await
      .map(Into::into)
      .map_err(Into::into)
  }
}

impl From<octacity_server_store::PublishedFactoryConfiguration> for FactoryConfigurationProjection {
  fn from(value: octacity_server_store::PublishedFactoryConfiguration) -> Self {
    Self {
      configuration: value.configuration,
      published_at: value.published_at,
    }
  }
}

impl From<octacity_server_store::FactoryConfigurationMutationOutcome> for FactoryConfigurationCommandOutcome {
  fn from(value: octacity_server_store::FactoryConfigurationMutationOutcome) -> Self {
    Self {
      disposition: value.disposition.into(),
      configuration: value.configuration.into(),
    }
  }
}
