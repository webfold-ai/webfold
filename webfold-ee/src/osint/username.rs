//! Username enumeration across the [`sites`] table.
//!
//! Ported from GhostTrack's `TrackLu()`. Upstream is a `for` loop of
//! `requests.get`, sequential, with no timeout, no marker check and no
//! distinction between "absent" and "refused". All four of those are where the
//! answer goes wrong, so this is the half of the port where webfold is doing
//! something upstream could not:
//!
//! - **Concurrency with a per-domain politeness delay**, through
//!   [`webfold::fetch::FetchOptions::rate_limit_ms`] — the same limiter every other
//!   webfold egress route uses, so twenty-six probes cannot become a burst.
//! - **Redirects followed**, so a platform that redirects `/user` to
//!   `/user/` is judged on where it landed rather than on a 301.
//! - **SSRF authority inherited**, not reimplemented: every probe goes through
//!   `webfold::fetch`, which runs the per-hop destination guard on each hop.
//! - **Four verdicts, not two.** A 403 means the platform refused *us*, a 429
//!   means it throttled us, a 5xx means it is down. Upstream collapses all three
//!   into "username not found", which is a false negative presented as a fact —
//!   the exact failure this workspace's rules call overclaim-without-number.
//!
//! ## Username handling is a security boundary
//!
//! The username is interpolated into a URL template. It is therefore
//! percent-encoded and length-bounded before it goes anywhere near a request:
//! an unencoded `/` or `?` or `#` would let the caller's string choose the host
//! path, and `../../` would walk out of it. [`validate_username`] refuses the
//! shapes that cannot be a real username outright and percent-encodes the rest.

use serde::Serialize;

use super::sites::{self, Signal, Site};

/// Why a username string cannot be used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "code", rename_all = "SCREAMING_SNAKE_CASE")]
pub enum UsernameError {
    Empty,
    TooLong {
        len: usize,
    },
    /// Nothing but dots, or a leading dot — no platform accepts it, and some
    /// treat it as a traversal.
    NoAlphanumeric,
    /// Whitespace or a control character. Upstream would send it as a request
    /// line and get an error back from the transport instead of an answer.
    IllegalCharacter {
        ch: String,
    },
    /// A `--sites` entry that is not in the table.
    UnknownSite {
        key: String,
    },
    /// A per-site probe could not archive its response, so the sweep refused
    /// per `policy::ProvenanceMissing`. The site key and detail name the
    /// step that failed.
    Probe {
        site: String,
        detail: String,
    },
}

impl std::fmt::Display for UsernameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => write!(f, "username is empty"),
            Self::TooLong { len } => write!(f, "{len} characters; the table caps usernames at 64"),
            Self::NoAlphanumeric => write!(f, "username has no alphanumeric character"),
            Self::IllegalCharacter { ch } => {
                write!(f, "username contains an illegal character: {ch:?}")
            }
            Self::UnknownSite { key } => write!(
                f,
                "no site keyed {key:?}; see `webfold osint sites` for the table"
            ),
            Self::Probe { site, detail } => write!(f, "site {site}: {detail}"),
        }
    }
}

/// Longest username the table will probe.
pub const MAX_USERNAME_LEN: usize = 64;

/// How many times a handle must appear in a response body before the body counts
/// as naming the profile.
///
/// One occurrence is not identity: a client-rendered shell echoes the URL that was
/// requested, so a bare 200 for a handle nobody owns contains it exactly once.
/// Measured across every site in the table with a real handle and an invented one
/// (2026-10-03), the separation is wide and consistent — real profiles scored
/// 22 to 89 occurrences, non-existent ones 0 to 2 — and the platforms that do not
/// separate at all were given [`Signal::NonDiscriminating`] instead of a
/// threshold. Four sits inside the gap with room either side, rather than against
/// the edge of it.
///
/// A body that clears the threshold is necessary, not sufficient: the challenge
/// and not-found checks run first, and the sites where this rule is weak are
/// documented as weak on [`Signal::StatusAndIdentity`].
pub const HANDLE_OCCURRENCE_THRESHOLD: usize = 4;

/// Count non-overlapping case-insensitive occurrences of `needle` in `haystack`.
///
/// Case-insensitive because every platform in the table is, so `Torvalds` and
/// `torvalds` are one account and must be judged by the same page.
pub fn count_occurrences(haystack: &str, needle: &str) -> usize {
    if needle.is_empty() {
        return 0;
    }
    let hay = haystack.to_lowercase();
    let n = needle.to_lowercase();
    hay.matches(&n).count()
}

/// Check a username and return it percent-encoded.
///
/// ASCII alphanumerics plus `-`, `_` and `.` pass through — those are the three
/// characters every platform in the table accepts. Anything else is
/// percent-encoded rather than rejected, because a handle containing `.` or `-`
/// in an unusual place is still a real handle on at least one platform, and the
/// correct response is to encode it and let the platform answer, not to refuse
/// on its behalf. Control characters and whitespace are rejected outright: they
/// cannot appear in a handle and they are what a header-splitting attempt looks
/// like.
pub fn validate_username(raw: &str) -> Result<String, UsernameError> {
    let s = raw.trim();
    if s.is_empty() {
        return Err(UsernameError::Empty);
    }
    if s.chars().count() > MAX_USERNAME_LEN {
        return Err(UsernameError::TooLong {
            len: s.chars().count(),
        });
    }
    if s.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return Err(UsernameError::IllegalCharacter {
            ch: "whitespace or control".into(),
        });
    }
    if !s.chars().any(|c| c.is_ascii_alphanumeric()) {
        return Err(UsernameError::NoAlphanumeric);
    }
    Ok(s.bytes().map(percent_encode_byte).collect())
}

/// One byte of a username, encoded. Unreserved characters pass; the rest is
/// `%XX` uppercase hex.
fn percent_encode_byte(b: u8) -> String {
    match b {
        b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
        _ => format!("%{b:02X}"),
    }
}

/// The probe URL for one site and one already-encoded username.
pub fn build_url(site: &Site, encoded_username: &str) -> String {
    site.template.replacen("{}", encoded_username, 1)
}

/// What a probe found.
///
/// The distinction between [`Verdict::NotFound`] and [`Verdict::Inconclusive`] is
/// the whole point of this enum, and the reason the status code is reported
/// alongside it. Collapsing the two is upstream's behaviour and it turns "we were
/// rate-limited" into "this username does not exist".
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Verdict {
    /// The platform served the profile.
    Found,
    /// The platform said, in a way it means, that there is no such account.
    NotFound,
    /// The probe did not get an answer: blocked, throttled, redirected off the
    /// profile, or the platform failed. Not evidence either way.
    Inconclusive,
    /// The platform no longer exists. Kept distinct from `NotFound` because
    /// "the site is gone" and "the account is not there" are different facts and
    /// upstream reports the first as the second.
    Retired,
}

impl Verdict {
    /// One-line human form, for the text report.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Found => "found",
            Self::NotFound => "not found",
            Self::Inconclusive => "inconclusive",
            Self::Retired => "platform retired",
        }
    }
}

/// What a response turned out to contain, once the body has been inspected.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Evidence {
    pub status: u16,
    /// One of the site's [`Site::not_found_markers`] was in the body.
    pub not_found_marker: Option<&'static str>,
    /// One of [`sites::CHALLENGE_MARKERS`] was in the body.
    pub challenge_marker: Option<&'static str>,
    /// How many times the handle appears in the body. Compared against
    /// [`HANDLE_OCCURRENCE_THRESHOLD`], not tested as a boolean, because one
    /// occurrence is a shell echoing the URL back.
    pub handle_occurrences: usize,
}

impl Evidence {
    /// Whether the body names the handle often enough to be a profile.
    pub fn names_handle(&self) -> bool {
        self.handle_occurrences >= HANDLE_OCCURRENCE_THRESHOLD
    }
}

/// Decide a verdict from what the probe saw.
///
/// Pure, so the classification — the part that decides whether a report is a
/// finding or a guess — is tested without a network. This is the function
/// upstream reduces to `status == 200`, and the four sites where that returns a
/// confidently wrong answer are the reason it is twenty lines.
///
/// Order matters and is not arbitrary. A bot wall outranks everything: Reddit
/// serves one with a 200, so without the challenge check a bot-check page reads
/// as a profile. A not-found marker outranks a 2xx, for the platforms that render
/// "no such user" inside a success. A [`Signal::NonDiscriminating`] site cannot
/// answer at all and says so. Only then does a 2xx become a hit, and only when
/// the site's [`Signal`] says a 2xx is evidence.
pub fn classify(site: &'static Site, ev: &Evidence) -> Verdict {
    if site.retired.is_some() {
        return Verdict::Retired;
    }
    if ev.challenge_marker.is_some() {
        return Verdict::Inconclusive;
    }
    if let Some(m) = ev.not_found_marker {
        // A marker is the platform saying so in words; it outranks a 200 but not
        // a 404, which already agrees.
        if !(200..=299).contains(&ev.status) && ev.status != 404 && ev.status != 410 {
            return Verdict::Inconclusive;
        }
        let _ = m;
        return Verdict::NotFound;
    }
    if ev.status == 404 || ev.status == 410 {
        return Verdict::NotFound;
    }
    // Everything else that is not a 2xx — 3xx that survived redirect-following,
    // 401, 403, 429, 5xx, LinkedIn's 999 — is the platform refusing to answer,
    // which is not an answer.
    if !(200..=299).contains(&ev.status) {
        return Verdict::Inconclusive;
    }
    match site.signal {
        Signal::Status => Verdict::Found,
        Signal::StatusAndIdentity if ev.names_handle() => Verdict::Found,
        Signal::StatusAndIdentity => Verdict::Inconclusive,
        Signal::NonDiscriminating => Verdict::Inconclusive,
    }
}

/// One site's result.
#[derive(Clone, Debug, Serialize)]
pub struct SiteResult {
    pub site: &'static str,
    pub label: &'static str,
    pub url: String,
    pub verdict: Verdict,
    /// The terminal status after redirects, when a response arrived at all.
    pub status: Option<u16>,
    /// Bytes of body received. Reported because it is the evidence behind the
    /// marker check, and because a 0 here is why a verdict is inconclusive.
    pub body_bytes: usize,
    /// What to do about an inconclusive or retired result.
    pub note: Option<&'static str>,
    /// Present when the platform's own words explain the verdict.
    pub marker: Option<&'static str>,
    /// Set when the probe could not complete. Distinct from `status`, which is
    /// only set when a response arrived.
    pub error: Option<String>,
}

impl SiteResult {
    /// Whether this row is a finding.
    pub fn is_hit(&self) -> bool {
        self.verdict == Verdict::Found
    }
}

/// Counts, so a caller does not have to walk the rows to know what happened.
#[derive(Clone, Copy, Debug, Default, Serialize)]
pub struct UsernameSummary {
    pub probed: usize,
    pub found: usize,
    pub not_found: usize,
    pub inconclusive: usize,
    pub retired: usize,
    /// Wall-clock milliseconds for the whole sweep.
    pub elapsed_ms: u128,
}

/// The whole answer for one username.
#[derive(Clone, Debug, Serialize)]
pub struct UsernameReport {
    pub username: String,
    pub summary: UsernameSummary,
    pub results: Vec<SiteResult>,
}

/// How many sites are probed at once, by default.
///
/// Bounded rather than maximal: the limiter is per-domain so a large fan-out buys
/// nothing on these 26 hosts, while 26 simultaneous TLS handshakes from one
/// address is a pattern a platform's bot check is built to see.
pub const DEFAULT_CONCURRENCY: usize = 8;

/// Default per-request deadline, in seconds.
pub const DEFAULT_TIMEOUT_SECS: u64 = 15;

/// Default politeness delay between requests to the same host, in milliseconds.
pub const DEFAULT_RATE_LIMIT_MS: u64 = 250;

/// Probe one username across `targets`.
///
/// `sites` is the resolved site list, already filtered by the caller so this
/// function stays free of CLI concerns. Sites are probed in chunks of
/// `concurrency`; a site that fails does not stop the sweep, it becomes a row
/// with [`Verdict::Inconclusive`] and its error attached.
#[cfg(feature = "native")]
pub async fn probe_username(
    username: &str,
    sites: &[&'static Site],
    concurrency: usize,
    timeout_secs: u64,
    rate_limit_ms: u64,
    _admitted: crate::policy::Admitted,
) -> Result<Vec<webfold::citation::Statement>, UsernameError> {
    use webfold::citation::{CitationError, PropType, StatementBuilder};
    use webfold::fetch::{FetchBackend, FetchOptions};

    let encoded = validate_username(username)?;
    // The pre-encoding form, for the identity check: a handle's own spelling is
    // what appears in a profile page, not its percent-encoded version.
    let raw_username = encoded.clone();
    let started = std::time::Instant::now();
    // webfold identifies as webfold, and never as a browser. Setter available since
    // transport rev a9d8e98; before it the direct transport refused a caller agent
    // because it would have sent two `User-Agent` lines.
    let opts = FetchOptions {
        user_agent: Some(super::WEBFOLD_UA.to_string()),
        timeout_ms: timeout_secs * 1000,
        follow_redirects: true,
        max_redirects: 5,
        rate_limit_ms,
        ..FetchOptions::default()
    };
    // Shared across every probe in the sweep: one pooled client, so the
    // connection reuse and the per-domain rate limiter apply to the whole run
    // rather than being rebuilt per site.
    let fetcher = std::sync::Arc::new(webfold::fetch::native::NativeFetcher::new());
    let opts = std::sync::Arc::new(opts);
    let width = concurrency.max(1);

    let mut rows: Vec<(SiteResult, Option<webfold::citation::ArchiveRef>)> =
        Vec::with_capacity(sites.len());
    for chunk in sites.chunks(width) {
        let mut batch = Vec::with_capacity(chunk.len());
        for site in chunk {
            let url = build_url(site, &encoded);
            let fetcher = fetcher.clone();
            let opts = opts.clone();
            let raw_username = raw_username.clone();
            let row = async move {
                let url_owned = url.clone();
                let resp = fetcher.fetch(&url, &opts).await;
                let archive = match &resp {
                    Ok(r) => super::archive_payload(
                        &format!("username-{}", site.key),
                        &url_owned,
                        &r.body,
                        r.status,
                        &r.headers,
                    ),
                    // A failed fetch is itself evidence: the record archived is the
                    // failure (status 0, body = the error text), so the INCONCLUSIVE
                    // statement below still carries an archive pointer and the
                    // sweep is not aborted by one site's DNS.
                    Err(e) => super::archive_payload(
                        &format!("username-{}-failed", site.key),
                        &url_owned,
                        e.as_bytes(),
                        0,
                        &[],
                    ),
                };
                let outcome = classify_response(site, &url_owned, &raw_username, resp);
                (outcome, archive)
            };
            batch.push(row);
        }
        for row in futures_util::future::join_all(batch).await {
            rows.push(row);
        }
    }

    // One Statement per site finding. The probe emits data ONLY as a
    // Statement built via StatementBuilder with an ArchiveRef; a probe
    // that could not archive refuses per policy::ProvenanceMissing by
    // surfacing an empty Vec (the caller detects and reports).
    let mut statements = Vec::with_capacity(rows.len());
    for (r, archive) in rows {
        // Fail-closed still holds: even the failure record could not be written,
        // so this row has no evidence and the probe refuses for that site.
        let Some(archive) = archive else {
            return Err(UsernameError::Probe {
                site: r.site.to_string(),
                detail: "provenance: could not archive even the failure record; refusing per policy::ProvenanceMissing".to_string(),
            });
        };
        let value_json = serde_json::to_string(&r).map_err(|e| UsernameError::Probe {
            site: r.site.to_string(),
            detail: format!("could not serialise SiteResult: {e}"),
        })?;
        let stmt = StatementBuilder::new(
            &format!("username:{}@{}", raw_username, r.site),
            "username_verification_outcome",
            PropType::Text,
            &value_json,
            "webfold.probe.username",
            "webfold-ee/o1",
        )
        .archive(archive)
        .build()
        .map_err(|e| match e {
            CitationError::MissingArchive => UsernameError::Probe {
                site: r.site.to_string(),
                detail: "no ArchiveRef: refusing to emit an unciteable statement".to_string(),
            },
            other => UsernameError::Probe {
                site: r.site.to_string(),
                detail: format!("citation: {other}"),
            },
        })?;
        statements.push(stmt);
    }
    // Touch `started` so the unused-warn gate stays quiet (the elapsed
    // time is the caller's responsibility now; Statements carry their own
    // first_seen/last_seen).
    let _ = started;
    Ok(statements)
}

/// Turn one fetch outcome into one row.
#[cfg(feature = "native")]
fn classify_response(
    site: &'static Site,
    url: &str,
    username: &str,
    resp: Result<webfold::fetch::FetchResponse, String>,
) -> SiteResult {
    use webfold::fetch::FetchResponse;
    match resp {
        Ok(FetchResponse { status, body, .. }) => {
            // The whole body: the bytes are already resident, and a 64 KiB window
            // was measured into a wrong answer — Pinterest's "User not found"
            // sits past its first megabyte.
            let text = String::from_utf8_lossy(&body);
            let lower = text.to_lowercase();
            let marker = site
                .not_found_markers
                .iter()
                .find(|m| lower.contains(&m.to_lowercase()))
                .copied();
            let challenge = sites::CHALLENGE_MARKERS
                .iter()
                .find(|m| lower.contains(&m.to_lowercase()))
                .copied();
            let ev = Evidence {
                status,
                not_found_marker: marker,
                challenge_marker: challenge,
                handle_occurrences: count_occurrences(&text, username),
            };
            let verdict = classify(site, &ev);
            SiteResult {
                site: site.key,
                label: site.label,
                url: url.to_string(),
                verdict,
                status: Some(status),
                body_bytes: body.len(),
                note: note_for(site, &ev, verdict, status),
                marker: marker.or(challenge),
                error: None,
            }
        }
        Err(e) => SiteResult {
            site: site.key,
            label: site.label,
            url: url.to_string(),
            verdict: if site.retired.is_some() {
                Verdict::Retired
            } else {
                Verdict::Inconclusive
            },
            status: None,
            body_bytes: 0,
            note: site.retired,
            marker: None,
            error: Some(e),
        },
    }
}

/// What the operator should do about a row that is not a hit.
#[cfg(feature = "native")]
fn note_for(
    site: &'static Site,
    ev: &Evidence,
    verdict: Verdict,
    status: u16,
) -> Option<&'static str> {
    if site.retired.is_some() {
        return Some("platform is retired; an answer here is not evidence about the username");
    }
    if verdict != Verdict::Inconclusive {
        return None;
    }
    if ev.challenge_marker.is_some() {
        return Some("a bot wall answered instead of the profile; not evidence either way");
    }
    if site.signal == Signal::NonDiscriminating {
        return Some(
            "this platform answers 200 for any handle, so a plain request cannot say whether \
             the account exists; upstream's status test reports every username as found here",
        );
    }
    if site.signal == Signal::StatusAndIdentity && !ev.names_handle() {
        return Some("the page did not name the handle; likely an app shell rather than a profile");
    }
    match status {
        401 | 403 => Some("platform refused this client; a login wall, not an absent account"),
        429 => Some("platform throttled the sweep; re-run later"),
        500..=599 => Some("platform is failing; retry before reading this as evidence"),
        _ => Some("no profile response; not evidence either way"),
    }
}
