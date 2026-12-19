//! Recovery checkpoints observed through ordinary management routes.
use super::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

pub(super) async fn checkpoint(client: &Client, origin: &str, project: &str, run: &str, directory: &Path) -> Value {
  let mut last_state = None;
  timeout(Duration::from_secs(180), async {
    loop {
      let state = last_state.insert(get_json(client, format!("{origin}/api/v1/factory-runs/{run}")).await);
      let failed_build_project = diagnostics::run_failure(state).map(|_| project);
      if diagnostics::manual_run_completed(client, origin, failed_build_project, state, directory).await {
        diagnostics::fail_manual_run("manual pipeline completed before recovery checkpoint", Some(state), directory);
      }
      let calls = get_json(client, format!("{origin}/api/v1/factory-runs/{run}/calls?limit=100")).await;
      assert!(
        calls["items"].as_array().unwrap().len() <= 1,
        "the accepted predecessor must wait at an explicit recovery checkpoint before any successor invocation"
      );
      let attempts = get_json(client, format!("{origin}/api/v1/factory-runs/{run}/node-attempts?limit=100")).await;
      if let Some(gate) = attempts["items"].as_array().unwrap().iter().find(|row| row["record"]["node_key"] == "resume") {
        let completions = get_json(client, format!("{origin}/api/v1/factory-runs/{run}/node-completions?limit=100")).await;
        assert_eq!(completions["items"].as_array().unwrap().len(), 1);
        assert_eq!(completions["items"][0]["record"]["node_key"], "compose");
        let builds = get_json(client, format!("{origin}/api/v1/factory-runs/{run}/builds?limit=100")).await;
        assert_eq!(builds["items"].as_array().unwrap().len(), 1);
        return json!({"gate":gate["record"],"calls":calls["items"],"builds":builds["items"],"node-completions":completions["items"]});
      }
      sleep(Duration::from_millis(100)).await;
    }
  }).await.unwrap_or_else(|_| {
    diagnostics::fail_manual_run("accepted predecessor did not reach the recovery checkpoint", last_state.as_ref(), directory)
  })
}

pub(super) async fn edit_documents(client: &Client, origin: &str, project: &str, original: &isolation::Authored) {
  for (name, artifact) in [
    ("Glossary", &original.documents[1]),
    ("Checklist", &original.documents[2]),
    ("Bulletin completion", &original.criteria),
    ("Bulletin request", &original.task),
  ] {
    let replacement = post_management(
      client,
      origin,
      &format!("/api/v1/projects/{project}/input-documents"),
      &format!("edit-{name}"),
      json!({"name":name,"content":"later-document-canary: changed after acceptance"}),
    )
    .await;
    assert_ne!(replacement["artifact"]["artifact_id"], artifact["artifact_id"]);
    let retained = get_json(
      client,
      format!(
        "{origin}/api/v1/projects/{project}/input-documents/{}",
        string(artifact, "artifact_id")
      ),
    )
    .await;
    assert!(!retained["content"].as_str().unwrap().contains("later-document-canary"));
  }
}

pub(super) async fn resume(client: &Client, origin: &str, run: &str, checkpoint: &Value) {
  for collection in ["calls", "builds", "node-completions"] {
    let page = get_json(
      client,
      format!("{origin}/api/v1/factory-runs/{run}/{collection}?limit=100"),
    )
    .await;
    assert_eq!(
      page["items"], checkpoint[collection],
      "restart must retain the accepted predecessor exactly"
    );
  }
  let state = client
    .get(format!("{origin}/api/v1/factory-runs/{run}"))
    .send()
    .await
    .unwrap();
  let etag = state.headers()["etag"].to_str().unwrap().to_owned();
  let path = format!(
    "/api/v1/factory-runs/{run}/nodes/{}/responses",
    string(&checkpoint["gate"], "id")
  );
  replay_after_lost_reply(
    client,
    origin,
    &path,
    "resume-after-restart",
    Some(&etag),
    json!({"outcome":"continue","value":true}),
  )
  .await;
}

/// One transparent TCP hop forwards the actual request and consumes the committed
/// response, then closes without acknowledging it. The normal API owns all effects.
pub(super) async fn replay_after_lost_reply(
  client: &Client,
  origin: &str,
  path: &str,
  key: &str,
  etag: Option<&str>,
  body: Value,
) -> Value {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let proxy = listener.local_addr().unwrap();
  let upstream = origin.strip_prefix("http://").unwrap().to_owned();
  let relay = tokio::spawn(async move {
    let (mut downstream, _) = listener.accept().await.unwrap();
    let mut request = Vec::new();
    loop {
      assert!(request.len() < 2 * 1024 * 1024, "bounded fault-injection request");
      let mut bytes = [0; 8192];
      let read = downstream.read(&mut bytes).await.unwrap();
      assert_ne!(read, 0);
      request.extend_from_slice(&bytes[..read]);
      if let Some(end) = request.windows(4).position(|part| part == b"\r\n\r\n") {
        let header = std::str::from_utf8(&request[..end]).unwrap();
        let length: usize = header
          .lines()
          .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            name
              .eq_ignore_ascii_case("content-length")
              .then(|| value.trim().parse().unwrap())
          })
          .unwrap();
        if request.len() == end + 4 + length {
          break;
        }
      }
    }
    let mut server = tokio::net::TcpStream::connect(upstream).await.unwrap();
    server.write_all(&request).await.unwrap();
    let mut response = Vec::new();
    server.take(2 * 1024 * 1024).read_to_end(&mut response).await.unwrap();
    let status: u16 = std::str::from_utf8(&response[..response.iter().position(|byte| *byte == b'\r').unwrap()])
      .unwrap()
      .split_whitespace()
      .nth(1)
      .unwrap()
      .parse()
      .unwrap();
    assert!(
      (200..300).contains(&status),
      "the real operation must commit before its response is lost: {status}"
    );
    drop(downstream);
  });
  let request = |url: String| {
    let mut request = client
      .post(url)
      .header("idempotency-key", key)
      .json(&body)
      .timeout(Duration::from_secs(15));
    if let Some(etag) = etag {
      request = request.header("if-match", etag);
    }
    request
  };
  let response = request(format!("http://{proxy}{path}"))
    .header("connection", "close")
    .send()
    .await;
  timeout(Duration::from_secs(15), relay)
    .await
    .expect("lost-reply relay must be bounded")
    .unwrap();
  assert!(response.is_err(), "the client must actually lose the committed reply");
  let replay = request(format!("{origin}{path}")).send().await.unwrap();
  assert!(
    replay.status().is_success(),
    "exact replay must recover the committed operation: {}",
    replay.status()
  );
  replay.json().await.unwrap()
}

/// Starts the validation worker through the installed stand's config projection.
/// Both caches belong to this scenario and start without any image metadata.
pub(super) struct ColdWorkers {
  validation: Child,
  state: tempfile::TempDir,
  msb: PathBuf,
  image: String,
}

fn cold_worker_state_directory(backend_state: &Path) -> std::io::Result<tempfile::TempDir> {
  // The runner already places its state below a short temporary directory.
  // Reuse that parent, keeping the run ID out of the guest socket paths.
  let parent = backend_state
    .parent()
    .ok_or_else(|| std::io::Error::other("Microsandbox state root has no parent"))?;
  tempfile::Builder::new().prefix("ret-").tempdir_in(parent)
}

#[test]
fn cold_worker_socket_pair_fits_with_the_longest_hosted_runner_identity() {
  use std::os::unix::net::SocketAddr;

  let backend_state = tempfile::Builder::new()
    .prefix("ocm-18446744073709551615-9999")
    .tempdir_in("/tmp")
    .unwrap();
  let state = cold_worker_state_directory(backend_state.path()).unwrap();
  let state = state.path().canonicalize().unwrap();
  for worker in ["primary", "validation"] {
    // Microsandbox uses 12 digest bytes (24 hex characters) for the socket directory.
    let sockets = state
      .join(worker)
      .join("microsandbox/run/sandboxes")
      .join("0".repeat(24));
    // sockaddr_un also needs space for the terminating NUL.
    let socket = sockets.join("control.sock");
    assert!(SocketAddr::from_pathname(&socket).is_ok(), "{}", socket.display());
  }
}

impl ColdWorkers {
  /// Use the manifest derived from the archive by Microsandbox. A Docker
  /// export need not reproduce the digest of the original registry manifest.
  pub(super) async fn pin_imported_image(backend: &mut ReleaseBackend) {
    let ReleaseBackend::Microsandbox {
      executable,
      state_root,
      image,
      ..
    } = backend
    else {
      panic!("retained guest recovery requires Microsandbox");
    };
    let inspected = Self::inspect(executable, state_root, &["image", "inspect", image, "--format", "json"]).await;
    let digest = string(&inspected, "digest");
    let (repository, _) = image.rsplit_once('@').expect("release image must already be pinned");
    *image = format!("{repository}@{digest}");
  }

  pub(super) fn retain_archives(backend: &ReleaseBackend, primary_config: &Path) -> tempfile::TempDir {
    let ReleaseBackend::Microsandbox { state_root, image, .. } = backend else {
      panic!("retained guest recovery requires Microsandbox");
    };
    // Keep archives out of the evidence upload. The fixture owns both copies.
    let storage = tempfile::Builder::new()
      .prefix("retained-")
      .tempdir_in(state_root)
      .unwrap();
    let roots = [
      storage.path().join("delivery-guest"),
      storage.path().join("triage-guest"),
    ];
    let (repository, digest) = image.rsplit_once("@sha256:").unwrap();
    let retained = roots[0].join("a".repeat(64));
    let unused = roots[1].join("b".repeat(64));
    for path in [&retained, &unused] {
      fs::create_dir_all(path).unwrap();
      set_mode(path, 0o700);
    }
    let archive_layout: Value = serde_json::from_str(include_str!(
      "../../../../../deployment/local-stand/retained-image-layout.json"
    ))
    .unwrap();
    let archive = string(&archive_layout, "archive");
    let receipt = string(&archive_layout, "receipt");
    let original = required_path("OCTACITY_CONTRACT_MICROSANDBOX_IMAGE_ARCHIVE", true);
    let archived = retained.join(&archive);
    fs::copy(original, &archived).unwrap();
    set_mode(&archived, 0o600);
    private_file(&retained, &receipt, &json!({"reference":image}).to_string());
    let other_image = format!("{repository}-unused@sha256:{digest}");
    private_file(&unused, &receipt, &json!({"reference":other_image}).to_string());
    private_file(&unused, &archive, "An unrelated archive must stay unopened");

    let mut config: toml::Table = toml::from_str(&fs::read_to_string(primary_config).unwrap()).unwrap();
    config.insert("require_cached_images".into(), toml::Value::Boolean(true));
    config
      .get_mut("virtualization_providers")
      .unwrap()
      .as_array_mut()
      .unwrap()[0]
      .as_table_mut()
      .unwrap()
      .insert(
        "retained_image_archives".into(),
        toml::Value::try_from(&roots[..]).unwrap(),
      );
    fs::write(primary_config, toml::to_string(&config).unwrap()).unwrap();
    storage
  }

  pub(super) async fn prepare(
    backend: &ReleaseBackend,
    primary_config: &Path,
    root: &Path,
    agent_binary: &Path,
    enrollment: &str,
  ) -> Self {
    let ReleaseBackend::Microsandbox {
      executable,
      state_root,
      image,
      ..
    } = backend
    else {
      panic!("retained guest recovery requires Microsandbox");
    };
    let state = cold_worker_state_directory(state_root).unwrap();
    let primary_state = state.path().join("primary");
    let validation_state = state.path().join("validation");
    fs::create_dir(&primary_state).unwrap();
    set_mode(&primary_state, 0o700);

    let mut config: toml::Table = toml::from_str(&fs::read_to_string(primary_config).unwrap()).unwrap();
    config.insert(
      "state_root".into(),
      toml::Value::String(primary_state.to_str().unwrap().to_owned()),
    );
    fs::write(primary_config, toml::to_string(&config).unwrap()).unwrap();

    let script = r#"
from pathlib import Path
import sys
import tomllib
from unittest.mock import patch
sys.path.insert(0, sys.argv[1])
import configure_local_stand_agent
import factory_delivery_worker
root, primary, state = map(Path, sys.argv[2:])
with patch.object(configure_local_stand_agent, "microsandbox_state_root", return_value=state):
    print(factory_delivery_worker.configuration(root, tomllib.loads(primary.read_text(encoding="utf-8"))))
"#;
    let tools = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tools");
    let output = Command::new("python3")
      .args(["-c", script])
      .arg(tools)
      .arg(root)
      .arg(primary_config)
      .arg(&validation_state)
      .output()
      .await
      .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let validation_config = PathBuf::from(String::from_utf8(output.stdout).unwrap().trim());
    let directory = validation_config.parent().unwrap();
    private_file(directory, "credential", enrollment);
    for home in [&primary_state, &validation_state] {
      assert_eq!(Self::images(executable, home).await, json!([]));
    }
    let validation = agent::spawn_agent(
      agent_binary,
      &validation_config,
      &directory.join("stdout.log"),
      &directory.join("stderr.log"),
    );
    Self {
      validation,
      state,
      msb: executable.clone(),
      image: image.clone(),
    }
  }

  pub(super) async fn wait_for_registration(
    &self,
    client: &Client,
    origin: &str,
    primary_pool: &str,
    validation_pool: &str,
    not_before: u64,
  ) {
    timeout(Duration::from_secs(30), async {
      loop {
        let agents = get_json(client, format!("{origin}/api/v1/agents?limit=100")).await;
        let rows = agents["items"].as_array().unwrap();
        if [
          ("manual-worker", primary_pool),
          ("local-stand-delivery-validation", validation_pool),
        ]
        .into_iter()
        .all(|(name, pool)| {
          rows.iter().any(|agent| {
            agent["name"] == name
              && agent["status"] == "online"
              && agent["pool_id"] == pool
              && agent["last_seen_at_unix_ms"]
                .as_u64()
                .is_some_and(|seen| seen >= not_before)
          })
        }) {
          return;
        }
        sleep(Duration::from_millis(100)).await;
      }
    })
    .await
    .expect("both workers must register before the saved Run is resumed");
    for worker in ["primary", "validation"] {
      assert_eq!(
        Self::images(&self.msb, &self.state.path().join(worker)).await,
        json!([])
      );
    }
  }

  pub(super) async fn check_and_stop(&mut self) {
    assert!(
      self.validation.try_wait().unwrap().is_none(),
      "validation worker exited"
    );
    self.validation.kill().await.unwrap();
    self.validation.wait().await.unwrap();
    for worker in ["primary", "validation"] {
      let state = self.state.path().join(worker);
      let images = Self::images(&self.msb, &state).await;
      assert_eq!(images.as_array().unwrap().len(), 1, "{worker} cache: {images}");
      let image = Self::inspect(
        &self.msb,
        &state,
        &["image", "inspect", &self.image, "--format", "json"],
      )
      .await;
      assert_eq!(image["digest"], self.image.rsplit_once('@').unwrap().1);
    }
  }

  async fn images(msb: &Path, state: &Path) -> Value {
    Self::inspect(msb, state, &["image", "list", "--format", "json"]).await
  }

  async fn inspect(msb: &Path, state: &Path, args: &[&str]) -> Value {
    let home = state.join("microsandbox");
    let output = timeout(
      Duration::from_secs(10),
      Command::new(msb)
        .args(args)
        .env("MSB_HOME", &home)
        .env("MSB_CONFIG_PATH", home.join("config.json"))
        .kill_on_drop(true)
        .output(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    serde_json::from_slice(&output.stdout).unwrap()
  }
}
