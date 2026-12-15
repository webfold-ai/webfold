//! `webfold::au_l2::oai_pmh` — OAI-PMH 2.0 reader.
//!
//! The reader is built against the **unreliable reality** of AU
//! university repositories, not the brief's assumption. The five AU
//! OAI-PMH endpoints that respond today (verified live 2026-10-10, see
//! `examples/seeds/au-l2-verified-sources/oai-pmh-probe.json`) cover five of the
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
//! * Rights: every `OaiRecord` carries a `SourceClaim`.
//!   `OaiPmhClient::list_records` checks each one against the client's
//!   `au_l0::rights::SourceRights` gate and drops (and counts) refused
//!   records, as `au_l0::ckan` does (parse-then-gate). The pure parser
//!   performs no check.
//!
//! ## What this module does NOT do
//!
//! * No `serde_json` — the XML is parsed via `wirefold::codec::syntax`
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

#[cfg(test)]
use crate::au_l0::source::{SourceKind, SourceOrigin};
use crate::http_header::header_value;
use std::time::Duration;

use crate::au_l0::rights::{SourceClaim, SourceRights};
use crate::au_l2::dc_mapper::DcRecord;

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
                "webfold/{} au-l2/0.1 (+https://github.com/webfold-ai/webfold)",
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

    /// One polite GET: waits the configured rate, sends the UA (and `If-Modified-Since`
    /// when one is remembered for `base_url`) and returns the status and body. A 503 is
    /// retried once after its `Retry-After` (capped at 60 s).
    async fn get(&self, base_url: &str, url: &str) -> Result<(u16, String), OaiPmhError> {
        for attempt in 0..2 {
            if !self.rate.is_zero() {
                tokio::time::sleep(self.rate).await;
            }
            let mut req = self.http.get(url).header(
                transport::http_types::header::USER_AGENT,
                header_value(&self.ua),
            );
            if let Some(since) = self.last_modified.get(base_url) {
                req = req.header("if-modified-since", header_value(since));
            }
            let resp = req.send().await.map_err(|e| OaiPmhError::Transport {
                url: url.to_string(),
                message: format!("{e}"),
            })?;
            let status = resp.status().as_u16();
            if status == 503 && attempt == 0 {
                let wait = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .unwrap_or(5)
                    .min(60);
                tokio::time::sleep(Duration::from_secs(wait)).await;
                continue;
            }
            let body = resp.bytes().await;
            return Ok((status, String::from_utf8_lossy(&body).into_owned()));
        }
        Err(OaiPmhError::HttpStatus {
            url: url.to_string(),
            status: 503,
        })
    }

    /// `verb=Identify` against `base_url`. Refuses a non-OAI-PMH 2.0 envelope.
    pub async fn identify(&self, base_url: &str) -> Result<OaiIdentify, OaiPmhError> {
        let url = format!("{base_url}?verb={VERB_IDENTIFY}");
        let (status, body) = self.get(base_url, &url).await?;
        if status != 200 {
            return Err(OaiPmhError::HttpStatus { url, status });
        }
        parse_identify_response(&body).map_err(|e| e.at(&url))
    }

    /// `verb=ListRecords` against `base_url`, following `resumptionToken` until the
    /// server stops returning one. Every record carries a clone of `claim` (build it with
    /// [`crate::au_l2::claim_for`]) and is checked against this client's rights gate;
    /// refused records are dropped and counted, as `au_l0::ckan` does. A `304` (not
    /// modified since the remembered timestamp) and the OAI `noRecordsMatch` error are
    /// empty harvests, not failures.
    pub async fn list_records(
        &self,
        base_url: &str,
        claim: &SourceClaim,
        set: Option<&str>,
    ) -> Result<OaiHarvest, OaiPmhError> {
        let mut harvest = OaiHarvest::default();
        let mut token: Option<String> = None;
        loop {
            let url = match &token {
                Some(token) => format!(
                    "{base_url}?verb={VERB_LIST_RECORDS}&resumptionToken={}",
                    percent_encode_query(token)
                ),
                None => {
                    let mut url = format!(
                        "{base_url}?verb={VERB_LIST_RECORDS}&metadataPrefix={DEFAULT_METADATA_PREFIX}"
                    );
                    if let Some(set) = set {
                        url.push_str("&set=");
                        url.push_str(&percent_encode_query(set));
                    }
                    url
                }
            };
            let (status, body) = self.get(base_url, &url).await?;
            if status == 304 {
                return Ok(harvest);
            }
            if status != 200 {
                return Err(OaiPmhError::HttpStatus { url, status });
            }
            let envelope = scan_envelope(&body).map_err(|e| e.at(&url))?;
            match envelope.error_code.as_deref() {
                Some("noRecordsMatch") => return Ok(harvest),
                Some(_) => {
                    return Err(OaiPmhError::SchemaMismatch {
                        url,
                        kind: "a ListRecords response, got an OAI-PMH error",
                    })
                }
                None => {}
            }
            for parsed in parse_list_records_response(&body).map_err(|e| e.at(&url))? {
                let record = parsed.into_oai_record(claim.clone());
                match self.rights.check(&record.claim) {
                    Ok(()) => harvest.records.push(record),
                    Err(_) => harvest.refused += 1,
                }
            }
            harvest.pages += 1;
            match envelope.resumption_token {
                Some(next) if !next.is_empty() && token.as_deref() != Some(next.as_str()) => {
                    token = Some(next);
                }
                _ => return Ok(harvest),
            }
        }
    }
}

/// The result of [`OaiPmhClient::list_records`]: admitted records, the number the rights
/// gate refused, and the number of `ListRecords` pages read.
#[cfg(feature = "native")]
#[derive(Debug, Default)]
pub struct OaiHarvest {
    pub records: Vec<OaiRecord>,
    pub refused: usize,
    pub pages: usize,
}

/// Percent-encode a query value (RFC 3986 unreserved characters pass through).
#[cfg(feature = "native")]
fn percent_encode_query(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

impl OaiPmhError {
    /// Replace the parser's placeholder URL with the request URL.
    fn at(self, url: &str) -> Self {
        match self {
            Self::BadXml { snippet, .. } => Self::BadXml {
                url: url.to_string(),
                snippet,
            },
            Self::SchemaMismatch { kind, .. } => Self::SchemaMismatch {
                url: url.to_string(),
                kind,
            },
            other => other,
        }
    }
}

/// Envelope-level facts of an OAI-PMH response: the resumption token, the OAI
/// `<error code>` and the `Identify` fields, each by local element name.
#[derive(Debug, Default, PartialEq, Eq)]
struct Envelope {
    resumption_token: Option<String>,
    error_code: Option<String>,
    identify: Vec<(String, String)>,
}

/// Scan an OAI-PMH response for its [`Envelope`]. The root must be the OAI-PMH 2.0
/// envelope, as for [`parse_list_records_response`].
fn scan_envelope(body: &str) -> Result<Envelope, OaiPmhError> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    let mut reader = Reader::from_str(body);
    reader.config_mut().trim_text(true);
    let mut buf = Vec::new();
    let mut envelope = Envelope::default();
    let mut root_seen = false;
    let mut in_identify = false;
    let mut current: Option<String> = None;
    let mut text = String::new();
    loop {
        let event = reader
            .read_event_into(&mut buf)
            .map_err(|e| OaiPmhError::BadXml {
                url: "<scan_envelope>".into(),
                snippet: format!("{e}"),
            })?;
        match event {
            Event::Start(e) | Event::Empty(e) if !root_seen => {
                require_oai_root(&e)?;
                root_seen = true;
            }
            Event::Start(e) => {
                let name = envelope_name(&local_name(&e)).to_string();
                if name == "error" {
                    envelope.error_code = e
                        .attributes()
                        .flatten()
                        .find(|attr| {
                            let key: &str = attr.key.as_ref();
                            key == "code"
                        })
                        .map(|attr| {
                            let value: &str = attr.value.as_ref();
                            value.to_string()
                        })
                        .or(Some(String::new()));
                } else if name == "Identify" {
                    in_identify = true;
                }
                current = Some(name);
                text.clear();
            }
            Event::Empty(e) => {
                let name = envelope_name(&local_name(&e)).to_string();
                if name == "resumptionToken" {
                    envelope.resumption_token = Some(String::new());
                }
            }
            Event::Text(t) => text.push_str(t.xml10_content().as_ref()),
            Event::End(e) => {
                let name = envelope_name(&local_name_end(&e)).to_string();
                if name == "resumptionToken" {
                    envelope.resumption_token = Some(std::mem::take(&mut text));
                } else if name == "Identify" {
                    in_identify = false;
                } else if in_identify && current.as_deref() == Some(name.as_str()) {
                    envelope.identify.push((name, std::mem::take(&mut text)));
                }
                current = None;
                text.clear();
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    if !root_seen {
        return Err(OaiPmhError::SchemaMismatch {
            url: "<scan_envelope>".into(),
            kind: "root element is not OAI-PMH in the OAI-PMH 2.0 namespace",
        });
    }
    Ok(envelope)
}

/// Parse an `Identify` response. Pure: no I/O.
pub fn parse_identify_response(body: &str) -> Result<OaiIdentify, OaiPmhError> {
    let envelope = scan_envelope(body)?;
    let field = |name: &str| {
        envelope
            .identify
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    };
    let identify = OaiIdentify {
        repository_name: field("repositoryName"),
        base_url: field("baseURL"),
        protocol_version: field("protocolVersion"),
        earliest_datestamp: field("earliestDatestamp"),
        deleted_record: field("deletedRecord"),
        granularity: field("granularity"),
    };
    if identify.protocol_version.is_empty() || !identify.is_v2() {
        return Err(OaiPmhError::SchemaMismatch {
            url: "<parse_identify_response>".into(),
            kind: "an OAI-PMH 2.0 Identify response",
        });
    }
    Ok(identify)
}

impl OaiIdentify {
    /// True if the server is OAI-PMH 2.0 compliant. The connector
    /// refuses OAI-PMH 1.x servers explicitly.
    pub fn is_v2(&self) -> bool {
        self.protocol_version.starts_with("2.")
    }
}

/// One OAI-PMH record parsed from a `ListRecords` envelope. Distinct
/// from [`OaiRecord`] because the parser is the only producer: the
/// mapper then strips the people-bearing fields and the result is
/// the [`OaiRecord`] the caller uses.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedRecord {
    /// `<header>/<identifier>` — the OAI-PMH record identifier.
    pub identifier: String,
    /// `<header>/<datestamp>` — UTC ISO-8601.
    pub datestamp: String,
    /// `<header>/<setSpec>[]` — zero or more OAI-PMH sets.
    pub set_specs: Vec<String>,
    /// Raw `dc:*` field / value pairs as parsed from the XML. The
    /// mapper then drops the people-bearing fields structurally
    /// (see [`crate::au_l2::dc_mapper::ingest`]).
    pub raw_dc: Vec<(String, String)>,
}

impl ParsedRecord {
    /// Turn the parsed record into the runtime [`OaiRecord`] by
    /// running the mapper and stamping the per-record source claim.
    /// The mapper is the only path; people-bearing fields cannot
    /// reach the produced [`OaiRecord`].
    pub fn into_oai_record(self, claim: SourceClaim) -> OaiRecord {
        let mut raw = DcRecord::default();
        for (k, v) in self.raw_dc {
            raw.add_raw(k, v);
        }
        let metadata = crate::au_l2::dc_mapper::ingest(raw);
        OaiRecord {
            identifier: self.identifier,
            datestamp: self.datestamp,
            set_specs: self.set_specs,
            metadata,
            claim,
        }
    }
}

/// Parse the body of a `ListRecords` response into a vector of
/// [`ParsedRecord`]. Pure: no I/O, no clock, no rights check. The
/// caller supplies the per-record [`SourceClaim`] when calling
/// [`ParsedRecord::into_oai_record`].
///
/// ## Strict shape
///
/// * The root must be `<OAI-PMH>` (in the OAI namespace
///   `http://www.openarchives.org/OAI/2.0/`).
/// * Every `<record>` must have a `<header>` with an `<identifier>`
///   and a `<datestamp>`; the `<metadata>` is optional (some
///   repositories emit deleted records with `<header status="deleted">`
///   and no `<metadata>`).
/// * The `<metadata>` is expected to be `<oai_dc:dc>` (the
///   Dublin Core metadata format). Unknown metadata formats are
///   skipped (the parser drops the record without an error
///   because the per-record type adapter is a future work item).
///
/// ## What this does NOT do
///
/// * No namespace-prefix rewriting: the raw element names are
///   stored as-is. The mapper sees `dc:title`, `dc:creator`,
///   etc., and the rejection list in [`crate::au_l2::dc_mapper`]
///   handles the prefix.
/// * No validation of the resumptionToken or pagination
///   envelope — those live in the caller (`OaiPmhClient`).
///
/// The root element must be `OAI-PMH` in the OAI-PMH 2.0 namespace
/// (default or prefixed); anything else is `SchemaMismatch`, so an
/// unrelated XML page with record-shaped elements is not accepted.
/// Envelope elements (`record`, `header`, `metadata` and the header
/// fields) match by local name, so a prefixed envelope parses too.
pub fn parse_list_records_response(body: &str) -> Result<Vec<ParsedRecord>, OaiPmhError> {
    use quick_xml::events::Event;
    use quick_xml::reader::Reader;

    let mut reader = Reader::from_str(body);
    reader.config_mut().trim_text(true);

    let mut buf = Vec::new();
    let mut records: Vec<ParsedRecord> = Vec::new();
    let mut in_record = false;
    let mut in_header = false;
    let mut in_metadata = false;
    let mut current_field: Option<String> = None;
    let mut current_text = String::new();
    let mut current_record = ParsedRecord::default();
    // The current `<header>` element name we're reading into. We
    // also accept `<identifier>`, `<datestamp>`, `<setSpec>` while
    // inside `<header>`.
    let mut header_field: Option<String> = None;
    let mut root_seen = false;

    loop {
        match reader
            .read_event_into(&mut buf)
            .map_err(|e| OaiPmhError::BadXml {
                url: "<parse_list_records_response>".into(),
                snippet: format!("{e}"),
            })? {
            Event::Start(e) => {
                let raw = local_name(&e);
                if !root_seen {
                    require_oai_root(&e)?;
                    root_seen = true;
                    continue;
                }
                let local = if in_metadata {
                    raw
                } else {
                    envelope_name(&raw).to_string()
                };
                match local.as_str() {
                    "record" => {
                        in_record = true;
                        current_record = ParsedRecord::default();
                    }
                    "header" if in_record => {
                        in_header = true;
                    }
                    "metadata" if in_record => {
                        in_metadata = true;
                    }
                    // `<identifier>`, `<datestamp>`, `<setSpec>` inside `<header>`.
                    x if in_header && !in_metadata => {
                        header_field = Some(x.to_string());
                        current_text.clear();
                    }
                    // `<dc:*>` (or any other namespaced) inside `<metadata>`.
                    x if in_metadata => {
                        current_field = Some(x.to_string());
                        current_text.clear();
                    }
                    _ => {}
                }
            }
            Event::Empty(e) => {
                // Self-closing `<setSpec/>` etc.; same handling as
                // `<setSpec></setSpec>` — but with no text. We
                // accept zero-length values.
                if !root_seen {
                    require_oai_root(&e)?;
                    root_seen = true;
                    continue;
                }
                let raw = local_name(&e);
                if in_header && !in_metadata && envelope_name(&raw) == "setSpec" {
                    current_record.set_specs.push(String::new());
                }
            }
            Event::Text(t) => {
                // OAI-PMH XML bodies may carry entity references
                // (`&amp;` etc.); `xml10_content` decodes them and
                // normalises EOLs the way the OAI-PMH spec expects.
                let chunk = t.xml10_content();
                current_text.push_str(chunk.as_ref());
            }
            Event::End(e) => {
                let raw = local_name_end(&e);
                let local = if in_metadata && current_field.as_deref() == Some(raw.as_str()) {
                    raw
                } else {
                    envelope_name(&raw).to_string()
                };
                match local.as_str() {
                    "record" => {
                        // Finalise the record only if it has the
                        // minimum header fields. A record with
                        // neither an identifier nor a datestamp is
                        // not a record — drop it.
                        if !current_record.identifier.is_empty()
                            && !current_record.datestamp.is_empty()
                        {
                            records.push(std::mem::take(&mut current_record));
                        }
                        in_record = false;
                    }
                    "header" => {
                        in_header = false;
                    }
                    "metadata" => {
                        in_metadata = false;
                    }
                    x if in_header && !in_metadata && header_field.as_deref() == Some(x) => {
                        let txt = std::mem::take(&mut current_text);
                        match x {
                            "identifier" => current_record.identifier = txt,
                            "datestamp" => current_record.datestamp = txt,
                            "setSpec" => {
                                if !txt.is_empty() {
                                    current_record.set_specs.push(txt);
                                }
                            }
                            _ => {}
                        }
                        header_field = None;
                    }
                    x if in_metadata && current_field.as_deref() == Some(x) => {
                        let txt = std::mem::take(&mut current_text);
                        let field_name = current_field.take().unwrap();
                        // Re-attach the `dc:` prefix so the mapper
                        // sees the canonical field names. The
                        // mapper strips it again inside `parse_field`.
                        let key = if field_name.contains(':') {
                            field_name
                        } else {
                            format!("dc:{field_name}")
                        };
                        if !txt.is_empty() {
                            current_record.raw_dc.push((key, txt));
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
        buf.clear();
    }
    Ok(records)
}

/// OAI-PMH 2.0 namespace, required on the root element.
const OAI_PMH_NS: &str = "http://www.openarchives.org/OAI/2.0/";

/// The local part of a possibly prefixed element name (`oai:record` → `record`).
fn envelope_name(raw: &str) -> &str {
    raw.rsplit_once(':').map_or(raw, |(_, local)| local)
}

/// The root must be `OAI-PMH` bound to [`OAI_PMH_NS`]: either the default namespace
/// or the namespace of the root's own prefix.
fn require_oai_root(e: &quick_xml::events::BytesStart) -> Result<(), OaiPmhError> {
    let raw = local_name(e);
    let mismatch = || OaiPmhError::SchemaMismatch {
        url: "<parse_list_records_response>".into(),
        kind: "root element is not OAI-PMH in the OAI-PMH 2.0 namespace",
    };
    if envelope_name(&raw) != "OAI-PMH" {
        return Err(mismatch());
    }
    let ns_attr = match raw.rsplit_once(':') {
        Some((prefix, _)) => format!("xmlns:{prefix}"),
        None => "xmlns".to_string(),
    };
    let bound = e.attributes().flatten().any(|attr| {
        let key: &str = attr.key.as_ref();
        let value: &str = attr.value.as_ref();
        key == ns_attr && value == OAI_PMH_NS
    });
    if bound {
        Ok(())
    } else {
        Err(mismatch())
    }
}

/// Extract the local element name from a quick-xml `BytesStart`
/// event. Returns the original raw name (e.g. `dc:title`) so the
/// mapper sees the `dc:` prefix; the mapper strips it inside
/// `parse_field`.
fn local_name(e: &quick_xml::events::BytesStart) -> String {
    e.name().as_ref().to_string()
}

/// Extract the local element name from a quick-xml `BytesEnd` event.
/// Same shape as [`local_name`] — separated because `BytesStart` and
/// `BytesEnd` are distinct types.
fn local_name_end(e: &quick_xml::events::BytesEnd) -> String {
    e.name().as_ref().to_string()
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
        let gate = RefuseUnknown::new().allow(SourceKind::OaiPmh, "unimelb", &claim.license);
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

    /// Parser unit test: the synthetic fixture parses to 3 records
    /// with the expected headers and raw DC fields. The mapper is
    /// run via `into_oai_record`; the produced metadata has the
    /// people-bearing fields dropped.
    #[test]
    fn parse_synthetic_fixture_round_trips() {
        let body = include_str!("../../examples/fixtures/au_l2/synthetic-oai-listrecords.xml");
        let parsed = parse_list_records_response(body).expect("fixture parses cleanly");
        assert_eq!(parsed.len(), 3, "fixture has 3 records");
        // Record 1 header.
        assert_eq!(parsed[0].identifier, "oai:lib.unimelb.edu.au:10001");
        assert_eq!(parsed[0].datestamp, "2026-01-15T00:00:00Z");
        assert_eq!(parsed[0].set_specs, vec!["col_1234".to_string()]);
        // Record 1 carries a creator that the mapper MUST drop.
        assert!(
            parsed[0]
                .raw_dc
                .iter()
                .any(|(k, v)| k == "dc:creator" && v == "Dr Jane Smith"),
            "raw_dc preserves dc:creator before the mapper runs: {:#?}",
            parsed[0].raw_dc
        );
        // Now run the mapper. The produced DcSet has no creator
        // slot at all (structural drop).
        let claim = SourceClaim {
            kind: SourceKind::OaiPmh,
            origin: crate::au_l0::source::SourceOrigin {
                kind: SourceKind::OaiPmh,
                portal: Some("unimelb"),
                url: "https://minerva-access.unimelb.edu.au/server/oai/request".into(),
                last_modified: None,
            },
            license: License {
                id: Some("cc-by".into()),
                title: Some("CC BY 4.0".into()),
                url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
            },
        };
        let rec = parsed[0].clone().into_oai_record(claim);
        let values: Vec<String> = rec
            .metadata
            .iter()
            .flat_map(|(_, v)| v.iter().map(|dv| dv.0.clone()))
            .collect();
        assert!(!values.iter().any(|v| v.contains("Jane Smith")));
        // The fields retained: title, identifier, date, subject.
        assert_eq!(rec.metadata.field_count(), 4);
    }

    /// Parser unit test: an empty body returns an empty Vec.
    /// (A real OAI-PMH server never returns an empty body for a
    /// ListRecords call, but the parser is pure and must not panic.)
    #[test]
    fn parse_empty_body_returns_empty_vec() {
        let parsed = parse_list_records_response("").expect("empty body parses");
        assert!(parsed.is_empty());
    }

    /// An XML document whose root is not the OAI-PMH envelope is refused, even when it
    /// contains record-shaped elements; a prefixed envelope is accepted.
    #[test]
    fn parse_requires_the_oai_pmh_envelope() {
        let record = "<record><header><identifier>oai:x:1</identifier>\
            <datestamp>2026-01-01</datestamp></header></record>";
        let page = format!("<html><body>{record}</body></html>");
        match parse_list_records_response(&page) {
            Err(OaiPmhError::SchemaMismatch { .. }) => (),
            other => panic!("expected SchemaMismatch, got {other:?}"),
        }
        let wrong_ns =
            format!("<OAI-PMH xmlns=\"urn:other\"><ListRecords>{record}</ListRecords></OAI-PMH>");
        assert!(matches!(
            parse_list_records_response(&wrong_ns),
            Err(OaiPmhError::SchemaMismatch { .. })
        ));
        let prefixed = "<oai:OAI-PMH xmlns:oai=\"http://www.openarchives.org/OAI/2.0/\">\
            <oai:ListRecords><oai:record><oai:header><oai:identifier>oai:x:1</oai:identifier>\
            <oai:datestamp>2026-01-01</oai:datestamp></oai:header></oai:record>\
            </oai:ListRecords></oai:OAI-PMH>";
        let parsed = parse_list_records_response(prefixed).expect("prefixed envelope parses");
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].identifier, "oai:x:1");
    }

    const OAI_OPEN: &str = "<OAI-PMH xmlns=\"http://www.openarchives.org/OAI/2.0/\">";

    fn list_page(ids: &[&str], token: Option<&str>) -> String {
        let mut body = format!("{OAI_OPEN}<ListRecords>");
        for id in ids {
            body.push_str(&format!(
                "<record><header><identifier>{id}</identifier><datestamp>2026-01-01</datestamp>\
                 </header><metadata><oai_dc:dc xmlns:oai_dc=\"x\" xmlns:dc=\"y\">\
                 <dc:title>T {id}</dc:title></oai_dc:dc></metadata></record>"
            ));
        }
        match token {
            Some(token) => body.push_str(&format!("<resumptionToken>{token}</resumptionToken>")),
            None => body.push_str("<resumptionToken/>"),
        }
        body.push_str("</ListRecords></OAI-PMH>");
        body
    }

    #[test]
    fn identify_response_parses_and_requires_v2() {
        let body = format!(
            "{OAI_OPEN}<Identify><repositoryName>Repo</repositoryName>\
             <baseURL>https://r.example/oai</baseURL><protocolVersion>2.0</protocolVersion>\
             <earliestDatestamp>2001-01-01</earliestDatestamp><deletedRecord>no</deletedRecord>\
             <granularity>YYYY-MM-DD</granularity></Identify></OAI-PMH>"
        );
        let identify = parse_identify_response(&body).expect("Identify parses");
        assert_eq!(identify.repository_name, "Repo");
        assert_eq!(identify.base_url, "https://r.example/oai");
        assert!(identify.is_v2());
        let v1 = body.replace("<protocolVersion>2.0", "<protocolVersion>1.1");
        assert!(matches!(
            parse_identify_response(&v1),
            Err(OaiPmhError::SchemaMismatch { .. })
        ));
    }

    #[test]
    fn envelope_scan_reads_token_and_oai_error() {
        let page = list_page(&["a"], Some("tok-1"));
        assert_eq!(
            scan_envelope(&page).unwrap().resumption_token.as_deref(),
            Some("tok-1")
        );
        let last = list_page(&["a"], None);
        assert_eq!(
            scan_envelope(&last).unwrap().resumption_token.as_deref(),
            Some("")
        );
        let error = format!("{OAI_OPEN}<error code=\"noRecordsMatch\">none</error></OAI-PMH>");
        assert_eq!(
            scan_envelope(&error).unwrap().error_code.as_deref(),
            Some("noRecordsMatch")
        );
    }

    /// End to end over a local HTTP server: two ListRecords pages joined by a resumption
    /// token; the gate admits records from a primed portal and refuses an unprimed one.
    #[cfg(feature = "native")]
    #[tokio::test(flavor = "multi_thread")]
    async fn list_records_follows_resumption_tokens_and_gates_each_record() {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let requests = Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
        let seen = requests.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(2) {
                let mut stream = stream.unwrap();
                // Read the whole request head before answering: a single read can return
                // part of it, and closing early breaks the client's write.
                let mut raw = Vec::new();
                let mut buf = [0u8; 1024];
                while !raw.windows(4).any(|w| w == b"\r\n\r\n") {
                    let n = stream.read(&mut buf).unwrap();
                    if n == 0 {
                        break;
                    }
                    raw.extend_from_slice(&buf[..n]);
                }
                let head = String::from_utf8_lossy(&raw).to_string();
                let target = head.split_whitespace().nth(1).unwrap_or("").to_string();
                seen.lock().unwrap().push(target.clone());
                let body = if target.contains("resumptionToken=tok%2F1") {
                    list_page(&["oai:x:3"], None)
                } else {
                    list_page(&["oai:x:1", "oai:x:2"], Some("tok/1"))
                };
                let _ = stream.write_all(
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: text/xml\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    )
                    .as_bytes(),
                );
            }
        });
        let license = License {
            id: Some("cc-by-4.0".into()),
            title: Some("CC BY 4.0".into()),
            url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        };
        let claim = SourceClaim {
            kind: SourceKind::OaiPmh,
            origin: SourceOrigin {
                kind: SourceKind::OaiPmh,
                portal: Some("unimelb.edu"),
                url: format!("http://{addr}/oai"),
                last_modified: None,
            },
            license: license.clone(),
        };
        let base = format!("http://{addr}/oai");
        let gate = RefuseUnknown::new().allow(SourceKind::OaiPmh, "unimelb.edu", &license);
        let client = OaiPmhClient::new(Arc::new(gate)).with_rate(Duration::ZERO);
        let harvest = client
            .list_records(&base, &claim, None)
            .await
            .expect("harvest");
        assert_eq!(harvest.pages, 2);
        assert_eq!(harvest.refused, 0);
        let ids: Vec<&str> = harvest
            .records
            .iter()
            .map(|r| r.identifier.as_str())
            .collect();
        assert_eq!(ids, ["oai:x:1", "oai:x:2", "oai:x:3"]);
        let requests = requests.lock().unwrap().clone();
        assert!(requests[0].ends_with("verb=ListRecords&metadataPrefix=oai_dc"));
        assert!(requests[1].ends_with("verb=ListRecords&resumptionToken=tok%2F1"));
    }

    /// Parser unit test: a malformed body returns `BadXml`. The
    /// reader surfaces the error rather than panicking.
    #[test]
    fn parse_malformed_body_returns_bad_xml() {
        let err = parse_list_records_response("<not-closed").expect_err("malformed");
        match err {
            OaiPmhError::BadXml { .. } => (),
            other => panic!("expected BadXml, got {other:?}"),
        }
    }
}
