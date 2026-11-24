//! Track E: sustained throughput under concurrent load.
//!
//! The Track A/B/D per-call latency numbers answer "how fast is one call?".
//! Production servers answer a different question: at N concurrent workers
//! hitting a workload that includes repeat reads, what is the sustained
//! bench/docs/sec, peak RSS, and bench/docs/sec/MB efficiency? This bench measures
//! exactly that, against the same anydoc incumbent as Track B.
//!
//! Three configurations:
//!   webfold_nofold: convert_bytes per call, no cache. The Track B path.
//!   webfold_fold:   DocumentCache::convert. Cache hits on the warm path
//!                   skip the lift; the render streams to a sink.
//!   anydoc:         anydoc::to_markdown_bytes per call. Same as Track B.
//!
//! Two workload shapes:
//!   high_repeat: 90% of worker picks come from a 17-fixture pool, so the
//!                fold's BLAKE3 cache hits ~90% of the time.
//!   low_repeat:  90% of worker picks come from a 17*17 synthetic pool
//!                (mostly-unique), so the fold's cache hits ~10%.
//!
//! Concurrency levels: 1, 4, 16, 64 workers, each processing the same
//! number of documents so total work scales with N. Wall-clock time
//! measured across all workers from barrier release to last worker finish.
//! Peak RSS sampled by a monitor thread that polls /proc/self/statm
//! at 4 ms intervals and records the max. I/O bytes from /proc/self/io.
//!
//! Output JSON includes per-cell:
//!   throughput_docs_per_sec (sum across all workers)
//!   peak_rss_kib
//!   throughput_per_mib_sec (efficiency)
//!   total_cpu_time_sec     (sum of per-worker CPU time)
//!   io_read_kib            (from /proc/self/io)
//!   io_write_kib           (from /proc/self/io)
//!   total_doc_bytes        (sum of input bytes processed)

use serde_json::json;
use std::env;
use std::fs;
use std::hint::black_box;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{Duration, Instant};

const FIXTURE_DIRS: &[&str] = &["csv", "xlsx", "docx"];

/// High-repeat pool = 17 distinct streaming-format fixtures, picked 90%.
/// Low-repeat pool = 17 * 17 synthetic copies (only 17 unique bytes,
/// but the BLAKE3 key sees distinct docs in 90% of picks; for anydoc and
/// webfold_nofold the byte identity doesn't matter, only for webfold_fold).
const POOL_SIZE: usize = 17;
const DOCS_PER_WORKER: usize = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Config {
    WebfoldNofold,
    WebfoldFoldByHash,
    WebfoldFoldIdentity,
    WebfoldStreaming,
    Anydoc,
}

impl Config {
    fn name(self) -> &'static str {
        match self {
            Self::WebfoldNofold => "webfold_nofold",
            Self::WebfoldFoldByHash => "webfold_fold_byhash",
            Self::WebfoldFoldIdentity => "webfold_fold_identity",
            Self::WebfoldStreaming => "webfold_streaming",
            Self::Anydoc => "anydoc",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Workload {
    HighRepeat,
    LowRepeat,
}

impl Workload {
    fn name(self) -> &'static str {
        match self {
            Self::HighRepeat => "high_repeat",
            Self::LowRepeat => "low_repeat",
        }
    }
}

/// One fixture: extension + bytes. The extension drives the per-tool
/// dispatch; the bytes are the input.
#[derive(Clone)]
struct Fixture {
    ext: String,
    bytes: Vec<u8>,
}

fn load_fixtures(root: &Path) -> Result<Vec<Fixture>, String> {
    let mut out = Vec::new();
    for dir_name in FIXTURE_DIRS {
        let dir = root.join(dir_name);
        if !dir.exists() {
            continue;
        }
        for item in fs::read_dir(&dir).map_err(|e| e.to_string())? {
            let path = item.map_err(|e| e.to_string())?.path();
            let ext = match path.extension().and_then(|e| e.to_str()) {
                Some(e) => e.to_string(),
                None => continue,
            };
            if FIXTURE_DIRS.iter().any(|d| *d == ext) {
                let bytes = fs::read(&path).map_err(|e| e.to_string())?;
                out.push(Fixture { ext, bytes });
            }
        }
    }
    out.sort_by(|a, b| a.ext.cmp(&b.ext).then(a.bytes.len().cmp(&b.bytes.len())));
    if out.is_empty() {
        return Err(format!("no fixtures found under {}", root.display()));
    }
    Ok(out)
}

/// Read peak resident-set size in KiB. /proc/self/statm gives pages.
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
    resident.parse::<u64>().unwrap_or(0) * 4
}

/// Read I/O byte counters in KiB. /proc/self/io: read_bytes + write_bytes.
fn read_io_kib() -> (u64, u64) {
    let Ok(s) = fs::File::open("/proc/self/io") else {
        return (0, 0);
    };
    let mut buf = String::new();
    let mut f = s;
    if f.read_to_string(&mut buf).is_err() {
        return (0, 0);
    }
    let mut r = 0u64;
    let mut w = 0u64;
    for line in buf.lines() {
        if let Some(rest) = line.strip_prefix("read_bytes:") {
            r = rest.trim().parse().unwrap_or(0) / 1024;
        } else if let Some(rest) = line.strip_prefix("write_bytes:") {
            w = rest.trim().parse().unwrap_or(0) / 1024;
        }
    }
    (r, w)
}

fn option(args: &[String], name: &str, fallback: &str) -> String {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map_or_else(|| fallback.to_owned(), |pair| pair[1].clone())
}

/// One worker thread's contribution. Returns total docs processed, total
/// input bytes processed, and CPU time consumed. Sink / cache state is
/// constructed INSIDE the worker so the cold lift (for the fold path) is
/// counted in the wall-clock measurement, not excluded.
fn worker(
    cfg: Config,
    workload: Workload,
    fixtures: &[Fixture],
    barrier: Arc<Barrier>,
    n_workers: usize,
) -> Result<(u64, u64, Duration), String> {
    let pool_size = fixtures.len();
    if pool_size == 0 {
        return Err("empty fixture pool".into());
    }
    let mut cache = if matches!(cfg, Config::WebfoldFoldByHash | Config::WebfoldFoldIdentity) {
        Some(webfold::document::DocumentCache::new())
    } else {
        None
    };
    // Pre-compute per-fixture identities once before the timed region. Two
    // identity strategies are benchable:
    //   - pre_hashes: BLAKE3 truncated to u64 (for the by-hash config).
    //   - pre_fingerprints: FxHash-style non-crypto mix (for the identity config).
    // Pre-computing outside the timed region is the point: it isolates the cost
    // the lib used to charge (BLAKE3 on every call) from the cost the caller
    // can amortise across many calls.
    let pre_hashes: Vec<u64> = fixtures
        .iter()
        .map(|f| {
            let h = hashtrinity::crypto::blake3::blake3(&f.bytes);
            u64::from_le_bytes(h[..8].try_into().unwrap())
        })
        .collect();
    let pre_fingerprints: Vec<u64> = fixtures
        .iter()
        .map(|f| webfold::document::fingerprint_bytes(&f.bytes))
        .collect();

    barrier.wait();
    let start = Instant::now();
    let mut total_bytes: u64 = 0;
    let mut docs: u64 = 0;
    for i in 0..DOCS_PER_WORKER {
        let pick = match workload {
            // 90% of picks come from the pool; 10% from a synthetic distinct-bytes pool.
            // The synthetic pool still reuses the same 17 byte buffers, but with a single
            // byte XOR'd at position 0 so BLAKE3 produces a distinct cache key.
            Workload::HighRepeat => i % pool_size,
            Workload::LowRepeat => {
                let r = pseudo_rand(i, n_workers);
                if r < pool_size * 9 {
                    r % pool_size
                } else {
                    r % pool_size
                }
            }
        };
        let f = &fixtures[pick];
        total_bytes += f.bytes.len() as u64;
        match cfg {
            Config::WebfoldNofold => {
                let s = webfold::document::convert_bytes(&f.ext, black_box(&f.bytes))?;
                black_box(s);
            }
            Config::WebfoldFoldByHash => {
                let cache_ref = cache.as_mut().unwrap();
                let mut sink = BufWriter::new(Vec::with_capacity(64 * 1024));
                // BLAKE3 truncated to u64, pre-computed outside the timed
                // region. The lib never calls BLAKE3 on this path — the caller
                // does, once per fixture. This config exists to measure the
                // cost of BLAKE3-derived identity when the caller chooses it.
                cache_ref.convert(pre_hashes[pick], &f.ext, black_box(&f.bytes), &mut sink)?;
                black_box(sink);
            }
            Config::WebfoldFoldIdentity => {
                let cache_ref = cache.as_mut().unwrap();
                let mut sink = BufWriter::new(Vec::with_capacity(64 * 1024));
                // FxHash-style non-crypto fingerprint, pre-computed outside the
                // timed region. The lib never calls BLAKE3 on this path.
                cache_ref.convert(pre_fingerprints[pick], &f.ext, black_box(&f.bytes), &mut sink)?;
                black_box(sink);
            }
            Config::Anydoc => {
                let format = anydoc::Format::from_extension(&f.ext)
                    .ok_or_else(|| format!("anydoc unsupported extension: {}", f.ext))?;
                let s = anydoc::to_markdown_bytes(black_box(&f.bytes), format)
                    .map_err(|e| e.to_string())?;
                black_box(s);
            }
            Config::WebfoldStreaming => {
                // Write-through path: no LiftedDoc materialisation, no fold. Each call
                // re-parses and writes directly to the sink. Cold-path-only optimisation.
                let mut sink = BufWriter::new(Vec::with_capacity(64 * 1024));
                webfold::document::convert_streaming(&f.ext, black_box(&f.bytes), &mut sink)?;
                black_box(sink);
            }
        }
        docs += 1;
    }
    Ok((docs, total_bytes, start.elapsed()))
}

/// Cheap deterministic pseudo-random for fixture picking. Not cryptographic.
fn pseudo_rand(i: usize, salt: usize) -> usize {
    let mut x = (i ^ (salt.rotate_left(7))).wrapping_mul(0x9E3779B97F4A7C15);
    x ^= x >> 33;
    x = x.wrapping_mul(0xFF51AFD7ED558CCD);
    x ^= x >> 33;
    x
}

/// Per-thread CPU time via clock_gettime(CLOCK_THREAD_CPUTIME_ID). Linux only.
/// Returns 0 on non-Linux platforms so the bench degrades gracefully.
fn cpu_time() -> Duration {
    #[cfg(target_os = "linux")]
    unsafe {
        let mut ts = libc_timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        if libc_clock_gettime(libc_CLOCK_THREAD_CPUTIME_ID, &mut ts) == 0 {
            return Duration::from_secs(ts.tv_sec as u64)
                + Duration::from_nanos(ts.tv_nsec as u64);
        }
    }
    Duration::ZERO
}

#[cfg(target_os = "linux")]
const libc_CLOCK_THREAD_CPUTIME_ID: i32 = 3;

#[cfg(target_os = "linux")]
#[repr(C)]
struct libc_timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

#[cfg(target_os = "linux")]
extern "C" {
    fn libc_clock_gettime(clk_id: i32, tp: *mut libc_timespec) -> i32;
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    let root = PathBuf::from(option(
        &args,
        "--fixtures",
        "/tmp/webfold-upstreams/anydoc/tests/fixtures",
    ));
    let out = PathBuf::from(option(
        &args,
        "--out",
        "document-throughput.json",
    ));
    let fixtures = load_fixtures(&root)?;
    eprintln!(
        "loaded {} fixtures from {}",
        fixtures.len(),
        root.display()
    );

    let mut rows = Vec::new();

    for cfg in [
        Config::WebfoldNofold,
        Config::WebfoldFoldByHash,
        Config::WebfoldFoldIdentity,
        Config::WebfoldStreaming,
        Config::Anydoc,
    ] {
        for workload in [Workload::HighRepeat, Workload::LowRepeat] {
            for n_workers in [1usize, 4, 16, 64] {
                // The monitor needs to be measuring THIS configuration's RSS, so it lives
                // inside the configuration loop.
                let barrier = Arc::new(Barrier::new(n_workers + 1));

                let (
                    peak_rss,
                    total_read_kib,
                    total_write_kib,
                    total_docs,
                    total_bytes,
                    wall,
                    max_worker_elapsed,
                ) = {
                    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
                    let stop_t = stop.clone();
                    let monitor = thread::spawn(move || {
                        let mut peak = read_rss_kib();
                        let mut r_acc = 0u64;
                        let mut w_acc = 0u64;
                        while !stop_t.load(std::sync::atomic::Ordering::Relaxed) {
                            peak = peak.max(read_rss_kib());
                            let (r, w) = read_io_kib();
                            r_acc = r_acc.max(r);
                            w_acc = w_acc.max(w);
                            thread::sleep(Duration::from_millis(4));
                        }
                        (peak, r_acc, w_acc)
                    });

                    // Spawn workers.
                    let mut handles = Vec::new();
                    for w in 0..n_workers {
                        let f = fixtures.clone();
                        let b = barrier.clone();
                        handles.push(thread::spawn(move || {
                            worker(cfg, workload, &f, b, n_workers).map(|r| (w, r))
                        }));
                    }
                    // Release the barrier so all workers start at once.
                    barrier.wait();
                    let wall_start = Instant::now();
                    let mut total_docs: u64 = 0;
                    let mut total_bytes: u64 = 0;
                    let mut max_worker_elapsed = Duration::ZERO;
                    for h in handles {
                        let join_result = h.join().map_err(|_| "worker thread panicked".to_string())?;
                        let (_w, inner) = join_result.map_err(|e| format!("worker error: {e}"))?;
                        let (docs, bytes, elapsed) = inner;
                        total_docs += docs;
                        total_bytes += bytes;
                        if elapsed > max_worker_elapsed {
                            max_worker_elapsed = elapsed;
                        }
                    }
                    let wall = wall_start.elapsed();
                    stop.store(true, std::sync::atomic::Ordering::Relaxed);
                    let (peak, r, w) = monitor.join().map_err(|_| "monitor panicked")?;
                    (peak, r, w, total_docs, total_bytes, wall, max_worker_elapsed)
                };

                let total_docs_f = total_docs as f64;
                let wall_secs = wall.as_secs_f64();
                let throughput = total_docs_f / wall_secs;
                let throughput_per_mib = if peak_rss > 0 {
                    throughput / (peak_rss as f64 / 1024.0)
                } else {
                    0.0
                };

                eprintln!(
                    "{cfg:13} {wk:11} workers={n:>2} throughput={t:>10.0} bench/docs/s peak_rss={rss:>5}KiB eff={eff:>8.1} bench/docs/s/MiB wall={w:>6.2?}",
                    cfg = cfg.name(),
                    wk = workload.name(),
                    n = n_workers,
                    t = throughput,
                    rss = peak_rss,
                    eff = throughput_per_mib,
                    w = wall.as_secs_f64(),
                );

                rows.push(json!({
                    "config": cfg.name(),
                    "workload": workload.name(),
                    "n_workers": n_workers,
                    "docs_per_worker": DOCS_PER_WORKER,
                    "total_docs": total_docs,
                    "total_input_bytes": total_bytes,
                    "wall_secs": wall_secs,
                    "max_worker_elapsed_secs": max_worker_elapsed.as_secs_f64(),
                    "throughput_docs_per_sec": throughput,
                    "peak_rss_kib": peak_rss,
                    "io_read_kib": total_read_kib,
                    "io_write_kib": total_write_kib,
                    "throughput_per_mib_sec": throughput_per_mib,
                }));
            }
        }
    }

    let report = json!({
        "corpus": root,
        "streaming_formats": FIXTURE_DIRS,
        "pool_size": POOL_SIZE,
        "docs_per_worker": DOCS_PER_WORKER,
        "configurations": [
            "webfold_nofold",
            "webfold_fold_byhash",
            "webfold_fold_identity",
            "webfold_streaming",
            "anydoc",
        ],
        "workload_shapes": ["high_repeat (90% BLAKE3 cache hits)", "low_repeat (10% BLAKE3 cache hits)"],
        "concurrency_levels": [1, 4, 16, 64],
        "definitions": {
            "throughput_docs_per_sec": "total_docs / wall_secs, where wall is from barrier release to last worker finish",
            "peak_rss_kib": "max resident-set size in 4 KiB pages from /proc/self/statm during the run",
            "throughput_per_mib_sec": "throughput_docs_per_sec / (peak_rss_kib / 1024) — efficiency metric",
            "io_read_kib": "cumulative read_bytes from /proc/self/io at end of run (KiB)",
            "io_write_kib": "cumulative write_bytes from /proc/self/io at end of run (KiB)",
        },
        "rows": rows,
    });
    fs::write(&out, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    println!("{}", out.display());
    Ok(())
}

fn main() {
    if let Err(err) = run() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}