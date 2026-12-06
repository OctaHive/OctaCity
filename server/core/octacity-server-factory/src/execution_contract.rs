//! Logical installed execution interfaces, independent of images and native compiler identities.
use crate::{
  EvidenceRequirement, FactoryDigest, FactoryError, FactoryKey, FactoryPermissionSet, FlowDataSchema,
  ImmutableReference,
};
use serde::{Deserialize, Serialize};
use std::num::NonZeroU16;

// Bound the aggregate installed declaration as well as its individually validated facts.
const MAX_EXECUTION_CONTRACT_BYTES: usize = 256 * 1024;

/// Published logical execution requirement. The digest pins meaning within its explicit major.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryExecutionContractRef {
  /// Installation-owned logical capability, never a display-name or image-tag heuristic.
  pub identity: FactoryKey,
  /// Explicit supported compatibility major; incompatible contracts require reviewed adoption.
  pub major: NonZeroU16,
  /// Canonical interface content, excluding physical Build, task and image identities.
  pub digest: FactoryDigest,
}

/// Reuses the existing typed interface, evidence and authority contracts as the compatibility boundary.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryExecutionContractDefinition {
  /// Input protocol/parameter schema; per-invocation business inputs remain independently selected.
  pub input: FlowDataSchema,
  /// Logical result/evidence schemas and their required verifier capabilities, not physical producer paths.
  pub outputs: Vec<EvidenceRequirement>,
  /// Required logical protocols, observation criteria or other qualified capabilities.
  pub capabilities: Vec<ImmutableReference>,
  /// Reviewed logical access and resource ceiling. Declaration grants no execution authority.
  pub permissions: FactoryPermissionSet,
}

/// One canonical interface may be implemented by several separately retained installed compilers.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FactoryExecutionContract {
  reference: FactoryExecutionContractRef,
  definition: FactoryExecutionContractDefinition,
}
impl FactoryExecutionContract {
  /// Validates existing bounded facts and content-addresses only the logical interface.
  pub fn new(
    identity: FactoryKey,
    major: NonZeroU16,
    mut definition: FactoryExecutionContractDefinition,
  ) -> Result<Self, FactoryError> {
    if definition.outputs.is_empty() || definition.outputs.len() > crate::MAX_EVIDENCE_ITEMS {
      return Err(invalid());
    }
    definition.outputs.sort_by(|a, b| a.kind().cmp(b.kind()));
    if definition
      .outputs
      .windows(2)
      .any(|pair| pair[0].kind() == pair[1].kind())
    {
      return Err(invalid());
    }
    Self::normalize_capabilities(&mut definition.capabilities)?;
    let bytes = serde_json::to_vec(&(&identity, major, &definition)).map_err(|_| invalid())?;
    if bytes.len() > MAX_EXECUTION_CONTRACT_BYTES {
      return Err(invalid());
    }
    let reference = FactoryExecutionContractRef {
      identity,
      major,
      digest: FactoryDigest::sha256("octacity.factory.execution-contract.v1", &[&bytes]),
    };
    Ok(Self { reference, definition })
  }

  /// Validates the supplied count before converting the capabilities to an ordered set.
  pub fn normalize_capabilities(capabilities: &mut Vec<ImmutableReference>) -> Result<(), FactoryError> {
    if capabilities.len() > crate::MAX_FACTORY_EXECUTOR_BINDINGS {
      return Err(invalid());
    }
    capabilities.sort();
    capabilities.dedup();
    Ok(())
  }

  /// Canonicalizes only this native executor's physical revision. Independent
  /// verifiers, plugin/model protocols and every other reviewed grant stay exact.
  pub fn for_implementation(
    identity: FactoryKey,
    major: NonZeroU16,
    mut definition: FactoryExecutionContractDefinition,
    executable: &ImmutableReference,
  ) -> Result<Self, FactoryError> {
    let logical = ImmutableReference::new(
      executable.identity().clone(),
      FactoryKey::new(format!("contract-v{major}"))?,
      FactoryDigest::sha256(
        "octacity.factory.logical-executor.v1",
        &[executable.identity().as_str().as_bytes(), &major.get().to_be_bytes()],
      ),
    );
    definition.permissions = definition.permissions.for_execution_executable(executable, &logical)?;
    for output in &mut definition.outputs {
      if output.tool() == executable {
        *output = EvidenceRequirement::new(
          output.kind().clone(),
          output.output_kind(),
          output.schema().clone(),
          logical.clone(),
          output.plugin().clone(),
        );
      }
    }
    Self::new(identity, major, definition)
  }

  /// Exact logical requirement, suitable for immutable publication without an implementation pin.
  pub const fn reference(&self) -> &FactoryExecutionContractRef {
    &self.reference
  }
  /// Typed installation-owned interface facts, never another source of grants.
  pub const fn definition(&self) -> &FactoryExecutionContractDefinition {
    &self.definition
  }
}
fn invalid() -> FactoryError {
  FactoryError::InvalidConfiguration {
    field: "execution contract",
  }
}
