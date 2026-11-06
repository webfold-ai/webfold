//! WARC record assembly: warcinfo / request / response / metadata, and the
//! standard `WARC-Block-Digest` + `WARC-Payload-Digest` headers.
//!
//! # Why this file exists
//!
//! Before this module, `src/warc/mod.rs` could only emit `response` records
//! and carried a single non-standard integrity header
//! (`Webfold-Body-SHA256-B64`). A WARC 1.1 reader (warcio, `cdx_toolkit`,
//! `pywb`, Common Crawl indexers) expects the `warcinfo` record that opens a
//! file, wants the `request` record a `response` is paired with via
//! `WARC-Concurrent-To`, and uses `WARC-Payload-Digest` to verify integrity.
//! This module owns the byte layout of all four record types so the writer in
//! `mod.rs` never hand-rolls a header.
//!
//! # Byte layout (exact), WARC/1.0 (`Version::V10`, the `BodyOnly` shape)
//!
//! ```text
//! WARC/1.0\r\n
//! <non-digest headers, fixed order, \r\n each>   ← hashed into WARC-Block-Digest
//! WARC-Block-Digest: sha256:<BASE32>\r\n
//! WARC-Payload-Digest: sha256:<BASE32>\r\n       ← response/metadata only
//! \r\n
//! <Content-Length body bytes>\r\n
//! ```
//!
//! The block digest is computed over `non-digest header block + blank line +
//! body + trailing CRLF` — i.e. over everything *except the two digest header
//! lines themselves* (a digest cannot cover itself). `recompute_block_digest`
//! reconstructs exactly that byte string from a parsed record, so a reader can
//! verify a record it just read.
//!
//! # WARC/1.1 (`Version::V11`, the `HttpBlock` shape)
//!
//! A file whose records say `WARC/1.1` follows the standard: the block digest
//! is the digest of the content block alone (the `Content-Length` bytes: for a
//! `request`/`response` the HTTP message, for `warcinfo`/`metadata` the
//! `application/warc-fields` body), and every record ends with `\r\n\r\n`.
//! That is what makes the digest checkable by a stock reader, and it is why
//! the version line selects the digest scope: `V10` keeps the original
//! webfold scope (headers + body + CRLF, so a swapped header is detected),
//! `V11` is the standard scope. [`verify_block_digest_for`] reads the version
//! off the record and applies the matching rule.
//!
//! # Algorithm label
//!
//! WARC 1.1's canonical convention is `sha1:<BASE32>`; the `sha1` crate is
//! not in webfold's dependency graph and this change adds no dependencies, so
//! we emit `sha256:<BASE32>` — the WARC spec's `algorithm:value` form with an
//! explicitly labelled algorithm, which stock readers parse (they key off the
//! `:` and the `sha1`/`sha256` name).

use std::io::Write;

use sha2::{Digest, Sha256};

use super::WarcMeta;

/// The WARC format version a record is written under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Version {
    /// `WARC/1.0`: the legacy body-only shape; webfold's original block-digest
    /// scope (everything except the two digest lines).
    V10,
    /// `WARC/1.1`: the HTTP-block shape; standard block-digest scope.
    V11,
}

impl Version {
    /// The version line, without its line terminator.
    pub(crate) fn line(self) -> &'static str {
        match self {
            Self::V10 => "WARC/1.0",
            Self::V11 => "WARC/1.1",
        }
    }

    /// The `format` field of the `warcinfo` record.
    pub(crate) fn format_label(self) -> &'static str {
        match self {
            Self::V10 => "WARC File Format 1.0",
            Self::V11 => "WARC File Format 1.1",
        }
    }

    /// The version after `WARC/` as a reader reports it.
    pub(crate) fn from_label(label: &str) -> Option<Self> {
        match label {
            "1.0" => Some(Self::V10),
            "1.1" => Some(Self::V11),
            _ => None,
        }
    }
}

/// The WARC/1.0 version line plus terminator (legacy digest reconstruction).
pub(crate) const WARC_VERSION: &[u8] = b"WARC/1.0\r\n";

/// One record, described before it is encoded. Owned-or-borrowed fields keep
/// `encode` allocation-free apart from the returned `Vec`.
pub(crate) struct RecordSpec<'a> {
    pub version: Version,
    pub warc_type: &'a str,
    /// `None` for `warcinfo` records (which target the file, not a URL).
    pub target_uri: Option<&'a str>,
    pub record_id: &'a str,
    /// `WARC-Concurrent-To` lines, emitted in the order given (usually
    /// `[warcinfo_id, request_id]` on a response).
    pub concurrent_to: &'a [&'a str],
    pub content_type: Option<&'a str>,
    pub extra: &'a [(&'a str, String)],
    pub body: &'a [u8],
    /// A response body IS its payload. A `warcinfo`/`request` record has no
    /// distinct payload (the whole block is the content), so the payload
    /// digest is omitted there — per WARC 1.1 §5.9.
    pub payload_is_body: bool,
}

impl<'a> RecordSpec<'a> {
    /// The non-digest header block, in the exact order `encode` emits it.
    fn non_digest_block(&self) -> Vec<u8> {
        let mut out: Vec<u8> = Vec::with_capacity(256);
        out.extend_from_slice(self.version.line().as_bytes());
        out.extend_from_slice(b"\r\n");
        let mut push = |name: &str, value: &str| {
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(b": ");
            out.extend_from_slice(value.as_bytes());
            out.extend_from_slice(b"\r\n");
        };
        push("WARC-Type", self.warc_type);
        if let Some(uri) = self.target_uri {
            push("WARC-Target-URI", uri);
        }
        if let Some(ct) = self.content_type {
            push("Content-Type", ct);
        }
        for (name, value) in self.extra {
            push(name, value);
        }
        for id in self.concurrent_to {
            push("WARC-Concurrent-To", id);
        }
        push("WARC-Record-ID", self.record_id);
        push("Content-Length", &self.body.len().to_string());
        out
    }

    /// `V10`: SHA-256 over `non_digest_block || body || CRLF`. `V11`: SHA-256
    /// over the body alone (the standard content-block scope). Base32 behind
    /// a `sha256:` label either way.
    fn block_digest(&self, non_digest: &[u8]) -> String {
        if self.version == Version::V11 {
            return payload_digest(self.body);
        }
        let mut h = Sha256::new();
        h.update(non_digest);
        h.update(b"\r\n"); // the blank line that ends the header block
        h.update(self.body);
        h.update(b"\r\n"); // the record trailer
        digest_label(&h.finalize())
    }

    /// Encode the whole record (header block + body + trailing CRLF).
    pub(crate) fn encode(&self) -> Vec<u8> {
        let non_digest = self.non_digest_block();
        let block_digest = self.block_digest(&non_digest);
        let payload_digest = if self.payload_is_body {
            Some(digest_label(&Sha256::digest(self.body)))
        } else {
            None
        };
        let mut out = non_digest;
        push_header(&mut out, "WARC-Block-Digest", &block_digest);
        if let Some(p) = &payload_digest {
            push_header(&mut out, "WARC-Payload-Digest", p);
        }
        out.extend_from_slice(b"\r\n");
        out.extend_from_slice(self.body);
        // V10 ends a record with one CRLF (and the file with a trailer CRLF);
        // V11 follows the standard: two CRLFs after the content block.
        out.extend_from_slice(match self.version {
            Version::V10 => b"\r\n".as_slice(),
            Version::V11 => b"\r\n\r\n".as_slice(),
        });
        out
    }
}

fn push_header(out: &mut Vec<u8>, name: &str, value: &str) {
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b": ");
    out.extend_from_slice(value.as_bytes());
    out.extend_from_slice(b"\r\n");
}

/// `sha256:<BASE32>` — the WARC `algorithm:value` digest form.
pub(crate) fn digest_label(raw: &[u8]) -> String {
    format!("sha256:{}", base32_encode(raw))
}

/// `sha256:<BASE32>` over `payload`.
pub(crate) fn payload_digest(payload: &[u8]) -> String {
    digest_label(&Sha256::digest(payload))
}

/// Base32 (RFC 4648, uppercase alphabet, no padding) — the encoding WARC
/// 1.1 mandates for its digests. Hand-rolled to avoid a new dependency, in
/// the same spirit as this crate's hand-rolled `base64_encode`.
pub(crate) fn base32_encode(bytes: &[u8]) -> String {
    const ALPHA: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut out = String::with_capacity(bytes.len().div_ceil(5) * 8);
    let mut buffer: u32 = 0;
    let mut bits: u32 = 0;
    for &byte in bytes {
        buffer = (buffer << 8) | u32::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            out.push(ALPHA[((buffer >> bits) & 0x1F) as usize] as char);
        }
    }
    if bits > 0 {
        out.push(ALPHA[((buffer << (5 - bits)) & 0x1F) as usize] as char);
    }
    out
}

/// A parsed record's headers split back into the three groups
/// [`RecordSpec::encode`] treats specially.
pub(crate) struct DigestParts {
    pub non_digest_block: Vec<u8>,
    pub block_digest: Option<String>,
    #[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
    pub payload_digest: Option<String>,
}

/// Split a parsed record's headers (in recorded order) into the non-digest
/// block plus the two digest values, rebuilding the exact byte string
/// [`RecordSpec::block_digest`] hashed.
pub(crate) fn digest_parts(headers: &[(String, String)], body: &[u8]) -> DigestParts {
    let mut out: Vec<u8> = Vec::with_capacity(256);
    out.extend_from_slice(WARC_VERSION);
    let mut block_digest = None;
    let mut payload_digest = None;
    for (k, v) in headers {
        if k.eq_ignore_ascii_case("WARC-Block-Digest") {
            block_digest = Some(v.clone());
            continue;
        }
        if k.eq_ignore_ascii_case("WARC-Payload-Digest") {
            payload_digest = Some(v.clone());
            continue;
        }
        out.extend_from_slice(k.as_bytes());
        out.extend_from_slice(b": ");
        out.extend_from_slice(v.as_bytes());
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out.extend_from_slice(body);
    out.extend_from_slice(b"\r\n");
    DigestParts {
        non_digest_block: out,
        block_digest,
        payload_digest,
    }
}

/// Recompute the block digest of a parsed record. `Ok(())` means the stored
/// `WARC-Block-Digest` matches the bytes as parsed; `Err` names the mismatch.
pub(crate) fn verify_block_digest(headers: &[(String, String)], body: &[u8]) -> Result<(), String> {
    let parts = digest_parts(headers, body);
    let stored = parts
        .block_digest
        .ok_or_else(|| "record has no WARC-Block-Digest header".to_string())?;
    let mut h = Sha256::new();
    h.update(&parts.non_digest_block);
    let expected = digest_label(&h.finalize());
    if stored == expected {
        Ok(())
    } else {
        Err(format!(
            "WARC-Block-Digest mismatch: stored {stored}, recomputed {expected}"
        ))
    }
}

/// Version-aware block-digest check for a record as the reader returns it:
/// `head` is the HTTP head the reader split off an `application/http` block
/// (empty for every other record) and `body` the rest, so `head || body` is
/// the content block. `version` is the record's version label (`"1.0"` or
/// `"1.1"`): `1.1` is checked against the standard scope (digest of the
/// block), anything else against the original webfold scope
/// ([`verify_block_digest`]).
pub(crate) fn verify_block_digest_for(
    version: &str,
    headers: &[(String, String)],
    head: &[u8],
    body: &[u8],
) -> Result<(), String> {
    if Version::from_label(version) == Some(Version::V11) {
        let stored = headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("WARC-Block-Digest"))
            .map(|(_, v)| v.clone())
            .ok_or_else(|| "record has no WARC-Block-Digest header".to_string())?;
        let mut h = Sha256::new();
        h.update(head);
        h.update(body);
        let expected = digest_label(&h.finalize());
        return if stored == expected {
            Ok(())
        } else {
            Err(format!(
                "WARC-Block-Digest mismatch: stored {stored}, recomputed {expected}"
            ))
        };
    }
    let mut block = Vec::with_capacity(head.len() + body.len());
    block.extend_from_slice(head);
    block.extend_from_slice(body);
    verify_block_digest(headers, &block)
}

/// Recompute the payload digest of a parsed record (same contract as
/// [`verify_block_digest`]; a record without the header is an error).
pub(crate) fn verify_payload_digest(
    headers: &[(String, String)],
    body: &[u8],
) -> Result<(), String> {
    let stored = headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("WARC-Payload-Digest"))
        .map(|(_, v)| v.clone())
        .ok_or_else(|| "record has no WARC-Payload-Digest header".to_string())?;
    let expected = payload_digest(body);
    if stored == expected {
        Ok(())
    } else {
        Err(format!(
            "WARC-Payload-Digest mismatch: stored {stored}, recomputed {expected}"
        ))
    }
}

// ── Record builders ─────────────────────────────────────────────────────────

/// Mint a fresh `<urn:uuid:...>` record ID.
pub(crate) fn new_record_id() -> String {
    format!("<urn:uuid:{}>", uuid::Uuid::new_v4())
}

/// Build the `warcinfo` record that opens every file this writer produces.
/// `is_part_of` is a collection/run identifier (optional — omitted, not
/// empty, when absent, as the spec requires the field to be absent).
pub(crate) fn warcinfo_block(
    version: Version,
    record_id: &str,
    filename: &str,
    meta: &WarcMeta,
    is_part_of: Option<&str>,
    date: &str,
) -> Vec<u8> {
    let mut extra: Vec<(&str, String)> = Vec::with_capacity(6);
    extra.push(("WARC-Date", date.to_string()));
    extra.push(("software", format!("webfold/{}", meta.parser_version)));
    extra.push(("format", version.format_label().to_string()));
    extra.push(("robots", "ignore".to_string()));
    extra.push((
        "conformsTo",
        "https://iipc.github.io/warc-specifications/".to_string(),
    ));
    if let Some(run) = is_part_of {
        extra.push(("isPartOf", run.to_string()));
    }
    RecordSpec {
        version,
        warc_type: "warcinfo",
        target_uri: Some(filename),
        record_id,
        concurrent_to: &[],
        content_type: Some("application/warc-fields"),
        extra: &extra,
        body: b"",
        payload_is_body: false,
    }
    .encode()
}

/// Build the `request` record paired with a response. The request is
/// *synthesised* from the target URI and the capture metadata — webfold
/// issues its own GET and does not retain the raw wire request — and that
/// synthesis is limited to the request line plus the headers webfold is
/// contractually obliged to send (Host, User-Agent, Accept).
pub(crate) fn request_block(
    version: Version,
    record_id: &str,
    method: &str,
    target_uri: &str,
    response_record_id: &str,
    date: &str,
    user_agent: &str,
    extra_headers: &[(String, String)],
) -> Vec<u8> {
    let body = synth_request(method, target_uri, user_agent, extra_headers);
    // `WARC-IP-Address` is omitted rather than emitted empty: the capture
    // path resolves and connects without retaining the peer address.
    let extra: Vec<(&str, String)> = vec![("WARC-Date", date.to_string())];
    RecordSpec {
        version,
        warc_type: "request",
        target_uri: Some(target_uri),
        record_id,
        concurrent_to: &[response_record_id],
        content_type: Some("application/http; msgtype=request"),
        extra: &extra,
        body: &body,
        payload_is_body: false,
    }
    .encode()
}

/// The synthesised HTTP/1.1 request line + headers. `method` is already a
/// clean token.
fn synth_request(
    method: &str,
    target_uri: &str,
    user_agent: &str,
    extra_headers: &[(String, String)],
) -> Vec<u8> {
    let (host, path) = split_authority(target_uri);
    let mut out = Vec::with_capacity(160);
    let _ = write!(out, "{method} {path} HTTP/1.1\r\nHost: {host}\r\n");
    let _ = write!(out, "User-Agent: {user_agent}\r\nAccept: */*\r\n");
    for (k, v) in extra_headers {
        let _ = write!(out, "{k}: {v}\r\n");
    }
    out.extend_from_slice(b"\r\n");
    out
}

/// `(host[:port], path[?query])` of an absolute http(s) URL. Non-absolute or
/// non-http inputs degrade to `("", original)` rather than panicking.
fn split_authority(url: &str) -> (String, String) {
    let Some(scheme_end) = url.find("://") else {
        return (String::new(), url.to_string());
    };
    let rest = &url[scheme_end + 3..];
    let path_start = rest.find('/').map_or(rest.len(), |i| i);
    (
        rest[..path_start].to_string(),
        rest[path_start..].to_string(),
    )
}

/// Build the `metadata` record carrying the fetch facts a citation will point
/// at: fetch time, final URL, status, content type and the content hash.
pub(crate) fn metadata_block(
    version: Version,
    record_id: &str,
    target_uri: &str,
    response_record_id: &str,
    date: &str,
    fields: &[(String, String)],
) -> Vec<u8> {
    let mut body = Vec::with_capacity(256);
    for (k, v) in fields {
        let _ = writeln!(body, "{k}: {v}");
    }
    let extra: Vec<(&str, String)> = vec![("WARC-Date", date.to_string())];
    RecordSpec {
        version,
        warc_type: "metadata",
        target_uri: Some(target_uri),
        record_id,
        concurrent_to: &[response_record_id],
        content_type: Some("application/warc-fields"),
        extra: &extra,
        body: &body,
        // The metadata body IS its payload; the digest covers those fields.
        payload_is_body: true,
    }
    .encode()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base32_matches_rfc4648_vectors() {
        // RFC 4648 §10 test vectors (no padding, uppercase).
        assert_eq!(base32_encode(b""), "");
        assert_eq!(base32_encode(b"f"), "MY");
        assert_eq!(base32_encode(b"fo"), "MZXQ");
        assert_eq!(base32_encode(b"foo"), "MZXW6");
        assert_eq!(base32_encode(b"foob"), "MZXW6YQ");
        assert_eq!(base32_encode(b"fooba"), "MZXW6YTB");
        assert_eq!(base32_encode(b"foobar"), "MZXW6YTBOI");
    }

    #[test]
    fn base32_is_always_eight_chars_per_five_bytes() {
        // SHA-256 is 32 bytes -> 52 base32 chars (256 bits / 5 = 51.2, rounded
        // up) with no padding characters.
        let digest = payload_digest(b"anything");
        let value = digest.strip_prefix("sha256:").expect("labelled sha256");
        assert_eq!(value.len(), 52);
        assert!(!value.contains('='), "WARC digests are unpadded base32");
    }

    #[test]
    fn response_record_carries_both_digests() {
        let spec = RecordSpec {
            version: Version::V10,
            warc_type: "response",
            target_uri: Some("http://example.onion/a"),
            record_id: "<urn:uuid:r1>",
            concurrent_to: &["<urn:uuid:w1>"],
            content_type: Some("text/html"),
            extra: &[],
            body: b"hello",
            payload_is_body: true,
        };
        let bytes = spec.encode();
        let text = String::from_utf8(bytes.clone()).expect("utf8 body");
        assert!(text.contains("WARC-Type: response\r\n"));
        assert!(text.contains("WARC-Concurrent-To: <urn:uuid:w1>\r\n"));
        assert!(text.contains("WARC-Record-ID: <urn:uuid:r1>\r\n"));
        assert!(text.contains("Content-Length: 5\r\n"));
        assert!(
            text.contains(&format!(
                "WARC-Payload-Digest: {}\r\n",
                payload_digest(b"hello")
            )),
            "payload digest must be the body's own digest"
        );
        assert!(text.contains("WARC-Block-Digest: sha256:"));
        // Digest headers come after every non-digest header and before the
        // blank line — that fixed order is what makes recomputation exact.
        let block_at = text.find("WARC-Block-Digest:").expect("block digest");
        let len_at = text.find("Content-Length:").expect("content length");
        assert!(len_at < block_at, "non-digest headers must precede digests");
    }

    #[test]
    fn request_and_warcinfo_records_omit_the_payload_digest() {
        let body = b"GET / HTTP/1.1\r\n\r\n";
        let spec = RecordSpec {
            version: Version::V10,
            warc_type: "request",
            target_uri: Some("http://example.onion/"),
            record_id: "<urn:uuid:q1>",
            concurrent_to: &["<urn:uuid:r1>"],
            content_type: Some("application/http; msgtype=request"),
            extra: &[],
            body,
            payload_is_body: false,
        };
        let text = String::from_utf8(spec.encode()).expect("utf8");
        assert!(text.contains("WARC-Block-Digest: sha256:"));
        assert!(
            !text.contains("WARC-Payload-Digest:"),
            "a request record has no distinct payload"
        );
    }

    #[test]
    fn split_authority_handles_port_path_and_query() {
        assert_eq!(
            split_authority("https://example.com:8443/a/b?c=1"),
            ("example.com:8443".to_string(), "/a/b?c=1".to_string())
        );
        assert_eq!(
            split_authority("http://example.com"),
            ("example.com".to_string(), String::new())
        );
        assert_eq!(
            split_authority("not-a-url"),
            (String::new(), "not-a-url".to_string())
        );
    }

    #[test]
    fn request_body_is_a_well_formed_http_request() {
        let body = synth_request("GET", "https://example.com/p?q=1", "webfold/test", &[]);
        let text = String::from_utf8(body).expect("utf8");
        assert!(text.starts_with("GET /p?q=1 HTTP/1.1\r\n"));
        assert!(text.contains("Host: example.com\r\n"));
        assert!(text.contains("User-Agent: webfold/test\r\n"));
        assert!(text.ends_with("\r\n\r\n"));
    }

    fn v11_spec<'a>(extra: &'a [(&'a str, String)], body: &'a [u8]) -> RecordSpec<'a> {
        RecordSpec {
            version: Version::V11,
            warc_type: "response",
            target_uri: Some("http://example.com/"),
            record_id: "<urn:uuid:r1>",
            concurrent_to: &[],
            content_type: Some("application/http; msgtype=response"),
            extra,
            body,
            payload_is_body: false,
        }
    }

    #[test]
    fn v11_block_digest_is_the_standard_content_block_scope() {
        let block = b"HTTP/1.1 200 OK\r\nA: b\r\n\r\nbody";
        let bytes = v11_spec(&[], block).encode();
        let text = String::from_utf8(bytes.clone()).unwrap();
        assert!(text.starts_with("WARC/1.1\r\n"));
        assert!(
            text.ends_with("body\r\n\r\n"),
            "1.1 records end with CRLF CRLF"
        );
        // Digest of exactly the Content-Length bytes, nothing else.
        assert!(text.contains(&format!("WARC-Block-Digest: {}\r\n", payload_digest(block))));
        // And a 1.0 record of the same body digests differently (it covers the headers).
        let v10 = RecordSpec {
            version: Version::V10,
            ..v11_spec(&[], block)
        };
        assert_ne!(
            v10.block_digest(&v10.non_digest_block()),
            payload_digest(block)
        );
    }

    #[test]
    fn verify_block_digest_for_applies_the_scope_the_version_names() {
        let block = b"HTTP/1.1 200 OK\r\n\r\nbody";
        let headers = |version: Version| -> Vec<(String, String)> {
            let spec = RecordSpec {
                version,
                ..v11_spec(&[], block)
            };
            let bytes = spec.encode();
            let text = String::from_utf8(bytes).unwrap();
            text.lines()
                .skip(1)
                .take_while(|l| !l.is_empty())
                .map(|l| {
                    let (k, v) = l.split_once(": ").unwrap();
                    (k.to_string(), v.to_string())
                })
                .collect()
        };
        let (head, body) = block.split_at(block.len() - 4);
        assert!(verify_block_digest_for("1.1", &headers(Version::V11), head, body).is_ok());
        assert!(verify_block_digest_for("1.0", &headers(Version::V10), head, body).is_ok());
        // A 1.1 digest does not verify under the 1.0 rule and vice versa: the
        // version line is what selects the scope.
        assert!(verify_block_digest_for("1.0", &headers(Version::V11), head, body).is_err());
        assert!(verify_block_digest_for("1.1", &headers(Version::V10), head, body).is_err());
        // Tampering with the head fails under both.
        assert!(verify_block_digest_for(
            "1.1",
            &headers(Version::V11),
            b"HTTP/1.1 400 OK\r\n\r\n",
            body
        )
        .is_err());
    }

    #[test]
    fn warcinfo_format_follows_the_version() {
        let meta = WarcMeta::new();
        for (version, label) in [(Version::V10, "1.0"), (Version::V11, "1.1")] {
            let text = String::from_utf8(warcinfo_block(
                version,
                "<urn:uuid:w>",
                "f.warc",
                &meta,
                None,
                "2026-10-04T12:00:00.000000Z",
            ))
            .unwrap();
            assert!(text.starts_with(&format!("WARC/{label}\r\n")));
            assert!(text.contains(&format!("format: WARC File Format {label}\r\n")));
        }
    }
}
