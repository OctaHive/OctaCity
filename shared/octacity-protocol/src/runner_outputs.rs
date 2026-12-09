//! Typed declarations read from Octa Runner results before output collection.

use serde::Deserialize;

/// Outputs declared by one Runner run. Other Runner fields are ignored.
#[derive(Deserialize)]
pub struct RunnerOutputDeclarations {
  /// Runner-assigned run identifier.
  pub run_id: u64,
  /// Task outputs retained by the run.
  #[serde(default)]
  pub tasks: Vec<RunnerTaskOutputs>,
}

impl RunnerOutputDeclarations {
  /// Reads the stable output fields without cloning the whole Runner result.
  pub fn decode(result: &serde_json::Value) -> Result<Self, serde_json::Error> {
    Self::deserialize(result)
  }
}

/// Outputs declared by one Runner task.
#[derive(Deserialize)]
pub struct RunnerTaskOutputs {
  /// Runner-assigned task identifier within the run.
  pub task_id: u64,
  /// Declared artifacts.
  #[serde(default)]
  pub artifacts: Vec<RunnerArtifactDeclaration>,
  /// Declared reports.
  #[serde(default)]
  pub reports: Vec<RunnerReportDeclaration>,
}

/// An artifact selected by logical name and a guest-relative path.
#[derive(Deserialize)]
pub struct RunnerArtifactDeclaration {
  /// Logical name published for this artifact.
  pub name: String,
  /// Guest-relative resource path.
  pub path: String,
  /// Optional declared media type.
  #[serde(default)]
  pub content_type: Option<String>,
}

/// A report selected by logical name, format, and a guest-relative path.
#[derive(Deserialize)]
pub struct RunnerReportDeclaration {
  /// Logical name published for this report.
  pub name: String,
  /// Guest-relative resource path.
  pub path: String,
  /// Declared report format.
  pub format: String,
}
