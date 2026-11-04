//! Full HTTP exchanges as WARC/1.1 records.
//!
//! The original writer stored only the response BODY inside a `response`
//! record (the status lived in the `.cdx` sidecar, headers were dropped), so
//! downstream header/cookie/CORS/redirect analysis could not run on a
//! webfold-captured WARC. This module writes the standard shape instead:
//!
//! ```text
//! WARC/1.1                              WARC/1.1
//! WARC-Type: request                    WARC-Type: response
//! WARC-Target-URI: <uri>                WARC-Target-URI: <uri>
//! WARC-Date: <RFC3339>                  WARC-Date: <RFC3339, same instant>
//! WARC-Record-ID: <urn:uuid:..>         WARC-Record-ID: <urn:uuid:..>
//! WARC-Concurrent-To: <response id>     Content-Type: application/http; msgtype=response
//! Content-Type: application/http;       WARC-Payload-Digest: sha256:<base32>
//!   msgtype=request                     WARC-Block-Digest: sha256:<base32>
//! WARC-Block-Digest: sha256:<base32>    Webfold-*: ...
//! Content-Length: <block bytes>         Content-Length: <block bytes>
//!
//! GET /p HTTP/1.1\r\n...\r\n\r\n        HTTP/1.1 200 OK\r\n...\r\n\r\n<body>
//! ```
//!
//! # What "exactly as received" means here
//!
//! * Header names and values are written in received order and case. The
//!   only edits are listed below; each edit is announced in a `Webfold-*`
//!   WARC header so it is never silent.
//! * `FetchResponse` does not carry the HTTP version or reason phrase, so the
//!   status line is `HTTP/1.1 <status> <canonical reason>`; the record says so
//!   with `Webfold-Status-Line: reconstructed`.
//! * **Transfer-Encoding.** The `transport` crate de-chunks the body before
//!   `FetchResponse` exists, but leaves the `Transfer-Encoding` header. Writing
//!   that header next to a de-chunked body would make a standard reader try to
//!   de-chunk it again, so when `Transfer-Encoding` is present the header (and
//!   any `Content-Length`) is dropped, `Content-Length: <stored body bytes>` is
//!   written, and the original value is kept in
//!   `X-Webfold-Original-Transfer-Encoding`. Transfer codings other than
//!   `chunked` (for example `gzip, chunked`) are not decoded by webfold; the
//!   preserved header says what remains.
//! * **Content-Encoding.** Never touched. The native fetcher sends
//!   `Accept-Encoding: identity` and `transport` does not decompress, so a
//!   `Content-Encoding: gzip` body is stored as the compressed bytes received,
//!   and `WARC-Payload-Digest` is the digest of exactly those bytes.
//! * Header lines with an empty name or a name containing `:`, whitespace or a
//!   control byte cannot be represented and are dropped (counted in
//!   `Webfold-Dropped-Invalid-Headers`); CR, LF and NUL inside a value are
//!   replaced with a space so a value can never forge a header or a record.
//!
//! # Credentials
//!
//! Request headers `Authorization`, `Proxy-Authorization`, `Cookie` and
//! `Cookie2` are replaced by `[REDACTED]` by default, as is the password in
//! `user:password@` URL userinfo. Response `Set-Cookie`/`Set-Cookie2` are
//! written verbatim by default. Both choices are
//! [`WarcOptions::redact_sensitive_headers`]; the header NAME is always kept
//! (so analyzers still see that a cookie was sent) and the redacted names are
//! listed in `Webfold-Redacted-Headers`. With a redaction turned OFF the
//! secret is written verbatim into the archive: treat such a WARC as a secret.
//!
//! # Gzip and the CDX sidecar
//!
//! In `.warc.gz` mode every record is its own gzip member, so a record can be
//! read in isolation from `(offset, length)`. The `.cdx` line of an
//! `HttpBlock` record carries the real file offset of the `response` record
//! and its on-disk length (compressed length for gzip).

use chrono::SecondsFormat;
use sha2::{Digest, Sha256};

use super::records::Version;
use super::{base64_encode, WarcRecord};
use crate::fetch::{FetchOptions, FetchResponse};

/// Version line of the HTTP-block shape.
pub const VERSION_HTTP_BLOCK: &str = "WARC/1.1";
/// Version line of the legacy body-only shape.
#[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
pub const VERSION_BODY_ONLY: &str = "WARC/1.0";
/// WARC `Content-Type` of a stored HTTP response.
pub const RESPONSE_CONTENT_TYPE: &str = "application/http; msgtype=response";
/// WARC `Content-Type` of a stored HTTP request.
pub const REQUEST_CONTENT_TYPE: &str = "application/http; msgtype=request";
/// Replacement for a redacted header value.
pub const REDACTED: &str = "[REDACTED]";

/// Request headers that carry credentials.
const SENSITIVE_REQUEST_HEADERS: &[&str] =
    &["authorization", "proxy-authorization", "cookie", "cookie2"];
/// Response headers that set credentials.
const SENSITIVE_RESPONSE_HEADERS: &[&str] = &["set-cookie", "set-cookie2"];

/// Which record shape a writer emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum WarcShape {
    /// WARC/1.1 records; the `response` block is the HTTP message
    /// (`application/http; msgtype=response`) and the `request` record (when
    /// there is one) is the HTTP request message. The default.
    #[default]
    HttpBlock,
    /// WARC/1.0 records; the `response` block is the response body only (no
    /// status line, no response headers: the status lives in the metadata
    /// record and the `.cdx` sidecar). Kept for non-HTTP payloads (for example
    /// an engine-rendered DOM dump) and for producing compatibility fixtures.
    ///
    /// The record set is the same as `HttpBlock`'s: `warcinfo`, `request`,
    /// `response`, `metadata` (the `request` is omitted only by
    /// `WarcWriter::write_exchange(rec, None)`). The `request` record is a
    /// STUB: the caller's method, the target's path+query, `Host`,
    /// `User-Agent` and `Accept`. A caller-supplied `WarcRequest`'s other
    /// headers and body are not archived in this shape.
    BodyOnly,
}

impl WarcShape {
    /// The WARC version every record of this shape is written under.
    pub(super) fn version(self) -> Version {
        match self {
            Self::HttpBlock => Version::V11,
            Self::BodyOnly => Version::V10,
        }
    }
}

/// Which sensitive headers are replaced by [`REDACTED`] on write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeaderRedaction {
    /// Request `Authorization`, `Proxy-Authorization`, `Cookie`, `Cookie2`,
    /// and the password part of URL userinfo. Default `true`.
    pub requests: bool,
    /// Response `Set-Cookie`, `Set-Cookie2`. Default `false`.
    pub responses: bool,
}

impl Default for HeaderRedaction {
    fn default() -> Self {
        Self {
            requests: true,
            responses: false,
        }
    }
}

/// Writer options. `WarcOptions::default()` is the HTTP-block shape with
/// request-credential redaction on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WarcOptions {
    pub shape: WarcShape,
    pub redact_sensitive_headers: HeaderRedaction,
}

impl WarcOptions {
    /// The legacy body-only shape: WARC/1.0, the `response` block is the body
    /// only, and the request record is a stub (see [`WarcShape::BodyOnly`]).
    /// It still writes `warcinfo`, `request`, `response` and `metadata`.
    pub fn body_only() -> Self {
        Self {
            shape: WarcShape::BodyOnly,
            ..Self::default()
        }
    }
}

/// The request half of an exchange.
#[derive(Debug, Clone)]
pub struct WarcRequest {
    pub method: String,
    /// Request-target as sent (origin-form: path and query).
    pub target: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// `true` when rebuilt from [`FetchOptions`] rather than captured from the
    /// wire. The record carries `Webfold-Request-Reconstructed: true`.
    pub reconstructed: bool,
}

impl WarcRequest {
    /// Rebuild the request a fetch was configured to send: `GET`, the URL's
    /// path+query, `Host`, the configured `User-Agent` and the caller's
    /// `extra_headers`. It does NOT include headers the transport adds itself
    /// (`Accept`, `Accept-Encoding`, ...), so the record is marked
    /// reconstructed. Callers that captured the real request should build the
    /// struct directly with `reconstructed: false`.
    pub fn from_options(url: &str, opts: &FetchOptions) -> Self {
        let (host, target) = split_url(url);
        let mut headers = Vec::new();
        if !host.is_empty() {
            headers.push(("Host".to_string(), host));
        }
        if let Some(ua) = &opts.user_agent {
            headers.push(("User-Agent".to_string(), ua.clone()));
        }
        if let Some(extra) = &opts.extra_headers {
            headers.extend(extra.iter().cloned());
        }
        Self {
            method: "GET".to_string(),
            target,
            headers,
            body: Vec::new(),
            reconstructed: true,
        }
    }
}

impl WarcRequest {
    /// The request `write_response` pairs with a response when the caller has
    /// none: `GET` of the URI's path+query with `Host`, `User-Agent` and
    /// `Accept: */*`, marked reconstructed.
    pub(super) fn reconstructed_for(url: &str, user_agent: &str) -> Self {
        let (host, target) = split_url(url);
        let mut headers = Vec::new();
        if !host.is_empty() {
            headers.push(("Host".to_string(), host));
        }
        headers.push(("User-Agent".to_string(), user_agent.to_string()));
        headers.push(("Accept".to_string(), "*/*".to_string()));
        Self {
            method: "GET".to_string(),
            target,
            headers,
            body: Vec::new(),
            reconstructed: true,
        }
    }
}

/// Split `scheme://[userinfo@]host[:port]/path?query#frag` into the `Host`
/// header value (no userinfo) and the origin-form request target (no
/// fragment). Not a validator: unparsable input yields an empty host and `/`.
fn split_url(url: &str) -> (String, String) {
    let no_frag = url.split('#').next().unwrap_or("");
    let Some((_, rest)) = no_frag.split_once("://") else {
        return (String::new(), "/".to_string());
    };
    let auth_end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(auth_end);
    let host = authority.rsplit('@').next().unwrap_or("").to_string();
    let target = if tail.is_empty() {
        "/".to_string()
    } else if tail.starts_with('?') {
        format!("/{tail}")
    } else {
        tail.to_string()
    };
    (host, target)
}

/// Replace the password in `scheme://user:password@host/` with [`REDACTED`].
pub(super) fn redact_userinfo(uri: &str) -> String {
    let Some(scheme_end) = uri.find("://") else {
        return uri.to_string();
    };
    let rest = &uri[scheme_end + 3..];
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let Some(at) = authority.rfind('@') else {
        return uri.to_string();
    };
    let userinfo = &authority[..at];
    let Some((user, _password)) = userinfo.split_once(':') else {
        return uri.to_string();
    };
    format!(
        "{}://{}:{}{}",
        &uri[..scheme_end],
        user,
        REDACTED,
        &rest[at.min(auth_end)..]
    )
}

/// Canonical reason phrase for a status code (empty when unknown).
fn reason_phrase(status: u16) -> &'static str {
    match status {
        100 => "Continue",
        101 => "Switching Protocols",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        203 => "Non-Authoritative Information",
        204 => "No Content",
        205 => "Reset Content",
        206 => "Partial Content",
        300 => "Multiple Choices",
        301 => "Moved Permanently",
        302 => "Found",
        303 => "See Other",
        304 => "Not Modified",
        307 => "Temporary Redirect",
        308 => "Permanent Redirect",
        400 => "Bad Request",
        401 => "Unauthorized",
        402 => "Payment Required",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        406 => "Not Acceptable",
        408 => "Request Timeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "Length Required",
        412 => "Precondition Failed",
        413 => "Content Too Large",
        414 => "URI Too Long",
        415 => "Unsupported Media Type",
        416 => "Range Not Satisfiable",
        418 => "I'm a Teapot",
        421 => "Misdirected Request",
        422 => "Unprocessable Content",
        429 => "Too Many Requests",
        451 => "Unavailable For Legal Reasons",
        500 => "Internal Server Error",
        501 => "Not Implemented",
        502 => "Bad Gateway",
        503 => "Service Unavailable",
        504 => "Gateway Timeout",
        505 => "HTTP Version Not Supported",
        _ => "",
    }
}

/// RFC 4648 base32, upper-case, no padding (the WARC digest convention).
pub(super) fn base32_nopad(bytes: &[u8]) -> String {
    const ALPHA: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity((bytes.len() * 8).div_ceil(5));
    let mut acc: u32 = 0;
    let mut bits: u32 = 0;
    for &b in bytes {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(char::from(ALPHA[((acc >> bits) & 31) as usize]));
        }
        acc &= (1u32 << bits) - 1;
    }
    if bits > 0 {
        out.push(char::from(ALPHA[((acc << (5 - bits)) & 31) as usize]));
    }
    out
}

fn digest_label(bytes: &[u8]) -> String {
    format!("sha256:{}", base32_nopad(&Sha256::digest(bytes)))
}

fn push_header(buf: &mut Vec<u8>, name: &[u8], value: &[u8]) {
    buf.extend_from_slice(name);
    buf.extend_from_slice(b": ");
    buf.extend_from_slice(value);
    buf.extend_from_slice(b"\r\n");
}

fn push_header_u64(buf: &mut Vec<u8>, name: &[u8], value: u64) {
    push_header(buf, name, value.to_string().as_bytes());
}

/// Replace CR, LF and NUL with a space.
pub(super) fn clean_value(v: &str) -> String {
    v.chars()
        .map(|c| {
            if matches!(c, '\r' | '\n' | '\0') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

fn valid_header_name(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic() && b != b':')
}

/// What `render` changed in a header list, for the `Webfold-*` announcements.
#[derive(Default)]
struct HeaderReport {
    redacted: Vec<String>,
    dropped: usize,
}

impl HeaderReport {
    fn note_redacted(&mut self, name: &str) {
        if !self.redacted.iter().any(|n| n.eq_ignore_ascii_case(name)) {
            self.redacted.push(name.to_string());
        }
    }
}

fn push_http_header(
    out: &mut Vec<u8>,
    name: &str,
    value: &str,
    sensitive: bool,
    report: &mut HeaderReport,
) {
    if !valid_header_name(name) {
        report.dropped += 1;
        return;
    }
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b": ");
    if sensitive {
        report.note_redacted(name);
        out.extend_from_slice(REDACTED.as_bytes());
    } else {
        out.extend_from_slice(clean_value(value).as_bytes());
    }
    out.extend_from_slice(b"\r\n");
}

fn is_in(list: &[&str], name: &str) -> bool {
    list.iter().any(|s| name.eq_ignore_ascii_case(s))
}

fn response_block(resp: &FetchResponse, redact: bool, report: &mut HeaderReport) -> Vec<u8> {
    let mut b = Vec::with_capacity(resp.body.len() + 512);
    b.extend_from_slice(
        format!(
            "HTTP/1.1 {:03} {}\r\n",
            resp.status,
            reason_phrase(resp.status)
        )
        .as_bytes(),
    );
    let has_te = resp
        .headers
        .iter()
        .any(|(k, _)| k.eq_ignore_ascii_case("transfer-encoding"));
    let mut original_te: Vec<String> = Vec::new();
    for (k, v) in &resp.headers {
        if has_te && k.eq_ignore_ascii_case("transfer-encoding") {
            original_te.push(clean_value(v));
            continue;
        }
        if has_te && k.eq_ignore_ascii_case("content-length") {
            continue;
        }
        let sensitive = redact && is_in(SENSITIVE_RESPONSE_HEADERS, k);
        push_http_header(&mut b, k, v, sensitive, report);
    }
    if has_te {
        push_header_u64(&mut b, b"Content-Length", resp.body.len() as u64);
        push_header(
            &mut b,
            b"X-Webfold-Original-Transfer-Encoding",
            original_te.join(", ").as_bytes(),
        );
    }
    b.extend_from_slice(b"\r\n");
    b.extend_from_slice(&resp.body);
    b
}

/// Make a request-line token safe: no whitespace or control bytes.
pub(super) fn clean_token(s: &str, fallback: &str) -> String {
    let t: String = s
        .chars()
        .map(|c| if c.is_ascii_graphic() { c } else { '_' })
        .collect();
    if t.is_empty() {
        fallback.to_string()
    } else {
        t
    }
}

fn request_block(req: &WarcRequest, redact: bool, report: &mut HeaderReport) -> Vec<u8> {
    let mut b = Vec::with_capacity(req.body.len() + 512);
    b.extend_from_slice(
        format!(
            "{} {} HTTP/1.1\r\n",
            clean_token(&req.method, "GET"),
            clean_token(&req.target, "/")
        )
        .as_bytes(),
    );
    for (k, v) in &req.headers {
        let sensitive = redact && is_in(SENSITIVE_REQUEST_HEADERS, k);
        push_http_header(&mut b, k, v, sensitive, report);
    }
    b.extend_from_slice(b"\r\n");
    b.extend_from_slice(&req.body);
    b
}

fn push_report(buf: &mut Vec<u8>, report: &HeaderReport) {
    if !report.redacted.is_empty() {
        push_header(
            buf,
            b"Webfold-Redacted-Headers",
            report.redacted.join(", ").as_bytes(),
        );
    }
    if report.dropped > 0 {
        push_header_u64(
            buf,
            b"Webfold-Dropped-Invalid-Headers",
            report.dropped as u64,
        );
    }
}

/// Record IDs of one exchange (explicit so the golden fixture is exact).
pub(super) struct RecordIds<'a> {
    pub response: &'a str,
    pub request: &'a str,
    /// `WARC-Concurrent-To` lines of the `response` record, in order. The
    /// writer passes the file's `warcinfo` id and the paired request id; the
    /// golden fixture passes none.
    pub response_concurrent_to: &'a [&'a str],
}

/// The serialized records of one exchange, trailing `\r\n\r\n` included.
pub(super) struct RenderedExchange {
    pub request: Option<Vec<u8>>,
    pub response: Vec<u8>,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub target_uri: String,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub body_sha256_b64: String,
}

/// Serialize one exchange. Pure: no I/O, no clock, no randomness.
pub(super) fn render_exchange(
    opts: &WarcOptions,
    rec: &WarcRecord<'_>,
    req: Option<&WarcRequest>,
    ids: &RecordIds<'_>,
) -> RenderedExchange {
    let red = opts.redact_sensitive_headers;
    let target_uri = clean_value(&if red.requests {
        redact_userinfo(rec.target_uri)
    } else {
        rec.target_uri.to_string()
    });
    let date = rec
        .meta
        .fetched_at
        .to_rfc3339_opts(SecondsFormat::Micros, true);
    let body = &rec.response.body;
    let body_sha256_b64 = base64_encode(&Sha256::digest(body));

    let request = req.map(|rq| {
        let mut report = HeaderReport::default();
        let block = request_block(rq, red.requests, &mut report);
        let mut out = Vec::with_capacity(block.len() + 512);
        out.extend_from_slice(VERSION_HTTP_BLOCK.as_bytes());
        out.extend_from_slice(b"\r\n");
        push_header(&mut out, b"WARC-Type", b"request");
        push_header(&mut out, b"WARC-Target-URI", target_uri.as_bytes());
        push_header(&mut out, b"WARC-Date", date.as_bytes());
        push_header(&mut out, b"WARC-Record-ID", ids.request.as_bytes());
        push_header(&mut out, b"WARC-Concurrent-To", ids.response.as_bytes());
        push_header(&mut out, b"Content-Type", REQUEST_CONTENT_TYPE.as_bytes());
        if !rq.body.is_empty() {
            push_header(
                &mut out,
                b"WARC-Payload-Digest",
                digest_label(&rq.body).as_bytes(),
            );
        }
        push_header(
            &mut out,
            b"WARC-Block-Digest",
            digest_label(&block).as_bytes(),
        );
        if rq.reconstructed {
            push_header(&mut out, b"Webfold-Request-Reconstructed", b"true");
        }
        push_report(&mut out, &report);
        push_header_u64(&mut out, b"Content-Length", block.len() as u64);
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(&block);
        out.extend_from_slice(b"\r\n\r\n");
        out
    });

    let mut report = HeaderReport::default();
    let block = response_block(rec.response, red.responses, &mut report);
    let mut out = Vec::with_capacity(block.len() + 768);
    out.extend_from_slice(VERSION_HTTP_BLOCK.as_bytes());
    out.extend_from_slice(b"\r\n");
    push_header(&mut out, b"WARC-Type", b"response");
    push_header(&mut out, b"WARC-Target-URI", target_uri.as_bytes());
    push_header(&mut out, b"WARC-Date", date.as_bytes());
    push_header(&mut out, b"WARC-Record-ID", ids.response.as_bytes());
    for id in ids.response_concurrent_to {
        push_header(&mut out, b"WARC-Concurrent-To", id.as_bytes());
    }
    push_header(&mut out, b"Content-Type", RESPONSE_CONTENT_TYPE.as_bytes());
    push_header(
        &mut out,
        b"WARC-Payload-Digest",
        digest_label(body).as_bytes(),
    );
    push_header(
        &mut out,
        b"WARC-Block-Digest",
        digest_label(&block).as_bytes(),
    );
    if let Some(tlp) = &rec.meta.tlp {
        push_header(&mut out, b"Webfold-TLP", clean_value(tlp).as_bytes());
    }
    if let Some(ret) = rec.meta.retention_days {
        push_header_u64(&mut out, b"Webfold-Retention-Days", u64::from(ret));
    }
    push_header(
        &mut out,
        b"Webfold-Body-SHA256-B64",
        body_sha256_b64.as_bytes(),
    );
    push_header(
        &mut out,
        b"Webfold-Parser-Version",
        rec.meta.parser_version.as_bytes(),
    );
    if let Some(tok) = &rec.meta.circuit_token {
        push_header(
            &mut out,
            b"Webfold-Circuit-Token",
            clean_value(tok).as_bytes(),
        );
    }
    push_header(
        &mut out,
        b"Webfold-Backend",
        rec.meta.fetch_backend.as_bytes(),
    );
    push_header(&mut out, b"Webfold-Status-Line", b"reconstructed");
    push_report(&mut out, &report);
    push_header_u64(&mut out, b"Content-Length", block.len() as u64);
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(&block);
    out.extend_from_slice(b"\r\n\r\n");

    RenderedExchange {
        request,
        response: out,
        target_uri,
        body_sha256_b64,
    }
}

/// A CDX column value: tabs and line breaks would shift the columns.
pub(super) fn cdx_field(s: &str) -> String {
    s.chars()
        .map(|c| {
            if matches!(c, '\t' | '\r' | '\n') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

// ── Reading ────────────────────────────────────────────────────────────────

/// Which HTTP message a record's block holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HttpMsgType {
    Request,
    Response,
}

/// The start line of a parsed HTTP message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpStart {
    Response {
        version: String,
        status: u16,
        reason: String,
    },
    Request {
        method: String,
        target: String,
        version: String,
    },
}

/// A parsed HTTP head: start line and headers in stored order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpHead {
    pub start: HttpStart,
    pub headers: Vec<(String, String)>,
}

impl HttpHead {
    /// First header value with this name, case-insensitive.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }

    /// Status code of a response head.
    pub fn status(&self) -> Option<u16> {
        match &self.start {
            HttpStart::Response { status, .. } => Some(*status),
            HttpStart::Request { .. } => None,
        }
    }
}

/// Decide whether a record's block is an HTTP message. `None` means the
/// block is the legacy body-only shape (or a non-HTTP record).
///
/// Only a WARC `Content-Type` of `application/http` selects the HTTP shape;
/// a legacy record's `Content-Type` is the response's own MIME type.
pub fn http_msgtype(content_type: &str, warc_type: &str) -> Option<HttpMsgType> {
    let mut parts = content_type.split(';');
    if !parts
        .next()?
        .trim()
        .eq_ignore_ascii_case("application/http")
    {
        return None;
    }
    for p in parts {
        if let Some((k, v)) = p.split_once('=') {
            if k.trim().eq_ignore_ascii_case("msgtype") {
                return match v.trim().trim_matches('"').to_ascii_lowercase().as_str() {
                    "request" => Some(HttpMsgType::Request),
                    "response" => Some(HttpMsgType::Response),
                    _ => None,
                };
            }
        }
    }
    match warc_type.to_ascii_lowercase().as_str() {
        "request" => Some(HttpMsgType::Request),
        "response" => Some(HttpMsgType::Response),
        _ => None,
    }
}

/// Offset just past the blank line ending an HTTP head (`CRLF CRLF` or
/// `LF LF`), if the block has one.
pub fn find_header_end(block: &[u8]) -> Option<usize> {
    let mut i = 0;
    while i < block.len() {
        if block[i] == b'\n' {
            if block.get(i + 1) == Some(&b'\n') {
                return Some(i + 2);
            }
            if block.get(i + 1) == Some(&b'\r') && block.get(i + 2) == Some(&b'\n') {
                return Some(i + 3);
            }
        }
        i += 1;
    }
    None
}

/// Offset of the HTTP payload inside a `response` record block, honouring
/// both shapes: a block whose WARC `Content-Type` is present and is not
/// `application/http` is the legacy body-only shape (payload offset 0).
pub fn payload_offset(warc_content_type: Option<&str>, block: &[u8]) -> Option<usize> {
    match warc_content_type {
        Some(ct) if http_msgtype(ct, "response").is_none() => Some(0),
        _ => find_header_end(block),
    }
}

fn next_line(b: &[u8], pos: usize) -> Option<(&[u8], usize)> {
    let rel = b.get(pos..)?.iter().position(|c| *c == b'\n')?;
    let end = pos + rel;
    let line = &b[pos..end];
    Some((line.strip_suffix(b"\r").unwrap_or(line), end + 1))
}

/// Parse the head of an HTTP message. Returns the head and the offset of the
/// payload within `block`.
pub fn parse_http_block(
    block: &[u8],
    kind: HttpMsgType,
) -> Result<(HttpHead, usize), &'static str> {
    let (first, mut pos) = next_line(block, 0).ok_or("http block has no start line")?;
    let first = String::from_utf8_lossy(first);
    let start = match kind {
        HttpMsgType::Response => {
            let mut it = first.splitn(3, ' ');
            let version = it.next().unwrap_or("");
            let code = it.next().unwrap_or("");
            let reason = it.next().unwrap_or("");
            if !version.starts_with("HTTP/") || code.len() != 3 {
                return Err("malformed http status line");
            }
            let status = code
                .parse::<u16>()
                .map_err(|_| "malformed http status code")?;
            HttpStart::Response {
                version: version.to_string(),
                status,
                reason: reason.to_string(),
            }
        }
        HttpMsgType::Request => {
            let mut it = first.splitn(3, ' ');
            let (method, target, version) = (
                it.next().unwrap_or(""),
                it.next().unwrap_or(""),
                it.next().unwrap_or(""),
            );
            if method.is_empty() || target.is_empty() || !version.starts_with("HTTP/") {
                return Err("malformed http request line");
            }
            HttpStart::Request {
                method: method.to_string(),
                target: target.to_string(),
                version: version.to_string(),
            }
        }
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    loop {
        let (line, next) = next_line(block, pos).ok_or("http head is not terminated")?;
        pos = next;
        if line.is_empty() {
            break;
        }
        let text = String::from_utf8_lossy(line);
        if text.starts_with([' ', '\t']) {
            // obs-fold continuation of the previous header value
            let last = headers
                .last_mut()
                .ok_or("http header continuation without a header")?;
            last.1.push(' ');
            last.1.push_str(text.trim());
            continue;
        }
        let (name, value) = text.split_once(':').ok_or("http header line missing `:`")?;
        if name.is_empty() || name.contains([' ', '\t']) {
            return Err("invalid http header name");
        }
        headers.push((name.to_string(), value.trim().to_string()));
    }
    Ok((HttpHead { start, headers }, pos))
}
