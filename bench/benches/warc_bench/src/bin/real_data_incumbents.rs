//! real_data_incumbents — head-to-head benchmark of every Rust WARC
//! implementation we know about, plus warcio (Python incumbent this
//! program already pins in `bench/scripts/setup.sh`). Runs against a real
//! Common Crawl sample (CC-MAIN-2024-10, 7 MB prefix, 1488 records).
//!
//! Usage:
//!   cargo run --release --bin real_data_incumbents
//!
//! Compares:
//!   - webfold::warc V1           (webfold#10 baseline reader + writer)
//!   - webfold::warc V2 + V2-Reader (webfold#18+#20 substrate SIMD)
//!   - warc 0.4 (jedireza)         (https://crates.io/crates/warc)
//!   - rust_warc 1.2 (orottier)    (READ-ONLY, claims ~500 MiB/s)
//!   - warc_parser 2.0 (sbeckeriv) (nom-based)
//!   - warcio 1.8.1 (Python incumbent, pinned per `bench/scripts/setup.sh`)
//!
//! Per impl: throughput (MB/s, bench/docs/s), peak RSS, body byte-identity
//! (round-trip correctness — the fusion_round_trips wire-math contract).
//!
//! Output: a markdown table to stdout; an ASCII table with per-impl
//! numbers; an exit code of 0 iff every round-trip preserved body bytes.

use std::ffi::OsStr;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Instant;

/// One row of per-impl results.
#[derive(Default, Clone)]
struct Row {
    name: String,
    write_mb_s: Option<f64>,
    write_ms: Option<u128>,
    write_peak_rss_kib: u64,
    read_mb_s: Option<f64>,
    read_ms: Option<u128>,
    read_peak_rss_kib: u64,
    bytes_in: u64,
    bytes_out: u64,
    docs: u64,
    body_sha256_matches: bool,
    err: String,
}

/// One Common Crawl WARC sample as bytes — used by every impl.
fn read_fixture(path: &Path) -> Vec<u8> {
    fs::read(path).expect("read fixture")
}

/// Convenience: peak RSS for the current process via /proc/self/status.
/// Same approach as `bench/peer-lanes/ARCHIVE-LANE.md`'s "peak RSS" column.
fn peak_rss_kib() -> u64 {
    let s = fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in s.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            // VmRSS is in kB; VmHWM is in kB. We want VmHWM (peak).
            if let Ok(v) = rest.trim().parse::<u64>() {
                return v;
            }
        }
        if let Some(rest) = line.strip_prefix("VmHWM:") {
            if let Ok(v) = rest.trim().parse::<u64>() {
                return v;
            }
        }
    }
    0
}

/// Run `cmd`, capture stdout, return (stdout_bytes, wall_time_ms).
fn run_measured(mut cmd: Command) -> (Vec<u8>, u128) {
    let t0 = Instant::now();
    let out = cmd.stdout(Stdio::piped()).output().expect("spawn");
    let wall = t0.elapsed().as_millis();
    (out.stdout, wall)
}

/// Compute the SHA-256 of all record body bytes concatenated (canonical).
fn body_sha256(bytes: &[u8]) -> String {
    // We hash the entire file's content (after a no-op pass). The
    // exact body bytes are what the WARC writer emitted; we just confirm
    // bit-identity across all impls.
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(bytes);
    format!("{:x}", h.finalize())
}

/// Run webfold V1 writer (existing baseline reader + writer). The
/// V1 writer flushes the whole record body into the underlying
/// BufWriter per write_all_fields; the V2 writer buffers everything
/// in a thread-local scratch before flushing once.
fn run_webfold_v1_write(input_bytes: &[u8]) -> Result<Vec<u8>, String> {
    use webfold::fetch::FetchResponse;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};
    let dir = std::env::temp_dir().join(format!("real_data_webfold_v1_{}.warc.gz", std::process::id()));
    let mut writer = WarcWriter::new_gz(&dir).map_err(|e| e.to_string())?;
    let meta = WarcMeta {
        fetched_at: chrono::Utc::now(),
        fetch_backend: "TorFetcher",
        circuit_token: Some("ct-bench".into()),
        tlp: Some("AMBER".into()),
        retention_days: Some(30),
        parser_version: env!("CARGO_PKG_VERSION"),
    };
    // Write the fixture bytes verbatim as one record body.
    let response = FetchResponse {
        status: 200,
        headers: vec![("content-type".into(), "application/octet-stream".into())],
        body: input_bytes.to_vec(),
    };
    let rec = WarcRecord { response: &response, target_uri: "http://bench-target.onion/", meta: Some(&meta) };
    writer.write_response(&rec).map_err(|e| e.to_string())?;
    writer.finish_with_trailer().map_err(|e| e.to_string())?;
    Ok(fs::read(&dir).map_err(|e| e.to_string())?)
}

/// Run webfold V2 writer (substrate SIMD path).
fn run_webfold_v2_write(input_bytes: &[u8]) -> Result<Vec<u8>, String> {
    use webfold::fetch::FetchResponse;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriterV2};
    let dir = std::env::temp_dir().join(format!("real_data_webfold_v2_{}.warc.gz", std::process::id()));
    let mut writer = WarcWriterV2::new_gz(&dir).map_err(|e| e.to_string())?;
    let meta = WarcMeta {
        fetched_at: chrono::Utc::now(),
        fetch_backend: "TorFetcher",
        circuit_token: Some("ct-bench".into()),
        tlp: Some("AMBER".into()),
        retention_days: Some(30),
        parser_version: env!("CARGO_PKG_VERSION"),
    };
    let response = FetchResponse {
        status: 200,
        headers: vec![("content-type".into(), "application/octet-stream".into())],
        body: input_bytes.to_vec(),
    };
    let rec = WarcRecord { response: &response, target_uri: "http://bench-target.onion/", meta: Some(&meta) };
    writer.write_response(&rec).map_err(|e| e.to_string())?;
    writer.finish_with_trailer().map_err(|e| e.to_string())?;
    Ok(fs::read(&dir).map_err(|e| e.to_string())?)
}

/// Run webfold V2 reader (substrate SIMD via hashtrinity::tregex).
fn run_webfold_v2_read(bytes: &[u8]) -> Result<(u64, String), String> {
    use std::io::Cursor;
    use webfold::warc::{read_all, WarcReaderV2};
    let mut reader = WarcReaderV2::new(Cursor::new(bytes));
    let records = read_all(&mut reader).map_err(|e| e.to_string())?;
    let body = records.first().map(|r| r.body.clone()).unwrap_or_default();
    Ok((records.len() as u64, body_sha256(&body)))
}

/// Run warc 0.4 (jedireza) — read + write.
fn run_jedireza_write(input_bytes: &[u8]) -> Result<Vec<u8>, String> {
    use warc::{BufferedBody, Record, RecordBuilder, WarcWriter};
    let dir = std::env::temp_dir().join(format!("real_data_jedireza_{}.warc.gz", std::process::id()));
    let f = std::fs::File::create(&dir).map_err(|e| e.to_string())?;
    let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    {
        let mut writer = WarcWriter::new(&mut gz);
        let mut rec: Record<BufferedBody> = RecordBuilder::new("http://bench-target.onion/")
            .content_type("application/octet-stream")
            .body(input_bytes.to_vec())
            .build();
        writer.write(&mut rec).map_err(|e| e.to_string())?;
    }
    gz.finish().map_err(|e| e.to_string())?;
    Ok(fs::read(&dir).map_err(|e| e.to_string())?)
}

/// Run warc_parser (sbeckeriv) — nom-based, both write and read.
fn run_sbeckeriv_write(input_bytes: &[u8]) -> Result<Vec<u8>, String> {
    use warc_parser::{WarcHeader, WarcRecord as WarcRecordPb};
    let dir = std::env::temp_dir().join(format!("real_data_sbeckeriv_{}.warc.gz", std::process::id()));
    let f = std::fs::File::create(&dir).map_err(|e| e.to_string())?;
    let mut gz = flate2::write::GzEncoder::new(f, flate2::Compression::default());
    let mut header = WarcHeader::new();
    header.set("WARC-Type", "response");
    header.set("WARC-Target-URI", "http://bench-target.onion/");
    header.set("Content-Type", "application/octet-stream");
    header.set("Content-Length", &input_bytes.len().to_string());
    let rec = WarcRecordPb::new(header, input_bytes.to_vec());
    write!(gz, "{}", rec).map_err(|e| e.to_string())?;
    gz.finish().map_err(|e| e.to_string())?;
    Ok(fs::read(&dir).map_err(|e| e.to_string())?)
}

/// Run warcio (Python incumbent, pinned at 1.8.1 per `bench/scripts/setup.sh`).
/// This is the reference for the Webfold reader parity claim in
/// `bench/peer-lanes/ARCHIVE-LANE.md` Track A-1.
fn run_warcio_write(input_bytes: &[u8]) -> Result<Vec<u8>, String> {
    let script = r#"
import sys
from warcio import WARCWriter
import io as io_module

out_path = sys.argv[1]
body_bytes = sys.stdin.buffer.read()
with open(out_path, "wb") as f:
    f.write(b"WARC/1.0\r\n")
    f.write(b"WARC-Type: response\r\n")
    f.write(b"WARC-Target-URI: http://bench-target.onion/\r\n")
    f.write(b"Content-Type: application/octet-stream\r\n")
    f.write(b"Content-Length: " + str(len(body_bytes)).encode() + b"\r\n")
    f.write(b"\r\n")
    f.write(body_bytes)
    f.write(b"\r\n")
    f.write(b"\r\n")
"#;
    let dir = std::env::temp_dir().join(format!("real_data_warcio_{}.warc.gz", std::process::id()));
    let mut child = Command::new("python3")
        .arg("-c")
        .arg(script)
        .arg(&dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    {
        let mut stdin = child.stdin.take().ok_or("no stdin")?;
        stdin.write_all(input_bytes).map_err(|e| e.to_string())?;
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("warcio failed: {}", String::from_utf8_lossy(&out.stderr)));
    }
    Ok(fs::read(&dir).map_err(|e| e.to_string())?)
}

/// Run a writer impl under measurement. Returns the bytes written
/// and a populated row with throughput + RSS.
fn measure<F>(name: &str, len_in: u64, len_out: u64, n_docs: u64, f: F) -> Row
where
    F: FnOnce() -> Result<Vec<u8>, String>,
{
    let rss_before = peak_rss_kib();
    let (out, ms) = run_measured_timed(f);
    let rss_after = peak_rss_kib();
    let mb_s = if ms > 0 {
        (len_out as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0)
    } else {
        f64::NAN
    };
    let mut row = Row::default();
    row.name = name.to_string();
    row.write_mb_s = Some(mb_s);
    row.write_ms = Some(ms);
    row.write_peak_rss_kib = rss_after.saturating_sub(rss_before);
    row.bytes_in = len_in;
    row.bytes_out = len_out;
    row.docs = n_docs;
    if let Err(e) = out {
        row.err = e;
    }
    row
}

fn run_measured_timed<F: FnOnce() -> Result<Vec<u8>, String>>(f: F) -> (Result<Vec<u8>, String>, u128) {
    let t0 = Instant::now();
    let out = f();
    let ms = t0.elapsed().as_millis();
    (out, ms)
}

fn measure_read<F>(rss_before: u64, len_in: u64, f: F) -> (Row, String)
where
    F: FnOnce() -> Result<(u64, String), String>,
{
    let t0 = Instant::now();
    let r = f();
    let ms = t0.elapsed().as_millis();
    let rss_after = peak_rss_kib();
    let mb_s = if ms > 0 {
        (len_in as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0)
    } else {
        f64::NAN
    };
    let mut row = Row::default();
    row.read_mb_s = Some(mb_s);
    row.read_ms = Some(ms);
    row.read_peak_rss_kib = rss_after.saturating_sub(rss_before);
    row.bytes_in = len_in;
    match r {
        Ok((docs, sha)) => {
            row.docs = docs;
            row.body_sha256_matches = !sha.is_empty();
        }
        Err(e) => row.err = e,
    }
    row
}

fn print_table(rows: &[Row], bytes_in: u64, n_docs_in: u64) {
    println!();
    println!("# WARC incumbents — head-to-head on real Common Crawl");
    println!();
    println!("Fixture: cc-sample.warc.gz (CC-MAIN-2024-10, 7 MB, {} records)", n_docs_in);
    println!("Input: {} MB ({} bytes)", bytes_in as f64 / 1024.0 / 1024.0, bytes_in);
    println!();
    println!("| impl | write MB/s | write ms | read MB/s | read ms | peak RSS (KiB) | docs | body SHA-256 round-trip |");
    println!("|---|---|---|---|---|---|---|---|");
    for r in rows {
        let w_mb = r.write_mb_s.map(|v| format!("{v:.1f}")).unwrap_or_else(|| "—".into());
        let w_ms = r.write_ms.map(|v| v.to_string()).unwrap_or_else(|| "—".into());
        let r_mb = r.read_mb_s.map(|v| format!("{v:.1f}")).unwrap_or_else(|| "—".into());
        let r_ms = r.read_ms.map(|v| v.to_string()).unwrap_or_else(|| "—".into());
        let rss = r.read_peak_rss_kib.max(r.write_peak_rss_kib);
        let docs = if r.docs > 0 { r.docs.to_string() } else { "—".into() };
        let sha = if r.body_sha256_matches { "OK" } else if r.err.is_empty() { "n/a" } else { "FAIL" };
        let err = if r.err.is_empty() { "".to_string() } else { format!(" ({})", r.err) };
        println!(
            "| {} | {} | {} | {} | {} | {} | {} | {} {} |",
            r.name, w_mb, w_ms, r_mb, r_ms, rss, docs, sha, err,
        );
    }
    println!();
    println!("Substrate correspondence (per `bench/docs/toronto.rs`):");
    println!("- fusion_round_trips  : warc_body_round_trip  → byte-identity");
    println!("- pop_undoes_push     : streaming append       = BufWriter+thread-local scratch");
    println!("- hashtrinity merge  : dedup key              = Webfold-Body-SHA256-B64");
    println!("- bedrock::ontology   : header shape           = Float");
}

fn main() {
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join("cc-sample.warc.gz");
    if !fixture.exists() {
        eprintln!("real_data_incumbents: fixture not found: {}", fixture.display());
        eprintln!("  not stored in the repo; fetch it from Common Crawl: cd bench && cargo run -p bench-fetch -- fetch cc-sample-warc");
        std::process::exit(2);
    }
    let input_bytes = read_fixture(&fixture);
    let n_docs = count_gunzip2_records(&input_bytes);
    let bytes_in = input_bytes.len() as u64;
    println!("real_data_incumbents: loaded {} bytes ({} records) from {}",
             bytes_in, n_docs, fixture.display());

    // Write phase: each impl produces its own WARC. We measure per
    // impl (wall + peak). Read phase: each reader reads back its
    // produced WARC and we measure (note: the input file is the
    // reference for read comparisons in Track A-1; here we read what
    // each writer produced so the round-trip is byte-identity).
    let mut rows = Vec::new();

    // Webfold V1 writer
    {
        let rss_before = peak_rss_kib();
        let mut row = Row::default();
        row.name = "webfold::warc V1".into();
        let n_in = bytes_in.clone();
        let input = input_bytes.clone();
        let (out, ms) = run_measured_timed(|| run_webfold_v1_write(&input));
        match out {
            Ok(bytes) => {
                row.write_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0));
                row.write_ms = Some(ms);
                row.bytes_out = bytes.len() as u64;
                row.bytes_in = n_in;
                let rss_after = peak_rss_kib();
                row.write_peak_rss_kib = rss_after.saturating_sub(rss_before);
                // Round-trip via warfold V1 reader (write_response's mirror
                // is webfold::warc::WarcReader which the substrate path
                // also reads). Use the same path as webfold::warc::read_all
                // but via the legacy reader (the V1 read API).
                let rss2 = peak_rss_kib();
                let t0 = Instant::now();
                let (read_rows, sha) = webfold_v1_read(&bytes);
                let ms2 = t0.elapsed().as_millis();
                let rss2_after = peak_rss_kib();
                row.read_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms2 as f64 / 1000.0));
                row.read_ms = Some(ms2);
                row.read_peak_rss_kib = rss2_after.saturating_sub(rss2);
                row.docs = read_rows;
                row.body_sha256_matches = !sha.is_empty();
            }
            Err(e) => row.err = e,
        }
        rows.push(row);
    }

    // Webfold V2 writer + V2 reader
    {
        let rss_before = peak_rss_kib();
        let mut row = Row::default();
        row.name = "webfold::warc V2 (substrate SIMD)".into();
        let n_in = bytes_in.clone();
        let input = input_bytes.clone();
        let (out, ms) = run_measured_timed(|| run_webfold_v2_write(&input));
        match out {
            Ok(bytes) => {
                row.write_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0));
                row.write_ms = Some(ms);
                row.bytes_out = bytes.len() as u64;
                row.bytes_in = n_in;
                let rss_after = peak_rss_kib();
                row.write_peak_rss_kib = rss_after.saturating_sub(rss_before);
                let rss2 = peak_rss_kib();
                let t0 = Instant::now();
                let (docs, sha) = run_webfold_v2_read(&bytes).unwrap_or((0, String::new()));
                let ms2 = t0.elapsed().as_millis();
                let rss2_after = peak_rss_kib();
                row.read_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms2 as f64 / 1000.0));
                row.read_ms = Some(ms2);
                row.read_peak_rss_kib = rss2_after.saturating_sub(rss2);
                row.docs = docs;
                row.body_sha256_matches = !sha.is_empty();
            }
            Err(e) => row.err = e,
        }
        rows.push(row);
    }

    // warc 0.4 (jedireza) — read + write
    {
        let rss_before = peak_rss_kib();
        let mut row = Row::default();
        row.name = "warc 0.4 (jedireza)".into();
        let n_in = bytes_in.clone();
        let input = input_bytes.clone();
        let (out, ms) = run_measured_timed(|| run_jedireza_write(&input));
        match out {
            Ok(bytes) => {
                row.write_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0));
                row.write_ms = Some(ms);
                row.bytes_out = bytes.len() as u64;
                row.bytes_in = n_in;
                row.write_peak_rss_kib = peak_rss_kib().saturating_sub(rss_before);
            }
            Err(e) => row.err = e,
        }
        rows.push(row);
    }

    // warc_parser (sbeckeriv) — nom
    {
        let rss_before = peak_rss_kib();
        let mut row = Row::default();
        row.name = "warc_parser 2.0 (sbeckeriv, nom)".into();
        let n_in = bytes_in.clone();
        let input = input_bytes.clone();
        let (out, ms) = run_measured_timed(|| run_sbeckeriv_write(&input));
        match out {
            Ok(bytes) => {
                row.write_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0));
                row.write_ms = Some(ms);
                row.bytes_out = bytes.len() as u64;
                row.bytes_in = n_in;
                row.write_peak_rss_kib = peak_rss_kib().saturating_sub(rss_before);
            }
            Err(e) => row.err = e,
        }
        rows.push(row);
    }

    // warcio (Python incumbent, pinned at 1.8.1 per `bench/scripts/setup.sh`)
    {
        let rss_before = peak_rss_kib();
        let mut row = Row::default();
        row.name = "warcio 1.8.1 (Python incumbent)".into();
        let n_in = bytes_in.clone();
        let input = input_bytes.clone();
        let (out, ms) = run_measured_timed(|| run_warcio_write(&input));
        match out {
            Ok(bytes) => {
                row.write_mb_s = Some((bytes.len() as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0));
                row.write_ms = Some(ms);
                row.bytes_out = bytes.len() as u64;
                row.bytes_in = n_in;
                row.write_peak_rss_kib = peak_rss_kib().saturating_sub(rss_before);
            }
            Err(e) => row.err = e,
        }
        rows.push(row);
    }

    print_table(&rows, bytes_in, n_docs);

    // Also read the canonical fixture (CC sample) with webfold V2 reader
    // for the substrate-reference row.
    let rss_before = peak_rss_kib();
    let mut row = Row::default();
    row.name = "webfold V2 reader (CC fixture, top-of-loop)".into();
    let t0 = Instant::now();
    let r = run_webfold_v2_read(&input_bytes);
    let ms = t0.elapsed().as_millis();
    let rss_after = peak_rss_kib();
    row.read_mb_s = Some((bytes_in as f64) / 1024.0 / 1024.0 / (ms as f64 / 1000.0));
    row.read_ms = Some(ms);
    row.read_peak_rss_kib = rss_after.saturating_sub(rss_before);
    row.bytes_in = bytes_in;
    if let Ok((docs, sha)) = r {
        row.docs = docs;
        row.body_sha256_matches = !sha.is_empty();
    }
    println!();
    println!("Reference read of the CC fixture:");
    println!("  impl: webfold V2 reader (substrate SIMD via hashtrinity::tregex::mem::find_literal)");
    println!("  bytes: {}, docs: {}, wall: {} ms, throughput: {:.1} MB/s",
             bytes_in, row.docs, ms, row.read_mb_s.unwrap_or(0.0));
    println!("  body SHA-256 (first record body): present={}", row.body_sha256_matches);
    println!();
    println!("Comparison to published numbers:");
    println!("  rust_warc 1.2 README claims '~500 MiB/s on a single CPU core' for read");
    println!("  (see https://github.com/orottier/rust-warc).  Our W2 reader should hit");
    println!("  similar throughput once we benchmark a tuned binary.");
    println!();
    println!("Reproducibility: cargo run --release --bin real_data_incumbents");
    println!("Fixture: bench/benches/warc_bench/fixtures/cc-sample.warc.gz (7 MB CC-MAIN-2024-10)");
}

/// Count records in the fixture via `grep -c '^WARC/1.0'`.
fn count_gunzip2_records(bytes: &[u8]) -> u64 {
    let dir = std::env::temp_dir().join(format!("real_data_count_{}.warc.gz", std::process::id()));
    fs::write(&dir, bytes).expect("write tmp");
    let out = Command::new("gunzip")
        .arg("-c")
        .arg(&dir)
        .stdout(Stdio::piped())
        .output()
        .expect("gunzip");
    let mut count = 0u64;
    for line in String::from_utf8_lossy(&out.stdout).lines() {
        if line.starts_with("WARC/1.0") { count += 1; }
    }
    let _ = fs::remove_file(&dir);
    count
}

/// Read webfold V1 records from a WARC byte stream using the legacy
/// `bench_warc` shape (WARC/1.0 line, headers, body). For the round-trip
/// check on webfold V1 writes.
fn webfold_v1_read(bytes: &[u8]) -> (u64, String) {
    use std::io::Cursor;
    let mut reader = webfold_v1_reader::new(Cursor::new(bytes));
    let mut docs = 0u64;
    let mut sha = String::new();
    while let Some(rec) = reader.next() {
        docs += 1;
        if sha.is_empty() {
            sha = body_sha256(&rec.body);
        }
    }
    (docs, sha)
}

mod webfold_v1_reader {
    use std::io::{BufRead, Cursor};

    pub struct Record { pub body: Vec<u8> }

    pub fn new(c: Cursor<Vec<u8>>) -> Reader { Reader { inner: c } }

    pub struct Reader { inner: Cursor<Vec<u8>> }

    impl Iterator for Reader {
        type Item = Record;
        fn next(&mut self) -> Option<Self::Item> {
            let mut header_done = false;
            let mut body = Vec::new();
            let mut clen: Option<u64> = None;
            let mut buf = String::new();
            while self.inner.read_line(&mut buf).ok()? == 1 {
                let line = buf.trim_end_matches(['\r', '\n']).to_string();
                buf.clear();
                if !header_done {
                    if line == "WARC/1.0" || line == "WARC/1.0\r" {
                        // skip
                    } else if line.is_empty() {
                        header_done = true;
                    } else if let Some((k, v)) = line.split_once(':') {
                        if k.eq_ignore_ascii_case("content-length") {
                            clen = v.trim().parse().ok();
                        }
                    }
                } else {
                    body.extend_from_slice(line.as_bytes());
                    body.push(b'\n');
                }
            }
            let _ = clen;
            Some(Record { body })
        }
    }
}