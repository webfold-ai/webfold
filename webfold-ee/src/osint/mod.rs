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
        Self::Usage { detail: e.to_string() }
    }
}

impl From<username::UsernameError> for OsintError {
    fn from(e: username::UsernameError) -> Self {
        Self::Usage { detail: e.to_string() }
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
    use webfold::fetch::{FetchBackend, FetchOptions, FetchResponse};

    // webfold identifies as webfold — see [`WEBFOLD_UA`]. Settable only since
    // transport rev a9d8e98; before it the direct transport refused one.
    let opts = FetchOptions {
        user_agent: Some(WEBFOLD_UA.to_string()),
        timeout_ms: timeout_secs.saturating_mul(1000),
        follow_redirects: true,
        max_redirects: 5,
        ..FetchOptions::default()
    };
    let fetcher = webfold::fetch::native::NativeFetcher::new();
    let FetchResponse { status, body, .. } = fetcher
        .fetch(url, &opts)
        .await
        .map_err(|e| OsintError::Network { detail: e })?;
    if !(200..=299).contains(&status) {
        return Err(if status == 404 {
            OsintError::NotFound { detail: format!("{url} answered HTTP {status}") }
        } else {
            OsintError::Provider { detail: format!("{url} answered HTTP {status}") }
        });
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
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
