//! Job orchestration tests using backend-neutral fakes.

mod execution_v2;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use async_trait::async_trait;
use octacity_changeset::{
  CaptureError, CaptureRequest, CapturedChangeSet, CapturedFile, ChangeSetCapturer, ChangeSetManifest,
};
use octacity_execution::{
  ExecutionArchitecture, ExecutionError, ExecutionExit, ExecutionIo, ExecutionOs, ExecutionPaths, ExecutionPlatform,
  ExecutionReader, ExecutionTarget, ExecutionWriter, OciIsolation as ExecutionOciIsolation, ResourceUsage,
  RunnerProgram, RunningExecution,
};
use octacity_identity::FileWorkloadIdentityProvider;
use octacity_protocol::{
  AGENT_PROTOCOL_VERSION, ArtifactTransferCapability, BeginCacheSessionResponse, CachePolicy, ChangeSetBinaryPolicyV3,
  ChangeSetCapturePolicyV3, ChangeSetCaptureV3, ChangeSetSecretPatternV3, EXECUTION_CONTRACT_V2, EXECUTION_CONTRACT_V3,
  ExecutionCapabilityV2, ExecutionEnvironmentId, ExecutionMode, ExecutionProviderId, ExecutionSpec, ExecutionTargetV2,
  FactoryCausalityV3, FactoryEnforcementCapabilityV3, FactoryImmutableReferenceV3, FactoryMountModeV3,
  FactoryMountPermissionV3, FactoryOutputPermissionsV3, FactoryPermissionSetV3, FactoryResourceLimitsV3, JobBinding,
  JobSpecV1, JobSpecV2, JobSpecV3, ManagedOctaExecutionV3, NetworkPolicy, OciIsolation as ProtocolOciIsolation,
  OctaSpec, OutputLimits, PlatformArchitecture, PlatformOs, PlatformSpec, ProtectedInputManifestV3,
  ProtectedInputTransferV3, ProtectedInputV3, RuntimeSpec, RuntimeSpecV2, RuntimeTarget, SourceSpec, guarantees_for,
};
use octacity_runner::{RunStatus, RunnerCapabilities};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

use super::execution_route::legacy_execution_target;
use super::*;

const DIGEST: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

#[cfg(unix)]
#[test]
fn a_commit_subject_is_read_only_from_one_bounded_credential_free_coder_report() {
  use octacity_runner::RunnerSensitiveValues;
  use serde_json::json;
  use std::os::unix::fs::symlink;

  let fixture = tempfile::tempdir().unwrap();
  let output = fixture.path().join("output");
  fs::create_dir(&output).unwrap();
  let subject = "fix(codex): clarify login diagnostics";
  let reports = |path| {
    json!({"run_id":1,"tasks":[{"task_id":1,"reports":[{
      "name":"codex-run-result", "path":path, "format":"octa.codex.result.v1"
    }]}]})
  };
  let declared = reports("output/result.json");
  let data = json!({"format_version":1,"outcome":"completed","usage":{},"harness_identifiers":{},"structured_result":{
    "result":{"status":"done"},"commit_subject":subject
  }});
  let bytes = serde_json::to_vec(&data).unwrap();
  fs::write(output.join("result.json"), &bytes).unwrap();
  let public = RunnerSensitiveValues::default();
  let private = RunnerSensitiveValues::new([b"clarify login".as_slice()]);
  let read = |reports: &[serde_json::Value], max_bytes, values: &RunnerSensitiveValues| {
    commit_subject::read(&output, reports, max_bytes, values)
  };
  assert_eq!(
    read(std::slice::from_ref(&declared), bytes.len() as u64, &public)
      .as_ref()
      .map(CommitSubject::as_str),
    Some(subject)
  );
  assert!(read(std::slice::from_ref(&declared), bytes.len() as u64 - 1, &public).is_none());
  assert!(read(std::slice::from_ref(&declared), bytes.len() as u64, &private).is_none());
  assert!(read(&[declared.clone(), declared], bytes.len() as u64, &public).is_none());
  assert!(read(&[reports("source/result.json")], bytes.len() as u64, &public).is_none());
  fs::write(fixture.path().join("elsewhere.json"), &bytes).unwrap();
  symlink(fixture.path().join("elsewhere.json"), output.join("link.json")).unwrap();
  assert!(read(&[reports("output/link.json")], bytes.len() as u64, &public).is_none());
}

struct FakeSource {
  calls: Arc<AtomicUsize>,
  fail: bool,
}

#[async_trait]
impl SourceMaterializer for FakeSource {
  fn verify(&self, _requirement: &SourceSpec) -> Result<(), SourceError> {
    Ok(())
  }

  async fn materialize(
    &self,
    requirement: &SourceSpec,
    request: SourceMaterializationRequest,
    _operation_timeout: Duration,
    _cancellation_grace: Duration,
    _cancellation: CancellationToken,
  ) -> Result<MaterializedSource, SourceError> {
    self.calls.fetch_add(1, Ordering::SeqCst);
    assert!(request.destination.is_dir());
    assert_eq!(request.revision, requirement.revision);
    if self.fail {
      return Err(SourceError::Host(octacity_source::SourceHostError::Invalid(
        "fixture failure".to_owned(),
      )));
    }
    fs::write(request.destination.join("Octafile.yml"), "version: 1\n").unwrap();
    Ok(MaterializedSource {
      revision: requirement.revision.clone(),
      provenance: BTreeMap::from([("commit".to_owned(), requirement.revision.clone())]),
      progress: Vec::new(),
      diagnostics: Vec::new(),
    })
  }
}

struct FakeBackend {
  starts: Arc<AtomicUsize>,
  destroyed: Arc<AtomicBool>,
}

struct FakeExecution {
  io: Option<ExecutionIo>,
  paths: ExecutionPaths,
  destroyed: Arc<AtomicBool>,
}

#[async_trait]
impl ExecutionBackend for FakeBackend {
  async fn start(
    &self,
    runner: &RunnerProgram,
    request: StartExecution,
    _cancellation: CancellationToken,
  ) -> Result<Box<dyn RunningExecution>, ExecutionError> {
    self.starts.fetch_add(1, Ordering::SeqCst);
    let isolated = matches!(request.root, ExecutionTarget::Oci { .. });
    assert!(matches!(
      request.root,
      ExecutionTarget::Native {
        platform: ExecutionPlatform {
          os: ExecutionOs::Linux,
          architecture: ExecutionArchitecture::Amd64,
        },
      } | ExecutionTarget::Host {
        platform: ExecutionPlatform {
          os: ExecutionOs::Linux,
          architecture: ExecutionArchitecture::Amd64,
        },
      } | ExecutionTarget::Oci {
        platform: ExecutionPlatform {
          os: ExecutionOs::Linux,
          architecture: ExecutionArchitecture::Amd64,
        },
        isolation: ExecutionOciIsolation::Process | ExecutionOciIsolation::Hypervisor,
        ..
      }
    ));
    if let Some(factory) = &request.factory {
      assert!(isolated);
      assert_eq!(
        request.network,
        NetworkAccess::Restricted {
          allowed_hosts: vec!["api.openai.com".to_owned()]
        }
      );
      assert_eq!(factory.source, request.workspace);
      // The public backend receives the effective write authority, independently
      // of a broad source mount ceiling selected at signed admission.
      if factory.source.join("contracts").exists() {
        assert!(factory.source_read_only, "the rest of source must reject writes");
        assert_eq!(
          factory.source_writable_paths,
          vec![factory.source.join("contracts"), factory.source.join("plans/changes")]
        );
      }

      assert!(request.data_dir.starts_with(&factory.scratch));
      assert_ne!(factory.source, factory.scratch);
      assert_ne!(factory.source, factory.output);
      assert_ne!(factory.source, factory.protected_inputs);
      assert_eq!(factory.process_limit, 2);
      assert!(
        fs::metadata(&factory.protected_inputs)
          .unwrap()
          .permissions()
          .readonly()
      );
    } else {
      assert_eq!(
        request.network,
        if isolated {
          NetworkAccess::Disabled
        } else {
          NetworkAccess::Unrestricted
        }
      );
    }
    let exposed_identity = request
      .workload_identity
      .as_ref()
      .map(|identity| fs::read_to_string(identity).unwrap());
    if let Some(identity) = &exposed_identity {
      assert_eq!(identity, "signed-jwt");
    }
    let request_id = request.execution_id.clone();
    let (agent_stdin, runner_input) = tokio::io::duplex(4096);
    let (runner_output, agent_stdout) = tokio::io::duplex(4096);
    let (agent_stderr, runner_stderr) = tokio::io::duplex(64);
    drop(agent_stderr);
    tokio::spawn(fake_runner(request_id, runner_input, runner_output, exposed_identity));
    Ok(Box::new(FakeExecution {
      io: Some(ExecutionIo {
        stdin: Box::pin(agent_stdin) as ExecutionWriter,
        stdout: Box::pin(agent_stdout) as ExecutionReader,
        stderr: Box::pin(runner_stderr) as ExecutionReader,
      }),
      paths: ExecutionPaths {
        workspace: request.workspace,
        data_dir: request.data_dir,
        plugin_projection: runner.plugin_projection.clone(),
        cache: None,
      },
      destroyed: self.destroyed.clone(),
    }))
  }

  async fn cleanup_orphans(&self) -> Result<(), ExecutionError> {
    Ok(())
  }
}

#[async_trait]
impl RunningExecution for FakeExecution {
  fn paths(&self) -> &ExecutionPaths {
    &self.paths
  }

  fn take_io(&mut self) -> Result<ExecutionIo, ExecutionError> {
    self.io.take().ok_or(ExecutionError::IoTaken)
  }

  async fn sample_usage(&mut self) -> Result<ResourceUsage, ExecutionError> {
    Ok(ResourceUsage {
      elapsed_ms: 10,
      cpu_time_ms: 2,
      memory_current_bytes: 1024,
      memory_peak_bytes: 2048,
      disk_current_bytes: 4096,
      disk_peak_bytes: 4096,
      io_read_bytes: 12,
      io_written_bytes: 34,
      network_received_bytes: None,
      network_transmitted_bytes: None,
    })
  }

  async fn wait(&mut self) -> Result<ExecutionExit, ExecutionError> {
    Ok(ExecutionExit { code: Some(0) })
  }

  async fn kill(&mut self) -> Result<(), ExecutionError> {
    Ok(())
  }

  async fn destroy(self: Box<Self>) -> Result<(), ExecutionError> {
    self.destroyed.store(true, Ordering::SeqCst);
    Ok(())
  }
}

async fn fake_runner(
  request_id: String,
  input: tokio::io::DuplexStream,
  output: tokio::io::DuplexStream,
  exposed_identity: Option<String>,
) {
  fake_runner_outcome(request_id, input, output, exposed_identity, false, None).await;
}

async fn fake_runner_outcome(
  request_id: String,
  input: tokio::io::DuplexStream,
  mut output: tokio::io::DuplexStream,
  exposed_identity: Option<String>,
  fail: bool,
  finished_results: Option<Vec<serde_json::Value>>,
) {
  output
      .write_all(
        b"{\"type\":\"hello\",\"protocol_version\":1,\"octa_version\":\"0.3.0\",\"event_schema_version\":3,\"plugin_protocol_version\":1}\n",
      )
      .await
      .unwrap();
  let mut input = BufReader::new(input);
  let mut command = String::new();
  input.read_line(&mut command).await.unwrap();
  assert!(command.contains(&request_id));
  let start: serde_json::Value = serde_json::from_str(&command).unwrap();
  let id = serde_json::to_string(&request_id).unwrap();
  let mut messages = format!("{{\"type\":\"accepted\",\"request_id\":{id}}}\n");
  let results = if let Some(results) = finished_results {
    serde_json::to_string(&results).unwrap()
  } else if let Some(identity) = exposed_identity {
    let event = serde_json::json!({
      "type": "event",
      "request_id": request_id,
      "event": {
        "schema_version": 3,
        "sequence": 0,
        "timestamp": "2026-09-14T00:00:00Z",
        "category": "diagnostic",
        "data": {"message": identity.clone()}
      }
    });
    messages.push_str(&event.to_string());
    messages.push('\n');
    serde_json::to_string(&vec![serde_json::json!({"identity": identity})]).unwrap()
  } else if start["request"]["variables"]
    .as_object()
    .is_some_and(|variables| !variables.is_empty())
  {
    // Portable protocol observation only. Real signed author execution is
    // qualified separately through the released runner and actual backend.
    serde_json::to_string(&vec![serde_json::json!({
      "variables":start["request"]["variables"],
      "secrets_profile":start["request"]["secrets_profile"],
    })])
    .unwrap()
  } else {
    "[]".to_owned()
  };
  if fail {
    messages.push_str(&serde_json::json!({"type":"error","request_id":request_id,"message":results}).to_string());
    messages.push('\n');
  } else {
    messages.push_str(&format!(
      "{{\"type\":\"finished\",\"request_id\":{id},\"status\":\"succeeded\",\"results\":{results}}}\n"
    ));
  }
  output.write_all(messages.as_bytes()).await.unwrap();
}

fn specification(mode: RuntimeMode) -> JobSpecV1 {
  JobSpecV1 {
    protocol_version: AGENT_PROTOCOL_VERSION,
    job_id: "job/with/untrusted/path".to_owned(),
    attempt: 1,
    issued_at: 100,
    expires_at: 200,
    source: SourceSpec {
      provider: "git".to_owned(),
      plugin_version: "0.1.0".to_owned(),
      plugin_sha256: DIGEST.to_owned(),
      revision: "abcdef".to_owned(),
      reference: None,
      parameters: BTreeMap::new(),
    },
    octa: OctaSpec {
      version: "0.3.0".to_owned(),
      runner_sha256: DIGEST.to_owned(),
      runner_protocol: 1,
      event_schema: 3,
      plugin_protocol: 1,
      plugin_digests: BTreeMap::new(),
    },
    execution: ExecutionSpec {
      octafile: Some("Octafile.yml".to_owned()),
      commands: vec!["build".to_owned()],
      variables: BTreeMap::new(),
      arguments: Vec::new(),
      concurrency: None,
      parallel: false,
      failfast: true,
      secrets_profile: None,
    },
    runtime: RuntimeSpec {
      target: match mode {
        RuntimeMode::Native => RuntimeTarget::Native {
          platform: octacity_protocol::PlatformSpec {
            os: PlatformOs::Linux,
            architecture: PlatformArchitecture::Amd64,
          },
        },
        RuntimeMode::Oci => RuntimeTarget::Oci {
          platform: octacity_protocol::PlatformSpec {
            os: PlatformOs::Linux,
            architecture: PlatformArchitecture::Amd64,
          },
          isolation: ProtocolOciIsolation::Hypervisor,
          image: format!("registry.example.com/build@sha256:{DIGEST}"),
        },
      },
      cpu_millis: 1000,
      memory_bytes: 512 * 1024 * 1024,
      writable_disk_bytes: 1024 * 1024 * 1024,
      timeout_seconds: 30,
      network: match mode {
        RuntimeMode::Native => NetworkPolicy::Unrestricted,
        RuntimeMode::Oci => NetworkPolicy::Disabled,
      },
      workload_identity_profile: None,
    },
    cache: None,
    outputs: OutputLimits {
      artifact_count: 0,
      artifact_bytes: 0,
      report_count: 0,
      report_bytes: 0,
      single_output_bytes: 0,
    },
  }
}

fn runner() -> RunnerInstallation {
  RunnerInstallation {
    root: PathBuf::from("/opt/octa"),
    executable: PathBuf::from("/opt/octa/octa-runner"),
    plugins_dir: PathBuf::from("/opt/octa/plugins"),
    default_plugin_lock: PathBuf::from("/opt/octa/Octa.lock"),
    sha256: DIGEST.to_owned(),
    capabilities: RunnerCapabilities {
      octa_version: "0.3.0".to_owned(),
      runner_protocols: vec![1],
      event_schemas: vec![3],
      plugin_protocols: vec![1],
      octafile_versions: vec![1],
      platform: "any".to_owned(),
      features: Vec::new(),
      build_commit: None,
    },
    plugins: BTreeMap::new(),
  }
}

fn executor(
  work_root: &Path,
  source: Arc<dyn SourceMaterializer>,
  backend: Option<Arc<dyn ExecutionBackend>>,
) -> JobExecutor {
  executor_with_identity(
    work_root,
    source,
    Arc::new(FileWorkloadIdentityProvider::default()),
    backend,
  )
}

fn executor_with_identity(
  work_root: &Path,
  source: Arc<dyn SourceMaterializer>,
  identity: Arc<dyn WorkloadIdentityProvider>,
  backend: Option<Arc<dyn ExecutionBackend>>,
) -> JobExecutor {
  let backends = backend
    .map(|backend| BTreeMap::from([(RuntimeMode::Native, backend)]))
    .unwrap_or_else(|| {
      BTreeMap::from([(
        RuntimeMode::Oci,
        Arc::new(FakeBackend {
          starts: Arc::new(AtomicUsize::new(0)),
          destroyed: Arc::new(AtomicBool::new(false)),
        }) as Arc<dyn ExecutionBackend>,
      )])
    });
  JobExecutor::new(
    runner(),
    source,
    identity,
    backends,
    JobExecutorConfig {
      work_root: work_root.to_owned(),
      max_workspace_bytes: 2 * 1024 * 1024 * 1024,
      allow_unrestricted_network: true,
      allowed_network_hosts: vec!["vault.example.com".to_owned()],
      max_output_limits: OutputLimits {
        artifact_count: 16,
        artifact_bytes: 16 * 1024 * 1024,
        report_count: 16,
        report_bytes: 16 * 1024 * 1024,
        single_output_bytes: 16 * 1024 * 1024,
      },
      cancellation_grace: Duration::from_secs(1),
      runner_supervision: RunnerSupervisionPolicy::default(),
      external_executables: BTreeMap::new(),
      factory_permissions: None,
    },
  )
  .unwrap()
}

#[tokio::test]
async fn runs_a_verified_job_through_the_selected_backend_and_cleans_up() {
  let work_root = tempfile::tempdir().unwrap();
  let source_calls = Arc::new(AtomicUsize::new(0));
  let starts = Arc::new(AtomicUsize::new(0));
  let destroyed = Arc::new(AtomicBool::new(false));
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: source_calls.clone(),
      fail: false,
    }),
    Some(Arc::new(FakeBackend {
      starts: starts.clone(),
      destroyed: destroyed.clone(),
    })),
  );
  let spec = specification(RuntimeMode::Native);
  let (events, _receiver) = mpsc::channel(8);
  let completion = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.clone().into(),
        source_credentials: BTreeMap::new(),
        cache_grant: None,
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap();

  assert_eq!(completion.runner().status, RunStatus::Succeeded);
  assert_eq!(completion.source().unwrap().revision, spec.source.revision);
  assert_eq!(completion.output_limits(), &spec.outputs);
  assert_eq!(source_calls.load(Ordering::SeqCst), 1);
  assert_eq!(starts.load(Ordering::SeqCst), 1);
  assert!(destroyed.load(Ordering::SeqCst));
  assert!(completion.workspace().join("Octafile.yml").is_file());
  completion.cleanup().await.unwrap();
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn rejects_unknown_workload_identity_before_source_activity() {
  let work_root = tempfile::tempdir().unwrap();
  let source_calls = Arc::new(AtomicUsize::new(0));
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: source_calls.clone(),
      fail: false,
    }),
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let mut spec = specification(RuntimeMode::Native);
  spec.runtime.workload_identity_profile = Some("ci".to_owned());
  let (events, _receiver) = mpsc::channel(1);
  let error = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.into(),
        source_credentials: BTreeMap::new(),
        cache_grant: None,
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap_err();

  assert!(matches!(
    error.error(),
    JobError::WorkloadIdentity(error) if matches!(**error, WorkloadIdentityError::UnknownProfile(_))
  ));
  assert_eq!(source_calls.load(Ordering::SeqCst), 0);
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn provisions_identity_for_execution_and_revokes_it_before_completion() {
  let work_root = tempfile::tempdir().unwrap();
  let identity_source = tempfile::NamedTempFile::new().unwrap();
  fs::write(identity_source.path(), "signed-jwt").unwrap();
  let provider = Arc::new(FileWorkloadIdentityProvider::new(BTreeMap::from([(
    "ci".to_owned(),
    identity_source.path().to_owned(),
  )])));
  let executor = executor_with_identity(
    work_root.path(),
    Arc::new(FakeSource {
      calls: Arc::new(AtomicUsize::new(0)),
      fail: false,
    }),
    provider,
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let mut spec = specification(RuntimeMode::Native);
  spec.runtime.workload_identity_profile = Some("ci".to_owned());
  let (events, mut receiver) = mpsc::channel(8);

  let completion = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.into(),
        source_credentials: BTreeMap::new(),
        cache_grant: None,
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap();
  let job_root = completion.workspace().parent().unwrap();
  assert!(!job_root.join("identity").exists());
  let event = receiver.recv().await.unwrap();
  let RunnerStreamItem::Event(event) = event else {
    panic!("expected the redacted runner event");
  };
  assert_eq!(event.data["message"], "[redacted]");
  assert_eq!(completion.runner().results[0]["identity"], "[redacted]");
  completion.cleanup().await.unwrap();
}

struct SlowIdentityProvider {
  inner: FileWorkloadIdentityProvider,
  cancelled: Arc<AtomicBool>,
}

#[async_trait]
impl WorkloadIdentityProvider for SlowIdentityProvider {
  fn supports(&self, profile: &str) -> bool {
    self.inner.supports(profile)
  }

  async fn provision(
    &self,
    profile: &str,
    root: &Path,
    cancellation: &CancellationToken,
  ) -> Result<WorkloadIdentityLease, WorkloadIdentityError> {
    let lease = self.inner.provision(profile, root, cancellation).await?;
    tokio::select! {
      () = tokio::time::sleep(Duration::from_secs(2)) => {},
      () = cancellation.cancelled() => { self.cancelled.store(true, Ordering::SeqCst); }
    }
    // A provider may finish issuing a lease concurrently with cancellation.
    Ok(lease)
  }
}

#[tokio::test]
async fn preparation_timeout_drains_and_revokes_a_late_identity_lease() {
  let root = tempfile::tempdir().unwrap();
  let token = tempfile::NamedTempFile::new().unwrap();
  fs::write(token.path(), "signed-jwt").unwrap();
  let cancelled = Arc::new(AtomicBool::new(false));
  let starts = Arc::new(AtomicUsize::new(0));
  let executor = executor_with_identity(
    root.path(),
    Arc::new(FakeSource {
      calls: Arc::new(AtomicUsize::new(0)),
      fail: false,
    }),
    Arc::new(SlowIdentityProvider {
      inner: FileWorkloadIdentityProvider::new(BTreeMap::from([("ci".to_owned(), token.path().to_owned())])),
      cancelled: cancelled.clone(),
    }),
    Some(Arc::new(FakeBackend {
      starts: starts.clone(),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let mut spec = specification(RuntimeMode::Native);
  spec.runtime.timeout_seconds = 1;
  spec.runtime.workload_identity_profile = Some("ci".to_owned());
  let (events, _receiver) = mpsc::channel(8);
  let started = Instant::now();
  let failure = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.into(),
        source_credentials: BTreeMap::new(),
        cache_grant: None,
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap_err();
  assert!(matches!(failure.error(), JobError::TimedOut));
  assert!(
    cancelled.load(Ordering::SeqCst),
    "provisioning must observe deadline cancellation"
  );
  assert!(
    started.elapsed() < Duration::from_millis(1500),
    "preparation must obey the execution ceiling"
  );
  assert_eq!(starts.load(Ordering::SeqCst), 0);
  assert!(
    !root
      .path()
      .join(execution_id(&specification(RuntimeMode::Native).job_id, 1))
      .join("identity")
      .exists()
  );
  failure.cleanup().await.unwrap();
}

#[tokio::test]
async fn rejects_an_unavailable_backend_without_materializing_source() {
  let work_root = tempfile::tempdir().unwrap();
  let source_calls = Arc::new(AtomicUsize::new(0));
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: source_calls.clone(),
      fail: false,
    }),
    None,
  );
  let spec = specification(RuntimeMode::Native);
  let (events, _receiver) = mpsc::channel(1);
  let error = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.into(),
        source_credentials: BTreeMap::new(),
        cache_grant: None,
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap_err();
  assert!(matches!(
    error.error(),
    JobError::RuntimeUnavailable(RuntimeMode::Native)
  ));
  assert_eq!(source_calls.load(Ordering::SeqCst), 0);
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn retains_a_failed_workspace_for_ordered_caller_cleanup() {
  let work_root = tempfile::tempdir().unwrap();
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: Arc::new(AtomicUsize::new(0)),
      fail: true,
    }),
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let spec = specification(RuntimeMode::Native);
  let (events, _receiver) = mpsc::channel(1);
  let failure = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.into(),
        source_credentials: BTreeMap::new(),
        cache_grant: None,
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap_err();
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_some());
  failure.cleanup().await.unwrap();
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
}

#[tokio::test]
async fn startup_cleanup_removes_only_owned_job_directories() {
  let work_root = tempfile::tempdir().unwrap();
  let owned = work_root
    .path()
    .join("job-0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
  let operator_file = work_root.path().join("README");
  fs::create_dir(&owned).unwrap();
  fs::write(owned.join("partial"), "data").unwrap();
  fs::write(&operator_file, "do not remove").unwrap();
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: Arc::new(AtomicUsize::new(0)),
      fail: false,
    }),
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );

  executor.cleanup_orphans().await.unwrap();

  assert!(!owned.exists());
  assert!(operator_file.exists());
}

#[test]
fn preserves_backend_cancellation_and_timeout_as_job_outcomes() {
  assert!(matches!(
    map_runner_error(RunnerSupervisionError::Execution(ExecutionError::Cancelled)),
    JobError::Cancelled
  ));
  assert!(matches!(
    map_runner_error(RunnerSupervisionError::Execution(ExecutionError::TimedOut {
      operation: "fixture startup",
    })),
    JobError::TimedOut
  ));
  assert!(matches!(
    map_runner_error(RunnerSupervisionError::StartupTimeout),
    JobError::TimedOut
  ));
  assert!(matches!(
    map_runner_error(RunnerSupervisionError::Protocol("broken".to_owned())),
    JobError::Runner(_)
  ));
}

#[test]
fn permits_an_unschedulable_executor_but_rejects_invalid_policies() {
  let work_root = tempfile::tempdir().unwrap();
  let source = Arc::new(FakeSource {
    calls: Arc::new(AtomicUsize::new(0)),
    fail: false,
  });
  let config = JobExecutorConfig {
    work_root: work_root.path().to_owned(),
    max_workspace_bytes: 1024,
    allow_unrestricted_network: true,
    allowed_network_hosts: Vec::new(),
    max_output_limits: OutputLimits {
      artifact_count: 0,
      artifact_bytes: 0,
      report_count: 0,
      report_bytes: 0,
      single_output_bytes: 0,
    },
    cancellation_grace: Duration::from_secs(1),
    runner_supervision: RunnerSupervisionPolicy::default(),
    external_executables: BTreeMap::new(),
    factory_permissions: None,
  };
  assert!(
    JobExecutor::new(
      runner(),
      source.clone(),
      Arc::new(FileWorkloadIdentityProvider::default()),
      BTreeMap::new(),
      config.clone()
    )
    .is_ok()
  );

  let backend = Arc::new(FakeBackend {
    starts: Arc::new(AtomicUsize::new(0)),
    destroyed: Arc::new(AtomicBool::new(false)),
  }) as Arc<dyn ExecutionBackend>;
  let mut invalid = config;
  invalid.max_workspace_bytes = 0;
  assert!(
    JobExecutor::new(
      runner(),
      source,
      Arc::new(FileWorkloadIdentityProvider::default()),
      BTreeMap::from([(RuntimeMode::Native, backend)]),
      invalid
    )
    .is_err()
  );
}

#[tokio::test]
async fn rejects_workspace_limits_and_pre_execution_cancellation() {
  let work_root = tempfile::tempdir().unwrap();
  let source_calls = Arc::new(AtomicUsize::new(0));
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: source_calls.clone(),
      fail: false,
    }),
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let (events, _receiver) = mpsc::channel(1);
  let mut oversized = specification(RuntimeMode::Native);
  oversized.runtime.writable_disk_bytes = 3 * 1024 * 1024 * 1024;
  assert!(matches!(
    executor
      .execute(
        ExecuteJobRequest {
          spec: oversized.into(),
          source_credentials: BTreeMap::new(),
          cache_grant: None,
          protected_inputs: Vec::new(),
        },
        CancellationToken::new(),
        &events,
      )
      .await,
    Err(error) if matches!(error.error(), JobError::WorkspaceLimit { .. })
  ));

  let cancelled = CancellationToken::new();
  cancelled.cancel();
  assert!(matches!(
    executor
      .execute(
        ExecuteJobRequest {
          spec: specification(RuntimeMode::Native).into(),
          source_credentials: BTreeMap::new(),
          cache_grant: None,
          protected_inputs: Vec::new(),
        },
        cancelled,
        &events,
      )
      .await,
    Err(error) if matches!(error.error(), JobError::Cancelled)
  ));
  assert_eq!(source_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn rejects_network_and_output_policy_before_source_activity() {
  let work_root = tempfile::tempdir().unwrap();
  let source_calls = Arc::new(AtomicUsize::new(0));
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: source_calls.clone(),
      fail: false,
    }),
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let (events, _receiver) = mpsc::channel(8);

  let mut network = specification(RuntimeMode::Native);
  network.runtime.network = NetworkPolicy::Restricted {
    allowed_hosts: vec!["exfiltration.example.com".to_owned()],
  };
  assert!(matches!(
    executor
      .execute(
        ExecuteJobRequest {
          spec: network.into(),
          source_credentials: BTreeMap::new(),
          cache_grant: None,
          protected_inputs: Vec::new(),
        },
        CancellationToken::new(),
        &events,
      )
      .await,
    Err(error) if matches!(error.error(), JobError::NetworkPolicy(_))
  ));

  let mut outputs = specification(RuntimeMode::Native);
  outputs.outputs = OutputLimits {
    artifact_count: 1,
    artifact_bytes: 17 * 1024 * 1024,
    report_count: 0,
    report_bytes: 0,
    single_output_bytes: 17 * 1024 * 1024,
  };
  assert!(matches!(
    executor
      .execute(
        ExecuteJobRequest {
          spec: outputs.into(),
          source_credentials: BTreeMap::new(),
          cache_grant: None,
          protected_inputs: Vec::new(),
        },
        CancellationToken::new(),
        &events,
      )
      .await,
    Err(error) if matches!(error.error(), JobError::OutputLimit)
  ));
  assert_eq!(source_calls.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn rejects_cache_authority_without_local_support_and_cleans_the_job() {
  let work_root = tempfile::tempdir().unwrap();
  let executor = executor(
    work_root.path(),
    Arc::new(FakeSource {
      calls: Arc::new(AtomicUsize::new(0)),
      fail: false,
    }),
    Some(Arc::new(FakeBackend {
      starts: Arc::new(AtomicUsize::new(0)),
      destroyed: Arc::new(AtomicBool::new(false)),
    })),
  );
  let (events, _receiver) = mpsc::channel(8);
  let mut spec = specification(RuntimeMode::Native);
  spec.cache = Some(CachePolicy {
    namespace: "project/main".to_owned(),
    read: true,
    write: true,
  });
  let failure = executor
    .execute(
      ExecuteJobRequest {
        spec: spec.into(),
        source_credentials: BTreeMap::new(),
        cache_grant: Some(BeginCacheSessionResponse {
          protocol_version: 1,
          request_id: "cache-begin".to_owned(),
          session_id: "cache-session".to_owned(),
          scope_id: "scope".to_owned(),
          remote: None,
        }),
        protected_inputs: Vec::new(),
      },
      CancellationToken::new(),
      &events,
    )
    .await
    .unwrap_err();
  assert!(matches!(failure.error(), JobError::Invalid(message) if message.contains("not configured")));
  failure.cleanup().await.unwrap();
  assert!(fs::read_dir(work_root.path()).unwrap().next().is_none());
}

#[test]
fn translates_every_runtime_target_variant() {
  let native = specification(RuntimeMode::Native);
  assert!(matches!(
    legacy_execution_target(&native.runtime),
    ExecutionTarget::Native { .. }
  ));

  let mut oci = specification(RuntimeMode::Oci);
  let root = legacy_execution_target(&oci.runtime);
  assert!(matches!(
    root,
    ExecutionTarget::Oci {
      isolation: ExecutionOciIsolation::Hypervisor,
      ..
    }
  ));
  if let RuntimeTarget::Oci {
    platform, isolation, ..
  } = &mut oci.runtime.target
  {
    platform.os = PlatformOs::Windows;
    platform.architecture = PlatformArchitecture::Arm64;
    *isolation = ProtocolOciIsolation::Process;
  }
  let root = legacy_execution_target(&oci.runtime);
  assert!(matches!(
    root,
    ExecutionTarget::Oci {
      platform: ExecutionPlatform {
        os: ExecutionOs::Windows,
        architecture: ExecutionArchitecture::Arm64,
      },
      isolation: ExecutionOciIsolation::Process,
      ..
    }
  ));
}
