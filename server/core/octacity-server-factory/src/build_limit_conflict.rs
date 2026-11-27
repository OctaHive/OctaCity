//! Public immutable evidence of an output ceiling that prevents Build creation.
use crate::{BuildConfigurationRef, FactoryText};
use serde::{Deserialize, Serialize};

/// A concrete ordinary Build Configuration limit below the frozen step request.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryBuildLimitConflict {
  /// Exact limiting publication; no current-catalog lookup is needed on recovery.
  pub configuration: BuildConfigurationRef,
  /// Public configuration name retained at the time of refusal.
  pub name: FactoryText,
  /// The first conflicting ceiling in deterministic output-policy order.
  pub resource: FactoryBuildOutputLimit,
  /// Capacity required by the frozen execution permissions.
  pub required: u64,
  /// Actual ceiling of the selected ordinary configuration.
  pub available: u64,
}

/// Closed output ceilings shared by ordinary Build policy and Factory permissions.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryBuildOutputLimit {
  /// Maximum number of artifacts.
  ArtifactCount,
  /// Maximum total artifact bytes.
  ArtifactBytes,
  /// Maximum number of reports.
  ReportCount,
  /// Maximum total report bytes.
  ReportBytes,
}
impl FactoryBuildOutputLimit {
  /// Complete public vocabulary for API generation.
  pub const ALL: [Self; 4] = [
    Self::ArtifactCount,
    Self::ArtifactBytes,
    Self::ReportCount,
    Self::ReportBytes,
  ];
}
