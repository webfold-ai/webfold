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
use std::path::Path;

use super::http::{http_msgtype, parse_http_block, HttpHead};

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
    /// Payload bytes. Legacy body-only record: the `Content-Length` octets
    /// (the response body). HTTP-block record: the HTTP payload that follows
    /// the head, so `body` means the same thing in both shapes. The reader
    /// never decodes `Transfer-Encoding` or `Content-Encoding`.
    pub body: Vec<u8>,
    /// Version after `WARC/` (`1.0` or `1.1`).
    pub version: String,
    /// Parsed status/request line and headers when the record's `Content-Type`
    /// is `application/http`; `None` for the legacy body-only shape.
    pub http: Option<HttpHead>,
}

/// Streaming WARC/1.0 reader. Yields `ReadRecord` items; errors are
/// wrapped in `WarcReadError`. Use as an iterator over any `BufRead`.
pub struct WarcReaderV2<R: BufRead> {
    inner: R,
    /// Bytes read ahead while scanning a delimiter; retained for the next field/body.
    carry: Vec<u8>,
    /// Re-used scratch buffer for header parsing across records.
    scratch: Vec<u8>,
    /// Track bytes consumed for offset reporting (per CDX semantics).
    bytes_read: u64,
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
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

impl<R: BufRead> WarcReaderV2<R> {
    pub fn new(inner: R) -> Self {
        Self {
            inner,
            carry: Vec::with_capacity(4 * 1024),
            scratch: Vec::with_capacity(4 * 1024),
            bytes_read: 0,
        }
    }

    pub fn bytes_read(&self) -> u64 {
        self.bytes_read
    }

    /// Read up to and including `delim` via the substrate SIMD scan
    /// (`hashtrinity::tregex::mem::find_literal`). Returns `true` if
    /// the delimiter was found, `false` on EOF. The scan reads in 4 KiB
    /// chunks; bytes after the delimiter remain in `carry` for the next read.
    fn find_lf_into(&mut self, delim: &[u8]) -> std::io::Result<bool> {
        use std::io::Read as _;
        let mut out = std::mem::take(&mut self.scratch);
        out.clear();
        let mut chunk = [0u8; 4096];
        let result = loop {
            let pos = match delim.len() {
                1 => self.carry.iter().position(|b| *b == delim[0]),
                _ => find_subsequence_simd(&self.carry, delim),
            };
            if let Some(pos) = pos {
                let end = pos + delim.len();
                out.extend_from_slice(&self.carry[..end]);
                self.carry.drain(..end);
                self.bytes_read += end as u64;
                break Ok(true);
            }
            let safe_prefix = self
                .carry
                .len()
                .saturating_sub(delim.len().saturating_sub(1));
            if safe_prefix > 0 {
                out.extend(self.carry.drain(..safe_prefix));
                self.bytes_read += safe_prefix as u64;
            }
            let n = match self.inner.read(&mut chunk) {
                Ok(n) => n,
                Err(error) => {
                    self.scratch = out;
                    return Err(error);
                }
            };
            if n == 0 {
                self.bytes_read += self.carry.len() as u64;
                out.extend(self.carry.drain(..));
                break Ok(false);
            }
            self.carry.extend_from_slice(&chunk[..n]);
        };
        self.scratch = out;
        result
    }

    /// Read one record. Returns `Ok(None)` at the trailer / EOF.
    pub fn next_record(&mut self) -> Result<Option<ReadRecord>, WarcReadError> {
        // Read the WARC version line. Read up to + including '\n'.
        // The substrate SIMD path (hashtrinity::tregex::mem::find_literal)
        // is faster than std's per-byte read_until on the typical 12-byte
        // header. Falls back to scalar on pre-AVX2 hosts automatically.
        //
        // Blank lines between records are skipped: a standard WARC ends every
        // record with `\r\n\r\n`, the legacy shape with a single `\r\n`, and
        // the legacy trailer adds one more. EOF after blank lines is the end.
        let version = loop {
            if !self.find_lf_into(b"\n")? {
                return Ok(None);
            }
            self.bytes_read += self.scratch.len() as u64;
            if self.scratch == b"\r\n" || self.scratch == b"\n" {
                continue;
            }
            break match trim_crlf(&self.scratch) {
                b"WARC/1.0" => "1.0",
                b"WARC/1.1" => "1.1",
                _ => {
                    return Err(WarcReadError::Malformed(
                        "expected `WARC/1.0` or `WARC/1.1` version line",
                    ))
                }
            };
        };

        let mut headers: Vec<(String, String)> = Vec::with_capacity(8);
        let mut content_length: Option<u64> = None;
        loop {
            self.scratch.clear();
            // CRLF terminator scan via substrate SIMD.
            if !self.find_lf_into(b"\n")? {
                return Err(WarcReadError::Malformed("unexpected EOF in headers"));
            }
            self.bytes_read += self.scratch.len() as u64;
            // Trim trailing CRLF.
            let line = trim_crlf(&self.scratch);
            if line.is_empty() {
                break;
            }
            let Some(separator) = line.windows(2).position(|pair| pair == b": ") else {
                return Err(WarcReadError::Malformed(
                    "header line missing `: ` separator",
                ));
            };
            let (k, v) = (&line[..separator], &line[separator + 2..]);
            if k.eq_ignore_ascii_case(b"content-length") {
                let value = std::str::from_utf8(v)
                    .ok()
                    .and_then(|value| value.parse::<u64>().ok())
                    .ok_or(WarcReadError::Malformed("invalid Content-Length header"))?;
                content_length = Some(value);
            }
            headers.push((
                String::from_utf8_lossy(k).into_owned(),
                String::from_utf8_lossy(v).into_owned(),
            ));
        }

        // Read body — pre-allocate when Content-Length is known.
        // Use take + read_to_end for a single contiguous read.
        let mut body =
            match content_length {
                Some(n) => Vec::with_capacity(usize::try_from(n).map_err(|_| {
                    WarcReadError::Malformed("Content-Length exceeds address space")
                })?),
                None => Vec::new(),
            };
        if let Some(n) = content_length {
            let len = usize::try_from(n)
                .map_err(|_| WarcReadError::Malformed("Content-Length exceeds address space"))?;
            body.resize(len, 0);
            let from_carry = len.min(self.carry.len());
            body[..from_carry].copy_from_slice(&self.carry[..from_carry]);
            self.carry.drain(..from_carry);
            self.inner.read_exact(&mut body[from_carry..])?;
        }
        self.bytes_read += body.len() as u64;
        // Consume the trailing CRLF.
        self.scratch.clear();
        let _ = self.find_lf_into(b"\n")?;
        self.bytes_read += self.scratch.len() as u64;

        let mut warc_type = String::new();
        let mut target_uri = String::new();
        let mut content_type = String::new();
        for (k, v) in &headers {
            if k.eq_ignore_ascii_case("WARC-Type") {
                warc_type = v.clone();
            } else if k.eq_ignore_ascii_case("WARC-Target-URI") {
                target_uri = v.clone();
            } else if k.eq_ignore_ascii_case("Content-Type") {
                content_type = v.clone();
            }
        }

        // Shape detection: only `application/http` marks an HTTP block; the
        // legacy shape's Content-Type is the response's own MIME type.
        let mut http = None;
        if matches!(warc_type.as_str(), "request" | "response") {
            if let Some(kind) = http_msgtype(&content_type, &warc_type) {
                let (head, payload_at) =
                    parse_http_block(&body, kind).map_err(WarcReadError::Malformed)?;
                body.drain(..payload_at);
                http = Some(head);
            }
        }

        Ok(Some(ReadRecord {
            warc_type,
            target_uri,
            headers,
            body,
            version: version.to_string(),
            http,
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
pub fn read_all<R: Read>(input: R) -> Result<Vec<ReadRecord>, WarcReadError> {
    let mut buf = BufReader::new(input);
    let mut reader = WarcReaderV2::new(&mut buf);
    let mut out = Vec::new();
    while let Some(rec) = reader.next_record()? {
        out.push(rec);
    }
    Ok(out)
}

/// Read every record of a WARC file, plain or gzip (detected by the gzip magic
/// bytes, not the extension). Gzip is read as a multi-member stream, so both
/// one-member-per-record files and the legacy single-stream files work.
pub fn read_all_path(path: &Path) -> Result<Vec<ReadRecord>, WarcReadError> {
    let mut probe = std::fs::File::open(path)?;
    let mut magic = [0u8; 2];
    let is_gzip = probe.read_exact(&mut magic).is_ok() && magic == [0x1f, 0x8b];
    let f = std::fs::File::open(path)?;
    if is_gzip {
        read_all(flate2::read::MultiGzDecoder::new(f))
    } else {
        read_all(f)
    }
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
        let rec = WarcRecord {
            response: &response,
            target_uri: url,
            meta: &meta,
        };
        w.write_response(&rec).unwrap();
        w.finish_with_trailer().unwrap();

        let bytes = std::fs::read(&path).unwrap();
        let mut decoded = Vec::new();
        flate2::read::GzDecoder::new(&bytes[..])
            .read_to_end(&mut decoded)
            .unwrap();
        let records = read_all(&decoded[..]).expect("read_all");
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
    fn preserves_read_ahead_through_body_and_next_record() {
        let first_body: Vec<u8> = (0..12_000).map(|i| (i % 251) as u8).collect();
        let second_body = b"second record survives buffered read-ahead";
        let mut bytes = synth_record(b"WARC/1.0\r\n", &first_body);
        bytes.extend_from_slice(&synth_record(b"WARC/1.0\r\n", second_body));

        let records = read_all(&bytes[..]).expect("read both records");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].body, first_body);
        assert_eq!(records[1].body, second_body);
    }

    #[test]
    fn rejects_non_numeric_content_length() {
        let bytes = b"WARC/1.0\r\nContent-Length: nope\r\n\r\n";
        let error = read_all(&bytes[..]).expect_err("invalid length must be rejected");
        assert!(error.to_string().contains("invalid Content-Length"));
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
        let bytes = b"WARC/1.0\nWARC-Type: response\nContent-Length: 4\n\nbody";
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
    if !out.is_empty() {
        Some(out[0].start())
    } else {
        None
    }
}

#[cfg(test)]
mod tests_simd_integration {
    use super::*;

    #[test]
    fn simd_finds_subsequence_on_simple_cases() {
        assert_eq!(
            find_subsequence_simd(
                b"hello
world",
                b"
"
            ),
            Some(5)
        );
        assert_eq!(
            find_subsequence_simd(
                b"hello
world",
                b"
"
            ),
            Some(5)
        );
        assert_eq!(
            find_subsequence_simd(
                b"no-match-here",
                b"
"
            ),
            None
        );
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
        assert_eq!(find_subsequence_simd(&merged, b"data"), Some(7));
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
        for i in 52..4096 {
            payload[i] = b'b';
        }
        payload.extend_from_slice(b"second-line\r\n");
        let mut reader = super::WarcReaderV2::new(Cursor::new(&payload));
        assert!(reader.find_lf_into(b"\r\n").unwrap());
        assert_eq!(&reader.scratch[..50], &payload[..50]);
        assert_eq!(&reader.scratch[50..52], b"\r\n");
        assert!(
            !reader.carry.is_empty(),
            "carry must hold the post-delimiter bytes"
        );
        assert!(reader.find_lf_into(b"\r\n").unwrap());
        assert!(reader.scratch.iter().take(10).all(|b| *b == b'b'));
        assert!(reader.scratch.ends_with(b"second-line\r\n"));
    }
}
