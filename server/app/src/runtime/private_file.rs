use std::{io, path::Path};

use tokio::io::AsyncReadExt as _;
use zeroize::Zeroizing;

#[derive(Debug)]
pub(super) enum PrivateFileError {
  Io(io::Error),
  Unsafe(&'static str),
  TooLarge,
}

/// Reads a bounded regular file and rejects symbolic links. On Unix both
/// observations must identify the same owner-only file.
pub(super) async fn read(path: &Path, max_bytes: u64) -> Result<Zeroizing<Vec<u8>>, PrivateFileError> {
  let path_metadata = tokio::fs::symlink_metadata(path).await.map_err(PrivateFileError::Io)?;
  if path_metadata.file_type().is_symlink() || !path_metadata.is_file() {
    return Err(PrivateFileError::Unsafe(
      "must be a regular file and not a symbolic link",
    ));
  }
  #[cfg(unix)]
  {
    use std::os::unix::fs::MetadataExt as _;
    validate_unix_metadata(
      path_metadata.mode(),
      path_metadata.uid(),
      rustix::process::geteuid().as_raw(),
    )
    .map_err(PrivateFileError::Unsafe)?;
  }

  let file = tokio::fs::File::open(path).await.map_err(PrivateFileError::Io)?;
  let opened_metadata = file.metadata().await.map_err(PrivateFileError::Io)?;
  const CHANGED: &str = "changed while it was being opened";
  if !opened_metadata.is_file() {
    return Err(PrivateFileError::Unsafe(CHANGED));
  }
  #[cfg(unix)]
  {
    use std::os::unix::fs::MetadataExt as _;
    if (path_metadata.dev(), path_metadata.ino()) != (opened_metadata.dev(), opened_metadata.ino()) {
      return Err(PrivateFileError::Unsafe(CHANGED));
    }
    validate_unix_metadata(
      opened_metadata.mode(),
      opened_metadata.uid(),
      rustix::process::geteuid().as_raw(),
    )
    .map_err(PrivateFileError::Unsafe)?;
  }
  let mut bytes = Zeroizing::new(Vec::new());
  file
    .take(max_bytes.saturating_add(1))
    .read_to_end(&mut bytes)
    .await
    .map_err(PrivateFileError::Io)?;
  if bytes.len() as u64 > max_bytes {
    return Err(PrivateFileError::TooLarge);
  }
  Ok(bytes)
}

#[cfg(unix)]
fn validate_unix_metadata(mode: u32, owner_uid: u32, effective_uid: u32) -> Result<(), &'static str> {
  if owner_uid != effective_uid {
    return Err("must be owned by the server process owner");
  }
  if mode & 0o077 != 0 {
    return Err("must not be accessible by group or other users");
  }
  Ok(())
}

#[cfg(all(test, unix))]
#[test]
fn private_file_metadata_rejects_a_different_owner_uid() {
  assert_eq!(validate_unix_metadata(0o100600, 1000, 1000), Ok(()));
  assert_eq!(
    validate_unix_metadata(0o100600, 0, 1000),
    Err("must be owned by the server process owner")
  );
}
