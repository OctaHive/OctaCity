use std::{
  ffi::OsString,
  fs,
  io::Write as _,
  path::{Path, PathBuf},
  process::{Command, Stdio},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use octacity_vcs_git::GitVcsAdapter;
use octacity_vcs_protocol::{
  Command as VcsCommand, ListReferences, ListTree, Outcome, ReadCommit, ReadFile, ReferenceKind, RepositoryAccess,
  Request, ResolveRevision, TreeEntryKind, VCS_PROTOCOL_VERSION, decode_response,
};
use sha2::{Digest as _, Sha256};
use tempfile::TempDir;
use tokio_util::sync::CancellationToken;

struct Fixture {
  _root: TempDir,
  adapter_directory: PathBuf,
  source: PathBuf,
  marker: PathBuf,
  revision: String,
}

#[tokio::test]
async fn lists_bounded_branch_and_tag_pages_and_resolves_immutable_commits() {
  let fixture = fixture();
  let adapter = GitVcsAdapter::load(&fixture.adapter_directory).unwrap();
  let first = request(
    "refs-1",
    VcsCommand::ListReferences(ListReferences {
      repository: access(&fixture, "refs-1"),
      cursor: None,
      page_size: 2,
      prefix: None,
    }),
  );
  let Outcome::References(first_page) = adapter.execute(&first, CancellationToken::new()).await else {
    panic!("reference listing failed")
  };
  assert_eq!(first_page.entries.len(), 2);
  let cursor = first_page.next_cursor.clone().expect("another reference page");

  let second = request(
    "refs-2",
    VcsCommand::ListReferences(ListReferences {
      repository: access(&fixture, "refs-2"),
      cursor: Some(cursor.clone()),
      page_size: 2,
      prefix: None,
    }),
  );
  let Outcome::References(second_page) = adapter.execute(&second, CancellationToken::new()).await else {
    panic!("second reference page failed")
  };
  assert!(second_page.entries.iter().all(|entry| entry.name > cursor));
  assert!(
    first_page
      .entries
      .iter()
      .chain(&second_page.entries)
      .any(|entry| entry.kind == ReferenceKind::Branch)
  );
  assert!(
    first_page
      .entries
      .iter()
      .chain(&second_page.entries)
      .any(|entry| entry.kind == ReferenceKind::Tag)
  );

  for reference in ["refs/heads/main", "refs/tags/v1"] {
    let request = request(
      reference,
      VcsCommand::ResolveRevision(ResolveRevision {
        repository: access(&fixture, reference),
        reference: reference.to_owned(),
      }),
    );
    let Outcome::Resolved(resolved) = adapter.execute(&request, CancellationToken::new()).await else {
      panic!("revision resolution failed")
    };
    assert_eq!(resolved.revision, fixture.revision);
  }

  fs::write(fixture.source.join("README.md"), "branch moved\n").unwrap();
  run_git(&fixture.source, ["add", "README.md"]);
  run_git(&fixture.source, ["commit", "-m", "move branch"]);
  let moved_revision = git_output(&fixture.source, ["rev-parse", "HEAD"]);
  let moved = request(
    "moved-main",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository: access(&fixture, "moved-main"),
      reference: "refs/heads/main".to_owned(),
    }),
  );
  let Outcome::Resolved(moved) = adapter.execute(&moved, CancellationToken::new()).await else {
    panic!("moved revision resolution failed")
  };
  assert_eq!(moved.revision, moved_revision);
  assert_ne!(moved.revision, fixture.revision);
}

#[tokio::test]
async fn reads_commits_trees_and_bounded_binary_file_fragments_without_checkout() {
  let fixture = fixture();
  let adapter = GitVcsAdapter::load(&fixture.adapter_directory).unwrap();
  let commit_request = request(
    "commit",
    VcsCommand::ReadCommit(ReadCommit {
      repository: access(&fixture, "commit"),
      revision: fixture.revision.clone(),
    }),
  );
  let Outcome::Commit(commit) = adapter.execute(&commit_request, CancellationToken::new()).await else {
    panic!("commit read failed")
  };
  assert_eq!(commit.revision, fixture.revision);
  assert!(commit.message.contains("initial commit"));
  assert_eq!(
    commit.author_display.as_deref(),
    Some("OctaCity Test <test@example.invalid>")
  );

  let tree_request = request(
    "tree-1",
    VcsCommand::ListTree(ListTree {
      repository: access(&fixture, "tree-1"),
      revision: fixture.revision.clone(),
      path: None,
      cursor: None,
      page_size: 1,
    }),
  );
  let Outcome::Tree(first_tree_page) = adapter.execute(&tree_request, CancellationToken::new()).await else {
    panic!("tree read failed")
  };
  assert_eq!(first_tree_page.entries.len(), 1);
  assert!(first_tree_page.next_cursor.is_some());

  let nested_request = request(
    "tree-src",
    VcsCommand::ListTree(ListTree {
      repository: access(&fixture, "tree-src"),
      revision: fixture.revision.clone(),
      path: Some("src".to_owned()),
      cursor: None,
      page_size: 20,
    }),
  );
  let Outcome::Tree(nested) = adapter.execute(&nested_request, CancellationToken::new()).await else {
    panic!("nested tree read failed")
  };
  assert!(nested.entries.iter().any(|entry| {
    entry.path == "src/data.bin" && entry.kind == TreeEntryKind::File && entry.size_bytes == Some(10)
  }));

  #[cfg(unix)]
  {
    let root_request = request(
      "tree-root",
      VcsCommand::ListTree(ListTree {
        repository: access(&fixture, "tree-root"),
        revision: fixture.revision.clone(),
        path: None,
        cursor: None,
        page_size: 20,
      }),
    );
    let Outcome::Tree(root) = adapter.execute(&root_request, CancellationToken::new()).await else {
      panic!("root tree read failed")
    };
    assert!(
      root
        .entries
        .iter()
        .any(|entry| entry.path == "readme-link" && entry.kind == TreeEntryKind::Symlink)
    );
  }

  let file_request = request(
    "file",
    VcsCommand::ReadFile(ReadFile {
      repository: access(&fixture, "file"),
      revision: fixture.revision.clone(),
      path: "src/data.bin".to_owned(),
      offset: 3,
      max_bytes: 4,
    }),
  );
  let Outcome::File(file) = adapter.execute(&file_request, CancellationToken::new()).await else {
    panic!("file read failed")
  };
  assert_eq!(STANDARD.decode(file.content_base64).unwrap(), [3, 4, 5, 6]);
  assert!(file.truncated);
  let batch = serde_json::json!({
    "protocol_version": 1, "request_id": "batch",
    "command": {"operation": "read_files", "payload": {
      "repository": access(&fixture, "batch"), "revision": fixture.revision,
      "paths": ["src/data.bin", "README.md"], "max_bytes": 128
    }}
  });
  let request = octacity_vcs_protocol::decode_request(&serde_json::to_vec(&batch).unwrap()).unwrap();
  let response = adapter.execute(&request, CancellationToken::new()).await;
  let response = serde_json::to_value(response).unwrap();
  assert_eq!(response["status"], "files");
  assert_eq!(response["payload"][0]["path"], "src/data.bin");
  assert_eq!(response["payload"][1]["path"], "README.md");
  assert_eq!(
    STANDARD
      .decode(response["payload"][0]["content_base64"].as_str().unwrap())
      .unwrap(),
    [0, 1, 2, 3, 4, 5, 6, 7, 8, 9]
  );
  #[cfg(unix)]
  {
    let mut linked = batch;
    linked["command"]["payload"]["paths"] = serde_json::json!(["README.md", "readme-link"]);
    let request = octacity_vcs_protocol::decode_request(&serde_json::to_vec(&linked).unwrap()).unwrap();
    let response = adapter.execute(&request, CancellationToken::new()).await;
    assert!(
      !matches!(response, Outcome::Files(_)),
      "a symlink is not a regular snapshot file"
    );
  }
  assert!(!fixture.marker.exists(), "repository hook was executed");
  assert_eq!(
    directory_names(&fixture.adapter_directory),
    ["credentials", "git-adapter.toml"]
  );
}

fn retained_candidate(fixture: &Fixture) -> (PathBuf, serde_json::Value) {
  let candidate = fixture._root.path().join("candidate");
  run_git(fixture._root.path(), ["clone", "source", "candidate"]);
  run_git(&candidate, ["config", "user.name", "OctaCity Test"]);
  run_git(&candidate, ["config", "user.email", "test@example.invalid"]);
  fs::write(candidate.join("Cargo.lock"), b"candidate dependencies\n").unwrap();
  fs::remove_file(candidate.join("README.md")).unwrap();
  run_git(&candidate, ["add", "--all"]);
  run_git(&candidate, ["commit", "-m", "change dependencies"]);
  let revision = git_output(&candidate, ["rev-parse", "HEAD"]);
  run_git(
    &candidate,
    [
      "bundle",
      "create",
      "candidate.bundle",
      "HEAD",
      &format!("^{}", fixture.revision),
    ],
  );
  let bundle = candidate.join("candidate.bundle");
  let bytes = fs::read(&bundle).unwrap();
  let wire = serde_json::json!({
    "protocol_version": 1, "request_id": "candidate-lockfiles",
    "command": {"operation": "read_files", "payload": {
      "repository": access(fixture, "candidate-lockfiles"), "revision": revision,
      "paths": ["Cargo.lock", "src/data.bin"], "max_bytes": 128,
      "candidate": {"base_revision": fixture.revision, "parent_revision": fixture.revision,
        "sha256": hex::encode(Sha256::digest(&bytes)), "size_bytes": bytes.len()}
    }}
  });
  (bundle, wire)
}

fn read_candidate(fixture: &Fixture, bundle: &Path, wire: &serde_json::Value) -> Outcome {
  let request = octacity_vcs_protocol::decode_request(&serde_json::to_vec(wire).unwrap()).unwrap();
  run_adapter(fixture, &request, Some(bundle))
}

#[test]
fn reads_unpublished_lockfiles_from_the_verified_candidate_bundle() {
  let fixture = fixture();
  let (bundle, mut wire) = retained_candidate(&fixture);
  fs::write(
    fixture.source.join("Cargo.lock"),
    b"different dependencies on the moved branch\n",
  )
  .unwrap();
  run_git(&fixture.source, ["add", "Cargo.lock"]);
  run_git(&fixture.source, ["commit", "-m", "move branch independently"]);
  let diverged_base = git_output(&fixture.source, ["rev-parse", "HEAD"]);
  let run = |wire: &serde_json::Value| read_candidate(&fixture, &bundle, wire);
  let Outcome::Files(files) = run(&wire) else {
    panic!("candidate tree was not read")
  };
  assert_eq!(files[0].path, "Cargo.lock");
  assert_eq!(
    STANDARD.decode(&files[0].content_base64).unwrap(),
    b"candidate dependencies\n"
  );
  assert_eq!(
    STANDARD.decode(&files[1].content_base64).unwrap(),
    (0_u8..10).collect::<Vec<_>>()
  );

  let mut removed = wire.clone();
  removed["command"]["payload"]["paths"] = serde_json::json!(["README.md"]);
  assert!(matches!(run(&removed), Outcome::Failure(_)));

  let mut diverged = wire.clone();
  diverged["command"]["payload"]["candidate"]["base_revision"] = serde_json::json!(diverged_base);
  let rejected = |outcome| {
    let Outcome::Failure(failure) = outcome else {
      panic!("invalid candidate was accepted");
    };
    assert_eq!(
      failure.class,
      octacity_vcs_protocol::FailureClass::Permanent,
      "{failure:?}"
    );
    assert_eq!(failure.code, "candidate_bundle_invalid");
    assert!(failure.retry_after_ms.is_none());
  };
  rejected(run(&diverged));

  wire["command"]["payload"]["candidate"]["parent_revision"] = wire["command"]["payload"]["revision"].clone();
  rejected(run(&wire));
  wire["command"]["payload"]["candidate"]["parent_revision"] = serde_json::json!(fixture.revision);
  let malformed = vec![0; fs::read(&bundle).unwrap().len()];
  fs::write(&bundle, &malformed).unwrap();
  rejected(run(&wire));
  wire["command"]["payload"]["candidate"]["sha256"] = serde_json::json!(hex::encode(Sha256::digest(&malformed)));
  rejected(run(&wire));
}

#[test]
fn rejects_a_candidate_bundle_that_advertises_a_blob_as_its_revision() {
  let fixture = fixture();
  let (bundle, mut wire) = retained_candidate(&fixture);
  let candidate = bundle.parent().unwrap();
  fs::write(candidate.join("object-content"), format!("{}\n", fixture.revision)).unwrap();
  let blob = git_output(candidate, ["hash-object", "-w", "object-content"]);
  let tag = "refs/tags/candidate-object";
  run_git(candidate, ["update-ref", tag, &blob]);
  run_git(
    candidate,
    [
      "bundle",
      "create",
      "candidate.bundle",
      tag,
      &format!("^{}", fixture.revision),
    ],
  );
  let bytes = fs::read(&bundle).unwrap();
  wire["command"]["payload"]["revision"] = serde_json::json!(blob);
  wire["command"]["payload"]["candidate"]["sha256"] = serde_json::json!(hex::encode(Sha256::digest(&bytes)));
  wire["command"]["payload"]["candidate"]["size_bytes"] = serde_json::json!(bytes.len());

  let outcome = read_candidate(&fixture, &bundle, &wire);
  let Outcome::Failure(failure) = outcome else {
    panic!("a blob was accepted as a commit: {outcome:?}")
  };
  assert_eq!(
    failure.class,
    octacity_vcs_protocol::FailureClass::Permanent,
    "{failure:?}"
  );
  assert_eq!(failure.code, "candidate_bundle_invalid");
  assert!(failure.retry_after_ms.is_none());
}

#[test]
fn rejects_a_damaged_pack_with_a_valid_bundle_header() {
  let fixture = fixture();
  let (bundle, mut wire) = retained_candidate(&fixture);
  let original = fs::read(&bundle).unwrap();
  let pack_offset = original.windows(2).position(|bytes| bytes == b"\n\n").unwrap() + 2;
  assert_eq!(&original[pack_offset..pack_offset + 4], b"PACK");
  let mut bad_checksum = original.clone();
  *bad_checksum.last_mut().unwrap() ^= 1;
  let mut unsupported_version = original.clone();
  unsupported_version[pack_offset + 4..pack_offset + 8].copy_from_slice(&0_u32.to_be_bytes());
  let mut trailing_bytes = original.clone();
  trailing_bytes.extend_from_slice(b"invalid trailing data");
  for (case, damaged) in [
    ("invalid checksum", bad_checksum.as_slice()),
    ("truncated pack", &original[..original.len() - 16]),
    ("trailing bytes", trailing_bytes.as_slice()),
    ("unsupported pack version", unsupported_version.as_slice()),
  ] {
    fs::write(&bundle, damaged).unwrap();
    run_git(
      &fixture.source,
      ["bundle", "verify", "--quiet", bundle.to_str().unwrap()],
    );
    wire["command"]["payload"]["candidate"]["sha256"] = serde_json::json!(hex::encode(Sha256::digest(damaged)));
    wire["command"]["payload"]["candidate"]["size_bytes"] = serde_json::json!(damaged.len());
    let Outcome::Failure(failure) = read_candidate(&fixture, &bundle, &wire) else {
      panic!("accepted a pack with {case}");
    };
    assert_eq!(
      failure.class,
      octacity_vcs_protocol::FailureClass::Permanent,
      "{case}: {failure:?}"
    );
    assert_eq!(failure.code, "candidate_bundle_invalid", "{case}");
    assert!(failure.retry_after_ms.is_none());
  }
}

#[cfg(unix)]
#[test]
fn a_write_failure_during_candidate_import_is_retryable() {
  let fixture = fixture();
  let (bundle, wire) = retained_candidate(&fixture);
  let original_read = read_candidate(&fixture, &bundle, &wire);
  assert!(matches!(original_read, Outcome::Files(_)));
  let original_config = install_git_wrapper(&fixture, |executable| {
    format!(
      r#"#!/bin/sh
for arg in "$@"; do
  case "$arg" in
    --git-dir=*) git_dir=${{arg#--git-dir=}} ;;
    unbundle)
      objects="$git_dir/objects not found"
      /bin/mv "$git_dir/objects" "$objects" || exit 91
      pack="$objects/pack"
      /bin/mv "$pack" "$pack.saved" || exit 91
      : > "$pack"
      GIT_OBJECT_DIRECTORY="$objects" '{executable}' "$@"
      status=$?
      /usr/bin/unlink "$pack"
      /bin/mv "$pack.saved" "$pack"
      /bin/mv "$objects" "$git_dir/objects"
      exit "$status" ;;
  esac
done
exec '{executable}' "$@"
"#
    )
  });
  let failed_read = read_candidate(&fixture, &bundle, &wire);
  let Outcome::Failure(failure) = failed_read else {
    panic!("import unexpectedly succeeded without writable scratch storage");
  };
  assert_eq!(
    failure.class,
    octacity_vcs_protocol::FailureClass::Transient,
    "{failure:?}"
  );
  assert_eq!(failure.code, "candidate_import_unavailable");
  assert!(failure.retry_after_ms.is_some());

  fs::write(fixture.adapter_directory.join("git-adapter.toml"), original_config).unwrap();
  assert_eq!(read_candidate(&fixture, &bundle, &wire), original_read);
}

#[test]
fn rejects_a_thin_pack_with_an_unavailable_delta_base_in_a_complete_repository() {
  let fixture = fixture();
  let (bundle, mut wire) = retained_candidate(&fixture);
  let candidate = bundle.parent().unwrap();
  let lock = candidate.join("Cargo.lock");
  let mut dependencies = (0..4096)
    .map(|index| format!("package-{index:04} version {}\n", index * 7919))
    .collect::<String>();
  fs::write(&lock, &dependencies).unwrap();
  run_git(candidate, ["commit", "-am", "private delta base"]);
  let parent = git_output(candidate, ["rev-parse", "HEAD"]);
  dependencies.replace_range(..7, "library");
  fs::write(&lock, dependencies).unwrap();
  run_git(candidate, ["commit", "-am", "update one dependency"]);
  let revision = git_output(candidate, ["rev-parse", "HEAD"]);
  run_git(
    candidate,
    ["bundle", "create", "candidate.bundle", "HEAD", &format!("^{parent}")],
  );
  let original = fs::read(&bundle).unwrap();
  let header_end = original.windows(2).position(|bytes| bytes == b"\n\n").unwrap();
  let mut damaged = Vec::new();
  let prerequisite = format!("-{parent} ");
  let header = std::str::from_utf8(&original[..header_end]).unwrap();
  assert!(header.lines().any(|line| line.starts_with(&prerequisite)));
  for line in header.lines().filter(|line| !line.starts_with(&prerequisite)) {
    writeln!(damaged, "{line}").unwrap();
  }
  damaged.extend_from_slice(&original[header_end + 1..]);
  fs::write(&bundle, &damaged).unwrap();
  run_git(
    &fixture.source,
    ["bundle", "verify", "--quiet", bundle.to_str().unwrap()],
  );
  wire["command"]["payload"]["revision"] = serde_json::json!(revision);
  wire["command"]["payload"]["candidate"]["parent_revision"] = serde_json::json!(parent);
  wire["command"]["payload"]["candidate"]["sha256"] = serde_json::json!(hex::encode(Sha256::digest(&damaged)));
  wire["command"]["payload"]["candidate"]["size_bytes"] = serde_json::json!(damaged.len());

  let Outcome::Failure(failure) = read_candidate(&fixture, &bundle, &wire) else {
    panic!("a thin pack missing a required base object was accepted");
  };
  assert_eq!(
    failure.class,
    octacity_vcs_protocol::FailureClass::Permanent,
    "{failure:?}"
  );
  assert_eq!(failure.code, "candidate_bundle_invalid");
  assert!(failure.retry_after_ms.is_none());

  #[cfg(unix)]
  {
    run_git(&fixture.source, ["config", "uploadpack.allowFilter", "true"]);
    install_git_wrapper(&fixture, |executable| {
      let source = fixture.source.to_str().unwrap().replace('\'', "'\\''");
      format!("#!/bin/sh\nexec '{executable}' -c 'url.file://{source}.insteadOf={source}' \"$@\"\n")
    });
    let Outcome::Failure(failure) = read_candidate(&fixture, &bundle, &wire) else {
      panic!("a partial clone unexpectedly resolved the missing delta base");
    };
    assert_eq!(
      failure.class,
      octacity_vcs_protocol::FailureClass::Transient,
      "{failure:?}"
    );
    assert_eq!(failure.code, "candidate_import_unavailable");
    assert!(failure.retry_after_ms.is_some());
  }
}

#[test]
fn a_temporarily_unavailable_staged_bundle_is_retryable() {
  let fixture = fixture();
  let (bundle, wire) = retained_candidate(&fixture);
  let original_read = read_candidate(&fixture, &bundle, &wire);
  assert!(matches!(original_read, Outcome::Files(_)));
  let saved = bundle.with_extension("saved");
  fs::rename(&bundle, &saved).unwrap();
  let Outcome::Failure(failure) = read_candidate(&fixture, &bundle, &wire) else {
    panic!("a candidate without its staging file was accepted");
  };
  assert_eq!(failure.class, octacity_vcs_protocol::FailureClass::Transient);
  assert_eq!(failure.code, "candidate_import_unavailable");
  assert!(failure.retry_after_ms.is_some());

  fs::rename(&saved, &bundle).unwrap();
  assert_eq!(read_candidate(&fixture, &bundle, &wire), original_read);
}

#[cfg(unix)]
#[tokio::test]
async fn local_clone_failures_stay_retryable_regardless_of_the_scratch_path() {
  let fixture = fixture();
  let original_config = install_git_wrapper(&fixture, |executable| {
    format!(
      r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = clone ]; then clone=yes; fi
  destination="$arg"
done
if [ "$clone" = yes ]; then : > "$destination" || exit 91; fi
exec '{executable}' "$@"
"#
    )
  });
  let read = request(
    "clone-failure",
    VcsCommand::ReadFiles(octacity_vcs_protocol::ReadFiles {
      repository: access(&fixture, "clone-failure"),
      revision: fixture.revision.clone(),
      paths: vec!["README.md".to_owned()],
      max_bytes: 128,
      candidate: None,
    }),
  );
  for directory in ["ordinary scratch", "storage not found"] {
    let scratch = fixture._root.path().join(directory);
    fs::create_dir(&scratch).unwrap();
    let outcome = run_hosted_request(&fixture, &read, &scratch).await;
    let Outcome::Failure(failure) = outcome else {
      panic!("cloning succeeded into a file: {outcome:?}")
    };
    assert_eq!(
      failure.class,
      octacity_vcs_protocol::FailureClass::Transient,
      "{failure:?}"
    );
    assert!(failure.retry_after_ms.is_some());
  }

  fs::write(fixture.adapter_directory.join("git-adapter.toml"), original_config).unwrap();
  let mut repository = access(&fixture, "missing-repository");
  repository.repository_locator = fixture
    ._root
    .path()
    .join("missing-repository")
    .to_str()
    .unwrap()
    .to_owned();
  let resolve = request(
    "missing-repository",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository,
      reference: "HEAD".to_owned(),
    }),
  );
  let outcome = run_hosted_request(&fixture, &resolve, fixture._root.path()).await;
  let Outcome::Failure(failure) = outcome else {
    panic!("resolved a missing repository: {outcome:?}")
  };
  assert_eq!(
    failure.class,
    octacity_vcs_protocol::FailureClass::Permanent,
    "{failure:?}"
  );
  assert_eq!(failure.code, "repository_unavailable");
}

#[cfg(unix)]
#[test]
fn local_object_store_failure_during_candidate_validation_is_retryable() {
  let fixture = fixture();
  let (bundle, wire) = retained_candidate(&fixture);
  let original_read = read_candidate(&fixture, &bundle, &wire);
  assert!(matches!(original_read, Outcome::Files(_)));
  let original_config = install_git_wrapper(&fixture, |executable| {
    format!(
      r#"#!/bin/sh
for arg in "$@"; do
  case "$arg" in
    --git-dir=*) git_dir=${{arg#--git-dir=}} ;;
    show)
      objects="$git_dir/objects"
      /bin/mv "$objects" "$objects.saved" || exit 91
      '{executable}' "$@"
      status=$?
      /bin/mv "$objects.saved" "$objects" || exit 92
      exit "$status" ;;
  esac
done
exec '{executable}' "$@"
"#
    )
  });
  let outcome = read_candidate(&fixture, &bundle, &wire);
  let Outcome::Failure(failure) = outcome else {
    panic!("candidate read succeeded without its object store: {outcome:?}")
  };
  assert_eq!(
    failure.class,
    octacity_vcs_protocol::FailureClass::Transient,
    "{failure:?}"
  );
  assert!(failure.retry_after_ms.is_some());

  let scratch = fixture._root.path().join("a".repeat(125)).join("b".repeat(125));
  fs::create_dir_all(&scratch).unwrap();
  let request = octacity_vcs_protocol::decode_request(&serde_json::to_vec(&wire).unwrap()).unwrap();
  for hosted in [false, true] {
    let outcome = run_adapter_in_scratch(&fixture, &request, Some(&bundle), &scratch, hosted);
    let Outcome::Failure(failure) = outcome else {
      panic!("candidate read succeeded without its object store: {outcome:?}");
    };
    assert_eq!(
      failure.class,
      octacity_vcs_protocol::FailureClass::Transient,
      "hosted={hosted}: {failure:?}"
    );
    assert_eq!(failure.code, "candidate_import_unavailable");
  }

  fs::write(fixture.adapter_directory.join("git-adapter.toml"), original_config).unwrap();
  assert_eq!(read_candidate(&fixture, &bundle, &wire), original_read);
}

#[cfg(unix)]
#[test]
fn noisy_git_diagnostics_do_not_consume_or_expand_the_stdout_allowance() {
  let fixture = fixture();
  let extra = fixture.adapter_directory.join("extra-stdout");
  install_git_wrapper(&fixture, |executable| {
    format!(
      r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = cat-file ]; then
    /usr/bin/awk 'BEGIN {{ for (i = 0; i < 8192; i++) print "test diagnostic line" }}' >&2
    if [ -f "${{0%/*}}/extra-stdout" ]; then printf x; fi
    break
  fi
done
exec '{executable}' "$@"
"#
    )
  });
  let read = request(
    "independent-output-limits",
    VcsCommand::ReadFiles(octacity_vcs_protocol::ReadFiles {
      repository: access(&fixture, "independent-output-limits"),
      revision: fixture.revision.clone(),
      paths: vec!["src/data.bin".to_owned()],
      max_bytes: 10,
      candidate: None,
    }),
  );
  for hosted in [false, true] {
    let outcome = run_adapter_in_scratch(&fixture, &read, None, fixture._root.path(), hosted);
    let Outcome::Files(files) = outcome else {
      panic!("hosted={hosted}: {outcome:?}")
    };
    assert_eq!(
      STANDARD.decode(&files[0].content_base64).unwrap(),
      (0_u8..10).collect::<Vec<_>>()
    );

    fs::write(&extra, b"").unwrap();
    let outcome = run_adapter_in_scratch(&fixture, &read, None, fixture._root.path(), hosted);
    let Outcome::Failure(failure) = outcome else {
      panic!("hosted={hosted}: {outcome:?}")
    };
    assert_eq!(failure.code, "git_output_limit");
    fs::remove_file(&extra).unwrap();
  }
}

#[cfg(unix)]
#[tokio::test]
async fn unavailable_host_scratch_only_fails_operations_that_need_a_clone() {
  let fixture = fixture();
  let resolve = request(
    "resolve-no-scratch",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository: access(&fixture, "resolve-no-scratch"),
      reference: "refs/heads/main".to_owned(),
    }),
  );
  let outcome = run_hosted_request(&fixture, &resolve, Path::new("")).await;
  assert!(matches!(outcome, Outcome::Resolved(value) if value.revision == fixture.revision));

  let read = request(
    "read-no-scratch",
    VcsCommand::ReadFiles(octacity_vcs_protocol::ReadFiles {
      repository: access(&fixture, "read-no-scratch"),
      revision: fixture.revision.clone(),
      paths: vec!["README.md".to_owned()],
      max_bytes: 128,
      candidate: None,
    }),
  );
  let outcome = run_hosted_request(&fixture, &read, Path::new("")).await;
  let Outcome::Failure(failure) = outcome else {
    panic!("a clone ran without host scratch: {outcome:?}")
  };
  assert_eq!(failure.class, octacity_vcs_protocol::FailureClass::Transient);
  assert_eq!(failure.code, "temporary_storage");
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn standalone_git_bounds_stderr_memory_independently_of_stdout() {
  use std::time::Duration;

  let fixture = fixture();
  let config = fixture.adapter_directory.join("git-adapter.toml");
  let settings = fs::read_to_string(&config).unwrap();
  fs::write(
    &config,
    settings.replace("max_git_output_bytes = 4194304", "max_git_output_bytes = 16777216"),
  )
  .unwrap();
  install_git_wrapper(&fixture, |executable| {
    format!(
      r#"#!/bin/sh
state=${{0%/*}}
wait_for() {{
  count=0
  while [ ! -f "$state/$1" ]; do
    [ "$count" -lt 500 ] || exit 91
    count=$((count + 1))
    /bin/sleep 0.02
  done
}}
touch "$state/capture-ready"
wait_for emit-stderr
/usr/bin/awk 'BEGIN {{ for (i=0; i<524288; i++) print "0123456789abcdef0123456789abcdef" }}' >&2
touch "$state/diagnostics-written"
wait_for finish
exec '{executable}' "$@"
"#
    )
  });
  let resolve = request(
    "standalone-stderr-budget",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository: access(&fixture, "standalone-stderr-budget"),
      reference: "refs/heads/main".to_owned(),
    }),
  );
  let directory = &fixture.adapter_directory;
  let mut adapter = adapter_command(&fixture, fixture._root.path()).spawn().unwrap();
  let pid = adapter.id().unwrap();
  send_request(&mut adapter.stdin.take().unwrap(), &resolve).await;
  let wait_for = |name| {
    let path = directory.join(name);
    async move {
      tokio::time::timeout(Duration::from_secs(8), async {
        while !path.is_file() {
          tokio::time::sleep(Duration::from_millis(10)).await;
        }
      })
      .await
      .unwrap();
    }
  };
  wait_for("capture-ready").await;
  let before = resident_kib(pid);
  fs::write(directory.join("emit-stderr"), b"").unwrap();
  wait_for("diagnostics-written").await;
  let diagnostic_growth = resident_kib(pid).saturating_sub(before);
  fs::write(directory.join("finish"), b"").unwrap();

  let output = tokio::time::timeout(Duration::from_secs(8), adapter.wait_with_output())
    .await
    .unwrap()
    .unwrap();
  assert!(output.status.success());
  let response = decode_response(output.stdout.strip_suffix(b"\n").unwrap(), &resolve).unwrap();
  assert!(matches!(response.outcome, Outcome::Resolved(value) if value.revision == fixture.revision));
  // Allow for the allocator and pipe readers while ruling out a copy of the diagnostic stream.
  assert!(
    diagnostic_growth < 8 * 1024,
    "stderr increased adapter RSS by {diagnostic_growth} KiB"
  );
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn resident_kib(pid: u32) -> usize {
  let output = Command::new("/bin/ps")
    .args(["-o", "rss=", "-p", &pid.to_string()])
    .output()
    .unwrap();
  assert!(output.status.success());
  String::from_utf8(output.stdout).unwrap().trim().parse().unwrap()
}

#[cfg(unix)]
#[tokio::test]
async fn hosted_git_returns_its_result_when_a_helper_keeps_both_pipes_open() {
  let fixture = fixture();
  install_git_wrapper(&fixture, |executable| {
    format!("#!/bin/sh\n'{executable}' \"$@\" || exit $?\n/bin/sleep 20 </dev/null &\n")
  });
  let resolve = request(
    "resolve-with-open-pipe",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository: access(&fixture, "resolve-with-open-pipe"),
      reference: "refs/heads/main".to_owned(),
    }),
  );
  let outcome = run_hosted_request(&fixture, &resolve, fixture._root.path()).await;
  assert!(matches!(outcome, Outcome::Resolved(value) if value.revision == fixture.revision));
}

#[cfg(unix)]
#[tokio::test]
async fn standalone_git_classifies_only_complete_stderr_when_a_pipe_stays_open() {
  use octacity_vcs_protocol::FailureClass::{Permanent, Transient};

  let fixture = fixture();
  install_git_wrapper(&fixture, |_| {
    r#"#!/bin/sh
rejection='remote: repository not found.'
for arg in "$@"; do
  case "$arg" in
    refs/heads/stderr-timeout)
      printf '%s' "$rejection" >&2
      /bin/sleep 20 </dev/null >/dev/null &
      ;;
    refs/heads/stderr-complete-line)
      printf '%s\n%s' "$rejection" 'additional details' >&2
      /bin/sleep 20 </dev/null >/dev/null &
      ;;
    refs/heads/stderr-eof)
      printf '%s' "$rejection" >&2
      /bin/sleep 20 </dev/null 2>/dev/null &
      ;;
  esac
done
exit 128
"#
    .to_owned()
  });
  let resolve = async |case: &str| {
    let request = request(
      case,
      VcsCommand::ResolveRevision(ResolveRevision {
        repository: access(&fixture, case),
        reference: format!("refs/heads/{case}"),
      }),
    );
    let adapter = adapter_command(&fixture, fixture._root.path()).spawn().unwrap();
    let outcome = request_adapter(adapter, &request).await;
    let Outcome::Failure(failure) = outcome else {
      panic!("expected failed Git lookup for {case}: {outcome:?}");
    };
    (failure.class, failure.code, failure.retry_after_ms.is_some())
  };
  let (timed_out, complete_line, stderr_eof) = tokio::join!(
    resolve("stderr-timeout"),
    resolve("stderr-complete-line"),
    resolve("stderr-eof"),
  );
  assert_eq!(timed_out, (Transient, "git_command_failed".to_owned(), true));
  assert_eq!(complete_line, (Permanent, "repository_unavailable".to_owned(), false));
  assert_eq!(stderr_eof, (Permanent, "repository_unavailable".to_owned(), false));
}

#[cfg(unix)]
#[tokio::test]
async fn a_short_git_blob_is_not_returned_as_a_complete_file() {
  let fixture = fixture();
  install_git_wrapper(&fixture, |executable| {
    format!(
      r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = cat-file ]; then
    '{executable}' "$@" | /usr/bin/head -c 4
    /bin/sleep 20 </dev/null 2>/dev/null &
    exit 0
  fi
done
exec '{executable}' "$@"
"#
    )
  });
  let read = request(
    "read-short-blob",
    VcsCommand::ReadFiles(octacity_vcs_protocol::ReadFiles {
      repository: access(&fixture, "read-short-blob"),
      revision: fixture.revision.clone(),
      paths: vec!["README.md".to_owned()],
      max_bytes: 128,
      candidate: None,
    }),
  );
  let outcome = run_hosted_request(&fixture, &read, fixture._root.path()).await;
  let Outcome::Failure(failure) = outcome else {
    panic!("a partial blob was returned as a complete file: {outcome:?}");
  };
  assert_eq!(failure.class, octacity_vcs_protocol::FailureClass::Transient);
  assert_eq!(failure.code, "git_blob_incomplete");
}

#[cfg(unix)]
async fn run_hosted_request(fixture: &Fixture, request: &Request, scratch: &Path) -> Outcome {
  let host_group = processkit::ProcessGroup::new().unwrap();
  let adapter = start_hosted_adapter(fixture, &host_group, scratch);
  request_adapter(adapter, request).await
}

#[cfg(unix)]
async fn request_adapter(mut adapter: tokio::process::Child, request: &Request) -> Outcome {
  send_request(&mut adapter.stdin.take().unwrap(), request).await;
  let output = tokio::time::timeout(std::time::Duration::from_secs(8), adapter.wait_with_output())
    .await
    .expect("open Git pipes should not delay the response until the full operation deadline")
    .unwrap();
  assert!(output.status.success());
  decode_response(output.stdout.strip_suffix(b"\n").unwrap(), request)
    .unwrap()
    .outcome
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_the_adapter_stops_its_git_child() {
  observe_git_shutdown(true, false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn cancelling_standalone_git_stops_its_helpers() {
  observe_git_shutdown(false, false).await;
}

#[cfg(unix)]
#[tokio::test]
async fn the_host_stops_git_after_the_adapter_crashes() {
  observe_git_shutdown(true, true).await;
}

#[cfg(unix)]
async fn observe_git_shutdown(hosted: bool, force_kill: bool) {
  use std::time::Duration;

  let fixture = fixture();
  let pid_file = fixture.adapter_directory.join("git.pid");
  install_git_wrapper(&fixture, |executable| {
    let blocked = if hosted {
      format!(
        "printf '%s\\n' \"$$\" > '{}'\n    exec /bin/sleep 8",
        pid_file.display()
      )
    } else {
      format!(
        "/bin/sleep 8 &\n    printf '%s\\n' \"$!\" > '{}'\n    wait\n    exit $?",
        pid_file.display()
      )
    };
    format!(
      r#"#!/bin/sh
for arg in "$@"; do
  if [ "$arg" = rev-parse ]; then
    {blocked}
  fi
done
exec '{executable}' "$@"
"#
    )
  });

  let read = request(
    "blocked-read",
    VcsCommand::ReadFiles(octacity_vcs_protocol::ReadFiles {
      repository: access(&fixture, "blocked-read"),
      revision: fixture.revision.clone(),
      paths: vec!["README.md".to_owned()],
      max_bytes: 128,
      candidate: None,
    }),
  );
  let host_group = processkit::ProcessGroup::new().unwrap();
  let scratch_directory = fixture._root.path().join("host-scratch");
  fs::create_dir(&scratch_directory).unwrap();
  let mut adapter = if hosted {
    start_hosted_adapter(&fixture, &host_group, &scratch_directory)
  } else {
    adapter_command(&fixture, &scratch_directory).spawn().unwrap()
  };
  let mut stdin = adapter.stdin.take().unwrap();
  send_request(&mut stdin, &read).await;
  let pid = tokio::time::timeout(Duration::from_secs(5), async {
    loop {
      if let Ok(pid) = fs::read_to_string(&pid_file)
        && let Ok(pid) = pid.trim().parse::<u32>()
      {
        break pid.to_string();
      }
      tokio::time::sleep(Duration::from_millis(10)).await;
    }
  })
  .await
  .expect("Git started");
  assert!(
    fs::read_dir(&scratch_directory).unwrap().any(|entry| entry
      .unwrap()
      .path()
      .join("repository.git/objects")
      .is_dir()),
    "Git clone must live inside the host-owned scratch directory"
  );
  if force_kill {
    adapter.start_kill().unwrap();
    assert!(!adapter.wait().await.unwrap().success());
    host_group.kill_all().unwrap();
  } else {
    let cancel = request(
      "cancel-blocked-read",
      VcsCommand::Cancel(octacity_vcs_protocol::CancelOperation {
        target_operation_id: "blocked-read".to_owned(),
      }),
    );
    send_request(&mut stdin, &cancel).await;
    drop(stdin);
    let output = tokio::time::timeout(Duration::from_secs(3), adapter.wait_with_output())
      .await
      .expect("adapter answered after cancellation")
      .unwrap();
    assert!(output.status.success());
    let outcome = decode_response(output.stdout.strip_suffix(b"\n").unwrap(), &read)
      .unwrap()
      .outcome;
    assert!(
      matches!(outcome, Outcome::Failure(failure) if failure.class == octacity_vcs_protocol::FailureClass::Cancelled)
    );
  }
  tokio::time::timeout(Duration::from_secs(3), async {
    loop {
      let output = Command::new("/bin/ps")
        .args(["-p", &pid, "-o", "stat="])
        .output()
        .unwrap();
      if !output.status.success() || String::from_utf8_lossy(&output.stdout).trim_start().starts_with('Z') {
        break;
      }
      tokio::time::sleep(Duration::from_millis(20)).await;
    }
  })
  .await
  .expect("Git must stop even if the host cannot get a response from the adapter");
}

#[cfg(unix)]
fn install_git_wrapper(fixture: &Fixture, script: impl FnOnce(&str) -> String) -> String {
  use std::os::unix::fs::PermissionsExt as _;

  let config = fixture.adapter_directory.join("git-adapter.toml");
  let original = fs::read_to_string(&config).unwrap();
  let git = find_git();
  let executable = git.to_str().unwrap().replace('\'', "'\\''");
  let wrapper = fixture.adapter_directory.join("git-wrapper");
  fs::write(&wrapper, script(&executable)).unwrap();
  fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o700)).unwrap();
  fs::write(&config, original.replace(&toml_string(&git), &toml_string(&wrapper))).unwrap();
  original
}

#[cfg(unix)]
fn start_hosted_adapter(fixture: &Fixture, group: &processkit::ProcessGroup, scratch: &Path) -> tokio::process::Child {
  let mut command = adapter_command(fixture, scratch);
  command.env(octacity_vcs_protocol::HOST_CONTAINS_PROCESSES_ENV, "1");
  group.spawn(command).unwrap()
}

#[cfg(unix)]
fn adapter_command(fixture: &Fixture, scratch: &Path) -> tokio::process::Command {
  let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_octacity-vcs-git"));
  command
    .current_dir(&fixture.adapter_directory)
    .env_remove(octacity_vcs_protocol::HOST_CONTAINS_PROCESSES_ENV)
    .env(octacity_vcs_protocol::SCRATCH_DIRECTORY_ENV, scratch)
    .env("TMPDIR", fixture._root.path())
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .kill_on_drop(true);
  command
}

#[cfg(unix)]
async fn send_request(stdin: &mut tokio::process::ChildStdin, request: &Request) {
  use tokio::io::AsyncWriteExt as _;

  let mut frame = serde_json::to_vec(request).unwrap();
  frame.push(b'\n');
  stdin.write_all(&frame).await.unwrap();
}

#[test]
fn process_contract_returns_one_correlated_bounded_response() {
  let fixture = fixture();
  let request = request(
    "process-resolve",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository: access(&fixture, "process-resolve"),
      reference: "refs/heads/main".to_owned(),
    }),
  );
  let outcome = run_adapter(&fixture, &request, None);
  assert!(matches!(outcome, Outcome::Resolved(value) if value.revision == fixture.revision));
}

fn run_adapter(fixture: &Fixture, request: &Request, bundle: Option<&Path>) -> Outcome {
  run_adapter_with_environment(fixture, request, bundle, |_| ())
}

#[cfg(unix)]
fn run_adapter_in_scratch(
  fixture: &Fixture,
  request: &Request,
  bundle: Option<&Path>,
  scratch: &Path,
  hosted: bool,
) -> Outcome {
  run_adapter_with_environment(fixture, request, bundle, |command| {
    command.env(octacity_vcs_protocol::SCRATCH_DIRECTORY_ENV, scratch);
    let flag = octacity_vcs_protocol::HOST_CONTAINS_PROCESSES_ENV;
    if hosted {
      command.env(flag, "1");
    } else {
      command.env_remove(flag);
    }
  })
}

fn run_adapter_with_environment(
  fixture: &Fixture,
  request: &Request,
  bundle: Option<&Path>,
  configure: impl FnOnce(&mut Command),
) -> Outcome {
  // Keep the process tests sensitive to stack growth even on Unix hosts with a larger default.
  #[cfg(unix)]
  let mut command = {
    let mut command = Command::new("/bin/sh");
    command.args([
      "-c",
      "ulimit -S -s 1024 && exec \"$@\"",
      "git-adapter-with-bounded-stack",
      env!("CARGO_BIN_EXE_octacity-vcs-git"),
    ]);
    command
  };
  #[cfg(not(unix))]
  let mut command = Command::new(env!("CARGO_BIN_EXE_octacity-vcs-git"));
  command.env_remove("OCTACITY_VCS_CANDIDATE_BUNDLE");
  if let Some(bundle) = bundle {
    command.env("OCTACITY_VCS_CANDIDATE_BUNDLE", bundle);
  }
  configure(&mut command);
  let mut child = command
    .current_dir(&fixture.adapter_directory)
    .stdin(Stdio::piped())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .spawn()
    .unwrap();
  let mut frame = serde_json::to_vec(&request).unwrap();
  frame.push(b'\n');
  child.stdin.take().unwrap().write_all(&frame).unwrap();
  let output = child.wait_with_output().unwrap();
  assert!(
    output.status.success(),
    "adapter stderr: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  assert!(output.stderr.is_empty());
  assert_eq!(output.stdout.iter().filter(|byte| **byte == b'\n').count(), 1);
  decode_response(output.stdout.strip_suffix(b"\n").unwrap(), request)
    .unwrap()
    .outcome
}

#[tokio::test]
async fn rejects_credential_bearing_and_remote_helper_locators_as_data() {
  let fixture = fixture();
  let adapter = GitVcsAdapter::load(&fixture.adapter_directory).unwrap();
  for locator in ["https://user:secret@example.invalid/repo.git", "ext::sh -c malicious"] {
    let mut access = access(&fixture, "invalid");
    access.repository_locator = locator.to_owned();
    let request = request(
      "invalid",
      VcsCommand::ResolveRevision(ResolveRevision {
        repository: access,
        reference: "refs/heads/main".to_owned(),
      }),
    );
    assert!(matches!(
      adapter.execute(&request, CancellationToken::new()).await,
      Outcome::Failure(failure) if failure.class == octacity_vcs_protocol::FailureClass::InvalidRequest
    ));
  }
  let mut missing_credential = access(&fixture, "missing-credential");
  missing_credential.credential_handle = "private-repository-handle".to_owned();
  let request = request(
    "missing-credential",
    VcsCommand::ResolveRevision(ResolveRevision {
      repository: missing_credential,
      reference: "refs/heads/main".to_owned(),
    }),
  );
  let Outcome::Failure(failure) = adapter.execute(&request, CancellationToken::new()).await else {
    panic!("missing credential handle was accepted")
  };
  assert_eq!(failure.class, octacity_vcs_protocol::FailureClass::Permanent);
  assert_eq!(failure.code, "credential_unavailable");
  assert!(!failure.diagnostic.contains("private-repository-handle"));
  assert!(!fixture.marker.exists());
}

fn fixture() -> Fixture {
  let root = tempfile::tempdir().unwrap();
  let git_path = find_git();
  let adapter_directory = root.path().join("adapter");
  let credentials = adapter_directory.join("credentials");
  fs::create_dir_all(&credentials).unwrap();
  private_directory(&adapter_directory);
  private_directory(&credentials);
  let config = adapter_directory.join("git-adapter.toml");
  fs::write(
    &config,
    format!(
      "config_version = 1\ngit_path = {}\ncredential_directory = \"credentials\"\nallow_file = true\nmax_git_output_bytes = 4194304\nmax_repository_bytes = 67108864\nmax_blob_bytes = 8388608\n",
      toml_string(&git_path)
    ),
  )
  .unwrap();
  private_file(&config);

  let source = root.path().join("source");
  run_git(root.path(), [OsString::from("init"), source.as_os_str().to_owned()]);
  run_git(&source, ["config", "user.name", "OctaCity Test"]);
  run_git(&source, ["config", "user.email", "test@example.invalid"]);
  run_git(&source, ["branch", "-M", "main"]);
  fs::create_dir(source.join("src")).unwrap();
  fs::write(source.join("README.md"), "repository content is data\n").unwrap();
  fs::write(source.join("src/data.bin"), (0_u8..10).collect::<Vec<_>>()).unwrap();
  fs::write(source.join("run-me.sh"), "#!/bin/sh\nexit 99\n").unwrap();
  install_repository_symlink(&source);
  let marker = root.path().join("repository-hook-ran");
  install_malicious_hook(&source, &marker);
  run_git(&source, ["add", "."]);
  run_git(&source, ["commit", "-m", "initial commit\n\nwith details"]);
  let revision = git_output(&source, ["rev-parse", "HEAD"]);
  run_git(&source, ["tag", "-a", "v1", "-m", "version one"]);
  run_git(&source, ["branch", "feature"]);
  Fixture {
    _root: root,
    adapter_directory,
    source,
    marker,
    revision,
  }
}

fn access(fixture: &Fixture, operation_id: &str) -> RepositoryAccess {
  RepositoryAccess {
    operation_id: operation_id.to_owned(),
    repository_id: "repository-01".to_owned(),
    repository_locator: fixture.source.display().to_string(),
    credential_handle: "anonymous".to_owned(),
  }
}

fn request(request_id: &str, command: VcsCommand) -> Request {
  Request {
    protocol_version: VCS_PROTOCOL_VERSION,
    request_id: request_id.to_owned(),
    command,
  }
}

fn find_git() -> PathBuf {
  let path = std::env::var_os("PATH").expect("PATH is available to tests");
  let names = if cfg!(windows) {
    vec!["git.exe", "git.cmd", "git.bat"]
  } else {
    vec!["git"]
  };
  for directory in std::env::split_paths(&path) {
    for name in &names {
      let candidate = directory.join(name);
      if candidate.is_file() {
        return candidate.canonicalize().unwrap();
      }
    }
  }
  panic!("Git executable was not found in PATH")
}

fn run_git<I, S>(directory: &Path, arguments: I)
where
  I: IntoIterator<Item = S>,
  S: AsRef<std::ffi::OsStr>,
{
  let output = Command::new(find_git())
    .current_dir(directory)
    .args(arguments)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "Git failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
}

fn git_output<const N: usize>(directory: &Path, arguments: [&str; N]) -> String {
  let output = Command::new(find_git())
    .current_dir(directory)
    .args(arguments)
    .output()
    .unwrap();
  assert!(
    output.status.success(),
    "Git failed: {}",
    String::from_utf8_lossy(&output.stderr)
  );
  String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn toml_string(path: &Path) -> String {
  serde_json::to_string(&path.display().to_string()).unwrap()
}

fn directory_names(directory: &Path) -> Vec<String> {
  let mut names = fs::read_dir(directory)
    .unwrap()
    .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
    .collect::<Vec<_>>();
  names.sort();
  names
}

#[cfg(unix)]
fn private_directory(path: &Path) {
  use std::os::unix::fs::PermissionsExt as _;
  fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(not(unix))]
fn private_directory(_path: &Path) {}

#[cfg(unix)]
fn private_file(path: &Path) {
  use std::os::unix::fs::PermissionsExt as _;
  fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[cfg(not(unix))]
fn private_file(_path: &Path) {}

#[cfg(unix)]
fn install_malicious_hook(repository: &Path, marker: &Path) {
  use std::os::unix::fs::PermissionsExt as _;
  let hook = repository.join(".git/hooks/post-checkout");
  fs::write(&hook, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
  fs::set_permissions(hook, fs::Permissions::from_mode(0o700)).unwrap();
}

#[cfg(unix)]
fn install_repository_symlink(repository: &Path) {
  std::os::unix::fs::symlink("README.md", repository.join("readme-link")).unwrap();
}

#[cfg(not(unix))]
fn install_repository_symlink(_repository: &Path) {}

#[cfg(not(unix))]
fn install_malicious_hook(repository: &Path, _marker: &Path) {
  fs::write(
    repository.join(".git/hooks/post-checkout"),
    "repository-controlled hook",
  )
  .unwrap();
}
