//! Plans and verifies bounded, digest-pinned downloads without running project code.

use std::{
  collections::BTreeMap,
  time::{Duration, Instant},
};

use octacity_server_domain::{NetworkHost, PipelineNodeId};
use octacity_server_factory::{
  FactoryDigest, FactoryKey, FactoryRepositoryPath, FlowPreparationFailure, ImmutableReference,
};
use octacity_server_store::{BuildEnvironmentSelection, EnvironmentPreparationContract, ProjectEnvironmentBindings};
use serde::Deserialize;

/// Safe transport error from a bounded HTTPS download.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DependencyFetchError {
  /// Transport refused an origin or redirect.
  Denied,
  /// Deadline elapsed before a complete response.
  Timeout,
  /// An established response ended before the complete body arrived.
  Interrupted,
  /// Response metadata or bytes exceeded the expected size.
  SizeMismatch,
  /// The authorized server could not supply the object.
  Unavailable,
}

/// Installed fetch authority with no access to Job credentials or commands.
#[async_trait::async_trait]
pub trait FactoryDependencyFetcher: Send + Sync {
  /// Checks the operator-installed exact origin allowlist without I/O.
  fn allows(&self, host: &NetworkHost) -> bool;
  /// Downloads one bounded body within the supplied remaining time.
  async fn fetch(&self, url: &url::Url, size_bytes: usize, timeout: Duration) -> Result<Vec<u8>, DependencyFetchError>;
}

/// Returns the exact eligible host for an uncredentialed HTTPS dependency on port 443.
pub fn dependency_https_host(url: &url::Url) -> Option<NetworkHost> {
  if url.scheme() != "https"
    || url.port_or_known_default() != Some(443)
    || !url.username().is_empty()
    || url.password().is_some()
    || url.query().is_some()
    || url.fragment().is_some()
  {
    return None;
  }
  match url.host()? {
    url::Host::Domain(host) => NetworkHost::new(host).ok(),
    url::Host::Ipv4(host) => NetworkHost::new(host.to_string()).ok(),
    url::Host::Ipv6(host) => NetworkHost::new(host.to_string()).ok(),
  }
}

/// Identity of the built-in versioned HTTPS manifest interpreter.
pub fn https_dependency_adapter() -> ImmutableReference {
  ImmutableReference::new(
    "https-sha256".parse().expect("built-in adapter key"),
    "v1".parse().expect("built-in adapter version"),
    FactoryDigest::content_sha256(b"octacity.dependencies.https-sha256.v1"),
  )
}

pub(crate) fn qualify_dependency_contract(
  contract: &EnvironmentPreparationContract,
  fetcher: Option<&dyn FactoryDependencyFetcher>,
) -> Result<(), FlowPreparationFailure> {
  qualify_dependency_sources(contract, |host| fetcher.map(|fetcher| fetcher.allows(host)))
}

fn qualify_dependency_sources(
  contract: &EnvironmentPreparationContract,
  available: impl Fn(&NetworkHost) -> Option<bool>,
) -> Result<(), FlowPreparationFailure> {
  use FlowPreparationFailure::*;
  if contract.dependency_inputs.is_empty() {
    return Ok(());
  }
  if contract.adapter.as_ref() != Some(&https_dependency_adapter()) {
    return Err(DependencyAdapterUnavailable);
  }
  for file in &contract.dependency_inputs {
    if !available(&file.source).ok_or(DependencyAdapterUnavailable)? {
      return Err(DependencySourceDenied);
    }
  }
  Ok(())
}

/// One prerequisite for presets, Flow authoring and fresh Run admission.
pub(crate) fn qualifies_project_verifier_environment(
  contract: Option<&EnvironmentPreparationContract>,
  task_digest: FactoryDigest,
  tasks: &[String],
  available: impl Fn(&NetworkHost) -> Option<bool>,
) -> bool {
  contract.is_some_and(|contract| {
    qualify_dependency_sources(contract, available).is_ok()
      && matches_dependency_invocation(
        contract,
        Some(task_digest),
        Some(&tasks.iter().map(String::as_str).collect::<Vec<_>>()),
      ) == Some(true)
  })
}

/// Compares the same installed task at readiness and preparation. Historical
/// contracts can be checked once the compiler has selected their actual tasks.
pub(crate) fn matches_dependency_invocation(
  contract: &EnvironmentPreparationContract,
  installed: Option<FactoryDigest>,
  tasks: Option<&[&str]>,
) -> Option<bool> {
  match contract.managed_task_digest {
    Some(expected) => installed.map(|digest| digest == expected),
    None => tasks.map(|tasks| {
      contract
        .execution
        .commands
        .iter()
        .map(String::as_str)
        .eq(tasks.iter().copied())
    }),
  }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LockManifest {
  version: u16,
  files: Vec<LockedDependency>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LockedDependency {
  name: FactoryKey,
  #[serde(deserialize_with = "decode_uri")]
  url: url::Url,
  pub size_bytes: usize,
  pub sha256: FactoryDigest,
}

fn decode_uri<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<url::Url, D::Error> {
  url::Url::parse(&String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
}

#[derive(Clone)]
#[cfg_attr(test, derive(Debug))]
pub(super) struct VerifiedDependency {
  pub name: FactoryKey,
  pub digest: FactoryDigest,
  pub bytes: Box<[u8]>,
}

fn read_manifest(
  fetcher: &dyn FactoryDependencyFetcher,
  source: &NetworkHost,
  bytes: &[u8],
  remaining: &mut usize,
  slots: &mut usize,
  plan: &mut BTreeMap<FactoryKey, LockedDependency>,
) -> Result<(), FlowPreparationFailure> {
  use FlowPreparationFailure::*;
  let manifest: LockManifest = serde_json::from_slice(bytes).map_err(|_| DependencyManifestInvalid)?;
  if manifest.version != 1 {
    return Err(DependencyManifestInvalid);
  }
  for file in manifest.files {
    if dependency_https_host(&file.url).as_ref() != Some(source) || !fetcher.allows(source) {
      return Err(DependencySourceDenied);
    }
    *remaining = remaining.checked_sub(file.size_bytes).ok_or(DependencyResourceLimit)?;
    *slots = slots.checked_sub(1).ok_or(DependencyResourceLimit)?;
    if plan.insert(file.name.clone(), file).is_some() {
      return Err(DependencyManifestInvalid);
    }
  }
  Ok(())
}

pub(super) async fn download_dependency(
  fetcher: &dyn FactoryDependencyFetcher,
  file: &LockedDependency,
  deadline: Instant,
) -> Result<Vec<u8>, FlowPreparationFailure> {
  use FlowPreparationFailure::*;
  let remaining = deadline.saturating_duration_since(Instant::now());
  if remaining.is_zero() {
    return Err(DependencyPreparationTimeout);
  }
  fetcher
    .fetch(&file.url, file.size_bytes, remaining)
    .await
    .map_err(|error| match error {
      DependencyFetchError::Denied => DependencySourceDenied,
      DependencyFetchError::Timeout => DependencyPreparationTimeout,
      DependencyFetchError::Interrupted => DependencyDownloadInterrupted,
      DependencyFetchError::SizeMismatch => DependencyIntegrityMismatch,
      DependencyFetchError::Unavailable => DependencyDownloadUnavailable,
    })
}

impl LockedDependency {
  pub(super) fn verify(&self, bytes: Vec<u8>, deadline: Instant) -> Result<VerifiedDependency, FlowPreparationFailure> {
    use FlowPreparationFailure::*;
    if bytes.len() != self.size_bytes || FactoryDigest::content_sha256(&bytes) != self.sha256 {
      return Err(DependencyIntegrityMismatch);
    }
    if Instant::now() >= deadline {
      return Err(DependencyPreparationTimeout);
    }
    Ok(VerifiedDependency {
      name: self.name.clone(),
      digest: self.sha256,
      bytes: bytes.into_boxed_slice(),
    })
  }
}

pub(super) type DependencyPlan = BTreeMap<PipelineNodeId, BTreeMap<FactoryKey, LockedDependency>>;

/// Available capacity after accounting for the existing protected Job and publication inputs.
#[derive(Clone, Copy)]
pub(super) struct DependencyCapacity {
  pub slots: usize,
  pub bytes: usize,
}

pub(super) fn dependency_data_limit(contract: &EnvironmentPreparationContract) -> u64 {
  contract.limits.memory_bytes.min(contract.limits.disk_bytes)
}

pub(super) fn plan_dependencies(
  fetcher: Option<&dyn FactoryDependencyFetcher>,
  selection: &BuildEnvironmentSelection,
  bindings: &ProjectEnvironmentBindings,
  lockfiles: &BTreeMap<FactoryRepositoryPath, Vec<u8>>,
  capacity: DependencyCapacity,
  new_receipt_size: Option<usize>,
) -> Result<DependencyPlan, FlowPreparationFailure> {
  use FlowPreparationFailure::*;
  let mut plans = BTreeMap::new();
  let mut slots = capacity.slots;
  let mut remaining = capacity.bytes;
  for contract in selection.contracts(bindings) {
    let (node, _, contract) = contract.map_err(|_| DependencyManifestInvalid)?;
    let declared_files = contract
      .dependency_inputs
      .iter()
      .map(|input| Ok((input, lockfiles.get(&input.path).ok_or(DependencyManifestInvalid)?)))
      .collect::<Result<Vec<_>, FlowPreparationFailure>>()?;
    let lockfile_bytes: usize = declared_files.iter().map(|(_, bytes)| bytes.len()).sum();
    // A new receipt and its packages share the disk budget, including a receipt for a prebuilt image.
    // Replayed inputs retain the original lockfile and package accounting.
    let disk = contract
      .limits
      .disk_bytes
      .checked_sub(new_receipt_size.unwrap_or(lockfile_bytes) as u64)
      .ok_or(DependencyResourceLimit)?;
    if declared_files.is_empty() {
      continue;
    }
    let fetcher = fetcher.ok_or(DependencyAdapterUnavailable)?;
    qualify_dependency_contract(contract, Some(fetcher))?;
    remaining = remaining.checked_sub(lockfile_bytes).ok_or(DependencyResourceLimit)?;
    let memory = contract
      .limits
      .memory_bytes
      .checked_sub(lockfile_bytes as u64)
      .ok_or(DependencyResourceLimit)?;
    let budget = memory.min(disk).min(remaining as u64) as usize;
    let mut node_remaining = budget;
    let mut plan = BTreeMap::new();
    for (input, bytes) in declared_files {
      read_manifest(
        fetcher,
        &input.source,
        bytes,
        &mut node_remaining,
        &mut slots,
        &mut plan,
      )?;
    }
    remaining -= budget - node_remaining;
    plans.insert(node.clone(), plan);
  }
  Ok(plans)
}

#[cfg(test)]
mod tests {
  use super::*;
  use crate::factory::admission::tests::factory_admission_tests::run_ready;
  use std::sync::Mutex;

  async fn prepare_dependency_manifest(
    fetcher: &dyn FactoryDependencyFetcher,
    source: &NetworkHost,
    lock: &[u8],
    mut limit: usize,
    window: Duration,
  ) -> Result<Vec<VerifiedDependency>, FlowPreparationFailure> {
    let mut plan = BTreeMap::new();
    let mut slots = octacity_protocol::MAX_PROTECTED_INPUTS;
    read_manifest(fetcher, source, lock, &mut limit, &mut slots, &mut plan)?;
    let deadline = Instant::now() + window;
    let mut verified = Vec::new();
    for file in plan.into_values() {
      let bytes = download_dependency(fetcher, &file, deadline).await?;
      verified.push(file.verify(bytes, deadline)?);
    }
    Ok(verified)
  }

  struct Fetcher {
    calls: Mutex<Vec<String>>,
    outcome: Result<Vec<u8>, DependencyFetchError>,
  }

  #[async_trait::async_trait]
  impl FactoryDependencyFetcher for Fetcher {
    fn allows(&self, host: &NetworkHost) -> bool {
      host.as_str() == "packages.example"
    }

    async fn fetch(&self, url: &url::Url, _: usize, _: Duration) -> Result<Vec<u8>, DependencyFetchError> {
      self.calls.lock().unwrap().push(url.to_string());
      self.outcome.clone()
    }
  }

  fn lock(entries: &[(&str, &str, &[u8])]) -> Vec<u8> {
    let files = entries
      .iter()
      .map(|(name, url, bytes)| {
        serde_json::json!({
          "name": name, "url": url, "size_bytes": bytes.len(), "sha256": FactoryDigest::content_sha256(bytes),
        })
      })
      .collect::<Vec<_>>();
    serde_json::to_vec(&serde_json::json!({"version":1,"files":files})).unwrap()
  }

  #[test]
  fn preparation_authorizes_the_whole_selection_before_any_download() {
    run_ready(async {
      let fetcher = Fetcher {
        calls: Mutex::default(),
        outcome: Ok(b"locked".to_vec()),
      };
      let lock = lock(&[
        ("allowed", "https://packages.example/valid", b"locked"),
        ("denied", "https://other.example/file", b"locked"),
      ]);
      let origin = NetworkHost::new("packages.example").unwrap();
      let result = prepare_dependency_manifest(&fetcher, &origin, &lock, 100, Duration::from_secs(3)).await;
      assert_eq!(result.unwrap_err(), FlowPreparationFailure::DependencySourceDenied);
      assert!(fetcher.calls.lock().unwrap().is_empty());
    });
  }

  #[test]
  fn preparation_returns_only_complete_digest_verified_content() {
    run_ready(async {
      let lock = lock(&[("artifact", "https://packages.example/object", b"locked")]);
      let origin = NetworkHost::new("packages.example").unwrap();
      for (outcome, reason) in [
        (
          Ok(b"forged".to_vec()),
          Some(FlowPreparationFailure::DependencyIntegrityMismatch),
        ),
        (
          Err(DependencyFetchError::Timeout),
          Some(FlowPreparationFailure::DependencyPreparationTimeout),
        ),
        (
          Err(DependencyFetchError::Interrupted),
          Some(FlowPreparationFailure::DependencyDownloadInterrupted),
        ),
        (Ok(b"locked".to_vec()), None),
      ] {
        let fetcher = Fetcher {
          calls: Mutex::default(),
          outcome,
        };
        match (
          prepare_dependency_manifest(&fetcher, &origin, &lock, 100, Duration::from_secs(3)).await,
          reason,
        ) {
          (Ok(files), None) => assert_eq!(files[0].bytes.as_ref(), b"locked"),
          (Err(actual), Some(expected)) => assert_eq!(actual, expected),
          (actual, expected) => panic!("unexpected preparation result {actual:?}, expected error {expected:?}"),
        }
        assert_eq!(*fetcher.calls.lock().unwrap(), ["https://packages.example/object"]);
      }
    });
  }

  #[test]
  fn a_disallowed_later_lockfile_prevents_earlier_jobs_from_fetching() {
    run_ready(async {
      let fetcher = Fetcher {
        calls: Mutex::default(),
        outcome: Ok(b"locked".to_vec()),
      };
      let selection: BuildEnvironmentSelection = serde_json::from_value(serde_json::json!({
        "project_policy_version":1,"nodes":{"baseline":"base","verify":"candidate"}
      }))
      .unwrap();
      let contract = |path| {
        serde_json::json!({
          "version":"v1","execution":{"commands":["test"]}, "platform":{"os":"linux","architecture":"arm64"},
          "base_image":format!("work/image@sha256:{}", "a".repeat(64)), "adapter":https_dependency_adapter(),
          "limits":{"cpu_millis":1000,"memory_bytes":10000,"disk_bytes":10000,"elapsed_millis":2000},
          "allowed_sources":["packages.example"], "dependency_inputs":[{"path":path,"source":"packages.example"}]
        })
      };
      let bindings = serde_json::from_value(
        serde_json::json!({"base":contract("base.lock"),"candidate":contract("candidate.lock")}),
      )
      .unwrap();
      let mut files = BTreeMap::from([
        (
          FactoryRepositoryPath::new("base.lock").unwrap(),
          lock(&[("a", "https://packages.example/a", b"locked")]),
        ),
        (
          FactoryRepositoryPath::new("candidate.lock").unwrap(),
          lock(&[("b", "https://other.example/b", b"locked")]),
        ),
      ]);
      let capacity = DependencyCapacity {
        slots: 10,
        bytes: 10000,
      };
      assert!(matches!(
        plan_dependencies(Some(&fetcher), &selection, &bindings, &files, capacity, None),
        Err(FlowPreparationFailure::DependencySourceDenied)
      ));
      assert!(fetcher.calls.lock().unwrap().is_empty());

      files.insert(
        FactoryRepositoryPath::new("candidate.lock").unwrap(),
        lock(&[("b", "https://packages.example/b", b"locked")]),
      );
      let plan = plan_dependencies(Some(&fetcher), &selection, &bindings, &files, capacity, None).unwrap();
      assert!(plan[&"baseline".parse::<PipelineNodeId>().unwrap()].contains_key(&"a".parse().unwrap()));
      assert!(plan[&"verify".parse::<PipelineNodeId>().unwrap()].contains_key(&"b".parse().unwrap()));
    });
  }
}
