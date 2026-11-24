use super::*;
use crate::fetch::FetchResponse;
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// One served path.
struct Route {
    body: String,
    /// Number of leading requests to answer with a bare close (a
    /// transport failure the client observes, not an HTTP status).
    fail_first: usize,
}

struct Hits {
    /// Requests actually received, per path.
    served: HashMap<String, usize>,
    routes: HashMap<String, Route>,
}

/// A deterministic HTTP/1.1 server on a real `TcpListener` bound to
/// 127.0.0.1:0, plus the request ledger the tests assert on.
struct Fixture {
    base: String,
    hits: Arc<Mutex<Hits>>,
    shutdown: Arc<AtomicBool>,
}

impl Fixture {
    fn start(routes: Vec<(&str, String, usize)>) -> Fixture {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind 127.0.0.1:0");
        let addr = listener.local_addr().expect("local_addr");
        let hits = Arc::new(Mutex::new(Hits {
            served: HashMap::new(),
            routes: routes
                .into_iter()
                .map(|(p, body, fail_first)| (p.to_string(), Route { body, fail_first }))
                .collect(),
        }));
        let shutdown = Arc::new(AtomicBool::new(false));
        listener.set_nonblocking(true).expect("nonblocking");

        let thread_hits = hits.clone();
        let thread_shutdown = shutdown.clone();
        std::thread::spawn(move || {
            while !thread_shutdown.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let hits = thread_hits.clone();
                        std::thread::spawn(move || serve_one(stream, hits));
                    }
                    Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        std::thread::sleep(std::time::Duration::from_millis(1));
                    }
                    Err(_) => break,
                }
            }
        });

        Fixture {
            base: format!("http://{addr}"),
            hits,
            shutdown,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    /// Requests the server actually received, as sorted `(path, count)`.
    fn requested(&self) -> Vec<(String, usize)> {
        let mut v: Vec<(String, usize)> = self
            .hits
            .lock()
            .unwrap()
            .served
            .iter()
            .map(|(p, n)| (p.clone(), *n))
            .collect();
        v.sort();
        v
    }

    fn body_len(&self, path: &str) -> u64 {
        self.hits.lock().unwrap().routes[path].body.len() as u64
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::SeqCst);
    }
}

/// Read one request, count it, then either close without a response or
/// write the route's body.
fn serve_one(mut stream: TcpStream, hits: Arc<Mutex<Hits>>) {
    let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(10)));
    let mut buf = [0u8; 4096];
    let mut req = Vec::new();
    while !req.windows(4).any(|w| w == b"\r\n\r\n") {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => return,
            Ok(n) => req.extend_from_slice(&buf[..n]),
        }
    }
    let request_line = String::from_utf8_lossy(&req);
    let path = request_line
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .unwrap_or("/")
        .to_string();
    let path = path.split(['?', '#']).next().unwrap_or("/").to_string();

    let mut hits = hits.lock().unwrap();
    *hits.served.entry(path.clone()).or_insert(0) += 1;
    let route = hits.routes.get_mut(&path);
    let Some(route) = route else {
        let body = b"<html><body><main><h1>404</h1></main></body></html>";
        let _ = stream.write_all(
            format!(
                "HTTP/1.1 404 Not Found\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .as_bytes(),
        );
        let _ = stream.write_all(body);
        return;
    };
    if route.fail_first > 0 {
        // Bare close: a transport failure, not a status code.
        route.fail_first -= 1;
        return;
    }
    let body = route.body.clone();
    drop(hits);
    let _ = stream.write_all(
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        )
        .as_bytes(),
    );
    let _ = stream.write_all(body.as_bytes());
    let _ = stream.flush();
}

/// The crawl entry point's own `FetchBackend` seam, talking real HTTP/1.1
/// over a real socket to the fixture. Failures are read from the wire: an
/// empty read is the bare close the server sent.
struct LoopbackBackend {
    #[expect(
        dead_code,
        reason = "test helper with no caller: see docs/DISCONNECTED-CODE.md"
    )]
    origin: String,
}

impl FetchBackend for LoopbackBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        _options: &'a FetchOptions,
    ) -> Pin<Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>> {
        let target = url.to_string();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || http_get(&target))
                .await
                .map_err(|e| format!("blocking task: {e}"))?
        })
    }
}

fn http_get(url: &str) -> Result<FetchResponse, String> {
    let rest = url
        .strip_prefix("http://")
        .ok_or_else(|| format!("fixture backend speaks http only: {url:?}"))?;
    let (authority, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/"),
    };
    let mut stream =
        TcpStream::connect(authority).map_err(|e| format!("connect {authority}: {e}"))?;
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(10)))
        .map_err(|e| format!("read timeout: {e}"))?;
    stream
        .write_all(
            format!(
                "GET {path} HTTP/1.1\r\nHost: {authority}\r\nConnection: close\r\nUser-Agent: webfold-loopback-fixture\r\n\r\n"
            )
            .as_bytes(),
        )
        .map_err(|e| format!("write {path}: {e}"))?;
    let mut raw = Vec::new();
    stream
        .read_to_end(&mut raw)
        .map_err(|e| format!("read {path}: {e}"))?;
    if raw.is_empty() {
        return Err(format!("upstream closed {path} without a response"));
    }
    let text = String::from_utf8_lossy(&raw).into_owned();
    let split = text
        .find("\r\n\r\n")
        .ok_or_else(|| format!("truncated response for {path}"))?;
    let (head, body) = text.split_at(split + 4);
    let status = head
        .lines()
        .next()
        .and_then(|l| l.split_whitespace().nth(1))
        .ok_or_else(|| format!("no status line for {path}"))?
        .parse::<u16>()
        .map_err(|e| format!("bad status for {path}: {e}"))?;
    Ok(FetchResponse {
        status,
        headers: vec![("content-type".to_string(), "text/html".to_string())],
        body: body.as_bytes().to_vec(),
    })
}

/// Deterministic page: one `<h1>` plus one paragraph per outlink, all
/// inside `<main>` so the extractor keeps them.
fn page(title: &str, outlinks: &[&str]) -> String {
    let mut s = format!("<html><body><main><h1>{title}</h1>");
    for l in outlinks {
        s.push_str(&format!("<p><a href=\"{l}\">link {l}</a></p>"));
    }
    s.push_str("</main></body></html>");
    s
}

fn config(max_pages: usize, max_depth: usize, max_retries: usize) -> CrawlConfig {
    CrawlConfig {
        max_pages,
        max_depth,
        rate_limit_ms: 0,
        max_retries,
        same_origin_only: true,
        on_progress: None,
    }
}

/// Run the entry point to completion and return the final counts.
async fn run(
    fixture: &Fixture,
    seed_path: &str,
    max_depth: usize,
    max_retries: usize,
) -> CrawlMetrics {
    run_collecting(fixture, seed_path, max_depth, max_retries)
        .await
        .1
}

/// Run the entry point to completion, returning every event it emitted in
/// stream order together with the final counts. The event stream, not the
/// counts, is what an event-consuming client sees, so an assertion about an
/// event has to read it here.
async fn run_collecting(
    fixture: &Fixture,
    seed_path: &str,
    max_depth: usize,
    max_retries: usize,
) -> (Vec<CrawlEvent>, CrawlMetrics) {
    let backend = LoopbackBackend {
        origin: fixture.base.clone(),
    };
    let (mut rx, handle) = crawl_streaming(
        backend,
        &fixture.url(seed_path),
        config(50, max_depth, max_retries),
    )
    .await;
    let mut events = Vec::new();
    while let Some(e) = rx.recv().await {
        events.push(e);
    }
    (events, metrics_snapshot(&handle))
}

/// Every `Retried` event in the stream, as `(url, status)`.
fn retried_events(events: &[CrawlEvent]) -> Vec<(String, u16)> {
    events
        .iter()
        .filter_map(|e| match e {
            CrawlEvent::Retried { url, status } => Some((url.clone(), *status)),
            _ => None,
        })
        .collect()
}

// ── clause 1: max_depth ────────────────────────────────────────────

/// `/` links to `/a` and `/b` (depth 1); `/a` links to `/a1` and `/a2`
/// (depth 2); `/a1` links to `/a1x` (depth 3).
fn depth_graph() -> Vec<(&'static str, String, usize)> {
    vec![
        ("/", page("root", &["/a", "/b"]), 0),
        ("/a", page("a", &["/a1", "/a2"]), 0),
        ("/b", page("b", &[]), 0),
        ("/a1", page("a1", &["/a1x"]), 0),
        ("/a2", page("a2", &[]), 0),
        ("/a1x", page("a1x", &[]), 0),
    ]
}

#[tokio::test]
async fn max_depth_1_never_requests_links_past_the_limit() {
    let fixture = Fixture::start(depth_graph());
    run(&fixture, "/", 1, 0).await;

    // Server-side: the three in-limit pages and nothing else.
    assert_eq!(
        fixture.requested(),
        vec![
            ("/".to_string(), 1),
            ("/a".to_string(), 1),
            ("/b".to_string(), 1),
        ],
        "max_depth = 1 must fetch the seed and its depth-1 links only"
    );
}

#[tokio::test]
async fn max_depth_2_reaches_the_second_level_but_not_the_third() {
    let fixture = Fixture::start(depth_graph());
    run(&fixture, "/", 2, 0).await;

    assert_eq!(
        fixture.requested(),
        vec![
            ("/".to_string(), 1),
            ("/a".to_string(), 1),
            ("/a1".to_string(), 1),
            ("/a2".to_string(), 1),
            ("/b".to_string(), 1),
        ],
        "max_depth = 2 must reach depth 2 and stop before depth 3"
    );
    // `/a1x` is one link past the limit: discovered nowhere, fetched never.
}

#[tokio::test]
async fn max_depth_0_fetches_the_seed_only() {
    let fixture = Fixture::start(depth_graph());
    run(&fixture, "/", 0, 0).await;

    assert_eq!(fixture.requested(), vec![("/".to_string(), 1)]);
}

// ── clause 2: max_retries ──────────────────────────────────────────

/// One seed page whose upstream fails every request.
fn always_failing() -> Vec<(&'static str, String, usize)> {
    vec![("/", page("flaky", &[]), usize::MAX)]
}

#[tokio::test]
async fn retries_stop_at_max_retries() {
    let fixture = Fixture::start(always_failing());
    run(&fixture, "/", 1, 3).await;

    assert_eq!(
        fixture.requested(),
        vec![("/".to_string(), 4)],
        "max_retries = 3 must mean 1 attempt + 3 retries"
    );
}

#[tokio::test]
async fn max_retries_0_schedules_no_retry() {
    let fixture = Fixture::start(always_failing());
    run(&fixture, "/", 1, 0).await;

    assert_eq!(fixture.requested(), vec![("/".to_string(), 1)]);
}

#[tokio::test]
async fn max_retries_1_schedules_exactly_one_retry() {
    let fixture = Fixture::start(always_failing());
    run(&fixture, "/", 1, 1).await;

    assert_eq!(fixture.requested(), vec![("/".to_string(), 2)]);
}

#[tokio::test]
async fn target_failing_twice_then_succeeding_is_fetched_on_the_third_attempt() {
    let fixture = Fixture::start(vec![("/", page("root", &[]), 2)]);
    run(&fixture, "/", 1, 3).await;

    assert_eq!(fixture.requested(), vec![("/".to_string(), 3)]);
}

// ── the Retried event ───────────────────────────────────────────────

#[tokio::test]
async fn a_retry_that_succeeds_emits_exactly_one_retried_event() {
    // The seed fails once, then the retry succeeds: one attempt, one retry,
    // one successful fetch of one URL.
    let fixture = Fixture::start(vec![("/", page("root", &[]), 1)]);
    let (events, m) = run_collecting(&fixture, "/", 1, 1).await;

    assert_eq!(
        fixture.requested(),
        vec![("/".to_string(), 2)],
        "one attempt plus one retry"
    );
    assert_eq!(
        retried_events(&events),
        vec![(fixture.url("/"), 200)],
        "one Retried event, naming the URL and the retried response's status: {events:?}"
    );
    // The retry is also the page: it is announced as Fetched too, so a consumer
    // counting `Fetched` (src/mcp.rs does) keeps counting the recovered page.
    let fetched: Vec<&String> = events
        .iter()
        .filter_map(|e| match e {
            CrawlEvent::Fetched { url, .. } => Some(url),
            _ => None,
        })
        .collect();
    assert_eq!(
        fetched,
        vec![&fixture.url("/")],
        "the retried page is announced as Fetched exactly once: {events:?}"
    );
    let failed: Vec<(&String, &usize)> = events
        .iter()
        .filter_map(|e| match e {
            CrawlEvent::Failed {
                url, retries_left, ..
            } => Some((url, retries_left)),
            _ => None,
        })
        .collect();
    assert_eq!(
        failed,
        vec![(&fixture.url("/"), &0usize)],
        "one Failed event, reporting the post-decrement budget: {events:?}"
    );

    assert_eq!(m.retries, 1, "the single retry issued");
    assert_eq!(m.pages_fetched, 1, "the retry's success is one fetch");
    assert_eq!(m.pages_failed, 1, "the first attempt failed once");
    assert_eq!(
        retried_events(&events).len(),
        m.retries,
        "one Retried event per retry issued: {events:?}"
    );
}

#[tokio::test]
async fn a_url_that_fails_twice_emits_one_retried_event_for_the_successful_retry() {
    let fixture = Fixture::start(vec![("/", page("root", &[]), 2)]);
    let (events, m) = run_collecting(&fixture, "/", 1, 3).await;

    assert_eq!(
        fixture.requested(),
        vec![("/".to_string(), 3)],
        "two attempts and one retry"
    );
    // The two failures are announced as Failed; only the retry that succeeded is
    // a Retried event, so two retries issued and one Retried event is the
    // faithful count, not a missing event.
    assert_eq!(
        retried_events(&events),
        vec![(fixture.url("/"), 200)],
        "only the successful retry is announced: {events:?}"
    );
    assert_eq!(
        events
            .iter()
            .filter(|e| matches!(e, CrawlEvent::Failed { .. }))
            .count(),
        2,
        "both failures announced: {events:?}"
    );
    assert_eq!(m.retries, 2, "two retry attempts issued");
    assert_eq!(m.pages_fetched, 1);
    assert_eq!(m.pages_failed, 2);
}

#[tokio::test]
async fn a_crawl_with_no_failure_emits_no_retried_event() {
    let fixture = Fixture::start(vec![
        ("/", page("root", &["/a"]), 0),
        ("/a", page("a", &[]), 0),
    ]);
    let (events, m) = run_collecting(&fixture, "/", 1, 3).await;

    assert_eq!(
        fixture.requested(),
        vec![("/".to_string(), 1), ("/a".to_string(), 1)]
    );
    assert!(
        retried_events(&events).is_empty(),
        "nothing failed, so no retry was scheduled and none is announced: {events:?}"
    );
    assert_eq!(m.retries, 0, "no retry issued");
    assert_eq!(m.pages_failed, 0);
    assert_eq!(m.pages_fetched, 2);
}

#[tokio::test]
async fn retries_that_all_fail_emit_no_retried_event() {
    let fixture = Fixture::start(always_failing());
    let (events, m) = run_collecting(&fixture, "/", 1, 2).await;

    assert_eq!(fixture.requested(), vec![("/".to_string(), 3)]);
    assert_eq!(m.retries, 2, "two retries issued");
    assert!(
        retried_events(&events).is_empty(),
        "a retry that fails is a Failed event, never a Retried one: {events:?}"
    );
}

// ── clause 3: metrics ──────────────────────────────────────────────

#[tokio::test]
async fn returned_metrics_carry_the_live_counts_of_a_known_run() {
    // `/` fails once then succeeds, and links to two pages that each
    // succeed: 1 failure, 1 retry, 3 successful fetches, 4 requests.
    let fixture = Fixture::start(vec![
        ("/", page("root", &["/a", "/b"]), 1),
        ("/a", page("a", &[]), 0),
        ("/b", page("b", &[]), 0),
    ]);
    let m = run(&fixture, "/", 1, 1).await;

    assert_eq!(
        fixture.requested(),
        vec![
            ("/".to_string(), 2),
            ("/a".to_string(), 1),
            ("/b".to_string(), 1)
        ]
    );
    assert!(
        m.end_time_ms.is_some(),
        "the returned counts are only final once the crawl finished: {m:?}"
    );
    assert_eq!(m.pages_fetched, 3, "three pages were fetched successfully");
    assert_eq!(m.pages_failed, 1, "the seed failed exactly once");
    assert_eq!(m.retries, 1, "the seed's single retry");
    assert_eq!(m.urls_discovered, 3, "seed plus two outlinks");
    assert_eq!(
        m.bytes_downloaded,
        fixture.body_len("/") + fixture.body_len("/a") + fixture.body_len("/b"),
        "every successful body was counted once"
    );
    assert!(
        m.start_time_ms > 0 && m.end_time_ms.unwrap() >= m.start_time_ms,
        "start and end must both be recorded: {m:?}"
    );
    let origin = fixture.base.clone();
    assert_eq!(
        m.domain_counts.get(&origin),
        Some(&4),
        "one entry per request issued to the origin: {m:?}"
    );
}

#[tokio::test]
async fn returned_metrics_are_not_the_default_value() {
    let fixture = Fixture::start(depth_graph());
    let m = run(&fixture, "/", 1, 0).await;

    assert_ne!(
        m,
        CrawlMetrics::default(),
        "the returned value must be the live metrics, not a default snapshot"
    );
}

// ── clause AU-MAP-1 W0: fragment links ──────────────────────────
//
// The first pilot defect: `#anchor` links must not be queued as
// distinct pages. A fragment is the same HTTP resource as the
// URL without it, so the seen-set dedup must collapse them.

/// `/` links to three different fragments of `/target`; they are
/// the same resource and must produce one request, not three.
fn fragment_graph() -> Vec<(&'static str, String, usize)> {
    vec![
        (
            "/",
            page("root", &["/target#a", "/target#b", "/target#c"]),
            0,
        ),
        ("/target", page("target", &[]), 0),
    ]
}

#[tokio::test]
async fn fragment_links_collapse_onto_the_target_page() {
    // W0 negative control: before the fix this test fails —
    // the seen set kept the three fragment URLs as distinct,
    // so the fixture saw three requests to /target. With the
    // fix, `strip_fragment` collapses them and only one
    // request is issued.
    let fixture = Fixture::start(fragment_graph());
    run(&fixture, "/", 1, 0).await;

    assert_eq!(
        fixture.requested(),
        vec![("/".to_string(), 1), ("/target".to_string(), 1)],
        "three #anchor links must produce one /target request, not three"
    );
}

#[tokio::test]
async fn mixed_fragment_and_clean_links_share_the_target() {
    // Mix a fragment link and a clean link to the same path;
    // both must still collapse to a single request.
    let routes = vec![
        ("/", page("root", &["/target#x", "/target", "/target#y"]), 0),
        ("/target", page("target", &[]), 0),
    ];
    let fixture = Fixture::start(routes);
    run(&fixture, "/", 1, 0).await;

    assert_eq!(
        fixture.requested(),
        vec![("/".to_string(), 1), ("/target".to_string(), 1)],
        "a fragment link and a clean link to the same path share one request"
    );
}

// ── clause AU-MAP-1 W0: failure cause classification ───────────

#[test]
fn classify_error_tls_missing_intermediate() {
    let c = classify_error("tls: missing intermediate certificate");
    match &c {
        FailureCause::TlsHandshake(reason) => {
            assert_eq!(reason, "missing_intermediate");
        }
        other => panic!("expected TlsHandshake, got {other:?}"),
    }
    assert_eq!(c.reason_code(), "tls_handshake");
}

#[test]
fn classify_error_tls_old_protocol() {
    let c = classify_error("TLS handshake failure: unsupported protocol version");
    match c {
        FailureCause::TlsHandshake(reason) => {
            assert_eq!(reason, "old_protocol");
        }
        other => panic!("expected TlsHandshake, got {other:?}"),
    }
}

#[test]
fn classify_error_tls_sni() {
    let c = classify_error("handshake: SNI mismatch");
    match c {
        FailureCause::TlsHandshake(reason) => assert_eq!(reason, "sni"),
        other => panic!("expected TlsHandshake, got {other:?}"),
    }
}

#[test]
fn classify_error_plain_timeout() {
    let c = classify_error("upstream timed out after 20000 ms");
    assert!(matches!(c, FailureCause::Timeout));
    assert_eq!(c.reason_code(), "timeout");
}

#[test]
fn classify_status_400_and_403_get_their_own_variants() {
    assert!(matches!(
        classify_status(400, None),
        FailureCause::BadRequest
    ));
    assert!(matches!(
        classify_status(403, None),
        FailureCause::Forbidden
    ));
    assert_eq!(classify_status(400, None).reason_code(), "http_400");
    assert_eq!(classify_status(403, None).reason_code(), "http_403");
}

#[test]
fn classify_status_429_and_503_carry_retry_after() {
    match classify_status(429, Some(30)) {
        FailureCause::TooManyRequests(Some(secs)) => assert_eq!(secs, 30),
        other => panic!("expected TooManyRequests(30), got {other:?}"),
    }
    match classify_status(503, Some(60)) {
        FailureCause::ServiceUnavailable(Some(secs)) => assert_eq!(secs, 60),
        other => panic!("expected ServiceUnavailable(60), got {other:?}"),
    }
}

/// W0 negative-control: the pinned direct transport's refusal
/// of a custom UA must map to its own variant, not Unknown.
/// Removing the early branch (`if lower.contains("custom user-
/// agent is unsupported")`) flips this test to red.
#[test]
fn classify_error_custom_user_agent_unsupported_has_its_own_variant() {
    let c = classify_error(
        "custom User-Agent is unsupported by the pinned direct HTTP transport; \
         use the proxy path or omit it",
    );
    match &c {
        FailureCause::CustomUserAgentUnsupported => {}
        other => panic!(
            "expected CustomUserAgentUnsupported, got {other:?}; reason_code={}",
            c.reason_code()
        ),
    }
    assert_eq!(c.reason_code(), "custom_user_agent_unsupported");
}

/// W0 negative-control: net_policy's "no scheme" refusal must
/// map to its own variant. Removing the branch flips this test
/// to red.
#[test]
fn classify_error_no_scheme_has_its_own_variant() {
    // The exact format from src/fetch.rs:227 + :784 wrap:
    // `"refused " + parse_authority error`.
    let c = classify_error("refused destination URL has no scheme");
    match &c {
        FailureCause::NoScheme => {}
        other => panic!(
            "expected NoScheme, got {other:?}; reason_code={}",
            c.reason_code()
        ),
    }
    assert_eq!(c.reason_code(), "no_scheme");
}

/// W0 negative-control: net_policy's "destination scheme"
/// refusal must carry the offending scheme into the variant
/// so a per-scheme rung can act on it. Removing the branch
/// flips this test to red.
#[test]
fn classify_error_bad_scheme_carries_scheme() {
    let c = classify_error("refused destination scheme \"ftp\" is not http or https");
    match &c {
        FailureCause::BadScheme(s) => assert_eq!(s, "ftp"),
        other => panic!(
            "expected BadScheme(\"ftp\"), got {other:?}; reason_code={}",
            c.reason_code()
        ),
    }
    assert_eq!(c.reason_code(), "bad_scheme");
}

/// W0 negative-control: HTTP parse errors must map to Parse
/// (not TlsHandshake, not Unknown). Removing the parse branch
/// flips this test to red. The TLS subclassifier runs
/// AFTER parse, so a "parse: bad header name: tls" error
/// does NOT get shaded into TlsHandshake.
#[test]
fn classify_error_parse_has_its_own_variant() {
    let c = classify_error("parse: bad chunk size: cannot parse integer from empty string");
    match &c {
        FailureCause::Parse(_) => {}
        other => panic!(
            "expected Parse, got {other:?}; reason_code={}",
            c.reason_code()
        ),
    }
    assert_eq!(c.reason_code(), "parse_error");
    // Parse-and-then-TLS-substring must NOT shade into TLS.
    // The classifier runs parse BEFORE the TLS branch.
    let c2 = classify_error("parse: bad header name: portlet.expiration-cache tls");
    match &c2 {
        FailureCause::Parse(_) => {}
        FailureCause::TlsHandshake(_) => panic!(
            "parse error with 'tls' substring must NOT shade into TlsHandshake; got {:?}",
            c2
        ),
        other => panic!("expected Parse, got {other:?}"),
    }
}

#[test]
fn strip_fragment_handles_anchor_only_and_bare_hash() {
    assert_eq!(
        strip_fragment("https://example.com/a#b"),
        "https://example.com/a"
    );
    assert_eq!(
        strip_fragment("https://example.com/a"),
        "https://example.com/a"
    );
    assert_eq!(
        strip_fragment("https://example.com/a#b/c"),
        "https://example.com/a"
    );
    assert_eq!(
        strip_fragment("https://example.com/a?"),
        "https://example.com/a?"
    );
}

#[test]
fn path_of_strips_query_and_fragment() {
    assert_eq!(path_of("https://example.com/a/b?q=1#x"), "/a/b");
    assert_eq!(path_of("https://example.com/"), "/");
    assert_eq!(path_of("https://example.com"), "/");
}
