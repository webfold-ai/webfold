//! Metrics — Prometheus-format telemetry, exposed as a real HTTP endpoint. Vendored from
//! bedrock's `runtime::metrics` (2026-09-21, see webfold's Cargo.toml comment on why bedrock
//! itself is gone) — only the metrics half of that module; `tracecontext` sat beside it in the
//! same file but nothing in this crate uses it, so it wasn't carried over. Router/Request/
//! Response/StatusCode now come from `crate::router` (this crate's own minimal router, built on
//! `transport::http_types`) instead of bedrock's own copy — `biota-http-server` (the obvious
//! "extracted from bedrock" successor) turned out to compile to an empty crate (its `lib.rs`
//! opens with `#![cfg(feature = "runtime-tokio")]`, a feature its own `Cargo.toml` never
//! declares, and its `[dependencies]` table is empty besides), so this router is hand-scoped to
//! what `flaresolverr.rs` actually needs instead of depending on it.
//!
//! The piece of cloudflare/foundations' bundle that's genuinely HTTP-crate scope: an endpoint
//! serving counters/gauges is a `Router` route like any other. Its config/CLI pieces (typed
//! settings from YAML, `clap`-based arg parsing) are application-bootstrap concerns this crate
//! has no opinion on and doesn't reach for — an honest scope limit, not a hidden one.

use crate::http_header::header_value;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use apeiron::map::hashtrinity::Table;

use crate::router::{Request, Response, StatusCode};

/// A monotonic counter — the `http_requests_total` style metric.
#[derive(Clone)]
pub struct Counter(Arc<AtomicU64>);

impl Counter {
    pub fn new() -> Self {
        Counter(Arc::new(AtomicU64::new(0)))
    }

    pub fn inc(&self) {
        self.inc_by(1);
    }

    pub fn inc_by(&self, n: u64) {
        self.0.fetch_add(n, Ordering::Relaxed);
    }

    pub fn get(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for Counter {
    fn default() -> Self {
        Counter::new()
    }
}

/// A point-in-time value — the `active_connections` style metric (unlike a `Counter`, can go
/// down as well as up).
#[derive(Clone)]
pub struct Gauge(Arc<AtomicI64>);

impl Gauge {
    pub fn new() -> Self {
        Gauge(Arc::new(AtomicI64::new(0)))
    }

    pub fn set(&self, v: i64) {
        self.0.store(v, Ordering::Relaxed);
    }

    pub fn inc(&self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }

    pub fn dec(&self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }

    pub fn get(&self) -> i64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl Default for Gauge {
    fn default() -> Self {
        Gauge::new()
    }
}

/// A bucketed distribution — the `http_request_duration_seconds` style metric (latency
/// percentiles), Prometheus's cumulative `_bucket{le="..."}` + `_sum` + `_count` shape.
/// `bounds` are ascending, finite upper bounds; `+Inf` is implicit (its count == the total).
#[derive(Clone)]
pub struct Histogram {
    bounds: Arc<Vec<f64>>,
    state: Arc<Mutex<HistogramState>>,
}

struct HistogramState {
    /// Per-bucket (NOT cumulative) counts, same length/order as `bounds` — cumulative-ized
    /// only at render time, so `observe` is a single index + increment, not an O(n) rewrite.
    bucket_counts: Vec<u64>,
    sum: f64,
    count: u64,
}

impl Histogram {
    pub fn new(bounds: Vec<f64>) -> Self {
        let n = bounds.len();
        Histogram {
            bounds: Arc::new(bounds),
            state: Arc::new(Mutex::new(HistogramState {
                bucket_counts: vec![0; n],
                sum: 0.0,
                count: 0,
            })),
        }
    }

    /// Record one observation — the first bucket whose bound is `>= value` is incremented (a
    /// value past every finite bound falls only into the implicit `+Inf` bucket).
    pub fn observe(&self, value: f64) {
        let mut state = self.state.lock().unwrap();
        state.sum += value;
        state.count += 1;
        if let Some(idx) = self.bounds.iter().position(|&b| value <= b) {
            state.bucket_counts[idx] += 1;
        }
    }

    pub fn sum(&self) -> f64 {
        self.state.lock().unwrap().sum
    }

    pub fn count(&self) -> u64 {
        self.state.lock().unwrap().count
    }

    fn render(&self, name: &str) -> String {
        let state = self.state.lock().unwrap();
        let mut out = format!("# TYPE {name} histogram\n");
        let mut cumulative = 0u64;
        for (bound, bucket_count) in self.bounds.iter().zip(state.bucket_counts.iter()) {
            cumulative += bucket_count;
            out.push_str(&format!("{name}_bucket{{le=\"{bound}\"}} {cumulative}\n"));
        }
        out.push_str(&format!("{name}_bucket{{le=\"+Inf\"}} {}\n", state.count));
        out.push_str(&format!("{name}_sum {}\n", state.sum));
        out.push_str(&format!("{name}_count {}\n", state.count));
        out
    }
}

/// Standard web-latency bucket bounds (seconds) — a reasonable default for
/// `Registry::histogram`'s callers that don't need a custom distribution shape.
pub const DEFAULT_LATENCY_BOUNDS: [f64; 11] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
];

/// The registry — named counters/gauges, rendered in Prometheus text exposition format.
/// `Clone` is cheap (every field is `Arc`-shared): clone it into as many handlers/call sites as
/// needed, they all observe and mutate the SAME underlying metrics. Keyed by
/// `apeiron::map::hashtrinity::Table<String, _>` (the `Stored` key store, apeiron's own general-purpose
/// map face) rather than `std::collections::HashMap`, matching this crate's convention elsewhere
/// (`crawl_index::CrawlIndex`, `dom::Element::attributes`).
#[derive(Clone)]
pub struct Registry {
    counters: Arc<Mutex<Table<String, Counter>>>,
    gauges: Arc<Mutex<Table<String, Gauge>>>,
    histograms: Arc<Mutex<Table<String, Histogram>>>,
}

impl Default for Registry {
    fn default() -> Self {
        Registry {
            counters: Arc::new(Mutex::new(Table::new())),
            gauges: Arc::new(Mutex::new(Table::new())),
            histograms: Arc::new(Mutex::new(Table::new())),
        }
    }
}

impl Registry {
    pub fn new() -> Self {
        Registry::default()
    }

    /// Get-or-create a named counter. Calling this twice with the same name returns clones of
    /// the SAME counter (they share the underlying atomic).
    pub fn counter(&self, name: impl Into<String>) -> Counter {
        let name = name.into();
        let mut map = self.counters.lock().unwrap();
        if let Some(existing) = map.get(&name) {
            return existing.clone();
        }
        let fresh = Counter::new();
        map.put(name, fresh.clone());
        fresh
    }

    /// Get-or-create a named gauge.
    pub fn gauge(&self, name: impl Into<String>) -> Gauge {
        let name = name.into();
        let mut map = self.gauges.lock().unwrap();
        if let Some(existing) = map.get(&name) {
            return existing.clone();
        }
        let fresh = Gauge::new();
        map.put(name, fresh.clone());
        fresh
    }

    /// Get-or-create a named histogram over `bounds` (ascending upper bounds, seconds by
    /// convention). Calling this twice with the same name returns the SAME histogram — the
    /// `bounds` passed on the second+ call are ignored, matching `counter`/`gauge`'s shape.
    pub fn histogram(&self, name: impl Into<String>, bounds: impl Into<Vec<f64>>) -> Histogram {
        let name = name.into();
        let mut map = self.histograms.lock().unwrap();
        if let Some(existing) = map.get(&name) {
            return existing.clone();
        }
        let fresh = Histogram::new(bounds.into());
        map.put(name, fresh.clone());
        fresh
    }

    /// Render every registered metric in Prometheus text exposition format. Names are sorted
    /// for stable, diffable output (not required by the format, just a saner default).
    pub fn render(&self) -> String {
        let mut out = String::new();
        {
            let counters = self.counters.lock().unwrap();
            let mut entries: Vec<(&String, &Counter)> = counters.iter().collect();
            entries.sort_by_key(|(name, _)| *name);
            for (name, counter) in entries {
                out.push_str(&format!(
                    "# TYPE {name} counter\n{name} {}\n",
                    counter.get()
                ));
            }
        }
        {
            let gauges = self.gauges.lock().unwrap();
            let mut entries: Vec<(&String, &Gauge)> = gauges.iter().collect();
            entries.sort_by_key(|(name, _)| *name);
            for (name, gauge) in entries {
                out.push_str(&format!("# TYPE {name} gauge\n{name} {}\n", gauge.get()));
            }
        }
        {
            let histograms = self.histograms.lock().unwrap();
            let mut entries: Vec<(&String, &Histogram)> = histograms.iter().collect();
            entries.sort_by_key(|(name, _)| *name);
            for (name, hist) in entries {
                out.push_str(&hist.render(name));
            }
        }
        out
    }

    /// A `Router`-compatible handler exposing this registry — mount with
    /// `.route_sync(Method::GET, "/metrics", registry.handler())`.
    pub fn handler(&self) -> impl Fn(Request) -> Response + Send + Sync + 'static {
        let registry = self.clone();
        move |_req: Request| {
            Response::new(StatusCode::OK, registry.render())
                .with_header("content-type", header_value("text/plain; version=0.0.4"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counter_and_gauge_track_real_mutations() {
        let registry = Registry::new();
        let requests = registry.counter("http_requests_total");
        requests.inc();
        requests.inc();
        requests.inc_by(3);
        assert_eq!(requests.get(), 5);

        let active = registry.gauge("active_connections");
        active.inc();
        active.inc();
        active.dec();
        assert_eq!(active.get(), 1);
    }

    /// Calling `counter`/`gauge` twice with the same name must return the SAME underlying
    /// metric, not two independent ones -- the whole point of a registry over ad-hoc counters.
    #[test]
    fn same_name_returns_the_same_shared_metric() {
        let registry = Registry::new();
        let a = registry.counter("x");
        let b = registry.counter("x");
        a.inc();
        assert_eq!(
            b.get(),
            1,
            "two counter() calls with the same name must share state"
        );
    }

    #[test]
    fn render_produces_valid_prometheus_text_format() {
        let registry = Registry::new();
        registry.counter("requests_total").inc_by(42);
        registry.gauge("pool_size").set(7);

        let text = registry.render();
        assert!(text.contains("# TYPE requests_total counter"));
        assert!(text.contains("requests_total 42"));
        assert!(text.contains("# TYPE pool_size gauge"));
        assert!(text.contains("pool_size 7"));
    }

    #[test]
    fn histogram_buckets_observations_cumulatively() {
        let hist = Histogram::new(vec![0.1, 0.5, 1.0]);
        hist.observe(0.05); // falls in <=0.1
        hist.observe(0.3); // falls in <=0.5
        hist.observe(0.3); // falls in <=0.5
        hist.observe(2.0); // beyond every finite bound -- only +Inf

        assert_eq!(hist.count(), 4);
        assert!((hist.sum() - (0.05 + 0.3 + 0.3 + 2.0)).abs() < 1e-9);

        let rendered = hist.render("req_duration");
        assert!(
            rendered.contains("req_duration_bucket{le=\"0.1\"} 1"),
            "rendered: {rendered}"
        );
        assert!(
            rendered.contains("req_duration_bucket{le=\"0.5\"} 3"),
            "cumulative through 0.5: {rendered}"
        );
        assert!(
            rendered.contains("req_duration_bucket{le=\"1\"} 3"),
            "cumulative through 1.0 unchanged: {rendered}"
        );
        assert!(
            rendered.contains("req_duration_bucket{le=\"+Inf\"} 4"),
            "the outlier only counts here: {rendered}"
        );
        assert!(rendered.contains("req_duration_count 4"));
    }

    #[test]
    fn registry_histogram_is_get_or_create_and_renders() {
        let registry = Registry::new();
        let a = registry.histogram("latency", DEFAULT_LATENCY_BOUNDS.to_vec());
        let b = registry.histogram("latency", vec![]); // bounds ignored on the second call
        a.observe(0.2);
        assert_eq!(
            b.count(),
            1,
            "two histogram() calls with the same name must share state"
        );

        let text = registry.render();
        assert!(text.contains("# TYPE latency histogram"));
        assert!(text.contains("latency_count 1"));
    }
}
