//! Safe execution coordinates and permission evidence from the admitted journal.
//! Never project commands, protected inputs, rejected payloads or process text.
use octacity_server_factory::{FactoryKey, NodeAttemptId};
use serde::{Deserialize, Serialize};

/// The execution responsible for a failure, separate from a gate reporting it.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryExecutionFailureContext {
  /// Exact producing attempt, suitable for ordinary diagnostic navigation.
  pub node_attempt_id: NodeAttemptId,
  /// Configured producing step name.
  pub node: FactoryKey,
  /// Already accepted ordinary execution, if dispatch occurred.
  pub build_id: Option<octacity_server_domain::BuildId>,
  /// Exact immutable definition containing the execution.
  pub definition: octacity_server_factory::FlowDefinitionRef,
  /// Validated node position used to open its editor field.
  pub node_index: u32,
  /// Frozen requested/admitted ceilings and retained pre-Build capacity conflicts.
  pub limits: Vec<FactoryExecutionResourceLimit>,
}

/// One scalar ceiling: admitted allocation or refused Build capacity, never measured usage.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FactoryExecutionResourceLimit {
  /// Closed resource name shared with the existing permission contract.
  pub resource: FactoryExecutionResource,
  /// Request before admission-time policy narrowing.
  pub requested: u64,
  /// Admitted ceiling, or available configuration capacity for a pre-Build refusal.
  pub effective: u64,
  /// Proven limiting settings; ties retain every source for admitted allocations.
  pub sources: Vec<FactoryExecutionLimitSource>,
}

/// Numeric permissions supported by every Factory execution backend.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FactoryExecutionResource {
  /// Allocated CPU in millicores.
  CpuMillis,
  /// Maximum resident bytes.
  MemoryBytes,
  /// Maximum writable bytes.
  DiskBytes,
  /// Processes, including threads on Linux.
  ProcessCount,
  /// Elapsed execution time in milliseconds.
  ElapsedMillis,
  /// Descendants excluding the execution root.
  MaxDescendants,
  /// Maximum number of artifacts permitted by an ordinary configuration.
  ArtifactCount,
  /// Maximum aggregate artifact bytes.
  ArtifactBytes,
  /// Maximum number of reports.
  ReportCount,
  /// Maximum aggregate report bytes.
  ReportBytes,
}

/// An immutable setting that narrowed or could not satisfy a resource request.
#[derive(Clone, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum FactoryExecutionLimitSource {
  /// Exact Project access profile frozen at admission.
  AccessProfile {
    /// Bounded display name; never interpreted as execution authority.
    name: octacity_server_factory::FactoryText,
    /// Exact retained publication, not the latest Project profile.
    reference: octacity_server_factory::FactoryAccessProfileRef,
  },
  /// Exact selected AI-agent settings frozen before dispatch.
  RoleProfile {
    /// Bounded display name of the selected settings.
    name: octacity_server_factory::FactoryText,
    /// Immutable role profile publication.
    reference: octacity_server_factory::FactoryRoleProfileRef,
  },
  /// Exact ordinary configuration whose capacity prevented Build acceptance.
  BuildConfiguration {
    /// Public name retained with the technical stop.
    name: octacity_server_factory::FactoryText,
    /// The immutable limiting publication, without a current-catalog lookup.
    reference: octacity_server_factory::BuildConfigurationRef,
  },
}

impl FactoryExecutionFailureContext {
  /// Resolves a reporting result through exact accepted input provenance.
  /// Technical stops call `from_snapshot` directly: their failure belongs to the
  /// stopped attempt, even if it consumed successful predecessor results.
  pub fn from_completion(snapshot: &crate::FactoryRunSnapshot, attempt: NodeAttemptId) -> Option<Self> {
    Self::from_snapshot(snapshot, execution_source(snapshot, attempt).unwrap_or(attempt))
  }

  /// Reads only committed execution coordinates. Missing old evidence stays absent.
  pub fn from_snapshot(snapshot: &crate::FactoryRunSnapshot, attempt: NodeAttemptId) -> Option<Self> {
    let node = snapshot.flow.attempts.iter().find(|row| row.id() == attempt)?;
    let flow = snapshot.flow.runs.iter().find(|row| row.id() == node.flow_run_id())?;
    let definition = snapshot.admitted_flow.closure().definition(flow.definition())?;
    let node_index = definition.nodes().iter().position(|row| row.key() == node.node_key())?;
    let declared = &definition.nodes()[node_index];
    let mut limits: Vec<_> = snapshot
      .flow
      .data
      .build_intents
      .iter()
      .find(|row| row.node().id() == attempt)
      .map(|intent| {
        let selected = intent
          .selected_profile()
          .and_then(|reference| {
            declared.profile_selection().and_then(|selection| {
              selection
                .candidates
                .values()
                .find(|candidate| candidate.profile.reference() == reference)
            })
          })
          .map(|candidate| (candidate, candidate.profile.definition().execution_permissions()));
        FactoryExecutionResource::ALL
          .into_iter()
          .map(|resource| {
            let requested = resource.value(declared.permissions());
            // AcceptFactoryBuild verifies this exact retained intent against every
            // signed Job template. No current compiler/catalog lookup is involved.
            let effective = resource.value(intent.permissions());
            let mut sources = Vec::new();
            if effective < requested {
              if let Some(profile) = snapshot.admitted_flow.access_profile()
                && resource.value(&profile.definition().permissions) == effective
              {
                sources.push(FactoryExecutionLimitSource::AccessProfile {
                  name: profile.definition().name.clone(),
                  reference: profile.reference().clone(),
                });
              }
              if let Some((candidate, ceiling)) = &selected
                && resource.value(ceiling) == effective
              {
                sources.push(FactoryExecutionLimitSource::RoleProfile {
                  name: candidate.profile.definition().name.clone(),
                  reference: candidate.profile.reference().clone(),
                });
              }
            }
            FactoryExecutionResourceLimit {
              resource,
              requested,
              effective,
              sources,
            }
          })
          .collect()
      })
      .unwrap_or_default();
    if let Some(conflict) = snapshot
      .flow
      .data
      .stops
      .iter()
      .find(|stop| stop.node_attempt_id() == attempt)
      .and_then(|stop| stop.build_limit_conflict())
    {
      use octacity_server_factory::FactoryBuildOutputLimit;
      limits.push(FactoryExecutionResourceLimit {
        resource: match conflict.resource {
          FactoryBuildOutputLimit::ArtifactCount => FactoryExecutionResource::ArtifactCount,
          FactoryBuildOutputLimit::ArtifactBytes => FactoryExecutionResource::ArtifactBytes,
          FactoryBuildOutputLimit::ReportCount => FactoryExecutionResource::ReportCount,
          FactoryBuildOutputLimit::ReportBytes => FactoryExecutionResource::ReportBytes,
        },
        requested: conflict.required,
        effective: conflict.available,
        sources: vec![FactoryExecutionLimitSource::BuildConfiguration {
          name: conflict.name.clone(),
          reference: conflict.configuration.clone(),
        }],
      });
    }
    Some(Self {
      node_attempt_id: attempt,
      node: node.node_key().clone(),
      build_id: snapshot
        .flow
        .data
        .build_executions
        .iter()
        .find(|row| row.node_attempt_id() == attempt)
        .map(|row| row.build_id()),
      definition: definition.reference(),
      node_index: u32::try_from(node_index).ok()?,
      limits,
    })
  }
}

impl FactoryExecutionResource {
  const ALL: [Self; 6] = [
    Self::CpuMillis,
    Self::MemoryBytes,
    Self::DiskBytes,
    Self::ProcessCount,
    Self::ElapsedMillis,
    Self::MaxDescendants,
  ];

  fn value(self, permissions: &octacity_server_factory::FactoryPermissionSet) -> u64 {
    let resources = permissions.resources();
    match self {
      Self::CpuMillis => u64::from(resources.cpu_millis()),
      Self::MemoryBytes => resources.memory_bytes(),
      Self::DiskBytes => resources.disk_bytes(),
      Self::ProcessCount => u64::from(resources.process_count()),
      Self::ElapsedMillis => resources.elapsed_millis(),
      Self::MaxDescendants => u64::from(permissions.max_descendants()),
      Self::ArtifactCount => u64::from(permissions.outputs().max_artifact_count()),
      Self::ArtifactBytes => permissions.outputs().max_artifact_bytes(),
      Self::ReportCount => u64::from(permissions.outputs().max_report_count()),
      Self::ReportBytes => permissions.outputs().max_report_bytes(),
    }
  }
}

// Follow only one unambiguous chain of exact accepted records. Never guess the
// latest step by name, traverse past an execution, or copy a protected payload.
fn execution_source(snapshot: &crate::FactoryRunSnapshot, reported: NodeAttemptId) -> Option<NodeAttemptId> {
  let mut current = reported;
  let mut visited = std::collections::BTreeSet::new();
  while visited.insert(current) {
    if snapshot
      .flow
      .data
      .build_intents
      .iter()
      .any(|row| row.node().id() == current)
    {
      return Some(current);
    }
    let attempt = snapshot.flow.attempts.iter().find(|row| row.id() == current)?;
    let record = snapshot
      .flow
      .data
      .records
      .iter()
      .find(|row| row.node_attempt_id() == current)?;
    let input = record.input();
    if input.digest().ok() != Some(attempt.input_digest()) {
      return None;
    }
    let sources = input.sources().iter().chain(record.subflow_source());
    let mut selected = None;
    for source in sources {
      let record =
        snapshot.flow.data.records.iter().find(|row| {
          row.node_attempt_id() == source.node_attempt_id() && row.digest().ok() == Some(source.digest())
        })?;
      if selected.is_some_and(|prior| prior != record.node_attempt_id()) {
        return None;
      }
      selected = Some(record.node_attempt_id());
    }
    let Some(next) = selected else {
      return Some(current);
    };
    current = next;
  }
  None
}
