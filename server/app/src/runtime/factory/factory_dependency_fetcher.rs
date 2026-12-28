//! Operator-scoped HTTPS package transport with no ambient credentials or forwarding.

use std::{collections::BTreeSet, sync::Arc, time::Duration};

use octacity_server_application::{DependencyFetchError, FactoryDependencyFetcher, dependency_https_host};
use octacity_server_domain::NetworkHost;
use reqwest::{Client, ClientBuilder, Url};
use tokio_util::sync::CancellationToken;

pub(super) struct HttpsDependencyFetcher {
  client: Client,
  hosts: BTreeSet<NetworkHost>,
  cancellation: CancellationToken,
}

pub(in crate::runtime) fn install(
  hosts: &BTreeSet<NetworkHost>,
  cancellation: CancellationToken,
) -> Result<Option<Arc<dyn FactoryDependencyFetcher>>, crate::runtime::ServerRuntimeError> {
  if hosts.is_empty() {
    return Ok(None);
  }
  let client = client_builder()
    .build()
    .map_err(|_| crate::runtime::ServerRuntimeError::InvalidFactoryInstallation)?;
  Ok(Some(Arc::new(HttpsDependencyFetcher {
    client,
    hosts: hosts.clone(),
    cancellation,
  })))
}

fn client_builder() -> ClientBuilder {
  Client::builder()
    .https_only(true)
    .no_proxy()
    .no_gzip()
    .no_brotli()
    .no_zstd()
    .no_deflate()
    .redirect(reqwest::redirect::Policy::none())
    .retry(reqwest::retry::never())
}

#[async_trait::async_trait]
impl FactoryDependencyFetcher for HttpsDependencyFetcher {
  fn allows(&self, host: &NetworkHost) -> bool {
    self.hosts.contains(host)
  }

  async fn fetch(&self, url: &Url, size_bytes: usize, timeout: Duration) -> Result<Vec<u8>, DependencyFetchError> {
    if dependency_https_host(url).is_none_or(|host| !self.allows(&host)) {
      return Err(DependencyFetchError::Denied);
    }
    tokio::select! {
      biased;
      () = self.cancellation.cancelled() => Err(DependencyFetchError::Interrupted),
      result = tokio::time::timeout(timeout, self.download(url, size_bytes)) => {
        result.map_err(|_| DependencyFetchError::Timeout)?
      }
    }
  }
}

impl HttpsDependencyFetcher {
  async fn download(&self, url: &Url, size_bytes: usize) -> Result<Vec<u8>, DependencyFetchError> {
    let mut response = self.client.get(url.clone()).send().await.map_err(|error| {
      if error.is_timeout() {
        DependencyFetchError::Timeout
      } else {
        DependencyFetchError::Unavailable
      }
    })?;
    if response.status().is_redirection() {
      return Err(DependencyFetchError::Denied);
    }
    if response.status() != reqwest::StatusCode::OK {
      return Err(DependencyFetchError::Unavailable);
    }
    if response
      .content_length()
      .is_some_and(|length| length != size_bytes as u64)
    {
      return Err(DependencyFetchError::SizeMismatch);
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| DependencyFetchError::Interrupted)? {
      if chunk.len() > size_bytes.saturating_sub(bytes.len()) {
        return Err(DependencyFetchError::SizeMismatch);
      }
      bytes.extend_from_slice(&chunk);
    }
    if bytes.len() != size_bytes {
      return Err(DependencyFetchError::SizeMismatch);
    }
    Ok(bytes)
  }
}

#[cfg(test)]
mod tests {
  use super::*;
  use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
  };
  use tokio_rustls::{
    TlsAcceptor,
    rustls::{self, pki_types::PrivateKeyDer},
  };

  async fn endpoint(response: Option<&'static [u8]>) -> (HttpsDependencyFetcher, tokio::task::JoinHandle<()>) {
    let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = server.local_addr().unwrap();
    let rcgen::CertifiedKey { cert, signing_key } =
      rcgen::generate_simple_self_signed(vec!["packages.example".to_owned()]).unwrap();
    // Workspace builds enable both Rustls providers, so choose one for this listener.
    let tls = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
      .with_safe_default_protocol_versions()
      .unwrap()
      .with_no_client_auth()
      .with_single_cert(
        vec![cert.der().clone()],
        PrivateKeyDer::Pkcs8(signing_key.serialize_der().into()),
      )
      .unwrap();
    let client = client_builder()
      .resolve("packages.example", address)
      .add_root_certificate(reqwest::Certificate::from_der(cert.der()).unwrap())
      .build()
      .unwrap();
    let server = tokio::spawn(async move {
      let (socket, _) = server.accept().await.unwrap();
      let mut socket = TlsAcceptor::from(Arc::new(tls)).accept(socket).await.unwrap();
      let mut request = [0; 4096];
      let count = socket.read(&mut request).await.unwrap();
      assert!(request[..count].starts_with(b"GET /artifact HTTP/1.1"));
      if let Some(response) = response {
        socket.write_all(response).await.unwrap();
        socket.shutdown().await.unwrap();
      } else {
        std::future::pending::<()>().await;
      }
    });
    let fetcher = HttpsDependencyFetcher {
      client,
      hosts: BTreeSet::from([NetworkHost::new("packages.example").unwrap()]),
      cancellation: CancellationToken::new(),
    };
    (fetcher, server)
  }

  #[tokio::test]
  async fn https_fetch_does_not_follow_redirects_or_return_oversized_or_partial_bodies() {
    for (response, size, expected) in [
      (
        &b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\nlock"[..],
        4,
        Ok(b"lock".to_vec()),
      ),
      (
        &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n2\r\nlo\r\n2\r\nck\r\n0\r\n\r\n"[..],
        4,
        Ok(b"lock".to_vec()),
      ),
      (
        &b"HTTP/1.1 302 Found\r\nLocation: https://unapproved.example/secret\r\nContent-Length: 0\r\n\r\n"[..],
        4,
        Err(DependencyFetchError::Denied),
      ),
      (
        &b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n6\r\nlocked\r\n0\r\n\r\n"[..],
        4,
        Err(DependencyFetchError::SizeMismatch),
      ),
      (
        &b"HTTP/1.1 200 OK\r\nContent-Length: 6\r\nConnection: close\r\n\r\nlock"[..],
        6,
        Err(DependencyFetchError::Interrupted),
      ),
    ] {
      let (fetcher, server) = endpoint(Some(response)).await;
      let url = Url::parse("https://packages.example/artifact").unwrap();
      assert_eq!(fetcher.fetch(&url, size, Duration::from_secs(3)).await, expected);
      server.await.unwrap();
    }
  }

  #[tokio::test]
  async fn a_stalled_response_times_out_and_shutdown_interrupts_fetches() {
    let (fetcher, server) = endpoint(None).await;
    let url = Url::parse("https://packages.example/artifact").unwrap();
    assert_eq!(
      fetcher.fetch(&url, 4, Duration::from_millis(100)).await,
      Err(DependencyFetchError::Timeout)
    );
    fetcher.cancellation.cancel();
    assert_eq!(
      fetcher.fetch(&url, 4, Duration::from_secs(2)).await,
      Err(DependencyFetchError::Interrupted)
    );
    assert_eq!(
      fetcher
        .fetch(
          &Url::parse("https://unapproved.example/artifact").unwrap(),
          4,
          Duration::from_secs(2)
        )
        .await,
      Err(DependencyFetchError::Denied)
    );
    server.abort();
  }
}
