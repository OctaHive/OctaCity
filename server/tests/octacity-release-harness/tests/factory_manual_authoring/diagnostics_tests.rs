//! Failure collection through the same HTTP and private-file boundaries as the release journey.
use super::*;
use axum::{Router, extract::Request, response::IntoResponse};
use std::os::unix::fs::PermissionsExt as _;

const BUILD: &str = "10000000-0000-4000-8000-000000000001";
const ATTEMPT: &str = "20000000-0000-4000-8000-000000000001";
const JOB: &str = "30000000-0000-4000-8000-000000000001";
const RESULT: &str = r#"{"status":"failed","error":"private-model-failure"}"#;
const TRACE: &str = "{\"type\":\"stderr\",\"text\":\"private-model-stderr\"}\n";

#[tokio::test]
async fn manual_run_stops_waiting_and_keeps_only_safe_failure_evidence() {
  let directory = tempfile::tempdir().unwrap();
  let client = Client::new();
  assert!(!diagnostics::manual_run_completed(&client, "", None, &json!({"state":"waiting"}), directory.path()).await);
  assert!(diagnostics::manual_run_completed(&client, "", None, &json!({"state":"completed"}), directory.path()).await);

  let run = json!({
    "id":"run", "state":"stopped", "version":9,
    "diagnostics":{
      "flow_failure":{"node":"resume","phase":"node_execution"},
      "human_actions":[{"context":"private-model-canary"}],
    },
  });
  let path = directory.path().to_path_buf();
  let observed = run.clone();
  let failure = tokio::spawn(async move {
    diagnostics::manual_run_completed(&client, "", None, &observed, &path).await;
  })
  .await
  .expect_err("a stopped Run requires intervention and must fail the unattended journey immediately")
  .into_panic();
  let message = failure.downcast_ref::<String>().unwrap();
  assert!(message.contains("stopped"));
  assert!(!message.contains("private-model-canary"));
  let evidence = directory.path().join("manual-run-failure.json");
  let raw = fs::read_to_string(&evidence).unwrap();
  assert_eq!(fs::metadata(evidence).unwrap().permissions().mode() & 0o777, 0o600);
  assert!(!raw.contains("private-model-canary"));
  let evidence: Value = serde_json::from_str(&raw).unwrap();
  assert_eq!(evidence["run"]["state"], "stopped");
  assert_eq!(evidence["run"]["version"], 9);
  assert_eq!(
    evidence["run"]["diagnostics"]["flow_failure"],
    run["diagnostics"]["flow_failure"]
  );
}

#[test]
fn manual_run_deadline_preserves_the_last_observed_state() {
  let directory = tempfile::tempdir().unwrap();
  let last = json!({"state":"running","version":11,"diagnostics":{"current_nodes":[{"node":"translate"}]}});
  let failure = std::panic::catch_unwind(|| {
    diagnostics::fail_manual_run("manual pipeline deadline elapsed", Some(&last), directory.path());
  });
  assert!(failure.is_err());
  let evidence: Value =
    serde_json::from_slice(&fs::read(directory.path().join("manual-run-failure.json")).unwrap()).unwrap();
  assert_eq!(evidence["failure"], "manual pipeline deadline elapsed");
  assert_eq!(evidence["run"]["state"], "running");
  assert_eq!(
    evidence["run"]["diagnostics"]["current_nodes"],
    last["diagnostics"]["current_nodes"]
  );
}

#[tokio::test]
async fn deadline_during_build_collection_does_not_warn_about_a_saved_run() {
  const CHILD: &str = "OCTACITY_TEST_RETAINED_RUN_DEADLINE";
  let Ok(mode) = env::var(CHILD) else {
    for mode in ["saved", "partial"] {
      let output = std::process::Command::new(env::current_exe().unwrap())
        .args([
          "--exact",
          "diagnostics_tests::deadline_during_build_collection_does_not_warn_about_a_saved_run",
          "--nocapture",
        ])
        .env(CHILD, mode)
        .output()
        .unwrap();
      let stderr = String::from_utf8_lossy(&output.stderr);
      assert!(output.status.success(), "{stderr}");
      assert!(stderr.contains("manual pipeline is stopped"), "{stderr}");
      assert_eq!(
        stderr.contains("could not save manual Run diagnostics"),
        mode == "partial",
        "{stderr}"
      );
    }
    return;
  };

  let (origin, server) = fixture(Some("pending_builds")).await;
  let directory = tempfile::tempdir().unwrap();
  let run = json!({"state":"stopped","version":13,"diagnostics":{"flow_failure":{"node":"resume"}}});
  let observed = timeout(
    Duration::ZERO,
    diagnostics::manual_run_completed(&Client::new(), &origin, Some("project"), &run, directory.path()),
  )
  .await;
  assert!(observed.is_err(), "the Build query must be interrupted by the deadline");
  let evidence = directory.path().join("manual-run-failure.json");
  if mode == "partial" {
    fs::write(&evidence, b"{").unwrap();
  }
  let saved = fs::read(&evidence).unwrap();
  let failure = std::panic::catch_unwind(|| {
    diagnostics::fail_manual_run("manual pipeline deadline elapsed", Some(&run), directory.path());
  });
  assert!(failure.is_err());
  assert_eq!(fs::read(evidence).unwrap(), saved);
  server.abort();
}

async fn fixture(unavailable: Option<&'static str>) -> (String, tokio::task::JoinHandle<()>) {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let origin = format!("http://{}", listener.local_addr().unwrap());
  let server_origin = origin.clone();
  let router = Router::new().fallback(move |request: Request| {
    let origin = server_origin.clone();
    async move {
      let path = request.uri().path();
      let value = if path == "/api/v1/factory-runs/run" {
        json!({"state":"stopped","version":13,"diagnostics":{"flow_failure":{"node":"compose"}},"private":"private-run-canary"})
      } else if path == "/api/v1/projects/project/builds" {
        if unavailable == Some("pending_builds") { std::future::pending::<()>().await; }
        if unavailable == Some("builds") { return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(); }
        json!({"items":[{"id":BUILD,"state":"failed","current_attempt_id":ATTEMPT}]})
      } else if path == format!("/api/v1/attempts/{ATTEMPT}") {
        if unavailable == Some("attempt") { return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(); }
        json!({"attempt":{"id":ATTEMPT},"jobs":[{"id":JOB,"state":"failed"}],"edges":[]})
      } else if path == format!("/api/v1/jobs/{JOB}/events") {
        if unavailable == Some("events") { return axum::http::StatusCode::SERVICE_UNAVAILABLE.into_response(); }
        if request.uri().query().unwrap_or_default().contains("after=0&") {
          json!({"items":(1..=100).map(|sequence| json!({"sequence":sequence,"kind":"output","payload":{"text":"private-job-output"}})).collect::<Vec<_>>(),"cursor":100})
        } else {
          json!({"items":[{"sequence":101,"kind":"failed","payload":{"reason":"model exited 64"}}],"cursor":101})
        }
      } else if path == format!("/api/v1/builds/{BUILD}/artifacts") {
        json!({"items":[{"id":"result","name":"codex-run-result"},{"id":"trace","name":"codex-run-trace"}]})
      } else if path == "/api/v1/artifacts/result/download" {
        json!({"get_url":format!("{origin}/objects/result?signature=private-download-signature")})
      } else if path == "/api/v1/artifacts/trace/download" {
        json!({"get_url":format!("{origin}/objects/trace?signature=private-download-signature")})
      } else if path == "/objects/result" {
        if unavailable == Some("result") { return axum::http::StatusCode::FORBIDDEN.into_response(); }
        if unavailable == Some("oversized_result") { return "x".repeat(4 * 1024 * 1024 + 1).into_response(); }
        return RESULT.into_response();
      } else if path == "/objects/trace" {
        return TRACE.into_response();
      } else {
        return axum::http::StatusCode::NOT_FOUND.into_response();
      };
      axum::Json(value).into_response()
    }
  });
  let server = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
  (origin, server)
}

#[tokio::test]
async fn recovery_retains_the_stop_and_failed_build_before_the_checkpoint() {
  let (origin, server) = fixture(None).await;
  let evidence = tempfile::tempdir().unwrap();
  let directory = evidence.path().to_path_buf();
  let worker = tokio::spawn(async move {
    recovery::checkpoint(&Client::new(), &origin, "project", "run", &directory).await;
  });
  let failure = timeout(Duration::from_secs(2), worker)
    .await
    .expect("a stopped Run cannot reach the checkpoint")
    .unwrap_err();
  server.abort();
  let panic = failure.into_panic();
  let message = panic.downcast_ref::<String>().unwrap();
  assert!(message.contains("stopped"));
  assert!(!message.contains("private-run-canary"));
  let raw = fs::read_to_string(evidence.path().join("manual-run-failure.json")).unwrap();
  assert!(!raw.contains("private-run-canary"));
  let run: Value = serde_json::from_str(&raw).unwrap();
  assert_eq!(run["run"]["state"], "stopped");
  assert_eq!(run["run"]["diagnostics"]["flow_failure"]["node"], "compose");
  let build = evidence.path().join(format!("failed-build-{BUILD}"));
  assert_eq!(
    fs::read(build.join("codex-run-result.json")).unwrap(),
    RESULT.as_bytes()
  );
  assert_eq!(
    fs::read(build.join("codex-run-trace.ndjson")).unwrap(),
    TRACE.as_bytes()
  );
  assert!(build.join(format!("job-{JOB}-events.json")).is_file());
}

#[tokio::test]
async fn stopped_run_keeps_its_reason_and_failed_build_evidence() {
  for unavailable in [None, Some("builds")] {
    let (origin, server) = fixture(unavailable).await;
    let evidence = tempfile::tempdir().unwrap();
    let directory = evidence.path().to_path_buf();
    let failure = tokio::spawn(async move {
      diagnostics::manual_run_completed(
        &Client::new(),
        &origin,
        Some("project"),
        &json!({"state":"stopped","version":13,"diagnostics":{"flow_failure":{"node":"resume"}}}),
        &directory,
      )
      .await;
    })
    .await
    .unwrap_err();
    server.abort();
    assert!(
      failure
        .into_panic()
        .downcast_ref::<String>()
        .unwrap()
        .contains("stopped")
    );
    let run: Value =
      serde_json::from_slice(&fs::read(evidence.path().join("manual-run-failure.json")).unwrap()).unwrap();
    assert_eq!(run["run"]["state"], "stopped");
    assert_eq!(run["run"]["diagnostics"]["flow_failure"]["node"], "resume");
    if unavailable.is_none() {
      assert_eq!(
        fs::read(
          evidence
            .path()
            .join(format!("failed-build-{BUILD}/codex-run-result.json"))
        )
        .unwrap(),
        RESULT.as_bytes(),
      );
    }
  }
}

#[tokio::test]
async fn failed_build_diagnostics_are_private_and_complete_before_the_original_assert() {
  let (origin, server) = fixture(None).await;
  let evidence = tempfile::tempdir().unwrap();
  let directory = evidence.path().to_path_buf();
  let failure = tokio::spawn(async move {
    diagnostics::manual_run_completed(
      &Client::new(),
      &origin,
      Some("project"),
      &json!({"state":"running"}),
      &directory,
    )
    .await;
  })
  .await
  .unwrap_err();
  server.abort();
  assert!(failure.is_panic());
  let panic = failure.into_panic();
  let message = panic.downcast_ref::<String>().unwrap();
  assert!(message.contains("ordinary Build failed"));
  assert!(!message.contains("private-model") && !message.contains("private-download"));
  let retained = evidence.path().join(format!("failed-build-{BUILD}"));
  assert_eq!(fs::metadata(&retained).unwrap().permissions().mode() & 0o777, 0o700);
  assert_eq!(
    fs::read(retained.join("codex-run-result.json")).unwrap(),
    RESULT.as_bytes()
  );
  assert_eq!(
    fs::read(retained.join("codex-run-trace.ndjson")).unwrap(),
    TRACE.as_bytes()
  );
  let events: Value =
    serde_json::from_slice(&fs::read(retained.join(format!("job-{JOB}-events.json"))).unwrap()).unwrap();
  assert_eq!(events["items"].as_array().unwrap().len(), 101);
  assert_eq!(events["items"][100]["payload"]["reason"], "model exited 64");
  for entry in fs::read_dir(retained).unwrap() {
    let entry = entry.unwrap();
    assert_eq!(entry.metadata().unwrap().permissions().mode() & 0o777, 0o600);
    assert!(!String::from_utf8_lossy(&fs::read(entry.path()).unwrap()).contains("private-download-signature"));
  }
}

#[tokio::test]
async fn failed_build_diagnostics_keep_available_sources_when_another_source_fails() {
  for unavailable in ["result", "events", "attempt", "oversized_result"] {
    let (origin, server) = fixture(Some(unavailable)).await;
    let evidence = tempfile::tempdir().unwrap();
    let directory = evidence.path().to_path_buf();
    let failure = tokio::spawn(async move {
      diagnostics::manual_run_completed(
        &Client::new(),
        &origin,
        Some("project"),
        &json!({"state":"running"}),
        &directory,
      )
      .await;
    })
    .await
    .unwrap_err();
    server.abort();
    assert!(failure.is_panic());
    assert!(
      failure
        .into_panic()
        .downcast_ref::<String>()
        .unwrap()
        .contains("ordinary Build failed")
    );
    let retained = evidence.path().join(format!("failed-build-{BUILD}"));
    assert_eq!(
      fs::read(retained.join("codex-run-trace.ndjson")).unwrap(),
      TRACE.as_bytes(),
      "{unavailable}"
    );
    if unavailable != "result" && unavailable != "oversized_result" {
      assert_eq!(
        fs::read(retained.join("codex-run-result.json")).unwrap(),
        RESULT.as_bytes()
      );
    } else {
      assert!(!retained.join("codex-run-result.json").exists());
      assert!(retained.join(format!("job-{JOB}-events.json")).is_file());
    }
    let errors = fs::read_to_string(retained.join("collection-error.json")).unwrap();
    assert!(!errors.contains("private-download-signature"));
    assert!(errors.contains(if unavailable == "oversized_result" {
      "diagnostic_response_limit"
    } else {
      "diagnostic_http_failed"
    }));
  }
}
