#![cfg(feature = "native")]

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use webfold::fetch::{FetchBackend, FetchOptions};

struct FixturePolicy(webfold::fetch::hop_guard::DestinationPolicy);
impl FixturePolicy {
    fn new() -> Self {
        let previous = webfold::fetch::hop_guard::destination_policy();
        webfold::fetch::hop_guard::set_destination_policy(
            webfold::fetch::hop_guard::DestinationPolicy { loopback: true },
        );
        Self(previous)
    }
}
impl Drop for FixturePolicy {
    fn drop(&mut self) {
        webfold::fetch::hop_guard::set_destination_policy(self.0);
    }
}

#[tokio::test]
async fn direct_native_fetch_sends_one_transport_user_agent() {
    let _policy = FixturePolicy::new();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(String::new()));
    let recorded = seen.clone();
    let server = tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut byte = [0u8; 1];
        while request.len() < 16_384 && !request.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                break;
            }
            request.push(byte[0]);
        }
        *recorded.lock().unwrap() = String::from_utf8_lossy(&request).into_owned();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
            .await
            .unwrap();
    });

    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let response = fetcher
        .fetch(
            &url,
            &FetchOptions {
                timeout_ms: 5_000,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    server.await.unwrap();

    assert_eq!(response.status, 200);
    assert_eq!(response.body, b"ok");
    let request = seen.lock().unwrap();
    let user_agents: Vec<_> = request
        .lines()
        .filter(|line| line.to_ascii_lowercase().starts_with("user-agent:"))
        .collect();
    assert_eq!(user_agents, ["User-Agent: bedrock/0.1.0"]);
}

#[tokio::test]
async fn direct_native_fetch_rejects_explicit_user_agent() {
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let options = FetchOptions {
        user_agent: Some("custom-agent/1".to_string()),
        rate_limit_ms: 1,
        timeout_ms: 1_000,
        ..Default::default()
    };
    let error = fetcher
        .fetch("http://127.0.0.1:1/unused", &options)
        .await
        .unwrap_err();

    assert!(error.contains("custom User-Agent is unsupported"));

    let extra_header = FetchOptions {
        extra_headers: Some(vec![(
            "uSeR-aGeNt".to_string(),
            "custom-agent/2".to_string(),
        )]),
        rate_limit_ms: 1,
        timeout_ms: 1_000,
        ..Default::default()
    };
    let error = fetcher
        .fetch("http://127.0.0.1:1/unused", &extra_header)
        .await
        .unwrap_err();
    assert!(error.contains("extra User-Agent is unsupported"));
}
