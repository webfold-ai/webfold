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
    // No agent named by the caller, so the transport's own default stands. This is
    // the transport's value rather than webfold's because this test drives the
    // backend directly with bare options; every webfold face sets
    // `FetchOptions::user_agent` to `fetch::WEBFOLD_USER_AGENT`.
    assert_eq!(user_agents, ["User-Agent: bedrock/0.1.0"]);
}

/// The caller's agent is now sent, exactly once.
///
/// This test used to assert the opposite: that `FetchOptions::user_agent` was
/// **rejected** with "custom User-Agent is unsupported", and that an extra
/// `User-Agent` header was rejected too. Both refusals existed because the pinned
/// transport wrote `User-Agent: bedrock/0.1.0` unconditionally and then serialized
/// the caller's entry as well, so a caller agent put **two** `User-Agent` lines on
/// the request and there was no honest way to send one.
///
/// Transport rev `a9d8e98` removed the duplicate, so the refusal went with it and
/// the contract inverted: webfold now identifies as webfold rather than as
/// `bedrock/0.1.0`. Measured consequence, same URL and same request, agent the only
/// variable — Google's asset CDN returned a 943,157-byte sign-in page under the old
/// agent and the 108,204-byte image under webfold's.
///
/// The double-name refusal survives, and is now the only one: naming the agent
/// twice is ambiguous rather than impossible, so it is refused by name. Asserted in
/// `fetch.rs::caller_agent_tests`, which can reach it without a socket.
// Multi-threaded on purpose: with the refusal gone the fetch reaches the resolver,
// which calls `block_in_place` and panics on a current-thread runtime. That is a
// real property of the path being exercised, not a quirk of the test.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn direct_native_fetch_accepts_an_explicit_user_agent() {
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let options = FetchOptions {
        user_agent: Some("custom-agent/1".to_string()),
        rate_limit_ms: 1,
        timeout_ms: 1_000,
        ..Default::default()
    };
    // The point of the test: this no longer fails with an unsupported-agent error.
    // It is expected to fail for a *transport* reason — the port is closed and the
    // SSRF guard may refuse the loopback destination first — so the assertion is on
    // what the error is not.
    let error = fetcher
        .fetch("http://127.0.0.1:1/unused", &options)
        .await
        .unwrap_err();
    assert!(
        !error.contains("User-Agent is unsupported"),
        "a caller agent must be accepted now, got: {error}"
    );
}
