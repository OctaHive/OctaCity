use std::{
  fs,
  path::{Path, PathBuf},
  process::Command,
};

use octacity_private_fs::create_private_directory;
use octacity_protocol::{
  ChangeSetBinaryPolicyV3, ChangeSetCapturePolicyV3, ChangeSetCaptureV3, ChangeSetSecretPatternV3,
  FactoryImmutableReferenceV3,
};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

use super::{
  CaptureError, CapturePolicyViolation, CaptureRequest, ChangeSetCapturer as _, ChangeSetMaterializer as _,
  GitCaptureTool, GitChangeSetCapturer, GitChangeSetMaterializer, MaterializationRequest,
};

#[tokio::test]
async fn creates_reproducible_hook_free_bundle_manifest_patch_and_provenance() {
  let git = git_executable();
  let root = TempDir::new().unwrap();
  let origin = root.path().join("origin");
  fs::create_dir(&origin).unwrap();
  git_run(&git, &origin, &["init", "--quiet", "--initial-branch=main"]);
  // A normal shallow checkout omits real parents, rather than just marking a
  // root commit shallow. Capture must retain this boundary in its private Git.
  git_run_with_identity(
    &git,
    &origin,
    &["commit", "--quiet", "--allow-empty", "-m", "earlier history"],
  );
  fs::write(origin.join("existing.txt"), "base\n").unwrap();
  git_run(&git, &origin, &["add", "--all"]);
  git_run_with_identity(&git, &origin, &["commit", "--quiet", "-m", "base"]);
  let workspace = root.path().join("workspace");
  assert!(
    git_command(&git)
      .args(["clone", "--quiet", "--depth=1", "--no-local"])
      .arg(&origin)
      .arg(&workspace)
      .status()
      .unwrap()
      .success()
  );
  assert!(workspace.join(".git/shallow").is_file());
  let base = git_output(&git, &workspace, &["rev-parse", "HEAD"]);

  let hooks = workspace.join(".git/hooks");
  let hook = hooks.join("pre-commit");
  fs::write(&hook, "#!/bin/sh\nexit 93\n").unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
  }
  fs::write(workspace.join("existing.txt"), "candidate\n").unwrap();
  fs::write(workspace.join("new.txt"), "new\n").unwrap();

  let instruction = ChangeSetCaptureV3 {
    retained_paths: Vec::new(),
    author_name: "OctaCity Factory".to_owned(),
    author_email: "factory@octacity.invalid".to_owned(),
    committed_at: 1,
    commit_style: None,
    patch_max_bytes: Some(64 * 1024),
    policy: policy(),

    observation: None,
  };
  let capturer = GitChangeSetCapturer::new(GitCaptureTool {
    executable: git.clone(),
    identity: FactoryImmutableReferenceV3 {
      identity: "git".to_owned(),
      version: git_output(&git, &workspace, &["--version"]),
      sha256: digest(&git),
    },
  })
  .unwrap();

  let first_dir = root.path().join("first");
  fs::create_dir(&first_dir).unwrap();
  let first = capturer
    .capture(
      CaptureRequest {
        workspace: workspace.clone(),
        destination: first_dir.clone(),
        base_revision: base.clone(),
        bundle_base_revision: base.clone(),
        node_attempt_id: "00000000-0000-0000-0000-000000000003".to_owned(),
        instruction: instruction.clone(),

        observation: None,
        commit_subject: None,
      },
      CancellationToken::new(),
    )
    .await
    .unwrap();

  let second_dir = root.path().join("second");
  fs::create_dir(&second_dir).unwrap();
  let second = capturer
    .capture(
      CaptureRequest {
        workspace: workspace.clone(),
        destination: second_dir.clone(),
        base_revision: base.clone(),
        bundle_base_revision: base.clone(),
        node_attempt_id: "00000000-0000-0000-0000-000000000003".to_owned(),
        instruction: instruction.clone(),

        observation: None,
        commit_subject: None,
      },
      CancellationToken::new(),
    )
    .await
    .unwrap();

  assert_eq!(first.manifest, second.manifest);
  assert_eq!(first.manifest_file.sha256, second.manifest_file.sha256);
  assert_eq!(first.manifest.base_revision, base);
  assert_eq!(first.manifest.changed_paths.len(), 2);
  assert_eq!(first.manifest.changed_paths[0].path, "existing.txt");
  assert_eq!(first.manifest.changed_paths[0].new_mode, "100644");
  assert_eq!(first.manifest.changed_paths[1].path, "new.txt");
  let manifest = serde_json::to_value(&first.manifest).unwrap();
  assert_eq!(
    manifest["changed_paths"][0]["content_sha256"],
    hex::encode(Sha256::digest(b"candidate\n"))
  );
  assert_eq!(
    manifest["changed_paths"][1]["content_sha256"],
    hex::encode(Sha256::digest(b"new\n"))
  );
  assert_eq!(first.manifest.capture_tool.identity, "git");
  assert!(first.manifest.bundle.size_bytes > 0);
  assert!(first.manifest.patch.as_ref().unwrap().size_bytes > 0);
  assert_eq!(git_output(&git, &workspace, &["rev-parse", "HEAD"]), base);
  git_run(
    &git,
    &workspace,
    &[
      "bundle",
      "verify",
      first_dir.join("change-set.bundle").to_str().unwrap(),
    ],
  );
  let inspection = root.path().join("inspection");
  git_run(
    &git,
    root.path(),
    &[
      "clone",
      "--quiet",
      "--no-local",
      workspace.to_str().unwrap(),
      inspection.to_str().unwrap(),
    ],
  );
  git_run(
    &git,
    &inspection,
    &[
      "fetch",
      "--quiet",
      first_dir.join("change-set.bundle").to_str().unwrap(),
      "refs/octacity/capture/00000000-0000-0000-0000-000000000003",
    ],
  );
  assert_eq!(
    git_output(
      &git,
      &inspection,
      &["show", "-s", "--format=%an|%ae|%at|%ct|%P|%s", "FETCH_HEAD"]
    ),
    format!(
      "OctaCity Factory|factory@octacity.invalid|1|1|{base}|OctaCity Factory Node 00000000-0000-0000-0000-000000000003"
    )
  );
  assert!(!first_dir.join("capture.git").exists());
}

#[tokio::test]
async fn rematerializes_exact_candidate_lineage_from_original_base_without_remote_authority() {
  let fixture = CaptureFixture::new();
  fs::remove_file(fixture.workspace.join("existing.txt")).unwrap();
  fs::create_dir_all(fixture.workspace.join("nested/deep")).unwrap();
  fs::write(fixture.workspace.join("rename-source.txt"), "rename me\n").unwrap();
  git_run(&fixture.git, &fixture.workspace, &["add", "rename-source.txt"]);
  git_run_with_identity(
    &fixture.git,
    &fixture.workspace,
    &["commit", "--quiet", "-m", "fixture predecessor"],
  );
  let predecessor = git_output(&fixture.git, &fixture.workspace, &["rev-parse", "HEAD"]);
  // Capture requires the signed base to be the checked-out commit. This
  // fixture models a rename in the candidate while retaining a single parent.
  fs::rename(
    fixture.workspace.join("rename-source.txt"),
    fixture.workspace.join("nested/deep/renamed.txt"),
  )
  .unwrap();
  fs::write(fixture.workspace.join("nested/deep/binary.bin"), [0, 1, 2, 255]).unwrap();
  let executable = fixture.workspace.join("nested/tool.sh");
  fs::write(&executable, "#!/bin/sh\nexit 0\n").unwrap();
  #[cfg(unix)]
  {
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();
  }
  let mut capture_policy = policy();
  capture_policy.binary_policy = ChangeSetBinaryPolicyV3::Allow;
  let captured = fixture
    .capture("round-trip", &predecessor, capture_policy.clone())
    .await
    .unwrap();
  let bundle = captured.root.join("change-set.bundle");
  let manifest = captured.root.join("change-set-manifest.json");
  assert_eq!(
    git_output(&fixture.git, &fixture.workspace, &["rev-parse", "HEAD"]),
    predecessor
  );

  let materializer = GitChangeSetMaterializer::new(GitCaptureTool {
    executable: fixture.git.clone(),
    identity: captured.manifest.capture_tool.clone(),
  })
  .unwrap();
  for name in [
    "first-materialization",
    "second-materialization",
    "recapture-on-work-base",
    "tampered-content",
    "tampered-cumulative",
  ] {
    let workspace = fixture._root.path().join(name);
    create_private_directory(&workspace).unwrap();
    git_run(
      &fixture.git,
      fixture._root.path(),
      &[
        "clone",
        "--quiet",
        "--no-local",
        fixture.workspace.to_str().unwrap(),
        workspace.to_str().unwrap(),
      ],
    );
    git_run(&fixture.git, &workspace, &["reset", "--hard", "--quiet", &fixture.base]);
    let hook = workspace.join(".git/hooks/post-checkout");
    fs::write(&hook, "#!/bin/sh\nexit 97\n").unwrap();
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let scratch = fixture._root.path().join(format!("{name}-scratch"));
    create_private_directory(&scratch).unwrap();
    let selected_manifest = if name.starts_with("tampered-") {
      let mut changed = captured.manifest.clone();
      let paths = if name == "tampered-cumulative" {
        &mut changed.cumulative_changes.as_mut().unwrap().changed_paths
      } else {
        &mut changed.changed_paths
      };
      paths.iter_mut().find(|file| file.status != "D").unwrap().content_sha256 = Some("0".repeat(64));
      let path = captured.root.join("tampered-manifest.json");
      let mut bytes = serde_json::to_vec(&changed).unwrap();
      bytes.push(b'\n');
      fs::write(&path, bytes).unwrap();
      path
    } else {
      manifest.clone()
    };
    let result = materializer
      .materialize(
        MaterializationRequest {
          workspace: workspace.clone(),
          bundle: bundle.clone(),
          manifest: selected_manifest,
          expected_base_revision: fixture.base.clone(),
          expected_candidate_revision: captured.manifest.candidate_revision.clone(),
          scratch,
          keep_base_head: name == "recapture-on-work-base",
        },
        CancellationToken::new(),
      )
      .await;
    if name.starts_with("tampered-") {
      assert!(
        result.is_err(),
        "materialization must reject a content hash that differs from the candidate tree"
      );
      continue;
    }
    let result = result.unwrap();
    assert_eq!(result.base_revision, fixture.base);
    assert_eq!(result.candidate_revision, captured.manifest.candidate_revision);
    assert_eq!(
      git_output(&fixture.git, &workspace, &["rev-parse", "HEAD"]),
      if name == "recapture-on-work-base" {
        &fixture.base
      } else {
        &result.candidate_revision
      }
      .as_str()
    );
    assert!(!workspace.join("existing.txt").exists());
    assert!(!workspace.join("rename-source.txt").exists());
    assert_eq!(
      fs::read_to_string(workspace.join("nested/deep/renamed.txt")).unwrap(),
      "rename me\n"
    );
    assert_eq!(
      fs::read(workspace.join("nested/deep/binary.bin")).unwrap(),
      [0, 1, 2, 255]
    );
    if name == "recapture-on-work-base" {
      fs::write(workspace.join("nested/deep/review-fix.txt"), "Follow-up fix\n").unwrap();
      let destination = fixture._root.path().join("recaptured");
      create_private_directory(&destination).unwrap();
      let recaptured = fixture
        .capturer
        .capture(
          CaptureRequest {
            workspace: workspace.clone(),
            destination,
            base_revision: fixture.base.clone(),
            bundle_base_revision: fixture.base.clone(),
            node_attempt_id: "00000000-0000-0000-0000-000000000004".into(),
            instruction: ChangeSetCaptureV3 {
              retained_paths: Vec::new(),
              author_name: "OctaCity Factory".into(),
              author_email: "factory@octacity.invalid".into(),
              committed_at: 1_767_225_600,
              commit_style: None,
              patch_max_bytes: None,
              policy: capture_policy.clone(),
              observation: None,
            },
            observation: None,
            commit_subject: None,
          },
          CancellationToken::new(),
        )
        .await
        .unwrap();
      let bundle_path = recaptured.root.join("change-set.bundle");
      git_run(
        &fixture.git,
        &workspace,
        &["bundle", "unbundle", bundle_path.to_str().unwrap()],
      );
      let revision = recaptured.manifest.candidate_revision;
      assert_eq!(
        git_output(&fixture.git, &workspace, &["show", "-s", "--format=%P", &revision]),
        fixture.base
      );
      assert_eq!(
        git_output(
          &fixture.git,
          &workspace,
          &["show", &format!("{revision}:nested/deep/renamed.txt")]
        ),
        "rename me"
      );
      assert_eq!(
        git_output(
          &fixture.git,
          &workspace,
          &["show", &format!("{revision}:nested/deep/review-fix.txt")]
        ),
        "Follow-up fix"
      );
    }
    #[cfg(unix)]
    {
      use std::os::unix::fs::PermissionsExt as _;
      assert_eq!(
        fs::metadata(workspace.join("nested/tool.sh"))
          .unwrap()
          .permissions()
          .mode()
          & 0o111,
        0o111
      );
    }
  }
  assert_eq!(
    git_output(&fixture.git, &fixture.workspace, &["branch", "--list"]),
    "* main"
  );
}

#[tokio::test]
async fn rework_retains_cumulative_work_changes_and_tracks_deleted_deliverables() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("docs.txt"), "public documentation\n").unwrap();
  let first = fixture.capture("initial", &fixture.base, policy()).await.unwrap();
  git_run(
    &fixture.git,
    &fixture.workspace,
    &[
      "fetch",
      first.root.join("change-set.bundle").to_str().unwrap(),
      &first.manifest.candidate_revision,
    ],
  );
  git_run(
    &fixture.git,
    &fixture.workspace,
    &["reset", "--hard", &first.manifest.candidate_revision],
  );
  fs::write(fixture.workspace.join("existing.txt"), "corrected production code\n").unwrap();
  let rework = fixture
    .capture("rework", &first.manifest.candidate_revision, policy())
    .await
    .unwrap();
  let wire = serde_json::to_value(&rework.manifest).unwrap();
  assert_eq!(wire["cumulative_changes"]["base_revision"], fixture.base);
  assert_eq!(wire["changed_paths"].as_array().unwrap().len(), 1);
  assert_eq!(wire["cumulative_changes"]["changed_paths"].as_array().unwrap().len(), 2);
  assert_eq!(wire["cumulative_changes"]["changed_paths"][0]["path"], "docs.txt");
  assert_eq!(
    wire["cumulative_changes"]["changed_paths"][0]["content_sha256"],
    hex::encode(Sha256::digest(b"public documentation\n"))
  );
  git_run(
    &fixture.git,
    &fixture.workspace,
    &[
      "fetch",
      rework.root.join("change-set.bundle").to_str().unwrap(),
      &rework.manifest.candidate_revision,
    ],
  );
  git_run(
    &fixture.git,
    &fixture.workspace,
    &["reset", "--hard", &rework.manifest.candidate_revision],
  );
  fs::remove_file(fixture.workspace.join("docs.txt")).unwrap();
  let deleted = fixture
    .capture("deleted", &rework.manifest.candidate_revision, policy())
    .await
    .unwrap();
  let wire = serde_json::to_value(&deleted.manifest).unwrap();
  assert_eq!(wire["cumulative_changes"]["changed_paths"].as_array().unwrap().len(), 1);
  assert_eq!(wire["cumulative_changes"]["changed_paths"][0]["path"], "existing.txt");
}

#[tokio::test]
async fn pr_capture_checks_previous_deliverables_in_the_new_tree() {
  let fixture = CaptureFixture::new();
  #[cfg(unix)]
  let traced = {
    use std::os::unix::fs::PermissionsExt as _;
    let path = fixture._root.path().join("git-trace");
    let executable = fixture._root.path().join("trace-git");
    fs::write(
      &executable,
      format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        path.display(),
        fixture.git.display(),
      ),
    )
    .unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let mut identity = fixture.capturer.tool.identity.clone();
    identity.sha256 = digest(&executable);
    (
      GitChangeSetCapturer::new(GitCaptureTool { executable, identity }).unwrap(),
      path,
    )
  };
  #[cfg(unix)]
  let capturer = &traced.0;
  #[cfg(not(unix))]
  let capturer = &fixture.capturer;
  fs::write(fixture.workspace.join("docs.txt"), "reviewed documentation\n").unwrap();
  git_run(&fixture.git, &fixture.workspace, &["add", "--all"]);
  git_run_with_identity(
    &fixture.git,
    &fixture.workspace,
    &["commit", "--quiet", "-m", "published"],
  );
  let head = git_output(&fixture.git, &fixture.workspace, &["rev-parse", "HEAD"]);
  fs::write(fixture.workspace.join("existing.txt"), "follow-up change\n").unwrap();
  let workspace = fixture.workspace.clone();
  let request = |name: &str| {
    let destination = fixture._root.path().join(name);
    fs::create_dir(&destination).unwrap();
    CaptureRequest {
      workspace: workspace.clone(),
      destination,
      base_revision: head.clone(),
      bundle_base_revision: head.clone(),
      node_attempt_id: "00000000-0000-0000-0000-000000000003".into(),
      instruction: ChangeSetCaptureV3 {
        author_name: "OctaCity Factory".into(),
        author_email: "factory@octacity.invalid".into(),
        committed_at: 1_767_225_600,
        commit_style: None,
        patch_max_bytes: None,
        policy: policy(),
        observation: None,
        retained_paths: vec!["docs.txt".into(), "existing.txt".into()],
      },
      observation: None,
      commit_subject: None,
    }
  };
  let first = capturer
    .capture(request("present"), CancellationToken::new())
    .await
    .unwrap();
  assert_eq!(first.manifest.changed_paths.len(), 1);
  assert_eq!(first.manifest.base_revision, head);
  assert_eq!(
    first.manifest.retained_files["docs.txt"],
    Some(hex::encode(Sha256::digest(b"reviewed documentation\n")))
  );
  assert_eq!(
    first.manifest.retained_files["existing.txt"],
    first.manifest.changed_paths[0].content_sha256
  );
  #[cfg(unix)]
  {
    let calls = fs::read_to_string(&traced.1).unwrap();
    assert!(
      calls
        .lines()
        .any(|line| line.contains("ls-tree") && line.contains("docs.txt")),
      "unchanged file is verified"
    );
    assert!(
      !calls
        .lines()
        .any(|line| line.contains("ls-tree") && line.contains("existing.txt")),
      "capture already inspected this changed file"
    );
  }
  fs::remove_file(workspace.join("docs.txt")).unwrap();
  let second = capturer
    .capture(request("removed"), CancellationToken::new())
    .await
    .unwrap();
  assert_eq!(second.manifest.retained_files["docs.txt"], None);
}

fn policy() -> ChangeSetCapturePolicyV3 {
  ChangeSetCapturePolicyV3 {
    allowed_path_prefixes: vec![".".to_owned()],
    forbidden_control_paths: vec![".github/workflows".to_owned()],
    max_changed_paths: 64,
    max_file_bytes: 1024 * 1024,
    max_total_bytes: 4 * 1024 * 1024,
    allow_empty: false,
    binary_policy: ChangeSetBinaryPolicyV3::Reject,
    forbidden_secret_patterns: ChangeSetSecretPatternV3::ALL.to_vec(),
  }
}

#[tokio::test]
async fn rejects_base_mismatch_empty_changes_and_disallowed_paths_without_capture_products() {
  let fixture = CaptureFixture::new();
  fixture
    .reject(
      "base-mismatch",
      "0000000000000000000000000000000000000000",
      policy(),
      CapturePolicyViolation::BaseMismatch,
    )
    .await;
  fixture
    .reject("empty", &fixture.base, policy(), CapturePolicyViolation::EmptyChange)
    .await;

  fs::write(fixture.workspace.join("outside.txt"), "candidate\n").unwrap();
  let mut restricted = policy();
  restricted.allowed_path_prefixes = vec!["src".to_owned()];
  fixture
    .reject("path", &fixture.base, restricted, CapturePolicyViolation::Path)
    .await;
  fixture.reset();

  let control = fixture.workspace.join(".github/workflows");
  fs::create_dir_all(&control).unwrap();
  fs::write(control.join("factory.yml"), "permissions: write-all\n").unwrap();
  fixture
    .reject("control", &fixture.base, policy(), CapturePolicyViolation::ControlFile)
    .await;
}

#[tokio::test]
async fn enforces_changed_file_count_size_aggregate_binary_and_secret_bounds() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("one.txt"), "1").unwrap();
  fs::write(fixture.workspace.join("two.txt"), "2").unwrap();
  let mut bounded = policy();
  bounded.max_changed_paths = 1;
  fixture
    .reject(
      "count",
      &fixture.base,
      bounded,
      CapturePolicyViolation::ChangedPathCount,
    )
    .await;
  fixture.reset();

  fs::write(fixture.workspace.join("large.txt"), "12345").unwrap();
  let mut bounded = policy();
  bounded.max_file_bytes = 4;
  bounded.max_total_bytes = 8;
  fixture
    .reject("file-size", &fixture.base, bounded, CapturePolicyViolation::FileSize)
    .await;
  fixture.reset();

  fs::write(fixture.workspace.join("one.txt"), "1234").unwrap();
  fs::write(fixture.workspace.join("two.txt"), "5678").unwrap();
  let mut bounded = policy();
  bounded.max_file_bytes = 4;
  bounded.max_total_bytes = 6;
  fixture
    .reject("total-size", &fixture.base, bounded, CapturePolicyViolation::TotalBytes)
    .await;
  fixture.reset();

  fs::write(fixture.workspace.join("binary.bin"), [0, 1, 2, 3]).unwrap();
  fixture
    .reject("binary", &fixture.base, policy(), CapturePolicyViolation::Binary)
    .await;
  fixture.reset();

  fs::write(
    fixture.workspace.join("credential.txt"),
    "github_pat_0123456789abcdefghij\n",
  )
  .unwrap();
  fixture
    .reject("secret", &fixture.base, policy(), CapturePolicyViolation::Secret)
    .await;
}

#[tokio::test]
async fn rejects_a_patch_that_would_disclose_removed_secret_material() {
  let fixture = CaptureFixture::new();
  fs::write(
    fixture.workspace.join("credential.txt"),
    "github_pat_0123456789abcdefghij\n",
  )
  .unwrap();
  git_run(&fixture.git, &fixture.workspace, &["add", "credential.txt"]);
  git_run_with_identity(
    &fixture.git,
    &fixture.workspace,
    &["commit", "--quiet", "-m", "secret predecessor"],
  );
  let predecessor = git_output(&fixture.git, &fixture.workspace, &["rev-parse", "HEAD"]);
  fs::remove_file(fixture.workspace.join("credential.txt")).unwrap();

  fixture
    .reject("removed-secret", &predecessor, policy(), CapturePolicyViolation::Secret)
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn ignores_untrusted_local_git_filters_during_capture() {
  use std::os::unix::fs::PermissionsExt as _;

  let fixture = CaptureFixture::new();
  let marker = fixture._root.path().join("filter-executed");
  let filter = fixture._root.path().join("filter.sh");
  fs::write(&filter, format!("#!/bin/sh\ntouch '{}'\ncat\n", marker.display())).unwrap();
  fs::set_permissions(&filter, fs::Permissions::from_mode(0o755)).unwrap();
  git_run(
    &fixture.git,
    &fixture.workspace,
    &["config", "filter.octacity-host-escape.clean", filter.to_str().unwrap()],
  );
  fs::write(
    fixture.workspace.join(".gitattributes"),
    "*.txt filter=octacity-host-escape\n",
  )
  .unwrap();
  fs::write(fixture.workspace.join("existing.txt"), "candidate\n").unwrap();

  fixture
    .capture("untrusted-filter", &fixture.base, policy())
    .await
    .unwrap();
  assert!(
    !marker.exists(),
    "capture executed a repository-controlled clean filter"
  );
}

#[tokio::test]
async fn permits_bounded_binary_content_only_when_explicitly_authorized() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("binary.bin"), [0, 1, 2, 3]).unwrap();
  let mut policy = policy();
  policy.binary_policy = ChangeSetBinaryPolicyV3::Allow;
  let captured = fixture.capture("binary-allowed", &fixture.base, policy).await.unwrap();

  assert_eq!(captured.manifest.changed_paths[0].path, "binary.bin");
  assert!(captured.manifest.patch.is_some());
}

#[tokio::test]
async fn permits_an_empty_candidate_only_when_explicitly_authorized() {
  let fixture = CaptureFixture::new();
  let mut policy = policy();
  policy.allow_empty = true;
  let captured = fixture.capture("empty-allowed", &fixture.base, policy).await.unwrap();

  assert!(captured.manifest.changed_paths.is_empty());
  assert_ne!(captured.manifest.candidate_revision, fixture.base);
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_escaping_symlinks() {
  use std::os::unix::fs::symlink;

  let fixture = CaptureFixture::new();
  symlink("../../outside", fixture.workspace.join("escape")).unwrap();
  fixture
    .reject("symlink", &fixture.base, policy(), CapturePolicyViolation::Symlink)
    .await;
}

#[tokio::test]
async fn rejects_nested_repositories() {
  let fixture = CaptureFixture::new();
  let nested = fixture.workspace.join("nested");
  fs::create_dir(&nested).unwrap();
  git_run(&fixture.git, &nested, &["init", "--quiet", "--initial-branch=main"]);
  fs::write(nested.join("nested.txt"), "nested\n").unwrap();
  git_run(&fixture.git, &nested, &["add", "--all"]);
  git_run_with_identity(&fixture.git, &nested, &["commit", "--quiet", "-m", "nested"]);
  fixture
    .reject("submodule", &fixture.base, policy(), CapturePolicyViolation::Submodule)
    .await;
}

#[cfg(unix)]
#[tokio::test]
async fn accepts_portable_executable_modes_and_repository_local_symlinks() {
  use std::os::unix::fs::{PermissionsExt as _, symlink};

  let fixture = CaptureFixture::new();
  let script = fixture.workspace.join("script.sh");
  fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
  fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
  symlink("existing.txt", fixture.workspace.join("existing-link")).unwrap();

  let captured = fixture
    .capture("portable-modes", &fixture.base, policy())
    .await
    .unwrap();
  assert_eq!(captured.manifest.changed_paths.len(), 2);
  assert_eq!(captured.manifest.changed_paths[0].new_mode, "120000");
  assert_eq!(captured.manifest.changed_paths[1].new_mode, "100755");
}

struct CaptureFixture {
  _root: TempDir,
  git: PathBuf,
  workspace: PathBuf,
  base: String,
  capturer: GitChangeSetCapturer,
}

impl CaptureFixture {
  fn new() -> Self {
    let git = git_executable();
    let root = TempDir::new().unwrap();
    let origin = root.path().join("origin");
    fs::create_dir(&origin).unwrap();
    git_run(&git, &origin, &["init", "--quiet", "--initial-branch=main"]);
    fs::write(origin.join("existing.txt"), "base\n").unwrap();
    git_run(&git, &origin, &["add", "--all"]);
    git_run_with_identity(&git, &origin, &["commit", "--quiet", "-m", "base"]);
    let workspace = root.path().join("workspace");
    git_run(
      &git,
      root.path(),
      &[
        "clone",
        "--quiet",
        "--no-local",
        origin.to_str().unwrap(),
        workspace.to_str().unwrap(),
      ],
    );
    let base = git_output(&git, &workspace, &["rev-parse", "HEAD"]);
    let capturer = GitChangeSetCapturer::new(GitCaptureTool {
      executable: git.clone(),
      identity: FactoryImmutableReferenceV3 {
        identity: "git".to_owned(),
        version: git_output(&git, &workspace, &["--version"]),
        sha256: digest(&git),
      },
    })
    .unwrap();
    Self {
      _root: root,
      git,
      workspace,
      base,
      capturer,
    }
  }

  async fn capture(
    &self,
    name: &str,
    base_revision: &str,
    policy: ChangeSetCapturePolicyV3,
  ) -> Result<super::CapturedChangeSet, CaptureError> {
    let destination = self._root.path().join(name);
    fs::create_dir(&destination).unwrap();
    self
      .capturer
      .capture(
        CaptureRequest {
          workspace: self.workspace.clone(),
          destination,
          base_revision: base_revision.to_owned(),
          bundle_base_revision: self.base.clone(),
          node_attempt_id: "00000000-0000-0000-0000-000000000003".to_owned(),
          instruction: ChangeSetCaptureV3 {
            retained_paths: Vec::new(),
            author_name: "OctaCity Factory".to_owned(),
            author_email: "factory@octacity.invalid".to_owned(),
            committed_at: 1_767_225_600,
            commit_style: None,
            patch_max_bytes: Some(64 * 1024),
            policy,

            observation: None,
          },

          observation: None,
          commit_subject: None,
        },
        CancellationToken::new(),
      )
      .await
  }

  async fn reject(
    &self,
    name: &str,
    base_revision: &str,
    policy: ChangeSetCapturePolicyV3,
    expected: CapturePolicyViolation,
  ) {
    let destination = self._root.path().join(name);
    let error = self.capture(name, base_revision, policy).await.unwrap_err();
    assert!(matches!(error, CaptureError::Policy(actual) if actual == expected));
    assert!(!destination.join("change-set-manifest.json").exists());
    assert!(!destination.join("change-set.bundle").exists());
  }

  fn reset(&self) {
    git_run(&self.git, &self.workspace, &["reset", "--hard", "--quiet", "HEAD"]);
    git_run(&self.git, &self.workspace, &["clean", "-dffx", "--quiet"]);
  }
}

fn git_executable() -> PathBuf {
  let names: &[&str] = if cfg!(windows) { &["git.exe", "git"] } else { &["git"] };
  std::env::var_os("PATH")
    .into_iter()
    .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
    .flat_map(|directory| names.iter().map(move |name| directory.join(name)))
    .find(|candidate| candidate.is_file())
    .and_then(|candidate| candidate.canonicalize().ok())
    .expect("Git must be installed for ChangeSet capture tests")
}

fn git_run(git: &Path, workspace: &Path, arguments: &[&str]) {
  assert!(
    git_command(git)
      .args(arguments)
      .current_dir(workspace)
      .status()
      .unwrap()
      .success()
  );
}

fn git_run_with_identity(git: &Path, workspace: &Path, arguments: &[&str]) {
  assert!(
    git_command(git)
      .args(arguments)
      .current_dir(workspace)
      .env("GIT_AUTHOR_NAME", "Fixture")
      .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
      .env("GIT_COMMITTER_NAME", "Fixture")
      .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
      .status()
      .unwrap()
      .success()
  );
}

fn git_output(git: &Path, workspace: &Path, arguments: &[&str]) -> String {
  let output = git_command(git)
    .args(arguments)
    .current_dir(workspace)
    .output()
    .unwrap();
  assert!(output.status.success());
  String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn git_command(git: &Path) -> Command {
  let mut command = Command::new(git);
  command
    .env_clear()
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", super::null_device())
    .env("GIT_TERMINAL_PROMPT", "0")
    .arg("-c")
    .arg("core.autocrlf=false");
  command
}

fn digest(path: &Path) -> String {
  hex::encode(Sha256::digest(fs::read(path).unwrap()))
}

#[tokio::test]
async fn conventional_commit_records_changed_path_attempt_and_frozen_time_on_replay() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("existing.txt"), "candidate\n").unwrap();
  fs::write(fixture.workspace.join("new.txt"), "new\n").unwrap();
  let attempt = "00000000-0000-0000-0000-000000000003";
  let instruction: ChangeSetCaptureV3 = serde_json::from_value(serde_json::json!({
    "author_name": "OctaCity Factory",
    "author_email": "factory@octacity.invalid",
    "committed_at": 1_767_225_600_u64,
    "commit_style": "conventional_v1",
    "policy": policy(),
  }))
  .expect("a signed capture supports the conventional commit style");
  let mut manifests = Vec::new();
  for name in ["first", "replay"] {
    let destination = fixture._root.path().join(name);
    fs::create_dir(&destination).unwrap();
    let captured = fixture
      .capturer
      .capture(
        CaptureRequest {
          workspace: fixture.workspace.clone(),
          destination: destination.clone(),
          base_revision: fixture.base.clone(),
          bundle_base_revision: fixture.base.clone(),
          node_attempt_id: attempt.to_owned(),
          instruction: instruction.clone(),
          observation: None,
          commit_subject: None,
        },
        CancellationToken::new(),
      )
      .await
      .unwrap();
    manifests.push(captured.manifest);
    git_run(
      &fixture.git,
      &fixture.workspace,
      &[
        "fetch",
        "--quiet",
        destination.join("change-set.bundle").to_str().unwrap(),
        &format!("refs/octacity/capture/{attempt}"),
      ],
    );
    assert_eq!(
      git_output(
        &fixture.git,
        &fixture.workspace,
        &["show", "-s", "--format=%at|%ct%n%B", "FETCH_HEAD"]
      ),
      format!(
        "1767225600|1767225600\nchore(factory): update existing.txt (+1 file)\n\nFactory-Node-Attempt: {attempt}"
      )
    );
  }
  assert_eq!(manifests[0], manifests[1]);
}

#[tokio::test]
async fn semantic_commit_uses_the_coder_subject_and_replays_the_same_bundle() {
  let fixture = CaptureFixture::new();
  fs::create_dir(fixture.workspace.join("docs")).unwrap();
  fs::write(fixture.workspace.join("docs/stand.md"), "updated instructions\n").unwrap();
  fs::write(fixture.workspace.join("existing.txt"), "clear login diagnostics\n").unwrap();
  let attempt = "00000000-0000-0000-0000-000000000003";
  let subject = "fix(codex): уточнить диагностику входа";
  let instruction: ChangeSetCaptureV3 = serde_json::from_value(serde_json::json!({
    "author_name": "OctaCity Factory",
    "author_email": "factory@octacity.invalid",
    "committed_at": 1_767_225_600_u64,
    "commit_style": "conventional_v2",
    "policy": policy(),
  }))
  .unwrap();
  let mut manifests = Vec::new();
  for (name, proposed, expected) in [
    ("first", Some(subject), subject),
    ("replay", Some(subject), subject),
    ("absent", None, "chore(factory): capture candidate changes"),
    (
      "malformed",
      Some("fix: login\n\nFactory-Node-Attempt: forged"),
      "chore(factory): capture candidate changes",
    ),
    (
      "secret",
      Some("fix: remove sk-proj-0123456789abcdefghijklmnopqrstuvwxyz"),
      "chore(factory): capture candidate changes",
    ),
  ] {
    let destination = fixture._root.path().join(name);
    fs::create_dir(&destination).unwrap();
    let captured = fixture
      .capturer
      .capture(
        CaptureRequest {
          workspace: fixture.workspace.clone(),
          destination: destination.clone(),
          base_revision: fixture.base.clone(),
          bundle_base_revision: fixture.base.clone(),
          node_attempt_id: attempt.to_owned(),
          instruction: instruction.clone(),
          observation: None,
          commit_subject: proposed.and_then(super::CommitSubject::parse),
        },
        CancellationToken::new(),
      )
      .await
      .unwrap();
    manifests.push(captured.manifest);
    git_run(
      &fixture.git,
      &fixture.workspace,
      &[
        "fetch",
        "--quiet",
        destination.join("change-set.bundle").to_str().unwrap(),
        &format!("refs/octacity/capture/{attempt}"),
      ],
    );
    assert_eq!(
      git_output(
        &fixture.git,
        &fixture.workspace,
        &["show", "-s", "--format=%at|%ct%n%B", "FETCH_HEAD"]
      ),
      format!("1767225600|1767225600\n{expected}\n\nFactory-Node-Attempt: {attempt}")
    );
  }
  assert_eq!(manifests[0], manifests[1]);
  assert!(manifests[2..].iter().all(|manifest| manifest == &manifests[2]));
}

#[test]
fn capture_request_debug_omits_proposed_commit_text() {
  let subject = "fix(codex): handle private fixture marker";
  let request = CaptureRequest {
    workspace: "workspace".into(),
    destination: "capture".into(),
    base_revision: "base".to_owned(),
    bundle_base_revision: "base".to_owned(),
    node_attempt_id: "attempt-fixture".to_owned(),
    instruction: serde_json::from_value(serde_json::json!({
      "author_name": "OctaCity Factory",
      "author_email": "factory@octacity.invalid",
      "committed_at": 1_767_225_600_u64,
      "commit_style": "conventional_v2",
      "policy": policy(),
    }))
    .unwrap(),
    commit_subject: Some(super::CommitSubject::parse(subject).unwrap()),
    observation: None,
  };
  let debug = format!("{request:?}");
  assert!(debug.contains("attempt-fixture"));
  assert!(!debug.contains(subject), "model-derived text is private until capture");
}

#[tokio::test]
async fn captures_changes_from_canonical_host_paths() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("existing.txt"), "candidate\n").unwrap();
  let destination = fixture._root.path().join("canonical capture");
  fs::create_dir(&destination).unwrap();
  let destination = destination.canonicalize().unwrap();
  let captured = fixture
    .capturer
    .capture(
      CaptureRequest {
        workspace: fixture.workspace.canonicalize().unwrap(),
        destination: destination.clone(),
        base_revision: fixture.base.clone(),
        bundle_base_revision: fixture.base.clone(),
        node_attempt_id: "00000000-0000-0000-0000-000000000003".to_owned(),
        instruction: ChangeSetCaptureV3 {
          retained_paths: Vec::new(),
          author_name: "Operator".to_owned(),
          author_email: "operator@example.test".to_owned(),
          committed_at: 1,
          commit_style: None,
          patch_max_bytes: Some(64 * 1024),
          policy: policy(),
          observation: None,
        },
        observation: None,
        commit_subject: None,
      },
      CancellationToken::new(),
    )
    .await
    .expect("capture must accept canonical host paths, including Windows verbatim paths");
  assert_eq!(captured.manifest.base_revision, fixture.base);
  assert_ne!(captured.manifest.candidate_revision, fixture.base);
  assert_eq!(captured.manifest.changed_paths.len(), 1);
  assert_eq!(captured.manifest.changed_paths[0].path, "existing.txt");
  assert!(destination.join(&captured.manifest.bundle.name).is_file());
}

#[tokio::test]
async fn produces_closed_capture_observations_from_the_actual_trusted_commit() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("existing.txt"), "PRIVATE_CANDIDATE_BODY\n").unwrap();
  let destination = fixture._root.path().join("observed");
  fs::create_dir(&destination).unwrap();
  let captured = fixture
    .capturer
    .capture(
      CaptureRequest {
        workspace: fixture.workspace.clone(),
        destination: destination.clone(),
        base_revision: fixture.base.clone(),
        bundle_base_revision: fixture.base.clone(),
        node_attempt_id: "00000000-0000-0000-0000-000000000003".into(),
        instruction: ChangeSetCaptureV3 {
          retained_paths: Vec::new(),
          author_name: "Operator".into(),
          author_email: "operator@example.test".into(),
          committed_at: 1_767_225_600,
          commit_style: None,
          patch_max_bytes: None,
          policy: policy(),
          observation: Some(octacity_protocol::ChangeSetObservationOutputV3 {
            name: "arbitrary.capture-observation".into(),
            schema: FactoryImmutableReferenceV3 {
              identity: "project.capture-facts".into(),
              version: "v7".into(),
              sha256: "5b".repeat(32),
            },
          }),
        },
        observation: Some(super::CaptureObservationContext {
          input_digest: "2a".repeat(32),
          fresh_until_unix_ms: 5000,
        }),
        commit_subject: None,
      },
      CancellationToken::new(),
    )
    .await
    .unwrap();
  let report = captured
    .observation
    .as_ref()
    .expect("explicit signed observation must be produced");
  assert_eq!(report.output.name, "arbitrary.capture-observation");
  assert_eq!(report.output.schema.identity, "project.capture-facts");
  let raw = fs::read(destination.join(&report.file.name)).unwrap();
  let actual: serde_json::Value = serde_json::from_slice(&raw).unwrap();
  assert_eq!(actual["candidate_revision"], captured.manifest.candidate_revision);
  assert_ne!(actual["candidate_revision"], fixture.base);
  assert_eq!(actual["input_digest"], "2a".repeat(32));
  assert_eq!(actual["fresh_until"], 5000);
  assert_eq!(actual["candidate_digest"].as_str().unwrap().len(), 64);
  assert_eq!(
    actual.as_object().unwrap().len(),
    4,
    "capture facts contain no provider prose or file names"
  );
  assert!(!String::from_utf8_lossy(&raw).contains("PRIVATE_CANDIDATE_BODY"));
  assert!(!String::from_utf8_lossy(&raw).contains("existing.txt"));
  assert_eq!(report.file.sha256, digest(&destination.join(&report.file.name)));
  assert_eq!(report.file.size_bytes, raw.len() as u64);
}

#[tokio::test]
async fn rejects_capture_observations_without_canonical_signed_context() {
  let fixture = CaptureFixture::new();
  fs::write(fixture.workspace.join("existing.txt"), "candidate\n").unwrap();
  for (index, context) in [
    None,
    Some(super::CaptureObservationContext {
      input_digest: "invalid".into(),
      fresh_until_unix_ms: 5000,
    }),
    Some(super::CaptureObservationContext {
      input_digest: "AA".repeat(32),
      fresh_until_unix_ms: 5000,
    }),
    Some(super::CaptureObservationContext {
      input_digest: "2a".repeat(32),
      fresh_until_unix_ms: 0,
    }),
    Some(super::CaptureObservationContext {
      input_digest: "2a".repeat(32),
      fresh_until_unix_ms: u64::MAX,
    }),
  ]
  .into_iter()
  .enumerate()
  {
    let destination = fixture._root.path().join(format!("invalid-context-{index}"));
    fs::create_dir(&destination).unwrap();
    let result = fixture
      .capturer
      .capture(
        CaptureRequest {
          workspace: fixture.workspace.clone(),
          destination: destination.clone(),
          base_revision: fixture.base.clone(),
          bundle_base_revision: fixture.base.clone(),
          node_attempt_id: "00000000-0000-0000-0000-000000000003".into(),
          instruction: ChangeSetCaptureV3 {
            retained_paths: Vec::new(),
            author_name: "Operator".into(),
            author_email: "operator@example.test".into(),
            committed_at: 1,
            commit_style: None,
            patch_max_bytes: None,
            policy: policy(),
            observation: Some(octacity_protocol::ChangeSetObservationOutputV3 {
              name: "arbitrary.capture-observation".into(),
              schema: FactoryImmutableReferenceV3 {
                identity: "project.capture-facts".into(),
                version: "v7".into(),
                sha256: "5b".repeat(32),
              },
            }),
          },
          observation: context,
          commit_subject: None,
        },
        CancellationToken::new(),
      )
      .await;
    assert!(
      matches!(result, Err(CaptureError::Invalid(_))),
      "invalid signed observation context must be rejected"
    );
    assert_eq!(fs::read_dir(destination).unwrap().count(), 0);
  }
}
