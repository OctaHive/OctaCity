use super::NativeProfileReadiness;
use crate::runtime::FactoryRuntimeReadiness as _;
use octacity_artifact_s3::{S3ArtifactStore, S3ArtifactStoreConfig};
use std::{
  sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
  },
  time::Duration,
};
use tokio::io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader};

#[tokio::test]
async fn native_factory_readiness_requires_conditional_writes_independently_of_artifact_health() {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
  let objects = Arc::new(
    S3ArtifactStore::new(S3ArtifactStoreConfig {
      endpoint: format!("http://{}", listener.local_addr().unwrap()),
      region: "us-east-1".into(),
      bucket: "octacity-artifacts".into(),
      prefix: String::new(),
      access_key: zeroize::Zeroizing::new("test-access".into()),
      secret_key: zeroize::Zeroizing::new("test-secret".into()),
      force_path_style: true,
      operation_timeout: Duration::from_secs(2),
      capability_recheck_interval: Duration::from_secs(30),
    })
    .unwrap(),
  );
  let ordinary_probes = Arc::new(AtomicUsize::new(0));
  let seen = ordinary_probes.clone();
  let server = tokio::spawn(async move {
    loop {
      let (socket, _) = listener.accept().await.unwrap();
      let mut socket = BufReader::new(socket);
      let mut request = String::new();
      socket.read_line(&mut request).await.unwrap();
      let path = request
        .split_ascii_whitespace()
        .nth(1)
        .unwrap()
        .split('?')
        .next()
        .unwrap();
      if request.starts_with("PUT ") && path.ends_with("/source") {
        seen.fetch_add(1, Ordering::SeqCst);
      }
      let mut copy = false;
      let mut retirement = false;
      loop {
        let mut line = String::new();
        if socket.read_line(&mut line).await.unwrap() == 0 || line == "\r\n" {
          break;
        }
        let line = line.to_ascii_lowercase();
        copy |= line.starts_with("x-amz-copy-source:");
        retirement |= line.starts_with("x-amz-meta-octacity-retired-compiler-input:");
      }
      // The gateway supports the ordinary lifecycle but ignores If-None-Match.
      let body = if copy {
        "<CopyObjectResult><ETag>&quot;probe&quot;</ETag><LastModified>2026-09-18T00:00:00Z</LastModified></CopyObjectResult>"
      } else {
        ""
      };
      let etag = if retirement { "retired" } else { "probe" };
      let response = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/xml\r\ncontent-length: {}\r\netag: \"{etag}\"\r\nconnection: close\r\n\r\n{body}",
        body.len()
      );
      socket.get_mut().write_all(response.as_bytes()).await.unwrap();
    }
  });
  let pool = sqlx::postgres::PgPoolOptions::new()
    .connect_lazy("postgres://test@localhost/test")
    .unwrap();
  let readiness = NativeProfileReadiness {
    store: Arc::new(octacity_server_store_postgres::PostgresStore::new(pool)),
    objects: objects.clone(),
    projects: Vec::new(),
  };
  objects.health_check().await.unwrap();
  let available = readiness.available().await;
  let ordinary_health = objects.health_check().await;
  server.abort();
  assert!(
    !available,
    "Factory must refuse an endpoint that accepts conditional replacement"
  );
  assert!(
    ordinary_health.is_ok(),
    "ordinary artifact health must remain independent"
  );
  assert_eq!(
    ordinary_probes.load(Ordering::SeqCst),
    1,
    "compiler qualification failure must preserve ordinary qualification"
  );
}
