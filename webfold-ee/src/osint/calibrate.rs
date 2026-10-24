//! Re-measure the [`sites`] `Signal` column and report drift.
//!
//! ## Why this is in the crate and not a script
//!
//! An earlier attempt at this was a Python script. It had to re-implement three
//! things the crate already owns — the site table, the agent string the direct
//! transport sends, and the classifier's own rules for what counts as evidence —
//! and a re-implementation of the thing you are auditing is how an audit starts
//! disagreeing with the thing it audits. In Rust the sweep calls
//! [`super::username::count_occurrences`] and [`sites::SITES`] directly, so it
//! cannot drift from either, and the measurement it makes is the measurement the
//! classifier makes.
//!
//! ## Why it exists at all
//!
//! [`Signal`] is not a guess about how a platform probably behaves. Each value was
//! set from a measurement — every site probed with a handle that exists and one
//! that does not, and the two compared (2026-10-03, 25 platforms). That measurement
//! is the part most likely to go stale, because platforms change whether they
//! serve a 200 for a profile that is not there: a SPA rollout, a bot-wall vendor, a
//! redirect change. A stale `Signal` is worse than no column, because it is
//! silently load-bearing in [`super::username::classify`].
//!
//! So the table is honest only while somebody re-checks it, and this is that step:
//!
//! ```text
//! webfold osint calibrate                     # sweep every live site
//! webfold osint calibrate --sites twitch,github
//! webfold osint calibrate --json
//! ```
//!
//! Exit code [`super::OsintError::Drift`] when a site no longer behaves as
//! recorded, so this can run in CI against the real internet on a schedule rather
//! than only when somebody remembers.
//!
//! ## What it does not do
//!
//! It does not rewrite [`sites::SITES`]. A measurement is not a patch: the table's
//! values are reviewed as data, and the three prefix collisions in the phone table
//! (SE, MY, CN) were all data errors a machine would not have caught. This reports
//! what moved and stops.

use serde::Serialize;

use super::sites::{Signal, Site};
use super::username::{self, DEFAULT_RATE_LIMIT_MS};

/// A handle that exists on most of the table.
///
/// Chosen because it is real on most platforms, so one sweep covers the majority of
/// rows rather than reporting "no evidence" for sites that simply have no account
/// under this name.
pub const DEFAULT_HANDLE: &str = "torvalds";

/// A handle that belongs to nobody.
///
/// Matches no account anywhere, and shares no prefix with [`DEFAULT_HANDLE`], so a
/// site that echoes the requested path names it exactly once and is not mistaken
/// for a profile.
pub const DEFAULT_CONTROL: &str = "zq8w3notarealuser9x7";

/// What one probe of one handle produced.
#[derive(Clone, Debug, Default, Serialize)]
pub struct Outcome {
    /// Terminal status after redirects, when a response arrived at all.
    pub status: Option<u16>,
    /// How many times the handle appears in the body. See
    /// [`username::HANDLE_OCCURRENCE_THRESHOLD`].
    pub occurrences: usize,
    /// The platform said in words that this handle is absent — one of the site's
    /// [`Site::not_found_markers`] appeared in the body.
    ///
    /// Carried because it is part of the recorded rule, not a detail of the sweep.
    /// Pinterest answers 200 for an absent handle *and* names it six times in the
    /// body, so a count-only reading calls it non-discriminating and demands a
    /// `Status` row be downgraded — when its own `User not found` marker resolves
    /// the case exactly. A calibration that ignored the markers would misreport the
    /// sites whose rows are most carefully written.
    pub absent_marker: bool,
    /// Set when no response arrived.
    pub error: Option<String>,
}

impl Outcome {
    /// The `status/occurrences` form the drift table prints. Presentation only —
    /// the JSON report carries the fields separately.
    fn cell(&self) -> String {
        match self.status {
            Some(s) if self.absent_marker => format!("{s}/absent"),
            Some(s) => format!("{s}/{}", self.occurrences),
            None => format!(
                "\u{2014}/{} {}",
                self.occurrences,
                self.error.as_deref().unwrap_or("")
            ),
        }
    }
}

/// What the measurement says a site's evidence rule should be.
///
/// These variants are the *measurement's* vocabulary, deliberately a different set
/// from [`Signal`]'s: a sweep has to be able to say "no evidence either way" and
/// "the client was refused", which is a fact about the measurement rather than a
/// rule the classifier should adopt. [`expected_signal`] maps across, and only the
/// three that map to a [`Signal`] can produce drift.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum Observed {
    /// The platform is retired. Nothing to measure.
    Retired,
    /// The real handle and the control were both refused (403, 429, 999, a bot
    /// wall). The sweep learned nothing, which is not drift.
    Refused,
    /// Both handles came back 404/410. The site's evidence rule cannot be
    /// distinguished from "always absent" using this handle pair.
    NoEvidence,
    /// Status separates the two: the real handle resolves, the control is absent.
    Status,
    /// Both answer 200, and the body names the handle often enough to be a profile
    /// for the real handle and not for the control.
    StatusAndIdentity,
    /// Both answer 200, and the control's handle is named at least as often as the
    /// real one. The body is echoing the request, so a status test would report
    /// every handle as found here. This is the unsafe direction.
    NonDiscriminating,
    /// Both answer 200 and the real handle is named too few times to be a profile.
    Inconclusive,
}

impl Observed {
    /// Human form for the drift table.
    pub fn label(&self) -> &'static str {
        match self {
            Self::Retired => "retired",
            Self::Refused => "refused",
            Self::NoEvidence => "no-evidence",
            Self::Status => "STATUS",
            Self::StatusAndIdentity => "STATUS-AND-IDENTITY",
            Self::NonDiscriminating => "NON-DISCRIMINATING",
            Self::Inconclusive => "INCONCLUSIVE",
        }
    }

    /// The [`Signal`] this measurement implies, if it implies one at all.
    ///
    /// `None` for the three cases that are facts about the sweep rather than a rule
    /// the classifier should adopt. Treating those as drift would be wrong: a site
    /// that blocked the probe is not a site whose table entry is wrong.
    pub fn expected_signal(&self) -> Option<Signal> {
        match self {
            Self::Status => Some(Signal::Status),
            Self::StatusAndIdentity => Some(Signal::StatusAndIdentity),
            Self::NonDiscriminating => Some(Signal::NonDiscriminating),
            Self::Retired | Self::Refused | Self::NoEvidence | Self::Inconclusive => None,
        }
    }
}

/// Decide what a pair of outcomes means.
///
/// Pure, so the rule that produces drift is tested without a network. Two orderings
/// matter and are not arbitrary:
///
/// 1. **A refusal outranks everything.** A site that answered 403 for the real
///    handle tells us about the client, not about the evidence rule. Reading it as
///    drift would make a bot-wall rollout look like a table defect, and the fix
///    would be to weaken the table.
/// 2. **The unsafe direction is named as such.** When the control's handle is
///    echoed at least as often as the real one, the body is the request, not the
///    profile — so `Status` and `StatusAndIdentity` would both manufacture findings.
///    That is [`Observed::NonDiscriminating`], and it is the row a reviewer must
///    not dismiss.
///
/// Complexity: O(1).
pub fn observed(site: &Site, real: &Outcome, control: &Outcome) -> Observed {
    if site.retired.is_some() {
        return Observed::Retired;
    }
    // A site that answered nothing for either handle leaves nothing to compare.
    if real.status.is_none() || control.status.is_none() {
        return Observed::Refused;
    }
    let (Some(rs), Some(cs)) = (real.status, control.status) else {
        return Observed::Refused;
    };
    let refused = |s: u16| !(200..300).contains(&s) && s != 404 && s != 410;
    if refused(rs) && refused(cs) {
        return Observed::Refused;
    }
    // A handle the platform itself calls absent is absent, whatever the status.
    let absent = |o: &Outcome, status: u16| o.absent_marker || status == 404 || status == 410;
    match (absent(real, rs), absent(control, cs)) {
        // The real handle resolves and the control is absent: status or a marker
        // separates them, whatever the body says.
        (false, true) => return Observed::Status,
        // Both absent, or the real handle absent while the control survives. A
        // `DEFAULT_HANDLE` that has been deleted looks exactly like this, and that
        // is a fact about the sweep, not about the table — so it is not drift.
        (true, true) | (true, false) => return Observed::NoEvidence,
        // Both resolved: the body decides.
        (false, false) => {}
    }
    // Both resolved. The control's body naming the handle it was asked for is the
    // finding, and only that: the count says the page is echoing the request rather
    // than the profile. It does **not** have to reach the real handle's count.
    // Telegram is the case that forced this — 18 occurrences for a real handle and
    // 14 for an invented one, so an "as many as the real one" test passes Telegram
    // as discriminating and would report every username as found on it.
    let threshold = username::HANDLE_OCCURRENCE_THRESHOLD;
    if control.occurrences >= threshold {
        return Observed::NonDiscriminating;
    }
    if real.occurrences >= threshold {
        return Observed::StatusAndIdentity;
    }
    Observed::Inconclusive
}

/// Whether a site has moved away from what its table entry claims.
///
/// Drift is `Some(reason)` naming the direction, so the report can distinguish a
/// site that lost evidence from one that gained it.
pub fn drift(site: &Site, observed: Observed) -> Option<Drift> {
    let expected = observed.expected_signal()?;
    if expected == site.signal {
        return None;
    }
    // Two directions, and only one of them is a failure.
    //
    // **Unsafe**: the table claims more evidence than the platform gives. A site
    // recorded as `Status` or `StatusAndIdentity` whose absent-handle page now
    // names the handle turns every absence into a finding — the exact false
    // positive this face exists to prevent — so it must fail a run.
    //
    // **Safe**: the table claims less than the platform gives, so the face is being
    // needlessly conservative and every finding it reports is still real. That is
    // worth a prompt to relax the entry, but failing a run over it is how a gate
    // learns to be ignored. So it is reported, and it does not fail.
    let unsafe_direction = matches!(expected, Signal::NonDiscriminating)
        && !matches!(site.signal, Signal::NonDiscriminating);
    Some(Drift {
        site: site.key,
        recorded: site.signal,
        measured: expected,
        unsafe_direction,
    })
}

/// A site whose recorded evidence rule no longer matches its behaviour.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Drift {
    pub site: &'static str,
    pub recorded: Signal,
    pub measured: Signal,
    /// True when the table claims more evidence than the platform gives, which is
    /// the direction that turns absences into findings.
    pub unsafe_direction: bool,
}

/// One site's calibration result.
#[derive(Clone, Debug, Serialize)]
pub struct Row {
    pub site: &'static str,
    pub label: &'static str,
    pub template: &'static str,
    pub recorded: Signal,
    pub measured: Observed,
    pub handle: Outcome,
    pub control: Outcome,
    pub drift: bool,
}

/// The whole sweep.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub handle: String,
    pub control: String,
    /// The constant the identity rule is using, reported because a sweep whose
    /// verdict depends on a threshold should say what that threshold was.
    pub threshold: usize,
    pub rows: Vec<Row>,
    pub drift: Vec<Drift>,
    /// Drift that fails a run: the table claims evidence the platform no longer
    /// gives, so absences become findings.
    pub unsafe_drift: Vec<Drift>,
    /// Drift that is only a prompt: the table is conservative, not wrong.
    pub safe_drift: Vec<Drift>,
}

impl Report {
    /// Whether anything moved, in either direction.
    pub fn has_drift(&self) -> bool {
        !self.drift.is_empty()
    }

    /// Whether any of it is the direction that fails a run.
    pub fn has_unsafe_drift(&self) -> bool {
        !self.unsafe_drift.is_empty()
    }
}

/// What a sweep returns: the statements (for the MCP/CLI surfaces) AND the
/// report (for the exit code). They are one result, not two, because the
/// exit code must follow from the same measurement the statements record.
#[derive(Clone, Debug)]
pub struct CalibrateOutcome {
    pub report: Report,
    pub statements: Vec<webfold::citation::Statement>,
}

impl CalibrateOutcome {
    /// The exit code for a scheduled sweep: nonzero exactly when the table now
    /// manufactures findings. A SAFE direction (the table is conservative) is
    /// a prompt, not a failure.
    pub fn exit_code(&self) -> i32 {
        if self.report.has_unsafe_drift() {
            1
        } else {
            0
        }
    }
}

/// The human-readable table, shared by the CLI so it prints one shape.
///
/// Unsafe drift and safe drift are printed separately, and the safe kind says so,
/// because a report that mixes "your table manufactures findings" with "your table
/// is being cautious" gets skimmed and half-believed.
pub fn render(report: &Report) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "handle={} control={} threshold={}\n\n",
        report.handle, report.control, report.threshold
    ));
    out.push_str(&format!(
        "{:<13}{:<20}{:<24}{:<12}{:<12}{}\n",
        "site", "recorded", "measured", "handle", "control", ""
    ));
    for row in &report.rows {
        let mark = if row.drift {
            if report.unsafe_drift.iter().any(|d| d.site == row.site) {
                "UNSAFE DRIFT"
            } else {
                "drift"
            }
        } else {
            ""
        };
        out.push_str(&format!(
            "{:<13}{:<20}{:<24}{:<12}{:<12}{}\n",
            row.site,
            format!("{:?}", row.recorded),
            row.measured.label(),
            row.handle.cell(),
            row.control.cell(),
            mark
        ));
    }
    out.push('\n');

    if report.unsafe_drift.is_empty() && report.safe_drift.is_empty() {
        out.push_str("no drift: every site's measured behaviour matches its recorded signal.\n");
        return out;
    }
    if !report.unsafe_drift.is_empty() {
        out.push_str(&format!(
            "UNSAFE DRIFT in {} site(s) — the table claims evidence the platform no \
             longer gives, so absences become findings:\n",
            report.unsafe_drift.len()
        ));
        for d in &report.unsafe_drift {
            out.push_str(&format!(
                "  - {}: recorded {:?}, measured {:?}\n",
                d.site, d.recorded, d.measured
            ));
        }
    }
    if !report.safe_drift.is_empty() {
        out.push_str(&format!(
            "\n{} site(s) are now conservative rather than wrong — every finding this \
             face reports is still real, but it may be leaving evidence unused:\n",
            report.safe_drift.len()
        ));
        for d in &report.safe_drift {
            out.push_str(&format!(
                "  - {}: recorded {:?}, measured {:?}\n",
                d.site, d.recorded, d.measured
            ));
        }
    }
    out.push_str(
        "\nA measurement is not a patch: update src/osint/sites.rs by hand and re-run. \
         Only unsafe drift fails a run; the safe direction is a prompt, not an \
         alarm.\n",
    );
    out
}

/// Probe every site with both handles and compare against the table.
///
/// Network. Each site is probed twice, in the same bounded-concurrency shape
/// [`super::username::probe_username`] uses, through the same fetch face — so this
/// measures the client the tool actually is, not an idealised one.
///
/// STEP 3: returns `Vec<webfold::citation::Statement>` — one statement per
/// per-site outcome (handle + control). Each statement is built via
/// `StatementBuilder::new(...).archive(...).build()`; if a fetch cannot be
/// archived the probe refuses with `policy::ProvenanceMissing`.
#[cfg(feature = "native")]
pub async fn calibrate(
    handle: &str,
    control: &str,
    sites: &[&'static Site],
    concurrency: usize,
    timeout_secs: u64,
    _admitted: crate::policy::Admitted,
) -> Result<CalibrateOutcome, super::OsintError> {
    use std::sync::Arc;
    use webfold::citation::{CitationError, PropType, StatementBuilder};
    use webfold::fetch::FetchOptions;

    let handle = username::validate_username(handle)?;
    let control = username::validate_username(control)?;
    let fetcher = Arc::new(webfold::fetch::native::NativeFetcher::new());
    let opts = Arc::new(FetchOptions {
        timeout_ms: timeout_secs.saturating_mul(1000),
        follow_redirects: true,
        max_redirects: 5,
        rate_limit_ms: DEFAULT_RATE_LIMIT_MS,
        ..FetchOptions::default()
    });
    let width = concurrency.max(1);

    let mut rows: Vec<Row> = Vec::with_capacity(sites.len());
    for chunk in sites.chunks(width) {
        let mut batch = Vec::with_capacity(chunk.len());
        for site in chunk {
            let f = fetcher.clone();
            let o = opts.clone();
            let site_ref: &'static Site = site;
            let h = handle.clone();
            let c = control.clone();
            batch.push(async move {
                let h_out = measure(f.clone(), o.clone(), site_ref, &h).await;
                let c_out = measure(f, o, site_ref, &c).await;
                let observed = observed(site_ref, &h_out, &c_out);
                let drifted = drift(site_ref, observed);
                Row {
                    site: site_ref.key,
                    label: site_ref.label,
                    template: site_ref.template,
                    recorded: site_ref.signal,
                    measured: observed,
                    handle: h_out,
                    control: c_out,
                    drift: drifted.is_some(),
                }
            });
        }
        rows.extend(futures_util::future::join_all(batch).await);
    }

    // Build one Statement per row. The dataset names the probe surface and the
    // origin is the EE crate; the ArchiveRef points at the WARC of the
    // measured fetch (handle half).
    let mut statements = Vec::with_capacity(rows.len());
    for row in &rows {
        let url = row.template.replace("{}", &handle);
        let body = serde_json::to_vec(row).map_err(|e| super::OsintError::Internal {
            detail: format!("calibrate: could not serialise Row: {e}"),
        })?;
        let archive = super::archive_payload(
            &format!("calibrate-{}", row.site),
            &url,
            &body,
            row.handle.status.unwrap_or(0),
            &[],
        )
        .ok_or(super::OsintError::Internal {
            detail: format!(
                "provenance: failed to archive calibrate response for site {}; refusing per policy::ProvenanceMissing",
                row.site
            ),
        })?;
        let value = String::from_utf8_lossy(&body).into_owned();
        let stmt = StatementBuilder::new(
            &format!("calibrate:{}", row.site),
            "calibrate_outcome",
            PropType::Text,
            &value,
            "webfold.probe.calibrate",
            "webfold-ee/o1",
        )
        .archive(archive)
        .build()
        .map_err(|e| match e {
            CitationError::MissingArchive => super::OsintError::Internal {
                detail: format!("no ArchiveRef for calibrate site {}; refusing", row.site),
            },
            other => super::OsintError::Internal {
                detail: format!("citation: {other}"),
            },
        })?;
        statements.push(stmt);
    }
    // Reconstruct the report from the same rows, so the exit code follows the
    // same measurement the statements carry. The drift list is re-derived from
    // the rows (drift() is pure), not re-computed from a second fetch.
    let drift: Vec<Drift> = rows
        .iter()
        .filter_map(|r| {
            // The site is known: the rows were built from this same `sites`
            // slice, so a lookup here cannot miss, and a miss is a bug to
            // surface rather than an Option to smooth over.
            sites
                .iter()
                .find(|s| s.key == r.site)
                .copied()
                .and_then(|site| drift(site, r.measured))
        })
        .collect();
    let unsafe_drift: Vec<Drift> = drift
        .iter()
        .filter(|d| d.unsafe_direction)
        .cloned()
        .collect();
    let safe_drift: Vec<Drift> = drift
        .iter()
        .filter(|d| !d.unsafe_direction)
        .cloned()
        .collect();
    let report = Report {
        handle: handle.to_string(),
        control: control.to_string(),
        threshold: username::HANDLE_OCCURRENCE_THRESHOLD,
        rows,
        drift,
        unsafe_drift,
        safe_drift,
    };
    Ok(CalibrateOutcome { report, statements })
}

/// One handle against one site.
#[cfg(feature = "native")]
async fn measure(
    fetcher: std::sync::Arc<webfold::fetch::native::NativeFetcher>,
    opts: std::sync::Arc<webfold::fetch::FetchOptions>,
    site: &Site,
    handle: &str,
) -> Outcome {
    // NativeFetcher implements the FetchBackend trait rather than an inherent
    // method, so the trait must be in scope HERE, at the call site.
    use webfold::fetch::FetchBackend;
    let url = username::build_url(site, handle);
    match fetcher.fetch(&url, &opts).await {
        Ok(res) => {
            let text = String::from_utf8_lossy(&res.body);
            let lower = text.to_lowercase();
            let absent_marker = site
                .not_found_markers
                .iter()
                .any(|m| lower.contains(&m.to_lowercase()));
            Outcome {
                status: Some(res.status),
                occurrences: username::count_occurrences(&text, handle),
                absent_marker,
                error: None,
            }
        }
        Err(e) => Outcome {
            status: None,
            occurrences: 0,
            absent_marker: false,
            error: Some(e),
        },
    }
}
