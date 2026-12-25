use octacity_vcs_protocol::RepositoryAccess;
#[cfg(unix)]
use octacity_vcs_protocol::{Capabilities, Command as VcsCommand, Outcome, ProtocolRange, ResolveRevision};
#[cfg(unix)]
use tokio_util::sync::CancellationToken;

#[cfg(unix)]
use super::*;

#[test]
fn credential_handles_are_redacted_from_debug_output() {
  let access = repository_access();
  let debug = format!("{access:?}");
  assert!(!debug.contains("repository-credential-secret"));
  assert!(debug.contains("<redacted>"));
}

fn repository_access() -> RepositoryAccess {
  RepositoryAccess {
    operation_id: "operation-01".to_owned(),
    repository_id: "repository-01".to_owned(),
    repository_locator: "https://example.invalid/repository.git".to_owned(),
    credential_handle: "repository-credential-secret".to_owned(),
  }
}

#[cfg(unix)]
mod process {
  use std::{fs, path::Path, time::Duration};

  use octacity_vcs_protocol::{FailureClass, ListReferences, ReadCommit, ReadFile};
  use sha2::{Digest as _, Sha256};
  use tempfile::TempDir;

  use super::*;
  use crate::VcsAdapterRegistry;

  const RESOLVED: &str = r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"resolved","payload":{"reference":"refs/heads/main","revision":"0123456789abcdef"}}}"#;
  const CHILD_DIGEST: &str = "OCTACITY_TEST_VCS_ADAPTER_DIGEST";

  #[tokio::test]
  async fn executes_a_verified_adapter_with_only_private_launch_variables() {
    let (root, digest) = install(
      &format!(
        "#!/bin/sh\nIFS= read -r request || exit 90\nif [ \"${{HOME+x}}\" = x ]; then exit 91; fi\n[ \"$OCTACITY_VCS_HOST_CONTAINS_PROCESSES\" = 1 ] || exit 92\nprintf '%s\\n' '{RESOLVED}'\n"
      ),
      all_capabilities(),
    );
    let outcome = execute(&root, &digest, resolve_request()).await.unwrap();
    assert!(matches!(outcome, Outcome::Resolved(value) if value.revision == "0123456789abcdef"));
  }

  #[tokio::test]
  async fn an_opaque_reference_can_be_resolved_without_a_temporary_directory() {
    if let Ok(digest) = std::env::var(CHILD_DIGEST) {
      let registry = VcsAdapterRegistry::discover(&std::env::current_dir().unwrap()).unwrap();
      let adapter = registry.resolve("fixture", &digest).unwrap();
      let mut request = resolve_request();
      let VcsCommand::ResolveRevision(value) = &mut request.command else {
        unreachable!()
      };
      value.reference = "tip".to_owned();
      let outcome = adapter
        .execute(
          request,
          Duration::from_secs(2),
          Duration::from_millis(100),
          CancellationToken::new(),
        )
        .await
        .unwrap();
      assert!(
        matches!(outcome, Outcome::Resolved(value) if value.reference == "tip" && value.revision == "0123456789abcdef")
      );
      return;
    }
    let (root, digest) = install(
      &respond(&RESOLVED.replace("refs/heads/main", "tip")),
      all_capabilities(),
    );
    run_without_tempdir(
      "host::tests::process::an_opaque_reference_can_be_resolved_without_a_temporary_directory",
      &root,
      &digest,
    );
  }

  #[tokio::test]
  async fn stages_retained_candidate_bytes_only_for_an_advertised_candidate_read() {
    let bytes = b"private fixture bundle";
    let request = candidate_request(bytes);
    let script = r#"#!/bin/sh
IFS= read -r request || exit 90
[ "$(/bin/cat "$OCTACITY_VCS_CANDIDATE_BUNDLE")" = 'private fixture bundle' ] || exit 91
printf '%s\n' "$OCTACITY_VCS_CANDIDATE_BUNDLE" > staged-path
printf '%s\n' '{"protocol_version":1,"request_id":"request-01","outcome":{"status":"files","payload":[{"path":"Cargo.lock","offset":0,"content_base64":"bG9jaw==","truncated":false}]}}'
"#;
    for advertised in [false, true] {
      let mut capabilities = all_capabilities();
      capabilities.read_candidate_files = advertised;
      let (root, digest) = install(script, capabilities);
      let registry = load_registry(&root);
      let result = registry
        .resolve("fixture", &digest)
        .unwrap()
        .execute_with_candidate_bundle(
          request.clone(),
          bytes,
          Duration::from_secs(2),
          Duration::from_millis(100),
          CancellationToken::new(),
        )
        .await;
      let marker = root.path().join("fixture/staged-path");
      if advertised {
        assert!(matches!(result.unwrap(), Outcome::Files(files) if files[0].path == "Cargo.lock"));
        assert!(!Path::new(fs::read_to_string(marker).unwrap().trim()).exists());
      } else {
        assert!(matches!(result, Err(VcsHostError::Unsupported { .. })));
        assert!(!marker.exists());
      }
    }
  }

  #[test]
  fn waiting_to_stage_the_candidate_consumes_the_operation_budget() {
    single_blocking_worker_runtime().block_on(async {
      let capabilities = Capabilities {
        read_candidate_files: true,
        ..all_capabilities()
      };
      let (root, digest) = install("#!/bin/sh\ntouch spawned\nexit 90\n", capabilities);
      let registry = load_registry(&root);
      let adapter = registry.resolve("fixture", &digest).unwrap();
      let (release, worker) = hold_blocking_worker().await;

      let bytes = b"an artifact waiting for the filesystem worker";
      let result = tokio::time::timeout(
        Duration::from_secs(2),
        adapter.execute_with_candidate_bundle(
          candidate_request(bytes),
          bytes,
          Duration::from_millis(100),
          Duration::from_millis(100),
          CancellationToken::new(),
        ),
      )
      .await;
      release.send(()).unwrap();
      worker.await.unwrap();
      assert!(matches!(result, Ok(Err(VcsHostError::TimedOut { .. }))), "{result:?}");
      assert!(!root.path().join("fixture/spawned").exists());
    });
  }

  #[test]
  fn an_occupied_cleanup_worker_does_not_hold_a_completed_response() {
    single_blocking_worker_runtime().block_on(async {
      let script = format!(
        r#"#!/bin/sh
IFS= read -r request || exit 90
printf '%s\n' "${{OCTACITY_VCS_SCRATCH_DIRECTORY:?}}" > scratch-path
while [ ! -f respond ]; do /bin/sleep 0.02; done
printf '%s\n' '{RESOLVED}'
"#
      );
      let (root, digest) = install(&script, all_capabilities());
      let registry = load_registry(&root);
      let adapter = registry.resolve("fixture", &digest).unwrap();
      let directory = root.path().join("fixture");
      let operation = adapter.execute(
        resolve_request(),
        Duration::from_secs(3),
        Duration::from_millis(100),
        CancellationToken::new(),
      );
      tokio::pin!(operation);
      let scratch = tokio::select! {
        result = &mut operation => panic!("adapter finished before being released: {result:?}"),
        result = tokio::time::timeout(Duration::from_secs(2), async {
          loop {
            if let Ok(path) = fs::read_to_string(directory.join("scratch-path"))
              && let Some(path) = path.strip_suffix('\n')
            {
              break std::path::PathBuf::from(path);
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
          }
        }) => result.expect("adapter received the request and exposed its scratch path"),
      };
      let (release, worker) = hold_blocking_worker().await;
      fs::write(directory.join("respond"), b"").unwrap();
      let result = tokio::time::timeout(Duration::from_secs(1), &mut operation).await;
      let existed_while_held = scratch.is_dir();
      release.send(()).unwrap();
      worker.await.unwrap();

      assert!(matches!(result, Ok(Ok(Outcome::Resolved(_)))), "{result:?}");
      assert!(existed_while_held, "cleanup was still queued");
      tokio::time::timeout(Duration::from_secs(2), async {
        while scratch.exists() {
          tokio::time::sleep(Duration::from_millis(10)).await;
        }
      })
      .await
      .expect("the worker cleans scratch after the caller receives its response");
    });
  }

  #[cfg(any(target_os = "linux", target_os = "macos"))]
  #[test]
  fn expired_queued_staging_does_not_retain_the_candidate_bytes() {
    if let Ok(digest) = std::env::var(CHILD_DIGEST) {
      single_blocking_worker_runtime().block_on(async {
        let registry = VcsAdapterRegistry::discover(&std::env::current_dir().unwrap()).unwrap();
        let adapter = registry.resolve("fixture", &digest).unwrap();
        let (release, worker) = hold_blocking_worker().await;
        let bytes = vec![b'x'; 8 * 1024 * 1024];
        let request = candidate_request(&bytes);
        let before = resident_kib();
        for _ in 0..4 {
          let result = adapter
            .execute_with_candidate_bundle(
              request.clone(),
              &bytes,
              Duration::from_millis(100),
              Duration::from_millis(100),
              CancellationToken::new(),
            )
            .await;
          assert!(matches!(result, Err(VcsHostError::TimedOut { .. })), "{result:?}");
        }
        let retained = resident_kib().saturating_sub(before);
        release.send(()).unwrap();
        worker.await.unwrap();
        // While the worker is held there must not be one full copy per expired request.
        assert!(
          retained < 2 * bytes.len() / 1024,
          "expired requests still occupy {retained} KiB"
        );
      });
      return;
    }
    let capabilities = Capabilities {
      read_candidate_files: true,
      ..all_capabilities()
    };
    let (root, digest) = install("#!/bin/sh\nexit 90\n", capabilities);
    run_without_tempdir(
      "host::tests::process::expired_queued_staging_does_not_retain_the_candidate_bytes",
      &root,
      &digest,
    );
  }

  #[cfg(any(target_os = "linux", target_os = "macos"))]
  fn resident_kib() -> usize {
    let output = std::process::Command::new("/bin/ps")
      .args(["-o", "rss=", "-p", &std::process::id().to_string()])
      .output()
      .unwrap();
    assert!(output.status.success());
    String::from_utf8(output.stdout).unwrap().trim().parse().unwrap()
  }

  fn single_blocking_worker_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
      .enable_all()
      .max_blocking_threads(1)
      .build()
      .unwrap()
  }

  async fn hold_blocking_worker() -> (std::sync::mpsc::Sender<()>, tokio::task::JoinHandle<()>) {
    let (release, held) = std::sync::mpsc::channel();
    let (started, ready) = tokio::sync::oneshot::channel();
    let worker = tokio::task::spawn_blocking(move || {
      started.send(()).unwrap();
      let _ = held.recv_timeout(Duration::from_secs(5));
    });
    ready.await.unwrap();
    (release, worker)
  }

  #[tokio::test]
  async fn a_cancelled_or_expired_candidate_does_not_need_a_temporary_directory() {
    if let Ok(digest) = std::env::var(CHILD_DIGEST) {
      let registry = VcsAdapterRegistry::discover(&std::env::current_dir().unwrap()).unwrap();
      let adapter = registry.resolve("fixture", &digest).unwrap();
      let bytes = b"a candidate that should never be staged";
      let cancellation = CancellationToken::new();
      cancellation.cancel();
      let result = adapter
        .execute_with_candidate_bundle(
          candidate_request(bytes),
          bytes,
          Duration::from_secs(2),
          Duration::from_millis(100),
          cancellation,
        )
        .await;
      assert!(matches!(result, Err(VcsHostError::Cancelled { .. })), "{result:?}");
      let result = adapter
        .execute_with_candidate_bundle(
          candidate_request(bytes),
          bytes,
          Duration::from_nanos(1),
          Duration::from_millis(100),
          CancellationToken::new(),
        )
        .await;
      assert!(matches!(result, Err(VcsHostError::TimedOut { .. })), "{result:?}");
      return;
    }
    let capabilities = Capabilities {
      read_candidate_files: true,
      ..all_capabilities()
    };
    let (root, digest) = install("#!/bin/sh\nexit 90\n", capabilities);
    run_without_tempdir(
      "host::tests::process::a_cancelled_or_expired_candidate_does_not_need_a_temporary_directory",
      &root,
      &digest,
    );
  }

  fn run_without_tempdir(test: &str, root: &TempDir, digest: &str) {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
      .args(["--exact", test, "--nocapture"])
      .current_dir(root.path())
      .env(CHILD_DIGEST, digest)
      .env("TMPDIR", root.path().join("missing"))
      .output()
      .unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
      output.status.success() && stdout.contains(&format!("test {test} ... ok")),
      "{}\n{}",
      stdout,
      String::from_utf8_lossy(&output.stderr)
    );
  }

  fn candidate_request(bytes: &[u8]) -> Request {
    Request {
      protocol_version: 1,
      request_id: "request-01".to_owned(),
      command: VcsCommand::ReadFiles(octacity_vcs_protocol::ReadFiles {
        repository: repository_access(),
        revision: "a".repeat(40),
        paths: vec!["Cargo.lock".to_owned()],
        max_bytes: 32,
        candidate: Some(octacity_vcs_protocol::CandidateBundle {
          base_revision: "b".repeat(40),
          parent_revision: "b".repeat(40),
          size_bytes: bytes.len() as u64,
          sha256: hex::encode(Sha256::digest(bytes)),
        }),
      }),
    }
  }

  #[tokio::test]
  async fn rejects_malformed_spoofed_and_operation_mismatched_responses() {
    for response in [
      "{",
      r#"{"protocol_version":1,"request_id":"different-request","outcome":{"status":"resolved","payload":{"reference":"refs/heads/main","revision":"0123456789abcdef"}}}"#,
      r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"resolved","payload":{"reference":"refs/heads/other","revision":"0123456789abcdef"}}}"#,
      r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"commit","payload":{"revision":"0123456789abcdef","parents":[],"message":"commit","author_display":null,"committed_at_unix_ms":null,"metadata":{}}}}"#,
    ] {
      let (root, digest) = install(&respond(response), all_capabilities());
      let error = execute(&root, &digest, resolve_request()).await.unwrap_err();
      assert_eq!(error.class(), HostFailureClass::ProtocolFault);
    }
  }

  #[tokio::test]
  async fn enforces_request_specific_page_and_file_limits() {
    let references = r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"references","payload":{"entries":[{"name":"refs/heads/main","kind":"branch","revision":"a"},{"name":"refs/heads/next","kind":"branch","revision":"b"}],"next_cursor":null}}}"#;
    let (root, digest) = install(&respond(references), all_capabilities());
    let request = Request {
      protocol_version: VCS_PROTOCOL_VERSION,
      request_id: "request-01".to_owned(),
      command: VcsCommand::ListReferences(ListReferences {
        repository: repository_access(),
        cursor: None,
        page_size: 1,
        prefix: None,
      }),
    };
    assert_eq!(
      execute(&root, &digest, request).await.unwrap_err().class(),
      HostFailureClass::ProtocolFault
    );

    let file = r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"file","payload":{"path":"README.md","offset":0,"content_base64":"dG9vIGxhcmdl","truncated":false}}}"#;
    let (root, digest) = install(&respond(file), all_capabilities());
    let request = Request {
      protocol_version: VCS_PROTOCOL_VERSION,
      request_id: "request-01".to_owned(),
      command: VcsCommand::ReadFile(ReadFile {
        repository: repository_access(),
        revision: "0123456789abcdef".to_owned(),
        path: "README.md".to_owned(),
        offset: 0,
        max_bytes: 4,
      }),
    };
    assert_eq!(
      execute(&root, &digest, request).await.unwrap_err().class(),
      HostFailureClass::ProtocolFault
    );
  }

  #[tokio::test]
  async fn accepts_every_advertised_vcs_result_shape() {
    let cases = [
      (
        Request {
          protocol_version: 1,
          request_id: "request-01".to_owned(),
          command: VcsCommand::ListReferences(ListReferences {
            repository: repository_access(),
            cursor: None,
            page_size: 10,
            prefix: None,
          }),
        },
        r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"references","payload":{"entries":[],"next_cursor":null}}}"#,
      ),
      (
        Request {
          protocol_version: 1,
          request_id: "request-01".to_owned(),
          command: VcsCommand::ReadCommit(ReadCommit {
            repository: repository_access(),
            revision: "abc".to_owned(),
          }),
        },
        r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"commit","payload":{"revision":"abc","parents":[],"message":"message","author_display":null,"committed_at_unix_ms":null,"metadata":{}}}}"#,
      ),
      (
        tree_request(),
        r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"tree","payload":{"entries":[{"path":"README.md","kind":"file","size_bytes":4}],"next_cursor":null}}}"#,
      ),
      (
        file_request(),
        r#"{"protocol_version":1,"request_id":"request-01","outcome":{"status":"file","payload":{"path":"README.md","offset":0,"content_base64":"dGVzdA==","truncated":false}}}"#,
      ),
      (resolve_request(), RESOLVED),
    ];
    for (request, response) in cases {
      let (root, digest) = install(&respond(response), all_capabilities());
      execute(&root, &digest, request).await.unwrap();
    }
  }

  #[tokio::test]
  async fn preserves_all_adapter_failure_classes() {
    for class in [
      FailureClass::InvalidRequest,
      FailureClass::Unsupported,
      FailureClass::Permanent,
      FailureClass::Transient,
      FailureClass::Cancelled,
      FailureClass::ProtocolFault,
    ] {
      let response = serde_json::json!({
        "protocol_version": 1,
        "request_id": "request-01",
        "outcome": {
          "status": "failure",
          "payload": {
            "class": class,
            "code": "classified",
            "diagnostic": "safe diagnostic",
            "retry_after_ms": (class == FailureClass::Transient).then_some(250),
          }
        }
      })
      .to_string();
      let (root, digest) = install(&respond(&response), all_capabilities());
      let outcome = execute(&root, &digest, resolve_request()).await.unwrap();
      assert!(matches!(outcome, Outcome::Failure(failure) if failure.class == class));
    }
  }

  #[tokio::test]
  async fn classifies_crashes_timeouts_cancellation_and_replacement() {
    let (root, digest) = install(
      "#!/bin/sh\nIFS= read -r request || exit 90\nexit 17\n",
      all_capabilities(),
    );
    let error = execute(&root, &digest, resolve_request()).await.unwrap_err();
    assert!(matches!(error, VcsHostError::Crashed { .. }));
    assert_eq!(error.class(), HostFailureClass::Transient);

    let (root, digest) = install(
      "#!/bin/sh\nIFS= read -r request || exit 90\n/bin/sleep 30\n",
      all_capabilities(),
    );
    let registry = load_registry(&root);
    let error = registry
      .resolve("fixture", &digest)
      .unwrap()
      .execute(
        resolve_request(),
        Duration::from_millis(40),
        Duration::from_millis(40),
        CancellationToken::new(),
      )
      .await
      .unwrap_err();
    assert!(matches!(error, VcsHostError::TimedOut { .. }));

    let (root, digest) = install(
      "#!/bin/sh\nIFS= read -r request || exit 90\n/bin/sleep 30\n",
      all_capabilities(),
    );
    let cancellation = CancellationToken::new();
    let cancel = cancellation.clone();
    tokio::spawn(async move {
      tokio::time::sleep(Duration::from_millis(30)).await;
      cancel.cancel();
    });
    let registry = load_registry(&root);
    let error = registry
      .resolve("fixture", &digest)
      .unwrap()
      .execute(
        resolve_request(),
        Duration::from_secs(2),
        Duration::from_millis(40),
        cancellation,
      )
      .await
      .unwrap_err();
    assert_eq!(error.class(), HostFailureClass::Cancelled);

    let (root, digest) = install(&respond(RESOLVED), all_capabilities());
    let registry = load_registry(&root);
    let adapter = registry.resolve("fixture", &digest).unwrap();
    fs::write(root.path().join("fixture/adapter"), "#!/bin/sh\nexit 17\n").unwrap();
    make_executable(&root.path().join("fixture/adapter"));
    let error = adapter
      .execute(
        resolve_request(),
        Duration::from_secs(2),
        Duration::from_millis(100),
        CancellationToken::new(),
      )
      .await
      .unwrap_err();
    assert_eq!(error.class(), HostFailureClass::Permanent);
  }

  #[tokio::test]
  async fn a_crashed_adapter_leaves_no_operation_scratch() {
    let (root, digest) = install(
      r#"#!/bin/sh
IFS= read -r request || exit 90
scratch="${OCTACITY_VCS_SCRATCH_DIRECTORY:-$PWD/legacy-scratch}"
/bin/mkdir -p "$scratch/repository.git/objects" || exit 91
printf '%s\n' sample > "$scratch/repository.git/objects/pack"
printf '%s\n' "$scratch" > scratch-path
exit 17
"#,
      all_capabilities(),
    );
    let error = execute(&root, &digest, file_request()).await.unwrap_err();
    assert!(matches!(error, VcsHostError::Crashed { .. }));
    let scratch = fs::read_to_string(root.path().join("fixture/scratch-path")).unwrap();
    assert!(
      !Path::new(scratch.trim()).exists(),
      "crash left the operation scratch directory behind"
    );
  }

  #[tokio::test]
  async fn a_caller_deadline_cancels_the_active_adapter_before_cleanup() {
    let (root, digest) = install(
      r#"#!/bin/sh
IFS= read -r request || exit 90
scratch="${OCTACITY_VCS_SCRATCH_DIRECTORY:?}"
printf '%s\n' "$scratch" > scratch-path
printf '%s\n' sample > "$scratch/in-progress"
touch started
IFS= read -r cancel || exit 91
case "$cancel" in
  *'"operation":"cancel"'*'"target_operation_id":"operation-01"'*)
    [ -f "$scratch/in-progress" ] || exit 93
    touch cancelled ;;
  *) exit 92 ;;
esac
"#,
      all_capabilities(),
    );
    let directory = root.path().join("fixture");
    let registry = load_registry(&root);
    let adapter = registry.resolve("fixture", &digest).unwrap();
    let wait_for = |name| {
      let marker = directory.join(name);
      async move {
        while !marker.is_file() {
          tokio::time::sleep(Duration::from_millis(10)).await;
        }
      }
    };
    {
      let operation = adapter.execute(
        file_request(),
        Duration::from_secs(30),
        Duration::from_secs(1),
        CancellationToken::new(),
      );
      tokio::pin!(operation);
      tokio::select! {
        result = &mut operation => panic!("adapter finished before the deadline: {result:?}"),
        result = tokio::time::timeout(Duration::from_secs(5), wait_for("started")) => result.expect("adapter started"),
      }
      assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut operation)
          .await
          .is_err()
      );
    }
    tokio::time::timeout(Duration::from_secs(3), wait_for("cancelled"))
      .await
      .expect("the adapter receives Cancel after the caller drops the request");
    let scratch = fs::read_to_string(directory.join("scratch-path")).unwrap();
    tokio::time::timeout(Duration::from_secs(3), async {
      while Path::new(scratch.trim()).exists() {
        tokio::time::sleep(Duration::from_millis(10)).await;
      }
    })
    .await
    .expect("the host removes scratch after cancellation cleanup");
  }

  #[tokio::test]
  async fn a_caller_deadline_still_cleans_up_after_the_response_frame() {
    let (root, digest) = install(
      r#"#!/bin/sh
IFS= read -r request || exit 90
scratch="${OCTACITY_VCS_SCRATCH_DIRECTORY:?}"
printf '%s\n' "$scratch" > scratch-path
printf '%s\n' '{"protocol_version":1,"request_id":"request-01","outcome":{"status":"file","payload":{"path":"README.md","offset":0,"content_base64":"dGVzdA==","truncated":false}}}'
if IFS= read -r extra; then exit 91; fi
touch response-read
exec /bin/sleep 30
"#,
      all_capabilities(),
    );
    let directory = root.path().join("fixture");
    let registry = load_registry(&root);
    let adapter = registry.resolve("fixture", &digest).unwrap();
    let cancellation = CancellationToken::new();
    let operation = adapter.execute(
      file_request(),
      Duration::from_secs(30),
      Duration::from_millis(100),
      cancellation.clone(),
    );
    tokio::pin!(operation);
    tokio::select! {
      result = &mut operation => panic!("adapter finished before cancellation: {result:?}"),
      result = tokio::time::timeout(Duration::from_secs(4), async {
        while !directory.join("response-read").is_file() {
          tokio::time::sleep(Duration::from_millis(10)).await;
        }
      }) => result.expect("host received the response and closed adapter stdin"),
    }
    let scratch = fs::read_to_string(directory.join("scratch-path")).unwrap();
    cancellation.cancel();
    let error = tokio::time::timeout(Duration::from_secs(2), &mut operation)
      .await
      .expect("cancellation must interrupt waiting for exit after a response")
      .unwrap_err();
    assert!(matches!(error, VcsHostError::Cancelled { .. }));
    assert!(
      !Path::new(scratch.trim()).exists(),
      "cancelled operation leaked scratch"
    );
  }

  #[tokio::test]
  async fn a_caller_can_cancel_after_stdout_closes_without_a_response() {
    let (root, digest) = install(
      r#"#!/bin/sh
IFS= read -r request || exit 90
exec 1>&-
touch stdout-closed
IFS= read -r cancel || exit 91
case "$cancel" in
  *'"operation":"cancel"'*'"target_operation_id":"operation-01"'*) touch cancelled ;;
  *) exit 92 ;;
esac
exec /bin/sleep 30
"#,
      all_capabilities(),
    );
    let directory = root.path().join("fixture");
    let registry = load_registry(&root);
    let adapter = registry.resolve("fixture", &digest).unwrap();
    let cancellation = CancellationToken::new();
    let operation = adapter.execute(
      file_request(),
      Duration::from_secs(30),
      Duration::from_millis(100),
      cancellation.clone(),
    );
    tokio::pin!(operation);
    tokio::select! {
      result = &mut operation => panic!("adapter finished before cancellation: {result:?}"),
      result = tokio::time::timeout(Duration::from_secs(4), async {
        while !directory.join("stdout-closed").is_file() {
          tokio::time::sleep(Duration::from_millis(10)).await;
        }
        // Let the host reach the wait for process exit after observing EOF.
        tokio::time::sleep(Duration::from_millis(100)).await;
      }) => result.expect("adapter closed stdout"),
    }
    cancellation.cancel();
    let error = tokio::time::timeout(Duration::from_secs(2), &mut operation)
      .await
      .expect("cancellation must interrupt waiting for exit after EOF")
      .unwrap_err();
    assert!(matches!(error, VcsHostError::Cancelled { .. }));
    assert!(directory.join("cancelled").exists(), "adapter did not receive Cancel");
  }

  #[tokio::test]
  async fn rejects_unadvertised_operations_before_spawn() {
    let capabilities = Capabilities {
      resolve_revision: false,
      ..all_capabilities()
    };
    let (root, digest) = install("#!/bin/sh\nexit 99\n", capabilities);
    let error = execute(&root, &digest, resolve_request()).await.unwrap_err();
    assert_eq!(error.class(), HostFailureClass::Unsupported);
  }

  #[tokio::test]
  async fn cancellation_and_expired_deadlines_are_observed_before_spawn() {
    let root = TempDir::new().unwrap();
    let marker = root.path().join("spawned");
    let script = format!("#!/bin/sh\ntouch '{}'\nexit 99\n", marker.display());
    let (installation, digest) = install(&script, all_capabilities());
    let registry = load_registry(&installation);
    let adapter = registry.resolve("fixture", &digest).unwrap();

    let cancellation = CancellationToken::new();
    cancellation.cancel();
    let error = adapter
      .execute(
        resolve_request(),
        Duration::from_secs(2),
        Duration::from_millis(10),
        cancellation,
      )
      .await
      .unwrap_err();
    assert!(matches!(error, VcsHostError::Cancelled { .. }));
    assert!(!marker.exists());

    let error = adapter
      .execute(
        resolve_request(),
        Duration::from_nanos(1),
        Duration::from_millis(10),
        CancellationToken::new(),
      )
      .await
      .unwrap_err();
    assert!(matches!(error, VcsHostError::TimedOut { .. }));
    assert!(!marker.exists());
  }

  async fn execute(root: &TempDir, digest: &str, request: Request) -> Result<Outcome, VcsHostError> {
    load_registry(root)
      .resolve("fixture", digest)
      .unwrap()
      .execute(
        request,
        Duration::from_secs(2),
        Duration::from_millis(100),
        CancellationToken::new(),
      )
      .await
  }

  fn resolve_request() -> Request {
    Request {
      protocol_version: VCS_PROTOCOL_VERSION,
      request_id: "request-01".to_owned(),
      command: VcsCommand::ResolveRevision(ResolveRevision {
        repository: repository_access(),
        reference: "refs/heads/main".to_owned(),
      }),
    }
  }

  fn tree_request() -> Request {
    Request {
      protocol_version: 1,
      request_id: "request-01".to_owned(),
      command: VcsCommand::ListTree(octacity_vcs_protocol::ListTree {
        repository: repository_access(),
        revision: "abc".to_owned(),
        path: None,
        cursor: None,
        page_size: 10,
      }),
    }
  }

  fn file_request() -> Request {
    Request {
      protocol_version: 1,
      request_id: "request-01".to_owned(),
      command: VcsCommand::ReadFile(ReadFile {
        repository: repository_access(),
        revision: "abc".to_owned(),
        path: "README.md".to_owned(),
        offset: 0,
        max_bytes: 4,
      }),
    }
  }

  fn all_capabilities() -> Capabilities {
    Capabilities {
      list_references: true,
      read_commit: true,
      list_tree: true,
      read_file: true,
      read_files: true,
      read_candidate_files: false,
      resolve_revision: true,
    }
  }

  fn respond(response: &str) -> String {
    format!("#!/bin/sh\nIFS= read -r request || exit 90\nprintf '%s\\n' '{response}'\n")
  }

  fn install(script: &str, capabilities: Capabilities) -> (TempDir, String) {
    let root = TempDir::new().unwrap();
    let directory = root.path().join("fixture");
    fs::create_dir(&directory).unwrap();
    let executable = directory.join("adapter");
    fs::write(&executable, script).unwrap();
    make_executable(&executable);
    let digest = hex::encode(Sha256::digest(script.as_bytes()));
    fs::write(
      directory.join("adapter.toml"),
      format!(
        "manifest_version = 1\nadapter_id = \"fixture\"\nexecutable = \"adapter\"\nexecutable_sha256 = \"{digest}\"\n\n[protocol]\nmin = {}\nmax = {}\n\n[capabilities]\nlist_references = {}\nread_commit = {}\nlist_tree = {}\nread_file = {}\nread_files = {}\nread_candidate_files = {}\nresolve_revision = {}\n",
        ProtocolRange { min: 1, max: 1 }.min,
        ProtocolRange { min: 1, max: 1 }.max,
        capabilities.list_references,
        capabilities.read_commit,
        capabilities.list_tree,
        capabilities.read_file,
        capabilities.read_files,
        capabilities.read_candidate_files,
        capabilities.resolve_revision,
      ),
    )
    .unwrap();
    (root, digest)
  }

  fn load_registry(root: &TempDir) -> VcsAdapterRegistry {
    VcsAdapterRegistry::discover(root.path()).unwrap()
  }

  fn make_executable(path: &Path) {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
  }
}
