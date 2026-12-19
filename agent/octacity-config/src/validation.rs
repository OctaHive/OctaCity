//! Validates external URLs, filesystem trust, keys, and runtime-specific settings.

use std::{
  collections::{BTreeMap, BTreeSet},
  fs,
  path::{Path, PathBuf},
};

use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ed25519_dalek::VerifyingKey;
use http::Uri;

use super::{ConfigError, IsolationProviderConfig, OciEngineConfig, VirtualizationProviderConfig};

/// Validates that configured OCI engines exactly implement the enabled mode.
///
/// Duplicate engine kinds are rejected because routing must never depend on
/// configuration order.
pub(super) fn validate_oci_engines(engines: &mut [OciEngineConfig], oci_enabled: bool) -> Result<(), ConfigError> {
  if oci_enabled && engines.is_empty() {
    return invalid("Oci runtime requires at least one explicitly configured oci_engine");
  }
  if !oci_enabled && !engines.is_empty() {
    return invalid("oci_engines are only valid when the Oci runtime is enabled");
  }
  let mut kinds = BTreeSet::new();
  for engine in engines {
    let kind = match engine {
      OciEngineConfig::Microsandbox {
        executable,
        libkrunfw,
        metrics_sample_interval_seconds,
      } => {
        *executable = canonical_regular_file("Microsandbox executable", executable)?;
        *libkrunfw = canonical_regular_file("Microsandbox libkrunfw", libkrunfw)?;
        if *metrics_sample_interval_seconds == 0 {
          return invalid("Microsandbox metrics_sample_interval_seconds must be greater than zero");
        }
        "microsandbox"
      }
      OciEngineConfig::Containerd {
        endpoint,
        namespace,
        snapshotter,
        runtime,
        registry_config_dir,
        pids_limit,
        open_files_limit,
      } => {
        if !endpoint.is_absolute() {
          return invalid("containerd endpoint must be an absolute path");
        }
        non_empty("containerd namespace", namespace)?;
        non_empty("containerd snapshotter", snapshotter)?;
        non_empty("containerd runtime", runtime)?;
        if *pids_limit == 0 || *open_files_limit == 0 {
          return invalid("containerd pids_limit and open_files_limit must be greater than zero");
        }
        if let Some(path) = registry_config_dir {
          *path = canonical_directory("containerd registry_config_dir", path)?;
        }
        "containerd"
      }
    };
    if !kinds.insert(kind) {
      return invalid(format!("oci_engines must not contain duplicate '{kind}' engines"));
    }
  }
  Ok(())
}

/// Validates provider-neutral isolation configuration independently of legacy OCI.
pub(super) fn validate_isolation_providers(
  providers: &mut [IsolationProviderConfig],
  legacy_engines: &[OciEngineConfig],
) -> Result<(), ConfigError> {
  let legacy_containerd = legacy_engines
    .iter()
    .any(|engine| matches!(engine, OciEngineConfig::Containerd { .. }));
  let mut kinds = BTreeSet::new();
  for provider in providers {
    let kind = match provider {
      IsolationProviderConfig::Containerd {
        endpoint,
        namespace,
        snapshotter,
        runtime,
        registry_config_dir,
        pids_limit,
        open_files_limit,
        ..
      } => {
        if legacy_containerd {
          return invalid("containerd cannot own legacy OCI and v2 isolation routes in one Agent process");
        }
        if !endpoint.is_absolute() {
          return invalid("containerd isolation endpoint must be an absolute path");
        }
        non_empty("containerd isolation namespace", namespace)?;
        non_empty("containerd isolation snapshotter", snapshotter)?;
        non_empty("containerd isolation runtime", runtime)?;
        if *pids_limit == 0 || *open_files_limit == 0 {
          return invalid("containerd isolation pids_limit and open_files_limit must be greater than zero");
        }
        if let Some(path) = registry_config_dir {
          *path = canonical_directory("containerd isolation registry_config_dir", path)?;
        }
        "containerd"
      }
      IsolationProviderConfig::AppleVf {
        executable,
        open_files_limit,
        ..
      } => {
        *executable = canonical_regular_file("Apple container executable", executable)?;
        if *open_files_limit == 0 {
          return invalid("Apple VF isolation open_files_limit must be greater than zero");
        }
        "apple_vf"
      }
    };
    if !kinds.insert(kind) {
      return invalid(format!(
        "isolation_providers must not contain duplicate '{kind}' providers"
      ));
    }
  }
  Ok(())
}

/// Validates provider-neutral virtualization independently of legacy OCI.
pub(super) fn validate_virtualization_providers(
  providers: &mut [VirtualizationProviderConfig],
  legacy_engines: &[OciEngineConfig],
) -> Result<(), ConfigError> {
  let legacy_microsandbox = legacy_engines
    .iter()
    .any(|engine| matches!(engine, OciEngineConfig::Microsandbox { .. }));
  let mut kinds = BTreeSet::new();
  for provider in providers {
    let kind = match provider {
      VirtualizationProviderConfig::Microsandbox {
        executable,
        libkrunfw,
        retained_image_archives,
        metrics_sample_interval_seconds,
        ..
      } => {
        if legacy_microsandbox {
          return invalid("Microsandbox cannot own legacy OCI and v2 virtualization routes in one Agent process");
        }
        *executable = canonical_regular_file("Microsandbox executable", executable)?;
        *libkrunfw = canonical_regular_file("Microsandbox libkrunfw", libkrunfw)?;
        if retained_image_archives.iter().any(|path| !path.is_absolute()) {
          return invalid("Microsandbox retained_image_archives must contain absolute paths");
        }
        if *metrics_sample_interval_seconds == 0 {
          return invalid("Microsandbox metrics_sample_interval_seconds must be greater than zero");
        }
        "microsandbox"
      }
    };
    if !kinds.insert(kind) {
      return invalid(format!(
        "virtualization_providers must not contain duplicate '{kind}' providers"
      ));
    }
  }
  Ok(())
}

/// Validates one complete, explicit environment inherited by runner processes.
pub(super) fn validate_process_environment(
  field: &str,
  environment: &BTreeMap<String, String>,
) -> Result<(), ConfigError> {
  if environment.get("PATH").is_none_or(|path| path.trim().is_empty()) {
    return invalid(format!("{field} must define a non-empty PATH"));
  }
  for (name, value) in environment {
    if name.is_empty() || name.contains(['=', '\0']) || value.contains('\0') {
      return invalid(format!("{field} contains an invalid name or NUL byte"));
    }
  }
  Ok(())
}

/// Rejects non-files and returns a canonical path for later trust checks.
pub(super) fn canonical_regular_file(name: &str, path: &Path) -> Result<PathBuf, ConfigError> {
  validate_regular_file(name, path)?;
  path
    .canonicalize()
    .map_err(|error| ConfigError::Invalid(format!("{name}: {error}")))
}

/// Canonicalizes an operator-installed executable and rejects mutable trust
/// paths before another component can inspect or start it.
pub(super) fn canonical_operator_executable(name: &str, path: &Path) -> Result<PathBuf, ConfigError> {
  validate_regular_file(name, path)?;
  let executable = path
    .canonicalize()
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))?;
  validate_trusted_owner(name, &executable)?;
  octacity_private_fs::validate_no_untrusted_write_access(&executable)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", executable.display())))?;
  let parent = executable
    .parent()
    .ok_or_else(|| ConfigError::Invalid(format!("{name} has no parent")))?;
  validate_trusted_directory_chain(&format!("{name} parent"), parent)?;
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = fs::metadata(&executable)
      .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", executable.display())))?
      .permissions()
      .mode();
    if mode & 0o111 == 0 {
      return invalid(format!("{name} '{}' has no execute bit", executable.display()));
    }
  }
  Ok(executable)
}

/// Canonicalizes integrity-sensitive public trust material in a private file.
pub(super) fn canonical_private_trust_file(name: &str, path: &Path) -> Result<PathBuf, ConfigError> {
  let certificate = canonical_regular_file(name, path)?;
  validate_trusted_owner(name, &certificate)?;
  validate_private_file_permissions(name, &certificate)?;
  let parent = certificate
    .parent()
    .ok_or_else(|| ConfigError::Invalid(format!("{name} has no parent")))?;
  validate_trusted_directory_chain(&format!("{name} parent"), parent)?;
  Ok(certificate)
}

/// Resolves a path once so runtime code never depends on a mutable working directory.
pub(super) fn canonical_path(name: &str, path: &Path) -> Result<PathBuf, ConfigError> {
  path
    .canonicalize()
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))
}

/// Requires TLS except for a loopback-only development coordinator.
pub(super) fn validate_server_url(value: &str) -> Result<(), ConfigError> {
  let url = parse_absolute_url("server_url", value)?;
  let loopback_http = url.scheme_str() == Some("http") && url.host().is_some_and(is_loopback_host);
  if url.scheme_str() != Some("https") && !loopback_http {
    return invalid("server_url must use https (or loopback http for local integration)");
  }
  if url.path_and_query().is_some_and(|path| path.as_str() != "/") {
    return invalid("server_url must contain only scheme, host, and optional port");
  }
  Ok(())
}

fn is_loopback_host(host: &str) -> bool {
  let host = host
    .strip_prefix('[')
    .and_then(|host| host.strip_suffix(']'))
    .unwrap_or(host);
  host.eq_ignore_ascii_case("localhost")
    || host
      .parse::<std::net::IpAddr>()
      .is_ok_and(|address| address.is_loopback())
}

/// Accepts and canonicalizes one origin used by the runtime upload allowlist.
pub(super) fn canonical_upload_origin(value: &str) -> Result<String, ConfigError> {
  let url = parse_absolute_url("upload origin", value)?;
  let local_http = url.scheme_str() == Some("http") && matches!(url.host(), Some("127.0.0.1" | "::1" | "localhost"));
  if url.scheme_str() != Some("https") && !local_http {
    return invalid(format!(
      "upload origin '{value}' must use https (or loopback http for development)"
    ));
  }
  if url.path_and_query().is_some_and(|path| path.as_str() != "/") {
    return invalid(format!(
      "upload origin '{value}' must contain only scheme, host, and optional port"
    ));
  }
  let scheme = url.scheme_str().expect("absolute URL validation requires a scheme");
  let host = url.host().expect("absolute URL validation requires a host");
  let host = if host.contains(':') {
    format!("[{}]", host.to_ascii_lowercase())
  } else {
    host.to_ascii_lowercase()
  };
  let port = url
    .port_u16()
    .filter(|port| !matches!((scheme, *port), ("https", 443) | ("http", 80)));
  Ok(match port {
    Some(port) => format!("{}://{host}:{port}", scheme.to_ascii_lowercase()),
    None => format!("{}://{host}", scheme.to_ascii_lowercase()),
  })
}

/// Accepts and canonicalizes one HTTPS origin used by remote result caching.
pub(super) fn canonical_cache_origin(value: &str) -> Result<String, ConfigError> {
  let origin = canonical_upload_origin(value)?;
  if !origin.starts_with("https://") {
    return invalid(format!("cache origin '{value}' must use https"));
  }
  Ok(origin)
}

fn parse_absolute_url(name: &str, value: &str) -> Result<Uri, ConfigError> {
  let uri: Uri = value
    .parse()
    .map_err(|_| ConfigError::Invalid(format!("{name} '{value}' is not a valid absolute URL")))?;
  let authority = uri
    .authority()
    .ok_or_else(|| ConfigError::Invalid(format!("{name} '{value}' has no authority")))?;
  if uri.scheme().is_none() || uri.host().is_none() || authority.as_str().contains('@') {
    return invalid(format!("{name} '{value}' must not contain user information"));
  }
  Ok(uri)
}

/// Decodes one explicitly identified Ed25519 server verification key.
pub(super) fn decode_signing_key(id: &str, encoded: &str) -> Result<(String, VerifyingKey), ConfigError> {
  non_empty("server signing key id", id)?;
  let bytes = BASE64
    .decode(encoded)
    .map_err(|_| ConfigError::Invalid(format!("server signing key '{id}' is not valid base64")))?;
  let bytes: [u8; 32] = bytes
    .try_into()
    .map_err(|_| ConfigError::Invalid(format!("server signing key '{id}' must contain 32 bytes")))?;
  let key = VerifyingKey::from_bytes(&bytes)
    .map_err(|_| ConfigError::Invalid(format!("server signing key '{id}' is not a valid Ed25519 public key")))?;
  Ok((id.to_owned(), key))
}

/// Canonicalizes an operator-owned directory and rejects unsafe Unix permissions.
pub(super) fn canonical_directory(name: &str, path: &Path) -> Result<PathBuf, ConfigError> {
  if !path.is_absolute() {
    return invalid(format!("{name} must be absolute"));
  }
  let canonical = path
    .canonicalize()
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))?;
  if !canonical.is_dir() {
    return invalid(format!("{name} '{}' is not a directory", path.display()));
  }
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    let mode = fs::metadata(&canonical)
      .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", canonical.display())))?
      .permissions()
      .mode();
    if mode & 0o022 != 0 {
      return invalid(format!(
        "{name} '{}' must not be writable by group or other users",
        canonical.display()
      ));
    }
  }
  Ok(canonical)
}

/// Prevents cleanup for one configured root from reaching another root.
pub(super) fn validate_distinct_roots(roots: &[(&str, PathBuf)]) -> Result<(), ConfigError> {
  for (index, (left_name, left)) in roots.iter().enumerate() {
    for (right_name, right) in &roots[index + 1..] {
      if left.starts_with(right) || right.starts_with(left) {
        return invalid(format!(
          "{left_name} '{}' and {right_name} '{}' must not overlap",
          left.display(),
          right.display()
        ));
      }
    }
  }
  Ok(())
}

/// Checks a path without following a final symlink.
pub(super) fn validate_regular_file(name: &str, path: &Path) -> Result<(), ConfigError> {
  if !path.is_absolute() {
    return invalid(format!("{name} must be absolute"));
  }
  let metadata = fs::symlink_metadata(path)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))?;
  if !metadata.file_type().is_file() {
    return invalid(format!("{name} '{}' must be a regular file", path.display()));
  }
  Ok(())
}

/// Ensures a private operator file is readable only by its owner.
pub(super) fn validate_private_file_permissions(name: &str, path: &Path) -> Result<(), ConfigError> {
  octacity_private_fs::validate_private_access(path)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))
}

/// Ensures a credential object belongs to the agent account or the operating system.
pub(super) fn validate_trusted_owner(name: &str, path: &Path) -> Result<(), ConfigError> {
  octacity_private_fs::validate_trusted_owner(path)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))
}

/// Ensures no untrusted owner can replace the protected identity directory.
pub(super) fn validate_trusted_directory_chain(name: &str, path: &Path) -> Result<(), ConfigError> {
  octacity_private_fs::validate_trusted_directory_chain(path)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))
}

#[cfg(unix)]
/// Prevents another local user from replacing a configured rotating identity.
pub(super) fn validate_private_directory_permissions(name: &str, path: &Path) -> Result<(), ConfigError> {
  use std::os::unix::fs::PermissionsExt as _;

  let mode = fs::metadata(path)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))?
    .permissions()
    .mode();
  if mode & 0o022 != 0 {
    return invalid(format!(
      "{name} '{}' must not be writable by group or others",
      path.display()
    ));
  }
  Ok(())
}

#[cfg(windows)]
/// Prevents an untrusted Windows principal from replacing a rotating identity.
pub(super) fn validate_private_directory_permissions(name: &str, path: &Path) -> Result<(), ConfigError> {
  octacity_private_fs::validate_private_access(path)
    .map_err(|error| ConfigError::Invalid(format!("{name} '{}': {error}", path.display())))
}

pub(super) fn non_empty(name: &str, value: &str) -> Result<(), ConfigError> {
  if value.trim().is_empty() {
    invalid(format!("{name} must not be empty"))
  } else {
    Ok(())
  }
}

pub(super) fn validate_logical_name(name: &str, value: &str) -> Result<(), ConfigError> {
  if value.is_empty()
    || !value
      .bytes()
      .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'-' | b'_'))
  {
    return invalid(format!("{name} '{value}' is not a logical name"));
  }
  Ok(())
}

pub(super) fn validate_trimmed_value(name: &str, value: &str) -> Result<(), ConfigError> {
  if value.is_empty() || value.trim() != value || value.chars().any(char::is_control) {
    return invalid(format!(
      "{name} must be a non-empty trimmed value without control characters"
    ));
  }
  Ok(())
}

pub(super) fn validate_octa_platform(name: &str, value: &str) -> Result<(), ConfigError> {
  if !matches!(
    value,
    "linux-x86_64" | "linux-aarch64" | "macos-x86_64" | "macos-aarch64" | "windows-x86_64" | "windows-aarch64"
  ) {
    return invalid(format!("{name} '{value}' is unsupported"));
  }
  Ok(())
}

pub(super) fn validate_sha256(name: &str, value: &str) -> Result<(), ConfigError> {
  if value.len() != 64
    || !value
      .bytes()
      .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
  {
    return invalid(format!("{name} must be a lowercase SHA-256 digest"));
  }
  Ok(())
}

pub(super) fn invalid<T>(message: impl Into<String>) -> Result<T, ConfigError> {
  Err(ConfigError::Invalid(message.into()))
}
