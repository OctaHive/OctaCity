//! Isolated extraction and publication of a verified retained guest.

use std::{
  fs,
  path::{Path, PathBuf},
  process::Stdio,
};

use microsandbox::backend::LocalBackend;
use microsandbox_image::{CachedImageMetadata, Digest, GlobalCache};
use octacity_execution::{ExecutionError, ExecutionPreparationFailure as Cause};
use tokio::{io::AsyncReadExt as _, process::Command, time::Instant};
use tokio_util::sync::CancellationToken;

use super::{
  ImageRequest, archive_layout,
  cache::{CacheLookup, cached_image},
  cache_io,
  descriptor::descriptor_matches,
  image_error, preparation_failure,
};
use crate::before_deadline;

pub(super) struct ArchiveImporter<'a> {
  pub msb: &'a Path,
  pub reserve_bytes: u64,
  pub deadline: Instant,
  pub cancellation: &'a CancellationToken,
}

enum CopyError {
  Rejected(ExecutionError),
  InsufficientSpace(ExecutionError),
  Abort(ExecutionError),
}

impl From<ExecutionError> for CopyError {
  fn from(error: ExecutionError) -> Self {
    Self::Abort(error)
  }
}

impl ArchiveImporter<'_> {
  pub fn ensure_active(&self, operation: &'static str) -> Result<(), ExecutionError> {
    if self.cancellation.is_cancelled() {
      return Err(ExecutionError::Cancelled);
    }
    if Instant::now() >= self.deadline {
      return Err(ExecutionError::TimedOut { operation });
    }
    Ok(())
  }

  pub(super) async fn within_deadline<T>(
    &self,
    operation: &'static str,
    future: impl std::future::Future<Output = Result<T, ExecutionError>>,
  ) -> Result<T, ExecutionError> {
    self.ensure_active(operation)?;
    before_deadline(self.deadline, self.cancellation, operation, future).await?
  }

  pub async fn restore(
    &self,
    cache_dir: &Path,
    cache: &GlobalCache,
    request: &ImageRequest,
    archives: &[PathBuf],
  ) -> Result<Option<CachedImageMetadata>, ExecutionError> {
    let mut first_error = None;
    let mut space_error = None;
    for archive in archives {
      match self.restore_copy(cache_dir, cache, request, archive).await {
        Ok(metadata) => return Ok(Some(metadata)),
        Err(CopyError::Rejected(error)) => {
          first_error.get_or_insert(error);
        }
        Err(CopyError::InsufficientSpace(error)) => {
          space_error.get_or_insert(error);
        }
        Err(CopyError::Abort(error)) => return Err(error),
      }
    }
    space_error.or(first_error).map_or(Ok(None), Err)
  }

  async fn restore_copy(
    &self,
    cache_dir: &Path,
    cache: &GlobalCache,
    request: &ImageRequest,
    archive: &Path,
  ) -> Result<CachedImageMetadata, CopyError> {
    const OPERATION: &str = "importing the retained Microsandbox image";
    self.ensure_active(OPERATION)?;
    let size = super::trusted_file(archive)
      .map_err(|error| CopyError::Rejected(cache_io(error)))?
      .len();
    let failure = |message| preparation_failure(Cause::ImageCache, message);
    if size > archive_layout().max_archive_bytes {
      return Err(CopyError::Rejected(failure(
        "retained image archive exceeds its size bound".to_owned(),
      )));
    }
    let available = fs4::available_space(cache_dir).map_err(cache_io)?;
    let required = size.saturating_add(self.reserve_bytes);
    if available < required {
      return Err(CopyError::InsufficientSpace(failure(format!(
        "Insufficient disk space for retained guest image import: available={available} bytes; required={required} bytes (archive={size}, Agent reserves={}); cache={}",
        self.reserve_bytes,
        cache_dir.display()
      ))));
    }
    tracing::info!(image = %request.reference, "restoring Microsandbox image from a retained archive");
    let staging = tempfile::Builder::new()
      .prefix(".retained-image-")
      .tempdir_in(cache_dir)
      .map_err(cache_io)?;
    let config = staging.path().join("config.json");
    let staged = LocalBackend::builder()
      .config_path(&config)
      .home(staging.path())
      .build_lazy()
      .map_err(crate::msb_error)?;
    let staged_cache_dir = staged.cache_dir();
    if staged.config().home() != staging.path() || !staged_cache_dir.starts_with(staging.path()) {
      return Err(failure("Microsandbox policy redirects the retained image staging cache".to_owned()).into());
    }
    let mut command = Command::new(self.msb);
    command
      .args(["image", "load", "--input"])
      .arg(archive)
      // Docker exports by digest can have no tags. This alias is local to
      // staging; the manifest is still checked before anything is promoted.
      .arg("--tag")
      .arg(request.reference.to_string())
      .env_clear()
      .env("MSB_HOME", staging.path())
      .env("MSB_CONFIG_PATH", config)
      .stdin(Stdio::null())
      .stdout(Stdio::null())
      .stderr(Stdio::piped())
      .kill_on_drop(true);
    #[cfg(windows)]
    if let Some(system_root) = std::env::var_os("SystemRoot") {
      command.env("SystemRoot", system_root);
    }
    self.ensure_active(OPERATION)?;
    let mut child = command.spawn().map_err(cache_io)?;
    let mut stderr = child.stderr.take().expect("piped importer stderr");
    let mut diagnostic = Vec::new();
    let read = async {
      // Only a bounded prefix is needed to recognize the SDK's disk error.
      (&mut stderr).take(16 * 1024).read_to_end(&mut diagnostic).await?;
      tokio::io::copy(&mut stderr, &mut tokio::io::sink()).await
    };
    let waited = async { tokio::try_join!(child.wait(), read).map(|(status, _)| status) };
    let status = match before_deadline(self.deadline, self.cancellation, OPERATION, waited).await {
      Ok(Ok(status)) => status,
      Ok(Err(error)) => {
        child.kill().await.map_err(cache_io)?;
        return Err(cache_io(error).into());
      }
      Err(error) => {
        // Reap the only archive writer before removing staging or returning the Job.
        child.kill().await.map_err(cache_io)?;
        return Err(error.into());
      }
    };
    if !status.success() {
      if String::from_utf8_lossy(&diagnostic)
        .to_ascii_lowercase()
        .contains("no space left on device")
      {
        let available = fs4::available_space(cache_dir).map_err(cache_io)?;
        return Err(CopyError::InsufficientSpace(failure(format!(
          "Retained guest image import ran out of disk space: available_now={available} bytes; cache={}",
          cache_dir.display()
        ))));
      }
      return Err(CopyError::Rejected(preparation_failure(
        Cause::ImagePreparation,
        format!("Microsandbox could not import the retained image ({status})"),
      )));
    }
    let staged_cache = GlobalCache::new(&staged_cache_dir).map_err(image_error)?;
    let metadata = match self
      .within_deadline(OPERATION, cached_image(&staged_cache, request))
      .await?
    {
      CacheLookup::Exact(metadata, _) | CacheLookup::ByDigest(metadata, _) => metadata,
      CacheLookup::Unavailable(error) => {
        return Err(CopyError::Rejected(
          error.unwrap_or_else(|| request.integrity_failure()),
        ));
      }
    };
    self
      .within_deadline(
        "publishing the retained Microsandbox filesystem",
        promote_artifacts(cache, &staged_cache, &metadata),
      )
      .await?;
    Ok(metadata)
  }
}

pub(super) async fn layers_materialized(
  cache: &GlobalCache,
  metadata: &CachedImageMetadata,
) -> Result<bool, ExecutionError> {
  let (manifest, layers) = image_extents(metadata)?;
  let cache = cache.clone();
  tokio::task::spawn_blocking(move || cache.is_fsmeta_materialized(&manifest) && cache.all_layers_materialized(&layers))
    .await
    .map_err(|error| cache_io(std::io::Error::other(error)))
}

pub(super) async fn repair_cached_descriptor(
  cache: &GlobalCache,
  metadata: &CachedImageMetadata,
) -> Result<(), ExecutionError> {
  let (manifest, layers) = image_extents(metadata)?;
  let descriptor = cache.vmdk_path(&manifest);
  let mut files = vec![cache.fsmeta_erofs_path(&manifest)];
  files.extend(layers.iter().map(|layer| cache.layer_erofs_path(layer)));
  let current = tokio::task::spawn_blocking(move || descriptor_matches(&descriptor, &files))
    .await
    .map_err(|error| cache_io(std::io::Error::other(error)))?
    .map_err(cache_io)?;
  if !current {
    cache
      .rewrite_vmdk_async(&manifest, &layers)
      .await
      .map_err(image_error)?;
  }
  Ok(())
}

async fn promote_artifacts(
  cache: &GlobalCache,
  staging: &GlobalCache,
  metadata: &CachedImageMetadata,
) -> Result<(), ExecutionError> {
  let (manifest, layers) = image_extents(metadata)?;
  let _leases = cache
    .lease_paths_async(cache.metadata_paths(metadata).map_err(image_error)?)
    .await
    .map_err(image_error)?;
  // Move immutable EROFS files on the same filesystem. The VMDK contains absolute
  // extent paths, so the SDK must build a descriptor in the destination cache.
  if !cache.is_fsmeta_materialized(&manifest) {
    fs::rename(staging.fsmeta_erofs_path(&manifest), cache.fsmeta_erofs_path(&manifest)).map_err(cache_io)?;
  }
  for layer in &layers {
    if !cache.is_layer_materialized(layer) {
      fs::rename(staging.layer_erofs_path(layer), cache.layer_erofs_path(layer)).map_err(cache_io)?;
    }
  }
  cache.rewrite_vmdk_async(&manifest, &layers).await.map_err(image_error)
}

fn image_extents(metadata: &CachedImageMetadata) -> Result<(Digest, Vec<Digest>), ExecutionError> {
  let manifest = metadata.manifest_digest.parse().map_err(image_error)?;
  let layers = metadata
    .layers
    .iter()
    .map(|layer| layer.diff_id.parse())
    .collect::<Result<_, _>>()
    .map_err(image_error)?;
  Ok((manifest, layers))
}
