//! `webfold::citation` — the content-addressed [`Statement`].
//!
//! A statement is one atomic claim: *one property, of one entity, with one
//! value, with one provenance*. Every quote webfold emits becomes one of
//! these, so the claim can be walked back to a byte range in a WARC.
//!
//! Concepts follow `opensanctions/followthemoney`'s `Statement` (read
//! 2026-10-05, MIT) — see `docs/CITATION-GRAPH-SPEC.md` §1 for the mapping.
//! We deliberately do **not** lift their identity resolution: merging is an
//! explicit recorded assertion here, never a similarity score.
//!
//! ## Coordinates we consume, not invent
//!
//! The archive pointer is [`ArchiveRef`], built from what `src/warc/mod.rs`
//! already produces: the SURT stable coordinate ([`warc::surt_for`]), the
//! WARC record id, the record byte offset and payload length, and the
//! payload digest. There is no new parser and no new ingestion here (LF-17).
//!
//! ## Fail closed
//!
//! A statement with no archive pointer is not a citation, however confident
//! the producer. [`StatementBuilder::build`] returns
//! [`CitationError::MissingArchive`] in that case — never a statement with an
//! `Option` hole in it.

use std::fmt;
use std::path::PathBuf;

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use crate::warc::surt_for;

// ─────────────────────────────────────────────────────────────────────
// ArchiveRef — the pointer back to the capture
// ─────────────────────────────────────────────────────────────────────

/// A citation's coordinates into an archive: the exact bytes a claim was
/// observed in. `digest` travels with the statement, so verifiability
/// outlives the WARC file it was cut from (spec §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveRef {
    /// WARC file path, as written by [`warc::WarcWriter::warc_path`].
    pub path: PathBuf,
    /// WARC-Record-ID of the record holding the payload.
    pub record_id: String,
    /// Byte offset of the record within the WARC file (CDX semantics).
    pub offset: u64,
    /// Payload length in bytes.
    pub length: u64,
    /// Lowercase hex SHA-256 of the payload.
    pub digest: String,
    /// SURT stable coordinate of the fetched URL.
    pub surt: String,
}

impl ArchiveRef {
    /// Build from raw coordinates, deriving the SURT coordinate with the
    /// existing [`surt_for`] so there is one SURT implementation in webfold.
    pub fn new(
        path: impl Into<PathBuf>,
        record_id: impl Into<String>,
        offset: u64,
        length: u64,
        digest: impl Into<String>,
        url: &str,
    ) -> Self {
        Self {
            path: path.into(),
            record_id: record_id.into(),
            offset,
            length,
            digest: digest.into().to_ascii_lowercase(),
            surt: surt_for(url),
        }
    }

    /// Hex SHA-256 of `payload`, the digest shape [`ArchiveRef`] stores.
    pub fn payload_digest(payload: &[u8]) -> String {
        hex(&Sha256::digest(payload))
    }

    /// True when `payload` is the bytes this pointer claims. This is the
    /// whole of "a citation to a deleted source still verifies": the digest
    /// is in the statement, so the check needs no archive.
    pub fn verify(&self, payload: &[u8]) -> bool {
        payload.len() as u64 == self.length && Self::payload_digest(payload) == self.digest
    }

    /// True when `length` is inside the file this pointer names. A record
    /// that runs past its own WARC is a broken pointer, not a citation.
    pub fn within_file(&self, file_len: u64) -> bool {
        self.offset
            .checked_add(self.length)
            .is_some_and(|end| end <= file_len)
    }
}

// ─────────────────────────────────────────────────────────────────────
// Hydration — build an ArchiveRef from a body read out of a WARC
// ─────────────────────────────────────────────────────────────────────

/// Hydration errors. The variants are the failure modes a citation
/// builder needs to handle; each is a hard failure, not a warning.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HydrationError {
    /// WARC I/O error.
    Io {
        path: PathBuf,
        message: String,
    },
    /// The body's SHA-256 doesn't match the recorded digest.
    DigestMismatch {
        recorded: String,
        computed: String,
    },
    /// The record is not a page (Content-Type is not text/html-ish).
    NotAPage {
        content_type: Option<String>,
    },
}

impl fmt::Display for HydrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { path, message } => {
                write!(f, "WARC I/O error reading {path:?}: {message}")
            }
            Self::DigestMismatch { recorded, computed } => write!(
                f,
                "recorded digest {recorded} does not match computed {computed}"
            ),
            Self::NotAPage { content_type } => {
                write!(f, "record is not a page (Content-Type is {content_type:?})")
            }
        }
    }
}

impl std::error::Error for HydrationError {}

impl ArchiveRef {
    /// Hydrate an [`ArchiveRef`] from a body that has just been read out
    /// of a WARC. Computes the body's SHA-256, then verifies it against
    /// `recorded_digest` (the digest the WARC writer stored in the record
    /// header). Fail-closed: a digest mismatch returns
    /// [`HydrationError::DigestMismatch`] and the citation is not built.
    ///
    /// This is the symmetric counterpart to
    /// [`crate::warc::WarcWriter::write_response`]: the writer produced
    /// the bytes; the hydrator verifies them. The verification is what
    /// makes the citation content-addressed — the WARC file could be
    /// relocated, the URL could change, but as long as the body's
    /// SHA-256 matches, the citation is still verifiable.
    pub fn hydrate(
        warc_path: impl Into<PathBuf>,
        record_id: impl Into<String>,
        body: &[u8],
        url: &str,
        offset: u64,
        length: u64,
        recorded_digest: &str,
        content_type: Option<&str>,
    ) -> Result<Self, HydrationError> {
        use sha2::{Digest, Sha256};
        // The body must look like a page. We accept text/html,
        // application/xhtml+xml, text/plain (sometimes used for raw HTML),
        // and missing-as-error.
        match content_type {
            Some(ct) => {
                let ct_lower = ct.to_ascii_lowercase();
                let is_page = ct_lower.starts_with("text/html")
                    || ct_lower.starts_with("application/xhtml")
                    || ct_lower.starts_with("text/plain");
                if !is_page {
                    return Err(HydrationError::NotAPage {
                        content_type: Some(ct.to_string()),
                    });
                }
            }
            None => {
                // No Content-Type — fail closed. The WARC writer always
                // sets it; absence means the record is malformed.
                return Err(HydrationError::NotAPage { content_type: None });
            }
        }
        // Compute the body's SHA-256.
        let mut hasher = Sha256::new();
        hasher.update(body);
        let computed = format!("{:x}", hasher.finalize());
        // Verify against the recorded digest.
        if !computed.eq_ignore_ascii_case(recorded_digest) {
            return Err(HydrationError::DigestMismatch {
                recorded: recorded_digest.to_string(),
                computed,
            });
        }
        Ok(Self {
            path: warc_path.into(),
            record_id: record_id.into(),
            offset,
            length,
            digest: computed,
            surt: surt_for(url),
        })
    }
}

// ─────────────────────────────────────────────────────────────────────
// PropType — a date property cannot hold a name
// ─────────────────────────────────────────────────────────────────────

/// The type of a property, from the schema. Typed properties stop `source`
/// holding an author and `birthDate` holding a nickname.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PropType {
    Name,
    Date,
    Email,
    Phone,
    Url,
    Country,
    Number,
    Identifier,
    /// Always accepted — the escape hatch for free prose, used only when
    /// nothing better describes the property.
    Text,
}

impl PropType {
    /// Whether `value` is admissible for this property type.
    pub fn accepts(self, value: &str) -> bool {
        let v = value.trim();
        if v.is_empty() {
            return false;
        }
        match self {
            Self::Name => {
                !v.contains('@') && !v.chars().all(|c| c.is_ascii_digit()) && !v.starts_with("http")
            }
            Self::Date => is_date(v),
            Self::Email => {
                let mut it = v.split('@');
                match (it.next(), it.next(), it.next()) {
                    (Some(local), Some(domain), None) => {
                        !local.is_empty() && domain.contains('.') && !domain.starts_with('.')
                    }
                    _ => false,
                }
            }
            Self::Phone => v.chars().all(|c| {
                c.is_ascii_digit() || matches!(c, '+' | '-' | ' ' | '(' | ')' | '.' | '/')
            }),
            Self::Url => {
                v.starts_with("http://") || v.starts_with("https://") || v.starts_with("urn:")
            }
            Self::Country => v.len() == 2 && v.chars().all(|c| c.is_ascii_alphabetic()),
            Self::Number => v.parse::<f64>().is_ok(),
            Self::Identifier => true,
            Self::Text => true,
        }
    }

    /// Canonical form of an admissible value. Only `Country` normalises
    /// (lowercase → uppercase); every other type is stored verbatim so
    /// normalisation never eats the quote — that is `original_value`'s job.
    pub fn normalize(self, value: &str) -> String {
        match self {
            Self::Country => value.trim().to_ascii_uppercase(),
            _ => value.to_string(),
        }
    }

    /// The schema property name this type is the type of.
    pub fn schema_prop(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Date => "date",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Url => "url",
            Self::Country => "country",
            Self::Number => "number",
            Self::Identifier => "identifier",
            Self::Text => "text",
        }
    }
}

/// `YYYY`, `YYYY-MM` or `YYYY-MM-DD`, calendar-valid for the day form.
fn is_date(v: &str) -> bool {
    let parts: Vec<&str> = v.split('-').collect();
    match parts.as_slice() {
        [y] => y.len() == 4 && y.chars().all(|c| c.is_ascii_digit()),
        [y, m] => {
            y.len() == 4
                && m.len() == 2
                && y.chars().all(|c| c.is_ascii_digit())
                && m.chars().all(|c| c.is_ascii_digit())
                && (1..=12).contains(&m.parse::<u32>().unwrap_or(0))
        }
        [y, m, d] => {
            let (Ok(yi), Ok(mi), Ok(di)) = (y.parse::<i32>(), m.parse::<u32>(), d.parse::<u32>())
            else {
                return false;
            };
            if y.len() != 4 || m.len() != 2 || d.len() != 2 || !(1..=12).contains(&mi) || di < 1 {
                return false;
            }
            let leap = (yi % 4 == 0 && yi % 100 != 0) || yi % 400 == 0;
            let max = match mi {
                1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
                4 | 6 | 9 | 11 => 30,
                _ => {
                    if leap {
                        29
                    } else {
                        28
                    }
                }
            };
            di <= max
        }
        _ => false,
    }
}

// ─────────────────────────────────────────────────────────────────────
// Statement
// ─────────────────────────────────────────────────────────────────────

/// One atomic, content-addressed claim about one entity.
///
/// The id is derived from the claim's own content, so two agents citing the
/// same sentence produce the same id (dedup for free) and any mutation of a
/// field produces a different id (tamper evidence for free).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Statement {
    id: String,
    entity_id: String,
    canonical_id: String,
    prop: String,
    prop_type: PropType,
    value: String,
    original_value: Option<String>,
    dataset: String,
    origin: String,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    lang: Option<String>,
    external: bool,
    archive: ArchiveRef,
}

/// Why a statement was refused. Every variant is a hard error, never a
/// warning (spec §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CitationError {
    /// No archive pointer. Fail closed: an unsourced claim is not a citation.
    MissingArchive,
    /// The entity the claim was observed on has no name.
    MissingEntity,
    /// `value` is not admissible for `prop_type`.
    PropTypeMismatch {
        prop: String,
        expected: &'static str,
        got: String,
    },
    /// The property name is empty.
    MissingProperty,
    /// `origin` is empty — who produced this has to be named.
    MissingOrigin,
    /// `last_seen` before `first_seen`: freshness ran backwards.
    FreshnessInverted {
        first: DateTime<Utc>,
        last: DateTime<Utc>,
    },
    /// `canonical_id` is empty.
    MissingCanonical,
}

impl fmt::Display for CitationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingArchive => {
                write!(f, "refusing a statement with no archive pointer")
            }
            Self::MissingEntity => write!(f, "statement has no entity_id"),
            Self::MissingProperty => write!(f, "statement has no property name"),
            Self::MissingCanonical => write!(f, "statement has no canonical_id"),
            Self::MissingOrigin => write!(f, "statement has no origin"),
            Self::PropTypeMismatch {
                prop,
                expected,
                got,
            } => write!(f, "property {prop} is {expected} and cannot hold {got:?}"),
            Self::FreshnessInverted { first, last } => {
                write!(f, "last_seen {last} precedes first_seen {first}")
            }
        }
    }
}

impl std::error::Error for CitationError {}

/// Build side of a [`Statement`]. The archive pointer is set through
/// [`StatementBuilder::archive`] and is mandatory at [`StatementBuilder::build`].
#[derive(Debug, Clone)]
pub struct StatementBuilder {
    entity_id: String,
    canonical_id: Option<String>,
    prop: String,
    prop_type: PropType,
    value: String,
    original_value: Option<String>,
    dataset: String,
    origin: String,
    first_seen: DateTime<Utc>,
    last_seen: DateTime<Utc>,
    lang: Option<String>,
    external: bool,
    archive: Option<ArchiveRef>,
}

impl StatementBuilder {
    /// A claim `(entity_id, prop) = value`, observed now, in dataset
    /// `dataset`, produced by `origin`. Nothing else is set.
    pub fn new(
        entity_id: &str,
        prop: &str,
        prop_type: PropType,
        value: &str,
        dataset: &str,
        origin: &str,
    ) -> Self {
        let now = Utc::now();
        Self {
            entity_id: entity_id.to_string(),
            canonical_id: None,
            prop: prop.to_string(),
            prop_type,
            value: value.to_string(),
            original_value: None,
            dataset: dataset.to_string(),
            origin: origin.to_string(),
            first_seen: now,
            last_seen: now,
            lang: None,
            external: false,
            archive: None,
        }
    }

    /// The entity this claim is *canonical to*. Defaults to `entity_id`.
    pub fn canonical_to(mut self, canonical_id: &str) -> Self {
        self.canonical_id = Some(canonical_id.to_string());
        self
    }

    /// The literal string the value was parsed from. Dropped when equal to
    /// the normalised value, kept verbatim otherwise — never let
    /// normalisation eat the quote.
    pub fn original_value(mut self, original_value: &str) -> Self {
        self.original_value = Some(original_value.to_string());
        self
    }

    /// Set the freshness window explicitly (observation backfill).
    pub fn seen_between(mut self, first_seen: DateTime<Utc>, last_seen: DateTime<Utc>) -> Self {
        self.first_seen = first_seen;
        self.last_seen = last_seen;
        self
    }

    pub fn lang(mut self, lang: &str) -> Self {
        self.lang = Some(lang.to_string());
        self
    }

    /// Mark a claim that came from a third party rather than from a capture
    /// webfold made itself.
    pub fn external(mut self, external: bool) -> Self {
        self.external = external;
        self
    }

    /// The pointer back to the capture. Without this, `build` fails.
    pub fn archive(mut self, archive: ArchiveRef) -> Self {
        self.archive = Some(archive);
        self
    }

    /// Validate and content-address. Refuses, rather than repairs:
    /// no archive, no entity, no property, no origin, no canonical id, a
    /// value the property type cannot hold, or freshness running backwards.
    pub fn build(self) -> Result<Statement, CitationError> {
        let archive = self.archive.ok_or(CitationError::MissingArchive)?;
        if self.entity_id.trim().is_empty() {
            return Err(CitationError::MissingEntity);
        }
        if self.prop.trim().is_empty() {
            return Err(CitationError::MissingProperty);
        }
        if self.origin.trim().is_empty() {
            return Err(CitationError::MissingOrigin);
        }
        let canonical_id = match self.canonical_id {
            Some(c) if c.trim().is_empty() => return Err(CitationError::MissingCanonical),
            Some(c) => c,
            None => self.entity_id.clone(),
        };
        if !self.prop_type.accepts(&self.value) {
            return Err(CitationError::PropTypeMismatch {
                prop: self.prop.clone(),
                expected: self.prop_type.schema_prop(),
                got: self.value.clone(),
            });
        }
        if self.last_seen < self.first_seen {
            return Err(CitationError::FreshnessInverted {
                first: self.first_seen,
                last: self.last_seen,
            });
        }
        let value = self.prop_type.normalize(&self.value);
        // original_value is dropped when normalisation changed nothing
        // (followthemoney's rule): there is no second spelling to keep.
        let original_value = match self.original_value {
            Some(o) if o != value => Some(o),
            _ => None,
        };
        let mut s = Statement {
            id: String::new(),
            entity_id: self.entity_id,
            canonical_id,
            prop: self.prop,
            prop_type: self.prop_type,
            value,
            original_value,
            dataset: self.dataset,
            origin: self.origin,
            first_seen: self.first_seen,
            last_seen: self.last_seen,
            lang: self.lang,
            external: self.external,
            archive,
        };
        s.id = s.content_key();
        Ok(s)
    }
}

impl Statement {
    /// The content-addressed id. Equal claims share it; any change to any
    /// field changes it.
    pub fn id(&self) -> &str {
        &self.id
    }
    /// The entity the claim was observed on.
    pub fn entity_id(&self) -> &str {
        &self.entity_id
    }
    /// The entity the claim is canonical to. This is the citation-to-citation
    /// seam: dataset B states something about the thing dataset A named, and
    /// the link survives `entity_id` being renamed.
    pub fn canonical_id(&self) -> &str {
        &self.canonical_id
    }
    pub fn prop(&self) -> &str {
        &self.prop
    }
    pub fn prop_type(&self) -> PropType {
        self.prop_type
    }
    /// The normalised value.
    pub fn value(&self) -> &str {
        &self.value
    }
    /// The literal string the value came from, when it differs from
    /// [`Statement::value`]. `None` when the two agree.
    pub fn original_value(&self) -> Option<&str> {
        self.original_value.as_deref()
    }
    /// Named, versioned source ("webfold.probe.username").
    pub fn dataset(&self) -> &str {
        &self.dataset
    }
    /// Who produced the claim (a URL, a process, an operator).
    pub fn origin(&self) -> &str {
        &self.origin
    }
    pub fn first_seen(&self) -> DateTime<Utc> {
        self.first_seen
    }
    pub fn last_seen(&self) -> DateTime<Utc> {
        self.last_seen
    }
    /// Seconds since the claim was last observed — how stale this answer is.
    pub fn staleness_secs(&self) -> i64 {
        (Utc::now() - self.last_seen).num_seconds()
    }
    pub fn lang(&self) -> Option<&str> {
        self.lang.as_deref()
    }
    /// True when the claim came from a third party.
    pub fn is_external(&self) -> bool {
        self.external
    }
    /// The pointer back to the capture.
    pub fn archive(&self) -> &ArchiveRef {
        &self.archive
    }

    /// Recompute the content key from the fields and compare with `id`.
    /// False means a field was mutated after construction.
    pub fn verify_integrity(&self) -> bool {
        self.id == self.content_key()
    }

    /// The canonical content key: length-prefixed, unambiguous, SHA-256 hex.
    /// Length prefixing means no two distinct field tuples can serialise to
    /// the same bytes ("ab" + "c" cannot collide with "a" + "bc").
    fn content_key(&self) -> String {
        let mut buf = Vec::with_capacity(256);
        put(&mut buf, &self.entity_id);
        put(&mut buf, &self.canonical_id);
        put(&mut buf, &self.prop);
        put(&mut buf, self.prop_type.schema_prop());
        put(&mut buf, &self.value);
        put(&mut buf, self.original_value.as_deref().unwrap_or(""));
        put(&mut buf, &self.dataset);
        put(&mut buf, &self.origin);
        buf.extend_from_slice(&self.first_seen.timestamp_micros().to_be_bytes());
        buf.extend_from_slice(&self.last_seen.timestamp_micros().to_be_bytes());
        put(&mut buf, self.lang.as_deref().unwrap_or(""));
        buf.push(u8::from(self.external));
        // The archive pointer is part of the claim: same sentence, different
        // capture, is a different citation.
        put(&mut buf, &self.archive.path.to_string_lossy());
        put(&mut buf, &self.archive.record_id);
        buf.extend_from_slice(&self.archive.offset.to_be_bytes());
        buf.extend_from_slice(&self.archive.length.to_be_bytes());
        put(&mut buf, &self.archive.digest);
        put(&mut buf, &self.archive.surt);
        hex(&Sha256::digest(&buf))
    }
}

/// Append a length-prefixed field, so no two distinct field tuples can
/// serialise to the same bytes.
fn put(buf: &mut Vec<u8>, s: &str) {
    buf.extend_from_slice(&(s.len() as u64).to_be_bytes());
    buf.extend_from_slice(s.as_bytes());
}

/// Lowercase hex of a digest.
fn hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod hydrate_tests {
    use super::*;

    fn sample_body() -> &'static [u8] {
        b"<html><head><title>Test</title></head><body><p>Hello</p></body></html>"
    }

    fn body_sha256(body: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let mut h = Sha256::new();
        h.update(body);
        format!("{:x}", h.finalize())
    }

    #[test]
    fn hydrate_accepts_matching_digest_and_html_content_type() {
        let body = sample_body();
        let digest = body_sha256(body);
        let result = ArchiveRef::hydrate(
            "/tmp/test.warc",
            "<urn:uuid:test-1>",
            body,
            "https://example.com/",
            0,
            body.len() as u64,
            &digest,
            Some("text/html; charset=utf-8"),
        );
        let r = result.expect("matching digest + html content-type should hydrate");
        assert_eq!(r.digest, digest);
        assert_eq!(r.record_id, "<urn:uuid:test-1>");
        assert_eq!(r.length, body.len() as u64);
        // SURT reverses the host: "example.com" becomes "com,example."
        assert!(r.surt.contains("com,example"), "surt was {}", r.surt);
    }

    #[test]
    fn hydrate_rejects_mismatched_digest() {
        let body = sample_body();
        let wrong = "0000000000000000000000000000000000000000000000000000000000000000";
        let result = ArchiveRef::hydrate(
            "/tmp/test.warc",
            "<urn:uuid:test-2>",
            body,
            "https://example.com/",
            0,
            body.len() as u64,
            wrong,
            Some("text/html"),
        );
        match result {
            Err(HydrationError::DigestMismatch { recorded, computed }) => {
                assert_eq!(recorded, wrong);
                assert_eq!(computed, body_sha256(body));
            }
            other => panic!("expected DigestMismatch, got {other:?}"),
        }
    }

    #[test]
    fn hydrate_rejects_non_page_content_type() {
        let body = sample_body();
        let digest = body_sha256(body);
        let result = ArchiveRef::hydrate(
            "/tmp/test.warc",
            "<urn:uuid:test-3>",
            body,
            "https://example.com/image.png",
            0,
            body.len() as u64,
            &digest,
            Some("image/png"),
        );
        assert!(matches!(result, Err(HydrationError::NotAPage { .. })));
    }

    #[test]
    fn hydrate_rejects_missing_content_type() {
        let body = sample_body();
        let digest = body_sha256(body);
        let result = ArchiveRef::hydrate(
            "/tmp/test.warc",
            "<urn:uuid:test-4>",
            body,
            "https://example.com/",
            0,
            body.len() as u64,
            &digest,
            None,
        );
        assert!(matches!(result, Err(HydrationError::NotAPage { content_type: None })));
    }

    #[test]
    fn hydrate_accepts_xhtml_and_text_plain() {
        let body = sample_body();
        let digest = body_sha256(body);
        for ct in &["application/xhtml+xml", "text/plain; charset=utf-8"] {
            let result = ArchiveRef::hydrate(
                "/tmp/test.warc",
                "<urn:uuid:test-5>",
                body,
                "https://example.com/",
                0,
                body.len() as u64,
                &digest,
                Some(ct),
            );
            assert!(result.is_ok(), "should accept content-type {ct:?}");
        }
    }

    #[test]
    fn hydrate_digest_is_case_insensitive() {
        let body = sample_body();
        let digest = body_sha256(body);
        let upper = digest.to_uppercase();
        let result = ArchiveRef::hydrate(
            "/tmp/test.warc",
            "<urn:uuid:test-6>",
            body,
            "https://example.com/",
            0,
            body.len() as u64,
            &upper,
            Some("text/html"),
        );
        assert!(result.is_ok(), "uppercase digest should match");
    }
}
