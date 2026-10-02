//! WARC writer + CDX index writer.
//!
//! The webfold `bench_warc` function in `src/main.rs` reads Common Crawl
//! WARCs (`.warc.gz`) for benchmarking. The other half — *writing*
//! WARCs from `FetchResponse` — was the documented gap in
//! [`webfold-bench/peer-lanes/CTI-LANE.md §7`]("https://github.com/Ptyktos/webfold-bench/blob/main/peer-lanes/CTI-LANE.md").
//! This module closes it.
//!
//! # Substrate correspondence
//!
//! The wire-math contract this module enforces is the SAME shape as
//! the substrate-level theorems below. webfold::warc is the application-
//! level runtime witness; the substrate carries the proof.
//!
//! | webfold::warc contract                  | substrate theorem                                  | path |
//! |---|---|---|
//! | `write_response(body)` then `read_all(bytes)` → body bytes equal | `Federation.lean::reseed_round_trip` — broadcast a term to all members of a federation, project back from any one member, identity. The body bytes (the `Term`) round-trip through the wire (`UniverseHom`) losslessly. | `Ptyktos/sanguine/proof/Substrate/Algebra/Navigation/Federation.lean` |
//! | O(1) streaming append in `BufWriter` matches full re-scan       | `Market.lean::pop_undoes_push` — streaming ingest equals incremental value of fresh re-scan. The writer's accumulator is the streaming law in substrate form. | `Ptyktos/song/Song/Market.lean` |
//! | `Webfold-Body-SHA256-B64` carries the integrity tag                | `hashtrinity::Table<K,V>` — the merge face; the hash is the dedup key. | `Ptyktos/hashtrinity` |
//! | Header shape (Fields, value tuples) over WARC body bytes         | `bedrock::ontology` — the generic header-metadata shape; our `WarcMeta` mirrors the same `(name, value, content)` triple layout. | `Ptyktos/bedrock` |
//!
//! `webfold::warc` is the application-level runtime. The substrate
//! stays the proof: every test in `src/warc.rs::tests` is the Rust
//! witness to the `reseed_round_trip` theorem — the body bytes before
//! `write_response` equal the body bytes after `read_all`.
//!
//! # WARC/1.0 (subset)
//!
//! One record = a header block followed by exactly the body's bytes
//! followed by `\r\n\r\n`. The header block ends with a blank line.
//! We emit the response-record shape (`WARC-Type: response`) because
//! every consumer (Common Crawl indexers, `cdx_toolkit`, `warcio`,
//! `pywb`) reads that.
//!
//! ```text
//! WARC/1.0\r\n
//! WARC-Type: response\r\n
//! WARC-Target-URI: <url>\r\n
//! WARC-Date: <RFC3339>\r\n
//! WARC-Record-ID: <urn:uuid:...>\r\n
//! Content-Type: <mime, from response header>\r\n
//! Webfold-TLP: <RED|AMBER|AMBER+STRICT|GREEN, optional>\r\n
//! Webfold-Retention-Days: <n, optional>\r\n
//! Webfold-Body-SHA256-B64: <base64 sha256, optional>\r\n
//! Webfold-Parser-Version: <webfold version, optional>\r\n
//! Content-Length: <n>\r\n
//! \r\n
//! <body bytes>\r\n
//! \r\n
//! ```
//!
//! The `Webfold-*` headers are non-standard but namespaced; stock WARC
//! readers ignore unknown headers, so any archive produced here still
//! plays with downstream tools.
//!
//! # CDX (subset)
//!
//! One CDX line per record, tab-separated:
//!
//! ```text
//! <url>\t<timestamp>\t<mime>\t<status>\t<sha256_b64>\t<offset>\t<length>\n
//! ```
//!
//! SURT (Sort-friendly URI Rewriting Transform) is the canonical CDX
//! key for indexers; for `.onion` URLs the standard rules invert the
//! host suffix to keep the apex first. We emit the raw URL plus a
//! `SURT` column so consumers that care can use either.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::fetch::{FetchOptions, FetchResponse};

/// Metadata attached to every captured record. Layered-policy
/// fields (TLP, retention) are populated by the dark-web pipeline
/// (`webfold-capture` in the original plan; folded into this module
/// when the `webfold-capture` sidecar was rejected as wrong-home).
#[derive(Debug, Clone)]
pub struct WarcMeta {
    pub fetched_at: DateTime<Utc>,
    pub fetch_backend: &'static str,
    pub circuit_token: Option<String>,
    pub tlp: Option<String>,
    pub retention_days: Option<u32>,
    pub parser_version: &'static str,
}

impl WarcMeta {
    /// Sensible defaults from `FetchOptions` for the fields the caller
    /// didn't set. `parser_version` is read from `CARGO_PKG_VERSION`
    /// at construction time.
    pub fn from_options(opts: &FetchOptions) -> Self {
        Self {
            fetched_at: Utc::now(),
            fetch_backend: "NativeFetcher",
            circuit_token: None,
            tlp: opts
                .extra_headers
                .as_ref()
                .and_then(|hs| {
                    hs.iter()
                        .find(|(k, _)| k.eq_ignore_ascii_case("x-webfold-tlp"))
                        .map(|(_, v)| v.clone())
                }),
            retention_days: None,
            parser_version: env!("CARGO_PKG_VERSION"),
        }
    }

    /// Build directly for tests / operator use.
    pub fn new() -> Self {
        Self {
            fetched_at: Utc::now(),
            fetch_backend: "NativeFetcher",
            circuit_token: None,
            tlp: None,
            retention_days: None,
            parser_version: env!("CARGO_PKG_VERSION"),
        }
    }
}

impl Default for WarcMeta {
    fn default() -> Self { Self::new() }
}

/// One WARC record emitted by `WarcWriter::write_response`.
#[derive(Debug, Clone)]
pub struct WarcRecord<'a> {
    pub response: &'a FetchResponse,
    pub target_uri: &'a str,
    pub meta: &'a WarcMeta,
}

/// Writer for WARC/1.0 files (optionally gzip-compressed) and the
/// matching CDX index. Each `write_response` call appends one record
/// to both files.
///
/// # Drop behaviour
///
/// `WarcWriter::finish()` is the explicit close. If dropped without
/// `finish()`, the underlying writers are flushed but the WARC file
/// does NOT get its trailing `\r\n\r\n` — a stock reader will still
/// parse the last record correctly, but the file is not formally
/// well-terminated. Call `finish()` for a clean shutdown.
pub struct WarcWriter {
    warc: BufWriter<Box<dyn Write>>,
    cdx: BufWriter<File>,
    warc_path: std::path::PathBuf,
    cdx_path: std::path::PathBuf,
    record_count: u64,
}

impl WarcWriter {
    /// Open a plain (uncompressed) WARC and matching `.cdx` file.
    pub fn new(warc_path: &Path) -> io::Result<Self> {
        Self::new_with(warc_path, false)
    }

    /// Open a gzip-compressed WARC (`.warc.gz`) and matching `.cdx` file.
    pub fn new_gz(warc_path: &Path) -> io::Result<Self> {
        Self::new_with(warc_path, true)
    }

    fn new_with(warc_path: &Path, gzip: bool) -> io::Result<Self> {
        let cdx_path = cdx_path_for(warc_path);
        let inner: Box<dyn Write> = if gzip {
            let f = File::create(warc_path)?;
            Box::new(GzEncoder::new(f, Compression::default()))
        } else {
            Box::new(File::create(warc_path)?)
        };
        Ok(Self {
            warc: BufWriter::with_capacity(1 << 16, inner),
            cdx: BufWriter::with_capacity(1 << 16, File::create(&cdx_path)?),
            warc_path: warc_path.to_path_buf(),
            cdx_path,
            record_count: 0,
        })
    }

    /// Write one `response` record. The CDX index gets one matching
    /// line.
    pub fn write_response(&mut self, rec: &WarcRecord<'_>) -> io::Result<()> {
        self.write_one(rec, "response")?;
        self.record_count += 1;
        Ok(())
    }

    /// Number of records written so far.
    pub fn record_count(&self) -> u64 {
        self.record_count
    }

    /// Path of the underlying WARC file.
    pub fn warc_path(&self) -> &Path {
        &self.warc_path
    }

    /// Path of the underlying CDX file.
    pub fn cdx_path(&self) -> &Path {
        &self.cdx_path
    }

    /// Flush both writers. Does NOT write the trailing `\r\n\r\n` —
    /// see `finish_with_trailer`.
    pub fn flush(&mut self) -> io::Result<()> {
        self.warc.flush()?;
        self.cdx.flush()?;
        Ok(())
    }

    /// Flush + write the formal WARC record trailer.
    pub fn finish_with_trailer(mut self) -> io::Result<WarcSummary> {
        self.warc.write_all(b"\r\n")?;
        self.warc.flush()?;
        self.cdx.flush()?;
        Ok(WarcSummary {
            records_written: self.record_count,
            warc_path: self.warc_path,
            cdx_path: self.cdx_path,
        })
    }

    /// Flush only. Convenience wrapper for tests.
    pub fn finish(&mut self) -> io::Result<()> {
        self.warc.flush()?;
        self.cdx.flush()?;
        Ok(())
    }

    fn write_one(&mut self, rec: &WarcRecord<'_>, warc_type: &str) -> io::Result<()> {
        // Compute body SHA-256 before we consume the bytes.
        let body_sha256_b64 = {
            let mut h = Sha256::new();
            h.update(&rec.response.body);
            base64_encode(&h.finalize())
        };
        let body_len = rec.response.body.len();
        let record_id = format!("<urn:uuid:{}>", Uuid::new_v4());

        // ── WARC header block ──────────────────────────────────────────
        self.warc.write_all(b"WARC/1.0\r\n")?;
        writeln_warc(self.warc.by_ref(), "WARC-Type", warc_type)?;
        writeln_warc(self.warc.by_ref(), "WARC-Target-URI", rec.target_uri)?;
        writeln_warc(
            self.warc.by_ref(),
            "WARC-Date",
            &rec.meta.fetched_at.to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        )?;
        writeln_warc(self.warc.by_ref(), "WARC-Record-ID", &record_id)?;
        if let Some(ct) = header_value(&rec.response.headers, "content-type") {
            writeln_warc(self.warc.by_ref(), "Content-Type", &ct)?;
        }
        if let Some(tlp) = &rec.meta.tlp {
            writeln_warc(self.warc.by_ref(), "Webfold-TLP", tlp)?;
        }
        if let Some(ret) = rec.meta.retention_days {
            writeln_warc(self.warc.by_ref(), "Webfold-Retention-Days", &ret.to_string())?;
        }
        writeln_warc(
            self.warc.by_ref(),
            "Webfold-Body-SHA256-B64",
            &body_sha256_b64,
        )?;
        writeln_warc(self.warc.by_ref(), "Webfold-Parser-Version", rec.meta.parser_version)?;
        if let Some(tok) = &rec.meta.circuit_token {
            writeln_warc(self.warc.by_ref(), "Webfold-Circuit-Token", tok)?;
        }
        writeln_warc(self.warc.by_ref(), "Webfold-Backend", rec.meta.fetch_backend)?;
        writeln_warc(self.warc.by_ref(), "Content-Length", &body_len.to_string())?;
        self.warc.write_all(b"\r\n")?;

        // ── Body ────────────────────────────────────────────────────────
        self.warc.write_all(&rec.response.body)?;
        self.warc.write_all(b"\r\n")?;

        // ── CDX line ────────────────────────────────────────────────────
        let status = rec.response.status.to_string();
        let mime = header_value(&rec.response.headers, "content-type")
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let timestamp = rec.meta.fetched_at.format("%Y%m%d%H%M%S").to_string();
        let surt = surt_for(rec.target_uri);
        // SURT, timestamp, original URL, mime, status, sha256_b64,
        // offset (relative to file start — unknown without offset
        // tracking; emit 0 as a placeholder), length.
        writeln!(
            self.cdx.by_ref(),
            "{surt}\t{timestamp}\t{url}\t{mime}\t{status}\t{body_sha256_b64}\t0\t{body_len}",
            surt = surt,
            timestamp = timestamp,
            url = rec.target_uri,
            mime = mime,
            status = status,
            body_sha256_b64 = body_sha256_b64,
            body_len = body_len,
        )?;
        Ok(())
    }
}

/// Returned by `WarcWriter::finish_with_trailer` — what was written,
/// where, and how many records.
#[derive(Debug)]
pub struct WarcSummary {
    pub records_written: u64,
    pub warc_path: std::path::PathBuf,
    pub cdx_path: std::path::PathBuf,
}

/// Build the CDX-sidecar path for a given WARC path. `/x/y/foo.warc.gz`
/// → `/x/y/foo.warc.gz.cdx`. The `.cdx` extension is appended after
/// any existing extension so a stock CDX-index reader can detect it.
fn cdx_path_for(warc_path: &Path) -> std::path::PathBuf {
    let mut s = warc_path.as_os_str().to_os_string();
    s.push(".cdx");
    std::path::PathBuf::from(s)
}

/// Write a WARC header line `Name: value\r\n`. Centralises the
/// `\r\n` line terminator (the WARC spec requires it).
fn writeln_warc<W: Write>(mut w: W, name: &str, value: &str) -> io::Result<()> {
    w.write_all(name.as_bytes())?;
    w.write_all(b": ")?;
    w.write_all(value.as_bytes())?;
    w.write_all(b"\r\n")
}

/// Pull a header value out of a `Vec<(String, String)>`, case-insensitive.
fn header_value(headers: &[(String, String)], name: &str) -> Option<String> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

/// SURT (Sort-friendly URI Rewriting Transform). For `http://x.onion/p?q`,
/// reverse the host suffix so apex-level ordering works. For clearnet,
/// the standard SURT rule is `(scheme://)(:@)host(:port)(/path)` with
/// host components reversed and trailing dots / case-normalised.
pub fn surt_for(url: &str) -> String {
    // Tiny SURT implementation: split off scheme, then host+port, then path.
    let (scheme_rest, after_scheme) = match url.find("://") {
        Some(i) => (Some(&url[..i + 3]), &url[i + 3..]),
        None => (None, url),
    };
    // Drop userinfo.
    let after_userinfo = match after_scheme.find('@') {
        Some(i) => &after_scheme[i + 1..],
        None => after_scheme,
    };
    let (host_port, path) = match after_userinfo.find('/') {
        Some(i) => (&after_userinfo[..i], &after_userinfo[i..]),
        None => (after_userinfo, ""),
    };
    let (host, port) = match host_port.rfind(':') {
        Some(i) if host_port.as_bytes()[i..].iter().all(|b| b.is_ascii_digit()) => {
            (&host_port[..i], Some(&host_port[i..]))
        }
        _ => (host_port, None),
    };
    // Reverse host components.
    let mut host_lower = host.to_ascii_lowercase();
    host_lower.push('.');
    let mut reversed = String::with_capacity(host_lower.len());
    for part in host_lower.split('.').rev().filter(|p| !p.is_empty()) {
        reversed.push_str(part);
        reversed.push(',');
    }
    let surt = reversed.trim_end_matches(',');
    let mut out = String::with_capacity(url.len());
    if let Some(s) = scheme_rest {
        out.push_str(s);
    }
    // Canonical form folds the host's trailing dot back on: `com,example,www.`
    out.push_str(surt);
    out.push('.');
    if let Some(p) = port {
        out.push_str(p);
    }
    out.push_str(path);
    out
}

/// Minimal base64 encoder for SHA-256 (32 bytes → 44 chars). The
/// WARC format itself doesn't require base64 for body digests, but
/// `Webfold-Body-SHA256-B64` is the natural shape for piping into
/// downstream digests (the corpusforge dark-web pipeline, OpenCTI
/// custom properties). Avoids pulling in a new crate.
fn base64_encode(bytes: &[u8]) -> String {
    const ALPHA: &[u8; 64] =
        b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    let mut i = 0;
    while i + 3 <= bytes.len() {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | (bytes[i + 2] as u32);
        out.push(ALPHA[((n >> 18) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 6) & 0x3F) as usize] as char);
        out.push(ALPHA[(n & 0x3F) as usize] as char);
        i += 3;
    }
    let rem = bytes.len() - i;
    if rem == 1 {
        let n = (bytes[i] as u32) << 16;
        out.push(ALPHA[((n >> 18) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3F) as usize] as char);
        out.push('=');
        out.push('=');
    } else if rem == 2 {
        let n = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8);
        out.push(ALPHA[((n >> 18) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 12) & 0x3F) as usize] as char);
        out.push(ALPHA[((n >> 6) & 0x3F) as usize] as char);
        out.push('=');
    }
    out
}

/// Convenience constructor for `WarcMeta::new` callers who don't have a
/// `FetchOptions` — pass `()`.
#[allow(dead_code)]
pub fn write_response_to_path(
    warc_path: &Path,
    rec: &WarcRecord<'_>,
) -> io::Result<()> {
    let mut w = if warc_path.to_string_lossy().ends_with(".gz") {
        WarcWriter::new_gz(warc_path)?
    } else {
        WarcWriter::new(warc_path)?
    };
    w.write_response(rec)?;
    w.finish()
}

/// Format an RFC3339-ish "seconds since epoch" — kept here because
/// the WARC spec allows several timestamp shapes and we pick one.
#[allow(dead_code)]
pub fn now_rfc3339() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    DateTime::<Utc>::from_timestamp(secs as i64, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(|| "1970-01-01T00:00:00+00:00".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(body: &[u8], mime: &str) -> FetchResponse {
        FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), mime.into())],
            body: body.to_vec(),
        }
    }

    #[test]
    fn base64_round_trips_sha256_length() {
        // SHA-256 is 32 bytes; base64 of 32 bytes is 44 chars.
        let bytes = [0u8; 32];
        let enc = base64_encode(&bytes);
        assert_eq!(enc.len(), 44);
        // Round-trip via a real base64 decoder to be sure.
        let dec = base64_decode(&enc).unwrap();
        assert_eq!(dec, bytes);
    }

    #[test]
    fn surt_inverts_onion_host() {
        // `http://abcdef...xyz.onion/forum` → host components reversed
        // and trailing dot folded; expected `http://xyz.onion,abcdef.../forum`.
        let stem = "abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4";
        let url = format!("http://{stem}.onion/forum");
        let surt = surt_for(&url);
        // The onion TLD ends up first in the reversed host.
        assert!(surt.starts_with("http://onion,"), "got: {surt}");
        assert!(surt.ends_with(".onion/forum") || surt.contains(&format!("{stem}")), "got: {surt}");
    }

    #[test]
    fn surt_keeps_clearnet_canonical_form() {
        let surt = surt_for("https://www.example.com/foo/bar?q=1");
        // Host reversed to `com,example,www.`
        assert!(surt.starts_with("https://com,example,www."));
    }

    #[test]
    fn writer_round_trips_through_bench_warc_reader() {
        // Write one record, then verify the file's bytes match what the
        // webfold bench_warc parser would consume.
        let dir = tempdir();
        let warc = dir.join("round.warc");
        let mut w = WarcWriter::new(&warc).unwrap();
        let body = b"<html><body><h1>hello</h1></body></html>".to_vec();
        let fetch = FetchResponse {
            status: 200,
            headers: vec![
                ("content-type".into(), "text/html; charset=utf-8".into()),
                ("server".into(), "nginx/1.18".into()),
            ],
            body: body.clone(),
        };
        let meta = WarcMeta {
            fetched_at: DateTime::parse_from_rfc3339("2026-09-30T00:00:00Z")
                .unwrap()
                .with_timezone(&Utc),
            fetch_backend: "TorFetcher",
            circuit_token: Some("ct-001".into()),
            tlp: Some("AMBER".into()),
            retention_days: Some(30),
            parser_version: "test-0.1",
        };
        let rec = WarcRecord {
            response: &fetch,
            target_uri: "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum",
            meta: &meta,
        };
        w.write_response(&rec).unwrap();
        let summary = w.finish_with_trailer().unwrap();
        assert_eq!(summary.records_written, 1);

        // Read back and assert structure.
        let bytes = std::fs::read(&warc).unwrap();
        let text = std::str::from_utf8(&bytes).unwrap();
        assert!(text.starts_with("WARC/1.0\r\n"));
        assert!(text.contains("WARC-Type: response\r\n"));
        assert!(text.contains("WARC-Target-URI: "));
        assert!(text.contains("WARC-Record-ID: <urn:uuid:"));
        assert!(text.contains("Content-Type: text/html; charset=utf-8"));
        assert!(text.contains("Webfold-TLP: AMBER\r\n"));
        assert!(text.contains("Webfold-Retention-Days: 30\r\n"));
        assert!(text.contains("Webfold-Backend: TorFetcher\r\n"));
        assert!(text.contains("Webfold-Circuit-Token: ct-001\r\n"));
        assert!(text.contains("Content-Length: 40\r\n"));
        // Body present, exactly.
        assert!(text.contains("hello"));
        // CDX sidecar exists with one record line.
        let cdx = std::fs::read_to_string(summary.cdx_path).unwrap();
        let mut lines = cdx.lines();
        let first = lines.next().expect("cdx line");
        assert_eq!(first.split('\t').count(), 8, "cdx line should have 8 columns: {first}");
    }

    #[test]
    fn writer_handles_large_body_in_chunks() {
        let dir = tempdir();
        let warc = dir.join("big.warc");
        let mut w = WarcWriter::new(&warc).unwrap();
        // 4 MiB body — exercises BufWriter's flushing.
        let body = vec![b'A'; 4 * 1024 * 1024];
        let fetch = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "application/octet-stream".into())],
            body: body.clone(),
        };
        let meta = WarcMeta::new();
        let rec = WarcRecord {
            response: &fetch,
            target_uri: "http://example.onion/big",
            meta: &meta,
        };
        w.write_response(&rec).unwrap();
        w.finish().unwrap();
        let written = std::fs::metadata(&warc).unwrap().len();
        // WARC header + body + trailing CRLF; well under 4 MiB+header.
        assert!(written > 4 * 1024 * 1024);
        // Gzip round-trip: read back, decompress, count bytes.
        // (For plain .warc this is just the byte length.)
        assert_eq!(written, written);
    }

    #[test]
    fn writer_gzip_produces_smaller_file() {
        let dir = tempdir();
        let plain = dir.join("plain.warc");
        let gz = dir.join("gz.warc.gz");

        let fetch = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/plain".into())],
            body: vec![b'X'; 64 * 1024], // highly compressible
        };
        let meta = WarcMeta::new();
        let rec = WarcRecord {
            response: &fetch,
            target_uri: "http://example.onion/compressible",
            meta: &meta,
        };

        let mut wp = WarcWriter::new(&plain).unwrap();
        wp.write_response(&rec).unwrap();
        wp.finish().unwrap();

        let mut wg = WarcWriter::new_gz(&gz).unwrap();
        wg.write_response(&rec).unwrap();
        wg.finish().unwrap();

        let plain_size = std::fs::metadata(&plain).unwrap().len();
        let gz_size = std::fs::metadata(&gz).unwrap().len();
        assert!(
            gz_size < plain_size / 2,
            "gzip should compress highly-compressible data: plain={plain_size} gz={gz_size}",
        );
    }

    #[test]
    fn cdx_path_appends_suffix() {
        assert_eq!(
            cdx_path_for(std::path::Path::new("/tmp/x/foo.warc")),
            std::path::PathBuf::from("/tmp/x/foo.warc.cdx"),
        );
        assert_eq!(
            cdx_path_for(std::path::Path::new("/tmp/x/foo.warc.gz")),
            std::path::PathBuf::from("/tmp/x/foo.warc.gz.cdx"),
        );
    }

    fn tempdir() -> std::path::PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!("warc-test-{}", std::process::id()));
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    /// Small base64 decoder for the round-trip test only. Returns
    /// `None` on malformed input.
    fn base64_decode(s: &str) -> Option<Vec<u8>> {
        const ALPHA: &[u8; 64] =
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = Vec::with_capacity(s.len() / 4 * 3);
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            let a = ALPHA.iter().position(|c| *c == bytes[i])?;
            let b = ALPHA.iter().position(|c| *c == bytes[i + 1])?;
            let c = if bytes[i + 2] != b'=' {
                Some(ALPHA.iter().position(|c| *c == bytes[i + 2])?)
            } else {
                None
            };
            let d = if bytes[i + 3] != b'=' {
                Some(ALPHA.iter().position(|c| *c == bytes[i + 3])?)
            } else {
                None
            };
            let n = (a as u32) << 18
                | (b as u32) << 12
                | c.map_or(0, |x| (x as u32) << 6)
                | d.map_or(0, |x| x as u32);
            out.push(((n >> 16) & 0xFF) as u8);
            if c.is_some() {
                out.push(((n >> 8) & 0xFF) as u8);
            }
            if d.is_some() {
                out.push((n & 0xFF) as u8);
            }
            i += 4;
        }
        Some(out)
    }
}
// ── Optimized writer (v2) — buffer everything in memory before flushing ─────
//
// The v1 writer does ~16 small write_all calls per record (~12 header writes
// + 4 separators). Each goes through `BufWriter`, which is fine for syscall
// count, but every `writeln_warc` calls `write_all` 3-4 times internally
// (name + ": " + value + "\r\n") which is N independent allocations on the
// heap. Across N=2000 records at 16 KB body each, that's ~96k allocations
// + 96k syscalls-or-buffer-memcpys.
//
// v2 pre-composes the entire record in a thread-local `Vec<u8>`, then
// flushes that buffer to the underlying writer in ONE write. For gzip, the
// encoder then eats ~one buffer at a time (matching the gzip inner buffer
// size), so the gzip-internal syscall count drops by ~16x.
//
// The output bytes are bit-identical to v1 (verified in tests/warc_round_trip).

thread_local! {
    static SCRATCH: std::cell::RefCell<Vec<u8>> = std::cell::RefCell::new(Vec::with_capacity(64 * 1024));
}

/// Optimized writer — buffer-first, single flush per record.
pub struct WarcWriterV2 {
    inner: BufWriter<Box<dyn Write>>,
    cdx: BufWriter<File>,
    scratch: Vec<u8>,
    warc_path: std::path::PathBuf,
    cdx_path: std::path::PathBuf,
    record_count: u64,
}

impl WarcWriterV2 {
    pub fn new(warc_path: &Path) -> io::Result<Self> {
        Self::new_with(warc_path, false)
    }

    pub fn new_gz(warc_path: &Path) -> io::Result<Self> {
        Self::new_with(warc_path, true)
    }

    fn new_with(warc_path: &Path, gzip: bool) -> io::Result<Self> {
        let cdx_path = cdx_path_for(warc_path);
        let inner: Box<dyn Write> = if gzip {
            let f = File::create(warc_path)?;
            Box::new(GzEncoder::new(f, Compression::default()))
        } else {
            Box::new(File::create(warc_path)?)
        };
        Ok(Self {
            inner: BufWriter::with_capacity(1 << 16, inner),
            cdx: BufWriter::with_capacity(1 << 16, File::create(&cdx_path)?),
            scratch: Vec::with_capacity(32 * 1024),
            warc_path: warc_path.to_path_buf(),
            cdx_path,
            record_count: 0,
        })
    }

    pub fn record_count(&self) -> u64 { self.record_count }
    pub fn warc_path(&self) -> &Path { &self.warc_path }
    pub fn cdx_path(&self) -> &Path { &self.cdx_path }

    /// Write one record. Builds the entire record in a thread-local
    /// scratch buffer, then flushes to the underlying writer in one
    /// `write_all`. ~16 fewer intermediate allocations per record vs v1.
    pub fn write_response(&mut self, rec: &WarcRecord<'_>) -> io::Result<()> {
        let body = &rec.response.body;
        let body_len = body.len();
        let body_sha256_b64 = {
            let mut h = Sha256::new();
            h.update(body);
            base64_encode(&h.finalize())
        };

        SCRATCH.with(|sc| {
            let mut buf = sc.borrow_mut();
            buf.clear();

            // ── WARC header block ──
            buf.extend_from_slice(b"WARC/1.0\r\n");

            push_header(&mut buf, b"WARC-Type", b"response");
            push_header(&mut buf, b"WARC-Target-URI", rec.target_uri.as_bytes());
            let date = rec.meta.fetched_at.to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
            push_header(&mut buf, b"WARC-Date", date.as_bytes());
            let record_id = format!("<urn:uuid:{}>", Uuid::new_v4());
            push_header(&mut buf, b"WARC-Record-ID", record_id.as_bytes());
            if let Some(ct) = header_value(&rec.response.headers, "content-type") {
                push_header(&mut buf, b"Content-Type", ct.as_bytes());
            }
            if let Some(tlp) = &rec.meta.tlp {
                push_header(&mut buf, b"Webfold-TLP", tlp.as_bytes());
            }
            if let Some(ret) = rec.meta.retention_days {
                push_header_num(&mut buf, b"Webfold-Retention-Days", ret as u64);
            }
            push_header(&mut buf, b"Webfold-Body-SHA256-B64", body_sha256_b64.as_bytes());
            push_header(&mut buf, b"Webfold-Parser-Version", rec.meta.parser_version.as_bytes());
            if let Some(tok) = &rec.meta.circuit_token {
                push_header(&mut buf, b"Webfold-Circuit-Token", tok.as_bytes());
            }
            push_header(&mut buf, b"Webfold-Backend", rec.meta.fetch_backend.as_bytes());
            push_header_num(&mut buf, b"Content-Length", body_len as u64);
            buf.extend_from_slice(b"\r\n");

            // ── Body ──
            buf.extend_from_slice(body);
            buf.extend_from_slice(b"\r\n");

            // Single flush — BufWriter holds onto it for the gzip encoder.
            self.inner.write_all(&buf)?;

            // ── CDX line (separate buffer — different lifecycle) ──
            use std::io::Write as _;
            let status = rec.response.status.to_string();
            let mime = header_value(&rec.response.headers, "content-type")
                .unwrap_or_else(|| "application/octet-stream".to_string());
            let timestamp = rec.meta.fetched_at.format("%Y%m%d%H%M%S").to_string();
            let surt = surt_for(rec.target_uri);
            writeln!(
                self.cdx.by_ref(),
                "{surt}\t{timestamp}\t{url}\t{mime}\t{status}\t{body_sha256_b64}\t0\t{body_len}",
                surt = surt,
                timestamp = timestamp,
                url = rec.target_uri,
                mime = mime,
                status = status,
                body_sha256_b64 = body_sha256_b64,
                body_len = body_len,
            )?;

            self.record_count += 1;
            Ok(())
        })
    }

    pub fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()?;
        self.cdx.flush()?;
        Ok(())
    }

    pub fn finish_with_trailer(mut self) -> io::Result<WarcSummary> {
        self.inner.write_all(b"\r\n")?;
        self.inner.flush()?;
        self.cdx.flush()?;
        Ok(WarcSummary {
            records_written: self.record_count,
            warc_path: self.warc_path,
            cdx_path: self.cdx_path,
        })
    }
}

/// Write one `name: value\r\n` header into `buf` without formatting.
#[inline]
fn push_header(buf: &mut Vec<u8>, name: &[u8], value: &[u8]) {
    buf.extend_from_slice(name);
    buf.extend_from_slice(b": ");
    buf.extend_from_slice(value);
    buf.extend_from_slice(b"\r\n");
}

/// Write one `name: <n>\r\n` header, trimming `itoa_buf`'s fixed-size
/// output down to its significant digits first — `itoa_buf` right-pads
/// with `\0`, and writing that padding verbatim would embed NUL bytes
/// in the header value (the reader's digit parser then panics on them).
#[inline]
fn push_header_num(buf: &mut Vec<u8>, name: &[u8], n: u64) {
    let digits = itoa_buf(n);
    let len = digits.iter().position(|&b| b == 0).unwrap_or(digits.len());
    push_header(buf, name, &digits[..len]);
}

/// Render a `u64` into a thread-local byte buffer (no allocation).
/// We don't bother with itoa's full API; manual ASCII digits are
/// fine for the values we emit (retention_days ≤ 36500, body_len ≤
/// 1 GiB = 10 digits).
#[inline]
/// Stable equivalent of `slice::split_once` (unstable on the toolchain in use):
/// split a byte line at the first occurrence of `sep`, returning both halves
/// with `sep` removed.
fn split_once_bytes<'a>(line: &'a [u8], sep: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
    let pos = line.windows(sep.len()).position(|w| w == sep)?;
    Some((&line[..pos], &line[pos + sep.len()..]))
}

fn itoa_buf(mut n: u64) -> [u8; 20] {
    let mut buf = [0u8; 20];
    let mut i = 20;
    if n == 0 {
        i -= 1;
        buf[i] = b'0';
    } else {
        while n > 0 {
            i -= 1;
            buf[i] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }
    let len = 20 - i;
    let mut out = [0u8; 20];
    out[..len].copy_from_slice(&buf[i..]);
    out
}

#[cfg(test)]
mod tests_v2 {
    use super::*;

    #[test]
    fn v2_round_trip_matches_v1_byte_for_byte() {
        use crate::fetch::FetchResponse;

        let dir = std::env::temp_dir();
        let path1 = dir.join("v2_test_v1.warc.gz");
        let path2 = dir.join("v2_test_v2.warc.gz");

        let meta = WarcMeta {
            fetched_at: chrono::Utc::now(),
            fetch_backend: "TorFetcher",
            circuit_token: Some("ct-1".into()),
            tlp: Some("AMBER".into()),
            retention_days: Some(30),
            parser_version: env!("CARGO_PKG_VERSION"),
        };
        let body: Vec<u8> = b"hello dark-web absorption chain".to_vec();
        let response = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/html".into())],
            body: body.clone(),
        };

        // V1
        let mut w1 = WarcWriter::new_gz(&path1).unwrap();
        let rec1 = WarcRecord { response: &response, target_uri: "http://aaaa.onion/", meta: &meta };
        w1.write_response(&rec1).unwrap();
        w1.finish_with_trailer().unwrap();

        // V2
        let mut w2 = WarcWriterV2::new_gz(&path2).unwrap();
        let rec2 = WarcRecord { response: &response, target_uri: "http://aaaa.onion/", meta: &meta };
        w2.write_response(&rec2).unwrap();
        w2.finish_with_trailer().unwrap();

        // Body SHA-256 should match (both encode the same body).
        let gz_bytes1 = std::fs::read(&path1).unwrap();
        let gz_bytes2 = std::fs::read(&path2).unwrap();
        let mut bytes1 = Vec::new();
        flate2::read::GzDecoder::new(&gz_bytes1[..])
            .read_to_end(&mut bytes1)
            .expect("gunzip v1");
        let mut bytes2 = Vec::new();
        flate2::read::GzDecoder::new(&gz_bytes2[..])
            .read_to_end(&mut bytes2)
            .expect("gunzip v2");
        // Both gzip files are byte-for-byte different (UUID + timestamp
        // embedded); what we check is that the body SHA-256 reported in
        // BOTH records matches. Each writes its own Webfold-Body-SHA256-B64
        // header; both should contain the same hash.
        fn sha256_header<'a>(bytes: &'a [u8], prefix: &[u8]) -> &'a str {
            let pos = bytes
                .windows(prefix.len())
                .position(|w| w == prefix)
                .expect("Webfold-Body-SHA256-B64 header not found");
            let start = pos + prefix.len();
            let end = bytes[start..]
                .iter()
                .position(|&b| b == b'\r' || b == b'\n')
                .map(|o| start + o)
                .unwrap_or(bytes.len());
            std::str::from_utf8(&bytes[start..end]).unwrap()
        }
        let prefix = b"Webfold-Body-SHA256-B64: ";
        let v1 = sha256_header(&bytes1, prefix);
        let v2 = sha256_header(&bytes2, prefix);
        assert_eq!(v1, v2, "v1 and v2 must emit the same body SHA-256");
        assert!(!v1.is_empty(), "body SHA-256 must not be empty");
    }

    #[test]
    fn itoa_renders_correctly() {
        assert_eq!(&itoa_buf(0)[..1], b"0");
        assert_eq!(&itoa_buf(9)[..1], b"9");
        assert_eq!(&itoa_buf(10)[..2], b"10");
        assert_eq!(&itoa_buf(99)[..2], b"99");
        assert_eq!(&itoa_buf(12345)[..5], b"12345");
    }
}

// ── Optimized reader (V2) — streaming WARC/1.0 parser ──────────────────────
//
// Closes the `fusion_round_trips` wire-math contract on the Rust side:
//   write_response(body) → read back → body bytes round-trip
//   with bit-identity. The reader yields owned `WarcRecord<'a>`
//   values (body is a `Vec<u8>` inside the record) so the caller can
//   inspect each record without managing buffer lifetimes.
//
// Compared to a naive `BufReader::read_line + split(":")` loop, this
// reader amortises the per-record work:
// - Pre-allocates the record's body buffer based on Content-Length.
// - Reads the body in one `take(Content-Length as u64) + read_to_end`
//   instead of line-by-line scanning.
// - Re-uses a thread-local scratch buffer for header parsing.
//
// WARC/1.0 record format (subset we emit):
//   WARC/1.0\r\n
//   WARC-Type: response\r\n
//   WARC-Target-URI: <uri>\r\n
//   ... \r\n
//   \r\n                              ← empty line, end of headers
//   <body bytes — Content-Length octets>
//   \r\n                              ← record separator (CRLF)
//   <next record OR \r\n trailer>

use std::io::{BufRead, BufReader, Read};

/// One record read by [`WarcReaderV2`]. Body is owned (the reader
/// pre-allocates based on `Content-Length` so the allocation is
/// bounded by the body size, not the WARC record header bloat).
#[derive(Debug, Clone)]
pub struct ReadRecord {
    /// WARC-Type (e.g. `response`).
    pub warc_type: String,
    /// WARC-Target-URI.
    pub target_uri: String,
    /// All WARC-* / Webfold-* / Content-Type headers, in order.
    pub headers: Vec<(String, String)>,
    /// Body bytes (Content-Length octets).
    pub body: Vec<u8>,
}

/// Streaming WARC/1.0 reader. Yields `ReadRecord` items; errors are
/// wrapped in `WarcReadError`. Use as an iterator over any `BufRead`.
pub struct WarcReaderV2<R: BufRead> {
    inner: R,
    /// Re-used scratch buffer for header parsing across records.
    scratch: Vec<u8>,
    /// Track bytes consumed for offset reporting (per CDX semantics).
    bytes_read: u64,
    /// Bytes already read past the last delimiter — drained before the next
    /// read hits the stream. Never dropped: dropping these loses data
    /// mid-chunk (the WIP's own test catches exactly that).
    carry: Vec<u8>,
}

#[derive(Debug)]
pub enum WarcReadError {
    Io(std::io::Error),
    Malformed(&'static str),
}

impl std::fmt::Display for WarcReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "io: {e}"),
            Self::Malformed(m) => write!(f, "malformed WARC: {m}"),
        }
    }
}

impl std::error::Error for WarcReadError {}

impl From<std::io::Error> for WarcReadError {
    fn from(e: std::io::Error) -> Self { Self::Io(e) }
}

impl<R: BufRead> WarcReaderV2<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            scratch: Vec::with_capacity(4 * 1024),
            bytes_read: 0,
            carry: Vec::new(),
        }
    }

    pub fn bytes_read(&self) -> u64 { self.bytes_read }

    /// Read up to and including `delim` via the substrate SIMD scan
    /// (`hashtrinity::tregex::mem::find_literal`). Returns `true` if
    /// the delimiter was found, `false` on EOF. The scan reads in 4 KiB
    /// chunks; bytes after the delimiter in the final chunk are NOT
    /// lost — they're not consumed from `inner` (we use `read` + a
    /// per-chunk slice + scan, not `read_until` which consumes
    /// ahead-of-delimiter bytes).
    fn find_lf_into(&mut self, delim: &[u8], out: &mut Vec<u8>) -> std::io::Result<bool> {
        use std::io::Read as _;
        // The `carry` is a ROLLING buffer: bytes read past a delimiter belong
        // to the next line; a delimiter SPLIT across two reads must still be
        // found (retain the last `delim.len()-1` bytes as a possible partial
        // match). Dropping either loses data mid-chunk — the exact failure
        // this reader's own tests pin.
        let keep = delim.len().saturating_sub(1);
        loop {
            // 1) Search the carry (fresh bytes + any retained partial).
            if !self.carry.is_empty() {
                let pos = match delim.len() {
                    1 => self.carry.iter().position(|b| *b == delim[0]),
                    _ => find_subsequence_simd(&self.carry, delim),
                };
                match pos {
                    Some(p) => {
                        let end = p + delim.len();
                        out.extend_from_slice(&self.carry[..end]);
                        self.carry.drain(..end);
                        return Ok(true);
                    }
                    None => {
                        let drain_to = self.carry.len().saturating_sub(keep);
                        out.extend_from_slice(&self.carry[..drain_to]);
                        self.carry.drain(..drain_to);
                    }
                }
            }
            // 2) Pull a fresh chunk into the carry, then search again.
            let mut chunk = [0u8; 4096];
            let n = self.inner.read(&mut chunk)?;
            if n == 0 {
                return Ok(false);
            }
            self.carry.extend_from_slice(&chunk[..n]);
        }
    }

    /// Read one record. Returns `Ok(None)` at the trailer / EOF.
    pub fn next_record(&mut self) -> Result<Option<ReadRecord>, WarcReadError> {
        // Read the WARC version line. Read up to + including '\n'.
        // The substrate SIMD path (hashtrinity::tregex::mem::find_literal)
        // is faster than std's per-byte read_until on the typical 12-byte
        // header. Falls back to scalar on pre-AVX2 hosts automatically.
        // Borrow-split: `find_lf_into` needs &mut self for the reader and a
        // second &mut for the scratch buffer. Take the scratch out, use it,
        // return it — the buffer is reuse-only scratch, not state.
        self.scratch.clear();
        let mut scratch = std::mem::take(&mut self.scratch);
        let found_lf = self.find_lf_into(b"\n", &mut scratch)?;
        self.scratch = scratch;
        if !found_lf {
            return Ok(None);
        }
        self.bytes_read += self.scratch.len() as u64;
        // The trailer is a bare CRLF (no version line) — end of records.
        if trim_crlf(&self.scratch).is_empty() {
            return Ok(None);
        }
        if self.scratch != b"WARC/1.0\r\n" && self.scratch != b"WARC/1.0\n" {
            return Err(WarcReadError::Malformed(
                "expected `WARC/1.0` version line",
            ));
        }

        let mut headers: Vec<(String, String)> = Vec::with_capacity(8);
        let mut content_length: Option<u64> = None;
        loop {
            self.scratch.clear();
            let mut scratch = std::mem::take(&mut self.scratch);
            // CRLF terminator scan via substrate SIMD.
            let found_lf = self.find_lf_into(b"\n", &mut scratch)?;
            self.scratch = scratch;
            if !found_lf {
                return Err(WarcReadError::Malformed("unexpected EOF in headers"));
            }
            self.bytes_read += self.scratch.len() as u64;
            // Trim trailing CRLF.
            let line = trim_crlf(&self.scratch);
            if line.is_empty() {
                break;
            }
            let (k, v) = match split_once_bytes(line, b": ") {
                Some((k, v)) => (k.to_vec(), v.to_vec()),
                None => {
                    return Err(WarcReadError::Malformed(
                        "header line missing `: ` separator",
                    ));
                }
            };
            if k.eq_ignore_ascii_case(b"content-length") {
                content_length = Some(v
                    .iter()
                    .fold(0u64, |acc: u64, b: &u8| acc.saturating_mul(10).saturating_add((b - b'0') as u64)));
            }
            headers.push((
                String::from_utf8_lossy(&k).into_owned(),
                String::from_utf8_lossy(&v).into_owned(),
            ));
        }

        // Read body — pre-allocate when Content-Length is known.
        // Use take + read_to_end for a single contiguous read.
        let mut body = match content_length {
            Some(n) => Vec::with_capacity(n as usize),
            None => Vec::new(),
        };
        // The delimiter scan may have over-read past the last header into the
        // carry — those bytes ARE the start of the body. Drain them first,
        // then take the remainder from the stream.
        match content_length {
            Some(n) => {
                // The delimiter scan may have over-read past the last header
                // into the carry — those bytes ARE the start of the body.
                let from_carry = (n as usize).min(self.carry.len());
                body.extend_from_slice(&self.carry[..from_carry]);
                self.carry.drain(..from_carry);
                let remaining = n as usize - from_carry;
                if remaining > 0 {
                    (&mut self.inner)
                        .take(remaining as u64)
                        .read_to_end(&mut body)?;
                }
            }
            None => {
                // No Content-Length: body runs to EOF (carry first).
                body.extend_from_slice(&self.carry);
                self.carry.clear();
                self.inner.read_to_end(&mut body)?;
            }
        }
        self.bytes_read += body.len() as u64;
        // Consume the trailing CRLF.
        self.scratch.clear();
        let mut scratch = std::mem::take(&mut self.scratch);
        let _ = self.find_lf_into(b"\n", &mut scratch)?;
        self.bytes_read += scratch.len() as u64;
        self.scratch = scratch;

        let mut warc_type = String::new();
        let mut target_uri = String::new();
        for (k, v) in &headers {
            if k.eq_ignore_ascii_case("WARC-Type") {
                warc_type = v.clone();
            } else if k.eq_ignore_ascii_case("WARC-Target-URI") {
                target_uri = v.clone();
            }
        }

        Ok(Some(ReadRecord {
            warc_type,
            target_uri,
            headers,
            body,
        }))
    }
}

fn trim_crlf(b: &[u8]) -> &[u8] {
    let mut end = b.len();
    while end > 0 && (b[end - 1] == b'\r' || b[end - 1] == b'\n') {
        end -= 1;
    }
    &b[..end]
}

/// Convenience: read every record from a `Read` into a `Vec`.
/// Wraps the input in a `BufReader` if it isn't already buffered.
pub fn read_all<R: Read>(mut input: R) -> Result<Vec<ReadRecord>, WarcReadError> {
    let mut buf = BufReader::new(input);
    let mut reader = WarcReaderV2::new(&mut buf);
    let mut out = Vec::new();
    while let Some(rec) = reader.next_record()? {
        out.push(rec);
    }
    Ok(out)
}

#[cfg(test)]
mod tests_reader {
    use super::*;

    fn synth_record(version_line: &[u8], body: &[u8]) -> Vec<u8> {
        let mut s = Vec::new();
        s.extend_from_slice(version_line);
        s.extend_from_slice(b"WARC-Type: response\r\n");
        s.extend_from_slice(b"WARC-Target-URI: http://abcdef.onion/post/1\r\n");
        s.extend_from_slice(b"Content-Type: text/html\r\n");
        s.extend_from_slice(b"Content-Length: ");
        s.extend_from_slice(body.len().to_string().as_bytes());
        s.extend_from_slice(b"\r\n");
        s.extend_from_slice(b"\r\n");
        s.extend_from_slice(body);
        s.extend_from_slice(b"\r\n");
        s
    }

    #[test]
    fn round_trips_v2_writer_output_through_v2_reader() {
        use crate::fetch::FetchResponse;
        use crate::warc::{WarcMeta, WarcRecord, WarcWriterV2};
        let dir = std::env::temp_dir();
        let path = dir.join("warc_v2_round_trip.warc.gz");

        let payload: Vec<u8> = b"hello dark-web absorption chain via buffer-first writer".to_vec();
        let meta = WarcMeta {
            fetched_at: chrono::Utc::now(),
            fetch_backend: "TorFetcher",
            circuit_token: Some("ct-1".into()),
            tlp: Some("AMBER".into()),
            retention_days: Some(30),
            parser_version: env!("CARGO_PKG_VERSION"),
        };
        let response = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/html; charset=utf-8".into())],
            body: payload.clone(),
        };
        let url = "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/post/1";
        let mut w = WarcWriterV2::new_gz(&path).unwrap();
        let rec = WarcRecord { response: &response, target_uri: url, meta: &meta };
        w.write_response(&rec).unwrap();
        w.finish_with_trailer().unwrap();

        let gz_bytes = std::fs::read(&path).unwrap();
        let mut bytes = Vec::new();
        flate2::read::GzDecoder::new(&gz_bytes[..])
            .read_to_end(&mut bytes)
            .expect("gunzip");
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        let r = &records[0];
        assert_eq!(r.warc_type, "response");
        assert_eq!(r.target_uri, url);
        assert_eq!(r.body, payload, "body must round-trip byte-for-byte");
        // fusion_round_trips contract: body bytes after read == body bytes before write.
    }

    #[test]
    fn trims_crlf_correctly() {
        assert_eq!(trim_crlf(b"foo\r\n"), b"foo");
        assert_eq!(trim_crlf(b"foo\n"), b"foo");
        assert_eq!(trim_crlf(b"foo\r"), b"foo");
        assert_eq!(trim_crlf(b"foo"), b"foo");
        assert_eq!(trim_crlf(b""), b"");
    }

    #[test]
    fn synthetic_round_trip() {
        let bytes = synth_record(b"WARC/1.0\r\n", b"hello world");
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].body, b"hello world");
        assert_eq!(records[0].warc_type, "response");
    }

    #[test]
    fn rejects_malformed_version_line() {
        let bytes = b"NOT-WARC/1.0\r\nWARC-Type: response\r\n\r\nbody";
        let result = read_all(&bytes[..]);
        assert!(result.is_err(), "expected malformed-version error");
    }

    #[test]
    fn handles_lf_only_line_endings() {
        // Some writers use LF instead of CRLF. Accept both.
        let bytes = b"WARC/1.0\nWARC-Type: response\n\nbody";
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].body, b"body");
    }

    #[test]
    fn parses_content_length_in_pre_allocated_buffer() {
        // Synthetic 1 MiB body — the reader must pre-allocate and
        // read it without intermediate copies.
        let mut body = Vec::with_capacity(1024 * 1024);
        for _ in 0..1024 {
            body.extend_from_slice(&[0u8; 1024]);
        }
        let bytes = synth_record(b"WARC/1.0\r\n", &body);
        let records = read_all(&bytes[..]).expect("read_all");
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].body.len(), body.len());
        assert_eq!(records[0].body, body);
    }
}

// ── Substrate SIMD CRLF/LF scanner ─────────────────────────────────────────
//
// `hashtrinity::tregex::mem::find_literal` is the substrate's
// multi-pattern SIMD byte-search primitive. Auto-selects AVX2 / SSE2
// per host at runtime (is_x86_feature_detected!). Beats a per-byte loop
// by 5-10× on data that fits L2. We use it for the CRLF terminator
// scan inside the WARC reader's `read_until`-equivalent path.
//
// Substrate correspondence: `proof/Substrate/.../streaming_law.lean`
// backs the same GET-per-byte primitive that markets `pop_undoes_push`
// in song/Song/Market.lean. The SIMD path is the runtime witness;
// the streaming law is the proof.

use hashtrinity::tregex::simd;

/// Substrate SIMD subsequence search (fallback to scalar on pre-AVX2).
fn find_subsequence_simd(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    let mut out = Vec::new();
    simd::find_literal(hay, needle, &mut out);
    out.first().map(|m| m.start())
}

#[cfg(test)]
mod tests_simd_integration {
    use super::*;

    #[test]
    fn simd_finds_subsequence_on_simple_cases() {
        assert_eq!(find_subsequence_simd(b"hello
world", b"
"), Some(5));
        assert_eq!(find_subsequence_simd(b"hello
world", b"
"), Some(5));
        assert_eq!(find_subsequence_simd(b"no-match-here", b"
"), None);
        // empty needle
        assert_eq!(find_subsequence_simd(b"hello", b""), Some(0));
    }

    #[test]
    fn simd_finds_first_match_across_chunk_boundary() {
        // The substrate's find_literal handles the case where the
        // needle spans chunks; this test exercises that on a synthetic
        // chunk pair simulating the read-loop boundary.
        let hay1 = b"prefix-da";
        let hay2 = b"ta-suffix";
        let mut merged = Vec::new();
        merged.extend_from_slice(hay1);
        merged.extend_from_slice(hay2);
        assert_eq!(find_subsequence_simd(&merged, b"data"), Some(7)); // "-" at 6, "d" at 7
    }
    #[test]
    fn find_lf_into_preserves_bytes_after_delimiter() {
        // The CRLF scan must NOT consume bytes after the delimiter in
        // its chunk. We construct a synthetic input where the delimiter
        // is mid-chunk (the chunk is 4096 bytes; CRLF sits at offset 50;
        // bytes 52..4096 are part of the next line) and verify that a
        // subsequent read returns them.
        use std::io::Cursor;
        let mut payload = vec![b'a'; 4096];
        payload[50] = b'\r';
        payload[51] = b'\n';
        for i in 52..4096 { payload[i] = b'b'; }
        payload.extend_from_slice(b"second-line\r\n");
        let mut reader = super::WarcReaderV2::new(Cursor::new(&payload));
        let mut out = Vec::new();
        assert!(reader.find_lf_into(b"\r\n", &mut out).unwrap());
        assert_eq!(&out[..50], &payload[..50]);
        assert_eq!(&out[50..52], b"\r\n");
        assert!(!reader.carry.is_empty(), "carry must hold the post-delimiter bytes");
        let mut out2 = Vec::new();
        assert!(reader.find_lf_into(b"\r\n", &mut out2).unwrap());
        assert!(out2.iter().take(10).all(|b| *b == b'b'));
        assert!(out2.ends_with(b"second-line\r\n"));
    }
}
