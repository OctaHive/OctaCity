use super::*;
use octacity_changeset::{GitCaptureTool, GitChangeSetCapturer};
use serde_json::{Value, json};

#[tokio::test]
async fn coder_report_reaches_the_git_commit_without_controlling_capture_success() {
  let git = std::env::split_paths(&std::env::var_os("PATH").unwrap())
    .find_map(|dir| dir.join("git").canonicalize().ok())
    .expect("Git is required for ChangeSet tests");
  let origin = tempfile::tempdir().unwrap();
  git_output(&git, origin.path(), &["init", "--quiet", "--initial-branch=main"]);
  fs::write(origin.path().join("login.txt"), "base\n").unwrap();
  git_output(&git, origin.path(), &["add", "--all"]);
  git_output(&git, origin.path(), &["commit", "--quiet", "-m", "base"]);
  let base = git_output(&git, origin.path(), &["rev-parse", "HEAD"]);
  let capturer = Arc::new(
    GitChangeSetCapturer::new(GitCaptureTool {
      executable: git.clone(),
      identity: FactoryImmutableReferenceV3 {
        identity: "git".into(),
        version: git_output(&git, origin.path(), &["--version"]),
        sha256: hex::encode(Sha256::digest(fs::read(&git).unwrap())),
      },
    })
    .unwrap(),
  );

  let proposal = "fix(codex): clarify the login error";
  let fallback = "chore(factory): capture candidate changes";
  for (style, proposed, valid_record, expected) in [
    (ChangeSetCommitStyleV3::ConventionalV2, json!(proposal), true, proposal),
    (
      ChangeSetCommitStyleV3::ConventionalV2,
      json!("fix: ".to_owned() + &"a".repeat(80)),
      true,
      fallback,
    ),
    (ChangeSetCommitStyleV3::ConventionalV2, json!(""), true, fallback),
    (ChangeSetCommitStyleV3::ConventionalV2, Value::Null, true, fallback),
    (ChangeSetCommitStyleV3::ConventionalV2, json!(proposal), false, fallback),
    (
      ChangeSetCommitStyleV3::ConventionalV1,
      json!(proposal),
      true,
      "chore(factory): update docs/stand.md (+1 file)",
    ),
  ] {
    let mut fixture =
      protected_octafile_fixture(b"version: 1\ntasks:\n  implement:\n    shell: echo managed\n", None).await;
    let mut record = json!({
      "format_version":1, "outcome":"completed", "harness_identifiers":{},
      "usage":{"input_tokens":1,"output_tokens":1},
      "structured_result":{"result":{"passed":true},"commit_subject":proposed},
    });
    if !valid_record {
      record.as_object_mut().unwrap().remove("usage");
    }
    let spec = &mut fixture.spec;
    spec.source.revision.clone_from(&base);
    spec.execution.workspace_root = Some(FACTORY_WORKSPACE_ROOT.into());
    let mut causality = capture_causality();
    let attempt = causality.node_attempt_id.clone();
    causality.change_set_capture.as_mut().unwrap().commit_style = Some(style);
    spec.required_enforcement.extend(causality.enforcement_extensions());
    spec.factory = Some(causality);
    spec.outputs = OutputLimits {
      artifact_count: 3,
      artifact_bytes: 16384,
      report_count: 1,
      report_bytes: 16384,
      single_output_bytes: 16384,
    };
    spec.permissions.outputs = FactoryOutputPermissionsV3 {
      kinds: vec![
        "change-set-manifest.json".into(),
        "change-set.bundle".into(),
        "change-set.patch".into(),
        "codex-run-result".into(),
      ],
      max_artifact_count: 3,
      max_artifact_bytes: 16384,
      max_report_count: 1,
      max_report_bytes: 16384,
    };
    spec
      .validate(&JobBinding {
        job_id: &spec.job_id,
        attempt: spec.attempt,
        now: spec.issued_at,
      })
      .unwrap();
    let mut executor = fixture.executor.with_change_set_capturer(capturer.clone());
    executor.factory_permissions = Some(spec.permissions.clone());
    executor.source = Arc::new(LocalGitSource {
      git: git.clone(),
      origin: origin.path().to_owned(),
    });
    let route = executor.execution_backends.values_mut().next().unwrap();
    route.factory_enforcement.insert(style.required_enforcement());
    route.backend = Arc::new(ReportBackend(record));
    let (events, _receiver) = mpsc::channel(16);
    let completion = executor
      .execute(
        ExecuteJobRequest {
          spec: fixture.spec.into(),
          protected_inputs: fixture.inputs,
          source_credentials: BTreeMap::new(),
          cache_grant: None,
        },
        CancellationToken::new(),
        &events,
      )
      .await
      .unwrap();
    let captured = completion.change_set().unwrap();
    let bundle = captured.root.join(&captured.manifest.bundle.name);
    // The thin bundle requires the base commit. Import it independently of
    // the workspace that the executor is about to remove.
    let inspection = tempfile::tempdir().unwrap();
    git_output(
      &git,
      origin.path(),
      &[
        "clone",
        "--quiet",
        "--bare",
        "--no-local",
        ".",
        inspection.path().to_str().unwrap(),
      ],
    );
    git_output(
      &git,
      inspection.path(),
      &[
        "fetch",
        "--quiet",
        "--no-auto-maintenance",
        bundle.to_str().unwrap(),
        &format!("refs/octacity/capture/{attempt}"),
      ],
    );
    assert_eq!(
      git_output(
        &git,
        inspection.path(),
        &["show", "-s", "--format=%at|%ct%n%B", "FETCH_HEAD"]
      ),
      format!("1767225600|1767225600\n{expected}\n\nFactory-Node-Attempt: {attempt}"),
      "case {style:?} with valid report {valid_record}"
    );
    assert!(
      !completion.workspace().join(".git/FETCH_HEAD").exists(),
      "inspecting the captured bundle must leave Git metadata in the Job workspace untouched"
    );
    completion.cleanup().await.unwrap();
    fixture.server.await.unwrap();
  }
}

struct LocalGitSource {
  git: PathBuf,
  origin: PathBuf,
}

#[async_trait]
impl SourceMaterializer for LocalGitSource {
  fn verify(&self, _: &SourceSpec) -> Result<(), SourceError> {
    Ok(())
  }

  async fn materialize(
    &self,
    _: &SourceSpec,
    request: SourceMaterializationRequest,
    _: Duration,
    _: Duration,
    _: CancellationToken,
  ) -> Result<MaterializedSource, SourceError> {
    git_output(
      &self.git,
      &self.origin,
      &[
        "clone",
        "--quiet",
        "--no-local",
        ".",
        request.destination.to_str().unwrap(),
      ],
    );
    let revision = git_output(&self.git, &request.destination, &["rev-parse", "HEAD"]);
    assert_eq!(revision, request.revision);
    Ok(MaterializedSource {
      revision,
      provenance: BTreeMap::new(),
      progress: vec![],
      diagnostics: vec![],
    })
  }
}

struct ReportBackend(Value);

#[async_trait]
impl ExecutionBackend for ReportBackend {
  async fn start(
    &self,
    runner: &RunnerProgram,
    request: StartExecution,
    _: CancellationToken,
  ) -> Result<Box<dyn RunningExecution>, ExecutionError> {
    let layout = request.factory.as_ref().unwrap();
    assert!(layout.workspace_anchor);
    fs::create_dir(layout.source.join("docs")).unwrap();
    fs::write(layout.source.join("docs/stand.md"), "updated docs\n").unwrap();
    fs::write(layout.source.join("login.txt"), "clear login diagnostics\n").unwrap();
    fs::write(layout.output.join("result.json"), serde_json::to_vec(&self.0).unwrap()).unwrap();
    let reports = json!({"run_id":1,"tasks":[{"task_id":1,"reports":[{
      "name":"codex-run-result", "path":"output/result.json", "format":"octa.codex.result.v1"
    }]}]});
    let (stdin, runner_input) = tokio::io::duplex(4096);
    let (runner_output, stdout) = tokio::io::duplex(4096);
    tokio::spawn(fake_runner_outcome(
      request.execution_id,
      runner_input,
      runner_output,
      None,
      false,
      Some(vec![reports]),
    ));
    Ok(Box::new(FakeExecution {
      io: Some(ExecutionIo {
        stdin: Box::pin(stdin),
        stdout: Box::pin(stdout),
        stderr: Box::pin(tokio::io::empty()),
      }),
      paths: ExecutionPaths {
        workspace: request.workspace,
        data_dir: request.data_dir,
        plugin_projection: runner.plugin_projection.clone(),
        cache: None,
      },
      destroyed: Arc::new(AtomicBool::new(false)),
    }))
  }

  async fn cleanup_orphans(&self) -> Result<(), ExecutionError> {
    Ok(())
  }
}

fn git_output(git: &Path, work: &Path, args: &[&str]) -> String {
  let output = std::process::Command::new(git)
    .env_clear()
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    .current_dir(work)
    .args([
      "-c",
      "user.name=Coder fixture",
      "-c",
      "user.email=fixture@octacity.invalid",
    ])
    .args(args)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "git {args:?}: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).unwrap().trim().to_owned()
}
