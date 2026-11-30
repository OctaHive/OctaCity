//! Builds bounded host-to-guest paths and the immutable sandbox plan.

use super::*;
use octacity_execution::{FACTORY_OUTPUT_ROOT, FACTORY_SCRATCH_ROOT, FACTORY_SOURCE_ROOT};

const FACTORY_WORKSPACE_ANCHOR_DIRECTORY: &str = ".microsandbox-workspace";
const FACTORY_WORKSPACE_ANCHOR_CHILDREN: [&str; 3] = ["output", "scratch", "source"];

pub(super) fn canonical_runtime_file(name: &str, path: &Path) -> Result<PathBuf, ExecutionError> {
  if !path.is_absolute() || !path.is_file() {
    return Err(invalid(format!("{name} must be an existing absolute regular file")));
  }
  path
    .canonicalize()
    .map_err(|error| backend(format!("canonicalize {name}: {error}")))
}

pub(super) struct SandboxPlan {
  /// Stable, bounded name derived from agent and execution identities.
  pub(super) name: String,
  /// Digest-pinned OCI image reference selected by the signed job.
  pub(super) image: String,
  /// Whole-vCPU limit accepted by the Microsandbox SDK.
  pub(super) cpus: u8,
  /// Guest memory limit in whole MiB.
  pub(super) memory_mib: u32,
  /// RAM-backed capacity for writes outside the mounted job root.
  pub(super) root_tmpfs_mib: u32,
  /// Exact canonical roots used for admission and disk usage samples.
  pub(super) disk_accounting_roots: Vec<PathBuf>,
  /// Writable host roots projected into the guest with non-overlapping quotas.
  pub(super) writable_mounts: Vec<SandboxWritableMount>,
  /// Immutable host roots projected into the guest.
  pub(super) read_only_mounts: Vec<SandboxReadOnlyMount>,
  /// Fixed job-private mount point visible inside the guest.
  pub(super) guest_job_root: String,
  /// Empty host hierarchy that provides mount points below a read-only Factory root.
  pub(super) workspace_anchor: Option<PathBuf>,
  /// Workspace path below the guest job root.
  pub(super) guest_workspace: String,
  /// Fixed read-only Octa release mount point inside the guest.
  pub(super) guest_release: String,
  /// Runner executable path translated into the guest release mount.
  pub(super) guest_executable: String,
  /// Runner data directory translated into the guest workspace mount.
  pub(super) guest_data_dir: PathBuf,
  /// Optional real plugin paths translated into the guest release mount.
  pub(super) guest_plugin_projection: Option<octacity_execution::ExecutionPluginProjection>,
  /// Selector, canonical host path, and fixed guest path for each trusted tool.
  pub(super) external_executables: Vec<(String, PathBuf, String)>,
  /// Optional job-private identity source exposed read-only in the guest.
  pub(super) workload_identity: Option<PathBuf>,
  /// Optional immutable Factory input root exposed only at its canonical path.
  pub(super) protected_inputs: Option<PathBuf>,
  /// Optional Factory-wide process-tree ceiling.
  pub(super) process_limit: Option<u32>,
  /// Job-private credential directories hidden behind empty read-only mounts.
  pub(super) masked_job_directories: Vec<String>,
  /// Canonical cache mount plus the remaining VM-enforced growth quota.
  pub(super) cache: Option<SandboxCachePlan>,
}

/// One writable Microsandbox bind whose quota contributes to the Job ceiling.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SandboxWritableMount {
  /// Canonical host directory.
  pub(super) host: PathBuf,
  /// Fixed guest directory.
  pub(super) guest: String,
  /// Additional MiB this mount may allocate.
  pub(super) quota_mib: u32,
}

/// One immutable Microsandbox bind selected by signed mount policy.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SandboxReadOnlyMount {
  /// Canonical host directory.
  pub(super) host: PathBuf,
  /// Fixed guest directory.
  pub(super) guest: String,
}

/// Persistent cache projection with a Microsandbox-enforced byte boundary.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct SandboxCachePlan {
  /// Canonical host paths and semantic capacity.
  pub(super) mounts: ExecutionCacheMounts,
  /// Additional MiB the guest may allocate in the persistent scope.
  pub(super) quota_mib: u32,
}

impl SandboxPlan {
  /// Validates backend constraints and computes all guest-visible resources
  /// before creating any microVM state.
  pub(super) async fn build(
    agent_id: &str,
    runner: &RunnerProgram,
    request: &StartExecution,
  ) -> Result<Self, ExecutionError> {
    runner.validate()?;
    request.validate()?;
    let ExecutionTarget::Oci { reference, .. } = &request.root else {
      return Err(unavailable("Microsandbox execution requires an OCI root image"));
    };
    let cpus =
      u8::try_from(request.cpu_millis / 1000).map_err(|_| unavailable("Microsandbox CPU limit exceeds 255 vCPUs"))?;
    if cpus == 0 || !request.cpu_millis.is_multiple_of(1000) {
      return Err(unavailable("Microsandbox CPU limits must use whole vCPUs"));
    }
    let workspace_root = request.workspace_root.canonicalize().map_err(ExecutionError::Io)?;
    let workspace = request.workspace.canonicalize().map_err(ExecutionError::Io)?;
    let job_root = workspace
      .parent()
      .filter(|parent| parent.parent() == Some(workspace_root.as_path()))
      .ok_or_else(|| invalid("Microsandbox workspace must be inside one job-private root below work_root"))?
      .to_owned();
    let expected_workspace_name = if request.factory.is_some() {
      "source"
    } else {
      "workspace"
    };
    if workspace.file_name() != Some(std::ffi::OsStr::new(expected_workspace_name)) {
      return Err(invalid(format!(
        "Microsandbox job-private workspace must be named '{expected_workspace_name}'"
      )));
    }
    let memory_mib = exact_mib("memory", request.memory_bytes)?;
    // Keep incidental writes outside /work off disk without allowing the
    // root overlay to consume the VM's entire memory allocation.
    let root_tmpfs_mib = (memory_mib / 2).max(1);
    let job_root_limit_mib = exact_mib("writable disk", request.writable_disk_bytes)?;
    let guest_job_root = if request.factory.is_some() {
      "/workspace"
    } else {
      "/work"
    }
    .to_owned();
    let roots = writable_roots(request, &job_root, &guest_job_root)?;
    let disk_accounting_roots = if request.factory.as_ref().is_some_and(|factory| {
      factory.disk_accounting == octacity_execution::ExecutionDiskAccounting::OwnedWritableMounts
    }) {
      roots.iter().map(|(_, host)| host.clone()).collect()
    } else {
      vec![job_root.clone()]
    };
    let existing_bytes = directory_size_roots_async(disk_accounting_roots.clone()).await?;
    if existing_bytes > request.writable_disk_bytes {
      return Err(unavailable(
        "materialized job root already exceeds its writable disk limit",
      ));
    }
    let existing_mib = existing_bytes.div_ceil(MEBIBYTE);
    let remaining_quota_mib = u32::try_from(u64::from(job_root_limit_mib).saturating_sub(existing_mib))
      .map_err(|_| unavailable("Microsandbox job-root quota is not representable"))?;
    let cache = match &request.cache {
      Some(cache) => {
        let limit_mib = exact_mib("cache", cache.local_capacity.max_bytes)?;
        let existing_bytes = directory_size_async(cache.local_directory.clone()).await?;
        if existing_bytes > cache.local_capacity.max_bytes {
          return Err(unavailable(
            "persistent cache scope already exceeds its configured capacity",
          ));
        }
        let existing_mib = existing_bytes.div_ceil(MEBIBYTE);
        let quota_mib = u32::try_from(u64::from(limit_mib).saturating_sub(existing_mib))
          .map_err(|_| unavailable("Microsandbox cache quota is not representable"))?;
        Some(SandboxCachePlan {
          mounts: cache.clone(),
          quota_mib,
        })
      }
      None => None,
    };

    let guest_release = "/opt/octacity/octa".to_owned();
    let external_executables = runner
      .external_executable_projections()
      .into_iter()
      .map(|projection| {
        let destination = projection
          .destination(Path::new("/opt/octacity/tools"))
          .to_string_lossy()
          .into_owned();
        (projection.selector, projection.source, destination)
      })
      .collect();
    let guest_workspace = request.factory.as_ref().map_or_else(
      || guest_path(&guest_job_root, &job_root, &workspace),
      |factory| {
        Ok(
          if factory.workspace_anchor {
            "/workspace"
          } else if factory.source_visible {
            FACTORY_SOURCE_ROOT
          } else {
            FACTORY_SCRATCH_ROOT
          }
          .to_owned(),
        )
      },
    )?;
    let private_files = request
      .workload_identity
      .iter()
      .chain(request.cache.iter().filter_map(|cache| cache.token_file.as_ref()));
    let mut masked_job_directories = Vec::new();
    for private_file in private_files {
      if !private_file.starts_with(&job_root) {
        continue;
      }
      let directory = private_file
        .parent()
        .ok_or_else(|| invalid("job-private credential has no parent directory"))?;
      if directory == job_root || directory.starts_with(&workspace) {
        return Err(invalid(
          "job-private credentials must use a dedicated directory outside workspace",
        ));
      }
      if request.factory.is_none() {
        masked_job_directories.push(guest_path(&guest_job_root, &job_root, directory)?);
      }
    }
    masked_job_directories.sort();
    masked_job_directories.dedup();
    let read_only_mounts = request
      .factory
      .as_ref()
      .filter(|factory| factory.source_visible && factory.source_read_only)
      .map(|factory| SandboxReadOnlyMount {
        host: factory.projected_source().to_owned(),
        guest: FACTORY_SOURCE_ROOT.to_owned(),
      })
      .into_iter()
      .collect();
    if request.factory.is_some()
      && remaining_quota_mib < u32::try_from(roots.len()).expect("Factory writable-root count fits u32")
    {
      return Err(unavailable(
        "Microsandbox Factory execution requires at least one writable MiB per projected root",
      ));
    }
    let root_count = roots.len();
    // Scratch hosts runners, private dependency caches and build output. Keep
    // its share independent of the number of approved source directories.
    // All other projections share the other half; tiny Jobs still reserve at
    // least one MiB for each root. The sum remains the original growth budget.
    let scratch_quota = request.factory.as_ref().map(|_| {
      remaining_quota_mib
        .div_ceil(2)
        .min(remaining_quota_mib - u32::try_from(root_count - 1).expect("Factory writable-root count fits u32"))
    });
    let mut other_index = 0;
    let writable_mounts = roots
      .into_iter()
      .enumerate()
      .map(|(index, (guest, host))| {
        let quota_mib = match scratch_quota {
          Some(quota) if guest == FACTORY_SCRATCH_ROOT => quota,
          Some(quota) => {
            let assigned = partition_quota(remaining_quota_mib - quota, root_count - 1, other_index);
            other_index += 1;
            assigned
          }
          None => partition_quota(remaining_quota_mib, root_count, index),
        };
        SandboxWritableMount { host, guest, quota_mib }
      })
      .collect();
    let workspace_anchor = request
      .factory
      .as_ref()
      .map(|_| prepare_factory_workspace_anchor(&job_root))
      .transpose()?;
    Ok(Self {
      name: sandbox_name(agent_id, &request.execution_id),
      image: reference.clone(),
      cpus,
      memory_mib,
      root_tmpfs_mib,
      disk_accounting_roots,
      writable_mounts,
      read_only_mounts,
      guest_job_root: guest_job_root.clone(),
      workspace_anchor,
      guest_executable: guest_path(&guest_release, &runner.release_root, &runner.executable)?,
      guest_data_dir: match &request.factory {
        Some(factory) => guest_path_buf(FACTORY_SCRATCH_ROOT, &factory.scratch, &request.data_dir)?,
        None => guest_path_buf(&guest_job_root, &job_root, &request.data_dir)?,
      },
      guest_plugin_projection: runner
        .plugin_projection
        .as_ref()
        .map(|plugins| {
          Ok::<_, ExecutionError>(octacity_execution::ExecutionPluginProjection {
            directory: guest_path_buf(&guest_release, &runner.release_root, &plugins.directory)?,
            lock: guest_path_buf(&guest_release, &runner.release_root, &plugins.lock)?,
          })
        })
        .transpose()?,
      external_executables,
      workload_identity: request.workload_identity.clone(),
      protected_inputs: request.factory.as_ref().map(|factory| factory.protected_inputs.clone()),
      process_limit: request.factory.as_ref().map(|factory| factory.process_limit),
      masked_job_directories,
      cache,
      guest_workspace,
      guest_release,
    })
  }
}

fn prepare_factory_workspace_anchor(job_root: &Path) -> Result<PathBuf, ExecutionError> {
  let anchor = job_root.join(FACTORY_WORKSPACE_ANCHOR_DIRECTORY);
  ensure_private_directory(&anchor)?;
  for child in FACTORY_WORKSPACE_ANCHOR_CHILDREN {
    ensure_private_directory(&anchor.join(child))?;
  }

  let mut actual = fs::read_dir(&anchor)
    .map_err(|error| backend(format!("read Factory workspace anchor '{}': {error}", anchor.display())))?
    .map(|entry| {
      entry
        .map(|entry| entry.file_name())
        .map_err(|error| backend(format!("read Factory workspace anchor entry: {error}")))
    })
    .collect::<Result<Vec<_>, _>>()?;
  actual.sort();
  if actual != FACTORY_WORKSPACE_ANCHOR_CHILDREN {
    return Err(invalid("Factory workspace anchor contains an unexpected entry"));
  }
  anchor
    .canonicalize()
    .map_err(|error| backend(format!("canonicalize Factory workspace anchor: {error}")))
}

fn ensure_private_directory(path: &Path) -> Result<(), ExecutionError> {
  match octacity_private_fs::create_private_directory(path) {
    Ok(()) => {}
    Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
    Err(error) => {
      return Err(backend(format!(
        "create private Microsandbox directory '{}': {error}",
        path.display()
      )));
    }
  }
  let metadata = fs::symlink_metadata(path).map_err(|error| {
    backend(format!(
      "inspect private Microsandbox directory '{}': {error}",
      path.display()
    ))
  })?;
  if !metadata.is_dir() || metadata.file_type().is_symlink() {
    return Err(invalid("Microsandbox workspace anchor contains a non-directory"));
  }
  octacity_private_fs::validate_private_access(path).map_err(|error| {
    backend(format!(
      "validate private Microsandbox directory '{}': {error}",
      path.display()
    ))
  })
}

fn partition_quota(total: u32, partitions: usize, index: usize) -> u32 {
  let partitions = u32::try_from(partitions).expect("Factory writable-root count fits u32");
  let index = u32::try_from(index).expect("Factory writable-root index fits u32");
  total / partitions + u32::from(index < total % partitions)
}

pub(super) fn guest_path(guest_root: &str, host_root: &Path, host_path: &Path) -> Result<String, ExecutionError> {
  let relative = host_path
    .strip_prefix(host_root)
    .map_err(|_| invalid("mapped path is outside its host root"))?;
  let relative = relative
    .to_str()
    .ok_or_else(|| invalid("mapped host path is not UTF-8"))?
    .replace('\\', "/");
  Ok(if relative.is_empty() {
    guest_root.to_owned()
  } else {
    format!("{guest_root}/{relative}")
  })
}

pub(super) fn guest_path_buf(guest_root: &str, host_root: &Path, host_path: &Path) -> Result<PathBuf, ExecutionError> {
  guest_path(guest_root, host_root, host_path).map(PathBuf::from)
}

pub(super) fn exact_mib(name: &str, bytes: u64) -> Result<u32, ExecutionError> {
  if !bytes.is_multiple_of(MEBIBYTE) {
    return Err(unavailable(format!("Microsandbox {name} limit must use whole MiB")));
  }
  u32::try_from(bytes / MEBIBYTE).map_err(|_| unavailable(format!("Microsandbox {name} limit is too large")))
}

pub(super) fn sandbox_name(agent_id: &str, execution_id: &str) -> String {
  let mut digest = Sha256::new();
  digest.update(agent_id.as_bytes());
  digest.update([0]);
  digest.update(execution_id.as_bytes());
  format!("octacity-{}", hex::encode(digest.finalize()))
}

fn writable_roots(
  request: &StartExecution,
  job_root: &Path,
  guest_job_root: &str,
) -> Result<Vec<(String, PathBuf)>, ExecutionError> {
  let Some(factory) = &request.factory else {
    return Ok(vec![(guest_job_root.to_owned(), job_root.to_owned())]);
  };
  let mut roots = vec![
    (FACTORY_SCRATCH_ROOT.to_owned(), factory.scratch.clone()),
    (FACTORY_OUTPUT_ROOT.to_owned(), factory.output.clone()),
  ];
  if factory.source_visible && !factory.source_read_only {
    roots.insert(0, (FACTORY_SOURCE_ROOT.to_owned(), factory.source.clone()));
  }
  for path in &factory.source_writable_paths {
    roots.push((guest_path(FACTORY_SOURCE_ROOT, &factory.source, path)?, path.clone()));
  }
  Ok(roots)
}

/// Measures regular files without following symlinks outside the workspace.
pub(super) fn directory_size(root: &Path) -> Result<u64, ExecutionError> {
  let mut total = 0_u64;
  let mut pending = vec![root.to_owned()];
  while let Some(path) = pending.pop() {
    let metadata = match fs::symlink_metadata(&path) {
      Ok(metadata) => metadata,
      Err(error) if error.kind() == std::io::ErrorKind::NotFound && path != root => continue,
      Err(error) => return Err(backend(format!("inspect workspace '{}': {error}", path.display()))),
    };
    if metadata.file_type().is_symlink() {
      continue;
    }
    if metadata.is_file() {
      total = total
        .checked_add(metadata.len())
        .ok_or_else(|| backend("workspace size overflow"))?;
      continue;
    }
    if !metadata.is_dir() {
      return Err(backend(format!(
        "workspace contains unsupported special file '{}'",
        path.display()
      )));
    }
    for entry in
      fs::read_dir(&path).map_err(|error| backend(format!("read workspace '{}': {error}", path.display())))?
    {
      pending.push(
        entry
          .map_err(|error| backend(format!("read workspace entry: {error}")))?
          .path(),
      );
    }
  }
  Ok(total)
}

pub(super) async fn directory_size_async(root: PathBuf) -> Result<u64, ExecutionError> {
  directory_size_roots_async(vec![root]).await
}

pub(super) async fn directory_size_roots_async(roots: Vec<PathBuf>) -> Result<u64, ExecutionError> {
  tokio::task::spawn_blocking(move || {
    roots.iter().try_fold(0_u64, |total, root| {
      total
        .checked_add(directory_size(root)?)
        .ok_or_else(|| backend("workspace size overflow"))
    })
  })
  .await
  .map_err(|error| backend(format!("workspace accounting task failed: {error}")))?
}
