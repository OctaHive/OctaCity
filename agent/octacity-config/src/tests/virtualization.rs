//! Provider-neutral virtualization configuration tests.

use std::fs::File;

use super::*;

#[test]
fn validates_microsandbox_independently_of_legacy_oci() {
  let mut fixture = Fixture::new();
  let executable = fixture._temp.path().join("msb");
  let libkrunfw = fixture._temp.path().join("libkrunfw");
  File::create(&executable).unwrap();
  File::create(&libkrunfw).unwrap();
  fixture.config.virtualization_providers = vec![VirtualizationProviderConfig::Microsandbox {
    environment_identity: ExecutionEnvironmentId::new("microsandbox-linux-guest-v1").unwrap(),
    executable: executable.clone(),
    libkrunfw: libkrunfw.clone(),
    retained_image_archives: Vec::new(),
    metrics_sample_interval_seconds: 1,
  }];

  let validated = fixture.config.clone().validate().unwrap();
  assert!(
    validated
      .runtimes
      .iter()
      .any(|runtime| matches!(runtime, ValidatedRuntimeConfig::Virtualization { .. }))
  );

  let VirtualizationProviderConfig::Microsandbox {
    retained_image_archives,
    ..
  } = &mut fixture.config.virtualization_providers[0];
  *retained_image_archives = vec![PathBuf::from("relative-archives")];
  assert!(
    fixture
      .config
      .clone()
      .validate()
      .unwrap_err()
      .to_string()
      .contains("retained_image_archives must contain absolute paths")
  );
  let VirtualizationProviderConfig::Microsandbox {
    retained_image_archives,
    ..
  } = &mut fixture.config.virtualization_providers[0];
  // The operator may recover archives after registration.
  *retained_image_archives = vec![fixture._temp.path().join("future-archives")];
  fixture.config.clone().validate().unwrap();

  fixture.config.enabled_runtime_modes.push(RuntimeMode::Oci);
  fixture.config.oci_engines = vec![OciEngineConfig::Microsandbox {
    executable,
    libkrunfw,
    metrics_sample_interval_seconds: 1,
  }];
  assert!(
    fixture
      .config
      .validate()
      .unwrap_err()
      .to_string()
      .contains("legacy OCI and v2 virtualization")
  );
}

#[test]
fn reads_both_retained_archive_configuration_formats() {
  let provider = r#"
provider = "microsandbox"
environment_identity = "microsandbox-linux-guest-v1"
executable = "msb"
libkrunfw = "libkrunfw"
metrics_sample_interval_seconds = 1
"#;
  for (setting, expected) in [
    ("", vec![]),
    (r#"retained_image_archives = "delivery-guest""#, vec!["delivery-guest"]),
    (
      r#"retained_image_archives = ["delivery-guest", "triage-guest"]"#,
      vec!["delivery-guest", "triage-guest"],
    ),
  ] {
    let VirtualizationProviderConfig::Microsandbox {
      retained_image_archives,
      ..
    } = toml::from_str(&format!("{provider}{setting}\n")).unwrap();
    assert_eq!(
      retained_image_archives,
      expected.into_iter().map(PathBuf::from).collect::<Vec<_>>()
    );
  }
}
