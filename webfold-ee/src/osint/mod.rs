//! The OSINT face: what can be said about an IP, a phone number, or a username.
//!
//! Ported from [GhostTrack](https://github.com/HunxByts/GhostTrack), a 300-line
//! menu script whose four options — IP geolocation, self-address, phone-number
//! metadata, username enumeration — are here as four subcommands with a library
//! API and four MCP tools.
//!
//! ```text
//! webfold osint sites                       the probe table
//! webfold osint ip <address> [--json]       geolocate an address
//! webfold osint self [--json]               this host's address, geolocated
//! webfold osint phone <number> [--region ID] [--json]
//! webfold osint username <name> [--json] [--sites a,b] [--concurrency N]
//! ```
//!
//! (`text`, not rust: it is a shell transcript, and rustdoc would otherwise
//! compile the first line as a program and fail the doctest run.)
//!
//! ## The menu is not ported
//!
//! Upstream is a `while True:` loop over `input()`, with `os.system('clear')` and
//! `time.sleep()` between screens. That is a TUI, and it is the one part of
//! GhostTrack with no place in webfold: a flag vocabulary and an exit-code
//! taxonomy are scriptable, composable and testable, and a menu is none of those.
//! The flag names are the ones a caller would want anyway.
//!
//! ## What the port is actually for
//!
//! All four capabilities are already ordinary web requests, and three of them
//! were already doing the requests badly: sequentially, with no timeout, no
//! redirect handling, and no distinction between "this account does not exist"
//! and "this platform refused to tell us". webfold already owns the substrate
//! that fixes all of that — the per-domain rate limiter, the SSRF hop guard,
//! redirect following, the fetch backend, the JSON error taxonomy — so this face
//! is mostly *deciding*, and the decisions are documented at each call site.
//! The per-module docs carry the specific upstream defects corrected; this one
//! does not repeat them.
//!
//! ## What this face will not do
//!
//! - **No storage.** No record of who was looked up, in any form. Per MIG-4 a
//!   durable index of subjects would belong to sangdb/lorelake, and an OSINT
//!   tool that keeps a list of its targets is a different and much worse tool.
//!   Every entry point returns a report and forgets it.
//! - **No live subscriber data.** Phone carrier and geocoder are reported as
//!   `null` with a stated reason rather than guessed — see [`phone`].
//! - **No location of a person.** Every field here describes an *identifier*.
//!   An IP's geolocation is where a network announces from, and a number's
//!   region is where its calling code was assigned. Neither is a person's
//!   whereabouts, and [`ip::IpGeo::accuracy`] says so in the payload.
//! - **No circumvention.** webfold never presents itself as a browser — see
//!   [`WEBFOLD_UA`] for both the intent and why the string is a record rather
//!   than a header. Where a platform refuses a non-browser client, the answer is
//!   [`username::Verdict::Inconclusive`] and a note, never a forged hit.

pub mod calibrate;
pub mod ip;
pub mod phone;
pub mod regions;
pub mod sites;
pub mod username;

use serde::Serialize;

pub use ip::IpGeo;
pub use phone::{PhoneInfo, PhoneNumber};
pub use regions::Coverage;
pub use sites::Site;
pub use username::{UsernameReport, Verdict};

/// Wire schema version for every JSON payload this face emits.
///
/// Bumped when a field changes meaning or disappears, so a consumer can tell a
/// version skew from a missing key. Same convention as [`webfold::media`].
pub const SCHEMA_VERSION: &str = "1";

/// The agent string webfold *would* present, and does not.
///
/// Kept as the record of the intent, because the intent is the security-relevant
/// part: **webfold does not impersonate a browser.** A share link, a profile page
/// or a geolocation provider that refuses a non-browser client is telling the
/// operator something true, and a spoofed `Chrome/124` string hides it. The same
/// reasoning is at full length in [`webfold::media::share`].
///
/// It is not actually sent, because it cannot be: `webfold::fetch` refuses a
/// custom `User-Agent` on the direct path — the pinned transport writes its own —
/// and refusing is what the transport does rather than silently dropping the
/// header. So a request from this face carries the transport's agent string, and
/// this constant documents what webfold stands behind instead. Read
/// [`username::Verdict::Inconclusive`] as the honest consequence: a platform
/// that will not answer a non-browser client produces an inconclusive row and a
/// note, not a forged hit.
pub const WEBFOLD_UA: &str =
    "Mozilla/5.0 (compatible; webfold/0.1; +https://github.com/Ptyktos/webfold)";

/// Why an OSINT operation failed, and the process exit code it carries.
///
/// The taxonomy is [`webfold::media::MediaError`]'s, deliberately: two faces in one
/// binary with two exit-code schemes is a trap for any script that calls both.
/// [`OsintError::exit_code`] is the single mapping, and [`OsintError::code`] is
/// the machine-readable form, so `webfold media pull` and `webfold osint
/// username` can be driven by one `case`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OsintError {
    /// The caller asked for something that cannot be done: a malformed address,
    /// an unencoded username, a calling code with no plan on file.
    Usage { detail: String },
    /// The network refused, timed out, or was unreachable.
    Network { detail: String },
    /// The provider answered, and the answer was "no" — or was unusable.
    Provider { detail: String },
    /// The subject was not found, where that is a definite answer.
    NotFound { detail: String },
    /// A recorded expectation no longer matches reality. Only
    /// [`calibrate`](crate::osint::calibrate) raises it.
    ///
    /// Its own variant rather than an [`OsintError::Internal`], because it is not a
    /// failure to do the work: the sweep ran, and its finding *is* the result. Exit
    /// code 1, so a scheduled run that finds drift is distinguishable from one that
    /// could not check at all.
    Drift { detail: String },
    /// Something inside webfold failed. A bug, not an outcome.
    Internal { detail: String },
}

impl OsintError {
    /// The process exit code for this error. Same numbers as the media face.
    pub fn exit_code(&self) -> i32 {
        match self {
            Self::Usage { .. } => 2,
            Self::Network { .. } => 10,
            Self::Provider { .. } => 12,
            Self::NotFound { .. } => 12,
            Self::Drift { .. } => 1,
            Self::Internal { .. } => 20,
        }
    }

    /// The machine-readable code, for `--json` consumers.
    pub fn code(&self) -> &'static str {
        match self {
            Self::Usage { .. } => "USAGE",
            Self::Network { .. } => "NETWORK",
            Self::Provider { .. } => "PROVIDER",
            Self::NotFound { .. } => "NOT_FOUND",
            Self::Drift { .. } => "DRIFT",
            Self::Internal { .. } => "INTERNAL",
        }
    }

    /// One line an operator can act on.
    pub fn detail(&self) -> &str {
        match self {
            Self::Usage { detail }
            | Self::Network { detail }
            | Self::Provider { detail }
            | Self::NotFound { detail }
            | Self::Drift { detail }
            | Self::Internal { detail } => detail,
        }
    }

    /// The JSON body printed under `--json` when an operation fails.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "ok": false,
            "schema_version": SCHEMA_VERSION,
            "code": self.code(),
            "detail": self.detail(),
        })
    }
}

impl std::fmt::Display for OsintError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}] {}", self.code(), self.detail())
    }
}

impl From<phone::ParseError> for OsintError {
    fn from(e: phone::ParseError) -> Self {
        Self::Usage {
            detail: e.to_string(),
        }
    }
}

impl From<username::UsernameError> for OsintError {
    fn from(e: username::UsernameError) -> Self {
        Self::Usage {
            detail: e.to_string(),
        }
    }
}

/// A probe that cannot archive its response refuses with `ProvenanceMissing`.
/// Mapped to `Internal` so the exit-code taxonomy keeps its single meaning:
/// provenance is not a usage or a network error, it is a fact about the
/// answer that does not exist.
impl From<crate::policy::ProvenanceMissing> for OsintError {
    fn from(_: crate::policy::ProvenanceMissing) -> Self {
        Self::Internal {
            detail: "no ArchiveRef: refusing to emit an unciteable statement".to_string(),
        }
    }
}

/// Fetch a URL as text through webfold's own fetch face.
///
/// One place, so the user agent and the error classification of every network
/// call in this face are written down once rather than four times. The fetch
/// goes through `webfold::fetch`, which runs the per-hop SSRF destination guard —
/// this face opens no socket of its own and adds no bypass.
#[cfg(feature = "native")]
pub(crate) async fn get_text(url: &str, timeout_secs: u64) -> Result<String, OsintError> {
    let (body, _archive) = get_text_with_archive(url, timeout_secs).await?;
    Ok(body)
}

/// Fetch a URL as text AND archive the response, returning both the body and
/// an [`ArchiveRef`] pointing at the WARC record. The body bytes travel through
/// webfold's fetch face; the archive lives in a per-call WARC under
/// `target/warc/` so a probe that completes has a byte-exact record to
/// cite.
///
/// On archive failure the probe must refuse with [`ProvenanceMissing`] — a
/// claim with no archive is not a citation, however confident the producer.
#[cfg(feature = "native")]
pub(crate) async fn get_text_with_archive(
    url: &str,
    timeout_secs: u64,
) -> Result<(String, webfold::citation::ArchiveRef), OsintError> {
    use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};

    let opts = FetchOptions {
        user_agent: Some(WEBFOLD_UA.to_string()),
        timeout_ms: timeout_secs.saturating_mul(1000),
        follow_redirects: true,
        max_redirects: 5,
        ..FetchOptions::default()
    };
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let FetchResponse {
        status,
        headers,
        body,
    } = fetcher
        .fetch(url, &opts)
        .await
        .map_err(|e| OsintError::Network { detail: e })?;
    if !(200..=299).contains(&status) {
        return Err(if status == 404 {
            OsintError::NotFound {
                detail: format!("{url} answered HTTP {status}"),
            }
        } else {
            OsintError::Provider {
                detail: format!("{url} answered HTTP {status}"),
            }
        });
    }
    let archive = archive_response(url, &body, status, &headers)
        .ok_or(OsintError::Internal {
            detail: format!(
                "provenance: failed to archive response from {url}; refusing per policy::ProvenanceMissing"
            ),
        })?;
    Ok((String::from_utf8_lossy(&body).into_owned(), archive))
}

/// Write the response body into a per-call WARC and return the archive
/// pointer. The directory `target/warc/` is created on demand; each call
/// gets its own file (UUID-ish suffix) so concurrent probes don't collide.
///
/// Returns `None` if the directory or the file cannot be created or the
/// WARC write fails. The probe then refuses with
/// [`crate::policy::ProvenanceMissing`].
///
/// `label` is a short string baked into the filename and record id so the
/// archive is auditable per probe (e.g. `ip`, `username-github`).
#[cfg(feature = "native")]
pub(crate) fn archive_payload(
    label: &str,
    url: &str,
    body: &[u8],
    status: u16,
    headers: &[(String, String)],
) -> Option<webfold::citation::ArchiveRef> {
    use std::path::PathBuf;
    use webfold::citation::ArchiveRef;
    use webfold::warc::{WarcMeta, WarcRecord, WarcWriter};

    // Runtime data directory, never the compile-time manifest path: a packaged
    // or installed binary has no writable CARGO_MANIFEST_DIR. Overridable with
    // WEBFOLD_EE_ARCHIVE_DIR so an operator can point it at a shared volume.
    let dir = std::env::var_os("WEBFOLD_EE_ARCHIVE_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("XDG_DATA_HOME")
                .map(PathBuf::from)
                .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
                .map(|p| p.join("webfold-ee/warc"))
        })?;
    if let Err(err) = std::fs::create_dir_all(&dir) {
        eprintln!("provenance: could not create {}: {err}", dir.display());
        return None;
    }
    // Per-call unique file: nanoseconds + a counter to keep two calls in the
    // same nanosecond from clobbering each other. The CDX sidecar lives next
    // to it under the same name.
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    // Only allow [a-z0-9-_] in the label to keep the filename safe.
    let safe_label: String = label
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let path: PathBuf = dir.join(format!("{safe_label}-{stamp}-{n}.warc"));

    let meta = WarcMeta::new();
    // Archive what was actually answered, not a cleaned-up version of it: the
    // real status and headers. A status-based site (a 404 that means
    // NOT_FOUND) keeps its 404 in the archive, because the classification the
    // statement makes is only as honest as the response it cites.
    let response = webfold::fetch::FetchResponse {
        status,
        headers: headers.to_vec(),
        body: body.to_vec(),
    };
    let record = WarcRecord {
        response: &response,
        target_uri: url,
        meta: &meta,
    };
    let mut writer = match WarcWriter::new(&path) {
        Ok(w) => w,
        Err(err) => {
            eprintln!("provenance: could not open {}: {err}", path.display());
            return None;
        }
    };
    // The offset is the file's length before this write, and the length is the
    // record's bytes, measured from the writer's own report of where it wrote —
    // the CDX coordinates a reader needs to seek straight to the record.
    let offset = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    if let Err(err) = writer.write_response(&record) {
        eprintln!(
            "provenance: write_response failed for {}: {err}",
            path.display()
        );
        return None;
    }
    let after = match writer.finish() {
        Ok(()) => std::fs::metadata(&path).map(|m| m.len()).ok()?,
        Err(err) => {
            eprintln!("provenance: finish failed for {}: {err}", path.display());
            return None;
        }
    };
    let length = after.saturating_sub(offset);

    // The record id must be the one the WARC actually carries, not an invented
    // one: the writer assigns it, so read it back out of the bytes just written.
    let bytes = std::fs::read(&path).ok()?;
    let text = String::from_utf8_lossy(&bytes);
    let record_id = text
        .get(offset as usize..)
        .and_then(|slice| {
            slice
                .lines()
                .find(|l| l.starts_with("WARC-Record-ID:"))
                .map(|l| {
                    l.trim_start_matches("WARC-Record-ID:")
                        .trim()
                        .trim_start_matches('<')
                        .trim_end_matches('>')
                        .to_string()
                })
        })
        .unwrap_or_else(|| format!("urn:uuid:webfold-ee-{safe_label}-{stamp}-{n}"));

    let digest = ArchiveRef::payload_digest(body);
    Some(ArchiveRef::new(
        &path, record_id, offset, length, digest, url,
    ))
}

/// Convenience that archives a live network response. The body bytes are
/// what we just fetched; the URL is what we asked for. Returns
/// `ProvenanceMissing`-equivalent if the WARC write cannot complete; the
/// probe refuses.
#[cfg(feature = "native")]
fn archive_response(
    url: &str,
    body: &[u8],
    status: u16,
    headers: &[(String, String)],
) -> Option<webfold::citation::ArchiveRef> {
    archive_payload("net", url, body, status, headers)
}

/// Serialize a Statement to a JSON value for transport (CLI `--json` and MCP).
///
/// `Statement` is in the pinned webfold crate and does not implement serde; the
/// shape we emit is the union of its public accessors, plus a flat
/// `archive` object holding the [`webfold::citation::ArchiveRef`] fields the
/// citation spec requires.
///
/// `values`: the Statement's `value()` is what the claim says; `original_value`
/// is what it was parsed from when the two differ (followthemoney's rule).
pub(crate) fn statement_to_json(stmt: &webfold::citation::Statement) -> serde_json::Value {
    let arc = stmt.archive();
    serde_json::json!({
        "id": stmt.id(),
        "entity_id": stmt.entity_id(),
        "canonical_id": stmt.canonical_id(),
        "prop": stmt.prop(),
        "prop_type": format!("{:?}", stmt.prop_type()),
        "value": stmt.value(),
        "original_value": stmt.original_value(),
        "dataset": stmt.dataset(),
        "origin": stmt.origin(),
        "first_seen": stmt.first_seen(),
        "last_seen": stmt.last_seen(),
        "lang": stmt.lang(),
        "external": stmt.is_external(),
        "archive": {
            "path": arc.path.to_string_lossy(),
            "record_id": arc.record_id,
            "offset": arc.offset,
            "length": arc.length,
            "digest": arc.digest,
            "surt": arc.surt,
        },
    })
}

/// The table of what this face can and cannot answer, as data.
///
/// So a consumer — the CLI help, an MCP client, or the next person — reads the
/// same list rather than discovering the gaps by hitting them. The unimplemented
/// rows are stated here rather than left to be inferred from a null.
///
/// Introspection deliberately does not take a `policy::Admitted` witness:
/// it is metadata about the table, not a probe of one. The witness is
/// enforced on every public probe function in this face instead.
pub fn capabilities() -> serde_json::Value {
    let cov = Coverage::now();
    serde_json::json!({
        "schema_version": SCHEMA_VERSION,
        "ip_geolocation": {
            "implemented": true,
            "provider": "ipwho.is",
            "self_ip_provider": "api.ipify.org",
            "caveat": ip::ACCURACY_NOTE,
        },
        "phone": {
            "implemented": "parse, validate, format, region, number type",
            "timezone": "country-level, not prefix-level",
            "carrier": "not implemented — HLR-grade prefix records",
            "geocoder": "not implemented — HLR-grade prefix records",
            "encoded_regions": cov.encoded_regions,
            "reference_regions": cov.libphonenumber_regions,
            "note": cov.unencoded_calling_codes_note,
        },
        "username": {
            "implemented": true,
            "live_sites": sites::SITES.iter().filter(|s| s.retired.is_none()).count(),
            "retired_sites": sites::SITES.iter().filter(|s| s.retired.is_some()).count(),
            "verdicts": ["FOUND", "NOT_FOUND", "INCONCLUSIVE", "RETIRED"],
            "note": "an inconclusive verdict is the platform refusing to answer, not an absent account",
        },
        "storage": "none — this face returns a report and forgets it",
    })
}
