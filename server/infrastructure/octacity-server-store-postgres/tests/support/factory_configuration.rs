use octacity_server_domain::{
  ArtifactId, BuildConfigurationId, BuildConfigurationVersion, IntegrationId, ProjectId, RepositoryId,
  RepositoryVersion, Timestamp,
};
use octacity_server_factory::*;
use octacity_server_store::{
  AdmitFactoryWork, ConfigurationStore, CreateFactoryConfiguration, CreateRepository, FactoryAdmissionProbe,
  FactoryAdmissionStore, FactoryConfigurationMutationIntent, FactoryConfigurationStore, FactoryWorkSourceScope,
  ManagementMutation, MutationAuditContext, PublishedFactoryAdmission, RepositoryDefinition, RepositorySelectionPolicy,
};
use octacity_server_store_postgres::PostgresStore;
fn key(value: &str) -> FactoryKey {
  FactoryKey::new(value).unwrap()
}
fn digest(byte: u8) -> FactoryDigest {
  FactoryDigest::from_bytes([byte; 32])
}
pub struct Fixture {
  pub choices: FactoryConfigurationChoices,
  pub draft: FactoryConfigurationDraft,
}

pub fn fixture(project_id: ProjectId) -> Fixture {
  let references = [
    (FactoryChoiceKind::AdmissionPolicy, "admission", "manual.medium", 1),
    (FactoryChoiceKind::PermissionCeiling, "permissions", "restricted", 2),
    (FactoryChoiceKind::CriterionPack, "criteria", "quality", 3),
    (FactoryChoiceKind::Evaluator, "evaluator", "review", 4),
    (FactoryChoiceKind::DeliveryAdapter, "delivery-adapter", "github", 5),
    (FactoryChoiceKind::DeliveryPolicy, "delivery-policy", "human-review", 6),
  ]
  .into_iter()
  .map(|(kind, alias, identity, value)| FactoryReferenceChoice {
    kind,
    alias: key(alias),
    reference: ImmutableReference::new(key(identity), key("v1"), digest(value)),
  })
  .collect();
  let choices = FactoryConfigurationChoices::try_new(FactoryConfigurationChoiceEntries {
    references,
    build_configurations: vec![(
      key("build"),
      BuildConfigurationRef::new(
        BuildConfigurationId::generate(),
        BuildConfigurationVersion::INITIAL,
        project_id,
        digest(7),
      ),
    )],
  })
  .unwrap();
  let budget = || BudgetLimit::new(20, 10_000, 1_000, 10_000, 10_000).unwrap();
  let stage = |name, kind| octacity_server_factory::testing::FactoryStageDraft {
    key: key(name),
    kind,
    build_configuration: key("build"),
    budget: budget(),
  };
  let draft = FactoryConfigurationDraft {
    flow: None,
    admission_policy: key("admission").into(),
    wip_limits: FactoryWipLimits::new(20, 20).unwrap(),
    hard_budget: budget(),
    permission_ceiling: key("permissions").into(),
    enabled: true,
  };
  let draft = octacity_server_factory::testing::with_contract_flow(
    draft,
    vec![
      stage("implement", FactoryStageKind::Implementation),
      stage("validate", FactoryStageKind::Validation),
      stage("evaluate", FactoryStageKind::Evaluation),
    ],
    &choices,
  );
  Fixture { choices, draft }
}

/// Admits original repository Work for tests that reconcile feedback against its pinned Configuration.
#[allow(dead_code)]
pub async fn admit_repository_work(
  store: &PostgresStore,
  project_id: ProjectId,
  audit: &MutationAuditContext,
  at: Timestamp,
) -> PublishedFactoryAdmission {
  let repository_id = RepositoryId::generate();
  store
    .create_repository(ManagementMutation::new(
      CreateRepository {
        id: repository_id,
        project_id,
        name: "delivery".parse().unwrap(),
        definition: RepositoryDefinition {
          vcs_integration_id: IntegrationId::generate(),
          repository_locator: "https://example.test/team/delivery.git".parse().unwrap(),
          selection: RepositorySelectionPolicy {
            allowed_references: Default::default(),
            default_reference: None,
            allow_exact_revision: true,
          },
        },
        idempotency_key: format!("monitor-origin-repository-{project_id}").parse().unwrap(),
        published_at: at,
      },
      audit.clone(),
    ))
    .await
    .unwrap();
  let configured = fixture(project_id);
  let config_id = FactoryConfigurationId::generate();
  let definition_digest = FactoryDigest::from_bytes([32; 32]);
  let configuration = FactoryConfiguration::publish(
    config_id,
    FactoryConfigurationVersion::INITIAL,
    project_id,
    definition_digest,
    configured.draft.clone(),
    &configured.choices,
  )
  .unwrap();
  store
    .create_factory_configuration(ManagementMutation::new(
      CreateFactoryConfiguration {
        intent: FactoryConfigurationMutationIntent::Create {
          id: config_id,
          project_id,
          definition_digest,
          draft: configured.draft,
        },
        configuration: configuration.clone(),
        idempotency_key: format!("monitor-origin-configuration-{project_id}").parse().unwrap(),
        published_at: at,
      },
      audit.clone(),
    ))
    .await
    .unwrap();
  let artifact = |bytes: &[u8]| {
    FactoryArtifactReference::new(
      ArtifactId::generate(),
      FactoryDigest::content_sha256(bytes),
      bytes.len() as u64,
    )
    .unwrap()
  };
  let identity = format!("monitor-origin-work-{project_id}");
  let work = WorkEnvelope::new(
    WorkEnvelopeId::generate(),
    configuration.reference().clone(),
    identity.parse().unwrap(),
    ExactSubject::new(project_id, repository_id, "base".parse().unwrap()),
    WorkArtifacts::new(artifact(b"task"), artifact(b"acceptance"), vec![]).unwrap(),
    WorkClassification::new(WorkPriority::new(1).unwrap(), RiskClass::Low, Default::default()),
  )
  .unwrap();
  let run = FactoryRun::admitted(FactoryRunId::generate(), &work);
  store
    .admit_factory_work(ManagementMutation::new(
      AdmitFactoryWork {
        probe: FactoryAdmissionProbe {
          source_scope: FactoryWorkSourceScope {
            source: "manual".parse().unwrap(),
            security_scope: audit.security_scope().clone(),
          },
          external_identity: work.external_identity().clone(),
          intent_digest: FactoryDigest::content_sha256(identity.as_bytes()),
          idempotency_key: identity.parse().unwrap(),
        },
        repository_version: Some(RepositoryVersion::INITIAL),
        flow: AdmittedFlow::from_configuration(&configuration, &run).unwrap(),
        work,
        run,
        incoming: None,
        admitted_at: at,
      },
      audit.clone(),
    ))
    .await
    .unwrap()
    .admission
}
