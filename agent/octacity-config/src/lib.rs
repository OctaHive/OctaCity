//! Loads and validates operator-owned agent configuration.
//!
//! Validation happens once at startup and turns filesystem paths, signing
//! keys, and backend choices into trusted runtime inputs. It validates only
//! configuration-owned invariants; construction of source, runner, and
//! execution components belongs to the agent composition root.

#![warn(missing_docs)]

use std::{
  collections::{BTreeMap, BTreeSet},
  fs,
  path::{Path, PathBuf},
};

use ed25519_dalek::VerifyingKey;
use octacity_protocol::{ExecutionEnvironmentId, FactoryPermissionSetV3, OutputLimits, PlatformSpec, RuntimeMode};
use serde::Deserialize;

pub use octa_cache_protocol::LocalCacheCapacity;
use thiserror::Error;
use tracing::{debug, info};

const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

mod protected_reader;
mod validation;

pub use protected_reader::{ProtectedReaderBridgeConfig, ProtectedReaderConfig};

use validation::*;

/// Bounded private diagnostic event copies retained on this agent.
#[derive(Clone, Debug, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct DiagnosticsConfig {
  /// Maximum bytes retained for one attempt, including metadata.
  pub max_attempt_bytes: u64,
  /// Maximum combined archive allocation under state_root/diagnostics.
  pub max_total_bytes: u64,
  /// Maximum number of attempt archives; active attempts cannot be evicted.
  pub max_archives: usize,
}

impl Default for DiagnosticsConfig {
  fn default() -> Self {
    Self {
      max_attempt_bytes: 16 * 1024 * 1024,
      max_total_bytes: 128 * 1024 * 1024,
      max_archives: 32,
    }
  }
}

/// Local credential sources selected by signed logical profile identity.
/// A legacy path supplies named secret variables. A structured reference copies
/// only the selected JSON file into private Job scratch, never its host home.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(untagged, deny_unknown_fields)]
pub enum FactoryCredentialProfileConfig {
  /// Private JSON map of named secret variables (existing configuration form).
  Variables(PathBuf),
  /// Native-client JSON credential file; no provider session logic is involved.
  JsonFile {
    /// Owner-private source file outside Job and installation storage.
    path: PathBuf,
    /// Relative destination below the per-Job private credential root.
    destination: String,
    /// JSON pointers selecting sensitive subtrees; omitted selects all strings.
    #[serde(default)]
    sensitive_fields: Option<Vec<String>>,
    /// Retain native updates in an Agent-owned installation and serialize Jobs.
    /// Leave false for operator-managed files and personal credential caches.
    #[serde(default)]
    persist_updates: bool,
    /// Trusted operator command which verifies access before a task starts.
    #[serde(default)]
    access_check: Option<CredentialAccessCheckConfig>,
  },
}

/// Local credential-owner check; signed Jobs cannot supply commands or arguments.
#[derive(Clone, Debug, Deserialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct CredentialAccessCheckConfig {
  /// Absolute installed host program.
  pub program: PathBuf,
  /// Literal arguments, passed without a shell or task environment.
  pub arguments: Vec<String>,
  /// Bounded check duration, also limited by the Job deadline.
  pub timeout_seconds: u64,
}

/// Configuration read from the agent's TOML file.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentConfig {
  /// Stable identity used for leases and owned resource names.
  pub agent_id: String,
  /// Coordinator HTTPS origin.
  pub server_url: String,
  /// Private agent-enrollment credential file.
  pub credential_file: PathBuf,
  /// Optional private CA added to the normal trust store for Agent HTTPS clients.
  #[serde(default)]
  pub tls_ca_certificate_file: Option<PathBuf>,
  /// Trusted server signature keys indexed by key identifier.
  pub server_signing_keys: BTreeMap<String, String>,
  /// Scheduler-visible operator labels.
  #[serde(default)]
  pub labels: BTreeMap<String, String>,
  /// Dedicated root for ephemeral job workspaces.
  pub work_root: PathBuf,
  /// Dedicated root for persistent agent and backend state.
  pub state_root: PathBuf,
  /// Require operator-prepared Microsandbox images instead of registry fallback at Job startup.
  #[serde(default)]
  pub require_cached_images: bool,
  /// Local diagnostic archives, independent of signed workload output quotas.
  #[serde(default)]
  pub diagnostics: DiagnosticsConfig,
  /// Operator-installed immutable Octa release root.
  pub octa_release_root: PathBuf,
  /// Operator-installed source-plugin registry root.
  pub source_plugins_dir: PathBuf,
  /// Operator-installed executables available to trusted Octa task plugins.
  ///
  /// Keys are provider-neutral product identities. The installed Octa release
  /// must declare a matching compatibility contract unless the operator marks
  /// a separately pinned standalone tool. JobSpec v1/v2 have no
  /// per-Job selector, so configured tools require a dedicated Agent profile.
  #[serde(default)]
  pub tool_executables: BTreeMap<String, ToolExecutableConfig>,
  /// Optional operator-selected provider for trusted ChangeSet capture.
  #[serde(default)]
  pub change_set_capture: Option<ChangeSetCaptureConfig>,
  /// Optional separately installed, pinned reader for supervised tool actions.
  /// Configuration alone does not qualify or enable controlled execution.
  #[serde(default)]
  pub protected_reader: Option<ProtectedReaderConfig>,
  /// Workload identity profile names mapped to restricted rotating token files.
  #[serde(default)]
  pub workload_identity_profiles: BTreeMap<String, PathBuf>,
  /// Persistent local cache and optional remote-cache transport policy.
  pub cache: CacheConfig,
  /// Idle admission and cache-reclamation policy for disk pressure.
  pub maintenance: MaintenanceConfig,
  /// Legacy v1 runtime modes this agent may advertise.
  ///
  /// This list may be empty when a provider-neutral v2 execution route, such
  /// as direct Host execution, is enabled separately.
  pub enabled_runtime_modes: Vec<RuntimeMode>,
  /// Explicit opt-in for the legacy Linux Native isolation backend.
  #[serde(default)]
  pub allow_native_execution: bool,
  /// Delegated cgroup-v2 root for Linux Native jobs.
  #[serde(default)]
  pub native_linux_cgroup_root: Option<PathBuf>,
  /// Exact Bubblewrap executable for Linux Native jobs.
  #[serde(default)]
  pub native_linux_bubblewrap_executable: Option<PathBuf>,
  /// Additional host paths exposed read-only to Native jobs.
  #[serde(default)]
  pub native_linux_readonly_paths: Vec<PathBuf>,
  /// Maximum descendant processes in one Native job.
  pub native_linux_pids_limit: u32,
  /// Explicit clean process environment for Native jobs.
  #[serde(default)]
  pub native_environment: BTreeMap<String, String>,
  /// Explicit opt-in for direct v2 host execution without an isolation claim.
  #[serde(default)]
  pub allow_host_execution: bool,
  /// Stable operator-owned cache identity for this host toolchain.
  #[serde(default)]
  pub host_environment_identity: Option<String>,
  /// Complete clean environment inherited by direct host jobs.
  #[serde(default)]
  pub host_environment: BTreeMap<String, String>,
  /// Maximum filesystem entries visited by one Host accounting scan.
  #[serde(default = "default_host_accounting_max_entries")]
  pub host_accounting_max_entries: usize,
  /// Explicit OCI lifecycle engines and their policies.
  #[serde(default)]
  pub oci_engines: Vec<OciEngineConfig>,
  /// Provider-neutral workload-isolation implementations.
  #[serde(default)]
  pub isolation_providers: Vec<IsolationProviderConfig>,
  /// Provider-neutral hardware-virtualization implementations.
  #[serde(default)]
  pub virtualization_providers: Vec<VirtualizationProviderConfig>,
  /// Allows a signed job to request unrestricted network access.
  #[serde(default)]
  pub allow_unrestricted_network: bool,
  /// Complete set of hosts that a restricted signed job may request.
  #[serde(default)]
  pub allowed_network_hosts: Vec<String>,
  /// Optional independent ceiling for protected Factory execution authority.
  ///
  /// Omitting this value keeps Factory execution disabled while ordinary CI
  /// jobs continue to use their existing runtime policy.
  #[serde(default)]
  pub factory_permissions: Option<FactoryPermissionSetV3>,
  /// Operator-installed logical credential profiles and their private value files.
  ///
  /// Configuration contains file references only. Optional files are loaded by
  /// the executable composition root when Factory execution is enabled.
  #[serde(default)]
  pub factory_credential_profiles: BTreeMap<String, FactoryCredentialProfileConfig>,
  /// HTTPS origins allowed for output uploads.
  pub allowed_upload_origins: Vec<String>,
  /// Maximum filesystem entries traversed in one directory artifact.
  pub max_archive_entries: usize,
  /// Wall-clock limit for one presigned object upload attempt.
  pub upload_timeout_seconds: u64,
  /// Agent-owned maxima applied in addition to every signed output quota.
  pub max_output_limits: OutputLimits,
  /// Maximum accepted workspace allocation.
  pub max_workspace_bytes: u64,
  /// Maximum local unacknowledged event-spool allocation.
  pub max_spool_bytes: u64,
  /// Maximum unacknowledged records retained for one attempt.
  pub max_spool_records: usize,
  /// Maximum encoded event bytes selected for one append call.
  pub event_batch_max_bytes: usize,
  /// Maximum events selected for one append call.
  pub event_batch_max_records: usize,
  /// In-memory runner-to-spool backpressure boundary.
  pub event_channel_capacity: usize,
  /// Coordinator long-poll duration.
  pub poll_timeout_seconds: u64,
  /// Timeout for coordinator requests other than the long-poll wait itself.
  pub coordinator_request_timeout_seconds: u64,
  /// Maximum serialized coordinator request or response body.
  pub coordinator_max_body_bytes: usize,
  /// Base delay for idempotent coordinator and object-upload retries.
  pub retry_initial_delay_milliseconds: u64,
  /// Local ceiling for coordinator and object-upload retry delays.
  pub retry_max_delay_seconds: u64,
  /// Total attempts for one idempotent outbound operation.
  pub retry_max_attempts: usize,
  /// Interval between heartbeats.
  pub heartbeat_interval_seconds: u64,
  /// Time reserved to stop before lease expiry.
  pub lease_safety_margin_seconds: u64,
  /// Grace between cooperative and forced cancellation.
  pub graceful_cancel_timeout_seconds: u64,
  /// Bound for backend cleanup operations.
  pub cleanup_timeout_seconds: u64,
  /// Bound for the runner protocol handshake.
  pub runner_hello_timeout_seconds: u64,
  /// Interval between resource-accounting samples.
  pub resource_sample_interval_seconds: u64,
  /// Bound for one resource-accounting call.
  pub resource_sample_timeout_seconds: u64,
  /// Consecutive accounting failures tolerated per job.
  pub max_accounting_failures: usize,
}

/// Immutable identity claimed for one operator-installed executable.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolExecutableConfig {
  /// Optional single-component guest filename for a runtime companion.
  /// The verified runner inventory validates names and collisions before execution.
  #[serde(default)]
  pub guest_filename: Option<String>,
  /// Explicit operator opt-in for a standalone tool (for example a stdio MCP
  /// server), independently pinned rather than selected by a task plugin.
  /// This supplies inventory only and grants no Job execution authority.
  #[serde(default)]
  pub standalone: bool,
  /// Absolute path to the operator-installed executable.
  pub path: PathBuf,
  /// Product version bound to the configured digest.
  pub version: String,
  /// Octa runtime platform for which the executable was built.
  pub platform: String,
  /// Lowercase SHA-256 digest of the executable bytes.
  pub sha256: String,
}

/// Operator-selected implementation of provider-neutral ChangeSet capture.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChangeSetCaptureConfig {
  /// Concrete provider used behind the Agent capture boundary.
  pub provider: ChangeSetCaptureProvider,
  /// Immutable executable selected and verified by the operator.
  pub executable: ToolExecutableConfig,
}

/// Supported trusted ChangeSet capture providers.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ChangeSetCaptureProvider {
  /// Git plumbing capture producing an immutable bundle and manifest.
  Git,
}

fn validate_operator_tool(
  name: &str,
  executable: &mut ToolExecutableConfig,
  writable_roots: &[&Path],
  executable_paths: &mut BTreeSet<PathBuf>,
  duplicate_error: &str,
) -> Result<(), ConfigError> {
  validate_trimmed_value(&format!("{name} version"), &executable.version)?;
  validate_octa_platform(&format!("{name} platform"), &executable.platform)?;
  validate_sha256(&format!("{name} sha256"), &executable.sha256)?;
  executable.path = canonical_operator_executable(name, &executable.path)?;
  if !executable_paths.insert(executable.path.clone()) {
    return invalid(duplicate_error);
  }
  if writable_roots.iter().any(|root| executable.path.starts_with(root)) {
    return invalid(format!("{name} must be outside agent-owned writable roots"));
  }
  Ok(())
}

/// Operator-owned task-result cache policy shared by all jobs on this agent.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CacheConfig {
  /// Dedicated persistent root for Octa's verified local L1 stores.
  pub root: PathBuf,
  /// Capacity and collection watermarks for each authorized local scope.
  pub capacity: LocalCacheCapacity,
  /// Maximum persistent trust scopes; aggregate cache data is bounded by this
  /// value multiplied by `max_bytes`.
  pub max_scopes: usize,
  /// Whether signed jobs may read cached results.
  pub allow_read: bool,
  /// Whether signed jobs may publish cache results.
  pub allow_write: bool,
  /// Remote cache origins the coordinator may select.
  #[serde(default)]
  pub allowed_remote_origins: Vec<String>,
  /// Optional private CA passed to Octa for cache HTTPS connections.
  #[serde(default)]
  pub ca_certificate_file: Option<PathBuf>,
  /// Stable environment identity strings keyed by `os-architecture` for Native jobs.
  #[serde(default)]
  pub native_environment_identities: BTreeMap<String, String>,
  /// Whole-operation deadline applied by Octa's remote client.
  pub request_timeout_seconds: u64,
  /// Maximum simultaneous cache blob transfers within one job.
  pub max_parallel_transfers: usize,
}

/// Operator reserves that must remain available before acquiring another job.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MaintenanceConfig {
  /// Additional free bytes retained on the work filesystem.
  ///
  /// Hypervisor backends also reserve the largest allowed guest workspace;
  /// process backends execute on an already bounded dedicated filesystem.
  pub work_reserve_bytes: u64,
  /// Free bytes retained after reserving the complete event spool.
  pub state_reserve_bytes: u64,
  /// Free bytes requested from the cache filesystem by LRU scope reclamation.
  pub cache_reserve_bytes: u64,
  /// Minimum delay between disk checks while job admission is paused.
  pub disk_check_interval_seconds: u64,
}

/// Complete peak allocation reserved on each configured storage root.
///
/// Keeping this calculation beside configuration validation ensures admission
/// and overflow checks cannot drift into different policies.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct DiskReservations {
  /// Dynamic workspace allocation plus the operator's free-space margin.
  pub work_bytes: u64,
  /// Event spool and output staging plus the retained state margin.
  pub state_bytes: u64,
  /// One cache scope at its configured maximum plus the cache margin.
  pub cache_bytes: u64,
}

/// One explicitly configured OCI lifecycle implementation.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "engine", rename_all = "snake_case", deny_unknown_fields)]
pub enum OciEngineConfig {
  /// Hypervisor-isolated Linux guest supplied by Microsandbox.
  Microsandbox {
    /// Exact `msb` executable.
    executable: PathBuf,
    /// Exact libkrun firmware library.
    libkrunfw: PathBuf,
    /// Interval at which the microVM backend collects accounting samples.
    metrics_sample_interval_seconds: u64,
  },
  /// Linux OCI process isolation supplied by containerd.
  Containerd {
    /// Absolute containerd Unix socket.
    endpoint: PathBuf,
    /// Dedicated containerd namespace.
    namespace: String,
    /// Snapshotter for job root filesystems.
    snapshotter: String,
    /// OCI runtime-v2 implementation.
    runtime: String,
    /// Optional registry-host configuration root.
    #[serde(default)]
    registry_config_dir: Option<PathBuf>,
    /// Maximum descendant processes in a container.
    pids_limit: u32,
    /// Per-process `RLIMIT_NOFILE` inside the container.
    open_files_limit: u64,
  },
}

/// One operator-selected provider for execution-contract v2 isolation.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case", deny_unknown_fields)]
pub enum IsolationProviderConfig {
  /// Linux OCI process isolation supplied by containerd.
  Containerd {
    /// Stable environment identity used to partition cache results.
    environment_identity: ExecutionEnvironmentId,
    /// Absolute containerd Unix socket.
    endpoint: PathBuf,
    /// Dedicated containerd namespace.
    namespace: String,
    /// Snapshotter for job root filesystems.
    snapshotter: String,
    /// OCI runtime-v2 implementation.
    runtime: String,
    /// Optional registry-host configuration root.
    #[serde(default)]
    registry_config_dir: Option<PathBuf>,
    /// Maximum descendant processes in a container.
    pids_limit: u32,
    /// Per-process `RLIMIT_NOFILE` inside the container.
    open_files_limit: u64,
  },
  /// Apple Silicon isolation backed by one Virtualization.framework VM per workload.
  AppleVf {
    /// Stable environment identity used to partition cache results.
    environment_identity: ExecutionEnvironmentId,
    /// Exact operator-installed Apple `container` executable.
    executable: PathBuf,
    /// Per-process `RLIMIT_NOFILE` inside the workload.
    open_files_limit: u64,
  },
}

/// One operator-selected provider for execution-contract v2 virtualization.
#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "provider", rename_all = "snake_case", deny_unknown_fields)]
pub enum VirtualizationProviderConfig {
  /// Hardware-virtualized Linux guest supplied by Microsandbox.
  Microsandbox {
    /// Stable environment identity used to partition cache results.
    environment_identity: ExecutionEnvironmentId,
    /// Exact `msb` executable.
    executable: PathBuf,
    /// Exact libkrun firmware library.
    libkrunfw: PathBuf,
    /// Operator-owned directories containing retained image receipts and archives.
    #[serde(default, deserialize_with = "deserialize_archive_directories")]
    retained_image_archives: Vec<PathBuf>,
    /// Interval at which the microVM backend collects accounting samples.
    metrics_sample_interval_seconds: u64,
  },
}

fn deserialize_archive_directories<'de, D: serde::Deserializer<'de>>(input: D) -> Result<Vec<PathBuf>, D::Error> {
  #[derive(Deserialize)]
  #[serde(untagged)]
  enum Directories {
    One(PathBuf),
    Multiple(Vec<PathBuf>),
  }
  Ok(match Directories::deserialize(input)? {
    Directories::One(directory) => vec![directory],
    Directories::Multiple(directories) => directories,
  })
}

/// Startup configuration after cryptographic and filesystem validation.
#[derive(Debug)]
pub struct ValidatedConfig {
  /// Canonicalized general configuration.
  pub config: AgentConfig,
  /// Decoded server signature-verification keys.
  pub signing_keys: BTreeMap<String, VerifyingKey>,
  /// Mode-specific configuration with required values present.
  pub runtimes: Vec<ValidatedRuntimeConfig>,
}

/// Runtime configuration whose required paths and mode-specific invariants
/// have already been validated.
#[derive(Clone, Debug)]
pub enum ValidatedRuntimeConfig {
  /// Direct execution on the Agent host without an isolation claim.
  Host {
    /// Stable environment identity used to separate physical cache scopes.
    environment_identity: ExecutionEnvironmentId,
    /// Explicit clean process environment.
    environment: BTreeMap<String, String>,
  },
  /// Complete Linux Native configuration.
  Native {
    /// Canonical delegated cgroup root.
    cgroup_root: PathBuf,
    /// Canonical Bubblewrap executable.
    bubblewrap: PathBuf,
    /// Canonical extra read-only host paths.
    readonly_paths: Vec<PathBuf>,
    /// Enforced descendant-process ceiling.
    pids_limit: u32,
    /// Explicit clean process environment.
    environment: BTreeMap<String, String>,
  },
  /// Validated OCI engine configurations.
  Oci {
    /// Engines in deterministic operator order.
    engines: Vec<OciEngineConfig>,
  },
  /// Provider-neutral workload-isolation routes.
  Isolation {
    /// Providers in deterministic operator order.
    providers: Vec<IsolationProviderConfig>,
  },
  /// Provider-neutral hardware-virtualization routes.
  Virtualization {
    /// Providers in deterministic operator order.
    providers: Vec<VirtualizationProviderConfig>,
  },
}

#[derive(Debug, Error)]
/// Failure to load or validate the agent configuration.
pub enum ConfigError {
  /// The configuration file metadata could not be inspected.
  #[error("failed to inspect configuration '{path}': {source}")]
  Inspect {
    /// Configuration path being inspected.
    path: PathBuf,
    /// Underlying filesystem error.
    source: std::io::Error,
  },
  /// The configuration file exceeds the bounded parser input size.
  #[error("configuration '{path}' exceeds the {MAX_CONFIG_BYTES}-byte limit")]
  TooLarge {
    /// Configuration path that exceeded the input limit.
    path: PathBuf,
  },
  /// The configuration file contents could not be read.
  #[error("failed to read configuration '{path}': {source}")]
  Read {
    /// Configuration path being read.
    path: PathBuf,
    /// Underlying filesystem error.
    source: std::io::Error,
  },
  /// The configuration file is not valid TOML for [`AgentConfig`].
  #[error("failed to parse configuration '{path}': {source}")]
  Parse {
    /// Configuration path being parsed.
    path: PathBuf,
    /// TOML syntax or deserialization error.
    source: Box<toml::de::Error>,
  },
  #[error("invalid agent configuration: {0}")]
  /// Configuration values violate an agent invariant.
  Invalid(String),
}

impl CacheConfig {
  /// Canonicalizes cache-owned paths and validates limits and trust inputs.
  fn validate(&mut self) -> Result<(), ConfigError> {
    self
      .capacity
      .validate()
      .map_err(|error| ConfigError::Invalid(error.to_string()))?;
    if self.max_scopes == 0 {
      return invalid("cache max_scopes must be greater than zero");
    }
    if !self.allow_read && !self.allow_write {
      return invalid("cache policy must allow reading, writing, or both");
    }
    if u64::try_from(self.max_scopes)
      .ok()
      .and_then(|scopes| self.capacity.max_bytes.checked_mul(scopes))
      .is_none()
    {
      return invalid("aggregate cache capacity is not representable");
    }
    if self.request_timeout_seconds == 0
      || self.request_timeout_seconds > octa_cache_protocol::MAX_REMOTE_CACHE_REQUEST_TIMEOUT_SECONDS
    {
      return invalid("cache request timeout is outside Octa's supported bounds");
    }
    if self.max_parallel_transfers == 0
      || self.max_parallel_transfers > octa_cache_protocol::MAX_REMOTE_CACHE_PARALLEL_TRANSFERS
    {
      return invalid("cache transfer concurrency is outside Octa's supported bounds");
    }

    let mut origins = BTreeSet::new();
    for origin in &mut self.allowed_remote_origins {
      *origin = canonical_cache_origin(origin)?;
      if !origins.insert(origin.clone()) {
        return invalid("cache remote origins must not contain duplicates or equivalent origins");
      }
    }
    if let Some(certificate) = &mut self.ca_certificate_file {
      *certificate = canonical_private_trust_file("cache.ca_certificate_file", certificate)?;
    }
    for (platform, identity) in &self.native_environment_identities {
      let parsed = platform
        .parse::<PlatformSpec>()
        .map_err(|error| ConfigError::Invalid(format!("Native cache environment identity '{platform}': {error}")))?;
      octa_cache_protocol::RuntimeIdentity::native(parsed.os.into(), parsed.architecture.into(), identity)
        .map_err(|error| ConfigError::Invalid(format!("Native cache environment identity '{platform}': {error}")))?;
    }
    Ok(())
  }
}

impl AgentConfig {
  /// Calculates peak reservations for dynamically allocated workspaces.
  ///
  /// Process backends replace `work_bytes` with the explicit work reserve
  /// because their dedicated filesystem is the preallocated workspace bound.
  /// Overflow is rejected rather than silently saturated.
  pub fn disk_reservations(&self) -> Result<DiskReservations, ConfigError> {
    let work_bytes = self
      .max_workspace_bytes
      .checked_add(self.maintenance.work_reserve_bytes)
      .ok_or_else(|| ConfigError::Invalid("workspace limit plus work reserve overflows bytes".to_owned()))?;
    let state_bytes = self
      .max_spool_bytes
      .checked_add(self.diagnostics.max_total_bytes)
      .and_then(|bytes| bytes.checked_add(self.maintenance.state_reserve_bytes))
      .and_then(|bytes| bytes.checked_add(self.max_output_limits.artifact_bytes))
      .and_then(|bytes| bytes.checked_add(self.max_output_limits.report_bytes))
      .ok_or_else(|| ConfigError::Invalid("spool and output limits plus state reserve overflow bytes".to_owned()))?;
    let cache_bytes = self
      .cache
      .capacity
      .max_bytes
      .checked_add(self.maintenance.cache_reserve_bytes)
      .ok_or_else(|| ConfigError::Invalid("cache scope limit plus cache reserve overflows bytes".to_owned()))?;
    Ok(DiskReservations {
      work_bytes,
      state_bytes,
      cache_bytes,
    })
  }

  /// Reads a size-bounded TOML file without applying environmental defaults.
  pub fn load(path: &Path) -> Result<Self, ConfigError> {
    debug!(config = %path.display(), "loading agent configuration");
    let metadata = fs::metadata(path).map_err(|source| ConfigError::Inspect {
      path: path.to_owned(),
      source,
    })?;
    if metadata.len() > MAX_CONFIG_BYTES {
      return Err(ConfigError::TooLarge { path: path.to_owned() });
    }
    let contents = fs::read_to_string(path).map_err(|source| ConfigError::Read {
      path: path.to_owned(),
      source,
    })?;
    debug!(config = %path.display(), bytes = contents.len(), "read agent configuration");
    toml::from_str(&contents).map_err(|source| ConfigError::Parse {
      path: path.to_owned(),
      source: Box::new(source),
    })
  }

  /// Resolves and validates every operator-controlled trust boundary.
  pub fn validate(mut self) -> Result<ValidatedConfig, ConfigError> {
    non_empty("agent_id", &self.agent_id)?;
    if self.diagnostics.max_attempt_bytes < 1024
      || self.diagnostics.max_total_bytes < self.diagnostics.max_attempt_bytes
      || self.diagnostics.max_archives == 0
    {
      return Err(ConfigError::Invalid("diagnostic archive limits are invalid".to_owned()));
    }
    validate_server_url(&self.server_url)?;
    validate_regular_file("credential_file", &self.credential_file)?;
    validate_private_file_permissions("credential_file", &self.credential_file)?;
    self.credential_file = self
      .credential_file
      .canonicalize()
      .map_err(|error| ConfigError::Invalid(format!("credential_file: {error}")))?;
    validate_trusted_owner("credential_file", &self.credential_file)?;
    let credential_parent = self
      .credential_file
      .parent()
      .ok_or_else(|| ConfigError::Invalid("credential_file has no parent".to_owned()))?;
    validate_private_directory_permissions("credential_file parent", credential_parent)?;
    validate_trusted_directory_chain("credential_file parent", credential_parent)?;

    if let Some(certificate) = &mut self.tls_ca_certificate_file {
      *certificate = canonical_private_trust_file("tls_ca_certificate_file", certificate)?;
    }

    if self.server_signing_keys.is_empty() {
      return invalid("server_signing_keys must contain at least one key");
    }
    let signing_keys = self
      .server_signing_keys
      .iter()
      .map(|(id, encoded)| decode_signing_key(id, encoded))
      .collect::<Result<_, _>>()?;

    // Overlapping roots would let job cleanup or workspace writes reach agent
    // state, installed Octa binaries, or source-plugin executables.
    let configured_roots = [
      self.work_root.clone(),
      self.state_root.clone(),
      self.octa_release_root.clone(),
      self.source_plugins_dir.clone(),
      self.cache.root.clone(),
    ];
    let configured_reader_root = self.protected_reader.as_ref().map(|reader| reader.release_root.clone());
    let roots = [
      ("work_root", canonical_directory("work_root", &self.work_root)?),
      ("state_root", canonical_directory("state_root", &self.state_root)?),
      (
        "octa_release_root",
        canonical_directory("octa_release_root", &self.octa_release_root)?,
      ),
      (
        "source_plugins_dir",
        canonical_directory("source_plugins_dir", &self.source_plugins_dir)?,
      ),
      ("cache.root", canonical_directory("cache.root", &self.cache.root)?),
    ];
    validate_distinct_roots(&roots)?;
    self.work_root = roots[0].1.clone();
    self.state_root = roots[1].1.clone();
    self.octa_release_root = roots[2].1.clone();
    self.source_plugins_dir = roots[3].1.clone();
    self.cache.root = roots[4].1.clone();
    if let Some(reader) = &mut self.protected_reader {
      reader.validate(&roots, credential_parent)?;
    }

    let mut executable_paths = BTreeSet::new();
    let writable_roots = [
      self.work_root.as_path(),
      self.state_root.as_path(),
      self.cache.root.as_path(),
    ];
    for (product, executable) in &mut self.tool_executables {
      validate_logical_name("tool executable product", product)?;
      validate_operator_tool(
        "tool executable",
        executable,
        &writable_roots,
        &mut executable_paths,
        "tool executables must use distinct canonical paths",
      )?;
    }
    if let Some(capture) = &mut self.change_set_capture {
      if capture.executable.standalone {
        return invalid("ChangeSet capture uses its own provider contract, not a standalone tool selection");
      }
      validate_operator_tool(
        "ChangeSet capture executable",
        &mut capture.executable,
        &writable_roots,
        &mut executable_paths,
        "ChangeSet capture and tool executables must use distinct canonical paths",
      )?;
    }

    validate_private_directory_permissions("cache.root", &self.cache.root)?;
    validate_trusted_directory_chain("cache.root", &self.cache.root)?;
    self.cache.validate()?;
    if self.maintenance.disk_check_interval_seconds == 0 {
      return invalid("maintenance.disk_check_interval_seconds must be greater than zero");
    }
    self.disk_reservations()?;

    for (profile, source) in &mut self.workload_identity_profiles {
      non_empty("workload identity profile", profile)?;
      if profile.chars().any(char::is_control) {
        return invalid("workload identity profile names must not contain control characters");
      }
      *source = canonical_regular_file("workload identity source", source)?;
      if self
        .protected_reader
        .as_ref()
        .is_some_and(|reader| source.starts_with(&reader.release_root))
      {
        return invalid("protected_reader distribution must not contain workload identity tokens");
      }
      validate_private_file_permissions("workload identity source", source)?;
      validate_trusted_owner("workload identity source", source)?;
      let parent = source
        .parent()
        .ok_or_else(|| ConfigError::Invalid("workload identity source has no parent".to_owned()))?;
      canonical_directory("workload identity source parent", parent)?;
      validate_private_directory_permissions("workload identity source parent", parent)?;
      validate_trusted_directory_chain("workload identity source parent", parent)?;
      if source.starts_with(&self.work_root) {
        return invalid("workload identity sources must be outside work_root");
      }
    }

    for (name, value) in &self.labels {
      non_empty("label name", name)?;
      non_empty("label value", value)?;
    }
    let modes: BTreeSet<_> = self.enabled_runtime_modes.iter().copied().collect();
    if modes.len() != self.enabled_runtime_modes.len() {
      return invalid("enabled_runtime_modes must not contain duplicates");
    }
    if modes.contains(&RuntimeMode::Native) && !self.allow_native_execution {
      return invalid("NativeBackend requires allow_native_execution = true");
    }
    let native_runtime = if modes.contains(&RuntimeMode::Native) {
      let configured_root = self
        .native_linux_cgroup_root
        .as_deref()
        .ok_or_else(|| ConfigError::Invalid("NativeBackend requires native_linux_cgroup_root".to_owned()))?;
      let cgroup_root = canonical_directory("native_linux_cgroup_root", configured_root)?;
      self.native_linux_cgroup_root = Some(cgroup_root.clone());
      let configured_bubblewrap = self
        .native_linux_bubblewrap_executable
        .as_deref()
        .ok_or_else(|| ConfigError::Invalid("NativeBackend requires native_linux_bubblewrap_executable".to_owned()))?;
      let bubblewrap = canonical_regular_file("native_linux_bubblewrap_executable", configured_bubblewrap)?;
      self.native_linux_bubblewrap_executable = Some(bubblewrap.clone());
      self.native_linux_readonly_paths = self
        .native_linux_readonly_paths
        .iter()
        .map(|path| canonical_path("native_linux_readonly_paths", path))
        .collect::<Result<_, _>>()?;
      if self.native_linux_pids_limit == 0 {
        return invalid("native_linux_pids_limit must be greater than zero");
      }
      validate_process_environment("native_environment", &self.native_environment)?;
      Some(ValidatedRuntimeConfig::Native {
        cgroup_root,
        bubblewrap,
        readonly_paths: self.native_linux_readonly_paths.clone(),
        pids_limit: self.native_linux_pids_limit,
        environment: self.native_environment.clone(),
      })
    } else if self.native_linux_cgroup_root.is_some()
      || self.native_linux_bubblewrap_executable.is_some()
      || !self.native_linux_readonly_paths.is_empty()
      || self.native_linux_pids_limit != 0
    {
      return invalid("native Linux settings are only valid when NativeBackend is enabled");
    } else if !self.native_environment.is_empty() {
      return invalid("native_environment is only valid when NativeBackend is enabled");
    } else {
      None
    };
    let host_runtime = if self.allow_host_execution {
      if !self.allow_unrestricted_network {
        return invalid("host execution requires allow_unrestricted_network = true");
      }
      if self.host_accounting_max_entries == 0 {
        return invalid("host_accounting_max_entries must be greater than zero");
      }
      validate_process_environment("host_environment", &self.host_environment)?;
      let environment_identity = self
        .host_environment_identity
        .as_deref()
        .ok_or_else(|| ConfigError::Invalid("host execution requires host_environment_identity".to_owned()))?
        .parse::<ExecutionEnvironmentId>()
        .map_err(ConfigError::Invalid)?;
      Some(ValidatedRuntimeConfig::Host {
        environment_identity,
        environment: self.host_environment.clone(),
      })
    } else if self.host_environment_identity.is_some() || !self.host_environment.is_empty() {
      return invalid("host settings are only valid when allow_host_execution = true");
    } else {
      None
    };
    validate_oci_engines(&mut self.oci_engines, modes.contains(&RuntimeMode::Oci))?;
    validate_isolation_providers(&mut self.isolation_providers, &self.oci_engines)?;
    validate_virtualization_providers(&mut self.virtualization_providers, &self.oci_engines)?;

    let mut network_hosts = BTreeSet::new();
    for host in &self.allowed_network_hosts {
      non_empty("allowed network host", host)?;
      if host.trim() != host || host.chars().any(char::is_control) || !network_hosts.insert(host) {
        return invalid("allowed network hosts must be unique trimmed values without control characters");
      }
    }
    if let Some(permissions) = &self.factory_permissions {
      permissions
        .validate()
        .map_err(|error| ConfigError::Invalid(format!("invalid factory_permissions: {error}")))?;
    }
    for (profile, source) in &mut self.factory_credential_profiles {
      if let FactoryCredentialProfileConfig::JsonFile {
        access_check: Some(check),
        ..
      } = source
        && (!check.program.is_absolute()
          || check.arguments.len() > 32
          || check
            .arguments
            .iter()
            .any(|value| value.len() > 4096 || value.contains('\0'))
          || !(1..=120).contains(&check.timeout_seconds))
      {
        return invalid("invalid Factory credential access check");
      }
      if let FactoryCredentialProfileConfig::JsonFile { destination, .. } = source
        && (destination.is_empty()
          || destination.len() > 1024
          || destination.contains(['\\', ':'])
          || Path::new(destination)
            .components()
            .any(|part| !matches!(part, std::path::Component::Normal(_))))
      {
        return invalid("Factory credential destination must remain below private execution credentials");
      }
      let path = match source {
        FactoryCredentialProfileConfig::Variables(path) | FactoryCredentialProfileConfig::JsonFile { path, .. } => path,
      };
      if profile.is_empty()
        || profile.len() > octacity_protocol::MAX_FACTORY_WIRE_IDENTITY_BYTES
        || !profile
          .bytes()
          .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
      {
        return invalid("invalid Factory credential profile identity");
      }
      let parent = path
        .parent()
        .ok_or_else(|| ConfigError::Invalid("invalid Factory credential profile reference".to_owned()))?;
      // Inactive references are metadata only: an optional Factory dependency
      // must not be provisioned merely to start ordinary CI. Full canonical and
      // private-file validation still precedes enabling or loading credentials.
      let parent = if self.factory_permissions.is_some()
        || !path.is_absolute()
        || path
          .components()
          .any(|part| matches!(part, std::path::Component::ParentDir | std::path::Component::CurDir))
      {
        canonical_directory("Factory credential profile parent", parent)
          .map_err(|_| ConfigError::Invalid("Factory credential profile reference is invalid".to_owned()))?
      } else {
        parent.to_owned()
      };
      if roots.iter().any(|(_, root)| parent.starts_with(root))
        || configured_roots.iter().any(|root| parent.starts_with(root))
        || configured_reader_root
          .as_ref()
          .is_some_and(|root| parent.starts_with(root))
        || self
          .protected_reader
          .as_ref()
          .is_some_and(|reader| parent.starts_with(&reader.release_root))
      {
        return invalid("Factory credential profiles must be outside job and installation storage");
      }
      let name = path
        .file_name()
        .ok_or_else(|| ConfigError::Invalid("invalid Factory credential profile reference".to_owned()))?;
      *path = parent.join(name);
    }

    if self.allowed_upload_origins.is_empty() {
      return invalid("allowed_upload_origins must contain at least one origin");
    }
    let mut unique_origins = BTreeSet::new();
    for origin in &mut self.allowed_upload_origins {
      *origin = canonical_upload_origin(origin)?;
      if !unique_origins.insert(origin.clone()) {
        return invalid("allowed_upload_origins must not contain duplicates or equivalent origins");
      }
    }
    self.max_output_limits.validate().map_err(ConfigError::Invalid)?;

    if self.max_archive_entries == 0
      || self.upload_timeout_seconds == 0
      || self.max_workspace_bytes == 0
      || self.max_spool_bytes == 0
      || self.max_spool_records == 0
      || self.event_batch_max_bytes == 0
      || self.event_batch_max_records == 0
      || self.event_channel_capacity == 0
    {
      return invalid("output, workspace, spool, event batch, and channel limits must be greater than zero");
    }
    if self.coordinator_max_body_bytes == 0 || self.retry_max_attempts == 0 {
      return invalid("coordinator body and retry-attempt limits must be greater than zero");
    }
    if self.event_batch_max_records > self.max_spool_records
      || self.event_batch_max_records > octacity_protocol::MAX_EVENT_BATCH_RECORDS
      || self.event_batch_max_bytes as u64 > self.max_spool_bytes
      || self
        .event_batch_max_bytes
        .checked_add(octacity_protocol::MAX_APPEND_REQUEST_OVERHEAD_BYTES)
        .is_none_or(|maximum| maximum > self.coordinator_max_body_bytes)
    {
      return invalid("event batch limits plus protocol metadata must fit the spool and coordinator bounds");
    }
    for (name, value) in [
      ("poll_timeout_seconds", self.poll_timeout_seconds),
      (
        "coordinator_request_timeout_seconds",
        self.coordinator_request_timeout_seconds,
      ),
      (
        "retry_initial_delay_milliseconds",
        self.retry_initial_delay_milliseconds,
      ),
      ("retry_max_delay_seconds", self.retry_max_delay_seconds),
      ("heartbeat_interval_seconds", self.heartbeat_interval_seconds),
      ("lease_safety_margin_seconds", self.lease_safety_margin_seconds),
      ("graceful_cancel_timeout_seconds", self.graceful_cancel_timeout_seconds),
      ("cleanup_timeout_seconds", self.cleanup_timeout_seconds),
      ("runner_hello_timeout_seconds", self.runner_hello_timeout_seconds),
      (
        "resource_sample_interval_seconds",
        self.resource_sample_interval_seconds,
      ),
      ("resource_sample_timeout_seconds", self.resource_sample_timeout_seconds),
    ] {
      if value == 0 {
        return invalid(format!("{name} must be greater than zero"));
      }
    }
    if self.max_accounting_failures == 0 {
      return invalid("max_accounting_failures must be greater than zero");
    }
    if self.retry_initial_delay_milliseconds > self.retry_max_delay_seconds.saturating_mul(1000) {
      return invalid("retry_initial_delay_milliseconds must not exceed retry_max_delay_seconds");
    }
    if self.heartbeat_interval_seconds >= self.lease_safety_margin_seconds {
      return invalid("heartbeat_interval_seconds must be shorter than lease_safety_margin_seconds");
    }

    info!(
      agent_id = %self.agent_id,
      runtime_modes = self.enabled_runtime_modes.len(),
      "validated agent configuration"
    );
    let mut runtimes = Vec::with_capacity(
      self.enabled_runtime_modes.len()
        + usize::from(host_runtime.is_some())
        + usize::from(!self.isolation_providers.is_empty())
        + usize::from(!self.virtualization_providers.is_empty()),
    );
    if let Some(host_runtime) = host_runtime {
      runtimes.push(host_runtime);
    }
    if let Some(native_runtime) = native_runtime {
      runtimes.push(native_runtime);
    }
    if modes.contains(&RuntimeMode::Oci) {
      runtimes.push(ValidatedRuntimeConfig::Oci {
        engines: self.oci_engines.clone(),
      });
    }
    if !self.isolation_providers.is_empty() {
      runtimes.push(ValidatedRuntimeConfig::Isolation {
        providers: self.isolation_providers.clone(),
      });
    }
    if !self.virtualization_providers.is_empty() {
      runtimes.push(ValidatedRuntimeConfig::Virtualization {
        providers: self.virtualization_providers.clone(),
      });
    }
    Ok(ValidatedConfig {
      config: self,
      signing_keys,
      runtimes,
    })
  }
}

const fn default_host_accounting_max_entries() -> usize {
  1_000_000
}

#[cfg(test)]
mod tests;
