use std::{collections::BTreeMap, num::NonZeroU64};

use octacity_protocol::{
  CachePolicy, EXECUTION_CONTRACT_V1, EXECUTION_CONTRACT_V2, EXECUTION_CONTRACT_V3, EXECUTION_CONTRACT_V4,
  FactoryCausalityV3, FactoryEnforcementCapabilityV3, FactoryPermissionSetV3, FactoryToolControlV3,
  ManagedOctaExecutionV3, OctaSpec, OutputLimits, ProtectedInputManifestV3, RuntimeSpec, RuntimeSpecV2, SignedEnvelope,
};
use octacity_server_domain::{
  BuildId, BuildSourceMode, ImmutableRevision, MAX_TIMESTAMP_MILLIS, PipelineNodeId, RepositoryLocator,
  SourceReference, Timestamp,
};
use octacity_server_secrets::SecretProfileName;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use serde_json::Value;

use super::JobSpecDerivationError;

const MAX_SOURCE_PARAMETER_NAME_BYTES: usize = 64;

/// Legacy or provider-neutral runtime policy retained without reinterpretation.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub enum JobRuntimePolicy {
  /// Exact v1 Native/OCI runtime document.
  Legacy(RuntimeSpec),
  /// Exact v2 host/isolation/virtualization runtime document.
  Current(RuntimeSpecV2),
}

impl JobRuntimePolicy {
  fn validate(&self) -> Result<(), String> {
    match self {
      Self::Legacy(runtime) => runtime.validate(),
      Self::Current(runtime) => runtime.validate(),
    }
  }
}

/// Greatest validity interval accepted by the signed JobSpec model.
///
/// The bound spans the server's complete positive timestamp vocabulary and
/// guarantees that adding it to any supported issue time cannot overflow the
/// unsigned JobSpec wire timestamp.
pub const MAX_JOB_SPEC_VALIDITY_SECONDS: u64 = MAX_TIMESTAMP_MILLIS as u64 / 1_000;

/// Greatest accepted serialized size of one JobSpec toolchain policy.
pub const MAX_JOB_SPEC_TOOLCHAIN_POLICY_BYTES: u64 = 1024 * 1024;

/// Positive bounded validity interval for one signed JobSpec.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JobSpecValidity(NonZeroU64);

impl JobSpecValidity {
  /// Creates a validity interval representable for every server timestamp.
  pub fn new(seconds: u64) -> Result<Self, JobSpecDerivationError> {
    NonZeroU64::new(seconds)
      .filter(|seconds| seconds.get() <= MAX_JOB_SPEC_VALIDITY_SECONDS)
      .map(Self)
      .ok_or(JobSpecDerivationError::InvalidPolicy)
  }

  /// Returns the interval in whole seconds.
  #[must_use]
  pub const fn get(self) -> u64 {
    self.0.get()
  }
}

impl Serialize for JobSpecValidity {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    serializer.serialize_u64(self.get())
  }
}

impl<'de> Deserialize<'de> for JobSpecValidity {
  fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
  where
    D: Deserializer<'de>,
  {
    Self::new(u64::deserialize(deserializer)?).map_err(D::Error::custom)
  }
}

/// Operator-controlled identity of the source plugin used by one Build.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct SourcePluginPolicy {
  pub(super) provider: String,
  pub(super) plugin_version: String,
  pub(super) plugin_sha256: String,
  pub(super) repository_parameter: String,
}

/// Immutable operator policy for executable identities signed into every Job.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JobSpecToolchainPolicy {
  /// Exact source plugin and public Repository-locator parameter.
  pub source: SourcePluginPolicy,
  /// Exact Octa runner and task-plugin set.
  pub octa: OctaSpec,
  /// Number of seconds for which a derived JobSpec remains valid.
  pub validity: JobSpecValidity,
}

impl JobSpecToolchainPolicy {
  /// Revalidates operator configuration after strict deserialization.
  pub fn validate(&self) -> Result<(), JobSpecDerivationError> {
    self.source.validate()?;
    self.octa.validate().map_err(|_| JobSpecDerivationError::InvalidPolicy)
  }
}

impl SourcePluginPolicy {
  /// Constructs an immutable source-plugin policy.
  ///
  /// `repository_parameter` is the provider-defined public parameter receiving
  /// the selected Repository locator, for example `url` for the Git plugin.
  pub fn new(
    provider: impl Into<String>,
    plugin_version: impl Into<String>,
    plugin_sha256: impl Into<String>,
    repository_parameter: impl Into<String>,
  ) -> Result<Self, JobSpecDerivationError> {
    let value = Self {
      provider: provider.into(),
      plugin_version: plugin_version.into(),
      plugin_sha256: plugin_sha256.into(),
      repository_parameter: repository_parameter.into(),
    };
    if !visible(&value.provider, 128)
      || !visible(&value.plugin_version, 128)
      || !sha256(&value.plugin_sha256)
      || !identifier(&value.repository_parameter)
    {
      return Err(JobSpecDerivationError::InvalidPolicy);
    }
    Ok(value)
  }

  /// Revalidates a policy restored from configuration or durable state.
  pub fn validate(&self) -> Result<(), JobSpecDerivationError> {
    Self::new(
      self.provider.clone(),
      self.plugin_version.clone(),
      self.plugin_sha256.clone(),
      self.repository_parameter.clone(),
    )
    .map(|_| ())
  }
}

/// Immutable server policy needed to construct an Agent execution intent.
///
/// None of these protocol values can carry lease fences, transfer targets,
/// host filesystem paths, or raw secret values. Secret and transfer grants are
/// negotiated separately under the current lease.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JobSpecPolicySnapshot {
  pub(super) source: SourcePluginPolicy,
  pub(super) octa: OctaSpec,
  pub(super) runtime: JobRuntimePolicy,
  pub(super) secrets_profile: Option<SecretProfileName>,
  pub(super) cache: Option<CachePolicy>,
  pub(super) outputs: OutputLimits,
  pub(super) validity: JobSpecValidity,
}

impl JobSpecPolicySnapshot {
  /// Borrows the same policy facts used by ordinary placement, without constructing a Job.
  pub fn placement_policy(&self, minimum_execution_contract: u16) -> JobPlacementPolicy<'_> {
    JobPlacementPolicy {
      source: Some(JobSourcePluginRequirement {
        provider: &self.source.provider,
        version: &self.source.plugin_version,
        sha256: &self.source.plugin_sha256,
      }),
      octa: &self.octa,
      runtime: &self.runtime,
      requires_cache: self.cache.is_some(),
      minimum_execution_contract,
    }
  }
  /// Captures the exact policy used for deterministic JobSpec derivation.
  pub fn new(
    source: SourcePluginPolicy,
    octa: OctaSpec,
    runtime: JobRuntimePolicy,
    secrets_profile: Option<SecretProfileName>,
    cache: Option<CachePolicy>,
    outputs: OutputLimits,
    validity: JobSpecValidity,
  ) -> Result<Self, JobSpecDerivationError> {
    if runtime.validate().is_err()
      || outputs.validate().is_err()
      || cache.as_ref().is_some_and(|value| value.validate().is_err())
    {
      return Err(JobSpecDerivationError::InvalidPolicy);
    }
    Ok(Self {
      source,
      octa,
      runtime,
      secrets_profile,
      cache,
      outputs,
      validity,
    })
  }
}

/// Immutable Build facts consumed by JobSpec derivation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct JobSpecBuildSnapshot {
  pub(super) build_id: BuildId,
  pub(super) immutable_revision: Option<ImmutableRevision>,
  pub(super) source_reference: Option<SourceReference>,
  pub(super) repository_locator: Option<RepositoryLocator>,
  pub(super) source: Option<BuildSourceMode>,
  pub(super) parameters: BTreeMap<String, Value>,
}

impl JobSpecBuildSnapshot {
  /// Captures a Build that deliberately supplies no VCS resource.
  #[must_use]
  pub fn source_free(build_id: BuildId, parameters: BTreeMap<String, Value>) -> Self {
    Self {
      build_id,
      immutable_revision: None,
      source_reference: None,
      repository_locator: None,
      source: Some(BuildSourceMode::SourceFreeV1),
      parameters,
    }
  }

  /// Captures source and parameter facts already validated during Build acceptance.
  pub fn new(
    build_id: BuildId,
    immutable_revision: ImmutableRevision,
    source_reference: Option<SourceReference>,
    repository_locator: RepositoryLocator,
    parameters: BTreeMap<String, Value>,
  ) -> Result<Self, JobSpecDerivationError> {
    Ok(Self {
      build_id,
      immutable_revision: Some(immutable_revision),
      source_reference,
      repository_locator: Some(repository_locator),
      source: None,
      parameters,
    })
  }
}

/// Stable server-owned execution intent awaiting a concrete ready transition.
///
/// The template contains every immutable Build, Pipeline, and policy input but
/// deliberately excludes Attempt identity, Job identity, and validity times.
/// It is therefore safe to persist for blocked Jobs and to reuse for a retry;
/// a short-lived signed envelope is derived only when the Job becomes ready.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JobSpecTemplate {
  build_id: BuildId,
  pipeline_node_id: PipelineNodeId,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  immutable_revision: Option<ImmutableRevision>,
  source_reference: Option<SourceReference>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  repository_locator: Option<RepositoryLocator>,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  source: Option<BuildSourceMode>,
  parameters: BTreeMap<String, Value>,
  execution: JobExecutionIntent,
  policy: JobSpecPolicySnapshot,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  execution_deadline: Option<Timestamp>,
}

/// Server-owned protected execution facts embedded in stable v3 or v4 intent.
///
/// The type deliberately has no transfer URL, credential, lease, or fence
/// field. Those short-lived capabilities belong to lease acquisition rather
/// than signed stable intent.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct ManagedJobSpecIntent {
  pub(super) execution: ManagedOctaExecutionV3,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub(super) factory: Option<FactoryCausalityV3>,
  pub(super) protected_inputs: ProtectedInputManifestV3,
  pub(super) permissions: FactoryPermissionSetV3,
  pub(super) required_enforcement: Vec<FactoryEnforcementCapabilityV3>,
}

impl ManagedJobSpecIntent {
  /// Borrows the exact compiler-owned program selected by the signed Job.
  #[must_use]
  pub const fn execution(&self) -> &ManagedOctaExecutionV3 {
    &self.execution
  }
  /// Borrows immutable input identities and destinations, without transfer grants.
  #[must_use]
  pub const fn protected_inputs(&self) -> &ProtectedInputManifestV3 {
    &self.protected_inputs
  }
  /// Borrows common node causality; ordinary managed Jobs have no Factory origin.
  #[must_use]
  pub const fn factory(&self) -> Option<&FactoryCausalityV3> {
    self.factory.as_ref()
  }
  /// Borrows the exact authority supplied to protected execution.
  #[must_use]
  pub const fn permissions(&self) -> &FactoryPermissionSetV3 {
    &self.permissions
  }
  /// Captures exact generated tasks, immutable input metadata, narrowed
  /// permissions, and semantic enforcement requirements for managed JobSpecs.
  #[must_use]
  pub fn new(
    execution: ManagedOctaExecutionV3,
    factory: FactoryCausalityV3,
    protected_inputs: ProtectedInputManifestV3,
    permissions: FactoryPermissionSetV3,
    required_enforcement: Vec<FactoryEnforcementCapabilityV3>,
  ) -> Self {
    Self {
      execution,
      factory: Some(factory),
      protected_inputs,
      permissions,
      required_enforcement,
    }
  }
}

/// Repository-controlled execution or protected server-managed execution.
///
/// Untagged serialization keeps the existing ordinary template bytes and
/// persisted JSON shape unchanged. The two strict variants have disjoint
/// required fields, so managed intent cannot be decoded as repository input.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(untagged)]
pub(super) enum JobExecutionIntent {
  Ordinary(JobExecutionTemplate),
  Managed(Box<ManagedJobSpecIntent>),
}

/// Exact executable source identity required by repository-backed placement.
#[derive(Clone, Copy, Debug)]
pub struct JobSourcePluginRequirement<'a> {
  /// Logical source provider.
  pub provider: &'a str,
  /// Exact installed package version.
  pub version: &'a str,
  /// Exact executable digest.
  pub sha256: &'a str,
}

/// Immutable toolchain and runtime facts used before a ready Job is leased.
///
/// The view deliberately omits repository parameters and other execution
/// payload. Placement needs exact installed identities, while the signed
/// versioned JobSpec remains the execution authority.
#[derive(Clone, Copy, Debug)]
pub struct JobPlacementPolicy<'a> {
  /// Exact installed source requirement; absent when no source will be materialized.
  pub source: Option<JobSourcePluginRequirement<'a>>,
  /// Exact Octa and task-plugin requirements.
  pub octa: &'a octacity_protocol::OctaSpec,
  /// Exact runtime, isolation, platform, and resource policy.
  pub runtime: &'a JobRuntimePolicy,
  /// Whether this Job requires the registered Octa cache capability.
  pub requires_cache: bool,
  /// Oldest negotiated execution contract capable of decoding this template.
  pub minimum_execution_contract: u16,
}

impl JobSpecTemplate {
  pub(super) fn new(
    build: &JobSpecBuildSnapshot,
    pipeline_node_id: PipelineNodeId,
    execution: JobExecutionTemplate,
    policy: &JobSpecPolicySnapshot,
  ) -> Result<Self, JobSpecDerivationError> {
    let value = Self {
      build_id: build.build_id,
      pipeline_node_id,
      immutable_revision: build.immutable_revision.clone(),
      source_reference: build.source_reference.clone(),
      repository_locator: build.repository_locator.clone(),
      source: build.source,
      parameters: build.parameters.clone(),
      execution: JobExecutionIntent::Ordinary(execution),
      policy: policy.clone(),
      execution_deadline: None,
    };
    value.validate()?;
    Ok(value)
  }

  pub(super) fn new_managed(
    build: &JobSpecBuildSnapshot,
    pipeline_node_id: PipelineNodeId,
    execution: ManagedJobSpecIntent,
    policy: &JobSpecPolicySnapshot,
  ) -> Result<Self, JobSpecDerivationError> {
    let value = Self {
      build_id: build.build_id,
      pipeline_node_id,
      immutable_revision: build.immutable_revision.clone(),
      source_reference: build.source_reference.clone(),
      repository_locator: build.repository_locator.clone(),
      source: build.source,
      parameters: build.parameters.clone(),
      execution: JobExecutionIntent::Managed(Box::new(execution)),
      policy: policy.clone(),
      execution_deadline: None,
    };
    value.validate()?;
    Ok(value)
  }

  /// Returns the Build whose immutable snapshots produced this template.
  #[must_use]
  pub const fn build_id(&self) -> BuildId {
    self.build_id
  }

  /// Borrows the immutable Pipeline node represented by this template.
  #[must_use]
  pub const fn pipeline_node_id(&self) -> &PipelineNodeId {
    &self.pipeline_node_id
  }

  /// Retains an absolute managed execution ceiling across blocked Jobs and retries.
  /// Ordinary released templates preserve their existing signing behavior.
  pub fn with_execution_deadline(mut self, deadline: Timestamp) -> Result<Self, JobSpecDerivationError> {
    if !matches!(self.execution, JobExecutionIntent::Managed(_)) || deadline.unix_millis() < 1_000 {
      return Err(JobSpecDerivationError::InvalidPolicy);
    }
    self.execution_deadline = Some(deadline);
    self.validate()?;
    Ok(self)
  }

  /// Returns the immutable absolute stop ceiling when a managed node supplied one.
  #[must_use]
  pub const fn execution_deadline(&self) -> Option<Timestamp> {
    self.execution_deadline
  }

  /// Borrows protected execution intent for managed v3 or v4 signing.
  #[must_use]
  pub fn managed_intent(&self) -> Option<&ManagedJobSpecIntent> {
    match &self.execution {
      JobExecutionIntent::Managed(value) => Some(value),
      JobExecutionIntent::Ordinary(_) => None,
    }
  }

  /// Returns the frozen revision when a Repository is explicitly attached.
  #[must_use]
  pub fn source_revision(&self) -> Option<&ImmutableRevision> {
    self.immutable_revision.as_ref()
  }

  /// Revalidates a template decoded at a persistence or API boundary.
  pub fn validate(&self) -> Result<(), JobSpecDerivationError> {
    match (self.source, &self.immutable_revision, &self.repository_locator) {
      (None, Some(_), Some(_)) => {}
      (Some(BuildSourceMode::SourceFreeV1), None, None)
        if self.source_reference.is_none() && matches!(self.execution, JobExecutionIntent::Managed(_)) => {}
      _ => return Err(JobSpecDerivationError::InvalidPolicy),
    }
    if self.execution_deadline.is_some_and(|deadline| {
      deadline.unix_millis() < 1_000 || !matches!(self.execution, JobExecutionIntent::Managed(_))
    }) {
      return Err(JobSpecDerivationError::InvalidPolicy);
    }
    if self.policy.source.validate().is_err()
      || self.policy.runtime.validate().is_err()
      || self.policy.outputs.validate().is_err()
      || self
        .policy
        .cache
        .as_ref()
        .is_some_and(|cache| cache.validate().is_err())
    {
      return Err(JobSpecDerivationError::InvalidPolicy);
    }
    match &self.execution {
      JobExecutionIntent::Ordinary(execution) => {
        execution.validate()?;
        super::derive::execution_variables(&self.parameters)?;
      }
      JobExecutionIntent::Managed(_) if !self.parameters.is_empty() || self.policy.secrets_profile.is_some() => {
        return Err(JobSpecDerivationError::InvalidPolicy);
      }
      JobExecutionIntent::Managed(_) => {}
    }
    super::derive::validate_protocol_template(self)
  }

  /// Borrows the exact facts required for scheduler compatibility checks.
  #[must_use]
  pub fn placement_policy(&self) -> JobPlacementPolicy<'_> {
    let mut policy = self
      .policy
      .placement_policy(match (&self.execution, &self.policy.runtime) {
        (JobExecutionIntent::Managed(_), _) if self.source.is_some() => EXECUTION_CONTRACT_V4,
        (JobExecutionIntent::Managed(_), _) => EXECUTION_CONTRACT_V3,
        (JobExecutionIntent::Ordinary(_), JobRuntimePolicy::Current(_)) => EXECUTION_CONTRACT_V2,
        (JobExecutionIntent::Ordinary(_), JobRuntimePolicy::Legacy(_)) => EXECUTION_CONTRACT_V1,
      });
    if self.source.is_some() {
      policy.source = None;
    }
    policy
  }

  /// Borrows the semantic controls an execution route must enforce for this Job.
  ///
  /// Repository-controlled v1/v2 Jobs require no managed execution controls.
  /// Provider identities are deliberately absent: scheduling is based on the
  /// guarantees expressed by signed managed v3/v4 intent.
  #[must_use]
  pub fn required_factory_enforcement(&self) -> Option<&[FactoryEnforcementCapabilityV3]> {
    match &self.execution {
      JobExecutionIntent::Ordinary(_) => None,
      JobExecutionIntent::Managed(managed) => Some(&managed.required_enforcement),
    }
  }

  /// Whether this managed Job requires the fixed read-only parent workspace.
  /// Ordinary and legacy managed Jobs preserve their existing route eligibility.
  #[must_use]
  pub fn requires_factory_workspace_anchor(&self) -> bool {
    match &self.execution {
      JobExecutionIntent::Ordinary(_) => false,
      JobExecutionIntent::Managed(managed) => managed.execution.workspace_root.is_some(),
    }
  }

  /// Borrows the blocking harness capability required by a managed tool-using task.
  ///
  /// Repository-controlled templates and managed tasks without tool authority return
  /// `None`, so Factory bounded control cannot reduce their eligible capacity.
  #[must_use]
  pub fn required_tool_control(&self) -> Option<&FactoryToolControlV3> {
    match &self.execution {
      JobExecutionIntent::Ordinary(_) => None,
      JobExecutionIntent::Managed(managed) => managed.execution.tool_control.as_ref(),
    }
  }

  /// Borrows the exact signed cache policy, when this Job may use remote cache.
  #[must_use]
  pub fn cache_policy(&self) -> Option<&CachePolicy> {
    self.policy.cache.as_ref()
  }

  /// Borrows the immutable output quotas signed for this Job.
  #[must_use]
  pub const fn output_limits(&self) -> &OutputLimits {
    &self.policy.outputs
  }

  /// Borrows the immutable protected-input manifest for managed v3/v4 execution.
  ///
  /// Transfer credentials deliberately remain outside this stable template and
  /// are minted only after a Lease has committed.
  #[must_use]
  pub fn protected_inputs(&self) -> Option<&ProtectedInputManifestV3> {
    match &self.execution {
      JobExecutionIntent::Ordinary(_) => None,
      JobExecutionIntent::Managed(managed) => Some(&managed.protected_inputs),
    }
  }

  /// Returns explicit source absence; legacy templates retain repository facts instead.
  #[must_use]
  pub const fn source_mode(&self) -> Option<BuildSourceMode> {
    self.source
  }

  pub(super) const fn execution(&self) -> &JobExecutionIntent {
    &self.execution
  }

  pub(super) const fn policy(&self) -> &JobSpecPolicySnapshot {
    &self.policy
  }

  pub(super) fn immutable_revision(&self) -> Option<&ImmutableRevision> {
    self.immutable_revision.as_ref()
  }

  pub(super) fn source_reference(&self) -> Option<&SourceReference> {
    self.source_reference.as_ref()
  }

  pub(super) fn repository_locator(&self) -> Option<&str> {
    self.repository_locator.as_ref().map(RepositoryLocator::as_str)
  }

  pub(super) fn parameters(&self) -> &BTreeMap<String, Value> {
    &self.parameters
  }
}

/// Repository-controlled execution fields permitted inside a Pipeline node.
///
/// Strict decoding makes server-owned fields such as secret profiles, host
/// paths, fences, transfer targets, and pre-signed payloads unrepresentable.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct JobExecutionTemplate {
  /// Optional workspace-relative Octafile path.
  #[serde(default)]
  pub octafile: Option<String>,
  /// Non-empty Octa task names to execute.
  pub commands: Vec<String>,
  /// Positional values supplied to runtime task templates.
  #[serde(default)]
  pub arguments: Vec<String>,
  /// Optional maximum task concurrency.
  #[serde(default)]
  pub concurrency: Option<std::num::NonZeroUsize>,
  /// Whether independent root commands may run concurrently.
  #[serde(default)]
  pub parallel: bool,
  /// Whether the runner stops scheduling after the first failure.
  #[serde(default)]
  pub failfast: bool,
}

impl JobExecutionTemplate {
  /// Checks the command names before binding or deriving a Job.
  pub fn validate(&self) -> Result<(), JobSpecDerivationError> {
    if self.commands.is_empty()
      || self
        .commands
        .iter()
        .any(|command| command.is_empty() || command.trim() != command || command.chars().any(char::is_control))
    {
      return Err(JobSpecDerivationError::InvalidTemplate);
    }
    Ok(())
  }
}

/// A signed JobSpec produced only from validated server-owned intent.
///
/// This proof type has no constructor accepting a `SignedEnvelope`; callers
/// must use [`super::sign_ready_job_spec`]. Serialization deliberately emits
/// only the shared wire envelope for persistence and later lease delivery.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DerivedJobSpec {
  pub(super) envelope: SignedEnvelope,
}

impl DerivedJobSpec {
  /// Borrows the exact signed wire envelope persisted for lease delivery.
  #[must_use]
  pub const fn envelope(&self) -> &SignedEnvelope {
    &self.envelope
  }
}

impl Serialize for DerivedJobSpec {
  fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
  where
    S: Serializer,
  {
    self.envelope.serialize(serializer)
  }
}

fn visible(value: &str, maximum: usize) -> bool {
  !value.is_empty() && value.len() <= maximum && value.trim() == value && !value.chars().any(char::is_control)
}

fn identifier(value: &str) -> bool {
  let mut characters = value.chars();
  !value.is_empty()
    && value.len() <= MAX_SOURCE_PARAMETER_NAME_BYTES
    && characters
      .next()
      .is_some_and(|character| character.is_ascii_alphabetic() || character == '_')
    && characters.all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
}

fn sha256(value: &str) -> bool {
  value.len() == 64
    && value
      .bytes()
      .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
