use super::*;
use microsandbox::image::Image;
use microsandbox_image::GlobalCache;
#[cfg(unix)]
use microsandbox_image::{PullOptions, Registry};
use octacity_execution::ExecutionPreparationFailure as Cause;
use serde_json::json;

async fn prepare(engine: &MicrosandboxEngine, image: &str) -> Result<(), ExecutionError> {
  engine
    .prepare_retained_image(
      image,
      Instant::now() + Duration::from_secs(30),
      &CancellationToken::new(),
    )
    .await
}

const REPOSITORY: &str = "local.octacity/factory-delivery";
const ARCHIVE_NAME: &str = "image.docker.tar";

#[cfg(unix)]
fn install_import_fixture(engine: &MicrosandboxEngine) {
  use std::os::unix::fs::PermissionsExt as _;

  let executable = std::env::current_exe().unwrap();
  let escaped = executable.to_str().unwrap().replace('\'', "'\\''");
  fs::write(
    &engine.executable,
    format!("#!/bin/sh\nexport TEST_RETAINED_ARCHIVE=\"$4\" TEST_RETAINED_TAG=\"$6\"\nexec '{escaped}' --ignored --exact tests::retained_images::load_fixture_in_msb_home\n"),
  ).unwrap();
  fs::set_permissions(&engine.executable, fs::Permissions::from_mode(0o700)).unwrap();
}

// The command boundary is the pinned msb CLI in production. The fixture uses
// the same SDK loader in an isolated process and needs no virtualization host.
#[cfg(unix)]
#[tokio::test]
#[ignore = "spawned by the retained archive integration fixture"]
async fn load_fixture_in_msb_home() {
  let archive = PathBuf::from(std::env::var_os("TEST_RETAINED_ARCHIVE").unwrap());
  let home = PathBuf::from(std::env::var_os("MSB_HOME").unwrap());
  let local = LocalBackend::builder().home(home).build_lazy().unwrap();
  let tags = std::env::var("TEST_RETAINED_TAG").ok().filter(|tag| !tag.is_empty());
  Image::load_local(&local, &archive, tags.into_iter().collect())
    .await
    .unwrap();
}

fn append<W: std::io::Write>(archive: &mut tar::Builder<W>, path: &str, bytes: &[u8]) {
  let mut header = tar::Header::new_gnu();
  header.set_mode(0o644);
  header.set_size(bytes.len() as u64);
  archive.append_data(&mut header, path, bytes).unwrap();
}

fn retained_archive(path: &Path, tag: &str, contents: &[u8]) {
  retained_archive_with_defaults(path, tag, contents, json!({}));
}

fn retained_archive_with_defaults(path: &Path, tag: &str, contents: &[u8], defaults: serde_json::Value) {
  let mut layer = tar::Builder::new(Vec::new());
  append(&mut layer, "fixture", contents);
  let layer = layer.into_inner().unwrap();
  let architecture = match test_capability().platform.architecture {
    ExecutionArchitecture::Arm64 => "arm64",
    _ => "amd64",
  };
  let config = json!({
    "os": "linux", "architecture": architecture, "config": defaults,
    "rootfs": {"type": "layers", "diff_ids": [format!("sha256:{}", hex::encode(Sha256::digest(&layer)))]}
  });
  let tags = if tag.is_empty() { Vec::new() } else { vec![tag] };
  let manifest = json!([{
    "Config": "config.json", "RepoTags": tags, "Layers": ["layer.tar"]
  }]);
  let mut archive = tar::Builder::new(fs::File::create(path).unwrap());
  append(&mut archive, "manifest.json", &serde_json::to_vec(&manifest).unwrap());
  append(&mut archive, "config.json", &serde_json::to_vec(&config).unwrap());
  append(&mut archive, "layer.tar", &layer);
  archive.finish().unwrap();
}

fn receipt(directory: &Path, reference: &str) {
  fs::write(
    directory.join("image.json"),
    json!({"reference": reference}).to_string(),
  )
  .unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn restores_the_pinned_archive_only_on_demand_and_reuses_the_warm_cache() {
  use std::os::unix::fs::PermissionsExt as _;

  let Some(platform) = GUEST_PLATFORM else { return };
  let root = tempfile::tempdir().unwrap();
  let state_root = root.path().join("agent");
  fs::create_dir(&state_root).unwrap();
  let archives = root.path().canonicalize().unwrap().join("delivery-guest");
  let selected = archives.join("a".repeat(64));
  let other = archives.join("b".repeat(64));
  fs::create_dir_all(&selected).unwrap();
  fs::create_dir_all(&other).unwrap();
  let tag = format!("{REPOSITORY}:retained");
  // Docker archives saved by digest can have no tags. The receipt and verified
  // manifest still suffice to recover this image.
  retained_archive(&selected.join(ARCHIVE_NAME), "", b"retained Delivery guest");
  // Obtain the installed digest the same way historical archive receipts did.
  let original = LocalBackend::builder()
    .home(root.path().join("original"))
    .build_lazy()
    .unwrap();
  let saved = Image::load_local(&original, &selected.join(ARCHIVE_NAME), vec![tag.clone()])
    .await
    .unwrap();
  let reference = format!("{REPOSITORY}@{}", saved[0].manifest_digest().unwrap());
  receipt(&selected, &reference);
  let tagged = format!("{REPOSITORY}:manual@{}", saved[0].manifest_digest().unwrap());
  let unavailable = format!("{REPOSITORY}@sha256:{}", "c".repeat(64));
  receipt(&other, &unavailable);
  let engine = MicrosandboxEngine::new(engine_config(
    root.path(),
    "agent-1",
    &state_root,
    root.path(),
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![archives]);
  install_import_fixture(&engine);
  let local = engine.backend.as_local().unwrap();
  let parsed = tagged.parse().unwrap();
  let cache = GlobalCache::new(&local.cache_dir()).unwrap();
  assert!(
    Registry::pull_cached_async(&cache, &parsed, &PullOptions::default())
      .await
      .unwrap()
      .is_none()
  );
  let unrelated = cache.image_metadata_path(&unavailable.parse().unwrap());
  fs::write(&unrelated, b"{}").unwrap();
  fs::set_permissions(&unrelated, fs::Permissions::from_mode(0o000)).unwrap();
  let restored = prepare(&engine, &tagged).await;
  fs::remove_file(unrelated).unwrap();
  restored.expect("an unreadable unrelated alias must not block archive recovery");
  assert!(
    Registry::pull_cached_async(&cache, &parsed, &PullOptions::default())
      .await
      .unwrap()
      .is_some()
  );

  fs::remove_file(selected.join(ARCHIVE_NAME)).unwrap();
  fs::remove_file(selected.join("image.json")).unwrap();
  prepare(&engine, &reference).await.unwrap();
  let error = prepare(&engine, &unavailable).await.unwrap_err();
  assert_eq!(error.preparation_failure(), Some(Cause::ImageNotCached));
  assert!(error.to_string().contains(&unavailable));

  retained_archive(&other.join(ARCHIVE_NAME), &tag, b"retained Delivery guest");
  let error = prepare(&engine, &unavailable).await.unwrap_err();
  assert_eq!(error.preparation_failure(), Some(Cause::ImageIntegrity));
  assert!(error.to_string().contains(&unavailable));
  assert!(
    Registry::pull_cached_async(&cache, &unavailable.parse().unwrap(), &PullOptions::default())
      .await
      .unwrap()
      .is_none()
  );
}

#[tokio::test]
async fn refuses_a_cache_hit_for_a_different_manifest() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![root.join("archives")]);
  let local = engine.backend.as_local().unwrap();
  let archive = root.join(ARCHIVE_NAME);
  let pinned = format!("{REPOSITORY}@sha256:{}", "a".repeat(64));
  retained_archive(&archive, &format!("{REPOSITORY}:original"), b"fixture");
  Image::load_local(local, &archive, vec![pinned.clone()]).await.unwrap();

  let error = prepare(&engine, &pinned).await.unwrap_err();
  assert_eq!(error.preparation_failure(), Some(Cause::ImageIntegrity));
}

#[tokio::test]
async fn refuses_cached_runtime_metadata_that_disagrees_with_the_pinned_image() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![root.join("archives")]);
  let local = engine.backend.as_local().unwrap();
  let archive = root.join(ARCHIVE_NAME);
  let tag = format!("{REPOSITORY}:original");
  retained_archive(&archive, &tag, b"fixture");
  let loaded = Image::load_local(local, &archive, Vec::new()).await.unwrap();
  let pinned = format!("{REPOSITORY}@{}", loaded[0].manifest_digest().unwrap());
  let cache = GlobalCache::new(&local.cache_dir()).unwrap();
  let reference = tag.parse().unwrap();
  let verified = cache.read_image_metadata(&reference).unwrap().unwrap();
  let mut stale = verified.clone();
  stale.config.working_dir = Some("/stale-working-directory".to_owned());
  cache.write_image_metadata_async(&reference, &stale).await.unwrap();
  assert_eq!(
    prepare(&engine, &pinned).await.unwrap_err().preparation_failure(),
    Some(Cause::ImageIntegrity)
  );

  let mut stale = verified;
  stale.layers[0].digest = stale.config_digest.clone();
  cache.write_image_metadata_async(&reference, &stale).await.unwrap();
  assert_eq!(
    prepare(&engine, &pinned).await.unwrap_err().preparation_failure(),
    Some(Cause::ImageIntegrity)
  );
}

#[tokio::test]
async fn resolves_complete_exact_content_cached_under_an_original_tag() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![root.join("archives")]);
  let local = engine.backend.as_local().unwrap();
  let archive = root.join(ARCHIVE_NAME);
  let tag = format!("{REPOSITORY}:original");
  let ports = serde_json::Map::from_iter((8000..8008).map(|port| (format!("{port}/tcp"), json!({}))));
  retained_archive_with_defaults(
    &archive,
    &tag,
    b"fixture",
    json!({
      "ExposedPorts": ports,
      "Volumes": {"/volume-a": {}, "/volume-b": {}, "/volume-c": {}},
    }),
  );
  let loaded = Image::load_local(local, &archive, Vec::new()).await.unwrap();
  let cache = GlobalCache::new(&local.cache_dir()).unwrap();
  let reference = tag.parse().unwrap();
  let mut metadata = cache.read_image_metadata(&reference).unwrap().unwrap();
  metadata.config.exposed_ports.sort_by(|left, right| right.cmp(left));
  metadata.config.volumes.sort_by(|left, right| right.cmp(left));
  cache.write_image_metadata_async(&reference, &metadata).await.unwrap();
  fs::remove_file(archive).unwrap();
  let descriptor = cache.vmdk_path(&loaded[0].manifest_digest().unwrap().parse().unwrap());
  fs::remove_file(&descriptor).unwrap();

  for name in [REPOSITORY.to_owned(), format!("{REPOSITORY}:manual")] {
    let pinned = format!("{name}@{}", loaded[0].manifest_digest().unwrap());
    prepare(&engine, &pinned).await.unwrap();
    let image = Image::get_local(local, &pinned).await.unwrap();
    assert_eq!(image.manifest_digest(), loaded[0].manifest_digest());
  }
  assert!(descriptor.is_file());
}

#[tokio::test]
async fn skips_a_damaged_alias_when_the_same_manifest_has_verified_cached_content() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![root.join("archives")]);
  let local = engine.backend.as_local().unwrap();
  let archive = root.join(ARCHIVE_NAME);
  let original = format!("{REPOSITORY}:original");
  retained_archive(&archive, &original, b"retained guest");
  let loaded = Image::load_local(local, &archive, Vec::new()).await.unwrap();
  fs::remove_file(&archive).unwrap();

  let cache = GlobalCache::new(&local.cache_dir()).unwrap();
  let retained = cache.read_image_metadata(&original.parse().unwrap()).unwrap().unwrap();
  cache
    .write_image_metadata_async(&format!("{REPOSITORY}:installed").parse().unwrap(), &retained)
    .await
    .unwrap();
  let first = fs::read_dir(cache.manifests_dir())
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .find(|path| path.extension().is_some_and(|ext| ext == "json"))
    .unwrap();
  let mut stale: microsandbox_image::CachedImageMetadata = serde_json::from_slice(&fs::read(&first).unwrap()).unwrap();
  stale.config.working_dir = Some("/stale-working-directory".to_owned());
  fs::write(&first, serde_json::to_vec(&stale).unwrap()).unwrap();

  let digest = loaded[0].manifest_digest().unwrap();
  let pinned = format!("{REPOSITORY}:retained@{digest}");
  prepare(&engine, &pinned).await.unwrap();
  let recovered = cache.read_image_metadata(&pinned.parse().unwrap()).unwrap().unwrap();
  assert_eq!(recovered.manifest_digest, digest);
  assert_eq!(recovered.config.working_dir, None);
}

#[cfg(unix)]
#[tokio::test]
async fn installer_finishes_without_waiting_for_a_contended_cache_read_after_timeout() {
  use microsandbox_image::storage_lease::StorageLease;

  const CACHE_HOME: &str = "OCTACITY_TEST_RETAINED_CACHE_LOCK";
  let Some(_) = GUEST_PLATFORM else { return };
  let tag = format!("{REPOSITORY}:original");
  if let Some(home) = std::env::var_os(CACHE_HOME).map(PathBuf::from) {
    let result = prepare_installed_guest(
      &home,
      Path::new("unused"),
      &home,
      &tag,
      |_| Ok(0),
      Duration::from_secs(1),
    )
    .await;
    assert!(matches!(result, Err(ExecutionError::TimedOut { .. })), "{result:?}");
    return;
  }

  let temporary = tempfile::tempdir().unwrap();
  let home = temporary.path().canonicalize().unwrap();
  let local = LocalBackend::builder().home(&home).build_lazy().unwrap();
  let archive = home.join(ARCHIVE_NAME);
  retained_archive(&archive, &tag, b"retained guest");
  let loaded = Image::load_local(&local, &archive, Vec::new()).await.unwrap();
  let pin = format!("{REPOSITORY}@{}", loaded[0].manifest_digest().unwrap());
  receipt(&home, &pin);
  let cache = GlobalCache::new(&local.cache_dir()).unwrap();
  let _lock = StorageLease::exclusive(&cache.image_metadata_path(&pin.parse().unwrap())).unwrap();

  let output = tokio::time::timeout(
    Duration::from_secs(6),
    tokio::process::Command::new(std::env::current_exe().unwrap())
      .args([
        "--exact",
        "tests::retained_images::installer_finishes_without_waiting_for_a_contended_cache_read_after_timeout",
      ])
      .env(CACHE_HOME, &home)
      .kill_on_drop(true)
      .output(),
  )
  .await
  .expect("the installer runtime must exit while the cache is locked")
  .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
}

#[cfg(unix)]
#[tokio::test]
async fn cold_import_respects_deadline_and_cancellation_during_cache_publication() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let archives = root.join("archives");
  let work = archives.join("a".repeat(64));
  fs::create_dir_all(&work).unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![archives]);
  install_import_fixture(&engine);
  let local = engine.backend.as_local().unwrap();
  let archive = work.join(ARCHIVE_NAME);
  retained_archive(&archive, &format!("{REPOSITORY}:original"), b"fixture");
  let original = LocalBackend::builder()
    .home(root.join("original"))
    .build_lazy()
    .unwrap();
  let loaded = Image::load_local(&original, &archive, Vec::new()).await.unwrap();
  let digest = loaded[0].manifest_digest().unwrap();
  let pinned = format!("{REPOSITORY}@{digest}");
  receipt(&work, &pinned);
  let cache_dir = local.cache_dir();
  let cache = GlobalCache::new(&cache_dir).unwrap();
  let metadata = cache.image_metadata_path(&pinned.parse().unwrap());
  let fsmeta = cache.fsmeta_erofs_path(&digest.parse().unwrap());

  for cancel in [false, true] {
    let lock = fs::File::create(cache.fsmeta_erofs_lock_path(&digest.parse().unwrap())).unwrap();
    lock.lock().unwrap();
    let cancellation = CancellationToken::new();
    let start = tokio::time::Instant::now();
    let deadline = start + Duration::from_secs(if cancel { 20 } else { 3 });
    let prepare = engine.prepare_retained_image(&pinned, deadline, &cancellation);
    tokio::pin!(prepare);
    let cancel_when_promoted = async {
      while !fsmeta.exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
      }
      cancellation.cancel();
    };
    let result = tokio::time::timeout_at(start + Duration::from_secs(8), async {
      if cancel {
        tokio::select! {
          result = &mut prepare => return result,
          () = cancel_when_promoted => (),
        }
      }
      prepare.await
    })
    .await
    .expect("publication must stop waiting while the lock is held");
    if cancel {
      assert!(matches!(result, Err(ExecutionError::Cancelled)), "{result:?}");
    } else {
      assert!(matches!(result, Err(ExecutionError::TimedOut { .. })), "{result:?}");
    }
    assert!(fsmeta.exists(), "the fixture reached cache publication");
    assert!(!metadata.exists());
    assert!(fs::read_dir(&cache_dir).unwrap().all(|entry| {
      !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".retained-image-")
    }));
    drop(lock);
    if !cancel {
      fs::remove_file(&fsmeta).unwrap();
    }
  }
  prepare(&engine, &pinned).await.unwrap();
}

#[tokio::test]
async fn reuses_moved_cached_layers_after_rebinding_the_descriptor() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![root.join("archives")]);
  let local = engine.backend.as_local().unwrap();
  let archive = root.join(ARCHIVE_NAME);
  let tag = format!("{REPOSITORY}:original");
  retained_archive(&archive, &tag, b"fixture");
  let original_home = root.join("original");
  let original = LocalBackend::builder().home(&original_home).build_lazy().unwrap();
  let saved = Image::load_local(&original, &archive, Vec::new()).await.unwrap();
  let digest = saved[0].manifest_digest().unwrap();
  let pinned = format!("{REPOSITORY}@{digest}");
  Image::load_local(local, &archive, vec![pinned.clone()]).await.unwrap();
  fs::remove_file(archive).unwrap();
  let old_descriptor = GlobalCache::new(&original.cache_dir())
    .unwrap()
    .vmdk_path(&digest.parse().unwrap());
  let new_descriptor = GlobalCache::new(&local.cache_dir())
    .unwrap()
    .vmdk_path(&digest.parse().unwrap());
  let expected = fs::read(&new_descriptor).unwrap();
  fs::copy(old_descriptor, &new_descriptor).unwrap();
  assert_ne!(fs::read(&new_descriptor).unwrap(), expected);
  drop(original);

  prepare(&engine, &pinned).await.unwrap();
  assert_eq!(fs::read(&new_descriptor).unwrap(), expected);

  // Extents with correct paths can still truncate or misalign the virtual disk.
  let descriptor = std::str::from_utf8(&expected).unwrap();
  let extent = descriptor.lines().find(|line| line.starts_with("RW ")).unwrap();
  let (count, backing) = extent.strip_prefix("RW ").unwrap().split_once(" FLAT ").unwrap();
  let (path, _) = backing.rsplit_once(' ').unwrap();
  for damaged in [format!("RW 1 FLAT {path} 0"), format!("RW {count} FLAT {path} 1")] {
    fs::write(&new_descriptor, descriptor.replacen(extent, &damaged, 1)).unwrap();
    prepare(&engine, &pinned).await.unwrap();
    assert_eq!(fs::read(&new_descriptor).unwrap(), expected);
  }

  let geometry = descriptor
    .lines()
    .find(|line| line.starts_with("ddb.geometry.heads"))
    .unwrap();
  for damaged in [
    geometry.strip_suffix('"').unwrap().to_owned(),
    geometry.replacen('"', "", 1),
    geometry.replace('"', "\"\""),
  ] {
    fs::write(&new_descriptor, descriptor.replacen(geometry, &damaged, 1)).unwrap();
    prepare(&engine, &pinned).await.unwrap();
    assert_eq!(fs::read_to_string(&new_descriptor).unwrap(), descriptor, "{damaged}");
  }
  let unquoted = descriptor.replacen(geometry, &geometry.replace('"', ""), 1).replacen(
    "createType=\"twoGbMaxExtentFlat\"",
    "createType=twoGbMaxExtentFlat",
    1,
  );
  fs::write(&new_descriptor, &unquoted).unwrap();
  prepare(&engine, &pinned).await.unwrap();
  assert_eq!(fs::read_to_string(&new_descriptor).unwrap(), unquoted);

  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;

    // The same disk mapping can be split into multiple contiguous extents.
    // A valid descriptor in a directory that cannot create files is reusable.
    let remaining = count.parse::<u64>().unwrap() - 1;
    let split = format!("RW 1 FLAT {path} 0\nRW {remaining} FLAT {path} 1");
    let split = descriptor.replacen(extent, &split, 1);
    fs::write(&new_descriptor, &split).unwrap();
    let directory = new_descriptor.parent().unwrap();
    let permissions = fs::metadata(directory).unwrap().permissions();
    fs::set_permissions(directory, fs::Permissions::from_mode(0o500)).unwrap();
    let result = prepare(&engine, &pinned).await;
    fs::set_permissions(directory, permissions).unwrap();
    result.expect("a complete warm image needs no descriptor write");
    assert_eq!(fs::read_to_string(new_descriptor).unwrap(), split);
  }
}

#[cfg(unix)]
#[tokio::test]
async fn restores_the_next_verified_copy_after_a_damaged_archive() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let archives = [root.join("primary-archives"), root.join("backup-archives")];
  let [damaged, backup] = archives.each_ref().map(|directory| directory.join("a".repeat(64)));
  for directory in [&damaged, &backup] {
    fs::create_dir_all(directory).unwrap();
  }
  let tag = format!("{REPOSITORY}:original");
  let archive = backup.join(ARCHIVE_NAME);
  retained_archive(&archive, &tag, b"retained guest");
  let original = LocalBackend::builder()
    .home(root.join("original"))
    .build_lazy()
    .unwrap();
  let saved = Image::load_local(&original, &archive, Vec::new()).await.unwrap();
  let digest = saved[0].manifest_digest().unwrap();
  let pinned = format!("{REPOSITORY}@{digest}");
  receipt(&damaged, &pinned);
  receipt(&backup, &pinned);
  fs::write(damaged.join(ARCHIVE_NAME), b"truncated archive").unwrap();

  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(archives.into());
  install_import_fixture(&engine);

  prepare(&engine, &pinned).await.unwrap();
  let cache = GlobalCache::new(&engine.backend.as_local().unwrap().cache_dir()).unwrap();
  let (_, metadata) = Registry::pull_cached_async(&cache, &pinned.parse().unwrap(), &PullOptions::default())
    .await
    .unwrap()
    .expect("the verified backup must materialize the pinned image");
  assert_eq!(metadata.manifest_digest, digest);
}

#[cfg(unix)]
#[tokio::test]
async fn tries_smaller_retained_copies_without_reducing_the_disk_reserve() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let archives = [
    root.join("primary-archives"),
    root.join("expanding-archives"),
    root.join("backup-archives"),
  ];
  let [primary, expanding, backup] = archives.each_ref().map(|directory| directory.join("a".repeat(64)));
  for directory in [&primary, &expanding, &backup] {
    fs::create_dir_all(directory).unwrap();
  }
  let original_archive = root.join(ARCHIVE_NAME);
  let tag = format!("{REPOSITORY}:original");
  retained_archive(&original_archive, &tag, b"retained guest");
  let original = LocalBackend::builder()
    .home(root.join("original"))
    .build_lazy()
    .unwrap();
  let saved = Image::load_local(&original, &original_archive, Vec::new())
    .await
    .unwrap();
  let pinned = format!("{REPOSITORY}@{}", saved[0].manifest_digest().unwrap());
  receipt(&primary, &pinned);
  receipt(&expanding, &pinned);
  receipt(&backup, &pinned);

  let primary_archive = primary.join(ARCHIVE_NAME);
  let backup_archive = backup.join(ARCHIVE_NAME);
  fs::write(&primary_archive, b"truncated archive").unwrap();
  // Give the larger copy a sparse logical size without filling the volume.
  let large_copy_bytes = 512 * 1024 * 1024;
  fs::File::create(&backup_archive)
    .unwrap()
    .set_len(large_copy_bytes)
    .unwrap();
  let reserve = fs4::available_space(&root)
    .unwrap()
    .saturating_sub(large_copy_bytes / 2);
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(archives.into())
  .with_retained_image_space_reserve(reserve);
  install_import_fixture(&engine);

  let error = prepare(&engine, &pinned).await.unwrap_err();
  let message = error.to_string();
  assert_eq!(error.preparation_failure(), Some(Cause::ImageCache), "{message}");
  assert!(message.contains("Insufficient disk space"), "{message}");
  assert!(
    message.contains(&format!("archive={large_copy_bytes}, Agent reserves={reserve}")),
    "{message}"
  );

  let loader = fs::read_to_string(&engine.executable).unwrap();
  let disk_failure = r#"case "$4" in
  */expanding-archives/*) echo 'No space left on device' >&2; exit 1 ;;
esac
"#;
  fs::write(&engine.executable, format!("#!/bin/sh\n{disk_failure}{loader}")).unwrap();
  fs::rename(&backup_archive, &primary_archive).unwrap();
  fs::copy(&original_archive, expanding.join(ARCHIVE_NAME)).unwrap();
  fs::rename(&original_archive, &backup_archive).unwrap();
  prepare(&engine, &pinned)
    .await
    .expect("the smaller copy fits with the same reserve");
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_an_archive_without_publishing_any_of_its_references() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let directory = root.join("archives");
  let work = directory.join("a".repeat(64));
  fs::create_dir_all(&work).unwrap();
  let pinned = format!("{REPOSITORY}@sha256:{}", "b".repeat(64));
  receipt(&work, &pinned);
  retained_archive(&work.join(ARCHIVE_NAME), &format!("{REPOSITORY}:original"), b"fixture");
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![directory]);
  install_import_fixture(&engine);

  let error = prepare(&engine, &pinned).await.unwrap_err();
  assert_eq!(error.preparation_failure(), Some(Cause::ImageIntegrity));
  assert!(
    Image::list_local(engine.backend.as_local().unwrap())
      .await
      .unwrap()
      .is_empty()
  );
}

#[tokio::test]
async fn reserves_space_for_the_archive_before_starting_the_importer() {
  use octacity_private_fs::{create_private_directory, test_support::PrivateDirectoryFixture, validate_private_access};

  let Some(platform) = GUEST_PLATFORM else { return };
  // Archive discovery validates every ancestor. Windows TEMP can inherit replacement rights.
  let temporary = PrivateDirectoryFixture::new().unwrap();
  let root = temporary.path();
  let directory = root.join("archives");
  let work = directory.join("a".repeat(64));
  for path in [&directory, &work] {
    create_private_directory(path).unwrap();
    validate_private_access(path).expect("retained archive fixture directories must be private");
  }
  let pinned = format!("{REPOSITORY}@sha256:{}", "b".repeat(64));
  receipt(&work, &pinned);
  retained_archive(&work.join(ARCHIVE_NAME), &format!("{REPOSITORY}:original"), b"fixture");
  let archive_size = fs::metadata(work.join(ARCHIVE_NAME)).unwrap().len();
  let reserve = u64::MAX - archive_size;
  let engine = MicrosandboxEngine::new(engine_config(
    root,
    "agent",
    root,
    root,
    platform,
    Duration::from_secs(1),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![directory])
  .with_retained_image_space_reserve(reserve);

  let error = prepare(&engine, &pinned).await.unwrap_err();
  assert_eq!(error.preparation_failure(), Some(Cause::ImageCache));
  let message = error.to_string();
  assert!(message.contains("Insufficient disk space"), "{message}");
  assert!(message.contains(&format!("required={}", u64::MAX)), "{message}");
  assert!(message.contains(&format!("archive={archive_size}")), "{message}");
}

#[cfg(unix)]
#[tokio::test]
async fn retained_builds_restore_only_their_installed_guest_through_job_startup() {
  const CHILD: &str = "OCTACITY_TEST_RETAINED_BUILD";
  if std::env::var_os(CHILD).is_none() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
      .args([
        "--exact",
        "tests::retained_images::retained_builds_restore_only_their_installed_guest_through_job_startup",
      ])
      .env(CHILD, "1")
      .env_remove("MSB_PATH")
      .env_remove("MSB_CONFIG_PATH")
      .env_remove("MSB_LIBKRUNFW_PATH")
      .output()
      .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stdout));
    return;
  }
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let work_root = root.join("work");
  let release = root.join("release");
  let workspace = work_root.join("job-1/workspace");
  fs::create_dir_all(workspace.join(".octacity")).unwrap();
  fs::create_dir_all(release.join("plugins")).unwrap();
  let state_root = root.join("primary");
  fs::create_dir(&state_root).unwrap();
  let config = engine_config(
    &root,
    "primary",
    &state_root,
    &work_root,
    platform,
    Duration::from_secs(2),
  );
  let validation = root.join("validation");
  fs::create_dir(&validation).unwrap();
  let mut directories = Vec::new();
  let mut builds = Vec::new();
  for (name, identity) in [("delivery", "a"), ("triage", "b")] {
    let repository = format!("local.octacity/factory-{name}");
    let directory = root.join(format!("{name}-guest"));
    let work = directory.join(identity.repeat(64));
    fs::create_dir_all(&work).unwrap();
    let tag = format!("{repository}:original");
    retained_archive(&work.join(ARCHIVE_NAME), &tag, name.as_bytes());
    directories.push(directory);
    builds.push((tag, work));
  }
  let engine = MicrosandboxEngine::new(config.clone())
    .unwrap()
    .with_cached_images_only()
    .with_retained_image_archives(directories.clone());
  install_import_fixture(&engine);
  let mut pins = Vec::new();
  for (tag, work) in builds {
    let pinned = prepare_installed_guest(
      &root.join("installed"),
      &engine.executable,
      &work,
      &tag,
      |_| Ok(0),
      Duration::from_secs(30),
    )
    .await
    .unwrap();
    receipt(&work, &pinned);
    pins.push(pinned);
  }
  let second = MicrosandboxEngine::new(MicrosandboxEngineConfig {
    state_root: validation,
    agent_id: "validation".to_owned(),
    ..config
  })
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(directories);
  for (engine, pinned) in [engine, second].into_iter().zip(&pins) {
    let local = engine.backend.as_local().unwrap();
    assert!(Image::list_local(local).await.unwrap().is_empty());
    let mut selected = request(&workspace);
    selected.workspace_root = work_root.clone();
    selected.max_duration = Duration::from_secs(15);
    selected.root = ExecutionTarget::Oci {
      reference: pinned.clone(),
      platform: test_capability().platform,
      isolation: OciIsolation::Hypervisor,
    };
    // This fixture has no guest runner or firmware. Reaching the ordinary
    // startup path must still recover the one image frozen in the Job.
    let result = engine
      .start(&runner(&release), selected, CancellationToken::new())
      .await;
    assert!(result.is_err(), "the fixture has no runnable VM");
    let names = Image::list_local(local)
      .await
      .unwrap()
      .into_iter()
      .map(|image| image.reference().to_owned())
      .collect::<Vec<_>>();
    assert_eq!(names.as_slice(), std::slice::from_ref(pinned));
    let cache = GlobalCache::new(&local.cache_dir()).unwrap();
    let (_, metadata) = Registry::pull_cached(&cache, &pinned.parse().unwrap(), &PullOptions::default())
      .unwrap()
      .unwrap();
    let descriptor = fs::read_to_string(cache.vmdk_path(&metadata.manifest_digest.parse().unwrap())).unwrap();
    assert!(!descriptor.contains(".retained-image-"));
    assert!(descriptor.contains(local.cache_dir().to_str().unwrap()));
  }
}

#[tokio::test]
async fn expired_job_does_not_start_the_archive_importer() {
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let archives = root.join("archives");
  let directory = archives.join("a".repeat(64));
  fs::create_dir_all(&directory).unwrap();
  let pinned = format!("{REPOSITORY}@sha256:{}", "a".repeat(64));
  receipt(&directory, &pinned);
  fs::write(directory.join(ARCHIVE_NAME), b"fixture").unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(2),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![archives]);

  // The stub executable cannot launch. Reaching spawn would produce a
  // backend error instead of the original execution deadline.
  let error = engine
    .prepare_retained_image(&pinned, Instant::now(), &CancellationToken::new())
    .await
    .unwrap_err();
  assert!(matches!(error, ExecutionError::TimedOut { .. }), "{error}");
}

#[cfg(unix)]
#[tokio::test]
async fn cancelled_job_reaps_the_archive_writer_and_removes_staging() {
  use std::os::unix::fs::PermissionsExt as _;
  let Some(platform) = GUEST_PLATFORM else { return };
  let temporary = tempfile::tempdir().unwrap();
  let root = temporary.path().canonicalize().unwrap();
  let archives = root.join("archives");
  let directory = archives.join("a".repeat(64));
  fs::create_dir_all(&directory).unwrap();
  let archive = directory.join(ARCHIVE_NAME);
  let pinned = format!("{REPOSITORY}@sha256:{}", "a".repeat(64));
  receipt(&directory, &pinned);
  fs::write(&archive, b"fixture").unwrap();
  let engine = MicrosandboxEngine::new(engine_config(
    &root,
    "agent",
    &root,
    &root,
    platform,
    Duration::from_secs(2),
  ))
  .unwrap()
  .with_cached_images_only()
  .with_retained_image_archives(vec![archives]);
  fs::write(
    &engine.executable,
    r#"#!/bin/sh
printf '%s' "$$" > "$4.pid"
printf '%s' "$MSB_HOME" > "$4.stage"
exec /bin/sleep 120
"#,
  )
  .unwrap();
  fs::set_permissions(&engine.executable, fs::Permissions::from_mode(0o700)).unwrap();
  let cancellation = CancellationToken::new();
  let deadline = Instant::now() + Duration::from_secs(15);
  let started = async {
    let marker = archive.with_extension("tar.stage");
    loop {
      if let Ok(path) = fs::read_to_string(&marker)
        && !path.is_empty()
      {
        cancellation.cancel();
        return PathBuf::from(path);
      }
      tokio::time::sleep(Duration::from_millis(5)).await;
    }
  };
  let (result, stage) = tokio::time::timeout_at(deadline, async {
    tokio::join!(engine.prepare_retained_image(&pinned, deadline, &cancellation), started)
  })
  .await
  .unwrap();
  assert!(matches!(result, Err(ExecutionError::Cancelled)));
  assert!(!stage.exists());
  let child = fs::read_to_string(archive.with_extension("tar.pid")).unwrap();
  let status = std::process::Command::new("/bin/kill")
    .args(["-0", &child])
    .stderr(std::process::Stdio::null())
    .status()
    .unwrap();
  assert!(!status.success(), "the archive writer must be reaped before returning");
}
