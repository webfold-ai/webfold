//! AU-MAP-1 W0 — 453-host pilot: webfold::streaming::crawl_cross_host against the
//! gov-inventory hosts list.
//!
//! What this is (and is not):
//! - It is a *real* cross-host parallel crawl over the 453 hosts in hosts.txt.
//! - It writes the per-host JSONL records, a per-host summary JSON, and a top-level
//!   metrics JSON, all into the worktree's build-output/ directory.
//! - It uses crate features native and bundled-fonts; runs on a real box; cargo-slot
//!   gates the build at 8000 MB free disk (we did NOT bypass it).
//! - It is NOT a pass over the whole public .au web; it is the W0 spec's pilot set,
//!   exactly the gov-inventory hosts the prior sequential pilot covered.
//!
//! Be polite: one in-flight per host, robots honoured, identifying UA, global cap 16.
//!
//! Output files (under build-output/pilot-w0/):
//!   pages.jsonl         - one record per fetch (success or failure)
//!   summary.json        - wall time, total requests, per-host max in-flight
//!   per_host.jsonl      - one record per host: requests, ok, ko, max_in_flight
//!
//! Usage:
//!   cargo run --example au_map1_w0_pilot --features native -- \
//!       --hosts build-output/hosts.txt --out build-output/pilot-w0 \
//!       [--max-pages-per-host 5] [--max-depth 1] [--global-concurrency 16] \
//!       [--user-agent "webfold/0.1 (+https://webfold.example/contact)"]
//!
//! Knobs default to the W0 brief: max-pages-per-host=5, max-depth=1, global=16,
//! the identifying UA above. crawl_delay_ms=0 (pure throughput gate); robots on.

use std::collections::{HashMap, HashSet};
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};
use webfold::streaming_crawl::streaming::{crawl_cross_host, CrawlEvent, CrossHostConfig};

/// Empty scheme marker for `host_of` when the URL has no usable http(s)
/// origin (mailto:, tel:, javascript:, entity:, feed://, protocol-relative
/// `//foo.com/bar`, or empty after strip). The per-host map omits this key
/// so these never become a "host bucket".
const NON_HTTP: &str = "<non-http>";

/// Host extracted from a URL — same shape `streaming::streaming::origin_of`
/// uses: `scheme://host[:port]`. We deliberately match the W0 driver's
/// lock keying (`origin_of`) so the counter measures the same concurrency
/// the lock serializes.
///
/// Returns `NON_HTTP` for URLs without a usable http(s) origin (mailto:, tel:,
/// javascript:, entity:, feed://, protocol-relative `//foo.com/...`, or
/// empty input). The per-host map omits `NON_HTTP` so junk hrefs do not
/// become a bucket and pollute the audit's per-host counts.
fn host_of(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return NON_HTTP.to_string();
    }
    // Protocol-relative: `//example.com/foo` (no scheme://).
    if let Some(rest) = trimmed.strip_prefix("//") {
        if rest.is_empty() || rest.starts_with('/') {
            return NON_HTTP.to_string();
        }
        // Take only the authority.
        let host_end = rest.find('/').unwrap_or(rest.len());
        let authority = &rest[..host_end];
        if authority.is_empty() || !authority.contains('.') {
            return NON_HTTP.to_string();
        }
        return format!("https://{authority}");
    }
    let scheme_end = match trimmed.find("://") {
        Some(i) => i + 3,
        None => return NON_HTTP.to_string(),
    };
    let rest = &trimmed[scheme_end..];
    if rest.is_empty() {
        return NON_HTTP.to_string();
    }
    let host_end = rest.find('/').unwrap_or(rest.len());
    let authority = &rest[..host_end];
    if authority.is_empty() {
        return NON_HTTP.to_string();
    }
    let scheme = &trimmed[..scheme_end - 3];
    // Only http(s) and (defensively) ftp(s) become host buckets.
    let lower_scheme = scheme.to_ascii_lowercase();
    if lower_scheme != "http"
        && lower_scheme != "https"
        && lower_scheme != "ws"
        && lower_scheme != "wss"
    {
        return NON_HTTP.to_string();
    }
    format!("{}://{}", &trimmed[..scheme_end - 3], authority)
}

/// Per-host counter set. The AtomicUsize per host increments on fetch entry and
/// decrements on fetch exit. The `max` field captures the high-water mark so the
/// audit can verify "never more than 1 in flight" against a global cap of N.
#[derive(Default)]
struct HostCounter {
    current: AtomicUsize,
    max: AtomicUsize,
    total: AtomicU64,
    ok: AtomicU64,
    ko: AtomicU64,
    bytes: AtomicU64,
}

impl HostCounter {
    fn entered(&self) -> usize {
        let cur = self.current.fetch_add(1, Ordering::SeqCst) + 1;
        // Bump max if cur > max (best-effort; a race here is bounded by n).
        let mut m = self.max.load(Ordering::SeqCst);
        while cur > m {
            match self
                .max
                .compare_exchange(m, cur, Ordering::SeqCst, Ordering::SeqCst)
            {
                Ok(_) => break,
                Err(now) => m = now,
            }
        }
        self.total.fetch_add(1, Ordering::SeqCst);
        cur
    }
    fn exited(&self, ok: bool, bytes: u64) {
        self.current.fetch_sub(1, Ordering::SeqCst);
        self.bytes.fetch_add(bytes, Ordering::SeqCst);
        if ok {
            self.ok.fetch_add(1, Ordering::SeqCst);
        } else {
            self.ko.fetch_add(1, Ordering::SeqCst);
        }
    }
}

/// Backend wrapper around the W0 path that counts in-flight per host.
struct CountingBackend {
    inner: Arc<dyn FetchBackend>,
    hosts: Arc<Mutex<HashMap<String, Arc<HostCounter>>>>,
    /// Hosts that the W0 extraction treated as non-fetcher (mailto:,
    /// tel:, javascript:, entity:, feed:, protocol-relative,
    /// missing scheme). These are NOT counted in the per-host bucket
    /// map; they have their own counters so the audit can see how
    /// many junk hrefs the extractor produced.
    non_http_total: Arc<AtomicU64>,
    non_http_failures: Arc<AtomicU64>,
    /// Cross-host in-flight observation: the live sum of every
    /// http(s) host's `current` field. Distinct from
    /// `max_in_flight_global` in the per-host roll-up, which is the
    /// per-host maximum-of-maxima (always 1 under strict per-host
    /// serialisation); this `global_current_max` is the wallclock
    /// high-water mark of the SUM of `current` across hosts, which
    /// is the value the brief asks for ("per-host max in-flight = 1"
    /// + "global cap 16" → this should be at most 16).
    global_current: Arc<AtomicUsize>,
    global_current_max: Arc<AtomicUsize>,
    /// Sequence numbers every request for the events log.
    seq: Arc<AtomicU64>,
}

impl FetchBackend for CountingBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a>,
    > {
        let host = host_of(url);
        let inner = self.inner.clone();
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        if host == NON_HTTP {
            // Junk href: tally separately and forward without
            // touching the per-host map.
            self.non_http_total.fetch_add(1, Ordering::SeqCst);
            let non_http_total = self.non_http_total.clone();
            let non_http_failures = self.non_http_failures.clone();
            let _ = seq;
            Box::pin(async move {
                let res = inner.fetch(url, options).await;
                if res.is_err() {
                    non_http_failures.fetch_add(1, Ordering::SeqCst);
                }
                let _ = non_http_total;
                res
            })
        } else {
            let counter = {
                let mut map = self.hosts.lock().unwrap();
                map.entry(host.clone())
                    .or_insert_with(|| Arc::new(HostCounter::default()))
                    .clone()
            };
            let _cur = counter.entered();
            let global_current = self.global_current.clone();
            let global_current_max = self.global_current_max.clone();
            let gc_before = global_current.fetch_add(1, Ordering::SeqCst) + 1;
            let mut m = global_current_max.load(Ordering::SeqCst);
            while gc_before > m {
                match global_current_max.compare_exchange(
                    m,
                    gc_before,
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                ) {
                    Ok(_) => break,
                    Err(now) => m = now,
                }
            }
            drop(self.hosts.lock().unwrap());
            let _ = seq;
            Box::pin(async move {
                let res = inner.fetch(url, options).await;
                // Treat transport-level errors AND HTTP 4xx/5xx as failures
                // so the per-host ok count matches the W0 driver's notion
                // of a "page fetched" (which is status < 400). The 4xx/5xx
                // HTTP semantics: response is Ok but content is rejected.
                let ok = match res.as_ref() {
                    Ok(r) => r.status < 400,
                    Err(_) => false,
                };
                let bytes = res.as_ref().map(|r| r.body.len() as u64).unwrap_or(0);
                counter.exited(ok, bytes);
                global_current.fetch_sub(1, Ordering::SeqCst);
                res
            })
        }
    }
}

/// Append one JSON line to a path. Builds JSON by hand (no serde_json; the brief).
fn append_jsonl(path: &PathBuf, json: &str) {
    let f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path);
    match f {
        Ok(mut f) => {
            let _ = f.write_all(json.as_bytes());
            let _ = f.write_all(b"\n");
        }
        Err(e) => eprintln!("open {} failed: {e}", path.display()),
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '<' => out.push_str("\\u003c"),
            '>' => out.push_str("\\u003e"),
            '&' => out.push_str("\\u0026"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

#[tokio::main(flavor = "multi_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut hosts_path: Option<PathBuf> = None;
    let mut out_dir: Option<PathBuf> = None;
    let mut max_pages: usize = 5;
    let mut max_depth: usize = 1;
    let mut global_concurrency: usize = 16;
    let mut crawl_delay_ms: u64 = 0;
    let mut user_agent: Option<String> = None; // transport default UA: "webfold/<CARGO_PKG_VERSION>", which IS identifying
    let mut want_max_pages: Option<usize> = None;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--hosts" => {
                hosts_path = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--out" => {
                out_dir = args.get(i + 1).map(PathBuf::from);
                i += 2;
            }
            "--max-pages-per-host" => {
                max_pages = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(max_pages);
                i += 2;
            }
            "--max-pages" => {
                want_max_pages = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 2;
            }
            "--max-depth" => {
                max_depth = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(max_depth);
                i += 2;
            }
            "--global-concurrency" => {
                global_concurrency = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(global_concurrency);
                i += 2;
            }
            "--crawl-delay-ms" => {
                crawl_delay_ms = args
                    .get(i + 1)
                    .and_then(|s| s.parse().ok())
                    .unwrap_or(crawl_delay_ms);
                i += 2;
            }
            "--user-agent" => {
                user_agent = args.get(i + 1).cloned().or_else(|| user_agent.clone());
                i += 2;
            }
            other => {
                eprintln!("unknown arg: {other}");
                std::process::exit(2);
            }
        }
    }
    let hosts_path = hosts_path.expect("--hosts required");
    let out_dir = out_dir.expect("--out required");
    std::fs::create_dir_all(&out_dir).expect("create out dir");

    let raw = std::fs::read_to_string(&hosts_path).expect("read hosts file");
    let hosts: Vec<String> = raw
        .lines()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty() && !s.starts_with('#'))
        .collect();
    eprintln!("loaded {} hosts from {}", hosts.len(), hosts_path.display());

    let seeds: Vec<String> = hosts
        .iter()
        .map(|h| {
            if h.starts_with("http://") || h.starts_with("https://") {
                h.clone()
            } else {
                format!("https://{h}")
            }
        })
        .collect();

    // The seed-hosts file is also the host allowlist: only URLs whose
    // scheme://host is in this set are put on the frontier. Outlinks to
    // other hosts are emitted in `CrawlEvent::Fetched.outlinks` for
    // visibility but never queued. The cross_host driver uses the same
    // `host_of`-style origin extraction as the example so the example
    // and the driver agree.
    let mut host_allowlist: HashSet<String> = HashSet::new();
    for s in &seeds {
        let origin = host_of(s);
        if origin != NON_HTTP {
            host_allowlist.insert(origin);
        }
    }
    eprintln!(
        "host allowlist size: {} (after filtering non-http seeds)",
        host_allowlist.len()
    );

    let per_host: Arc<Mutex<HashMap<String, Arc<HostCounter>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let backend = Arc::new(CountingBackend {
        inner: Arc::new(webfold::fetch::native::NativeFetcher::new()),
        hosts: per_host.clone(),
        non_http_total: Arc::new(AtomicU64::new(0)),
        non_http_failures: Arc::new(AtomicU64::new(0)),
        global_current: Arc::new(AtomicUsize::new(0)),
        global_current_max: Arc::new(AtomicUsize::new(0)),
        seq: Arc::new(AtomicU64::new(0)),
    });

    let cfg = CrossHostConfig {
        max_pages: want_max_pages.unwrap_or(max_pages * seeds.len()),
        max_depth,
        max_retries: 0,
        crawl_delay_ms,
        global_concurrency,
        user_agent: user_agent
            .clone()
            .unwrap_or_else(|| "webfold/0.1".to_string()),
        host_allowlist: Some(host_allowlist.clone()),
        on_progress: None,
    };

    let started = Instant::now();
    let backend_handle = backend.clone();
    let (mut rx, _metrics) = crawl_cross_host(backend, seeds.clone(), cfg).await;

    let pages_path = out_dir.join("pages.jsonl");
    let _ = std::fs::write(&pages_path, "");
    let mut total = 0u64;
    let mut ok_count = 0u64;
    let mut ko_count = 0u64;
    let mut pages_fetched_via_event = 0u64;
    let mut fetch_events_logged = 0u64;
    // Time-box the crawl: the W0 spec's pilot ran for hours on .au
    // servers. For this gate we run for a wall-clock budget (default
    // 1500s) so the audit always gets a final per_host.jsonl, even if
    // the crawl driver has not yet hit its `Done` event.
    //
    // In addition we break the loop on a "no event for N seconds" stall
    // detector: W0's NativeFetcher can hang on resp.bytes().await when a
    // server streams a partial body slowly, and that's a fault of the
    // transport not the W0 driver. Forcing the audit to terminate lets
    // the partial state get written, even when the W0 driver is stalled.
    let budget_secs: u64 = std::env::var("WALL_BUDGET_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1500);
    let stall_timeout_secs: u64 = std::env::var("STALL_TIMEOUT_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(180);
    let stall_timeout = std::time::Duration::from_secs(stall_timeout_secs);
    let budget = std::time::Duration::from_secs(budget_secs);
    let last_event_at = std::sync::Arc::new(std::sync::Mutex::new(started));
    loop {
        let recv = tokio::time::timeout(
            stall_timeout.min(budget.saturating_sub(started.elapsed())),
            rx.recv(),
        )
        .await;
        let ev = match recv {
            Ok(Some(e)) => {
                *last_event_at.lock().unwrap() = Instant::now();
                e
            }
            Ok(None) => break,
            Err(_) => {
                // Distinguish "wall budget exhausted" vs "stall".
                let reason = if started.elapsed() >= budget {
                    "wall-budget"
                } else {
                    "stall"
                };
                let stall_secs = {
                    let last = *last_event_at.lock().unwrap();
                    Instant::now().saturating_duration_since(last).as_secs()
                };
                eprintln!(
                    "{} timeout reached (no event for ~{}s); dumping partial state",
                    reason, stall_secs
                );
                break;
            }
        };
        let (kind, body) = match &ev {
            CrawlEvent::Fetched { url, status, .. } => {
                ok_count += 1;
                pages_fetched_via_event += 1;
                (
                    "fetched",
                    format!(
                        "{{\"kind\":\"fetched\",\"url\":\"{}\",\"status\":{}}}",
                        json_escape(url),
                        status
                    ),
                )
            }
            CrawlEvent::Failed { url, error, .. } => {
                ko_count += 1;
                (
                    "failed",
                    format!(
                        "{{\"kind\":\"failed\",\"url\":\"{}\",\"error\":\"{}\"}}",
                        json_escape(url),
                        json_escape(error),
                    ),
                )
            }
            CrawlEvent::Discovered { url, .. } => {
                total += 1;
                (
                    "discovered",
                    format!(
                        "{{\"kind\":\"discovered\",\"url\":\"{}\"}}",
                        json_escape(url)
                    ),
                )
            }
            CrawlEvent::Retried { url, status } => (
                "retried",
                format!(
                    "{{\"kind\":\"retried\",\"url\":\"{}\",\"status\":{}}}",
                    json_escape(url),
                    status
                ),
            ),
            CrawlEvent::Done { .. } => {
                // No log line; the run summary absorbs this.
                continue;
            }
        };
        let _ = kind; // explicit
        fetch_events_logged += 1;
        append_jsonl(&pages_path, &body);
    }
    let elapsed = started.elapsed();

    // Per-host snapshot taken at end-of-run.
    let per_host_path = out_dir.join("per_host.jsonl");
    let _ = std::fs::write(&per_host_path, "");
    let secs = elapsed.as_secs_f64();

    let mut per_host_max_overall = 0usize;
    let global_max_in_flight = backend_handle.global_current_max.load(Ordering::SeqCst);
    let total_requests_in_backend = {
        let map = per_host.lock().unwrap();
        let mut total_reqs = 0u64;
        let mut rows: Vec<(String, Arc<HostCounter>)> =
            map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        // First pass: per-host max.
        for (_host, c) in rows.iter() {
            let m = c.max.load(Ordering::SeqCst);
            if m > per_host_max_overall {
                per_host_max_overall = m;
            }
            total_reqs += c.total.load(Ordering::SeqCst);
        }
        // Second pass: write per-host rows, including seed hosts
        // that fetched zero pages (the brief's EMPTY HOSTS).
        for origin in &host_allowlist {
            let row = if let Some(c) = rows.iter().find(|(h, _)| h == origin) {
                let c = &c.1;
                format!(
                    "{{\"host\":\"{}\",\"seeded\":true,\"total\":{},\"ok\":{},\"ko\":{},\"max_in_flight\":{},\"current\":{},\"bytes\":{}}}",
                    json_escape(origin),
                    c.total.load(Ordering::SeqCst),
                    c.ok.load(Ordering::SeqCst),
                    c.ko.load(Ordering::SeqCst),
                    c.max.load(Ordering::SeqCst),
                    c.current.load(Ordering::SeqCst),
                    c.bytes.load(Ordering::SeqCst),
                )
            } else {
                format!(
                    "{{\"host\":\"{}\",\"seeded\":true,\"total\":0,\"ok\":0,\"ko\":0,\"max_in_flight\":0,\"current\":0,\"bytes\":0}}",
                    json_escape(origin),
                )
            };
            append_jsonl(&per_host_path, &row);
        }
        // Plus every http(s) host we touched that was NOT in the
        // allowlist (e.g. the driver followed a link to an external
        // service and the example's allowlist ignored it — the host
        // counter saw it but we didn't queue it).
        for (host, c) in rows.iter() {
            if !host_allowlist.contains(host) {
                let row = format!(
                    "{{\"host\":\"{}\",\"seeded\":false,\"off_allowlist\":true,\"total\":{},\"ok\":{},\"ko\":{},\"max_in_flight\":{},\"current\":{},\"bytes\":{}}}",
                    json_escape(host),
                    c.total.load(Ordering::SeqCst),
                    c.ok.load(Ordering::SeqCst),
                    c.ko.load(Ordering::SeqCst),
                    c.max.load(Ordering::SeqCst),
                    c.current.load(Ordering::SeqCst),
                    c.bytes.load(Ordering::SeqCst),
                );
                append_jsonl(&per_host_path, &row);
            }
        }
        total_reqs
    };

    let non_http_total = backend_handle.non_http_total.load(Ordering::SeqCst);
    let non_http_failures = backend_handle.non_http_failures.load(Ordering::SeqCst);

    // Empty hosts = seeded hosts with total=0. We wrote one row per
    // seeded host; empty ones have total=0.
    let empty_hosts = {
        let map = per_host.lock().unwrap();
        let mut e = 0usize;
        for origin in &host_allowlist {
            let total = map
                .get(origin)
                .map(|c| c.total.load(Ordering::SeqCst))
                .unwrap_or(0);
            if total == 0 {
                e += 1;
            }
        }
        e
    };

    let summary = format!(
        concat!(
            "{{",
            "\"hosts_queued\":{},",
            "\"host_allowlist_size\":{},",
            "\"events_total\":{},",
            "\"pages_fetched\":{},",
            "\"requests_in_backend\":{},",
            "\"ok\":{},",
            "\"ko\":{},",
            "\"empty_hosts\":{},",
            "\"non_http_hrefs_total\":{},",
            "\"non_http_hrefs_failures\":{},",
            "\"per_host_max_in_flight\":{},",
            "\"global_max_in_flight\":{},",
            "\"global_concurrency_cap\":{},",
            "\"wall_time_ms\":{},",
            "\"wall_time_secs\":{:.6},",
            "\"requests_per_sec\":{:.6},",
            "\"user_agent\":\"{}\",",
            "\"max_pages_per_host\":{},",
            "\"max_depth\":{},",
            "\"crawl_delay_ms\":{},",
            "\"hosts_path\":\"{}\",",
            "\"out_dir\":\"{}\"",
            "}}"
        ),
        seeds.len(),
        host_allowlist.len(),
        fetch_events_logged,
        ok_count,
        total_requests_in_backend,
        ok_count,
        ko_count,
        empty_hosts,
        non_http_total,
        non_http_failures,
        per_host_max_overall,
        global_max_in_flight,
        global_concurrency,
        elapsed.as_millis() as u64,
        secs,
        if secs > 0.0 {
            total_requests_in_backend as f64 / secs
        } else {
            0.0
        },
        json_escape(user_agent.as_deref().unwrap_or("webfold/0.1")),
        max_pages,
        max_depth,
        crawl_delay_ms,
        json_escape(&hosts_path.display().to_string()),
        json_escape(&out_dir.display().to_string()),
    );
    std::fs::write(out_dir.join("summary.json"), &summary).expect("write summary.json");
    println!("{summary}");
}
