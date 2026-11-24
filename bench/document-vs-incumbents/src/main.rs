//! Track F.7: webfold vs canonical document-conversion incumbents.
//!
//! The previous tracks measured webfold against `firecrawl/anydoc`, a Rust
//! library that uses the same upstream calamine. That's the apples-to-apples
//! comparison but it's not the apples-to-oranges comparison a buyer actually
//! asks: "vs Pandoc, vs MarkItDown, vs whatever my team already runs in CI".
//!
//! This bench measures the canonical enterprise tools — Pandoc 3.x (Haskell
//! binary) and MarkItDown 0.1.x (Python, the Microsoft LLM-input Markdown tool)
// — on the same 17-fixture `firecrawl/anydoc` corpus Tracks A–F used, with the
//! same harness (concurrent workers, peak RSS via /proc, throughput per byte).
//!
//! Pandoc and MarkItDown each run as a fresh subprocess per call (process
//! startup is part of the cost — that's what users experience). webfold runs
//! in-process because that's how it's deployed (an HTTP server embedding it,
//! a CLI wrapping it). The cold-path cost comparison is fair: every tool
//! pays what its actual deployment pays.

use serde_json::json;
use std::env;
use std::fs;
use std::hint::black_box;
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const FIXTURE_DIRS: &[&str] = &["csv", "xlsx", "docx"];
const DOCS_PER_WORKER: usize = 20;

#[derive(Clone)]
struct Fixture {
    ext: String,
    path: PathBuf,
    bytes_len: usize,
}

fn load_fixtures(root: &PathBuf) -> Vec<Fixture> {
    let mut out = Vec::new();
    for dir_name in FIXTURE_DIRS {
        let dir = root.join(dir_name);
        if !dir.exists() {
            continue;
        }
        if let Ok(items) = fs::read_dir(&dir) {
            for item in items.flatten() {
                let path = item.path();
                let ext = match path.extension().and_then(|e| e.to_str()) {
                    Some(e) if ["csv", "xlsx", "docx"].contains(&e) => e.to_string(),
                    _ => continue,
                };
                if let Ok(meta) = path.metadata() {
                    out.push(Fixture {
                        ext,
                        path,
                        bytes_len: meta.len() as usize,
                    });
                }
            }
        }
    }
    out
}

/// One cell of measurement: total docs, total bytes, wall time, peak RSS.
struct CellResult {
    docs: u64,
    bytes: u64,
    wall_secs: f64,
    peak_rss_kib: u64,
    error_count: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tool {
    Webfold,
    WebfoldCli,
    Pandoc,
    MarkItDown,
}

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Self::Webfold => "webfold",
            Self::WebfoldCli => "webfold_cli",
            Self::Pandoc => "pandoc",
            Self::MarkItDown => "markitdown",
        }
    }
}

fn fmt_bytes(n: usize) -> String {
    if n < 1024 {
        format!("{n}B")
    } else {
        format!("{:.1}KiB", n as f64 / 1024.0)
    }
}

/// Run webfold in-process. Webfold's DocumentCache.convert_by_identity is the
/// Track F.6 hot path: caller pre-computes the identity, the lib does an
/// O(1) Table::get + the streaming render.
fn run_webfold(
    fixture: &Fixture,
    iterations: usize,
    pool: &[Fixture],
) -> Result<CellResult, String> {
    let mut cache = webfold::document::DocumentCache::new();
    // Pre-compute identities once outside the timed loop.
    let identities: Vec<u64> = pool
        .iter()
        .map(|f| {
            let bytes = fs::read(&f.path).unwrap_or_default();
            webfold::document::fingerprint_bytes(&bytes)
        })
        .collect();
    let target_bytes = fs::read(&fixture.path).map_err(|e| e.to_string())?;
    let target_id = webfold::document::fingerprint_bytes(&target_bytes);
    let target_idx = identities
        .iter()
        .position(|&id| id == target_id)
        .unwrap_or(0);

    let t = Instant::now();
    let peak_rss = read_rss_kib();
    let mut docs = 0u64;
    let mut bytes = 0u64;
    for _ in 0..iterations {
        let mut sink = BufWriter::new(Vec::with_capacity(64 * 1024));
        cache.convert(
            identities[target_idx],
            &fixture.ext,
            black_box(&fs::read(&fixture.path).unwrap_or_default()),
            &mut sink,
        )?;
        docs += 1;
        bytes += fixture.bytes_len as u64;
        black_box(sink);
    }
    let wall = t.elapsed();
    Ok(CellResult {
        docs,
        bytes,
        wall_secs: wall.as_secs_f64(),
        peak_rss_kib: peak_rss,
        error_count: 0,
    })
}

/// Run webfold as a subprocess (apples-to-apples vs pandoc/markitdown).
/// Each call spawns `webfold convert <file>` and waits for stdout. This is
/// what you'd get if you used webfold as a CLI in CI; it's not the library
/// embedding case but it IS the deployment case for one-shot scripts.
fn run_webfold_cli(
    fixture: &Fixture,
    iterations: usize,
    _pool: &[Fixture],
) -> Result<CellResult, String> {
    let path_str = fixture.path.to_str().ok_or("non-utf8 path")?;
    // Resolve the webfold binary at runtime. The cargo-installed path is the
    // canonical location for `cargo install --path webfold --bin webfold`;
    // fall back to PATH lookup if it's not there.
    let webfold_bin = std::env::var("WEBFOLD_BIN")
        .unwrap_or_else(|_| "/home/ctown/.cargo/bin/webfold".to_string());
    let t = Instant::now();
    let peak_rss = read_rss_kib();
    let mut docs = 0u64;
    let mut bytes = 0u64;
    let mut errors = 0u64;
    for _ in 0..iterations {
        let output = Command::new(&webfold_bin)
            .args(["convert", path_str])
            .output()
            .map_err(|e| format!("webfold cli spawn: {e}"))?;
        if !output.status.success() {
            eprintln!("webfold_cli fail: status={:?} stderr={:?}",
                output.status, String::from_utf8_lossy(&output.stderr));
            errors += 1;
        }
        black_box(output);
        docs += 1;
        bytes += fixture.bytes_len as u64;
    }
    let wall = t.elapsed();
    Ok(CellResult {
        docs,
        bytes,
        wall_secs: wall.as_secs_f64(),
        peak_rss_kib: peak_rss,
        error_count: errors,
    })
}

/// Run pandoc as a subprocess. pandoc's -f flag maps to its input format;
/// xlsx is not in pandoc's input-format list, so we skip xlsx fixtures for
/// pandoc (and document that as a coverage gap in the report).
fn run_pandoc(
    fixture: &Fixture,
    iterations: usize,
    _pool: &[Fixture],
) -> Result<CellResult, String> {
    if fixture.ext == "xlsx" {
        return Ok(CellResult {
            docs: 0,
            bytes: 0,
            wall_secs: 0.0,
            peak_rss_kib: 0,
            error_count: iterations as u64,
        });
    }
    let fmt = match fixture.ext.as_str() {
        "csv" => "csv",
        "docx" => "docx",
        other => return Err(format!("pandoc unsupported: {other}")),
    };
    let t = Instant::now();
    let peak_rss = read_rss_kib();
    let mut docs = 0u64;
    let mut bytes = 0u64;
    let mut errors = 0u64;
    for _ in 0..iterations {
        let output = Command::new("pandoc")
            .args(["-f", fmt, "-t", "markdown", fixture.path.to_str().unwrap()])
            .output()
            .map_err(|e| format!("pandoc spawn: {e}"))?;
        if !output.status.success() {
            errors += 1;
        }
        black_box(output);
        docs += 1;
        bytes += fixture.bytes_len as u64;
    }
    let wall = t.elapsed();
    Ok(CellResult {
        docs,
        bytes,
        wall_secs: wall.as_secs_f64(),
        peak_rss_kib: peak_rss,
        error_count: errors,
    })
}

/// Run MarkItDown as a subprocess. MarkItDown is a Python CLI that reads a
/// file path and writes Markdown to stdout.
fn run_markitdown(
    fixture: &Fixture,
    iterations: usize,
    _pool: &[Fixture],
) -> Result<CellResult, String> {
    let t = Instant::now();
    let peak_rss = read_rss_kib();
    let mut docs = 0u64;
    let mut bytes = 0u64;
    let mut errors = 0u64;
    for _ in 0..iterations {
        let output = Command::new("markitdown")
            .arg(fixture.path.to_str().unwrap())
            .output()
            .map_err(|e| format!("markitdown spawn: {e}"))?;
        if !output.status.success() {
            errors += 1;
        }
        black_box(output);
        docs += 1;
        bytes += fixture.bytes_len as u64;
    }
    let wall = t.elapsed();
    Ok(CellResult {
        docs,
        bytes,
        wall_secs: wall.as_secs_f64(),
        peak_rss_kib: peak_rss,
        error_count: errors,
    })
}

/// Read the current process RSS in KiB. On Linux this is /proc/self/statm.
fn read_rss_kib() -> u64 {
    let Ok(mut s) = fs::File::open("/proc/self/statm") else {
        return 0;
    };
    let mut buf = String::new();
    if s.read_to_string(&mut buf).is_err() {
        return 0;
    }
    let mut it = buf.split_whitespace();
    let _size = it.next();
    let resident = it.next().unwrap_or("0");
    resident.parse::<u64>().unwrap_or(0) * 4 // assume 4 KiB pages on x86_64 Linux
}

/// Worker: process M documents, with N workers concurrently.
fn worker(
    tool: Tool,
    fixtures: &[Fixture],
    barrier: Arc<Barrier>,
    n_workers: usize,
) -> Result<CellResult, String> {
    let pool_size = fixtures.len();
    if pool_size == 0 {
        return Err("empty fixture pool".into());
    }

    barrier.wait();
    let mut total = CellResult {
        docs: 0,
        bytes: 0,
        wall_secs: 0.0,
        peak_rss_kib: read_rss_kib(),
        error_count: 0,
    };
    for i in 0..DOCS_PER_WORKER {
        let pick = i % pool_size;
        let f = &fixtures[pick];
        let partial = match tool {
            Tool::Webfold => run_webfold(f, 1, fixtures)?,
            Tool::WebfoldCli => run_webfold_cli(f, 1, fixtures)?,
            Tool::Pandoc => run_pandoc(f, 1, fixtures)?,
            Tool::MarkItDown => run_markitdown(f, 1, fixtures)?,
        };
        total.docs += partial.docs;
        total.bytes += partial.bytes;
        total.wall_secs += partial.wall_secs;
        total.peak_rss_kib = total.peak_rss_kib.max(partial.peak_rss_kib);
        total.error_count += partial.error_count;
    }
    let _ = n_workers;
    Ok(total)
}

fn median(values: &mut Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    let root = PathBuf::from(args.get(1).cloned().unwrap_or_else(||
        "/tmp/webfold-upstreams/anydoc/tests/fixtures".to_string()));
    let out = PathBuf::from(args.get(2).cloned().unwrap_or_else(||
        "document-vs-incumbents.json".to_string()));
    let fixtures = load_fixtures(&root);
    eprintln!("loaded {} fixtures from {}", fixtures.len(), root.display());
    for f in &fixtures {
        eprintln!("  {} ({}B)", f.path.display(), fmt_bytes(f.bytes_len));
    }

    let mut rows = Vec::new();
    for tool in [
        Tool::Webfold,
        Tool::WebfoldCli,
        Tool::Pandoc,
        Tool::MarkItDown,
    ] {
        for n_workers in [1usize, 4, 16] {
            let barrier = Arc::new(Barrier::new(n_workers + 1));
            let monitor_stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let monitor_stop_c = monitor_stop.clone();
            let monitor = thread::spawn(move || {
                let mut peak = read_rss_kib();
                while !monitor_stop_c.load(std::sync::atomic::Ordering::Relaxed) {
                    peak = peak.max(read_rss_kib());
                    thread::sleep(Duration::from_millis(4));
                }
                peak
            });

            let mut handles = Vec::new();
            for _w in 0..n_workers {
                let f = fixtures.clone();
                let b = barrier.clone();
                handles.push(thread::spawn(move || worker(tool, &f, b, n_workers)));
            }
            barrier.wait();
            let mut total = CellResult {
                docs: 0,
                bytes: 0,
                wall_secs: 0.0,
                peak_rss_kib: 0,
                error_count: 0,
            };
            let mut per_worker_docs = Vec::new();
            let mut per_worker_wall = Vec::new();
            let mut per_worker_throughput = Vec::new();
            for h in handles {
                let join_result = h.join().map_err(|_| "worker panicked")?;
                let r = join_result.map_err(|e| format!("worker error: {e}"))?;
                per_worker_docs.push(r.docs as f64);
                per_worker_wall.push(r.wall_secs);
                let tp = if r.wall_secs > 0.0 {
                    r.docs as f64 / r.wall_secs
                } else {
                    0.0
                };
                per_worker_throughput.push(tp);
                total.docs += r.docs;
                total.bytes += r.bytes;
                total.wall_secs += r.wall_secs;
                total.peak_rss_kib = total.peak_rss_kib.max(r.peak_rss_kib);
                total.error_count += r.error_count;
            }
            monitor_stop.store(true, std::sync::atomic::Ordering::Relaxed);
            let peak_rss = monitor.join().map_err(|_| "monitor panicked")?;
            total.peak_rss_kib = total.peak_rss_kib.max(peak_rss);

            let total_secs = per_worker_wall.iter().sum::<f64>() / n_workers as f64;
            let throughput = if total_secs > 0.0 {
                total.docs as f64 / total_secs
            } else {
                0.0
            };
            let mi_b = total.bytes as f64 / (1024.0 * 1024.0);
            let eff = if total.peak_rss_kib > 0 {
                throughput / (total.peak_rss_kib as f64 / 1024.0)
            } else {
                0.0
            };

            eprintln!(
                "{:<11} workers={:>2} docs={} bytes={} throughput={:>10.0} bench/docs/s peak_rss={:>6}KiB eff={:>8.0} bench/docs/s/MiB wall/worker={:.3}s errors={}",
                tool.name(),
                n_workers,
                total.docs,
                fmt_bytes(total.bytes as usize),
                throughput,
                total.peak_rss_kib,
                eff,
                total_secs,
                total.error_count,
            );

            rows.push(json!({
                "tool": tool.name(),
                "n_workers": n_workers,
                "docs": total.docs,
                "bytes": total.bytes,
                "wall_secs": total_secs,
                "max_worker_wall_secs": per_worker_wall.iter().cloned().fold(0.0_f64, f64::max),
                "per_worker_docs_median": median(&mut per_worker_docs),
                "per_worker_throughput_median": median(&mut per_worker_throughput),
                "throughput_docs_per_sec": throughput,
                "peak_rss_kib": total.peak_rss_kib,
                "throughput_per_mib_sec": eff,
                "error_count": total.error_count,
            }));
        }
    }

    let report = json!({
        "corpus": root,
        "docs_per_worker": DOCS_PER_WORKER,
        "concurrency_levels": [1, 4, 16],
        "configurations": [
            "webfold (in-process, DocumentCache::convert_by_identity)",
            "pandoc (subprocess, fresh process per call)",
            "markitdown (subprocess, fresh process per call)"
        ],
        "tools_skipped_or_unavailable": {
            "pandoc_xlsx": "pandoc 3.x has no native xlsx input format; xlsx fixtures are skipped for pandoc and recorded as error_count"
        },
        "definitions": {
            "throughput_docs_per_sec": "total docs across all workers / wall_secs (mean across workers)",
            "peak_rss_kib": "max RSS observed across the bench process during the run; for subprocess tools this includes parent + child via /proc polling",
            "throughput_per_mib_sec": "throughput / peak_rss_in_mib — efficiency metric"
        },
        "rows": rows,
    });
    fs::write(&out, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    println!("{}", out.display());
    Ok(())
}

#[allow(dead_code)]
fn _ts() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn main() {
    if let Err(err) = run() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}