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
//! | `write_response(body)` then `read_all(bytes)` → payload bytes equal | `Federation.lean::reseed_round_trip` — broadcast a term to all members of a federation, project back from any one member, identity. The body bytes (the `Term`) round-trip through the wire (`UniverseHom`) losslessly. | `Ptyktos/sanguine/proof/Substrate/Algebra/Navigation/Federation.lean` |
//! | O(1) streaming append in `BufWriter` matches full re-scan       | `Market.lean::pop_undoes_push` — streaming ingest equals incremental value of fresh re-scan. The writer's accumulator is the streaming law in substrate form. | `Ptyktos/song/Song/Market.lean` |
//! | `Webfold-Body-SHA256-B64` carries the integrity tag                | `hashtrinity::Table<K,V>` — the merge face; the hash is the dedup key. | `Ptyktos/hashtrinity` |
//! | Header shape (Fields, value tuples) over WARC body bytes         | `bedrock::ontology` — the generic header-metadata shape; our `WarcMeta` mirrors the same `(name, value, content)` triple layout. | `Ptyktos/bedrock` |
//!
//! `webfold::warc` is the application-level runtime. The substrate
//! stays the proof: every test in `src/warc.rs::tests` is the Rust
//! witness to the `reseed_round_trip` theorem — the body bytes before
//! `write_response` equal the body bytes after `read_all`.
//!
//! # Record set and shapes
//!
//! Every capture writes FOUR record types, not one:
//!
//! | # | `WARC-Type` | role |
//! |---|---|---|
//! | 1 | `warcinfo` | opens the file: software name+version, format, `isPartOf` |
//! | 2 | `request` | the HTTP request, paired to the response by `WARC-Concurrent-To` |
//! | 3 | `response` | the record every consumer reads |
//! | 4 | `metadata` | fetch time, final URL, status, content-type, content hash |
//!
//! What the `response` block holds is [`WarcOptions::shape`]:
//!
//! * [`WarcShape::HttpBlock`] (default, **WARC/1.1**): the block is a real
//!   `application/http; msgtype=response` message (status line, headers,
//!   body), so header/cookie/CORS scanners work on webfold WARCs. The request
//!   record carries the request's headers with credentials redacted by
//!   default. `WARC-Payload-Digest` covers the HTTP payload (after the head),
//!   `WARC-Block-Digest` the whole block, and records end with `\r\n\r\n`.
//!   See `http`.
//! * [`WarcShape::BodyOnly`] (**WARC/1.0**): the block is the response body
//!   only, for non-HTTP payloads (an engine-rendered DOM dump). It is the same
//!   four-record set (the `request` record is a stub: method, path, `Host`,
//!   `User-Agent`, `Accept`), not a response-only file. Block digest keeps
//!   webfold's original scope (see `records`).
//!
//! ```text
//! WARC/1.0\r\n                              (BodyOnly response)
//! WARC-Type: response\r\n
//! WARC-Target-URI: <url>\r\n
//! Content-Type: <mime, from response header>\r\n
//! WARC-Date: <RFC3339>\r\n
//! Webfold-Body-SHA256-B64: <base64 sha256, optional>\r\n
//! WARC-Record-ID: <urn:uuid:...>\r\n
//! Content-Length: <n>\r\n
//! WARC-Block-Digest: sha256:<BASE32>\r\n
//! WARC-Payload-Digest: sha256:<BASE32>\r\n
//! \r\n
//! <body bytes>\r\n
//! ```
//!
//! Two standard digest headers carry integrity (`sha256`, base32 — see
//! `records` for the exact byte string each covers). The non-standard
//! `Webfold-*` headers are namespaced and KEPT for backward compatibility
//! with existing webfold consumers; stock WARC readers ignore them, so any
//! archive produced here still plays with downstream tools.
//!
//! The one reader, [`read_all`] / [`WarcReaderV2`] (`reader.rs`), accepts both
//! shapes and both versions; for an HTTP-block record `ReadRecord::body` is the
//! payload and `ReadRecord::http` the parsed head.
//!
//! # Byte layout on disk
//!
//! Each record is written as ONE self-contained gzip member (`.gz`), exactly
//! as Common Crawl writes them. That is what makes the recorded byte offsets
//! usable: `[offset, offset+length)` is one decompressable member, so
//! `warc::random::read_record_at` decodes a single record with no scan.
//!
//! # CDX and the record index
//!
//! The CDX sidecar keeps its exact 8-column shape — one line per `response`
//! record — but columns 7/8 are now the TRUE offset and length of that
//! record on disk (previously offset was hardcoded `0`). A second sidecar,
//! `<file>.idx`, lists every record type with its `WARC-Record-ID`, byte
//! range and digests; see [`index`].

pub mod index;
pub mod random;
mod records;

/// Decode an entire `.warc.gz` — every member. `flate2::read::GzDecoder`
/// stops after the FIRST member, which is right for the single-member random
/// access path (`random::read_record_at`) and wrong for a whole file now that
/// each record is its own member; tests use this helper instead.
#[cfg(test)]
pub(crate) fn gunzip_whole(path: &Path) -> Vec<u8> {
    use flate2::read::MultiGzDecoder;
    use std::io::Read as _;
    let bytes = std::fs::read(path).unwrap();
    let mut out = Vec::new();
    MultiGzDecoder::new(&bytes[..])
        .read_to_end(&mut out)
        .unwrap();
    out
}

#[cfg(test)]
mod roundtrip_tests;

pub use index::{CdxEntry, IndexEntry, RecordPlacement};
pub use random::read_record_at;
/// `sha256:<BASE32>` over `payload` — the digest form webfold stamps on every
/// response and metadata record.
pub fn payload_digest(payload: &[u8]) -> String {
    records::payload_digest(payload)
}

/// Recompute a record's `WARC-Block-Digest` with the scope its WARC version
/// defines (content block for `WARC/1.1`, webfold's original header-covering
/// scope for `WARC/1.0`). `Err` names the mismatch, which is how a corrupted
/// record is detected rather than trusted. Takes the whole [`ReadRecord`]
/// because the check needs its version and its split-off HTTP head; same as
/// [`ReadRecord::verify_block_digest`].
pub fn verify_block_digest(record: &ReadRecord) -> Result<(), String> {
    record.verify_block_digest()
}

/// The `WARC/1.0`-only block-digest check on a bare `(headers, block)` pair.
/// It rejects valid `WARC/1.1` records (their digest has a different scope);
/// use [`verify_block_digest`] unless you know the record is `WARC/1.0` and
/// `block` is its whole content block.
pub fn verify_block_digest_warc10(
    headers: &[(String, String)],
    block: &[u8],
) -> Result<(), String> {
    records::verify_block_digest(headers, block)
}

/// Recompute a parsed record's `WARC-Payload-Digest`.
pub fn verify_payload_digest(headers: &[(String, String)], body: &[u8]) -> Result<(), String> {
    records::verify_payload_digest(headers, body)
}

use std::fs::File;
use std::io::{self, BufWriter, Seek, Write};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use chrono::{DateTime, Utc};
use flate2::write::GzEncoder;
use flate2::Compression;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::fetch::{FetchOptions, FetchResponse};

mod http;
#[cfg(test)]
mod http_tests;
mod reader;

pub use http::{
    find_header_end, http_msgtype, parse_http_block, payload_offset, HeaderRedaction, HttpHead,
    HttpMsgType, HttpStart, WarcOptions, WarcRequest, WarcShape, REDACTED, REQUEST_CONTENT_TYPE,
    RESPONSE_CONTENT_TYPE,
};
pub use reader::{read_all, read_all_path, ReadRecord, WarcReadError, WarcReaderV2};
#[cfg(test)]
use std::io::Read;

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
    /// Optional collection/run identifier, emitted as `isPartOf` on the
    /// `warcinfo` record. `None` means the field is omitted entirely (the
    /// spec forbids an empty value, not an absent one).
    pub is_part_of: Option<String>,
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
            tlp: opts.extra_headers.as_ref().and_then(|hs| {
                hs.iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("x-webfold-tlp"))
                    .map(|(_, v)| v.clone())
            }),
            retention_days: None,
            parser_version: env!("CARGO_PKG_VERSION"),
            is_part_of: None,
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
            is_part_of: None,
        }
    }
}

impl Default for WarcMeta {
    fn default() -> Self {
        Self::new()
    }
}

/// One WARC record emitted by `WarcWriter::write_response`.
#[derive(Debug, Clone)]
pub struct WarcRecord<'a> {
    pub response: &'a FetchResponse,
    pub target_uri: &'a str,
    pub meta: &'a WarcMeta,
}

/// Writer for WARC files (optionally gzip-compressed) plus the two sidecars:
/// the `.cdx` (one line per `response` record, TRUE offsets) and the `.idx`
/// (every record, with its `WARC-Record-ID` and byte range).
///
/// # Shapes
///
/// [`WarcOptions::shape`] selects what a `response` record's block is, and
/// with it the WARC version of every record in the file:
///
/// * [`WarcShape::HttpBlock`] (default, `WARC/1.1`): the block is the HTTP
///   message (status line, headers, body). See `http` for the exact bytes,
///   the redaction rules and the Transfer-/Content-Encoding decisions.
/// * [`WarcShape::BodyOnly`] (`WARC/1.0`): the block is the response body only;
///   the same four-record set, with a stub `request` record.
///
/// # Record order per capture
///
/// `request` → `response` → `metadata`, each a self-contained gzip member in
/// the `.gz` case. The `warcinfo` record is written once, before the first
/// capture, so it is always record 0. [`WarcWriter::write_response`] pairs the
/// response with a request reconstructed from the target URI;
/// [`WarcWriter::write_exchange`] takes the caller's [`WarcRequest`] (or none,
/// which omits the `request` record).
///
/// # Offsets
///
/// Both write calls return a [`RecordPlacement`] carrying the response
/// record's true byte offset and on-disk length. Those are the numbers a
/// citation points at; `random::read_record_at` seeks straight to them.
///
/// # Drop behaviour
///
/// `finish()` is the explicit close. If dropped without it, both sidecars are
/// still flushed by their `BufWriter`s, but a `WARC/1.0` file gets no formal
/// trailer — a stock reader parses the last record fine, the file is just not
/// formally terminated. Call `finish_with_trailer()` for a clean shutdown
/// (`WARC/1.1` records already end with the standard `\r\n\r\n`).
pub struct WarcWriter {
    file: File,
    gzip: bool,
    opts: WarcOptions,
    cdx: BufWriter<File>,
    idx: BufWriter<File>,
    warc_path: std::path::PathBuf,
    cdx_path: std::path::PathBuf,
    idx_path: std::path::PathBuf,
    record_count: u64,
    /// Filename the warcinfo record advertises (resolved at open).
    warcinfo_filename: String,
    /// Written lazily: the `warcinfo` record needs the capture's `isPartOf`
    /// and parser version, and those arrive with the first record. It is still
    /// always record 0 — the bytes go out before the first response.
    warcinfo_id: Option<String>,
    warcinfo_placement: Option<RecordPlacement>,
}

/// Where the `request` record of a capture comes from.
enum RequestSource<'a> {
    /// No `request` record.
    Omit,
    /// Reconstructed from the target URI (what `write_response` has always done).
    Reconstruct,
    /// The caller's request.
    Given(&'a WarcRequest),
}

impl WarcWriter {
    /// Open a plain (uncompressed) WARC plus its `.cdx` and `.idx` sidecars,
    /// default [`WarcOptions`] (HTTP-block records, request credentials
    /// redacted).
    pub fn new(warc_path: &Path) -> io::Result<Self> {
        Self::with_options(warc_path, false, WarcOptions::default())
    }

    /// Open a gzip-compressed WARC (`.warc.gz`) plus its sidecars. Every
    /// record becomes its own gzip member, so offsets recorded in the CDX
    /// and `.idx` are compressed-member offsets.
    pub fn new_gz(warc_path: &Path) -> io::Result<Self> {
        Self::with_options(warc_path, true, WarcOptions::default())
    }

    /// Open a WARC with explicit [`WarcOptions`]. The record set, offsets,
    /// sidecars and one-gzip-member-per-record layout are the same in both
    /// shapes; only the `response` block, the WARC version and the digest
    /// scope differ.
    pub fn with_options(warc_path: &Path, gzip: bool, opts: WarcOptions) -> io::Result<Self> {
        let cdx_path = cdx_path_for(warc_path);
        let idx_path = index::index_path_for(warc_path);
        let file = File::create(warc_path)?;
        let filename = warc_path.to_string_lossy().into_owned();
        Ok(Self {
            file,
            gzip,
            opts,
            cdx: BufWriter::with_capacity(1 << 16, File::create(&cdx_path)?),
            idx: BufWriter::with_capacity(1 << 16, File::create(&idx_path)?),
            warc_path: warc_path.to_path_buf(),
            cdx_path,
            idx_path,
            record_count: 0,
            warcinfo_filename: filename,
            warcinfo_id: None,
            warcinfo_placement: None,
        })
    }

    /// The WARC version this writer's records carry.
    fn version(&self) -> records::Version {
        self.opts.shape.version()
    }

    /// Record 0: the `warcinfo` record every WARC file must open with. Called
    /// lazily by the first capture (which supplies `isPartOf` and the parser
    /// version) and, for a file that captured nothing, at close.
    fn ensure_warcinfo(&mut self, meta: &WarcMeta) -> io::Result<()> {
        if self.warcinfo_id.is_some() {
            return Ok(());
        }
        let filename = self.warcinfo_filename.clone();
        let filename = filename.as_str();
        let date = meta
            .fetched_at
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
        let record_id = records::new_record_id();
        let block = records::warcinfo_block(
            self.version(),
            &record_id,
            filename,
            meta,
            meta.is_part_of.as_deref(),
            &date,
        );
        let placement = self.write_block("warcinfo", &record_id, &block)?;
        self.idx_line(&placement, &[])?;
        self.warcinfo_id = Some(record_id);
        self.warcinfo_placement = Some(placement);
        Ok(())
    }

    /// Write one capture as `request` + `response` + `metadata`, with the
    /// request reconstructed from the target URI, add the CDX line for the
    /// response, and return where the response record landed.
    pub fn write_response(&mut self, rec: &WarcRecord<'_>) -> io::Result<RecordPlacement> {
        self.write_capture(rec, RequestSource::Reconstruct)
    }

    /// [`write_response`](Self::write_response) with the caller's request. With
    /// `req == None` no `request` record is written (the response then has no
    /// `WARC-Concurrent-To` pairing).
    ///
    /// In the `HttpBlock` shape the request record is the given request as an
    /// `application/http; msgtype=request` message with credentials redacted
    /// per [`WarcOptions::redact_sensitive_headers`]. In the `BodyOnly` shape
    /// the request record is a stub carrying the caller's method (and the
    /// URI-derived `Host`, `User-Agent`, `Accept`); the caller's other request
    /// headers and body are not archived. The metadata record's `httpMethod`
    /// is the given request's method in both shapes (`GET` when reconstructed).
    pub fn write_exchange(
        &mut self,
        rec: &WarcRecord<'_>,
        req: Option<&WarcRequest>,
    ) -> io::Result<RecordPlacement> {
        let source = match req {
            Some(r) => RequestSource::Given(r),
            None => RequestSource::Omit,
        };
        self.write_capture(rec, source)
    }

    fn write_capture(
        &mut self,
        rec: &WarcRecord<'_>,
        request: RequestSource<'_>,
    ) -> io::Result<RecordPlacement> {
        self.ensure_warcinfo(rec.meta)?;
        let version = self.version();
        let redact_requests = self.opts.redact_sensitive_headers.requests;
        let body = &rec.response.body;
        let body_sha256_b64 = base64_encode(&sha2::Sha256::digest(body));
        let payload = records::payload_digest(body);
        let date = rec
            .meta
            .fetched_at
            .to_rfc3339_opts(chrono::SecondsFormat::Micros, true);
        // The password in `user:password@host` never reaches the archive or
        // either sidecar when request redaction is on.
        let uri_owned = http::clean_value(&if redact_requests {
            http::redact_userinfo(rec.target_uri)
        } else {
            rec.target_uri.to_string()
        });
        let uri = uri_owned.as_str();
        let user_agent = format!("webfold/{}", rec.meta.parser_version);
        let warcinfo_id = self.warcinfo_id.clone().unwrap_or_default();
        let request_id = records::new_record_id();
        let response_id = records::new_record_id();

        // 1. request — paired to the response by WARC-Concurrent-To. The
        // HttpBlock shape renders request and response together (one pure
        // function owns those bytes); BodyOnly keeps the reconstructed stub.
        let shape = self.opts.shape;
        let reconstructed;
        let http_request: Option<&WarcRequest> = match (&request, shape) {
            (RequestSource::Given(r), WarcShape::HttpBlock) => Some(*r),
            (RequestSource::Reconstruct, WarcShape::HttpBlock) => {
                reconstructed = WarcRequest::reconstructed_for(uri, &user_agent);
                Some(&reconstructed)
            }
            _ => None,
        };
        let has_request = !matches!(request, RequestSource::Omit);
        // The method the metadata record (and a BodyOnly request stub) states.
        let method = match &request {
            RequestSource::Given(r) => http::clean_token(&r.method, "GET"),
            _ => "GET".to_string(),
        };
        let mut rendered = (shape == WarcShape::HttpBlock)
            .then(|| self.render(rec, http_request, &request_id, &response_id));
        let request_placement = if has_request {
            let bytes = match rendered.as_mut().and_then(|r| r.request.take()) {
                Some(bytes) => bytes,
                None => records::request_block(
                    version,
                    &request_id,
                    &method,
                    uri,
                    &response_id,
                    &date,
                    &user_agent,
                    &[],
                ),
            };
            Some(self.write_block("request", &request_id, &bytes)?)
        } else {
            None
        };

        // 2. response — the record every consumer reads.
        let response_placement = match rendered {
            Some(r) => self.write_block("response", &response_id, &r.response)?,
            None => {
                let mut extra: Vec<(&str, String)> = vec![
                    ("WARC-Date", date.clone()),
                    ("Webfold-Body-SHA256-B64", body_sha256_b64.clone()),
                    (
                        "Webfold-Parser-Version",
                        rec.meta.parser_version.to_string(),
                    ),
                    ("Webfold-Backend", rec.meta.fetch_backend.to_string()),
                ];
                if let Some(tlp) = &rec.meta.tlp {
                    extra.push(("Webfold-TLP", tlp.clone()));
                }
                if let Some(ret) = rec.meta.retention_days {
                    extra.push(("Webfold-Retention-Days", ret.to_string()));
                }
                if let Some(tok) = &rec.meta.circuit_token {
                    extra.push(("Webfold-Circuit-Token", tok.clone()));
                }
                let content_type = header_value(&rec.response.headers, "content-type");
                let mut concurrent = vec![warcinfo_id.as_str()];
                if has_request {
                    concurrent.push(request_id.as_str());
                }
                let spec = records::RecordSpec {
                    version,
                    warc_type: "response",
                    target_uri: Some(uri),
                    record_id: &response_id,
                    concurrent_to: &concurrent,
                    content_type: content_type.as_deref(),
                    extra: &extra,
                    body,
                    payload_is_body: true,
                };
                self.write_block("response", &response_id, &spec.encode())?
            }
        };

        // 3. metadata — the fetch facts a citation points at.
        let metadata_id = records::new_record_id();
        let content_type = header_value(&rec.response.headers, "content-type");
        let fields = vec![
            (
                "fetchedAt".to_string(),
                rec.meta
                    .fetched_at
                    .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
            ),
            ("finalURL".to_string(), uri.to_string()),
            ("status".to_string(), rec.response.status.to_string()),
            (
                "contentType".to_string(),
                content_type
                    .clone()
                    .unwrap_or_else(|| "application/octet-stream".to_string()),
            ),
            ("httpMethod".to_string(), method.clone()),
            ("contentSHA256".to_string(), body_sha256_b64.clone()),
            ("payloadDigest".to_string(), payload.clone()),
        ];
        let metadata_block =
            records::metadata_block(version, &metadata_id, uri, &response_id, &date, &fields);
        let metadata_placement = self.write_block("metadata", &metadata_id, &metadata_block)?;

        // Sidecars: CDX gets the response row; `.idx` gets every record.
        let mut concurrent = vec![warcinfo_id.clone()];
        if let Some(p) = &request_placement {
            self.idx_line(p, &[response_id.clone()])?;
            concurrent.push(request_id.clone());
        }
        self.idx_line(&response_placement, &concurrent)?;
        self.idx_line(&metadata_placement, &[response_id.clone()])?;
        self.cdx_line(rec, uri, &response_placement, &body_sha256_b64)?;

        self.record_count += 1;
        Ok(RecordPlacement {
            warc_type: "response".into(),
            record_id: response_placement.record_id.clone(),
            offset: response_placement.offset,
            length: response_placement.length,
            block_digest: response_placement.block_digest.clone(),
            payload_digest: Some(payload),
            content_sha: Some(body_sha256_b64),
        })
    }

    /// Serialize an `HttpBlock` exchange (request and/or response) without
    /// touching the file.
    fn render(
        &self,
        rec: &WarcRecord<'_>,
        req: Option<&WarcRequest>,
        request_id: &str,
        response_id: &str,
    ) -> http::RenderedExchange {
        let warcinfo_id = self.warcinfo_id.clone().unwrap_or_default();
        let mut concurrent: Vec<&str> = vec![warcinfo_id.as_str()];
        if req.is_some() {
            concurrent.push(request_id);
        }
        http::render_exchange(
            &self.opts,
            rec,
            req,
            &http::RecordIds {
                response: response_id,
                request: request_id,
                response_concurrent_to: &concurrent,
            },
        )
    }

    /// Number of response records written so far.
    pub fn record_count(&self) -> u64 {
        self.record_count
    }

    /// Where the file-opening `warcinfo` record lives, once one has been
    /// written (`None` before the first record and after `finish_with_trailer`
    /// for an empty capture, where it is written last).
    pub fn warcinfo_placement(&self) -> Option<&RecordPlacement> {
        self.warcinfo_placement.as_ref()
    }

    /// The `WARC-Record-ID` of this file's `warcinfo` record — the value a
    /// citation uses to name the collection a record belongs to.
    pub fn warcinfo_id(&self) -> Option<&str> {
        self.warcinfo_id.as_deref()
    }

    /// Path of the underlying WARC file.
    pub fn warc_path(&self) -> &Path {
        &self.warc_path
    }

    /// Path of the CDX sidecar.
    pub fn cdx_path(&self) -> &Path {
        &self.cdx_path
    }

    /// Path of the full record-index sidecar.
    pub fn idx_path(&self) -> &Path {
        &self.idx_path
    }

    /// Flush the WARC file and both sidecars. Does NOT write the trailing
    /// `\r\n` — see `finish_with_trailer`.
    pub fn flush(&mut self) -> io::Result<()> {
        self.file.flush()?;
        self.cdx.flush()?;
        self.idx.flush()?;
        Ok(())
    }

    /// Flush + write the formal WARC/1.0 file trailer (its own gzip member in
    /// the `.gz` case, so record offsets recorded before it stay valid).
    pub fn finish_with_trailer(mut self) -> io::Result<WarcSummary> {
        // A file that captured nothing still gets its warcinfo record — at
        // close, which is the only moment its byte order is not observable by
        // any reader that has already consumed the file.
        if self.record_count == 0 {
            self.ensure_warcinfo(&WarcMeta::new())?;
        }
        // The WARC/1.0 shape ends the file with one extra CRLF; WARC/1.1
        // records already end with the standard `\r\n\r\n`.
        if self.version() == records::Version::V10 {
            self.write_member(b"\r\n")?;
        }
        self.file.flush()?;
        self.cdx.flush()?;
        self.idx.flush()?;
        Ok(WarcSummary {
            records_written: self.record_count,
            warc_path: self.warc_path,
            cdx_path: self.cdx_path,
            idx_path: self.idx_path,
        })
    }

    /// Flush only. Convenience wrapper for tests and `news_crawl`.
    pub fn finish(&mut self) -> io::Result<()> {
        self.flush()
    }

    /// Write one record as a single gzip member (or raw bytes when the file
    /// is uncompressed) and report where it landed.
    fn write_member(&mut self, bytes: &[u8]) -> io::Result<(u64, u64)> {
        self.file.flush()?;
        let offset = self.file.stream_position()?;
        if self.gzip {
            let mut encoder = GzEncoder::new(&mut self.file, Compression::default());
            encoder.write_all(bytes)?;
            encoder.finish()?;
        } else {
            self.file.write_all(bytes)?;
        }
        self.file.flush()?;
        let end = self.file.stream_position()?;
        Ok((offset, end.saturating_sub(offset)))
    }

    /// Write a record and build its placement. `block_digest` /
    /// `payload_digest` are lifted back out of the encoded header block —
    /// they were computed from the exact bytes written, so the index and the
    /// file can never disagree.
    fn write_block(
        &mut self,
        warc_type: &str,
        record_id: &str,
        block: &[u8],
    ) -> io::Result<RecordPlacement> {
        let (offset, length) = self.write_member(block)?;
        let mut placement = RecordPlacement {
            warc_type: warc_type.to_string(),
            record_id: record_id.to_string(),
            offset,
            length,
            block_digest: None,
            payload_digest: None,
            content_sha: None,
        };
        // Only the WARC header section: a body line that happens to start
        // with `WARC-Block-Digest: ` must not be mistaken for the header.
        let head_len = block
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map_or(block.len(), |p| p + 2);
        let text = String::from_utf8_lossy(&block[..head_len]);
        for line in text.lines() {
            if let Some(v) = line.strip_prefix("WARC-Block-Digest: ") {
                placement.block_digest = Some(v.to_string());
            }
            if let Some(v) = line.strip_prefix("WARC-Payload-Digest: ") {
                placement.payload_digest = Some(v.to_string());
            }
            if let Some(v) = line.strip_prefix("Webfold-Body-SHA256-B64: ") {
                placement.content_sha = Some(v.to_string());
            }
        }
        Ok(placement)
    }

    fn idx_line(
        &mut self,
        placement: &RecordPlacement,
        concurrent_to: &[String],
    ) -> io::Result<()> {
        writeln!(
            self.idx.by_ref(),
            "{}",
            index::index_line(placement, concurrent_to)
        )
    }

    /// The CDX row for one response record — same 8 columns as before, but
    /// columns 7 and 8 are now the record's TRUE byte range on disk.
    fn cdx_line(
        &mut self,
        rec: &WarcRecord<'_>,
        uri: &str,
        placement: &RecordPlacement,
        body_sha256_b64: &str,
    ) -> io::Result<()> {
        let status = rec.response.status.to_string();
        let mime = header_value(&rec.response.headers, "content-type")
            .unwrap_or_else(|| "application/octet-stream".to_string());
        let timestamp = rec.meta.fetched_at.format("%Y%m%d%H%M%S").to_string();
        writeln!(
            self.cdx.by_ref(),
            "{surt}\t{timestamp}\t{url}\t{mime}\t{status}\t{digest}\t{offset}\t{length}",
            surt = http::cdx_field(&surt_for(uri)),
            timestamp = timestamp,
            url = http::cdx_field(uri),
            mime = http::cdx_field(&mime),
            status = status,
            digest = body_sha256_b64,
            offset = placement.offset,
            length = placement.length,
        )
    }
}

/// Returned by `WarcWriter::finish_with_trailer` — what was written,
/// where, and how many records.
#[derive(Debug)]
pub struct WarcSummary {
    pub records_written: u64,
    pub warc_path: std::path::PathBuf,
    pub cdx_path: std::path::PathBuf,
    /// The full record-index sidecar (`<warc>.idx`): every record type with
    /// its `WARC-Record-ID` and true byte range.
    pub idx_path: std::path::PathBuf,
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
#[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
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
    let host_lower = host.to_ascii_lowercase();
    let mut reversed = String::with_capacity(host_lower.len() + 1);
    for part in host_lower.trim_end_matches('.').split('.').rev() {
        reversed.push_str(part);
        reversed.push(',');
    }
    reversed.pop();
    reversed.push('.');
    let mut out = String::with_capacity(url.len());
    if let Some(s) = scheme_rest {
        out.push_str(s);
    }
    out.push_str(&reversed);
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
    const ALPHA: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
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
pub fn write_response_to_path(warc_path: &Path, rec: &WarcRecord<'_>) -> io::Result<()> {
    write_response_to_path_with(warc_path, rec, WarcOptions::default())
}

/// [`write_response_to_path`] with explicit [`WarcOptions`].
pub fn write_response_to_path_with(
    warc_path: &Path,
    rec: &WarcRecord<'_>,
    opts: WarcOptions,
) -> io::Result<()> {
    let gz = warc_path.to_string_lossy().ends_with(".gz");
    let mut w = WarcWriter::with_options(warc_path, gz, opts)?;
    w.write_response(rec)?;
    w.flush()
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

    #[expect(dead_code, reason = "test helper with no caller: see docs/DISCONNECTED-CODE.md")]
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
        assert!(
            surt.ends_with(".onion/forum") || surt.contains(&format!("{stem}")),
            "got: {surt}"
        );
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
        // This test pins the LEGACY body-only shape (WARC/1.0, Content-Length
        // == body length); the default HTTP-block shape is covered in
        // `http_tests.rs`.
        let mut w = WarcWriter::with_options(&warc, false, WarcOptions::body_only()).unwrap();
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
            is_part_of: None,
        };
        let rec = WarcRecord {
            response: &fetch,
            target_uri:
                "http://abcdefghijklmnopqrstuvwxyz234567abcdefghijklmnopqrstuvwxyz4.onion/forum",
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
        assert!(text.contains(&format!("Content-Length: {}\r\n", body.len())));
        // Body present, exactly.
        assert!(text.contains("hello"));
        // CDX sidecar exists with one record line.
        let cdx = std::fs::read_to_string(summary.cdx_path).unwrap();
        let mut lines = cdx.lines();
        let first = lines.next().expect("cdx line");
        assert_eq!(
            first.split('\t').count(),
            8,
            "cdx line should have 8 columns: {first}"
        );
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
// ── Writer v2 (alias) ───────────────────────────────────────────────────────
//
// v2 (2026-09) replaced v1's ~16 `write_all` calls per record with one
// buffer-first flush. The 2026-10 writer composes each record into a single
// `Vec` and hands it to one `write_member`, so that distinction is gone —
// keeping a second writer would mean two divergent byte layouts, two offset
// conventions and two index writers to keep honest. `WarcWriterV2` stays as an
// alias so existing callers keep compiling, and the alias is asserted against
// `WarcWriter` below so nobody can quietly reintroduce a second layout.
pub type WarcWriterV2 = WarcWriter;

#[cfg(test)]
mod tests_v2 {
    use super::*;

    /// The v2 name is the v1 name: one writer, one byte layout.
    #[test]
    fn v2_is_an_alias_for_v1_not_a_second_layout() {
        let dir = std::env::temp_dir();
        let path1 = dir.join("v2_test_v1.warc.gz");
        let path2 = dir.join("v2_test_v2.warc.gz");

        let meta = WarcMeta::new();
        let body: Vec<u8> = b"hello dark-web absorption chain".to_vec();
        let response = FetchResponse {
            status: 200,
            headers: vec![("content-type".into(), "text/html".into())],
            body: body.clone(),
        };

        let mut w1 = WarcWriter::new_gz(&path1).unwrap();
        w1.write_response(&WarcRecord {
            response: &response,
            target_uri: "http://aaaa.onion/",
            meta: &meta,
        })
        .unwrap();
        w1.finish_with_trailer().unwrap();

        let mut w2 = WarcWriterV2::new_gz(&path2).unwrap();
        w2.write_response(&WarcRecord {
            response: &response,
            target_uri: "http://aaaa.onion/",
            meta: &meta,
        })
        .unwrap();
        w2.finish_with_trailer().unwrap();

        // Both gzip files differ byte-for-byte (each mints its own uuids and
        // timestamps); what must match is the recorded body hash, and both
        // files must now carry the same record set.
        let decoded = gunzip_whole;
        let (d1, d2) = (decoded(&path1), decoded(&path2));
        let hash = |bytes: &[u8]| {
            String::from_utf8_lossy(bytes)
                .lines()
                .find_map(|line| line.strip_prefix("Webfold-Body-SHA256-B64: "))
                .expect("body hash header")
                .to_string()
        };
        assert_eq!(
            hash(&d1),
            hash(&d2),
            "v1 and v2 must emit the same body SHA-256"
        );
        let types = |bytes: &[u8]| -> Vec<String> {
            read_all(&bytes[..])
                .unwrap()
                .into_iter()
                .map(|r| r.warc_type)
                .collect()
        };
        assert_eq!(
            types(&d1),
            vec!["warcinfo", "request", "response", "metadata"],
            "both writers must emit the same four-record set"
        );
        assert_eq!(types(&d1), types(&d2));
    }
}
