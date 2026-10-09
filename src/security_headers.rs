//! Security-header analysis — one of web-check's (34.9k★) check categories webfold didn't
//! have (see `docs/SWOT-BROWSERSKILL-WEBCHECK-BROWSERPANE.md` in webfold-bench). Pure header
//! inspection, zero new network calls — the headers are already on the `FetchResponse` every
//! [`crate::jobs::run_job`] fetch produces, so this composes onto the existing "one fetch, N
//! checks" shape rather than adding a second round-trip.
//!
//! Deliberately scoped to presence/value-shape checks against well-known header names, not a
//! CSP-directive-syntax validator or an exhaustive OWASP secure-headers scorer — that's a real,
//! much larger project (parsing `Content-Security-Policy`'s own grammar) this doesn't attempt.

/// One security header's observed state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderFinding {
    pub name: &'static str,
    pub present: bool,
    /// The raw value, if present — callers that want deeper analysis (e.g. does the CSP
    /// actually restrict `unsafe-inline`) read this themselves; this module doesn't parse it.
    pub value: Option<String>,
    /// Why this header matters, for a report that needs to explain itself without another
    /// lookup table on the caller's side.
    pub note: &'static str,
}

#[derive(Debug, Clone)]
pub struct SecurityHeadersReport {
    pub findings: Vec<HeaderFinding>,
    /// Count of `findings` that are present — a quick "N of M" for a summary line, not a
    /// weighted security score (weighting these meaningfully needs threat-modeling per site,
    /// not a fixed formula).
    pub present_count: usize,
}

/// (header name, note) — checked case-insensitively against the response's own header names.
const CHECKED_HEADERS: &[(&str, &str)] = &[
    (
        "strict-transport-security",
        "Forces HTTPS on future visits; absence allows protocol-downgrade attacks",
    ),
    (
        "content-security-policy",
        "Restricts which script/style/resource origins the page may load from",
    ),
    (
        "x-frame-options",
        "Prevents the page being framed by another origin (clickjacking)",
    ),
    (
        "x-content-type-options",
        "Blocks MIME-sniffing that can turn a data upload into executable script",
    ),
    (
        "referrer-policy",
        "Controls how much of this page's URL leaks to sites it links to",
    ),
    (
        "permissions-policy",
        "Restricts which browser features (camera, geolocation, etc.) the page may use",
    ),
    (
        "cross-origin-opener-policy",
        "Isolates this page's browsing context from cross-origin popups/openers",
    ),
    (
        "cross-origin-resource-policy",
        "Controls whether other origins may load this response as a sub-resource",
    ),
];

/// Analyze `headers` (as returned on [`crate::fetch::FetchResponse`]) for the presence of
/// well-known security-relevant response headers.
pub fn analyze(headers: &[(String, String)]) -> SecurityHeadersReport {
    let mut findings = Vec::with_capacity(CHECKED_HEADERS.len());
    let mut present_count = 0;
    for &(name, note) in CHECKED_HEADERS {
        let found = headers.iter().find(|(h, _)| h.eq_ignore_ascii_case(name));
        let present = found.is_some();
        if present {
            present_count += 1;
        }
        findings.push(HeaderFinding {
            name,
            present,
            value: found.map(|(_, v)| v.clone()),
            note,
        });
    }
    SecurityHeadersReport {
        findings,
        present_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_present_and_missing_headers_case_insensitively() {
        let headers = vec![
            (
                "Strict-Transport-Security".to_string(),
                "max-age=31536000".to_string(),
            ),
            ("x-frame-options".to_string(), "DENY".to_string()),
        ];
        let report = analyze(&headers);
        assert_eq!(report.present_count, 2);

        let hsts = report
            .findings
            .iter()
            .find(|f| f.name == "strict-transport-security")
            .unwrap();
        assert!(hsts.present);
        assert_eq!(hsts.value.as_deref(), Some("max-age=31536000"));

        let csp = report
            .findings
            .iter()
            .find(|f| f.name == "content-security-policy")
            .unwrap();
        assert!(!csp.present);
        assert_eq!(csp.value, None);
    }

    #[test]
    fn empty_headers_reports_all_missing() {
        let report = analyze(&[]);
        assert_eq!(report.present_count, 0);
        assert_eq!(report.findings.len(), CHECKED_HEADERS.len());
        assert!(report.findings.iter().all(|f| !f.present));
    }
}
