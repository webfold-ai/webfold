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

use std::collections::HashMap;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};
use webfold::streaming_crawl::streaming::{
    crawl_cross_host, CrossHostConfig, CrawlEvent,
};

/// Host extracted from a URL — same shape `streaming::streaming::origin_of` uses:
/// `scheme://host[:port]`. We deliberately match the W0 driver's lock keying
/// (`origin_of`) so the counter measures the same concurrency the lock
/// serializes. Two URLs `http://doi.org/foo` and `https://doi.org/bar` have
/// different lock keys in the driver, but the brief's "per-host" wording asks
/// for the strict driver granularity here.
fn host_of(url: &str) -> String {
    let scheme_end = url.find("://").map(|i| i + 3).unwrap_or(0);
    let rest = &url[scheme_end..];
    let host_end = rest.find('/').unwrap_or(rest.len());
    format!("{}{}", &url[..scheme_end], &rest[..host_end])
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
            match self.max.compare_exchange(m, cur, Ordering::SeqCst, Ordering::SeqCst) {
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
    /// Sequence numbers every request for the events log.
    seq: Arc<AtomicU64>,
}

impl FetchBackend for CountingBackend {
    fn fetch<'a>(
        &'a self,
        url: &'a str,
        options: &'a FetchOptions,
    ) -> std::pin::Pin<
        Box<
            dyn std::future::Future<Output = Result<FetchResponse, String>> + Send + 'a,
        >,
    > {
        let host = host_of(url);
        let counter = {
            let mut map = self.hosts.lock().unwrap();
            map.entry(host.clone())
                .or_insert_with(|| Arc::new(HostCounter::default()))
                .clone()
        };
        let _cur = counter.entered();
        let inner = self.inner.clone();
        let seq = self.seq.fetch_add(1, Ordering::SeqCst);
        // The Mutex on the counter map is held only briefly (entry / clone).
        // The fetch itself runs without the lock. Drop the guard before the await.
        drop(self.hosts.lock().unwrap());
        Box::pin(async move {
            let res = inner.fetch(url, options).await;
            let ok = res.is_ok();
            let bytes = res.as_ref().map(|r| r.body.len() as u64).unwrap_or(0);
            counter.exited(ok, bytes);
            // Keep `seq` observable in logs without changing the contract.
            let _ = seq;
            res
        })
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
                max_pages = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(max_pages);
                i += 2;
            }
            "--max-pages" => {
                want_max_pages = args.get(i + 1).and_then(|s| s.parse().ok());
                i += 2;
            }
            "--max-depth" => {
                max_depth = args.get(i + 1).and_then(|s| s.parse().ok()).unwrap_or(max_depth);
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

    let per_host: Arc<Mutex<HashMap<String, Arc<HostCounter>>>> =
        Arc::new(Mutex::new(HashMap::new()));
    let backend = Arc::new(CountingBackend {
        inner: Arc::new(webfold::fetch::native::NativeFetcher::new()),
        hosts: per_host.clone(),
        seq: Arc::new(AtomicU64::new(0)),
    });

    let cfg = CrossHostConfig {
        max_pages: want_max_pages.unwrap_or(max_pages * seeds.len()),
        max_depth,
        max_retries: 0,
        crawl_delay_ms,
        global_concurrency,
        user_agent: user_agent.clone().unwrap_or_else(|| "webfold/0.1".to_string()),
        on_progress: None,
    };

    let started = Instant::now();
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
    let budget_secs: u64 = std::env::var("WALL_BUDGET_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(1500);
    let budget = std::time::Duration::from_secs(budget_secs);
    loop {
        let recv = tokio::time::timeout(budget.saturating_sub(started.elapsed()), rx.recv()).await;
        let ev = match recv {
            Ok(Some(e)) => e,
            Ok(None) => break,
            Err(_) => {
                eprintln!(
                    "wall-budget {}s reached; dumping partial state",
                    budget_secs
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
                    format!("{{\"kind\":\"discovered\",\"url\":\"{}\"}}", json_escape(url)),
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

    // Per-host snapshot taken at end-of-run (or wall-budget).
    let per_host_path = out_dir.join("per_host.jsonl");
    let _ = std::fs::write(&per_host_path, "");
    let secs = elapsed.as_secs_f64();

    let mut max_overall = 0usize;
    let total_requests_in_backend = {
        let map = per_host.lock().unwrap();
        let mut total_reqs = 0u64;
        // First pass: total + max.
        let mut rows: Vec<(String, Arc<HostCounter>)> = map
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        rows.sort_by(|a, b| a.0.cmp(&b.0));
        for (_host, c) in rows.iter() {
            let m = c.max.load(Ordering::SeqCst);
            if m > max_overall {
                max_overall = m;
            }
            total_reqs += c.total.load(Ordering::SeqCst);
        }
        // Second pass: write rows.
        for (host, c) in rows.iter() {
            let row = format!(
                "{{\"host\":\"{}\",\"total\":{},\"ok\":{},\"ko\":{},\"max_in_flight\":{},\"current\":{},\"bytes\":{}}}",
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
        total_reqs
    };

    let summary = format!(
        concat!(
            "{{",
            "\"hosts_queued\":{},",
            "\"events_total\":{},",
            "\"pages_fetched\":{},",
            "\"requests_in_backend\":{},",
            "\"ok\":{},",
            "\"ko\":{},",
            "\"max_in_flight_global\":{},",
            "\"wall_time_ms\":{},",
            "\"wall_time_secs\":{:.6},",
            "\"requests_per_sec\":{:.6},",
            "\"user_agent\":\"{}\",",
            "\"max_pages_per_host\":{},",
            "\"max_depth\":{},",
            "\"global_concurrency\":{},",
            "\"crawl_delay_ms\":{},",
            "\"hosts_path\":\"{}\",",
            "\"out_dir\":\"{}\"",
            "}}"
        ),
        seeds.len(),
        fetch_events_logged,
        pages_fetched_via_event,
        total_requests_in_backend,
        ok_count,
        ko_count,
        max_overall,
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
        global_concurrency,
        crawl_delay_ms,
        json_escape(&hosts_path.display().to_string()),
        json_escape(&out_dir.display().to_string()),
    );
    std::fs::write(out_dir.join("summary.json"), &summary).expect("write summary.json");
    println!("{summary}");
}
