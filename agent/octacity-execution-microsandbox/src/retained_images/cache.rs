//! Read and retain verified image-cache candidates.

use std::{fs, io, path::PathBuf};

use microsandbox_image::{CachedImageMetadata, GlobalCache, ImageError};
use octacity_execution::ExecutionError;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use super::{ImageRequest, cache_io, image_error, import::layers_materialized};

pub(super) enum CacheLookup {
  Exact(CachedImageMetadata, GlobalCache),
  ByDigest(CachedImageMetadata, GlobalCache),
  // Keep the cache error for diagnostics if no retained archive can be used.
  Unavailable(Option<ExecutionError>),
}

pub(super) async fn cached_image(cache: &GlobalCache, request: &ImageRequest) -> Result<CacheLookup, ExecutionError> {
  let mut invalid_hit = false;
  let mut first_error = None;
  {
    // The metadata accessor acquires its leases asynchronously. A rejected
    // exact entry must release its operation scope before checking aliases.
    let scope = cache.operation();
    match scope.read_image_metadata_async(&request.reference).await {
      Ok(Some(metadata)) if matches_image(request, &metadata) => {
        if layers_materialized(&scope, &metadata).await? {
          return Ok(CacheLookup::Exact(metadata, scope));
        }
      }
      Ok(Some(_)) => invalid_hit = true,
      Ok(None) => (),
      Err(error) => first_error = Some(image_error(error)),
    }
  }
  if let Some(digest) = &request.digest {
    // The SDK scan returns one candidate and requires a VMDK up front. Apply
    // the same metadata and layer checks to each alias before deciding to import.
    let digest = digest.to_string();
    let mut entries = tokio::fs::read_dir(cache.manifests_dir()).await.map_err(cache_io)?;
    while let Some(entry) = entries.next_entry().await.map_err(cache_io)? {
      let path = entry.path();
      if path.extension().is_none_or(|ext| ext != "json") {
        continue;
      }
      let metadata = match read_alias(path).await {
        Ok(Some(metadata)) if metadata.manifest_digest == digest => metadata,
        Ok(_) => continue,
        Err(error) => {
          first_error.get_or_insert(error);
          continue;
        }
      };
      if !matches_image(request, &metadata) {
        invalid_hit = true;
        continue;
      }
      // SDK metadata is replaced atomically. Once read and verified, the
      // snapshot needs pins on its immutable artifacts, independent of retags.
      let scope = cache.operation();
      scope
        .lease_paths_async(scope.metadata_paths(&metadata).map_err(image_error)?)
        .await
        .map_err(image_error)?;
      if layers_materialized(&scope, &metadata).await? {
        return Ok(CacheLookup::ByDigest(metadata, scope));
      }
    }
  }
  let error = if invalid_hit {
    Some(request.integrity_failure())
  } else {
    first_error
  };
  Ok(CacheLookup::Unavailable(error))
}

async fn read_alias(path: PathBuf) -> Result<Option<CachedImageMetadata>, ExecutionError> {
  let read_path = path.clone();
  let result = tokio::task::spawn_blocking(move || -> io::Result<_> {
    if !fs::symlink_metadata(&read_path)?.is_file() {
      return Ok(None);
    }
    let file = octacity_private_fs::open_regular_file_no_follow(&read_path)?;
    Ok(serde_json::from_reader(io::BufReader::new(file)).ok())
  })
  .await
  .map_err(|error| cache_io(io::Error::other(error)))?;
  match result {
    Ok(metadata) => Ok(metadata),
    Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
    Err(source) => Err(image_error(ImageError::Cache { path, source })),
  }
}

fn matches_image(request: &ImageRequest, metadata: &CachedImageMetadata) -> bool {
  #[derive(Deserialize)]
  struct ImagePlatform<'a> {
    os: &'a str,
    architecture: &'a str,
  }
  #[derive(Deserialize)]
  struct Manifest<'a> {
    #[serde(borrow)]
    config: Blob<'a>,
    layers: Vec<Blob<'a>>,
  }
  #[derive(Deserialize)]
  #[serde(rename_all = "camelCase")]
  struct Blob<'a> {
    digest: &'a str,
    media_type: Option<&'a str>,
    size: Option<u64>,
  }
  fn digest(json: &str) -> String {
    format!("sha256:{}", hex::encode(Sha256::digest(json)))
  }
  request
    .digest
    .as_ref()
    .is_none_or(|expected| expected.to_string() == metadata.manifest_digest)
    && digest(&metadata.raw_manifest_json) == metadata.manifest_digest
    && serde_json::from_str::<Manifest<'_>>(&metadata.raw_manifest_json)
      .is_ok_and(|manifest| {
        manifest.config.digest == metadata.config_digest
          && manifest.layers.len() == metadata.layers.len()
          && manifest.layers.iter().zip(&metadata.layers).all(|(blob, layer)| {
            blob.digest == layer.digest
              && layer.media_type.as_deref().is_none_or(|kind| Some(kind) == blob.media_type)
              && layer.size_bytes.is_none_or(|size| Some(size) == blob.size)
          })
      })
    && digest(&metadata.raw_config_json) == metadata.config_digest
    && serde_json::from_str::<ImagePlatform<'_>>(&metadata.raw_config_json).is_ok_and(|config| {
      config.os == request.platform.os.to_string() && config.architecture == request.platform.arch.to_string()
    })
    // The SDK boots from the cached projection. Admit it only when the verified
    // config yields the same defaults and the same ordered uncompressed layers.
    && microsandbox_image::ImageConfig::parse(metadata.raw_config_json.as_bytes()).is_ok_and(|(config, diff_ids)| {
      diff_ids.iter().map(String::as_str).eq(metadata.layers.iter().map(|layer| layer.diff_id.as_str()))
        && comparable_defaults(config).is_ok_and(|expected| {
          comparable_defaults(metadata.config.clone()).is_ok_and(|cached| cached == expected)
        })
    })
}

fn comparable_defaults(mut config: microsandbox_image::ImageConfig) -> serde_json::Result<serde_json::Value> {
  // OCI represents these two fields as maps. Preserve the order of the
  // actual execution arrays such as environment entries and arguments.
  config.exposed_ports.sort_unstable();
  config.volumes.sort_unstable();
  serde_json::to_value(config)
}
