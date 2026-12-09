//! Publication must qualify even an already-current physical binding.
use super::*;
use crate::ApplicationError;

#[path = "publication/protected.rs"]
mod protected;

fn draft(configuration: &FactoryConfiguration) -> crate::FactoryFlowDefinitionDraft {
  let flow = configuration.flow();
  let mut root = serde_json::to_value(&flow.closure.definitions()[0]).unwrap();
  root.as_object_mut().unwrap().remove("reference");
  serde_json::from_value(serde_json::json!({
    "root": root, "limits": flow.limits, "data_schemas": flow.data_schemas, "pools": flow.pools,
  }))
  .unwrap()
}

async fn validate(
  configuration: &FactoryConfiguration,
  choices: FactoryConfigurationChoices,
) -> Result<FactoryFlowConfiguration, crate::ManagementHandlerError<ApplicationError>> {
  let policy = Arc::new(crate::TrustedNetworkManagementPolicy);
  let store = Arc::new(crate::factory_node_test_support::publication::PublicationChoices::for_validation(choices));
  crate::AuthorizedQueryHandler::new(
    policy.clone(),
    Arc::new(crate::FactoryFlowDefinitionHandlers::new(store, policy)),
  )
  .handle_query(
    &context(),
    crate::ValidateFactoryFlowDefinitionQuery {
      expected_current_version: None,
      id: configuration.flow().closure.root().id(),
      project_id: configuration.reference().project_id(),
      draft: draft(configuration),
    },
  )
  .await
}

#[test]
fn publication_rejects_ambiguous_logical_contract_even_when_saved_implementation_is_current() {
  run_ready(async {
    let (configuration, current) = fixture();
    validate(&configuration, catalog(std::slice::from_ref(&current)))
      .await
      .expect("the saved exact implementation is independently available");
    let mut other = current.clone();
    other.build_configuration = BuildConfigurationRef::new(
      BuildConfigurationId::generate(),
      BuildConfigurationVersion::INITIAL,
      configuration.reference().project_id(),
      digest(98),
    );
    let error = validate(&configuration, catalog(&[current, other]))
      .await
      .expect_err("publication must reject two implementations of one logical contract");
    let crate::ManagementHandlerError::Application(ApplicationError::FactoryValidation(diagnostics)) = error else {
      panic!("expected a safe field diagnostic, got {error:?}");
    };
    assert!(diagnostics.errors.iter().any(|issue| {
      issue.code == "execution_contract_unavailable"
        && issue.field == "/build/execution_contract"
        && issue.node.as_ref() == Some(configuration.flow().closure.definitions()[0].entry())
    }));
  });
}

#[test]
fn publication_keeps_missing_task_context_diagnostic_across_compatible_implementations() {
  run_ready(async {
    let (configuration, mut current) = fixture();
    let command = current.command.take().unwrap();
    current.compilation = Some(FactoryBuildCompilationContract {
      capture_commit_style: None,
      permissions: Some(command.permissions),
      capture_write_paths: None,
      scoped_validation: false,
      evidence: vec![],
      task_digest: command.task_digest,
      role_profiles: false,
      requires_task_context: true,
      result_output: command.outputs[0].kind().clone(),
      result_output_kind: command.outputs[0].output_kind(),
      mcp_result_tool: None,
    });
    for replaced in [false, true] {
      let mut installed = current.clone();
      if replaced {
        installed.build_configuration = BuildConfigurationRef::new(
          BuildConfigurationId::generate(),
          BuildConfigurationVersion::INITIAL,
          configuration.reference().project_id(),
          digest(99),
        );
      }
      let error = validate(&configuration, catalog(&[installed])).await.unwrap_err();
      let crate::ManagementHandlerError::Application(ApplicationError::FactoryValidation(diagnostics)) = error else {
        panic!("expected a safe field diagnostic, got {error:?}");
      };
      assert!(
        diagnostics.errors.iter().any(|issue| {
          issue.code == "invalid_contract"
            && issue.field == "/context_binding/work_task"
            && issue.node.as_ref() == Some(configuration.flow().closure.definitions()[0].entry())
        }),
        "missing task must identify Context, not an unavailable environment: {diagnostics:?}"
      );
      assert!(diagnostics.unavailable_references.is_empty());
    }
  });
}
