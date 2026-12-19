//! Validate a cached flat VMDK against its expected EROFS backing files.

use std::{
  fs,
  path::{Path, PathBuf},
};

use octacity_private_fs::read_bounded_regular_file;

pub(super) fn descriptor_matches(descriptor: &Path, files: &[PathBuf]) -> std::io::Result<bool> {
  // Match the SDK reader's bound. Validate the existing flat mapping without
  // generating a comparison file. The SDK still owns descriptor writes.
  const MAX_DESCRIPTOR_BYTES: u64 = 2 * 1024 * 1024;
  let bytes = match read_bounded_regular_file(descriptor, MAX_DESCRIPTOR_BYTES) {
    Ok(bytes) => bytes,
    Err(error)
      if matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::InvalidData
      ) =>
    {
      return Ok(false);
    }
    Err(error) => return Err(error),
  };
  let Ok(text) = std::str::from_utf8(&bytes) else {
    return Ok(false);
  };
  let mut extents = Vec::new();
  let mut has_version = false;
  let mut is_flat = false;
  for line in text
    .lines()
    .map(str::trim)
    .filter(|line| !line.is_empty() && !line.starts_with('#'))
  {
    if let Some(extent) = flat_extent(line) {
      extents.push(extent);
      continue;
    }
    let Some((key, value)) = line.split_once('=') else {
      return Ok(false);
    };
    match (key.trim(), value.trim()) {
      ("version", "1") => has_version = true,
      ("createType", value) if strip_quotes(value) == "twoGbMaxExtentFlat" => is_flat = true,
      ("parentCID", "ffffffff") => (),
      ("CID", value) if u32::from_str_radix(value, 16).is_ok() => (),
      ("ddb.geometry.cylinders" | "ddb.geometry.heads" | "ddb.geometry.sectors", value) => {
        if strip_quotes(value).parse::<u64>().is_err() {
          return Ok(false);
        }
      }
      (key, _) if key.starts_with("ddb.") => (),
      _ => return Ok(false),
    }
  }
  if !(has_version && is_flat) {
    return Ok(false);
  }

  const SECTOR_BYTES: u64 = 512;
  let mut extents = extents.into_iter();
  for file in files {
    let file = fs::canonicalize(file)?;
    let size = fs::metadata(&file)?.len();
    if !size.is_multiple_of(SECTOR_BYTES) {
      return Ok(false);
    }
    let sectors = size / SECTOR_BYTES;
    let mut offset = 0;
    while offset < sectors {
      let Some((path, start, count)) = extents.next() else {
        return Ok(false);
      };
      if path != file || start != offset || count == 0 || count > sectors - offset {
        return Ok(false);
      }
      offset += count;
    }
  }
  Ok(extents.next().is_none())
}

// Match the SDK's single paired-quote rule for createType and geometry.
fn strip_quotes(value: &str) -> &str {
  value
    .strip_prefix('"')
    .and_then(|value| value.strip_suffix('"'))
    .unwrap_or(value)
}

fn flat_extent(line: &str) -> Option<(&Path, u64, u64)> {
  let (count, backing) = line.strip_prefix("RW ")?.split_once(" FLAT \"")?;
  let (path, offset) = backing.split_once('"')?;
  Some((Path::new(path), offset.trim().parse().ok()?, count.parse().ok()?))
}
