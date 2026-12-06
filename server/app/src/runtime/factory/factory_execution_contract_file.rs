//! Current logical declarations over the native catalog, validated before runtime startup.
use crate::runtime::FactoryRuntimeInstallationError;
use octacity_server_domain::ProjectId;
use octacity_server_factory::*;
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExecutionContractEntry {
  identity: FactoryKey,
  major: std::num::NonZeroU16,
  input: FlowDataSchema,
  #[serde(default, deserialize_with = "normalized_capabilities")]
  capabilities: Vec<ImmutableReference>,
  #[serde(default)]
  primary_schema: Option<ImmutableReference>,
  build_configuration: BuildConfigurationRef,
  tool: ImmutableReference,
  plugin: ImmutableReference,
  model_or_tool: ImmutableReference,
  // Archive recovery compares the resolved task identity separately from the declaration.
  #[serde(default, skip_serializing)]
  task_digest: Option<FactoryDigest>,
}

fn normalized_capabilities<'de, D: Deserializer<'de>>(input: D) -> Result<Vec<ImmutableReference>, D::Error> {
  let mut capabilities = Vec::deserialize(input)?;
  FactoryExecutionContract::normalize_capabilities(&mut capabilities).map_err(serde::de::Error::custom)?;
  Ok(capabilities)
}

// File selectors may omit the static digest only when the full native catalog
// identifies one compiler. Rust derives the exact digest from that compiler.
fn resolve<'a>(
  selection: &FactoryBuildPipelineSelection,
  natives: &'a [FactoryBuildPipelineContract],
) -> Result<&'a FactoryBuildPipelineContract, FactoryRuntimeInstallationError> {
  let mut matches = natives.iter().filter(|native| {
    selection.matches_toolchain(native)
      && selection
        .task_digest
        .is_none_or(|digest| native.selection().task_digest == Some(digest))
  });
  let native = matches.next().ok_or(FactoryRuntimeInstallationError::Invalid)?;
  if matches.next().is_some() {
    return Err(FactoryRuntimeInstallationError::Invalid);
  }
  Ok(native)
}

pub(super) fn apply_retained(
  selection: &FactoryBuildPipelineSelection,
  projects: &mut [(ProjectId, FactoryConfigurationChoices)],
  natives: &[FactoryBuildPipelineContract],
) -> Result<(), FactoryRuntimeInstallationError> {
  let native = resolve(selection, natives)?;
  let (_, choices) = projects
    .iter_mut()
    .find(|(project, _)| *project == selection.build_configuration.project_id())
    .ok_or(FactoryRuntimeInstallationError::Invalid)?;
  *choices = choices
    .clone()
    .with_retained_execution_implementation(native.selection())
    .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
  Ok(())
}
impl ExecutionContractEntry {
  pub(super) fn apply(
    &self,
    projects: &mut [(ProjectId, FactoryConfigurationChoices)],
    natives: &[FactoryBuildPipelineContract],
    retained: bool,
  ) -> Result<(), FactoryRuntimeInstallationError> {
    let (_, choices) = projects
      .iter_mut()
      .find(|(project, _)| *project == self.build_configuration.project_id())
      .ok_or(FactoryRuntimeInstallationError::Invalid)?;
    let selection = FactoryBuildPipelineSelection {
      build_configuration: self.build_configuration.clone(),
      tool: self.tool.clone(),
      plugin: self.plugin.clone(),
      model_or_tool: self.model_or_tool.clone(),
      task_digest: self.task_digest,
    };
    let native = resolve(&selection, natives)?;
    let (outputs, permissions) = if let Some(command) = &native.command {
      (command.outputs.clone(), command.permissions.clone())
    } else {
      let compiler = native
        .compilation
        .as_ref()
        .ok_or(FactoryRuntimeInstallationError::Invalid)?;
      let mut outputs = compiler.evidence.clone();
      outputs.push(EvidenceRequirement::new(
        compiler.result_output.clone(),
        compiler.result_output_kind,
        self
          .primary_schema
          .clone()
          .ok_or(FactoryRuntimeInstallationError::Invalid)?,
        compiler.mcp_result_tool.as_ref().unwrap_or(&native.tool).clone(),
        native.plugin.clone(),
      ));
      (
        outputs,
        compiler
          .permissions
          .clone()
          .ok_or(FactoryRuntimeInstallationError::Invalid)?,
      )
    };
    let logical = FactoryExecutionContract::for_implementation(
      self.identity.clone(),
      self.major,
      FactoryExecutionContractDefinition {
        input: self.input.clone(),
        outputs,
        capabilities: self.capabilities.clone(),
        permissions,
      },
      &self.tool,
    )
    .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    *choices = if retained {
      choices
        .clone()
        .with_retained_execution_contract(&native.selection(), logical)
    } else {
      choices
        .clone()
        .with_current_execution_contract(&native.selection(), logical)
    }
    .map_err(|_| FactoryRuntimeInstallationError::Invalid)?;
    Ok(())
  }
}
