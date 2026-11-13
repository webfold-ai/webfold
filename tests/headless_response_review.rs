#![cfg(feature = "native")]

use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use webfold::fetch::hop_guard::{set_destination_policy, DestinationPolicy};

static POLICY_LOCK: Mutex<()> = Mutex::new(());

/// Serialises the tests that drive the real request path through the
/// PROCESS-WIDE destination policy, each leaving the strict default behind.
/// Complexity: O(1).
struct PolicyRun(#[allow(dead_code)] std::sync::MutexGuard<'static, ()>);

impl PolicyRun {
    /// A test run's operator authorising its own loopback fixture servers. The
    /// fixture listener binds `127.0.0.1`, and `hop_guard`'s default refuses the
    /// loopback destination class, so the tiered route reaches `NativeFetcher`
    /// only under this in-process authorisation. No request field, CLI flag or
    /// environment variable reaches it; production runs keep the default.
    fn fixtures() -> Self {
        let guard = POLICY_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_destination_policy(DestinationPolicy { loopback: true });
        Self(guard)
    }
}

impl Drop for PolicyRun {
    fn drop(&mut self) {
        set_destination_policy(DestinationPolicy::default());
    }
}

async fn fixture(
    responses: Vec<&'static [u8]>,
) -> (
    String,
    Arc<Mutex<Vec<String>>>,
    tokio::task::JoinHandle<()>,
    PolicyRun,
) {
    let policy = PolicyRun::fixtures();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/page", listener.local_addr().unwrap());
    let requests = Arc::new(Mutex::new(Vec::new()));
    let recorded = requests.clone();
    let task = tokio::spawn(async move {
        for body in responses {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while request.len() < 16_384 && !request.ends_with(b"\r\n\r\n") {
                if stream.read(&mut byte).await.unwrap_or(0) == 0 {
                    break;
                }
                request.push(byte[0]);
            }
            recorded
                .lock()
                .unwrap()
                .push(String::from_utf8_lossy(&request).into_owned());
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(response.as_bytes()).await.unwrap();
            stream.write_all(body).await.unwrap();
        }
    });
    (url, requests, task, policy)
}

fn user_agent_lines(request: &str) -> Vec<&str> {
    request
        .lines()
        .filter(|line| line.to_ascii_lowercase().starts_with("user-agent:"))
        .collect()
}

#[tokio::test]
async fn stealth_navigation_sends_one_chrome_user_agent_with_matching_client_hints() {
    let (url, requests, server, _policy) = fixture(vec![
        b"<html><body><main>native article text</main></body></html>",
    ])
    .await;
    let mut browser = webfold::headless::Browser::config().stealth(true).build();
    let page_id = browser.new_page();
    let page = browser.page_mut(page_id).unwrap();
    let markdown = page.goto_async(&url).await.unwrap().to_string();
    server.await.unwrap();

    assert!(markdown.contains("native article text"));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 1);
    // One agent line, the stealth profile's Chrome agent, and the client hints that go with it: a Chrome agent with no
    // `sec-ch-ua` (or the reverse) is itself a tell, and before the transport fix this said `bedrock/0.1.0` with none.
    let stealth = webfold::stealth::StealthConfig::new();
    let lines = user_agent_lines(&requests[0]);
    assert_eq!(lines.len(), 1, "{}", requests[0]);
    assert!(lines[0].contains("Chrome/"), "{lines:?}");
    let head = requests[0].to_ascii_lowercase();
    assert!(
        head.contains("sec-ch-ua:")
            && head.contains("sec-ch-ua-platform:")
            && head.contains("sec-fetch-mode: navigate"),
        "{head}"
    );
    let _ = stealth;
}

#[tokio::test]
async fn tiered_empty_response_reaches_headless_fallback_once() {
    let (url, requests, server, _policy) = fixture(vec![
        b"<html><body></body></html>",
        b"<html><body><main>Fallback recovered document content.</main></body></html>",
    ])
    .await;
    let webfold = webfold::Webfold::new(Arc::new(webfold::fetch::native::NativeFetcher::new()));
    let markdown = webfold.scrape_tiered_with_budget(&url, 3).await.unwrap();
    server.await.unwrap();

    assert!(markdown.contains("Fallback recovered document content."));
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    for request in requests.iter() {
        assert_eq!(
            user_agent_lines(request).len(),
            1,
            "exactly one agent line: {request}"
        );
        assert!(
            !request.contains("bedrock/"),
            "the transport's own agent never reaches the wire: {request}"
        );
    }
}

#[tokio::test]
async fn direct_headless_navigation_sends_the_custom_user_agent_once() {
    for (config, want) in [
        (
            webfold::headless::Browser::config().user_agent("custom-agent/1"),
            "custom-agent/1",
        ),
        (
            webfold::headless::Browser::config()
                .user_agent("custom-agent/2")
                .stealth(true),
            "custom-agent/2",
        ),
    ] {
        let (url, requests, server, _policy) = fixture(vec![
            b"<html><body><main>custom agent page</main></body></html>",
        ])
        .await;
        let mut browser = config.build();
        let page_id = browser.new_page();
        browser
            .page_mut(page_id)
            .unwrap()
            .goto_async(&url)
            .await
            .unwrap();
        server.await.unwrap();
        let requests = requests.lock().unwrap();
        assert_eq!(
            user_agent_lines(&requests[0]),
            [format!("User-Agent: {want}")],
            "{}",
            requests[0]
        );
    }
}
