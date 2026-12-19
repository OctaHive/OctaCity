//! Idle host maintenance performed before the agent acquires another lease.
//!
//! This module owns disk admission and local-cache reclamation. Keeping that
//! policy outside the daemon loop makes the lifecycle ordering visible: no
//! workspace is accepted until every mounted filesystem can hold all of the
//! reservations that share it.

use std::{
  collections::BTreeMap,
  path::{Path, PathBuf},
};

use octacity_cache_session::CacheSessionManager;
use octacity_config::{AgentConfig, DiskReservations};
use octacity_inventory::{
  FilesystemIdentity, FilesystemSample, HostMonitor, InventoryError, StorageFilesystems, StorageRoots,
};
use tokio_util::sync::CancellationToken;
use tracing::{info, warn};

/// Whether admission must retain room to allocate a job workspace.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum WorkspaceCapacityReservation {
  /// A process backend executes directly on its preallocated bounded filesystem.
  Preallocated,
  /// A hypervisor backend must allocate a guest volume on the host filesystem.
  Required,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct DiskPressure {
  roots: Vec<&'static str>,
  mount_point: PathBuf,
  available_bytes: u64,
  required_bytes: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct DiskRequirement {
  root: &'static str,
  filesystem: FilesystemSample,
  required_bytes: u64,
}

/// Reclaims at most one inactive cache scope and reports whether another job
/// can be admitted from the resulting filesystem snapshot.
///
/// This function deliberately performs one pass. The daemon must continue
/// polling the coordinator with `accept_jobs = false` while capacity is low so
/// drain and shutdown remain live control-plane operations.
pub(crate) async fn disk_capacity_available(
  config: &AgentConfig,
  host: &mut HostMonitor,
  cache: &CacheSessionManager,
  workspace_capacity: WorkspaceCapacityReservation,
  shutdown: CancellationToken,
) -> Result<bool, Box<dyn std::error::Error>> {
  if shutdown.is_cancelled() {
    return Ok(false);
  }
  let samples = host.sample_filesystems(StorageRoots {
    work: &config.work_root,
    state: &config.state_root,
    cache: &config.cache.root,
  })?;
  let reservations = admission_reservations(config, workspace_capacity)?;
  let (requirements, cache_filesystem) = disk_requirements(samples, reservations);
  let cache_target = required_on_filesystem(&requirements, cache_filesystem);
  let report = match cache.reclaim_inactive(cache_target, shutdown.clone()).await {
    Err(octacity_cache_session::CacheSessionError::Cancelled) if shutdown.is_cancelled() => return Ok(false),
    result => result?,
  };
  if report.removed_scopes > 0 {
    info!(
      removed_scopes = report.removed_scopes,
      initial_free_bytes = report.initial_free_bytes,
      final_free_bytes = report.final_free_bytes,
      "reclaimed inactive cache scopes under disk pressure"
    );
    // Poll once without accepting jobs before another potentially expensive
    // pass. This bounds maintenance work between control-plane observations.
    return Ok(false);
  }
  let pressure = disk_pressure(requirements);
  if !pressure.is_empty() {
    warn!(?pressure, "disk pressure paused job admission");
  }
  Ok(pressure.is_empty())
}

fn admission_reservations(
  config: &AgentConfig,
  workspace_capacity: WorkspaceCapacityReservation,
) -> Result<DiskReservations, octacity_config::ConfigError> {
  let mut reservations = config.disk_reservations()?;
  if workspace_capacity == WorkspaceCapacityReservation::Preallocated {
    reservations.work_bytes = config.maintenance.work_reserve_bytes;
  }
  Ok(reservations)
}

fn disk_requirements(
  samples: StorageFilesystems,
  reservations: DiskReservations,
) -> (Vec<DiskRequirement>, FilesystemIdentity) {
  let cache_identity = samples.cache.identity;
  let requirements = vec![
    DiskRequirement {
      root: "work",
      filesystem: samples.work,
      required_bytes: reservations.work_bytes,
    },
    DiskRequirement {
      root: "state",
      filesystem: samples.state,
      required_bytes: reservations.state_bytes,
    },
    DiskRequirement {
      root: "cache",
      filesystem: samples.cache,
      required_bytes: reservations.cache_bytes,
    },
  ];
  (requirements, cache_identity)
}

fn required_on_filesystem(requirements: &[DiskRequirement], filesystem: FilesystemIdentity) -> u64 {
  sum_for_filesystem(
    requirements
      .iter()
      .map(|requirement| (requirement.filesystem.identity, requirement.required_bytes)),
    filesystem,
  )
}

fn sum_for_filesystem(
  requirements: impl IntoIterator<Item = (FilesystemIdentity, u64)>,
  filesystem: FilesystemIdentity,
) -> u64 {
  requirements
    .into_iter()
    .filter(|(identity, _)| *identity == filesystem)
    .fold(0_u64, |total, (_, bytes)| total.saturating_add(bytes))
}

pub(crate) fn configured_disk_reserves(config: &AgentConfig) -> [(&Path, u64); 3] {
  [
    (&config.work_root, config.maintenance.work_reserve_bytes),
    (&config.state_root, config.maintenance.state_reserve_bytes),
    (&config.cache.root, config.maintenance.cache_reserve_bytes),
  ]
}

/// Preserve only the configured margins sharing the resolved import destination.
pub(crate) fn retained_image_reserve(roots: [(&Path, u64); 3], destination: &Path) -> Result<u64, InventoryError> {
  let destination = FilesystemIdentity::containing(destination)?;
  let [work, state, cache] = roots.map(|(root, bytes)| FilesystemIdentity::containing(root).map(|id| (id, bytes)));
  Ok(sum_for_filesystem([work?, state?, cache?], destination))
}

fn disk_pressure(requirements: Vec<DiskRequirement>) -> Vec<DiskPressure> {
  let mut pools = BTreeMap::<FilesystemIdentity, DiskPressure>::new();
  for requirement in requirements {
    let pool = pools
      .entry(requirement.filesystem.identity)
      .or_insert_with(|| DiskPressure {
        roots: Vec::new(),
        mount_point: requirement.filesystem.mount_point,
        available_bytes: requirement.filesystem.available_bytes,
        required_bytes: 0,
      });
    pool.roots.push(requirement.root);
    pool.available_bytes = pool.available_bytes.min(requirement.filesystem.available_bytes);
    pool.required_bytes = pool.required_bytes.saturating_add(requirement.required_bytes);
  }
  pools
    .into_values()
    .filter(|pool| pool.available_bytes < pool.required_bytes)
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn filesystem_identity(value: u64) -> FilesystemIdentity {
    #[cfg(unix)]
    {
      FilesystemIdentity::UnixDevice(value)
    }
    #[cfg(windows)]
    {
      FilesystemIdentity::WindowsVolume(value as u32)
    }
  }

  fn requirement(root: &'static str, identity: u64, mount: &str, available: u64, required: u64) -> DiskRequirement {
    DiskRequirement {
      root,
      filesystem: FilesystemSample {
        identity: filesystem_identity(identity),
        mount_point: PathBuf::from(mount),
        available_bytes: available,
      },
      required_bytes: required,
    }
  }

  #[test]
  fn adds_reservations_that_share_one_mounted_filesystem() {
    let separate = vec![
      requirement("work", 1, "/work", 2, 2),
      requirement("state", 2, "/state", 3, 3),
      requirement("cache", 3, "/cache", 1, 1),
    ];
    assert!(disk_pressure(separate).is_empty());

    let shared = vec![
      requirement("work", 1, "/bind/work", 4, 2),
      requirement("state", 1, "/bind/state", 4, 3),
      requirement("cache", 2, "/cache", 0, 1),
    ];
    assert_eq!(required_on_filesystem(&shared, filesystem_identity(1)), 5);
    let pressure = disk_pressure(shared);
    assert_eq!(pressure.len(), 2);
    assert_eq!(pressure[0].roots, vec!["work", "state"]);
    assert_eq!(pressure[1].roots, vec!["cache"]);
  }

  #[test]
  fn retained_image_import_keeps_only_the_manual_reserves_on_its_volume() {
    let (work, state, cache) = (filesystem_identity(1), filesystem_identity(2), filesystem_identity(3));
    let reservations = [(work, 4096), (state, 512), (cache, 1024)];
    assert_eq!(sum_for_filesystem(reservations, state), 512);
    assert_eq!(
      sum_for_filesystem([(work, 4096), (state, 512), (state, 1024)], state),
      1536
    );
    assert_eq!(
      sum_for_filesystem([(state, 4096), (state, 512), (state, 1024)], state),
      5632
    );
    assert_eq!(sum_for_filesystem(reservations, filesystem_identity(4)), 0);
  }

  #[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", target_arch = "aarch64")
  ))]
  #[test]
  fn preallocated_workspace_capacity_is_not_reserved_twice() {
    let fixture = crate::composition::tests::installed_agent_fixture("https://coordinator.example");
    let mut config = AgentConfig::load(&fixture.config).unwrap();
    config.max_workspace_bytes = 1_073_741_824;
    config.maintenance.work_reserve_bytes = 0;
    let available = 950_214_656;

    let preallocated = admission_reservations(&config, WorkspaceCapacityReservation::Preallocated).unwrap();
    let dynamic = admission_reservations(&config, WorkspaceCapacityReservation::Required).unwrap();

    assert!(
      disk_pressure(vec![requirement(
        "work",
        1,
        "/work",
        available,
        preallocated.work_bytes
      )])
      .is_empty()
    );
    assert_eq!(
      disk_pressure(vec![requirement("work", 1, "/work", available, dynamic.work_bytes)])[0].required_bytes,
      config.max_workspace_bytes
    );
  }

  #[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", target_arch = "aarch64")
  ))]
  #[test]
  fn accounts_for_output_staging_and_cache_growth() {
    let fixture = crate::composition::tests::installed_agent_fixture("https://coordinator.example");
    let config = AgentConfig::load(&fixture.config).unwrap();
    let mut host = HostMonitor::new(config.work_root.clone(), config.state_root.clone(), false).unwrap();
    let samples = host
      .sample_filesystems(StorageRoots {
        work: &config.work_root,
        state: &config.state_root,
        cache: &config.cache.root,
      })
      .unwrap();
    let (requirements, _) = disk_requirements(samples, config.disk_reservations().unwrap());
    let state = requirements
      .iter()
      .find(|requirement| requirement.root == "state")
      .unwrap();
    assert_eq!(
      state.required_bytes,
      config.max_spool_bytes
        + config.diagnostics.max_total_bytes
        + config.max_output_limits.artifact_bytes
        + config.max_output_limits.report_bytes
        + config.maintenance.state_reserve_bytes
    );
    let cache = requirements
      .iter()
      .find(|requirement| requirement.root == "cache")
      .unwrap();
    assert_eq!(
      cache.required_bytes,
      config.cache.capacity.max_bytes + config.maintenance.cache_reserve_bytes
    );
  }

  #[cfg(any(
    all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")),
    all(target_os = "macos", target_arch = "aarch64")
  ))]
  #[tokio::test]
  async fn cancelled_admission_does_not_start_reclamation() {
    let _guard = crate::composition::tests::component_graph_guard().await;
    let fixture = crate::composition::tests::installed_agent_fixture("https://coordinator.example");
    let mut components = crate::composition::Components::load(&fixture.config).await.unwrap();
    components.validated.config.maintenance.cache_reserve_bytes = u64::MAX;
    let shutdown = CancellationToken::new();
    shutdown.cancel();

    assert!(
      !disk_capacity_available(
        &components.validated.config,
        &mut components.host,
        components.cache.as_ref(),
        components.workspace_capacity_reservation,
        shutdown,
      )
      .await
      .unwrap()
    );
  }
}
