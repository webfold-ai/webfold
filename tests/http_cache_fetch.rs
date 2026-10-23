//! G8 evidence: the HTTP cache on the real fetch path.
//!
//! `with_http_cache` wraps the real `NativeFetcher` (the same per-hop guard, pinned
//! transport and sockets a production fetch opens) in a `CachingFetcher` over an
//! on-disk store. The origin is a loopback listener in this process. Loopback is
//! refused by default (the SSRF guard), so this test authorises its own fixture
//! server through the operator-only `set_destination_policy`, as
//! `tests/fetch_transport_review.rs` does. Production code never sets it.
//!
//! Covered: a stale entry revalidates with `If-None-Match` and a `304` with no body
//! yields the cached body; a fresh entry is served with no request reaching the
//! origin; and the warm-hit versus cold-fetch latency, printed for the record.

#![cfg(feature = "native")]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use webfold::fetch::{
    hop_guard::{set_destination_policy, DestinationPolicy},
    native::NativeFetcher,
    FetchBackend, FetchOptions,
};
use webfold::http_cache::with_http_cache;

static POLICY_LOCK: Mutex<()> = Mutex::new(());

/// Holds the process-wide loopback policy for one test and restores the strict default
/// on drop. The lock serialises the tests in this binary that depend on the policy.
struct PolicyRun(#[allow(dead_code)] MutexGuard<'static, ()>);

impl PolicyRun {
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

const BODY: &[u8] = b"<html><body>cached representation</body></html>";

/// One request as the origin saw it, and how many response-body bytes it wrote.
#[derive(Debug, Clone)]
struct Exchange {
    head: String,
    body_bytes_written: usize,
}

#[derive(Default)]
struct Log {
    exchanges: Vec<Exchange>,
}

/// What the origin answers to one request head: a full response head (status line and
/// headers, no blank line) and the body. A `304` carries an empty body.
struct Reply {
    head: String,
    body: Vec<u8>,
}

/// Answers one request, given its full head (request line included).
type Responder = Box<dyn Fn(&str) -> Reply + Send + Sync>;

/// A loopback origin answering each connection with `responder`. Each connection is
/// closed after its response, so the client sees end-of-body by EOF.
struct Origin {
    base: String,
    log: Arc<Mutex<Log>>,
}

impl Origin {
    fn start(responder: Responder) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind origin listener");
        let base = format!("http://{}", listener.local_addr().expect("origin addr"));
        let log = Arc::new(Mutex::new(Log::default()));
        let recorder = log.clone();
        std::thread::spawn(move || {
            for connection in listener.incoming() {
                let Ok(mut stream) = connection else { break };
                let mut head = Vec::new();
                let mut byte = [0u8; 1];
                while !head.ends_with(b"\r\n\r\n") && head.len() < 8192 {
                    match stream.read(&mut byte) {
                        Ok(0) | Err(_) => break,
                        Ok(_) => head.push(byte[0]),
                    }
                }
                let request = String::from_utf8_lossy(&head).into_owned();
                let reply = responder(&request);
                let mut wire = reply.head.into_bytes();
                wire.extend_from_slice(b"\r\n\r\n");
                let body_bytes_written = reply.body.len();
                wire.extend_from_slice(&reply.body);
                // Record before writing: the client may read the response and query
                // the log at once, so the exchange must already exist when it can.
                recorder.lock().unwrap().exchanges.push(Exchange {
                    head: request,
                    body_bytes_written,
                });
                let _ = stream.write_all(&wire);
                let _ = stream.flush();
            }
        });
        Self { base, log }
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    fn requests(&self) -> usize {
        self.log.lock().unwrap().exchanges.len()
    }

    fn exchange(&self, index: usize) -> Exchange {
        self.log.lock().unwrap().exchanges[index].clone()
    }
}

fn has_header(head: &str, name: &str, value: &str) -> bool {
    head.lines().any(|line| {
        line.split_once(':')
            .is_some_and(|(n, v)| n.trim().eq_ignore_ascii_case(name) && v.trim() == value)
    })
}

fn ok_with_validator_and_max_age(max_age: &str) -> Reply {
    Reply {
        head: format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nETag: \"v1\"\r\nCache-Control: {max_age}\r\nContent-Length: {}\r\nConnection: close",
            BODY.len()
        ),
        body: BODY.to_vec(),
    }
}

fn not_modified() -> Reply {
    Reply {
        head: "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nCache-Control: max-age=0\r\nConnection: close".to_string(),
        body: Vec::new(),
    }
}

/// A fresh cache directory unique to this test run.
fn cache_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "webfold-g8-{name}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn cached_backend(dir: &std::path::Path) -> Arc<dyn FetchBackend> {
    with_http_cache(
        Arc::new(NativeFetcher::new()),
        Some(dir.display().to_string()),
    )
}

/// A stale entry (`max-age=0`) with an `ETag` is revalidated. The origin sees
/// `If-None-Match`, answers `304` with no body, and the caller gets the cached body.
#[tokio::test]
async fn stale_entry_revalidates_and_a_304_serves_the_cached_body() {
    let _run = PolicyRun::fixtures();
    let origin = Origin::start(Box::new(|head| {
        if has_header(head, "If-None-Match", "\"v1\"") {
            not_modified()
        } else {
            ok_with_validator_and_max_age("max-age=0")
        }
    }));
    let dir = cache_dir("revalidate");
    let fetcher = cached_backend(&dir);
    let url = origin.url("/revalidate");

    let first = fetcher.fetch(&url, &FetchOptions::default()).await.unwrap();
    assert_eq!(first.status, 200);
    assert_eq!(first.body, BODY);

    let second = fetcher.fetch(&url, &FetchOptions::default()).await.unwrap();
    assert_eq!(origin.requests(), 2, "a stale entry must reach the origin");
    let conditional = origin.exchange(1);
    assert!(
        has_header(&conditional.head, "If-None-Match", "\"v1\""),
        "second request must carry If-None-Match: {}",
        conditional.head
    );
    assert_eq!(
        conditional.body_bytes_written, 0,
        "the 304 must write zero body bytes"
    );
    assert_eq!(second.status, 200);
    assert_eq!(second.body, BODY, "the caller gets the cached body");

    let _ = std::fs::remove_dir_all(dir);
}

/// A fresh entry (`max-age=600`) answers a second GET with no request reaching the origin.
#[tokio::test]
async fn fresh_entry_is_served_without_a_request_reaching_the_origin() {
    let _run = PolicyRun::fixtures();
    let origin = Origin::start(Box::new(|_| ok_with_validator_and_max_age("max-age=600")));
    let dir = cache_dir("fresh");
    let fetcher = cached_backend(&dir);
    let url = origin.url("/fresh");

    let first = fetcher.fetch(&url, &FetchOptions::default()).await.unwrap();
    assert_eq!(origin.requests(), 1);
    let second = fetcher.fetch(&url, &FetchOptions::default()).await.unwrap();
    assert_eq!(
        origin.requests(),
        1,
        "a fresh hit must not reach the origin"
    );
    assert_eq!(second.status, 200);
    assert_eq!(second.body, first.body);
    assert_eq!(second.body, BODY);

    let _ = std::fs::remove_dir_all(dir);
}

fn median(mut samples: Vec<Duration>) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

/// Warm-hit latency against cold-fetch latency, median of N runs each. Printed with
/// `--nocapture`; the numbers are recorded in the commit message, not asserted, because
/// wall-clock thresholds on a shared host are flaky. What is asserted is that every warm
/// run was answered from the cache.
#[tokio::test]
async fn warm_hit_latency_versus_cold_fetch() {
    const RUNS: usize = 25;
    let _run = PolicyRun::fixtures();
    let origin = Origin::start(Box::new(|_| ok_with_validator_and_max_age("max-age=600")));
    let dir = cache_dir("perf");
    let cached = cached_backend(&dir);
    let uncached: Arc<dyn FetchBackend> = Arc::new(NativeFetcher::new());
    let options = FetchOptions::default();

    // Cold: a direct origin fetch with no cache in the path, each run a new path.
    let mut cold_direct = Vec::with_capacity(RUNS);
    for run in 0..RUNS {
        let url = origin.url(&format!("/cold-direct/{run}"));
        let started = Instant::now();
        uncached.fetch(&url, &options).await.unwrap();
        cold_direct.push(started.elapsed());
    }

    // Cold through the cache: a miss goes to the origin and is stored.
    let mut cold_cached = Vec::with_capacity(RUNS);
    for run in 0..RUNS {
        let url = origin.url(&format!("/cold-cached/{run}"));
        let started = Instant::now();
        cached.fetch(&url, &options).await.unwrap();
        cold_cached.push(started.elapsed());
    }

    // Warm: the same URL, now fresh in the cache.
    let warm_url = origin.url("/warm");
    cached.fetch(&warm_url, &options).await.unwrap();
    let requests_before_warm = origin.requests();
    let mut warm = Vec::with_capacity(RUNS);
    for _ in 0..RUNS {
        let started = Instant::now();
        let response = cached.fetch(&warm_url, &options).await.unwrap();
        warm.push(started.elapsed());
        assert_eq!(response.body, BODY);
    }
    assert_eq!(
        origin.requests(),
        requests_before_warm,
        "every warm run must be answered from the cache"
    );

    println!(
        "G8 perf (loopback, N={RUNS} each, median): cold direct {:?}, cold through cache {:?}, warm hit {:?}",
        median(cold_direct),
        median(cold_cached),
        median(warm),
    );

    let _ = std::fs::remove_dir_all(dir);
}
