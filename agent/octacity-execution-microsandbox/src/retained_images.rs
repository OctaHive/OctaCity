//! On-demand recovery from exact local-stand image archives.

mod cache;
mod descriptor;
mod import;

use std::{
  fs, io,
  path::{Path, PathBuf},
  sync::LazyLock,
  time::Duration,
};

use microsandbox::{backend::LocalBackend, image::Image};
use microsandbox_image::{CachedImageMetadata, Digest, GlobalCache, ImageError, Platform, Reference};
use octacity_execution::{ExecutionError, ExecutionPreparationFailure as Cause};
use octacity_private_fs::{
  read_bounded_regular_file, validate_no_untrusted_write_access, validate_trusted_directory_chain,
  validate_trusted_owner,
};
use serde::Deserialize;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::{MicrosandboxEngine, backend, invalid, msb_error};
use cache::{CacheLookup, cached_image};
use import::{ArchiveImporter, repair_cached_descriptor};

#[derive(Deserialize)]
struct ArchiveLayout {
  archive: String,
  receipt: String,
  max_archive_bytes: u64,
  max_receipt_bytes: u64,
}

fn archive_layout() -> &'static ArchiveLayout {
  static LAYOUT: LazyLock<ArchiveLayout> = LazyLock::new(|| {
    serde_json::from_str(include_str!(
      "../../../deployment/local-stand/retained-image-layout.json"
    ))
    .expect("valid retained image layout")
  });
  &LAYOUT
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Receipt {
  reference: String,
}

struct ImageRequest {
  reference: Reference,
  digest: Option<Digest>,
  platform: Platform,
}

impl ImageRequest {
  fn parse(image: &str) -> Result<Self, ExecutionError> {
    let reference = image.parse::<Reference>().map_err(|error| invalid(error.to_string()))?;
    let digest = reference.digest().map(str::parse).transpose().map_err(image_error)?;
    Ok(Self {
      reference,
      digest,
      platform: Platform::host_linux(),
    })
  }

  fn integrity_failure(&self) -> ExecutionError {
    preparation_failure(
      Cause::ImageIntegrity,
      format!(
        "retained image does not match {} on {}/{}",
        self.reference, self.platform.os, self.platform.arch
      ),
    )
  }

  fn publication_reference(&self, digest: &str) -> Reference {
    if self.digest.is_some() {
      self.reference.clone()
    } else {
      self.reference.clone_with_digest(digest.to_owned())
    }
  }
}

impl MicrosandboxEngine {
  pub(super) async fn prepare_retained_image(
    &self,
    image: &str,
    deadline: Instant,
    cancellation: &CancellationToken,
  ) -> Result<(), ExecutionError> {
    if self.retained_image_archives.is_empty() {
      return Ok(());
    }
    let request = ImageRequest::parse(image)?;
    let Some(digest) = &request.digest else {
      return Ok(());
    };
    let local = self
      .backend
      .as_local()
      .ok_or_else(|| backend("retained images require a local Microsandbox backend"))?;
    let importer = ArchiveImporter {
      msb: &self.executable,
      reserve_bytes: self.retained_image_space_reserve,
      deadline,
      cancellation,
    };
    let archives = async {
      let directories = self.retained_image_archives.clone();
      let pinned = request.reference.clone_with_digest(digest.to_string());
      tokio::task::spawn_blocking(move || find_archives(&directories, &pinned))
        .await
        .map_err(io::Error::other)?
    };
    if prepare_image(local, &request, &importer, archives).await?.is_none() && self.require_cached_images {
      return Err(preparation_failure(
        Cause::ImageNotCached,
        format!("pinned image {image} has no matching retained archive"),
      ));
    }
    Ok(())
  }
}

/// Qualifies the installer's selected guest in the local cache, returning its exact reference.
///
/// A build tag selects the image to qualify from a new archive. A retained digest
/// can also be recovered from any complete local cache entry for the same content.
pub async fn prepare_installed_guest(
  home: &Path,
  msb: &Path,
  directory: &Path,
  tag: &str,
  disk_reserve: impl FnOnce(&Path) -> io::Result<u64>,
  timeout: Duration,
) -> Result<String, ExecutionError> {
  validate_trusted_directory_chain(directory).map_err(ExecutionError::Io)?;
  let declared = ImageRequest::parse(tag)?;
  let receipt = match read_receipt(&directory.join(&archive_layout().receipt)) {
    Ok(receipt) => Some(receipt),
    Err(error) if error.kind() == io::ErrorKind::NotFound => None,
    Err(error) => return Err(ExecutionError::Io(error)),
  };
  let image = receipt.as_ref().map_or(tag, |receipt| receipt.reference.as_str());
  let request = ImageRequest::parse(image)?;
  if receipt.is_some()
    && (request.digest.is_none()
      || request.reference.registry() != declared.reference.registry()
      || request.reference.repository() != declared.reference.repository())
  {
    return Err(invalid("retained guest image reference is invalid"));
  }
  let local = LocalBackend::builder().home(home).build_lazy().map_err(msb_error)?;
  let importer = ArchiveImporter {
    msb,
    reserve_bytes: disk_reserve(&local.cache_dir()).map_err(ExecutionError::Io)?,
    deadline: Instant::now()
      .checked_add(timeout)
      .ok_or_else(|| invalid("invalid image import timeout"))?,
    cancellation: &CancellationToken::new(),
  };
  let archive = directory.join(&archive_layout().archive);
  let locate = async {
    match fs::symlink_metadata(&archive) {
      Ok(_) => Ok(vec![archive.clone()]),
      Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
      Err(error) => Err(error),
    }
  };
  prepare_image(&local, &request, &importer, locate).await?.ok_or_else(|| {
    preparation_failure(
      Cause::ImageNotCached,
      format!(
        "Retained guest archive is missing and exact cached image is unavailable: {}; restore this archive before restarting the stand (image={image})",
        archive.display()
      ),
    )
  })
}

async fn prepare_image(
  local: &LocalBackend,
  request: &ImageRequest,
  importer: &ArchiveImporter<'_>,
  archives: impl std::future::Future<Output = io::Result<Vec<PathBuf>>>,
) -> Result<Option<String>, ExecutionError> {
  const PREPARING: &str = "preparing the pinned Microsandbox image";
  importer.ensure_active(PREPARING)?;
  let cache_dir = local.cache_dir();
  let cache = importer
    .within_deadline(PREPARING, async {
      GlobalCache::new_async(&cache_dir).await.map_err(image_error)
    })
    .await?;
  let cached = if request.digest.is_some() {
    importer
      .within_deadline(PREPARING, cached_image(&cache, request))
      .await?
  } else {
    // A build tag selects the SDK result from the supplied archive only.
    CacheLookup::Unavailable(None)
  };
  if let CacheLookup::Exact(metadata, scope) | CacheLookup::ByDigest(metadata, scope) = &cached {
    importer
      .within_deadline(PREPARING, repair_cached_descriptor(scope, metadata))
      .await?;
  }
  let (metadata, cache) = match cached {
    CacheLookup::Exact(..) => {
      importer.ensure_active(PREPARING)?;
      return Ok(Some(request.reference.to_string()));
    }
    CacheLookup::ByDigest(metadata, scope) => (metadata, scope),
    CacheLookup::Unavailable(error) => {
      let archives = importer
        .within_deadline(PREPARING, async { archives.await.map_err(cache_io) })
        .await?;
      let scope = cache.operation();
      let Some(metadata) = importer.restore(&cache_dir, &scope, request, &archives).await? else {
        return error.map_or(Ok(None), Err);
      };
      (metadata, scope)
    }
  };
  let reference = request.publication_reference(&metadata.manifest_digest);
  importer
    .within_deadline(
      "publishing the retained Microsandbox image",
      publish(local, &cache, &reference, metadata),
    )
    .await?;
  importer.ensure_active(PREPARING)?;
  Ok(Some(reference.to_string()))
}

async fn publish(
  local: &LocalBackend,
  cache: &GlobalCache,
  reference: &Reference,
  metadata: CachedImageMetadata,
) -> Result<(), ExecutionError> {
  cache
    .write_image_metadata_async(reference, &metadata)
    .await
    .map_err(image_error)?;
  Image::persist(local, &reference.to_string(), metadata)
    .await
    .map_err(msb_error)?;
  Ok(())
}

fn trusted_file(path: &Path) -> io::Result<fs::Metadata> {
  validate_trusted_owner(path)?;
  validate_no_untrusted_write_access(path)?;
  octacity_private_fs::open_regular_file_no_follow(path)?.metadata()
}

fn read_receipt(path: &Path) -> io::Result<Receipt> {
  validate_trusted_owner(path)?;
  validate_no_untrusted_write_access(path)?;
  let bytes = read_bounded_regular_file(path, archive_layout().max_receipt_bytes)?;
  serde_json::from_slice(&bytes).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

fn find_archives(directories: &[PathBuf], image: &Reference) -> io::Result<Vec<PathBuf>> {
  let mut archives = Vec::new();
  let mut first_error = None;
  for directory in directories {
    if let Err(error) = collect_archives(directory, image, &mut archives) {
      first_error.get_or_insert(error);
    }
  }
  if archives.is_empty()
    && let Some(error) = first_error
  {
    return Err(error);
  }
  Ok(archives)
}

fn collect_archives(directory: &Path, image: &Reference, archives: &mut Vec<PathBuf>) -> io::Result<()> {
  match validate_trusted_directory_chain(directory) {
    Ok(()) => (),
    Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
    Err(error) => return Err(error),
  }
  for work in fs::read_dir(directory)? {
    let work = work?;
    let name = work.file_name();
    let Some(name) = name.to_str() else { continue };
    if name.len() != 64
      || !name
        .bytes()
        .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
      || !work.file_type()?.is_dir()
    {
      continue;
    }
    let path = work.path();
    let receipt_path = path.join(&archive_layout().receipt);
    if validate_trusted_directory_chain(&path).is_err() {
      continue;
    }
    let Ok(receipt) = read_receipt(&receipt_path) else {
      continue;
    };
    let Ok(receipt) = receipt.reference.parse::<Reference>() else {
      continue;
    };
    if receipt.registry() != image.registry()
      || receipt.repository() != image.repository()
      || receipt.digest() != image.digest()
    {
      continue;
    }
    let archive = path.join(&archive_layout().archive);
    // The importer validates each file. Only skip copies known to be absent.
    if !matches!(fs::symlink_metadata(&archive), Err(error) if error.kind() == io::ErrorKind::NotFound) {
      archives.push(archive);
    }
  }
  Ok(())
}

fn image_error(error: ImageError) -> ExecutionError {
  msb_error(microsandbox::MicrosandboxError::Image(error))
}

fn cache_io(error: io::Error) -> ExecutionError {
  image_error(ImageError::Io(error))
}

fn preparation_failure(reason: Cause, message: String) -> ExecutionError {
  ExecutionError::Preparation {
    reason,
    source: Box::new(backend(message)),
  }
}
