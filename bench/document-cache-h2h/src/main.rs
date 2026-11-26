//! Track D: streaming-fold cache for webfold::document.
//!
//! The contract this bench measures:
//!   - cold_first  = the cost of one `DocumentCache::convert` call on a brand-new cache.
//!                  This includes BLAKE3(content) + the format dispatch + the lift
//!                  (zip-open, XML stream, write cells into the hashtrinity::Table).
//!   - warm_per    = the cost of one `DocumentCache::convert` call after the lift has run
//!                  once. The cache hits; the render streams Markdown chunks to the Write
//!                  sink. No zip, no XML, no parser.
//!   - cold_baseline = the cost of one `convert_bytes` call (no fold, no cache). The
//!                   Track B number on the same fixture.
//!   - peak_rss_kib = peak resident-set size from /proc/self/statm during the warm run.
//!                   Lower is better when the warm path is meant to dominate.
//!
//! The streaming law says: lift the seed once, read each contact by coordinate. The cache
//! hits and misses are recorded directly from the `DocumentCache` after each run, so the
//! JSON is auditable end-to-end.

use serde_json::json;
use std::env;
use std::fs;
use std::hint::black_box;
use std::io::{BufWriter, Read, Write};
use std::path::PathBuf;
use std::time::Instant;

/// Streaming-format fixtures. Same corpus as Track B but narrowed to the three formats the
/// streaming fold lifts in O(1)-coord form (CSV/DOCX/XLSX); the other formats fall back to
/// the rendered-String cache path and are reported separately if needed.
const FIXTURES: &[&str] = &[
    "csv/sheet.csv",
    "csv/handmade-quoted.csv",
    "csv/handmade-semicolon.csv",
    "csv/handmade-utf16.csv",
    "xlsx/sheet.xlsx",
    "xlsx/handmade-merged.xlsx",
    "docx/text.docx",
    "docx/handmade-rich.docx",
    "docx/handmade-numbering.docx",
    "docx/handmade-ole.docx",
    "docx/handmade-altpath.docx",
    "docx/handmade-strict.docx",
    "docx/handmade-manyrefs.docx",
    "docx/handmade-math.docx",
    "docx/handmade-blockstyle.docx",
    "docx/handmade-outline.docx",
    "docx/handmade-tables.docx",
];

fn option(args: &[String], name: &str, fallback: &str) -> String {
    args.windows(2)
        .find(|pair| pair[0] == name)
        .map_or_else(|| fallback.to_owned(), |pair| pair[1].clone())
}

fn median(values: &mut Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values[values.len() / 2]
}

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

fn hex32(bytes: &[u8; 32]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(64);
    for &b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

fn blake3_32(bytes: &[u8]) -> [u8; 32] {
    hashtrinity::crypto::blake3::blake3(bytes)
}

fn run() -> Result<(), String> {
    let args: Vec<String> = env::args().collect();
    let root = PathBuf::from(option(
        &args,
        "--fixtures",
        "/tmp/webfold-upstreams/anydoc/tests/fixtures",
    ));
    let out = PathBuf::from(option(&args, "--out", "document-cache-h2h.json"));
    let warmup: usize = option(&args, "--warmup", "2").parse().map_err(|e| format!("warmup: {e}"))?;
    let samples: usize = option(&args, "--samples", "7").parse().map_err(|e| format!("samples: {e}"))?;
    let iterations: usize = option(&args, "--iterations", "200").parse().map_err(|e| format!("iterations: {e}"))?;
    if samples == 0 || iterations == 0 {
        return Err("samples and iterations must be positive".into());
    }

    let mut rows = Vec::new();

    for rel in FIXTURES {
        let path = root.join(rel);
        let ext = match path.extension().and_then(|e| e.to_str()) {
            Some(e) => e.to_string(),
            None => {
                rows.push(json!({"fixture": rel, "status": "missing extension"}));
                continue;
            }
        };
        let bytes = match fs::read(&path) {
            Ok(b) => b,
            Err(e) => {
                rows.push(json!({"fixture": rel, "status": format!("read error: {e}")}));
                continue;
            }
        };
        let input_sha256 = hex32(&blake3_32(&bytes));
        let bytes_len = bytes.len();

        // ── Baseline: convert_bytes, no fold. Each call re-parses. This is the
        //    "no-cache" condition; it is the same code path Track B measured.
        let baseline = measure_baseline(&ext, &bytes, warmup, samples)?;

        // ── Streaming fold: DocumentCache. cold_first is one call on a fresh cache (a
        //    lift + cache insert). warm_per_call amortises `iterations` calls on the
        //    SAME cache; the first warms, the rest are pure hits.
        let (cold_first_us, warm_med_us, warm_min_us, peak_rss_kib, hits, misses) =
            measure_cached(&ext, &bytes, warmup, samples, iterations)?;

        let mi_b = bytes_len as f64 / (1024.0 * 1024.0);
        let warm_throughput = if warm_med_us > 0.0 {
            mi_b / (warm_med_us / 1e6)
        } else {
            0.0
        };

        eprintln!(
            "{rel:38} cold_baseline={cb:>8.1}us cold_cached={cc:>8.1}us warm_per={wm:>8.1}us peak_rss={p:>5}KiB hits={h} misses={m}",
            rel = rel,
            cb = baseline.cold_first_us,
            cc = cold_first_us,
            wm = warm_med_us,
            p = peak_rss_kib,
            h = hits,
            m = misses,
        );

        rows.push(json!({
            "fixture": rel,
            "input_sha256": input_sha256,
            "input_bytes": bytes_len,
            "baseline": {
                "cold_first_us": baseline.cold_first_us,
                "warm_med_us": baseline.warm_median_us,
                "warm_min_us": baseline.warm_min_us,
            },
            "cached": {
                "cold_first_us": cold_first_us,
                "warm_med_us": warm_med_us,
                "warm_min_us": warm_min_us,
                "warm_throughput_mib_s": warm_throughput,
                "peak_rss_kib": peak_rss_kib,
                "hits": hits,
                "misses": misses,
            },
        }));
    }

    let report = json!({
        "corpus": root,
        "warmup": warmup,
        "samples": samples,
        "iterations": iterations,
        "cold_definition": "single call on a fresh DocumentCache: lift + render",
        "warm_definition": "per-call median over N>1 calls on the same warm cache (cache hits dominate)",
        "baseline_definition": "convert_bytes with no fold; per-call median over N calls",
        "peak_rss_definition": "peak resident-set size from /proc/self/statm during the cached run",
        "rows": rows,
    });
    fs::write(&out, serde_json::to_vec_pretty(&report).map_err(|e| e.to_string())?)
        .map_err(|e| e.to_string())?;
    println!("{}", out.display());
    Ok(())
}

struct Baseline {
    cold_first_us: f64,
    warm_median_us: f64,
    warm_min_us: f64,
}

fn measure_baseline(ext: &str, bytes: &[u8], warmup: usize, samples: usize) -> Result<Baseline, String> {
    let mut cold_samples: Vec<f64> = Vec::new();
    let mut warm_samples: Vec<f64> = Vec::new();
    let mut warm_min = f64::INFINITY;

    // Cold: one convert_bytes call per sample, each on a fresh state.
    for round in 0..(warmup + samples) {
        let start = Instant::now();
        let s = webfold::document::convert_bytes(ext, black_box(bytes))?;
        let elapsed = start.elapsed().as_secs_f64() * 1e6;
        black_box(&s);
        if round >= warmup {
            cold_samples.push(elapsed);
        }
    }

    // Warm baseline: re-call convert_bytes (no fold) to get a comparable per-call median.
    for round in 0..(warmup + samples) {
        let start = Instant::now();
        let s = webfold::document::convert_bytes(ext, black_box(bytes))?;
        let elapsed = start.elapsed().as_secs_f64() * 1e6;
        black_box(&s);
        if round >= warmup {
            warm_samples.push(elapsed);
            warm_min = warm_min.min(elapsed);
        }
    }

    Ok(Baseline {
        cold_first_us: median(&mut cold_samples),
        warm_median_us: median(&mut warm_samples),
        warm_min_us: warm_min,
    })
}

/// The cache's numeric slot key. Webfold's DocumentCache keys entries by a u64 identity
/// (a hit also requires equal source bytes and format), so a stable content hash of the
/// document gives each document its own slot and makes the warm rounds hit it.
fn identity(bytes: &[u8]) -> u64 {
    // FNV-1a, 64-bit: no dependency, stable across runs.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn measure_cached(
    ext: &str,
    bytes: &[u8],
    warmup: usize,
    samples: usize,
    iterations: usize,
) -> Result<(f64, f64, f64, u64, u64, u64), String> {
    // Cold: 1 convert per sample on a fresh cache.
    let mut cold_samples: Vec<f64> = Vec::new();
    let mut peak = read_rss_kib();
    for _round in 0..(warmup + samples) {
        let mut cache = webfold::document::DocumentCache::new();
        let mut sink = BufWriter::new(Vec::with_capacity(64 * 1024));
        let start = Instant::now();
        cache.convert(identity(bytes), ext, black_box(bytes), &mut sink)?;
        let elapsed = start.elapsed().as_secs_f64() * 1e6;
        if _round >= warmup {
            cold_samples.push(elapsed);
        }
        peak = peak.max(read_rss_kib());
    }
    let cold_first_us = median(&mut cold_samples);

    // Warm: prime the cache once, then measure N>1 calls on the warm cache. The first
    // call lifts; the remaining N-1 are O(1) cache hits. We discard the lift from the
    // median, so warm_med_us is the per-call cost when the cache dominates.
    let mut warm_samples: Vec<f64> = Vec::new();
    let mut warm_min = f64::INFINITY;
    let mut final_hits = 0u64;
    let mut final_misses = 0u64;
    for _round in 0..(warmup + samples) {
        let mut cache = webfold::document::DocumentCache::new();
        // Prime: one cold lift, not measured.
        let mut prime_sink = BufWriter::new(Vec::with_capacity(64 * 1024));
        cache.convert(identity(bytes), ext, black_box(bytes), &mut prime_sink)?;
        let pre_hits = cache.hits();
        let pre_misses = cache.misses();
        // Warm: iterations-1 cache hits.
        let mut sink = BufWriter::new(Vec::with_capacity(64 * 1024));
        let start = Instant::now();
        for _ in 0..iterations.saturating_sub(1) {
            cache.convert(identity(bytes), ext, black_box(bytes), &mut sink)?;
        }
        let elapsed = start.elapsed().as_secs_f64() * 1e6 / iterations.saturating_sub(1).max(1) as f64;
        if _round >= warmup {
            warm_samples.push(elapsed);
            warm_min = warm_min.min(elapsed);
            final_hits = cache.hits() - pre_hits;
            final_misses = cache.misses() - pre_misses;
        }
        peak = peak.max(read_rss_kib());
    }

    Ok((cold_first_us, median(&mut warm_samples), warm_min, peak, final_hits, final_misses))
}

fn main() {
    if let Err(err) = run() {
        eprintln!("{err}");
        std::process::exit(1);
    }
}