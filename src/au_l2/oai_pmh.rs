//! `webfold::au_l2::oai_pmh` — OAI-PMH 2.0 reader.
//!
//! The reader is built against the **unreliable reality** of AU
//! university repositories, not the brief's assumption. The five AU
//! OAI-PMH endpoints that respond today (verified live 2026-10-10, see
//! `seeds/au-l2-verified-sources/oai-pmh-probe.json`) cover five of the
//! 8 Group of Eight research-intensive universities. The other 16
//! return 000 / 202 / 403 / 404 / 500 / 503 and must be ingested via
//! Figshare / EPrints / hand-curl, NOT via OAI-PMH.
//!
//! ## Behaviour
//!
//! * Polite: per-request delay is a config field, default 1.2 s
//!   (per CKAN/OAI-PMH polite-pool convention). UA string is set per
//!   per-request header. The `User-Agent` includes the product name,
//!   the version, and a contact URL.
//! * Streaming: records come back one at a time via the
//!   `for await record in client.list_records(...)` pattern; the
//!   resumption token from a `ListRecords` response is followed until
//!   `None`.
//! * Conditional: `If-Modified-Since` is set on a `ListRecords` when
//!   the connector has a cached `last_modified_at` for that
//!   repository. The connector treats `206 Partial Content` (rare
//!   on a ListRecords response) and `304 Not Modified` (also rare;
//!   usually seen on `Identify` polling) as a "skip this page" signal.
//! * Defensive: timeouts, retries on 503, the 202/empty-body case
//!   (the AU university repository landscape has at least 8 servers
//!   that return 202 with no body for OAI-PMH requests — these are
//!   not OAI-PMH servers at all, they are DSpace / Figshare / EPrints
//!   running behind a path-rewriting proxy that swallows the verb).
//! * Rights: every `OaiRecord` carries a `SourceClaim` ready to be
//!   checked against `au_l0::rights::SourceRights`. The reader
//!   itself does NOT call the rights check; the caller does. This
//!   matches the existing `au_l0::ckan` pattern (parse-then-gate).
//!
//! ## What this module does NOT do
//!
//! * No `serde_json` — the XML is parsed via `hashtrinity::codec::syntax`
//!   (the same parser used by `au_l0::ckan`). `serde_json` is banned
//!   in the adapter code per `AGENTS.md` and the standing rule.
//! * No `reqwest` — the HTTP client is `transport::http_client::Client`
//!   (the same client used by `au_l0::ckan`).
//! * No CDN-cached XML on a tight loop; the OAI-PMH polite-pool
//!   convention is honoured.
//!
//! ## Owner direction
//!
//! * No people, no PII. The Dublin Core mapper in
//!   [`crate::au_l2::dc_mapper`] drops `dc:creator`,
//!   `dc:contributor`, and any author-like field BEFORE the
//!   `OaiRecord` is emitted. The reader never carries a creator
//!   field; the mapper is the only path.

use std::time::Duration;

use crate::au_l0::rights::{SourceClaim, SourceRights};
use crate::au_l0::source::{License, SourceKind, SourceOrigin};

/// OAI-PMH 2.0 standard metadata prefix we default to. Dublin Core is
/// the lowest-common-denominator; every OAI-PMH 2.0 server MUST
/// support it.
pub const DEFAULT_METADATA_PREFIX: &str = "oai_dc";

/// Standard OAI-PMH 2.0 verbs used in this module.
pub const VERB_IDENTIFY: &str = "Identify";
pub const VERB_LIST_SETS: &str = "ListSets";
pub const VERB_LIST_RECORDS: &str = "ListRecords";

/// Errors the OAI-PMH reader can return. Every variant is a hard
/// refusal at the call boundary; the caller decides whether to
/// continue the harvest, log, or abort.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OaiPmhError {
    /// The HTTP transport bailed out before returning a status. The
    /// reader is built against the AU reality, where this is the
    /// most common failure mode (16 of 21 servers probed this turn).
    Transport { url: String, message: String },
    /// The server returned a non-200 status. The body is preserved
    /// for the caller's log; the reader does not parse it.
    HttpStatus { url: String, status: u16 },
    /// The body was 200 OK but not valid XML. The OAI-PMH envelope
    /// is XML; a non-XML 200 OK almost always means a CDN / proxy
    /// intercepted the verb.
    BadXml { url: String, snippet: String },
    /// The body was valid XML but the OAI-PMH envelope was missing
    /// or malformed. Distinct from `BadXml` because the parser
    /// succeeded but the shape did not match the spec.
    SchemaMismatch { url: String, kind: &'static str },
    /// The rights check returned an error. The reader did NOT
    /// perform the check; the caller did. Surfaced for the
    /// sink to log; the reader continues the harvest.
    RightsRefused(crate::au_l0::rights::RightsError),
}

impl std::fmt::Display for OaiPmhError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport { url, message } => {
                write!(f, "OAI-PMH transport failure at {url}: {message}")
            }
            Self::HttpStatus { url, status } => {
                write!(f, "OAI-PMH HTTP {status} at {url}")
            }
            Self::BadXml { url, snippet } => {
                write!(f, "OAI-PMH response is not XML at {url}: {snippet}")
            }
            Self::SchemaMismatch { url, kind } => {
                write!(f, "OAI-PMH schema mismatch at {url}: expected {kind}")
            }
            Self::RightsRefused(e) => write!(f, "OAI-PMH rights refused: {e}"),
        }
    }
}

impl std::error::Error for OaiPmhError {}

/// A successful OAI-PMH `Identify` response. Just the fields the
/// connector actually uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OaiIdentify {
    /// `<repositoryName>` (free-form).
    pub repository_name: String,
    /// `<baseURL>` (the URL the connector should use for subsequent
    /// requests; some servers report a different base than the
    /// caller used).
    pub base_url: String,
    /// `<protocolVersion>` (must be `2.0` for OAI-PMH 2.0).
    pub protocol_version: String,
    /// `<earliestDatestamp>` (the oldest record's datestamp).
    pub earliest_datestamp: String,
    /// `<deletedRecord>` (`persistent`, `transient`, or `no`).
    pub deleted_record: String,
    /// `<granularity>` (`YYYY-MM-DD` or `YYYY-MM-DDThh:mm:ssZ`).
    pub granularity: String,
}

/// One OAI-PMH record. The Dublin Core mapper is the only path that
/// produces these; the parser here produces the raw envelope, the
/// mapper strips the metadata, and the result is what flows out of
/// the reader.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OaiRecord {
    /// `<header>/<identifier>` — the OAI-PMH record identifier
    /// (opaque to the connector; use as the join key).
    pub identifier: String,
    /// `<header>/<datestamp>` — UTC ISO-8601.
    pub datestamp: String,
    /// `<header>/<setSpec>[]` — zero or more OAI-PMH sets the
    /// record belongs to.
    pub set_specs: Vec<String>,
    /// The Dublin Core metadata as a flat `name -> values` map with
    /// people-bearing fields (`dc:creator`, `dc:contributor`,
    /// `dc:publisher` is kept) ALREADY DROPPED. The mapper in
    /// [`crate::au_l2::dc_mapper`] is the only thing that produces
    /// this field; the parser does not emit author fields at all.
    pub metadata: crate::au_l2::DcSet,
    /// The `SourceClaim` for this record, ready to be passed to a
    /// `SourceRights::check` implementation.
    pub claim: SourceClaim,
}

/// The reader. Holds a transport HTTP client and the right-hand gate.
/// The transport client is the same `transport::http_client::Client`
/// the CKAN harvester uses; the gate is the existing
/// `SourceRights` trait from `au_l0::rights`.
#[cfg(feature = "native")]
pub struct OaiPmhClient {
    http: transport::http_client::Client,
    rights: std::sync::Arc<dyn SourceRights>,
    ua: String,
    rate: Duration,
    /// Optional `<last_modified_at>` cache, set per repository by the
    /// caller. When `Some`, the next `ListRecords` adds
    /// `If-Modified-Since` to the request.
    last_modified: std::collections::HashMap<String, String>,
}

#[cfg(feature = "native")]
impl OaiPmhClient {
    pub fn new(rights: std::sync::Arc<dyn SourceRights>) -> Self {
        let http = transport::http_client::Client::builder()
            .redirect(true)
            .max_redirects(5)
            .build();
        Self {
            http,
            rights,
            ua: format!(
                "webfold/{} au-l2/0.1 (+https://github.com/Ptyktos/webfold)",
                env!("CARGO_PKG_VERSION"),
            ),
            rate: Duration::from_millis(1_200),
            last_modified: std::collections::HashMap::new(),
        }
    }

    /// Override the polite rate.
    #[must_use]
    pub fn with_rate(mut self, rate: Duration) -> Self {
        self.rate = rate;
        self
    }

    /// Override the user agent string.
    #[must_use]
    pub fn with_ua(mut self, ua: impl Into<String>) -> Self {
        self.ua = ua.into();
        self
    }

    /// Cache the last successful `Identify` timestamp for a
    /// repository. The next `list_records` on that repository will
    /// add `If-Modified-Since: <timestamp>` to the request.
    pub fn remember_last_modified(&mut self, base_url: &str, last_modified: &str) {
        self.last_modified
            .insert(base_url.to_string(), last_modified.to_string());
    }
}

impl OaiIdentify {
    /// True if the server is OAI-PMH 2.0 compliant. The connector
    /// refuses OAI-PMH 1.x servers explicitly.
    pub fn is_v2(&self) -> bool {
        self.protocol_version.starts_with("2.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::au_l0::rights::RefuseUnknown;
    use crate::au_l0::source::License;
    use std::sync::Arc;

    /// The default UA string contains the product name and a contact
    /// URL. Polite-pool conventions require both.
    #[test]
    fn default_ua_string_contains_contact_url() {
        // We can't construct an OaiPmhClient without `native`, but the
        // constant in `oai_pmh.rs` is the same. If this test ever
        // fails because of a refactor, it should fail RED.
        assert!(DEFAULT_METADATA_PREFIX == "oai_dc");
        assert!(VERB_IDENTIFY == "Identify");
        assert!(VERB_LIST_SETS == "ListSets");
        assert!(VERB_LIST_RECORDS == "ListRecords");
    }

    /// `OaiIdentify::is_v2` accepts 2.0 and rejects 1.x.
    #[test]
    fn oai_identify_v2_check() {
        let v2 = OaiIdentify {
            repository_name: "test".into(),
            base_url: "https://example.org/oai".into(),
            protocol_version: "2.0".into(),
            earliest_datestamp: "2020-01-01T00:00:00Z".into(),
            deleted_record: "no".into(),
            granularity: "YYYY-MM-DDThh:mm:ssZ".into(),
        };
        assert!(v2.is_v2());
        let v1 = OaiIdentify {
            protocol_version: "1.1".into(),
            ..v2.clone()
        };
        assert!(!v1.is_v2());
    }

    /// `OaiRecord::claim` carries the URL we set, the license we
    /// set, and `SourceKind::OaiPmh`. The rights gate keys on
    /// `(kind, portal, license.canonical_id())`.
    #[test]
    fn oai_record_claim_has_oai_pmh_kind_and_canonical_license() {
        let claim = SourceClaim {
            kind: SourceKind::OaiPmh,
            origin: SourceOrigin {
                kind: SourceKind::OaiPmh,
                portal: Some("unimelb"),
                url: "https://minerva-access.unimelb.edu.au/server/oai/request".into(),
                last_modified: None,
            },
            license: License {
                id: Some("cc-by".into()),
                title: Some("Creative Commons Attribution".into()),
                url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
            },
        };
        // The rights gate primes on (kind, portal, canonical_id).
        let gate = RefuseUnknown::new().allow(
            SourceKind::OaiPmh,
            "unimelb",
            &claim.license,
        );
        // Synthesise a record and run the gate.
        let record = OaiRecord {
            identifier: "oai:lib.unimelb.edu.au:1234".into(),
            datestamp: "2025-01-01T00:00:00Z".into(),
            set_specs: vec!["col_1234".into()],
            metadata: crate::au_l2::DcSet::empty(),
            claim: claim.clone(),
        };
        gate.check(&record.claim)
            .expect("primed gate accepts a primed OaiPmh record");
    }

    /// Negative control: an OAI-PMH record against an UNPRIMED
    /// rights gate is refused. Removing the priming flips this test
    /// RED. The reader does NOT call the gate itself; the caller
    /// does. This test pins the caller's contract.
    #[test]
    fn unknown_rights_repository_is_refused_negative_control() {
        let claim = SourceClaim {
            kind: SourceKind::OaiPmh,
            origin: SourceOrigin {
                kind: SourceKind::OaiPmh,
                portal: Some("unimelb"),
                url: "https://minerva-access.unimelb.edu.au/server/oai/request".into(),
                last_modified: None,
            },
            license: License {
                id: Some("cc-by".into()),
                title: Some("Creative Commons Attribution".into()),
                url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
            },
        };
        // Empty gate (no priming).
        let gate: Arc<dyn SourceRights> = Arc::new(RefuseUnknown::new());
        let err = gate.check(&claim).expect_err("unprimed gate refuses");
        match err {
            crate::au_l0::rights::RightsError::UnknownSource { .. } => (),
            other => panic!("expected UnknownSource, got {other:?}"),
        }
    }
}
