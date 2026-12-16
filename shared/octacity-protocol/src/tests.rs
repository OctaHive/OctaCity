//! Wire-shape, signature, and signed-boundary validation tests.

use super::*;
use ed25519_dalek::Signer as _;
use ed25519_dalek::SigningKey;

const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn spec() -> JobSpecV1 {
  JobSpecV1 {
    protocol_version: AGENT_PROTOCOL_VERSION,
    job_id: "job-1".to_owned(),
    attempt: 1,
    issued_at: 100,
    expires_at: 200,
    source: SourceSpec {
      provider: "git".to_owned(),
      plugin_version: "0.1.0".to_owned(),
      plugin_sha256: DIGEST.to_owned(),
      revision: "abc123".to_owned(),
      reference: None,
      parameters: BTreeMap::new(),
    },
    octa: OctaSpec {
      version: "0.3.0".to_owned(),
      runner_sha256: DIGEST.to_owned(),
      runner_protocol: 1,
      event_schema: 1,
      plugin_protocol: 1,
      plugin_digests: BTreeMap::new(),
    },
    execution: ExecutionSpec {
      octafile: Some("ci/Octafile.yml".to_owned()),
      commands: vec!["test".to_owned()],
      variables: BTreeMap::new(),
      arguments: Vec::new(),
      concurrency: NonZeroUsize::new(2),
      parallel: true,
      failfast: true,
      secrets_profile: Some("ci/secrets.yml".to_owned()),
    },
    runtime: RuntimeSpec {
      target: RuntimeTarget::Oci {
        platform: PlatformSpec {
          os: PlatformOs::Linux,
          architecture: PlatformArchitecture::Amd64,
        },
        isolation: OciIsolation::Hypervisor,
        image: format!("registry.example.com/octacity/build@sha256:{DIGEST}"),
      },
      cpu_millis: 1000,
      memory_bytes: 512 * 1024 * 1024,
      writable_disk_bytes: 1024 * 1024 * 1024,
      timeout_seconds: 600,
      network: NetworkPolicy::Disabled,
      workload_identity_profile: None,
    },
    cache: None,
    outputs: OutputLimits {
      artifact_count: 10,
      artifact_bytes: 1024,
      report_count: 10,
      report_bytes: 1024,
      single_output_bytes: 1024,
    },
  }
}

fn envelope(spec: &JobSpecV1, signing_key: &SigningKey) -> SignedEnvelope {
  signed_envelope(spec, signing_key)
}

fn signed_envelope(spec: &impl Serialize, signing_key: &SigningKey) -> SignedEnvelope {
  let payload = serde_json::to_vec(spec).unwrap();
  SignedEnvelope {
    key_id: "test-key".to_owned(),
    algorithm: SIGNATURE_ALGORITHM.to_owned(),
    payload: BASE64.encode(&payload),
    signature: BASE64.encode(signing_key.sign(&payload).to_bytes()),
  }
}

fn v2_spec() -> JobSpecV2 {
  let legacy = spec();
  JobSpecV2 {
    protocol_version: EXECUTION_CONTRACT_V2,
    job_id: legacy.job_id,
    attempt: legacy.attempt,
    issued_at: legacy.issued_at,
    expires_at: legacy.expires_at,
    source: legacy.source,
    octa: legacy.octa,
    execution: legacy.execution,
    runtime: RuntimeSpecV2 {
      target: ExecutionTargetV2 {
        mode: ExecutionMode::Virtualization,
        host_platform: PlatformSpec {
          os: PlatformOs::Macos,
          architecture: PlatformArchitecture::Arm64,
        },
        target_platform: PlatformSpec {
          os: PlatformOs::Linux,
          architecture: PlatformArchitecture::Arm64,
        },
        required_guarantees: guarantees_for(ExecutionMode::Virtualization),
        immutable_image: Some(format!("registry.example.com/octacity/build@sha256:{DIGEST}")),
      },
      cpu_millis: legacy.runtime.cpu_millis,
      memory_bytes: legacy.runtime.memory_bytes,
      writable_disk_bytes: legacy.runtime.writable_disk_bytes,
      timeout_seconds: legacy.runtime.timeout_seconds,
      network: legacy.runtime.network,
      workload_identity_profile: legacy.runtime.workload_identity_profile,
    },
    cache: legacy.cache,
    outputs: legacy.outputs,
  }
}

fn v3_spec() -> JobSpecV3 {
  let mut current = v2_spec();
  current
    .octa
    .plugin_digests
    .insert("codex".to_owned(), DIGEST.to_owned());
  let executable = FactoryImmutableReferenceV3 {
    identity: "codex-cli".to_owned(),
    version: "0.116.0".to_owned(),
    sha256: DIGEST.to_owned(),
  };
  JobSpecV3 {
    protocol_version: EXECUTION_CONTRACT_V3,
    job_id: current.job_id,
    attempt: current.attempt,
    issued_at: current.issued_at,
    expires_at: current.expires_at,
    execution_deadline_unix_ms: current.expires_at * 1_000,
    source: current.source,
    octa: current.octa,
    execution: ManagedOctaExecutionV3 {
      workspace_root: None,
      octafile_input: "managed-octafile".to_owned(),
      tasks: vec!["implement".to_owned()],
      credential_profile: Some("model-coding".to_owned()),
      mcp_credentials: Default::default(),
      tool_control: None,
    },
    runtime: RuntimeSpecV2 {
      network: NetworkPolicy::Restricted {
        allowed_hosts: vec!["api.openai.com".to_owned()],
      },
      ..current.runtime
    },
    cache: current.cache,
    outputs: current.outputs,
    factory: Some(FactoryCausalityV3 {
      factory_run_id: "00000000-0000-0000-0000-000000000001".to_owned(),
      factory_configuration_id: "00000000-0000-0000-0000-000000000002".to_owned(),
      factory_configuration_version: 1,
      flow_run_id: "00000000-0000-0000-0000-000000000004".to_owned(),
      workflow_cycle_id: "00000000-0000-0000-0000-000000000005".to_owned(),
      node_attempt_id: "00000000-0000-0000-0000-000000000003".to_owned(),
      input_digest: DIGEST.to_owned(),
      subject_digest: DIGEST.to_owned(),
      source_scope: None,
      source_write_paths: None,
      change_set_capture: None,
      change_set_materialization: None,
    }),
    protected_inputs: ProtectedInputManifestV3 {
      inputs: vec![
        ProtectedInputV3 {
          artifact_id: "context-manifest".to_owned(),
          size_bytes: 128,
          sha256: DIGEST.to_owned(),
          media_type: "application/json".to_owned(),
          destination: "/octacity/protected/context-manifest.json".to_owned(),
        },
        ProtectedInputV3 {
          artifact_id: "managed-octafile".to_owned(),
          size_bytes: 256,
          sha256: DIGEST.to_owned(),
          media_type: "application/yaml".to_owned(),
          destination: "/octacity/protected/Octafile.yml".to_owned(),
        },
      ],
    },
    permissions: FactoryPermissionSetV3 {
      plugins: vec![FactoryImmutableReferenceV3 {
        identity: "codex".to_owned(),
        version: "0.5.0".to_owned(),
        sha256: DIGEST.to_owned(),
      }],
      executables: vec![executable.clone()],
      tools: Vec::new(),
      commands: vec![FactoryCommandPermissionV3 {
        executable,
        arguments: vec![FactoryCommandArgumentV3::Exact {
          value: "--json".to_owned(),
        }],
      }],
      max_descendants: 4,
      mounts: vec![
        FactoryMountPermissionV3 {
          root: "/octacity/protected".to_owned(),
          mode: FactoryMountModeV3::ReadOnly,
        },
        FactoryMountPermissionV3 {
          root: "/workspace/output".to_owned(),
          mode: FactoryMountModeV3::ReadWrite,
        },
        FactoryMountPermissionV3 {
          root: "/workspace/scratch".to_owned(),
          mode: FactoryMountModeV3::ReadWrite,
        },
        FactoryMountPermissionV3 {
          root: "/workspace/source".to_owned(),
          mode: FactoryMountModeV3::ReadWrite,
        },
      ],
      network_hosts: vec!["api.openai.com".to_owned()],
      secret_profiles: vec!["model-coding".to_owned()],
      workload_identity_profiles: Vec::new(),
      resources: FactoryResourceLimitsV3 {
        cpu_millis: 1_000,
        memory_bytes: 512 * 1024 * 1024,
        disk_bytes: 1024 * 1024 * 1024,
        process_count: 8,
        elapsed_millis: 600_000,
      },
      outputs: FactoryOutputPermissionsV3 {
        kinds: vec!["codex-result".to_owned()],
        max_artifact_count: 10,
        max_artifact_bytes: 1_024,
        max_report_count: 10,
        max_report_bytes: 1_024,
      },
    },
    required_enforcement: FactoryEnforcementCapabilityV3::ALL.to_vec(),
  }
}

fn change_set_capture_fixture() -> ChangeSetCaptureV3 {
  ChangeSetCaptureV3 {
    retained_paths: Vec::new(),
    author_name: "OctaCity Factory".to_owned(),
    author_email: "factory@octacity.invalid".to_owned(),
    committed_at: 1_767_225_600,
    commit_style: None,
    patch_max_bytes: Some(1024),
    policy: ChangeSetCapturePolicyV3 {
      allowed_path_prefixes: vec![".".to_owned()],
      forbidden_control_paths: vec![".github/workflows".to_owned()],
      max_changed_paths: 64,
      max_file_bytes: 1024 * 1024,
      max_total_bytes: 4 * 1024 * 1024,
      allow_empty: false,
      binary_policy: ChangeSetBinaryPolicyV3::Reject,
      forbidden_secret_patterns: ChangeSetSecretPatternV3::ALL.to_vec(),
    },

    observation: None,
  }
}

#[test]
fn signed_conventional_capture_requires_explicit_agent_support() {
  let key = SigningKey::from_bytes(&[41; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), key.verifying_key())]);
  let mut spec = v3_spec();
  spec.factory.as_mut().unwrap().change_set_capture = Some(change_set_capture_fixture());
  let mut wire = serde_json::to_value(spec).unwrap();
  let verify = |wire: &serde_json::Value| {
    verify_compatible_job_spec(
      &signed_envelope(wire, &key),
      &keys,
      JobBinding {
        job_id: "job-1",
        attempt: 1,
        now: 100,
      },
    )
  };
  assert!(
    verify(&wire).is_ok(),
    "historical captures use the baseline capabilities"
  );
  wire["factory"]["change_set_capture"]["commit_style"] = serde_json::json!("conventional_v1");
  assert!(
    matches!(verify(&wire), Err(JobSpecError::Validation(reason)) if reason.contains("ordered enforcement")),
    "a styled capture must not advertise only the legacy enforcement contract"
  );
  wire["required_enforcement"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!("change_set_commit_style_v1"));
  assert!(
    verify(&wire).is_ok(),
    "a styled capture is valid with the additional capability"
  );
  wire["factory"]["change_set_capture"]["commit_style"] = serde_json::json!("conventional_v2");
  assert!(verify(&wire).is_err(), "v1 agents cannot capture a v2 subject");
  *wire["required_enforcement"].as_array_mut().unwrap().last_mut().unwrap() =
    serde_json::json!("change_set_commit_style_v2");
  assert!(
    matches!(verify(&wire), Err(JobSpecError::Validation(reason)) if reason.contains("workspace_root")),
    "a semantic capture cannot read its report without a managed workspace root"
  );
  wire["execution"]["workspace_root"] = serde_json::json!(FACTORY_WORKSPACE_ROOT);
  assert!(
    verify(&wire).is_ok(),
    "a semantic capture is valid with the explicit capability and workspace root"
  );
  wire["factory"]["change_set_capture"]
    .as_object_mut()
    .unwrap()
    .remove("commit_style");
  assert!(
    verify(&wire).is_err(),
    "legacy captures must not require the new capability"
  );
}

#[test]
fn v3_recapture_preserves_selected_visibility_and_requires_agent_support() {
  let mut spec = v3_spec();
  enable_change_set_materialization(&mut spec);
  let factory = spec.factory.as_mut().unwrap();
  factory.change_set_materialization.as_mut().unwrap().keep_base_head = true;
  assert!(
    spec
      .validate(&v3_binding(&spec))
      .unwrap_err()
      .contains("requires a capture Job")
  );
  let factory = spec.factory.as_mut().unwrap();
  factory.change_set_capture = Some(change_set_capture_fixture());
  factory.source_scope = Some(FactorySourceScopeV1 {
    resource_digest: DIGEST.into(),
    selections: vec![FactorySourceSelectionV1 {
      path: "src".into(),
      lines: None,
    }],
  });
  spec
    .required_enforcement
    .push(FactoryEnforcementCapabilityV3::SourceVisibilityV1);
  assert!(
    spec
      .validate(&v3_binding(&spec))
      .unwrap_err()
      .contains("ordered enforcement")
  );
  spec
    .required_enforcement
    .push(FactoryEnforcementCapabilityV3::ChangeSetCaptureOnWorkBase);
  spec.validate(&v3_binding(&spec)).unwrap();
}

#[test]
fn v3_change_set_capture_is_bounded_and_requires_explicit_source_write_authority() {
  let mut value = v3_spec();
  value.factory.as_mut().unwrap().change_set_capture = Some(change_set_capture_fixture());
  value.validate(&v3_binding(&value)).unwrap();

  value
    .permissions
    .mounts
    .iter_mut()
    .find(|mount| mount.root == FACTORY_SOURCE_ROOT)
    .unwrap()
    .mode = FactoryMountModeV3::ReadOnly;
  assert!(value.validate(&v3_binding(&value)).is_err());
  value
    .permissions
    .mounts
    .iter_mut()
    .find(|mount| mount.root == FACTORY_SOURCE_ROOT)
    .unwrap()
    .mode = FactoryMountModeV3::ReadWrite;
  value
    .factory
    .as_mut()
    .unwrap()
    .change_set_capture
    .as_mut()
    .unwrap()
    .patch_max_bytes = Some(0);
  assert!(value.validate(&v3_binding(&value)).is_err());
  value
    .factory
    .as_mut()
    .unwrap()
    .change_set_capture
    .as_mut()
    .unwrap()
    .patch_max_bytes = Some(1024);
  value
    .factory
    .as_mut()
    .unwrap()
    .change_set_capture
    .as_mut()
    .unwrap()
    .policy
    .allowed_path_prefixes = vec!["src".to_owned(), "src".to_owned()];
  assert!(value.validate(&v3_binding(&value)).is_err());
}

#[test]
fn managed_workspace_anchor_is_explicit_and_cannot_select_an_arbitrary_root() {
  let original = v3_spec();
  let mut document = serde_json::to_value(&original).unwrap();
  assert!(document["execution"].get("workspace_root").is_none());
  document["execution"]["workspace_root"] = serde_json::json!("/workspace");
  let anchored: JobSpecV3 = serde_json::from_value(document.clone())
    .expect("a signed managed execution can select the fixed virtual workspace anchor");
  anchored.validate(&v3_binding(&anchored)).unwrap();
  for invalid in [
    "/",
    "/workspace/source",
    "/workspace/../private",
    "/octacity/protected",
    "/host/job",
  ] {
    document["execution"]["workspace_root"] = serde_json::json!(invalid);
    let refused = match serde_json::from_value::<JobSpecV3>(document.clone()) {
      Ok(value) => value.validate(&v3_binding(&value)).is_err(),
      Err(_) => true,
    };
    assert!(
      refused,
      "a workspace selection cannot widen the fixed virtual root: {invalid}"
    );
  }
}

#[test]
fn signed_factory_provenance_addresses_an_arbitrary_node_without_a_stage_role() {
  let mut document = serde_json::to_value(v3_spec()).unwrap();
  let factory = document["factory"].as_object_mut().unwrap();
  factory.remove("stage_attempt_id");
  factory.remove("stage_kind");
  factory.remove("task_envelope_digest");
  factory.remove("parent");
  factory.insert(
    "flow_run_id".to_owned(),
    serde_json::json!("00000000-0000-0000-0000-000000000004"),
  );
  factory.insert(
    "workflow_cycle_id".to_owned(),
    serde_json::json!("00000000-0000-0000-0000-000000000005"),
  );
  factory.insert(
    "node_attempt_id".to_owned(),
    serde_json::json!("00000000-0000-0000-0000-000000000003"),
  );
  factory.insert("input_digest".to_owned(), serde_json::json!(DIGEST));
  let node_job: JobSpecV3 = serde_json::from_value(document).expect("an exact node has no fixed stage role");
  node_job.validate(&v3_binding(&node_job)).unwrap();
  let encoded = serde_json::to_value(&node_job).unwrap();
  assert_eq!(
    encoded["factory"]["node_attempt_id"],
    serde_json::json!("00000000-0000-0000-0000-000000000003")
  );
  assert!(encoded["factory"].get("stage_kind").is_none());
}

#[test]
fn signed_source_write_roots_are_explicit_disjoint_and_require_write_authority() {
  let mut wire = serde_json::to_value(v3_spec()).unwrap();
  wire["factory"]["source_write_paths"] = serde_json::json!(["contracts", "plans/changes"]);
  let scoped: JobSpecV3 = serde_json::from_value(wire.clone()).expect("explicit signed directory scope");
  scoped.validate(&v3_binding(&scoped)).unwrap();
  for paths in [
    serde_json::json!([]),
    serde_json::json!(["."]),
    serde_json::json!(["contracts:next"]),
    serde_json::json!(["contracts", "contracts/api"]),
    serde_json::json!(["plans/changes", "contracts"]),
    serde_json::json!(vec!["contracts"; MAX_FACTORY_PERMISSION_ENTRIES + 1]),
  ] {
    wire["factory"]["source_write_paths"] = paths;
    let invalid: JobSpecV3 = serde_json::from_value(wire.clone()).unwrap();
    assert!(invalid.validate(&v3_binding(&invalid)).is_err());
  }
  let mut readonly = scoped;
  readonly
    .permissions
    .mounts
    .iter_mut()
    .find(|mount| mount.root == FACTORY_SOURCE_ROOT)
    .unwrap()
    .mode = FactoryMountModeV3::ReadOnly;
  assert!(readonly.validate(&v3_binding(&readonly)).is_err());
}

#[test]
fn captured_change_set_manifest_is_bounded_canonical_and_portable() {
  let manifest = CapturedChangeSetManifestV1 {
    retained_files: Default::default(),
    cumulative_changes: None,
    format_version: 1,
    base_revision: "base-revision".to_owned(),
    candidate_revision: "candidate-revision".to_owned(),
    node_attempt_id: "00000000-0000-0000-0000-000000000003".to_owned(),
    capture_tool: FactoryImmutableReferenceV3 {
      identity: "git".to_owned(),
      version: "2.0.0".to_owned(),
      sha256: DIGEST.to_owned(),
    },
    changed_paths: vec![CapturedChangeSetPathV1 {
      content_sha256: None,
      status: "M".to_owned(),
      path: "src/main.rs".to_owned(),
      old_mode: "100644".to_owned(),
      new_mode: "100644".to_owned(),
    }],
    bundle: CapturedChangeSetFileV1 {
      name: CHANGE_SET_BUNDLE_OUTPUT.to_owned(),
      size_bytes: 512,
      sha256: DIGEST.to_owned(),
    },
    patch: None,
  };
  // Compatibility vector for the existing length-framed ChangeSet identity:
  // base/candidate revisions, bundle digest, then verified manifest digest.
  assert_eq!(
    manifest.candidate_digest(&"2a".repeat(32)).unwrap(),
    "b4b198f0b55c6d23b7a584456c74fafaa31732dd0fd8dbb08af280a6dca39e39"
  );
  assert!(manifest.candidate_digest(&"2A".repeat(32)).is_err());
  let mut node_manifest = serde_json::to_value(&manifest).unwrap();
  node_manifest.as_object_mut().unwrap().remove("stage_attempt_id");
  node_manifest["node_attempt_id"] = serde_json::json!("00000000-0000-0000-0000-000000000003");
  let node_manifest: CapturedChangeSetManifestV1 = serde_json::from_value(node_manifest)
    .expect("capture provenance addresses the producing node without a stage identity");
  node_manifest.validate().unwrap();
  let mut bytes = serde_json::to_vec(&manifest).unwrap();
  bytes.push(b'\n');
  assert_eq!(manifest.encode_canonical().unwrap(), bytes);
  assert_eq!(CapturedChangeSetManifestV1::decode_canonical(&bytes).unwrap(), manifest);

  let mut retained = manifest.clone();
  retained
    .retained_files
    .insert("docs/previous.md".into(), Some(DIGEST.into()));
  let bytes_with_retained = retained.encode_canonical().unwrap();
  assert_eq!(
    CapturedChangeSetManifestV1::decode_canonical(&bytes_with_retained).unwrap(),
    retained
  );

  let mut oversized = manifest.clone();
  let directory = vec!["a".repeat(200); 5].join("/");
  oversized.changed_paths = (0..MAX_CHANGE_SET_CHANGED_PATHS)
    .map(|index| CapturedChangeSetPathV1 {
      path: format!("{directory}/{index:04}.txt"),
      content_sha256: Some(DIGEST.into()),
      ..manifest.changed_paths[0].clone()
    })
    .collect();
  oversized.cumulative_changes = Some(CapturedChangeSetChangesV1 {
    base_revision: manifest.base_revision.clone(),
    changed_paths: oversized.changed_paths.clone(),
  });
  oversized.retained_files = oversized
    .changed_paths
    .iter()
    .map(|row| (row.path.clone(), row.content_sha256.clone()))
    .collect();
  assert!(
    oversized.validate().is_ok(),
    "each index satisfies its structural bounds"
  );
  assert_eq!(
    oversized.encode_canonical().unwrap_err(),
    "ChangeSet manifest exceeds its byte bound"
  );

  let mut noncanonical = bytes.clone();
  noncanonical.push(b'\n');
  assert!(CapturedChangeSetManifestV1::decode_canonical(&noncanonical).is_err());
  assert!(CapturedChangeSetManifestV1::decode_canonical(&vec![0; MAX_CHANGE_SET_MANIFEST_BYTES as usize + 1]).is_err());

  let mut invalid = manifest;
  invalid.changed_paths[0].path = "../escape".to_owned();
  assert!(invalid.validate().is_err());
}

fn v3_binding(spec: &JobSpecV3) -> JobBinding<'_> {
  JobBinding {
    job_id: &spec.job_id,
    attempt: spec.attempt,
    now: spec.issued_at,
  }
}

fn enable_change_set_materialization(spec: &mut JobSpecV3) {
  let bundle_input = "accepted-change-set-bundle".to_owned();
  let manifest_input = "accepted-change-set-manifest".to_owned();
  spec.protected_inputs.inputs.extend([
    ProtectedInputV3 {
      artifact_id: bundle_input.clone(),
      size_bytes: 512,
      sha256: DIGEST.to_owned(),
      media_type: CHANGE_SET_BUNDLE_MEDIA_TYPE.to_owned(),
      destination: CHANGE_SET_BUNDLE_INPUT.to_owned(),
    },
    ProtectedInputV3 {
      artifact_id: manifest_input.clone(),
      size_bytes: 512,
      sha256: DIGEST.to_owned(),
      media_type: CHANGE_SET_MANIFEST_MEDIA_TYPE.to_owned(),
      destination: CHANGE_SET_MANIFEST_INPUT.to_owned(),
    },
  ]);
  spec
    .protected_inputs
    .inputs
    .sort_by(|left, right| left.artifact_id.cmp(&right.artifact_id));
  spec.factory.as_mut().unwrap().change_set_materialization = Some(ChangeSetMaterializationV3 {
    keep_base_head: false,
    bundle_input,
    manifest_input,
    candidate_revision: "abcdef0123456789abcdef0123456789abcdef01".to_owned(),
  });
}

fn binding(spec: &JobSpecV1) -> JobBinding<'_> {
  JobBinding {
    job_id: &spec.job_id,
    attempt: spec.attempt,
    now: spec.issued_at,
  }
}

#[test]
fn documented_job_spec_example_matches_the_wire_type() {
  let specification = include_str!("../../../docs/reference/protocols/signed-job-spec-v1.md").replace("\r\n", "\n");
  let section = specification
    .split_once("## Complete JobSpec shape")
    .expect("specification must contain the complete example")
    .1;
  let json = section
    .split_once("```json\n")
    .expect("complete example must be a JSON block")
    .1
    .split_once("\n```")
    .expect("complete example JSON block must terminate")
    .0;
  let spec: JobSpecV1 = serde_json::from_str(json).expect("documented JobSpec must deserialize");
  spec
    .validate(&JobBinding {
      job_id: &spec.job_id,
      attempt: spec.attempt,
      now: spec.issued_at,
    })
    .expect("documented JobSpec must pass semantic validation");
}

#[test]
fn validates_per_output_limits_against_each_enabled_output_kind() {
  let mut spec = spec();
  spec.outputs.single_output_bytes = 1025;
  assert!(spec.validate(&binding(&spec)).is_err());

  spec.outputs.artifact_count = 0;
  spec.outputs.artifact_bytes = 0;
  spec.outputs.single_output_bytes = 1024;
  assert!(spec.validate(&binding(&spec)).is_ok());

  spec.outputs.report_count = 0;
  spec.outputs.report_bytes = 0;
  assert!(spec.validate(&binding(&spec)).is_err());
  spec.outputs.single_output_bytes = 0;
  assert!(spec.validate(&binding(&spec)).is_ok());
}

#[test]
fn verifies_exact_signed_payload_and_lease_binding() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), signing_key.verifying_key())]);
  let verified = verify_job_spec(
    &envelope(&spec(), &signing_key),
    &keys,
    JobBinding {
      job_id: "job-1",
      attempt: 1,
      now: 150,
    },
  )
  .unwrap();
  assert_eq!(verified, spec());
}

#[test]
fn negotiates_v2_without_reinterpreting_legacy_envelopes() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), signing_key.verifying_key())]);

  let legacy = spec();
  let verified = verify_compatible_job_spec(&envelope(&legacy, &signing_key), &keys, binding(&legacy)).unwrap();
  let VerifiedJobSpec::V1(round_trip) = verified else {
    panic!("a v1 envelope must remain a v1 Native/OCI document");
  };
  assert_eq!(round_trip, legacy);

  let current = v2_spec();
  let verified = verify_compatible_job_spec(
    &signed_envelope(&current, &signing_key),
    &keys,
    JobBinding {
      job_id: &current.job_id,
      attempt: current.attempt,
      now: current.issued_at,
    },
  )
  .unwrap();
  let VerifiedJobSpec::V2(round_trip) = verified else {
    panic!("a v2 envelope must use provider-neutral execution intent");
  };
  assert_eq!(round_trip, current);
  assert!(
    serde_json::to_value(&round_trip).unwrap()["runtime"]["target"]
      .get("provider")
      .is_none()
  );
}

#[test]
fn canonical_job_spec_fixtures_preserve_legacy_bytes_and_define_v3() {
  let fixtures = [
    (
      include_str!("../../protocol-fixtures/job-spec/job-spec-v1.json").trim(),
      serde_json::to_vec(&spec()).unwrap(),
    ),
    (
      include_str!("../../protocol-fixtures/job-spec/job-spec-v2.json").trim(),
      serde_json::to_vec(&v2_spec()).unwrap(),
    ),
    (
      include_str!("../../protocol-fixtures/job-spec/job-spec-v3.json").trim(),
      serde_json::to_vec(&v3_spec()).unwrap(),
    ),
  ];
  for (fixture, encoded) in &fixtures {
    assert_eq!(encoded, fixture.as_bytes());
  }
  let decoded: JobSpecV3 = serde_json::from_str(fixtures[2].0).unwrap();
  decoded
    .validate(&JobBinding {
      job_id: &decoded.job_id,
      attempt: decoded.attempt,
      now: decoded.issued_at,
    })
    .unwrap();
}

#[test]
fn verifies_v3_only_after_signature_and_strict_semantic_validation() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), signing_key.verifying_key())]);
  let current = v3_spec();
  let verified = verify_compatible_job_spec(
    &signed_envelope(&current, &signing_key),
    &keys,
    JobBinding {
      job_id: &current.job_id,
      attempt: current.attempt,
      now: current.issued_at,
    },
  )
  .unwrap();
  assert_eq!(verified, VerifiedJobSpec::V3(Box::new(current)));

  let mut malformed = serde_json::to_value(v3_spec()).unwrap();
  malformed["transfer_url"] = serde_json::json!("https://storage.invalid/private");
  let envelope = signed_envelope(&malformed, &signing_key);
  assert!(matches!(
    verify_compatible_job_spec(
      &envelope,
      &keys,
      JobBinding {
        job_id: "job-1",
        attempt: 1,
        now: 100,
      },
    ),
    Err(JobSpecError::Json(_))
  ));
}

#[test]
fn signed_selected_source_requires_qualified_visibility_enforcement() {
  let key = SigningKey::from_bytes(&[41; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), key.verifying_key())]);
  let mut wire = serde_json::to_value(v3_spec()).unwrap();
  wire["permissions"]["mounts"][3]["mode"] = serde_json::json!("read_only");
  wire["factory"]["source_scope"] = serde_json::json!({
    "resource_digest": DIGEST,
    "selections": [
      {"path": "docs/public"},
      {"path": "src/config.rs", "lines": {"first": 3, "last": 5}}
    ]
  });
  wire["required_enforcement"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!("source_visibility_v1"));
  let verify = |wire: &serde_json::Value| {
    verify_compatible_job_spec(
      &signed_envelope(wire, &key),
      &keys,
      JobBinding {
        job_id: "job-1",
        attempt: 1,
        now: 100,
      },
    )
  };
  assert!(
    verify(&wire).is_ok(),
    "a qualified reader must accept a signed selected view"
  );
  let mut missing = wire.clone();
  missing["required_enforcement"].as_array_mut().unwrap().pop();
  assert!(verify(&missing).is_err(), "visibility cannot rely on a legacy Agent");
  for path in [".", "../private", "/outside", "src/../private"] {
    let mut invalid = wire.clone();
    invalid["factory"]["source_scope"]["selections"][0]["path"] = serde_json::json!(path);
    assert!(verify(&invalid).is_err(), "invalid scope: {path}");
  }
  let mut writable = wire.clone();
  writable["permissions"]["mounts"][3]["mode"] = serde_json::json!("read_write");
  assert!(verify(&writable).is_err(), "line views cannot grant source writes");
}

#[test]
fn signed_source_write_overlays_cannot_escape_selected_visibility() {
  let mut wire = serde_json::to_value(v3_spec()).unwrap();
  wire["factory"]["source_scope"] = serde_json::json!({
    "resource_digest": DIGEST, "selections": [{"path":"docs/public"}]
  });
  wire["required_enforcement"]
    .as_array_mut()
    .unwrap()
    .push(serde_json::json!("source_visibility_v1"));
  for allowed in ["docs/public", "docs/public/notes"] {
    wire["factory"]["source_write_paths"] = serde_json::json!([allowed]);
    let selected: JobSpecV3 = serde_json::from_value(wire.clone()).unwrap();
    assert!(selected.validate(&binding(&spec())).is_ok());
  }
  for forbidden in ["docs", "docs/private", "docs/public-other"] {
    wire["factory"]["source_write_paths"] = serde_json::json!([forbidden]);
    let selected: JobSpecV3 = serde_json::from_value(wire.clone()).unwrap();
    assert!(
      selected.validate(&binding(&spec())).is_err(),
      "write overlay escapes selected scope: {forbidden}"
    );
  }
}

#[test]
fn v3_allows_source_free_execution_but_never_source_capture_or_write_overlays() {
  let mut value = v3_spec();
  value
    .permissions
    .mounts
    .retain(|mount| mount.root != FACTORY_SOURCE_ROOT);
  assert!(
    value.validate(&binding(&spec())).is_ok(),
    "a deployed-contract check needs no source mount"
  );
  enable_change_set_materialization(&mut value);
  assert!(
    value.validate(&binding(&spec())).is_err(),
    "source materialization cannot leak into a source-free job"
  );
}

#[test]
fn signed_v4_source_free_job_needs_no_repository_or_factory_causality() {
  let signing_key = SigningKey::from_bytes(&[31; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), signing_key.verifying_key())]);
  let mut wire = serde_json::to_value(v3_spec()).unwrap();
  wire["protocol_version"] = serde_json::json!(4);
  wire["source"] = serde_json::json!({"kind":"source_free_v1"});
  wire.as_object_mut().unwrap().remove("factory");
  wire["permissions"]["mounts"]
    .as_array_mut()
    .unwrap()
    .retain(|mount| mount["root"] != FACTORY_SOURCE_ROOT);
  let result = verify_compatible_job_spec(&signed_envelope(&wire, &signing_key), &keys, binding(&spec()));
  assert!(
    result.is_ok(),
    "a signed ordinary source-free Job requires no synthetic source: {result:?}"
  );
  assert_eq!(result.unwrap().protocol_version(), 4);
  for field in ["revision", "provider"] {
    let mut forged = wire.clone();
    forged["source"][field] = serde_json::json!("undeclared");
    assert!(verify_compatible_job_spec(&signed_envelope(&forged, &signing_key), &keys, binding(&spec())).is_err());
  }
  let mut envelope = signed_envelope(&wire, &signing_key);
  wire["source"] = serde_json::to_value(spec().source).unwrap();
  envelope.payload = BASE64.encode(serde_json::to_vec(&wire).unwrap());
  assert!(matches!(
    verify_compatible_job_spec(&envelope, &keys, binding(&spec())),
    Err(JobSpecError::InvalidSignature)
  ));
}

#[test]
fn v3_binds_independent_mcp_credentials_to_exact_variables_and_signed_profile_grants() {
  let mut wire = serde_json::to_value(v3_spec()).unwrap();
  wire["execution"]["mcp_credentials"] = serde_json::json!({
    "OCTACITY_MCP_HTTP": "http-read", "OCTACITY_MCP_STDIO": "stdio-read",
  });
  wire["permissions"]["secret_profiles"] = serde_json::json!(["http-read", "model-coding", "stdio-read"]);
  let approved: JobSpecV3 =
    serde_json::from_value(wire.clone()).expect("MCP credentials need independent signed selections");
  approved.validate(&binding(&spec())).unwrap();
  for (variable, profile) in [
    ("OCTACITY_MCP_HTTP", "model-coding"),
    ("OCTACITY_MCP_HTTP", "stdio-read"),
    ("OPENAI_API_KEY", "http-read"),
  ] {
    let mut substituted = wire.clone();
    substituted["execution"]["mcp_credentials"] =
      serde_json::json!({variable: profile, "OCTACITY_MCP_STDIO":"stdio-read"});
    assert!(
      serde_json::from_value::<JobSpecV3>(substituted)
        .unwrap()
        .validate(&binding(&spec()))
        .is_err()
    );
  }
  wire["permissions"]["secret_profiles"] = serde_json::json!(["model-coding"]);
  assert!(
    serde_json::from_value::<JobSpecV3>(wire)
      .unwrap()
      .validate(&binding(&spec()))
      .is_err()
  );
}

#[test]
fn v3_rejects_unsafe_inputs_incomplete_enforcement_and_host_fallback() {
  let mut value = v3_spec();
  value.protected_inputs.inputs[0].destination = "/octacity/protected/../escape".to_owned();
  assert!(value.validate(&binding(&spec())).is_err());

  let mut value = v3_spec();
  value.required_enforcement.pop();
  assert!(value.validate(&binding(&spec())).is_err());

  let mut value = v3_spec();
  value.runtime.target.mode = ExecutionMode::Host;
  value.runtime.target.target_platform = value.runtime.target.host_platform;
  value.runtime.target.required_guarantees.clear();
  value.runtime.target.immutable_image = None;
  assert!(value.validate(&binding(&spec())).is_err());

  let mut value = v3_spec();
  value.permissions.mounts.swap(0, 1);
  assert!(value.validate(&binding(&spec())).is_err());

  let mut value = v3_spec();
  value.permissions.mounts.push(FactoryMountPermissionV3 {
    root: "/z".to_owned(),
    mode: FactoryMountModeV3::ReadWrite,
  });
  assert!(value.validate(&binding(&spec())).is_err());

  let mut value = v3_spec();
  value.execution.credential_profile = Some("delivery-write".to_owned());
  assert!(value.validate(&binding(&spec())).is_err());

  let mut value = v3_spec();
  enable_change_set_materialization(&mut value);
  value
    .permissions
    .mounts
    .iter_mut()
    .find(|mount| mount.root == "/workspace/source")
    .unwrap()
    .mode = FactoryMountModeV3::ReadOnly;
  assert!(value.validate(&binding(&spec())).is_ok());
}

#[test]
fn v3_wildcard_command_arguments_have_explicit_enforceable_bounds() {
  let mut value = v3_spec();
  value.permissions.commands[0].arguments = vec![FactoryCommandArgumentV3::Any { max_bytes: 4 }];
  value.permissions.validate().unwrap();
  assert!(value.permissions.commands[0].permits_arguments(&["four".to_owned()]));
  assert!(!value.permissions.commands[0].permits_arguments(&["longer".to_owned()]));

  value.permissions.commands[0].arguments = vec![FactoryCommandArgumentV3::Any { max_bytes: 0 }];
  assert!(value.permissions.validate().is_err());
  value.permissions.commands[0].arguments = vec![FactoryCommandArgumentV3::Any {
    max_bytes: u32::try_from(MAX_FACTORY_COMMAND_ARGUMENT_BYTES + 1).unwrap(),
  }];
  assert!(value.permissions.validate().is_err());
}

#[test]
fn managed_tool_control_accepts_an_independent_signed_plugin_with_the_known_action_mode() {
  let mut value = v3_spec();
  let digest = value.octa.plugin_digests.remove("codex").unwrap();
  value
    .octa
    .plugin_digests
    .insert("independent-harness".to_owned(), digest);
  value
    .permissions
    .plugins
    .iter_mut()
    .find(|plugin| plugin.identity == "codex")
    .unwrap()
    .identity = "independent-harness".to_owned();
  value
    .permissions
    .plugins
    .sort_by(|left, right| left.identity.cmp(&right.identity));
  value.permissions.tools = vec![FactoryImmutableReferenceV3 {
    identity: "protected-read".to_owned(),
    version: "1.0.0".to_owned(),
    sha256: DIGEST.to_owned(),
  }];
  value.execution.tool_control = Some(FactoryToolControlV3 {
    plugin: "independent-harness".to_owned(),
    capability: "reader.blocking-tool-authorization.v1".to_owned(),
    mode: FactoryToolControlModeV3::ToolRisk,
    response_limits: FactoryToolResponseLimitsV3 {
      per_call_bytes: 32,
      total_bytes: 64,
    },
  });
  value.validate(&binding(&spec())).expect(
    "intrinsic protocol validation must not select a vendor; installed semantic qualification is required separately",
  );
}

#[test]
fn v3_protected_tools_require_signed_control_and_a_canonical_capability_selector() {
  let mut value = v3_spec();
  value.permissions.tools = vec![FactoryImmutableReferenceV3 {
    identity: "bash".to_owned(),
    version: "1.0.0".to_owned(),
    sha256: DIGEST.to_owned(),
  }];
  assert!(value.validate(&binding(&spec())).is_err());

  value.execution.tool_control = Some(FactoryToolControlV3 {
    plugin: "codex".to_owned(),
    capability: "noncanonical capability".to_owned(),
    mode: FactoryToolControlModeV3::ToolRisk,
    response_limits: FactoryToolResponseLimitsV3 {
      per_call_bytes: 32,
      total_bytes: 64,
    },
  });
  assert!(value.validate(&binding(&spec())).is_err());

  value.execution.tool_control.as_mut().unwrap().capability = "fixture.blocking-tool-authorization.v1".to_owned();
  value.validate(&binding(&spec())).unwrap();

  value.execution.tool_control.as_mut().unwrap().plugin = "missing".to_owned();
  assert!(value.validate(&binding(&spec())).is_err());
}

#[test]
fn signed_tool_control_requires_explicit_valid_response_limits() {
  let control = serde_json::json!({
    "plugin": "codex",
    "capability": "fixture.blocking-tool-authorization.v1",
    "mode": "tool_risk"
  });
  assert!(
    serde_json::from_value::<FactoryToolControlV3>(control.clone()).is_err(),
    "signed control must not silently supply absent aggregate tool-response limits"
  );
  for (per_call, total, valid) in [
    (0, 64, false),
    (32, 0, false),
    (65, 64, false),
    (32, 64, true),
    (4_194_304, 4_194_304, true),
    (4_194_305, 4_194_305, false),
  ] {
    let mut value = v3_spec();
    value.permissions.tools = vec![FactoryImmutableReferenceV3 {
      identity: "protected-read".to_owned(),
      version: "1.0.0".to_owned(),
      sha256: DIGEST.to_owned(),
    }];
    let mut json = serde_json::to_value(value).unwrap();
    let mut bounded = control.clone();
    bounded["response_limits"] = serde_json::json!({
      "per_call_bytes": per_call,
      "total_bytes": total
    });
    json["execution"]["tool_control"] = bounded;
    let decoded: JobSpecV3 = serde_json::from_value(json).unwrap();
    assert_eq!(
      decoded.validate(&binding(&spec())).is_ok(),
      valid,
      "response limit per-call={per_call}, total={total}"
    );
  }
}

#[test]
fn older_agents_remain_eligible_for_v1_and_v2_but_not_v3() {
  let old_agent = ExecutionContractRange { min: 1, max: 2 };
  let v3_agent = ExecutionContractRange { min: 1, max: 3 };
  assert_eq!(SUPPORTED_EXECUTION_CONTRACTS.negotiate(old_agent), Some(2));
  assert_eq!(SUPPORTED_EXECUTION_CONTRACTS.negotiate(v3_agent), Some(3));
  assert!(old_agent.contains(EXECUTION_CONTRACT_V1));
  assert!(old_agent.contains(EXECUTION_CONTRACT_V2));
  assert!(!old_agent.contains(EXECUTION_CONTRACT_V3));
  assert!(v3_agent.contains(EXECUTION_CONTRACT_V3));
}

#[test]
fn rejects_a_payload_changed_after_signing() {
  let signing_key = SigningKey::from_bytes(&[7; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), signing_key.verifying_key())]);
  let mut envelope = envelope(&spec(), &signing_key);
  let mut payload = BASE64.decode(&envelope.payload).unwrap();
  payload.push(b' ');
  envelope.payload = BASE64.encode(payload);

  assert!(matches!(
    verify_job_spec(
      &envelope,
      &keys,
      JobBinding {
        job_id: "job-1",
        attempt: 1,
        now: 150
      }
    ),
    Err(JobSpecError::InvalidSignature)
  ));
}

#[test]
fn rejects_cross_platform_unsafe_paths() {
  for path in [
    "/Octafile",
    "../Octafile",
    "ci//Octafile",
    "ci\\Octafile",
    "C:/Octafile",
  ] {
    let mut value = spec();
    value.execution.octafile = Some(path.to_owned());
    assert!(
      value
        .validate(&JobBinding {
          job_id: "job-1",
          attempt: 1,
          now: 150,
        })
        .unwrap_err()
        .contains("normalized relative")
    );
  }
}

#[test]
fn native_and_oci_targets_have_distinct_wire_shapes() {
  let mut value = spec();
  value.runtime.target = RuntimeTarget::Native {
    platform: PlatformSpec {
      os: PlatformOs::Linux,
      architecture: PlatformArchitecture::Amd64,
    },
  };
  assert_eq!(value.runtime.mode(), RuntimeMode::Native);
  assert!(
    value
      .validate(&JobBinding {
        job_id: "job-1",
        attempt: 1,
        now: 150,
      })
      .is_ok()
  );

  let json = serde_json::to_value(&value.runtime).unwrap();
  assert_eq!(json["target"]["mode"], "native");
  assert!(json["target"].get("image").is_none());
}

#[test]
fn rejects_mutable_or_ambiguous_runtime_images() {
  for image in [
    "registry.example.com/build:latest",
    "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "https://registry.example.com/build@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
    "registry.example.com/build@tag@sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
  ] {
    let mut value = spec();
    let RuntimeTarget::Oci { image: target, .. } = &mut value.runtime.target else {
      unreachable!();
    };
    *target = image.to_owned();
    assert!(value.validate(&binding(&value)).is_err());
  }
}

#[test]
fn rejects_a_macos_oci_guest() {
  let mut value = spec();
  let RuntimeTarget::Oci { platform, .. } = &mut value.runtime.target else {
    unreachable!();
  };
  platform.os = PlatformOs::Macos;

  assert!(value.validate(&binding(&value)).unwrap_err().contains("macOS guest"));
}

#[test]
fn compares_signed_output_limits_component_by_component() {
  let maximum = OutputLimits {
    artifact_count: 4,
    artifact_bytes: 1024,
    report_count: 2,
    report_bytes: 512,
    single_output_bytes: 256,
  };
  let mut requested = maximum.clone();
  assert!(requested.validate().is_ok());
  assert!(requested.is_within(&maximum));

  requested.artifact_count += 1;
  assert!(!requested.is_within(&maximum));
  requested = maximum.clone();
  requested.artifact_bytes += 1;
  assert!(!requested.is_within(&maximum));
  requested = maximum.clone();
  requested.report_count += 1;
  assert!(!requested.is_within(&maximum));
  requested = maximum.clone();
  requested.report_bytes += 1;
  assert!(!requested.is_within(&maximum));
  requested = maximum.clone();
  requested.single_output_bytes += 1;
  assert!(!requested.is_within(&maximum));
}

#[test]
fn rejects_an_empty_workload_identity_profile() {
  let mut value = spec();
  value.runtime.workload_identity_profile = Some(String::new());

  assert!(
    value
      .validate(&binding(&value))
      .unwrap_err()
      .contains("must not be empty")
  );
}

#[test]
fn rejects_oversized_base64_before_decoding() {
  let signing_key = SigningKey::from_bytes(&[3; 32]);
  let keys = BTreeMap::from([("test-key".to_owned(), signing_key.verifying_key())]);
  let specification = spec();
  let mut envelope = SignedEnvelope {
    key_id: "test-key".to_owned(),
    algorithm: SIGNATURE_ALGORITHM.to_owned(),
    payload: "A".repeat(MAX_ENCODED_JOB_SPEC_BYTES + 1),
    signature: BASE64.encode([0_u8; ED25519_SIGNATURE_BYTES]),
  };
  assert!(matches!(
    verify_job_spec(&envelope, &keys, binding(&specification)),
    Err(JobSpecError::PayloadTooLarge)
  ));

  envelope.payload = BASE64.encode(b"{}");
  envelope.signature = "A".repeat(MAX_ENCODED_SIGNATURE_BYTES + 1);
  assert!(matches!(
    verify_job_spec(&envelope, &keys, binding(&specification)),
    Err(JobSpecError::SignatureLength)
  ));
}

#[test]
fn cache_policy_preserves_independent_permissions_and_portable_namespaces() {
  use octa_cache_protocol::CacheMode;

  for (read, write, mode) in [
    (true, false, CacheMode::ReadOnly),
    (false, true, CacheMode::WriteOnly),
    (true, true, CacheMode::ReadWrite),
  ] {
    let policy = CachePolicy {
      namespace: "project/main".to_owned(),
      read,
      write,
    };
    assert_eq!(policy.mode().unwrap(), mode);
  }

  for namespace in ["", "project\nmain"] {
    let policy = CachePolicy {
      namespace: namespace.to_owned(),
      read: true,
      write: true,
    };
    assert!(policy.validate().is_err(), "accepted namespace {namespace:?}");
  }
  assert!(
    CachePolicy {
      namespace: "project/main".to_owned(),
      read: false,
      write: false,
    }
    .validate()
    .is_err()
  );
  assert!(
    CachePolicy {
      namespace: "project/main".to_owned(),
      read: false,
      write: false,
    }
    .mode()
    .is_err()
  );
}

#[test]
fn platform_keys_round_trip_and_map_to_octa_cache_dimensions() {
  use octa_cache_protocol::{PlatformArchitecture as CacheArchitecture, PlatformOs as CacheOs};

  for (key, platform, cache_os, cache_architecture) in [
    (
      "linux-amd64",
      PlatformSpec {
        os: PlatformOs::Linux,
        architecture: PlatformArchitecture::Amd64,
      },
      CacheOs::Linux,
      CacheArchitecture::Amd64,
    ),
    (
      "linux-arm64",
      PlatformSpec {
        os: PlatformOs::Linux,
        architecture: PlatformArchitecture::Arm64,
      },
      CacheOs::Linux,
      CacheArchitecture::Arm64,
    ),
    (
      "windows-amd64",
      PlatformSpec {
        os: PlatformOs::Windows,
        architecture: PlatformArchitecture::Amd64,
      },
      CacheOs::Windows,
      CacheArchitecture::Amd64,
    ),
    (
      "windows-arm64",
      PlatformSpec {
        os: PlatformOs::Windows,
        architecture: PlatformArchitecture::Arm64,
      },
      CacheOs::Windows,
      CacheArchitecture::Arm64,
    ),
    (
      "macos-amd64",
      PlatformSpec {
        os: PlatformOs::Macos,
        architecture: PlatformArchitecture::Amd64,
      },
      CacheOs::Macos,
      CacheArchitecture::Amd64,
    ),
    (
      "macos-arm64",
      PlatformSpec {
        os: PlatformOs::Macos,
        architecture: PlatformArchitecture::Arm64,
      },
      CacheOs::Macos,
      CacheArchitecture::Arm64,
    ),
  ] {
    let parsed: PlatformSpec = key.parse().unwrap();
    assert_eq!(parsed, platform);
    assert_eq!(parsed.to_string(), key);
    assert_eq!(CacheOs::from(parsed.os), cache_os);
    assert_eq!(CacheArchitecture::from(parsed.architecture), cache_architecture);
  }
  assert!("linux-x86_64".parse::<PlatformSpec>().is_err());
}

#[test]
fn managed_execution_requires_a_future_absolute_deadline_independent_of_validity() {
  let mut spec = v3_spec();
  spec.expires_at = 200;
  for deadline in [0, 100_000, 149_999, 150_000] {
    spec.execution_deadline_unix_ms = deadline;
    assert!(
      spec
        .validate(&JobBinding {
          job_id: &spec.job_id,
          attempt: spec.attempt,
          now: 150
        })
        .is_err(),
      "expired execution must fail before any effect even while signature validity remains"
    );
  }
  spec.execution_deadline_unix_ms = 600_999;
  assert!(
    spec
      .validate(&JobBinding {
        job_id: &spec.job_id,
        attempt: spec.attempt,
        now: 150
      })
      .is_ok()
  );
}

#[test]
fn mixed_wildcard_permissions_keep_the_actual_command_argument_byte_ceiling() {
  let mut job = v3_spec();
  job.permissions.commands[0].arguments = vec![
    FactoryCommandArgumentV3::Exact {
      value: "--schema".to_owned(),
    },
    FactoryCommandArgumentV3::Any {
      max_bytes: MAX_FACTORY_COMMAND_ARGUMENT_BYTES as u32,
    },
  ];
  // Each wildcard is a per-argument ceiling. Concrete arguments also share
  // the independent invocation ceiling, even beside fixed literal arguments.
  job.permissions.validate().unwrap();
  let command = &job.permissions.commands[0];
  assert!(command.permits_arguments(&["--schema".to_owned(), "x".repeat(16_376)]));
  assert!(!command.permits_arguments(&["--schema".to_owned(), "x".repeat(16_377)]));
  assert!(!command.permits_arguments(&["--different".to_owned(), "short".to_owned()]));
}

#[test]
fn capture_observation_descriptor_requires_a_distinct_bounded_schema_pinned_report() {
  let output = ChangeSetObservationOutputV3 {
    name: "arbitrary.capture-observation".to_owned(),
    schema: FactoryImmutableReferenceV3 {
      identity: "project.capture-facts".to_owned(),
      version: "v7".to_owned(),
      sha256: "5b".repeat(32),
    },
  };
  output.validate().unwrap();
  for name in [
    CHANGE_SET_BUNDLE_OUTPUT,
    CHANGE_SET_MANIFEST_OUTPUT,
    CHANGE_SET_PATCH_OUTPUT,
    "../escape",
    "",
    "UPPERCASE",
  ] {
    let mut changed = output.clone();
    changed.name = name.to_owned();
    assert!(
      changed.validate().is_err(),
      "capture reports require independent canonical logical identities"
    );
  }
  let mut changed = output;
  changed.schema.sha256 = "invalid".to_owned();
  assert!(changed.validate().is_err());
}
