//! dev-search-bench — offline, dev-runnable bench for webfold's search & map primitives.
//!
//! Firecrawl's primitive set is scrape/crawl/map/search/extract/monitor. `webfold-bench`'s
//! `firecrawl_maxun` lane already measures scrape; `crawl` is `webfold index crawl`. This bench
//! covers the two that are left and fit an offline, saved-fixture format: **search** and **map**.
//! It runs the real `webfold` CLI binary — never reimplemented — as a subprocess against a
//! committed fixture corpus (`bench/dev-search-bench/fixtures/`), scores its JSON stdout against
//! `fixtures/gold.json`, and reports the three-column discipline (quality / latency / RSS) plus
//! baseline from `bench/dev-search-bench/README.md`'s REGRESSION-PLAN.md convention.
//!
//! Wired commands (real, not reimplemented):
//!   - `webfold search <query> --corpus <dir>`   — offline top-level search over an indexed dir
//!     (main.rs's `"search"` arm, `--corpus` branch — added alongside this bench, wired onto
//!     `webfold::crawl_index::CrawlIndex` + `PageNode::from_html`, the existing term-frequency
//!     substrate; no new indexer was written).
//!   - `webfold index search <seed> <query>`      — seeded crawl-then-search (`index_cmd`,
//!     already existed; made offline-capable via `FileFetchBackend` + `resolve_seed`).
//!   - `webfold index map <seed>`                 — sitemap-first, crawl-fallback URL discovery
//!     (`CrawlIndex::map`, already existed; made offline-capable via `sitemap.rs`'s `file://`
//!     fast path and `crawl_index.rs`'s `origin_of` fix — see those files' doc comments).
//!
//! Pillar 2 bounds (documented per this deliverable's scope — Pillar 3 Lean/Aeneas formal
//! verification does not apply to index/search primitives here):
//!   - `CrawlIndex::crawl`/`map`: O(P + sum(links per page)) time, O(P) space, where P is pages
//!     visited (bounded by `--max`/`--depth`); each URL is fetched at most once (`seen` Table).
//!   - `CrawlIndex::search`: O(P * Q) time (P = indexed pages, Q = query terms) — a linear sweep
//!     over each page's term-frequency Table per query term, per `crawl_index.rs`'s own
//!     "streaming-law" doc comment; O(1) extra space beyond the result vector.
//!   - This bench's own scoring (`precision_recall`, `ndcg_at_5`): O(R) / O(R log R) per query,
//!     R = results returned (bounded by `--count`/`--top`, ≤ 10 here).
//!
//! No mocks: every number below comes from running the actual compiled `webfold` binary.

use serde_json::Value;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

// ─────────────────────────────────────────────────────────────────────────────
// Process + RSS measurement
// ─────────────────────────────────────────────────────────────────────────────

/// The sibling `webfold` binary — Cargo places every `[[bin]]` in a package into the same
/// `target/<profile>/` directory, so the currently-running `dev-search-bench` binary's own path
/// tells us where to find it without hardcoding a target dir.
fn webfold_bin() -> PathBuf {
    let mut p = std::env::current_exe().expect("current_exe");
    p.pop();
    p.push("webfold");
    p
}

fn fixtures_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/dev-search-bench/fixtures")
}

struct RunResult {
    stdout: String,
    elapsed: Duration,
    peak_rss_kb: u64,
}

/// Parse `VmRSS:` out of `/proc/<pid>/status`, in kB. The same field main.rs's own `rss_mb()`
/// reads for its own process — this generalizes it to a spawned child (no `m0_footprint` bin
/// exists in this checkout to call into; this is that same one-line parse, not a reimplemented
/// measurement strategy).
fn read_vmrss_kb(pid: u32) -> Option<u64> {
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    status
        .lines()
        .find(|l| l.starts_with("VmRSS:"))
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|v| v.parse().ok())
}

/// Spawn `webfold <args>`, poll its RSS on a background thread every 200µs, wait for exit, and
/// report wall-clock elapsed + peak observed VmRSS. Caveat, stated honestly rather than silently:
/// on a workload this small (single-digit-KB fixture pages), a process can start and finish
/// between two polls, especially on a loaded host — `peak_rss_kb` is a lower bound on true peak
/// in that case, not an exact figure. Widening the poll interval would only make this worse, so
/// 200µs (not a round "5ms", chosen to catch short-lived processes) is the tradeoff kept here.
fn run_measured(args: &[&str]) -> RunResult {
    let bin = webfold_bin();
    let child = Command::new(&bin)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to spawn {bin:?} {args:?}: {e}"));
    let pid = child.id();

    let peak = Arc::new(AtomicU64::new(0));
    let stop = Arc::new(AtomicBool::new(false));
    let (peak_t, stop_t) = (peak.clone(), stop.clone());
    let poll = std::thread::spawn(move || {
        while !stop_t.load(Ordering::Relaxed) {
            if let Some(kb) = read_vmrss_kb(pid) {
                peak_t.fetch_max(kb, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_micros(200));
        }
    });

    let t0 = Instant::now();
    let output = child.wait_with_output().expect("wait for webfold child");
    let elapsed = t0.elapsed();
    stop.store(true, Ordering::Relaxed);
    poll.join().expect("poll thread");

    if !output.status.success() {
        panic!(
            "webfold {args:?} exited {:?}\n--- stdout ---\n{}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout)
        );
    }

    RunResult {
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        elapsed,
        peak_rss_kb: peak.load(Ordering::Relaxed),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Gold comparator + quality metrics
// ─────────────────────────────────────────────────────────────────────────────

/// `file://<fixtures_root>/<site>/<file>` -> `<site>/<file>`, the key form `gold.json` uses.
fn to_gold_key(url: &str, fixtures_root: &Path) -> Option<String> {
    let path = url.strip_prefix("file://")?;
    let rel = Path::new(path).strip_prefix(fixtures_root).ok()?;
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// The gold comparator: is `key` one of the known-relevant pages? Mutation control 3
/// (`tools/webfold/dev_search_bench_mutants.sh`) replaces this with an always-true stub —
/// "accept a miss as a hit" — and `comparator_rejects_a_known_miss` below must go RED.
fn is_relevant(key: &str, relevant: &[String]) -> bool {
    relevant.iter().any(|r| r == key)
}

fn precision_recall(returned: &[String], relevant: &[String]) -> (f64, f64) {
    if returned.is_empty() {
        return (0.0, if relevant.is_empty() { 1.0 } else { 0.0 });
    }
    let hits = returned.iter().filter(|k| is_relevant(k, relevant)).count();
    let precision = hits as f64 / returned.len() as f64;
    let recall = if relevant.is_empty() {
        1.0
    } else {
        hits as f64 / relevant.len() as f64
    };
    (precision, recall)
}

/// nDCG@5 with binary relevance (0/1 per `is_relevant`) and the standard log2(rank+1) discount.
fn ndcg_at_5(returned: &[String], relevant: &[String]) -> f64 {
    let k = returned.len().min(5);
    let dcg: f64 = returned[..k]
        .iter()
        .enumerate()
        .map(|(i, key)| {
            let rel = if is_relevant(key, relevant) { 1.0 } else { 0.0 };
            rel / ((i as f64) + 2.0).log2()
        })
        .sum();
    let ideal_hits = relevant.len().min(k);
    let idcg: f64 = (0..ideal_hits)
        .map(|i| 1.0 / ((i as f64) + 2.0).log2())
        .sum();
    if idcg == 0.0 {
        0.0
    } else {
        dcg / idcg
    }
}

fn mean(v: &[f64]) -> f64 {
    if v.is_empty() {
        0.0
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    }
}

fn median_ms(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).expect("finite latency"));
    v[v.len() / 2]
}

// ─────────────────────────────────────────────────────────────────────────────
// CLI output parsing (the JSON contract main.rs's `search`/`index search`/`index map` emit)
// ─────────────────────────────────────────────────────────────────────────────

fn parse_json(stdout: &str) -> Value {
    serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
        panic!("could not parse webfold JSON output: {e}\n--- stdout ---\n{stdout}")
    })
}

/// `{"results":[{"url":...}, ...]}` -> the `url` field of each result, in rank order.
fn result_urls(stdout: &str) -> Vec<String> {
    let v = parse_json(stdout);
    v["results"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| r["url"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `{"urls":["...", ...]}` -> the plain URL list `index map` emits.
fn map_urls(stdout: &str) -> Vec<String> {
    let v = parse_json(stdout);
    v["urls"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|u| u.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

// ─────────────────────────────────────────────────────────────────────────────
// Scenarios
// ─────────────────────────────────────────────────────────────────────────────

#[derive(serde::Serialize)]
struct ScenarioResult {
    scenario: String,
    site: String,
    queries_evaluated: usize,
    mean_precision: f64,
    mean_recall: f64,
    mean_ndcg_at_5: Option<f64>,
    median_latency_ms: f64,
    latency_samples_ms: Vec<f64>,
    peak_rss_kb: u64,
}

struct GoldQuery {
    query: String,
    relevant: Vec<String>,
}

fn bench_top_search(
    fixtures: &Path,
    site: &str,
    site_dir: &Path,
    queries: &[GoldQuery],
) -> ScenarioResult {
    let corpus = site_dir.to_str().expect("utf-8 path");
    let (mut precisions, mut recalls, mut ndcgs) = (Vec::new(), Vec::new(), Vec::new());
    for q in queries {
        let out = run_measured(&["search", &q.query, "--corpus", corpus, "--count", "10"]);
        let keys: Vec<String> = result_urls(&out.stdout)
            .iter()
            .filter_map(|u| to_gold_key(u, fixtures))
            .collect();
        let (p, r) = precision_recall(&keys, &q.relevant);
        precisions.push(p);
        recalls.push(r);
        ndcgs.push(ndcg_at_5(&keys, &q.relevant));
    }
    let (lat, peak) = latency_and_rss(&[
        "search",
        &queries[0].query,
        "--corpus",
        corpus,
        "--count",
        "10",
    ]);
    ScenarioResult {
        scenario: "search".into(),
        site: site.into(),
        queries_evaluated: queries.len(),
        mean_precision: mean(&precisions),
        mean_recall: mean(&recalls),
        mean_ndcg_at_5: Some(mean(&ndcgs)),
        median_latency_ms: median_ms(lat.clone()),
        latency_samples_ms: lat,
        peak_rss_kb: peak,
    }
}

fn bench_index_search(
    fixtures: &Path,
    site: &str,
    index_html: &Path,
    queries: &[GoldQuery],
) -> ScenarioResult {
    let seed = index_html.to_str().expect("utf-8 path");
    let (mut precisions, mut recalls, mut ndcgs) = (Vec::new(), Vec::new(), Vec::new());
    for q in queries {
        let out = run_measured(&[
            "index", "search", seed, &q.query, "--max", "20", "--depth", "3", "--top", "10",
        ]);
        let keys: Vec<String> = result_urls(&out.stdout)
            .iter()
            .filter_map(|u| to_gold_key(u, fixtures))
            .collect();
        let (p, r) = precision_recall(&keys, &q.relevant);
        precisions.push(p);
        recalls.push(r);
        ndcgs.push(ndcg_at_5(&keys, &q.relevant));
    }
    let (lat, peak) = latency_and_rss(&[
        "index",
        "search",
        seed,
        &queries[0].query,
        "--max",
        "20",
        "--depth",
        "3",
        "--top",
        "10",
    ]);
    ScenarioResult {
        scenario: "index_search".into(),
        site: site.into(),
        queries_evaluated: queries.len(),
        mean_precision: mean(&precisions),
        mean_recall: mean(&recalls),
        mean_ndcg_at_5: Some(mean(&ndcgs)),
        median_latency_ms: median_ms(lat.clone()),
        latency_samples_ms: lat,
        peak_rss_kb: peak,
    }
}

fn bench_index_map(
    fixtures: &Path,
    site: &str,
    index_html: &Path,
    known_pages: &[String],
) -> ScenarioResult {
    let seed = index_html.to_str().expect("utf-8 path");
    let args = ["index", "map", seed, "--max", "20"];
    let out = run_measured(&args);
    let keys: Vec<String> = map_urls(&out.stdout)
        .iter()
        .filter_map(|u| to_gold_key(u, fixtures))
        .collect();
    let (precision, recall) = precision_recall(&keys, known_pages);
    let (lat, peak) = latency_and_rss(&args);
    ScenarioResult {
        scenario: "index_map".into(),
        site: site.into(),
        queries_evaluated: 1,
        mean_precision: precision,
        mean_recall: recall,
        mean_ndcg_at_5: None, // map discovers URLs; it does not rank them — REG-1's "explicitly
        // absent, not omitted" convention, not a fabricated score.
        median_latency_ms: median_ms(lat.clone()),
        latency_samples_ms: lat,
        peak_rss_kb: peak,
    }
}

/// Median-of-5 wall-clock + peak RSS across those same 5 runs, per REGRESSION-PLAN.md's
/// single-seed ban ("one random control is not a control").
fn latency_and_rss(args: &[&str]) -> (Vec<f64>, u64) {
    let mut lat = Vec::with_capacity(5);
    let mut peak = 0u64;
    for _ in 0..5 {
        let out = run_measured(args);
        lat.push(out.elapsed.as_secs_f64() * 1000.0);
        peak = peak.max(out.peak_rss_kb);
    }
    (lat, peak)
}

// ─────────────────────────────────────────────────────────────────────────────
// Host provenance
// ─────────────────────────────────────────────────────────────────────────────

fn host_info() -> Value {
    let cpu_model = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("model name"))
                .and_then(|l| l.split(':').nth(1))
                .map(|s| s.trim().to_string())
        })
        .unwrap_or_else(|| "unknown".into());
    let logical_cpus = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(1);
    let rustc_version = Command::new("rustc")
        .arg("--version")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into());
    serde_json::json!({
        "cpu_model": cpu_model,
        "logical_cpus": logical_cpus,
        "rustc_version": rustc_version,
        "webfold_bin": webfold_bin().display().to_string(),
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// main
// ─────────────────────────────────────────────────────────────────────────────

fn main() {
    let fixtures = fixtures_root();
    let gold_path = fixtures.join("gold.json");
    let gold_text = std::fs::read_to_string(&gold_path)
        .unwrap_or_else(|e| panic!("could not read {gold_path:?}: {e} — run `python3 scripts/gen_dev_search_bench_fixtures.py` first"));
    let gold: Value = serde_json::from_str(&gold_text)
        .unwrap_or_else(|e| panic!("could not parse {gold_path:?}: {e}"));

    let mut sites: Vec<String> = gold["sites"]
        .as_object()
        .expect("gold.json .sites")
        .keys()
        .cloned()
        .collect();
    sites.sort();

    let all_queries = gold["queries"].as_array().expect("gold.json .queries");

    let mut results = Vec::new();
    for site in &sites {
        let site_dir = fixtures.join(site);
        let index_html = site_dir.join("index.html");
        let known_pages: Vec<String> = gold["sites"][site]["pages"]
            .as_object()
            .unwrap_or_else(|| panic!("gold.json .sites.{site}.pages missing"))
            .keys()
            .cloned()
            .collect();
        let site_queries: Vec<GoldQuery> = all_queries
            .iter()
            .filter(|q| q["site"].as_str() == Some(site.as_str()))
            .map(|q| GoldQuery {
                query: q["query"].as_str().expect("query string").to_string(),
                relevant: q["relevant"]
                    .as_array()
                    .expect("relevant array")
                    .iter()
                    .map(|v| v.as_str().expect("relevant entry string").to_string())
                    .collect(),
            })
            .collect();
        assert!(
            !site_queries.is_empty(),
            "gold.json has no queries for site {site:?}"
        );

        eprintln!("[{site}] search ...");
        results.push(bench_top_search(&fixtures, site, &site_dir, &site_queries));
        eprintln!("[{site}] index search ...");
        results.push(bench_index_search(
            &fixtures,
            site,
            &index_html,
            &site_queries,
        ));
        eprintln!("[{site}] index map ...");
        results.push(bench_index_map(&fixtures, site, &index_html, &known_pages));
    }

    let generated_at = chrono::Utc::now().to_rfc3339();
    let date = chrono::Utc::now().format("%Y-%m-%d").to_string();

    let report = serde_json::json!({
        "generated_at": generated_at,
        "host": host_info(),
        "fixtures_root": fixtures.display().to_string(),
        "sites": sites,
        "scenarios": results,
    });

    let results_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("bench/results");
    std::fs::create_dir_all(&results_dir).expect("create bench/results");
    let json_path = results_dir.join(format!("dev-search-bench-{date}.json"));
    std::fs::write(&json_path, serde_json::to_string_pretty(&report).unwrap())
        .unwrap_or_else(|e| panic!("write {json_path:?}: {e}"));

    let md_path = results_dir.join(format!("dev-search-bench-{date}.md"));
    std::fs::write(&md_path, render_markdown(&report))
        .unwrap_or_else(|e| panic!("write {md_path:?}: {e}"));

    println!("wrote {}", json_path.display());
    println!("wrote {}", md_path.display());
    for r in &results {
        println!(
            "{:>12} {:<12} P={:.2} R={:.2} nDCG@5={} median={:.2}ms peakRSS={}kB",
            r.scenario,
            r.site,
            r.mean_precision,
            r.mean_recall,
            r.mean_ndcg_at_5
                .map(|v| format!("{v:.2}"))
                .unwrap_or_else(|| "n/a".into()),
            r.median_latency_ms,
            r.peak_rss_kb,
        );
    }
}

fn render_markdown(report: &Value) -> String {
    let mut out = String::new();
    out.push_str("# dev-search-bench\n\n");
    out.push_str(&format!(
        "Generated: {} · CPU: {} ({} logical) · {}\n\n",
        report["generated_at"].as_str().unwrap_or(""),
        report["host"]["cpu_model"].as_str().unwrap_or(""),
        report["host"]["logical_cpus"],
        report["host"]["rustc_version"].as_str().unwrap_or(""),
    ));
    out.push_str(
        "Offline, dev-runnable bench for webfold's `search` and `map` primitives (the \
         Firecrawl-parity gap named in `webfold-bench`'s REGRESSION-PLAN.md — scrape is covered \
         by the `firecrawl_maxun` lane there; crawl by `webfold index crawl`). Every row below \
         is one real subprocess run of the actual `webfold` CLI binary against the fixture \
         corpus in `bench/dev-search-bench/fixtures/`, scored against `fixtures/gold.json`. No \
         mocks, no reimplemented search/map — see this file's own module doc comment for the \
         exact functions wired.\n\n",
    );
    out.push_str(
        "| Scenario | Site | Queries | Precision | Recall | nDCG@5 | Median latency | Peak RSS | Baseline |\n\
         |---|---|---:|---:|---:|---:|---:|---:|---|\n",
    );
    for r in report["scenarios"].as_array().unwrap() {
        let ndcg = r["mean_ndcg_at_5"]
            .as_f64()
            .map(|v| format!("{v:.2}"))
            .unwrap_or_else(|| "n/a (unranked)".into());
        out.push_str(&format!(
            "| {} | {} | {} | {:.2} | {:.2} | {} | {:.2} ms | {} kB | self (no comparable dev-runnable offline Firecrawl search/map lane exists) |\n",
            r["scenario"].as_str().unwrap_or(""),
            r["site"].as_str().unwrap_or(""),
            r["queries_evaluated"],
            r["mean_precision"].as_f64().unwrap_or(0.0),
            r["mean_recall"].as_f64().unwrap_or(0.0),
            ndcg,
            r["median_latency_ms"].as_f64().unwrap_or(0.0),
            r["peak_rss_kb"],
        ));
    }
    out.push_str(
        "\n*Baseline*: no offline, dev-runnable, saved-fixture Firecrawl `search`/`map` lane \
         exists to compare against (Firecrawl's search/map are hosted-API-only) — this is a \
         REG-1-style explicit scope statement, not an omitted column. Latency is the median of \
         5 subprocess runs of one representative query per site; RSS is the peak `VmRSS` \
         sampled every 200µs across those same 5 runs (see `dev_search_bench.rs`'s \
         `run_measured` doc comment for the small-workload sampling caveat this implies).\n",
    );
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Mutation control 3's target (`tools/webfold/dev_search_bench_mutants.sh`): the gold
    /// comparator must reject a page that isn't in the relevant set. A mutant that makes
    /// `is_relevant` always return `true` — "accept a miss as a hit" — must turn this RED.
    #[test]
    fn comparator_rejects_a_known_miss() {
        let relevant = vec!["gearhaven/boots.html".to_string()];
        assert!(!is_relevant("gearhaven/tents.html", &relevant));
        assert!(is_relevant("gearhaven/boots.html", &relevant));
    }

    #[test]
    fn precision_recall_on_one_hit_one_miss() {
        let returned = vec!["a".to_string(), "b".to_string()];
        let relevant = vec!["a".to_string()];
        let (p, r) = precision_recall(&returned, &relevant);
        assert!((p - 0.5).abs() < 1e-9);
        assert!((r - 1.0).abs() < 1e-9);
    }

    #[test]
    fn ndcg_rewards_relevant_result_ranked_first() {
        let relevant = vec!["a".to_string()];
        let first = ndcg_at_5(&["a".to_string(), "b".to_string()], &relevant);
        let second = ndcg_at_5(&["b".to_string(), "a".to_string()], &relevant);
        assert!(
            (first - 1.0).abs() < 1e-9,
            "perfect ranking should score 1.0"
        );
        assert!(second < first, "worse ranking must score lower");
    }

    #[test]
    fn to_gold_key_strips_fixtures_root() {
        let root = Path::new("/tmp/fixtures");
        assert_eq!(
            to_gold_key("file:///tmp/fixtures/gearhaven/boots.html", root),
            Some("gearhaven/boots.html".to_string())
        );
        assert_eq!(to_gold_key("https://example.com/x", root), None);
    }
}
