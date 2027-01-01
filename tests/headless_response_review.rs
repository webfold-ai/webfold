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

// Regression for #224. The static fetch is the negative control on identical
// response bytes: changing render_once back to that path must fail the marker
// assertions. The third response is a real same-origin script subrequest.
#[cfg(feature = "view")]
#[tokio::test]
async fn native_headless_returns_script_mutated_dom_not_initial_shell() {
    let html = br#"<!doctype html><html><head><title>Native fixture</title></head>
        <body><main><h1 id="status">INITIAL_SHELL_ONLY</h1><p id="later">Waiting</p></main>
        <script>
        document.getElementById("status").textContent = "INLINE_RENDERED_MARKER";
        setTimeout(function() {
            fetch("/data").then(function(r) { return r.text(); }).then(function(text) {
                document.getElementById("later").textContent = text;
            });
        }, 50);
        </script></body></html>"#;
    let (url, requests, server, _policy) =
        fixture(vec![html, html, b"ASYNC_FETCH_RENDERED_MARKER"]).await;
    let mut fetch_only = webfold::headless::Browser::config().stealth(false).build();
    let id = fetch_only.new_page();
    let shell = fetch_only
        .page_mut(id)
        .unwrap()
        .goto_async(&url)
        .await
        .unwrap();
    assert!(shell.contains("INITIAL_SHELL_ONLY"));
    assert!(!shell.contains("INLINE_RENDERED_MARKER"));
    assert!(!shell.contains("ASYNC_FETCH_RENDERED_MARKER"));

    let page = webfold::cdp::render_once(&url, false, None, 1000, 10_000)
        .await
        .unwrap();
    assert_eq!(page.status, 200);
    assert_eq!(page.final_url, url);
    assert!(
        page.markdown.contains("INLINE_RENDERED_MARKER"),
        "{}",
        page.markdown
    );
    assert!(
        page.markdown.contains("ASYNC_FETCH_RENDERED_MARKER"),
        "{}",
        page.markdown
    );
    assert!(
        !page.markdown.contains("INITIAL_SHELL_ONLY"),
        "{}",
        page.markdown
    );
    tokio::time::timeout(std::time::Duration::from_secs(2), server)
        .await
        .unwrap()
        .unwrap();
    let requests = requests.lock().unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests[2].starts_with("GET /data "));
}

#[cfg(feature = "view")]
#[tokio::test]
async fn native_headless_refuses_unimplemented_proxy_and_invalid_window() {
    let blocked = webfold::cdp::render_once(
        "http://127.0.0.1:1",
        false,
        Some("http://127.0.0.1:2"),
        0,
        1000,
    )
    .await;
    assert!(matches!(blocked, Err(ref message) if message.contains("refusing direct navigation")));
    let invalid = webfold::cdp::render_once("file:///etc/hosts", false, None, 0, 1000).await;
    assert!(matches!(invalid, Err(ref message) if message.contains("HTTP(S)")));
    let invalid = webfold::cdp::render_once("https://example.com", false, None, 1000, 1000).await;
    assert!(matches!(invalid, Err(ref message) if message.contains("observation window")));
}

#[cfg(feature = "view")]
#[tokio::test]
async fn live_page_reuses_script_state_for_click_scrape_and_accessibility() {
    let (url, requests, server, _policy) = fixture(vec![br#"<!doctype html><html><head><title>Interaction</title><style>body{margin:0}button{width:180px;height:80px}</style></head><body><button id="go">Press</button><p id="out">SHELL</p><script>document.getElementById("out").textContent="READY";document.getElementById("go").addEventListener("click",function(){document.getElementById("out").textContent="CLICKED";});</script></body></html>"#]).await;
    tokio::time::timeout(std::time::Duration::from_secs(20), async {
        let mut page = webfold::cdp::LivePage::open(&url, false).await.unwrap();
        let before = page.observe(350).await.unwrap();
        assert!(before.markdown.contains("READY"), "{}", before.markdown);
        page.click(40, 25).await.unwrap();
        let after = page.observe(350).await.unwrap();
        assert!(after.markdown.contains("CLICKED"), "{}", after.markdown);
        let audit = page.accessibility().await.unwrap();
        assert!(audit["rules"].as_u64().unwrap() > 0);
        assert!(page.observe(0).await.unwrap().markdown.contains("CLICKED"));
    }).await.unwrap();
    server.await.unwrap();
    assert_eq!(requests.lock().unwrap().len(), 1);
}
