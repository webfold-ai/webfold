//! Track F.8 — webfold vs OpenSERP, in-process parser latency.
//!
//! Compares `webfold::serp::normalize` (Rust, in-process) against
//! `bench-openserp` (Go, in-process) on the same fixture bytes from
//! karust/openserp's testdata. Apples-to-apples: both are warm-runtime
//! measurements, no subprocess startup. The webfold_cli subprocess
//! deployment is a separate deployment shape and is captured in
//! `raw/perf/webfold-serp-perf.jsonl`.
//!
//! Run: `cargo run --release -- <openserp-upstream-root> <output.jsonl>`

use serde_json::json;
use std::fs;
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;

const ENGINES: &[&str] = &["baidu", "bing", "duckduckgo", "ecosia", "google", "yandex"];
const BASE_URLS: &[(&str, &str)] = &[
    ("baidu", "https://www.baidu.com/"),
    ("bing", "https://www.bing.com/"),
    ("duckduckgo", "https://duckduckgo.com/"),
    ("ecosia", "https://www.ecosia.org/"),
    ("google", "https://www.google.com/"),
    ("yandex", "https://yandex.com/"),
];

fn base_for(engine: &str) -> &'static str {
    BASE_URLS
        .iter()
        .find(|(e, _)| *e == engine)
        .map(|(_, b)| *b)
        .unwrap_or("https://serp.invalid/")
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let root = PathBuf::from(args.get(1).cloned().unwrap_or_else(||
        "/home/ctown/projects/.agent-work/webfold-competitive/openserp/upstream".to_string()));
    let out = PathBuf::from(args.get(2).cloned().unwrap_or_else(||
        "serp-vs-openserp.json".to_string()));

    let mut rows = Vec::new();
    let mut total_bytes = 0u64;
    let mut total_ns = 0u64;

    for engine in ENGINES {
        let testdir = root.join(engine).join("testdata");
        if !testdir.exists() {
            eprintln!("skip {} (no testdata)", engine);
            continue;
        }
        let entries = fs::read_dir(&testdir).map_err(|e| e.to_string())?;
        let mut paths: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("html"))
            .collect();
        paths.sort();
        let base = base_for(engine);
        for path in paths {
            let html = fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let bytes_len = html.len();
            // Warm once
            let _ = webfold::serp::normalize(engine, &html, base);
            // Three timed repeats
            let mut ns_per_call = Vec::new();
            let mut last_count = 0usize;
            let mut last_class = String::new();
            for _ in 0..3 {
                let t = Instant::now();
                let resp = webfold::serp::normalize(engine, black_box(&html), base)
                    .map_err(|e| e.to_string())?;
                ns_per_call.push(t.elapsed().as_nanos() as u64);
                last_count = resp.results.len();
                last_class = resp.classification;
            }
            let min_ns = *ns_per_call.iter().min().unwrap();
            total_bytes += bytes_len as u64;
            total_ns += min_ns;
            eprintln!(
                "{:<10} {:<30} bytes={:>8} min_ns={:>10} class={:<10} results={}",
                engine,
                path.file_name().unwrap().to_string_lossy(),
                bytes_len,
                min_ns,
                last_class,
                last_count,
            );
            rows.push(json!({
                "engine": engine,
                "fixture": path.file_name().unwrap().to_string_lossy(),
                "bytes": bytes_len,
                "wall_ns": ns_per_call,
                "min_ns": min_ns,
                "classification": last_class,
                "result_count": last_count,
            }));
        }
    }

    let total_secs = total_ns as f64 / 1e9;
    let report = json!({
        "webfold_release_binary": "/home/ctown/.cache/cargo-target/release/webfold",
        "openserp_upstream_root": root,
        "configurations": [
            "webfold_in_process: webfold::serp::normalize(engine, html, base)",
            "openserp_in_process: bench-openserp invokes openserp.ParseHTML(io.Reader)"
        ],
        "comparison_kind": "warm-runtime in-process parser call; no subprocess startup on either side",
        "total_fixtures": rows.len(),
        "total_bytes": total_bytes,
        "total_min_wall_secs_if_sequential": total_secs,
        "aggregate_throughput_mib_per_sec": (total_bytes as f64 / 1024.0 / 1024.0) / total_secs.max(1e-9),
        "rows": rows,
    });
    fs::write(&out, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    println!("{}", out.display());
    Ok(())
}
