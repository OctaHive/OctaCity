//! Standalone Flow validation and publication fixture shared by both test binaries.
use async_trait::async_trait;
use octacity_server_domain::ProjectId;
use octacity_server_factory::*;
use octacity_server_store::*;

// Tests explicitly opt into a retained publication for predecessor/subflow reads.
// Current availability is independent of history; only command tests may publish.
pub(crate) struct PublicationChoices {
  choices: std::sync::Mutex<FactoryConfigurationChoices>,
  publishes: bool,
  predecessor: Option<PublishedFactoryFlowDefinition>,
  current_available: bool,
  pub(crate) history_available: bool,
  pub(crate) runtime_settings_available: bool,
  environment: Option<(BuildConfigurationRef, FactoryBuildEnvironment)>,
}
impl PublicationChoices {
  pub(crate) fn for_validation(choices: FactoryConfigurationChoices) -> Self {
    Self {
      choices: std::sync::Mutex::new(choices),
      publishes: false,
      predecessor: None,
      current_available: true,
      history_available: true,
      runtime_settings_available: true,
      environment: None,
    }
  }

  pub(crate) fn for_publication(choices: FactoryConfigurationChoices) -> Self {
    Self {
      publishes: true,
      ..Self::for_validation(choices)
    }
  }

  pub(crate) fn with_predecessor(mut self, predecessor: PublishedFactoryFlowDefinition) -> Self {
    self.predecessor = Some(predecessor);
    self
  }

  pub(crate) fn with_removed_current(mut self) -> Self {
    self.current_available = false;
    self
  }

  pub(crate) fn with_build_environment(
    mut self,
    build: BuildConfigurationRef,
    environment: FactoryBuildEnvironment,
  ) -> Self {
    self.environment = Some((build, environment));
    self
  }

  pub(crate) fn replace_choices(&self, choices: FactoryConfigurationChoices) {
    *self.choices.lock().unwrap() = choices;
  }
}

#[async_trait]
impl FactoryConfigurationStore for PublicationChoices {
  async fn factory_build_environments(
    &self,
    project: ProjectId,
    builds: &[&BuildConfigurationRef],
  ) -> Result<Vec<Option<FactoryBuildEnvironment>>, StoreError> {
    Ok(
      builds
        .iter()
        .map(|build| {
          self.environment.as_ref().and_then(|(reference, pin)| {
            (reference.project_id() == project && reference == *build).then(|| pin.clone())
          })
        })
        .collect(),
    )
  }

  async fn factory_configuration_availability(
    &self,
    project: ProjectId,
  ) -> Result<FactoryConfigurationAvailability, StoreError> {
    if !self.runtime_settings_available {
      return Err(StoreError::Unavailable);
    }
    self.factory_configuration_installation(project).await
  }
  async fn factory_configuration_installation(
    &self,
    _: ProjectId,
  ) -> Result<FactoryConfigurationAvailability, StoreError> {
    Ok(FactoryConfigurationAvailability::Available(
      self.choices.lock().unwrap().clone(),
    ))
  }
  async fn replay_factory_configuration_mutation(
    &self,
    _: ManagementMutation<ReplayFactoryConfigurationMutation>,
  ) -> Result<Option<FactoryConfigurationMutationOutcome>, StoreError> {
    unreachable!("validation cannot replay a mutation")
  }
  async fn create_factory_configuration(
    &self,
    _: ManagementMutation<CreateFactoryConfiguration>,
  ) -> Result<FactoryConfigurationMutationOutcome, StoreError> {
    unreachable!("validation cannot create a configuration")
  }
  async fn replace_factory_configuration(
    &self,
    _: ManagementMutation<ReplaceFactoryConfiguration>,
  ) -> Result<FactoryConfigurationMutationOutcome, ReplaceFactoryConfigurationError> {
    unreachable!("validation cannot replace a configuration")
  }
  async fn factory_configuration_version(
    &self,
    _: FactoryConfigurationId,
    _: FactoryConfigurationVersion,
  ) -> Result<PublishedFactoryConfiguration, StoreError> {
    unreachable!("root validation needs no configuration read")
  }
  async fn current_factory_configuration(
    &self,
    _: FactoryConfigurationId,
  ) -> Result<PublishedFactoryConfiguration, StoreError> {
    Err(StoreError::NotFound {
      entity: octacity_server_domain::EntityKind::FactoryConfiguration,
    })
  }
  async fn current_factory_configuration_version(
    &self,
    _: ProjectId,
    _: FactoryConfigurationId,
  ) -> Result<Option<FactoryConfigurationVersion>, StoreError> {
    Ok(None)
  }
}
#[async_trait]
impl FactoryFlowDefinitionStore for PublicationChoices {
  async fn replay_factory_flow_definition(
    &self,
    _: ManagementMutation<ReplayFactoryFlowDefinition>,
  ) -> Result<Option<FactoryFlowDefinitionMutationOutcome>, StoreError> {
    assert!(self.publishes, "validation cannot replay a mutation");
    Ok(None)
  }
  async fn publish_factory_flow_definition(
    &self,
    request: ManagementMutation<PublishFactoryFlowDefinition>,
  ) -> Result<FactoryFlowDefinitionMutationOutcome, ReplaceFactoryConfigurationError> {
    assert!(self.publishes, "validation cannot publish");
    Ok(FactoryFlowDefinitionMutationOutcome {
      disposition: octacity_server_store::MutationDisposition::Applied,
      publication: request.into_parts().0.publication,
    })
  }
  async fn factory_flow_definition(
    &self,
    id: FlowDefinitionId,
    version: Option<FlowDefinitionVersion>,
  ) -> Result<PublishedFactoryFlowDefinition, StoreError> {
    if !self.history_available {
      return Err(StoreError::Unavailable);
    }
    self
      .predecessor
      .clone()
      .filter(|publication| {
        let reference = publication.flow.closure.root();
        reference.id() == id
          && version.is_none_or(|version| reference.version() == version)
          && (version.is_some() || self.current_available)
      })
      .ok_or(StoreError::NotFound {
        entity: octacity_server_domain::EntityKind::FlowDefinition,
      })
  }
  async fn current_factory_flow_version(
    &self,
    project: ProjectId,
    id: FlowDefinitionId,
  ) -> Result<Option<FlowDefinitionVersion>, StoreError> {
    Ok(self.predecessor.as_ref().and_then(|current| {
      let root = current.flow.closure.root();
      (self.current_available && current.project_id == project && root.id() == id).then_some(root.version())
    }))
  }
  async fn list_factory_flow_definitions(
    &self,
    _: ProjectId,
    _: Option<FlowDefinitionPagePosition>,
    _: u16,
    _: FlowDefinitionListVisibility,
  ) -> Result<FactoryFlowDefinitionPage, StoreError> {
    unreachable!("validation cannot list definitions")
  }
}
