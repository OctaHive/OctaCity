//! Loading examples is independent of configuring installed execution bindings.
use super::*;

#[async_trait::async_trait]
impl<S: FactoryConfigurationStore> ManagementQueryUseCase<OpenFactoryPresetDraftQuery> for FactoryPresetHandlers<S> {
  type Error = ApplicationError;
  async fn execute_management_query(
    &self,
    context: &ManagementRequestContext,
    grant: &ManagementAuthorizationGrant,
    query: OpenFactoryPresetDraftQuery,
  ) -> Result<FactoryFlowDefinitionDraft, ApplicationError> {
    crate::factory::profiles::factory_role_profiles::require_project_visibility(grant, query.project_id)?;
    let availability = self.store.factory_configuration_availability(query.project_id).await?;
    crate::factory::authoring::factory_configuration_choices::require_visible_reference(
      self.policy.as_ref(),
      context,
      ManagementResourceKind::Project,
      query.project_id,
    )
    .await?;
    let release = RELEASES
      .into_iter()
      .find(|release| release.matches(&query.preset))
      .ok_or_else(|| FactoryValidationDiagnostics::invalid("/preset"))?;
    let (mut template, reference) = release.load()?;
    if reference != query.preset {
      return Err(FactoryValidationDiagnostics::invalid("/preset"));
    }
    let parameters = release.parameters()?;
    let choices = if matches!(
      availability,
      octacity_server_store::FactoryConfigurationAvailability::Available(_)
    ) && (!parameters.field_forms.is_empty()
      || template.nodes.iter().any(|node| node.capture_deliverables.is_some()))
    {
      Some(
        crate::factory::authoring::factory_configuration_choices::visible_factory_choices(
          self.store.as_ref(),
          self.policy.as_ref(),
          context,
          query.project_id,
        )
        .await?,
      )
    } else {
      None
    };
    if let Some(optional) = &parameters.optional_command {
      delivery::without_command(&mut template, optional);
    }
    let catalog = if release.issue_snapshot || !parameters.field_forms.is_empty() {
      crate::factory::issue_snapshot::current_catalog(
        self.issue_properties.as_deref(),
        self.policy.as_ref(),
        context,
        query.project_id,
      )
      .await?
    } else {
      None
    };
    let mut issue_snapshot = None;
    if let Some(catalog) = &catalog {
      if release.issue_snapshot {
        issue_snapshot =
          Some(issue_delivery::draft(&mut template, catalog).map_err(FactoryValidationDiagnostics::invalid)?);
      }
      let forms = parameters.field_forms;
      if !forms.is_empty()
        && let Some((writer, policy)) = choices
          .as_ref()
          .and_then(FactoryConfigurationChoices::issue_classification)
      {
        fields::draft(&mut template, forms, catalog, writer, &policy.policy)
          .map_err(FactoryValidationDiagnostics::invalid)?;
      }
    }
    let published = template
      .draft(query.flow_id, FlowDefinitionVersion::INITIAL)
      .map_err(FactoryValidationDiagnostics::from_factory_error)?;
    let definition = published
      .definition
      .without_code()
      .and_then(|definition| definition.with_name(release.name.map(FactoryText::new).transpose()?))
      .map_err(|_| ApplicationError::invalid())?;
    let limits = FlowAdmissionLimits::product_defaults(
      template.execution.max_active_nodes(),
      template.execution.budget(),
      template.execution.permissions().clone(),
    )
    .map_err(|_| ApplicationError::invalid())?;
    let mut draft = effects::ordinary_draft(&definition, limits, published.schemas);
    draft.issue_snapshot = issue_snapshot;
    draft.schema_slots = template
      .nodes
      .iter()
      .filter(|node| node.kind == FlowNodeKind::BuildCommand)
      .flat_map(|node| &node.outcomes)
      .filter(|outcome| !template.schemas.contains_key(&outcome.schema))
      .filter_map(|outcome| {
        draft
          .data_schemas
          .iter()
          .find(|schema| schema.reference().identity() == &outcome.schema)
          .map(|schema| schema.reference().clone())
      })
      .collect();
    for node in &template.nodes {
      if node.build_profile.is_none() && node.capture_write_paths.is_none() && node.capture_deliverables.is_none() {
        continue;
      }
      let deliverables = node
        .capture_deliverables
        .as_ref()
        .map(|binding| {
          let policy = match &binding.policy {
            FlowTemplateDeliverablePolicy::Inline(policy) => policy.clone(),
            FlowTemplateDeliverablePolicy::Reference { reference } => template
              .deliverable_policies
              .get(reference)
              .cloned()
              .ok_or_else(ApplicationError::invalid)?,
          };
          Ok::<_, ApplicationError>(CandidateDeliverableBinding {
            accepted_contract: binding.accepted_contract.clone(),
            policy: deliverable_defaults(policy, choices.as_ref())?,
          })
        })
        .transpose()?;
      draft.execution_defaults.insert(
        node.key.clone(),
        FactoryFlowExecutionDefaults {
          capture_write_paths: node.capture_write_paths.clone(),
          capture_deliverables: deliverables,
        },
      );
    }
    Ok(draft)
  }
}

/// Example preferences use visible installed capture scopes; they grant no source access.
/// One changed file is enough by default. Explicitly resolved qualification templates
/// and already-published Flows retain their authored deliverable requirements.
fn deliverable_defaults(
  policy: CandidateDeliverablePolicy,
  choices: Option<&FactoryConfigurationChoices>,
) -> Result<CandidateDeliverablePolicy, ApplicationError> {
  let mut wire = serde_json::to_value(&policy).map_err(|_| ApplicationError::invalid())?;
  let forbidden: Vec<FactoryRepositoryPath> =
    serde_json::from_value(wire["forbidden_paths"].clone()).map_err(|_| ApplicationError::invalid())?;
  let installed: std::collections::BTreeSet<_> = choices
    .into_iter()
    .flat_map(FactoryConfigurationChoices::unambiguous_build_pipeline_contracts)
    .filter_map(|contract| contract.compilation.as_ref()?.capture_write_paths.as_ref())
    .flatten()
    .filter(|path| !forbidden.iter().any(|root| path.is_within(root)))
    .cloned()
    .collect();
  let mut paths: Vec<FactoryRepositoryPath> = Vec::new();
  for path in installed {
    if !paths.iter().any(|root| path.is_within(root)) {
      paths.push(path);
    }
  }
  if paths.is_empty() {
    return Ok(policy);
  }
  wire["permitted_paths"] = serde_json::json!(paths);
  wire["required"] = serde_json::json!([{"kind":"repository_changes", "paths":paths, "min_files":1}]);
  serde_json::from_value(wire).map_err(|_| ApplicationError::invalid())
}
