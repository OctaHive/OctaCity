//! In-memory application fixtures for transport conformance; absent from production builds.
use octacity_server_domain::{ProjectId, ProjectName, Timestamp};
/// Deterministic store shared by task and workflow handlers in transport tests.
pub use octacity_server_store::testing::InMemoryProjectStore;
use octacity_server_store::{CreateProject, ProjectStore, testing::management_mutation};
use std::sync::Arc;
#[path = "issue_execution_transport_fixture.rs"]
mod execution;
pub use execution::issue_execution_factory;
/// A retained no-edit Build output for Issue artifact transport tests.
pub fn empty_change_set_patch(
  artifact_id: octacity_server_domain::ArtifactId,
) -> octacity_server_factory::FactoryArtifactReference {
  use octacity_server_factory::{EvidenceOutputKind, FactoryArtifactReference, FactoryDigest};
  FactoryArtifactReference::for_build_output(
    artifact_id,
    FactoryDigest::content_sha256(&[]),
    0,
    octacity_protocol::CHANGE_SET_PATCH_OUTPUT,
    EvidenceOutputKind::Artifact,
  )
  .unwrap()
}

/// Prepares a visible ordinary Project without providers, repositories or Factory state.
pub async fn manual_issue_store(project_id: ProjectId) -> Arc<InMemoryProjectStore> {
  let store = Arc::new(InMemoryProjectStore::new());
  store
    .create_project(management_mutation(CreateProject {
      id: project_id,
      parent_id: None,
      name: ProjectName::new("Tasks").expect("valid test Project"),
      idempotency_key: "project".parse().expect("valid fixture key"),
      created_at: Timestamp::from_unix_millis(1).expect("valid fixture time"),
    }))
    .await
    .expect("fresh manual Issue fixture");
  store
}
