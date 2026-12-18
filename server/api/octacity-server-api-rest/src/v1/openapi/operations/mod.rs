use std::any::TypeId;

use octacity_server_application::{
  ManagementAuthorizationMapping, ManagementAuthorizationTarget, ManagementVisibilityTarget,
};

/// One management operation in the versioned REST contract.
///
/// The router and OpenAPI drift test use this registry as the stable inventory
/// that later feature tasks extend when they add complete application use cases.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ManagementOperation {
  /// Uppercase HTTP method.
  pub method: &'static str,
  /// Templated OpenAPI path.
  pub path: &'static str,
  /// Stable OpenAPI operation identifier.
  pub operation_id: &'static str,
  /// OpenAPI tag grouping the operation.
  pub tag: &'static str,
  /// Short operator-facing operation summary.
  pub summary: &'static str,
  /// Migration guidance for a retained deprecated operation, when present.
  pub deprecation: Option<&'static str>,
  /// Request component schema, when the operation accepts JSON.
  pub request_schema: Option<&'static str>,
  /// Successful response component schema.
  pub response_schema: &'static str,
  /// Successful HTTP status code.
  pub success_status: &'static str,
  /// Whether the operation requires `Idempotency-Key`.
  pub idempotent_mutation: bool,
  /// Whether the operation requires an optimistic `If-Match` precondition.
  pub optimistic_precondition: bool,
  pub(super) optional_optimistic_precondition: bool,
  /// Requires a separately verified identity and protected transport ingress.
  pub protected_ingress: bool,
  authorization: Option<ManagementOperationAuthorization>,
  visibility: Option<ManagementOperationVisibility>,
  pub(super) parameter_profile: ParameterProfile,
  pub(super) capability_unavailable_response: bool,
  pub(super) precondition_failed_response: bool,
  pub(super) no_store_response: bool,
  pub(super) replay_success_response: bool,
  pub(super) pending_response: bool,
  pub(super) binary_response: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ManagementOperationAuthorization {
  request_type_id: TypeId,
  mapping: ManagementAuthorizationMapping,
}

impl ManagementOperationAuthorization {
  pub(crate) fn request_type_id(self) -> TypeId {
    self.request_type_id
  }

  pub(crate) fn mapping(self) -> ManagementAuthorizationMapping {
    self.mapping
  }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct ManagementOperationVisibility {
  query_type_id: TypeId,
}

impl ManagementOperationVisibility {
  pub(crate) fn query_type_id(self) -> TypeId {
    self.query_type_id
  }
}

const fn authorization<T: ManagementAuthorizationTarget + 'static>() -> ManagementOperationAuthorization {
  ManagementOperationAuthorization {
    request_type_id: TypeId::of::<T>(),
    mapping: T::AUTHORIZATION,
  }
}

const fn visibility<T: ManagementVisibilityTarget + 'static>() -> ManagementOperationVisibility {
  ManagementOperationVisibility {
    query_type_id: TypeId::of::<T>(),
  }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum ParameterProfile {
  #[default]
  None,
  IntegrationDiscovery,
  ProjectList,
  CurrentDefinitionList,
  IssueHistory,
  IssueExecutions,
  IssueExternalChecks,
  IssueChecks,
  IssueArtifacts,
  IssueArtifactContent,
  IssueObservations,
  IssueCodeReviews,
  IssueTimeline,
  IssueResults,
  IssueJournal,
  IssueJournalEvents,
  IssueJournalDetail,
  FactoryConfigurationChoices,
  FactoryDiagnostics,
  FactoryActions,
  FactoryActionObservation,
  WorkSourceInputChoices,
  WorkSourceConfigurations,
  WorkSourceDiagnostics,
  FactoryRunList,
  FactoryPhaseReady,
  AgentPoolList,
  AgentList,
  ProjectBuildList,
  JobEvents,
  ArtifactList,
  CacheSessionList,
  InternalTriggerList,
  BuildLogSearch,
  ResourceSearch,
  OperatorAttention,
  AuditFacts,
}

impl ManagementOperation {
  const fn with_pending_response(mut self) -> Self {
    self.pending_response = true;
    self
  }
  const fn with_binary_response(mut self) -> Self {
    self.binary_response = true;
    self
  }
  const fn with_no_store_response(mut self) -> Self {
    self.no_store_response = true;
    self
  }
  const fn with_replay_success_response(mut self) -> Self {
    self.replay_success_response = true;
    self
  }
  const fn with_protected_ingress(mut self) -> Self {
    self.protected_ingress = true;
    self.precondition_failed_response = self.optimistic_precondition;
    self.capability_unavailable_response = true;
    self
  }

  pub(crate) fn authorization(&self) -> ManagementOperationAuthorization {
    self
      .authorization
      .expect("published management operations carry authorization metadata")
  }

  pub(crate) const fn visibility(&self) -> Option<ManagementOperationVisibility> {
    self.visibility
  }

  const fn with_parameters(mut self, profile: ParameterProfile) -> Self {
    self.parameter_profile = profile;
    self
  }

  const fn with_visibility<T: ManagementVisibilityTarget + 'static>(mut self) -> Self {
    self.visibility = Some(visibility::<T>());
    self
  }

  /// Returns whether this operation derives a bounded page or search result.
  #[must_use]
  pub const fn requires_visibility(&self) -> bool {
    !matches!(self.parameter_profile, ParameterProfile::None)
  }

  pub(crate) const fn has_valid_visibility_contract(&self) -> bool {
    self.requires_visibility() == self.visibility.is_some()
  }

  const fn with_capability_unavailable_response(mut self) -> Self {
    self.capability_unavailable_response = true;
    self
  }

  const fn with_precondition_failed_response(mut self) -> Self {
    self.precondition_failed_response = true;
    self
  }

  const fn with_optional_optimistic_precondition(mut self) -> Self {
    self.optional_optimistic_precondition = true;
    self.with_precondition_failed_response()
  }
}

macro_rules! operation {
  ($target:ty, $method:literal, $path:literal, $id:literal, $tag:literal, $summary:literal, $request:expr, $response:literal, $status:literal, $mutation:literal, $precondition:literal) => {
    ManagementOperation {
      method: $method,
      path: $path,
      operation_id: $id,
      tag: $tag,
      summary: $summary,
      deprecation: None,
      request_schema: $request,
      response_schema: $response,
      success_status: $status,
      idempotent_mutation: $mutation,
      optimistic_precondition: $precondition,
      optional_optimistic_precondition: false,
      protected_ingress: false,
      authorization: Some($crate::v1::openapi::operations::authorization::<$target>()),
      visibility: None,
      parameter_profile: ParameterProfile::None,
      capability_unavailable_response: false,
      precondition_failed_response: false,
      no_store_response: false,
      replay_success_response: false,
      pending_response: false,
      binary_response: false,
    }
  };
}

mod agents;
mod artifacts;
mod builds;
mod core;
mod definitions;
mod factory;
mod integrations;
mod issue_workflows;
mod issues;
mod search;
mod triggers;

const GROUPS: &[&[ManagementOperation]] = &[
  core::OPERATIONS,
  search::OPERATIONS,
  definitions::OPERATIONS,
  factory::OPERATIONS,
  integrations::OPERATIONS,
  issues::OPERATIONS,
  issue_workflows::OPERATIONS,
  triggers::OPERATIONS,
  builds::OPERATIONS,
  agents::OPERATIONS,
  artifacts::OPERATIONS,
];

const OPERATION_COUNT: usize = issues::OPERATIONS.len()
  + issue_workflows::OPERATIONS.len()
  + core::OPERATIONS.len()
  + search::OPERATIONS.len()
  + definitions::OPERATIONS.len()
  + factory::OPERATIONS.len()
  + integrations::OPERATIONS.len()
  + triggers::OPERATIONS.len()
  + builds::OPERATIONS.len()
  + agents::OPERATIONS.len()
  + artifacts::OPERATIONS.len();

const EMPTY_OPERATION: ManagementOperation = ManagementOperation {
  method: "",
  path: "",
  operation_id: "",
  tag: "",
  summary: "",
  deprecation: None,
  request_schema: None,
  response_schema: "",
  success_status: "",
  idempotent_mutation: false,
  optimistic_precondition: false,
  optional_optimistic_precondition: false,
  protected_ingress: false,
  authorization: None,
  visibility: None,
  parameter_profile: ParameterProfile::None,
  capability_unavailable_response: false,
  precondition_failed_response: false,
  no_store_response: false,
  replay_success_response: false,
  pending_response: false,
  binary_response: false,
};

const fn collect_operations() -> [ManagementOperation; OPERATION_COUNT] {
  let mut operations = [EMPTY_OPERATION; OPERATION_COUNT];
  let mut output_index = 0;
  let mut group_index = 0;
  while group_index < GROUPS.len() {
    let group = GROUPS[group_index];
    let mut operation_index = 0;
    while operation_index < group.len() {
      operations[output_index] = group[operation_index];
      output_index += 1;
      operation_index += 1;
    }
    group_index += 1;
  }
  operations
}

static OPERATIONS: [ManagementOperation; OPERATION_COUNT] = collect_operations();

/// Complete inventory of registered management operations.
pub const MANAGEMENT_OPERATIONS: &[ManagementOperation] = &OPERATIONS;

#[cfg(test)]
mod tests {
  use super::*;

  #[test]
  fn paged_operation_requires_an_explicit_typed_visibility_scope() {
    let missing = EMPTY_OPERATION.with_parameters(ParameterProfile::ProjectList);
    assert!(!missing.has_valid_visibility_contract());

    let scoped = missing.with_visibility::<octacity_server_application::ListProjectsQuery>();
    assert!(scoped.has_valid_visibility_contract());
  }
}
