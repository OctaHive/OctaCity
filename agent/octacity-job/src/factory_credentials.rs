//! Operator-installed credentials selected only by signed logical identity.
use crate::{JobError, JobExecutor, StagedProtectedInputs, factory_preflight::ManagedFactoryExecution};
use octacity_protocol::MAX_FACTORY_WIRE_IDENTITY_BYTES;
use octacity_runner::{
  AuthorizedRunnerPrivateVariables, RunnerPrivateCredentialGuard, RunnerPrivateJsonFile, RunnerPrivateVariables,
};
use std::{
  collections::BTreeMap,
  fmt,
  path::{Path, PathBuf},
  process::Stdio,
  time::Duration,
};
use tokio::{
  process::Command,
  time::{Instant, timeout_at},
};
use tokio_util::sync::CancellationToken;

/// One immutable local credential installation, independent of provider format.
/// Values remain zeroing, opaque and absent from Debug and the public JobSpec.
#[derive(Clone)]
pub struct FactoryCredentialProfile {
  identity: String,
  source: CredentialSource,
  access_check: Option<CredentialAccessCheck>,
}
#[derive(Clone)]
struct CredentialAccessCheck {
  program: PathBuf,
  arguments: Vec<String>,
  timeout: Duration,
}
#[derive(Clone)]
enum CredentialSource {
  Values(RunnerPrivateVariables),
  File(PathBuf),
  JsonFile {
    path: PathBuf,
    destination: String,
    sensitive_fields: Option<Vec<String>>,
    persist_updates: bool,
  },
}
impl FactoryCredentialProfile {
  /// Freezes one bounded logical identity and its private named variables.
  pub fn new(identity: String, values: BTreeMap<String, String>) -> Result<Self, JobError> {
    let variables = RunnerPrivateVariables::new(values).map_err(|_| invalid())?;
    validate_identity(&identity)?;
    Ok(Self {
      identity,
      source: CredentialSource::Values(variables),
      access_check: None,
    })
  }
  /// Uses the current private-file installation for every newly authorized Job.
  /// No token survives file revocation or rotation in an Agent-side cache.
  pub fn from_private_file(identity: String, path: PathBuf) -> Result<Self, JobError> {
    validate_identity(&identity)?;
    RunnerPrivateVariables::from_private_file(&path).map_err(|_| invalid())?;
    Ok(Self {
      identity,
      source: CredentialSource::File(path),
      access_check: None,
    })
  }
  /// Selects one native-client login file without importing its home directory,
  /// configuration, MCP connections or API-key environment. The signed logical
  /// profile selects this installation; the workload cannot choose its path.
  pub fn from_private_json_file(
    identity: String,
    path: PathBuf,
    destination: String,
    sensitive_fields: Option<Vec<String>>,
    persist_updates: bool,
  ) -> Result<Self, JobError> {
    validate_identity(&identity)?;
    load_json(&path, &destination, sensitive_fields.as_deref()).map_err(|_| invalid())?;
    Ok(Self {
      identity,
      source: CredentialSource::JsonFile {
        path,
        destination,
        sensitive_fields,
        persist_updates,
      },
      access_check: None,
    })
  }
  /// Installs a trusted local check. Signed Jobs select its profile, never a host command.
  /// The check receives no task text, inherited secrets or shell expansion.
  pub fn with_access_check(
    mut self,
    program: PathBuf,
    arguments: Vec<String>,
    timeout: Duration,
  ) -> Result<Self, JobError> {
    if !program.is_absolute()
      || arguments.len() > 32
      || arguments.iter().any(|value| value.len() > 4096 || value.contains('\0'))
      || timeout.is_zero()
      || timeout > Duration::from_secs(120)
    {
      return Err(invalid());
    }
    self.access_check = Some(CredentialAccessCheck {
      program,
      arguments,
      timeout,
    });
    Ok(self)
  }
  fn variables(&self) -> Result<Option<RunnerPrivateVariables>, JobError> {
    match &self.source {
      CredentialSource::Values(values) => Ok(Some(values.clone())),
      CredentialSource::File(path) => RunnerPrivateVariables::from_private_file(path)
        .map(Some)
        .map_err(|_| invalid()),
      CredentialSource::JsonFile {
        path,
        destination,
        sensitive_fields,
        ..
      } => {
        load_json(path, destination, sensitive_fields.as_deref()).map_err(|_| invalid())?;
        Ok(None)
      }
    }
  }
}
fn load_json(
  path: &Path,
  destination: &str,
  fields: Option<&[String]>,
) -> Result<RunnerPrivateJsonFile, octacity_runner::RunnerSupervisionError> {
  match fields {
    Some(fields) => RunnerPrivateJsonFile::load_scoped(path, destination, fields),
    None => RunnerPrivateJsonFile::load(path, destination),
  }
}
fn validate_identity(identity: &str) -> Result<(), JobError> {
  if identity.is_empty()
    || identity.len() > MAX_FACTORY_WIRE_IDENTITY_BYTES
    || !identity
      .bytes()
      .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
  {
    return Err(invalid());
  }
  Ok(())
}
impl fmt::Debug for FactoryCredentialProfile {
  fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    formatter
      .debug_struct("FactoryCredentialProfile")
      .field("identity", &self.identity)
      .finish_non_exhaustive()
  }
}
fn invalid() -> JobError {
  JobError::Invalid("Factory credential installation is invalid".to_owned())
}
impl JobExecutor {
  /// Waits for the installed session owner without creating another task attempt or
  /// classifying contention as failed authorization. The Job deadline still applies.
  pub(super) async fn prepare_factory_credential_file(
    &self,
    intent: &ManagedFactoryExecution,
    scratch: &Path,
    deadline: Instant,
    cancellation: &CancellationToken,
  ) -> Result<Option<RunnerPrivateCredentialGuard>, JobError> {
    loop {
      crate::remaining(deadline)?;
      let preparation = match self
        .check_factory_credential_access(intent, deadline, cancellation)
        .await
      {
        Ok(()) => self.materialize_factory_credential_file(intent, scratch),
        Err(error) => Err(error),
      };
      match preparation {
        Err(JobError::FactoryPreflight(crate::FactoryPreflightError::CredentialBusy)) => {
          tokio::select! {
            _ = cancellation.cancelled() => return Err(JobError::Cancelled),
            _ = tokio::time::sleep_until(deadline.min(Instant::now() + Duration::from_secs(1))) => {}
          }
        }
        result => return result,
      }
    }
  }
  async fn check_factory_credential_access(
    &self,
    intent: &ManagedFactoryExecution,
    deadline: Instant,
    cancellation: &CancellationToken,
  ) -> Result<(), JobError> {
    let Some(profile) = intent
      .execution
      .credential_profile
      .as_ref()
      .and_then(|identity| self.factory_credential_profiles.get(identity))
    else {
      return Ok(());
    };
    let Some(check) = &profile.access_check else {
      return Ok(());
    };
    let error = || JobError::FactoryPreflight(crate::FactoryPreflightError::CredentialAccess);
    let mut command = Command::new(&check.program);
    command
      .args(&check.arguments)
      .env_clear()
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::null())
      .kill_on_drop(true);
    let group = processkit::ProcessGroup::new().map_err(|_| error())?;
    let child = group.spawn(command).map_err(|_| error())?;
    struct CheckProcess {
      child: tokio::process::Child,
      group: processkit::ProcessGroup,
    }
    impl Drop for CheckProcess {
      fn drop(&mut self) {
        let _ = self.group.kill_all();
      }
    }
    let mut process = CheckProcess { child, group };
    let stop = deadline.min(Instant::now() + check.timeout);
    let status = tokio::select! {
      _ = cancellation.cancelled() => return Err(JobError::Cancelled),
      status = timeout_at(stop, process.child.wait()) => status.map_err(|_| JobError::FactoryPreflight(crate::FactoryPreflightError::CredentialTimeout))?.map_err(|_| error())?,
    };
    // EX_TEMPFAIL is the operator check's explicit retryable-contention result.
    if status.code() == Some(75) {
      return Err(JobError::FactoryPreflight(crate::FactoryPreflightError::CredentialBusy));
    }
    if !status.success() {
      // Only the trusted checker's fixed status contract is public. Never retain
      // stdout/stderr, paths, provider messages or tokens from a failed process.
      let reason = match status.code() {
        Some(80) => crate::FactoryPreflightError::CredentialRefresh,
        Some(81) => crate::FactoryPreflightError::CredentialRateLimits,
        Some(82) => crate::FactoryPreflightError::CredentialModels,
        Some(83) => crate::FactoryPreflightError::CredentialTimeout,
        Some(84) => crate::FactoryPreflightError::CredentialClient,
        Some(85) => crate::FactoryPreflightError::CredentialSession,
        Some(86) => crate::FactoryPreflightError::CredentialSignIn,
        _ => crate::FactoryPreflightError::CredentialAccess,
      };
      return Err(JobError::FactoryPreflight(reason));
    }
    Ok(())
  }
  pub(super) fn resolve_factory_credentials(
    &self,
    intent: &ManagedFactoryExecution,
  ) -> Result<Option<RunnerPrivateVariables>, JobError> {
    let error = || JobError::FactoryPreflight(crate::FactoryPreflightError::SecretProfile);
    let Some(identity) = &intent.execution.credential_profile else {
      return Ok(None);
    };
    let mut variables = self
      .factory_credential_profiles
      .get(identity)
      .ok_or_else(error)?
      .variables()
      .map_err(|_| error())?;
    for (variable, identity) in &intent.execution.mcp_credentials {
      let profile = self
        .factory_credential_profiles
        .get(identity)
        .ok_or_else(error)?
        .variables()
        .map_err(|_| error())?
        .ok_or_else(error)?;
      variables = Some(
        variables
          .unwrap_or_default()
          .with_selected_credential(variable, &profile)
          .map_err(|_| error())?,
      );
    }
    Ok(variables)
  }
  /// Revalidates the selected native file immediately before runner setup.
  /// Its copy lives only below private Job scratch and shares Job cleanup.
  fn materialize_factory_credential_file(
    &self,
    intent: &ManagedFactoryExecution,
    scratch: &Path,
  ) -> Result<Option<RunnerPrivateCredentialGuard>, JobError> {
    let error = || JobError::FactoryPreflight(crate::FactoryPreflightError::SecretProfile);
    let Some(identity) = &intent.execution.credential_profile else {
      return Ok(None);
    };
    let profile = self.factory_credential_profiles.get(identity).ok_or_else(error)?;
    match &profile.source {
      CredentialSource::JsonFile {
        path,
        destination,
        sensitive_fields,
        persist_updates,
      } => {
        let file = load_json(path, destination, sensitive_fields.as_deref()).map_err(|_| error())?;
        if *persist_updates {
          file.publish_persistent(scratch)
        } else {
          file.publish(scratch)
        }
        .map(Some)
        .map_err(|failure| match failure {
          octacity_runner::RunnerSupervisionError::CredentialBusy => {
            JobError::FactoryPreflight(crate::FactoryPreflightError::CredentialBusy)
          }
          _ => error(),
        })
      }
      _ => Ok(None),
    }
  }
  /// Installs local profiles without copying any signed server grants or values.
  /// Repeated logical identities are ambiguous and rejected before execution.
  pub fn with_factory_credential_profiles(
    mut self,
    profiles: impl IntoIterator<Item = FactoryCredentialProfile>,
  ) -> Result<Self, JobError> {
    for profile in profiles {
      if self
        .factory_credential_profiles
        .insert(profile.identity.clone(), profile)
        .is_some()
      {
        return Err(invalid());
      }
    }
    Ok(self)
  }
  pub(super) fn authorize_factory_credentials(
    &self,
    intent: &ManagedFactoryExecution,
    staged: &StagedProtectedInputs,
  ) -> Result<Option<AuthorizedRunnerPrivateVariables>, JobError> {
    let Some(variables) = self.resolve_factory_credentials(intent)? else {
      return Ok(None);
    };
    let error = || JobError::FactoryPreflight(crate::FactoryPreflightError::SecretProfile);
    let input = intent
      .protected_inputs
      .inputs
      .iter()
      .find(|input| input.artifact_id == intent.execution.octafile_input)
      .ok_or_else(error)?;
    let path = staged.path_for_input(&input.artifact_id).map_err(|_| error())?;
    let bytes = octacity_private_fs::read_bounded_regular_file(&path, octacity_runner::MAX_MANAGED_OCTAFILE_BYTES)
      .map_err(|_| error())?;
    variables
      .authorize(input, &bytes, &intent.execution.tasks)
      .map(Some)
      .map_err(|_| error())
  }
}
