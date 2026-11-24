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
    // One agent line, and it is ours: the stealth profile's Chrome agent (it agrees with the client hints sent beside
    // it) or webfold's own, never the transport's.
    let stealth = webfold::stealth::StealthConfig::new();
    let want = if stealth.is_enabled() {
        stealth.user_agent()
    } else {
        format!("webfold/{}", env!("CARGO_PKG_VERSION"))
    };
    assert_eq!(user_agents, [format!("User-Agent: {want}")]);
}

/// One request to a loopback server, returning the head it received.
async fn head_seen_by_server(options: FetchOptions) -> String {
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
    fetcher.fetch(&url, &options).await.unwrap();
    server.await.unwrap();
    let head = seen.lock().unwrap().clone();
    head
}

fn agent_lines(head: &str) -> Vec<&str> {
    head.lines()
        .filter(|l| l.to_ascii_lowercase().starts_with("user-agent:"))
        .collect()
}

#[tokio::test]
async fn direct_native_fetch_sends_the_callers_user_agent_exactly_once() {
    let head = head_seen_by_server(FetchOptions {
        user_agent: Some("custom-agent/1".to_string()),
        timeout_ms: 5_000,
        ..Default::default()
    })
    .await;
    assert_eq!(agent_lines(&head), ["User-Agent: custom-agent/1"], "{head}");
}

#[tokio::test]
async fn an_extra_user_agent_header_is_sent_once_and_is_not_doubled() {
    let head = head_seen_by_server(FetchOptions {
        extra_headers: Some(vec![(
            "uSeR-aGeNt".to_string(),
            "custom-agent/2".to_string(),
        )]),
        timeout_ms: 5_000,
        ..Default::default()
    })
    .await;
    assert_eq!(
        agent_lines(&head).len(),
        1,
        "exactly one User-Agent line: {head}"
    );
    assert!(agent_lines(&head)[0].ends_with("custom-agent/2"), "{head}");
}
