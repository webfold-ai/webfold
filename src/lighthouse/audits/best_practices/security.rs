//! Transport and header security audits: `is-on-https`, `redirects-http`, `has-hsts`,
//! `origin-isolation`, `clickjacking-mitigation` and `trusted-types-xss`.
//!
//! The three header audits that are informative in Lighthouse return not-applicable when nothing
//! needs reporting, as the source does: their result is a table of what to fix, and an empty table
//! means there is nothing to show.

use serde_json::{json, Value};
use url::Url;

use crate::lighthouse::audits::best_practices::common::{
    base, error, header_values, list_gap, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

use super::csp::{raw_policies, Policy, Severity};

/// `max-age` below one year (in seconds) is a violation.
const HSTS_MIN_MAX_AGE: i64 = 31_536_000;

/// Whether a host is localhost (`isLikeLocalhost` in the source).
pub(super) fn is_like_localhost(host: &str) -> bool {
    host == "localhost" || host.ends_with(".localhost") || host == "127.0.0.1" || host == "[::1]"
}

/// A data: URL shortened for display, as `elideDataURI` does.
pub(super) fn elide(url: &str) -> String {
    if url.starts_with("data:") && url.chars().count() > 100 {
        let head: String = url.chars().take(100).collect();
        format!("{head}...")
    } else {
        url.to_string()
    }
}

pub fn is_on_https(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "is-on-https",
        ScoreDisplayMode::Binary,
        "Page uses HTTPS",
        "Every request the page makes goes over a secure connection, so content cannot be read or changed in transit.",
    );
    let requests = &cx.artifacts.network_requests;
    if let Some(reason) = list_gap(cx.artifacts, requests, "network") {
        return error(out, reason);
    }
    // (url, resolution) per insecure URL, in first-seen order.
    let mut items: Vec<(String, String)> = Vec::new();
    for request in requests {
        let secure = request.is_secure || url_host_is_localhost(&request.url);
        if !secure && !items.iter().any(|(u, _)| *u == request.url) {
            items.push((request.url.clone(), "Allowed".to_string()));
        }
    }
    for issue in &cx.artifacts.inspector_issues.mixed_content {
        let Some(url) = issue.url.as_deref() else {
            continue;
        };
        let resolution = mixed_content_resolution(&issue.kind);
        match items.iter_mut().find(|(u, _)| u == url) {
            Some(item) => item.1 = resolution,
            None => items.push((url.to_string(), resolution)),
        }
    }
    if !items.is_empty() {
        let count = items.len();
        out.display_value = Some(if count == 1 {
            "1 insecure request found".to_string()
        } else {
            format!("{count} insecure requests found")
        });
    }
    let rows: Vec<Value> = items
        .iter()
        .map(|(url, resolution)| json!({"url": elide(url), "resolution": resolution}))
        .collect();
    out.details = Some(table(
        &[
            ("url", "url", "Insecure URL"),
            ("resolution", "text", "Request resolution"),
        ],
        rows,
    ));
    scored(out, if items.is_empty() { 1.0 } else { 0.0 })
}

/// The label for a mixed-content resolution the browser reported.
fn mixed_content_resolution(kind: &str) -> String {
    match kind {
        "MixedContentAutomaticallyUpgraded" => "Automatically upgraded to HTTPS".to_string(),
        "MixedContentBlocked" => "Blocked".to_string(),
        "MixedContentWarning" => "Allowed with warning".to_string(),
        other => other.to_string(),
    }
}

/// Whether the host of an absolute URL is localhost. A URL that does not parse is not localhost.
fn url_host_is_localhost(raw: &str) -> bool {
    Url::parse(raw)
        .ok()
        .and_then(|u| u.host_str().map(is_like_localhost))
        .unwrap_or(false)
}

pub fn redirects_http(cx: &AuditCx<'_>) -> AuditResult {
    let out = base(
        "redirects-http",
        ScoreDisplayMode::Binary,
        "HTTP redirects to HTTPS",
        "A request that starts on plain HTTP ends on HTTPS, so visitors who type the http address still reach a secure page.",
    );
    let requested_raw = cx.artifacts.url.requested_url.as_str();
    if requested_raw.is_empty() {
        return error(out, "Missing requestedUrl".to_string());
    }
    let (Ok(requested), Ok(final_url)) = (
        Url::parse(requested_raw),
        Url::parse(&cx.artifacts.url.final_displayed_url),
    ) else {
        return error(out, "the requested or final URL does not parse".to_string());
    };
    let started_insecure = requested.scheme() == "http";
    let localhost = final_url.host_str().is_some_and(is_like_localhost);
    if !started_insecure || localhost {
        return not_applicable(out);
    }
    scored(
        out,
        if final_url.scheme() == "https" {
            1.0
        } else {
            0.0
        },
    )
}

/// One finding of an informative header audit: a directive (or none), with a severity.
struct HeaderFinding {
    directive: Option<String>,
    severity: Severity,
}

/// The table of an informative header audit: one row per finding.
fn finding_table(findings: &[HeaderFinding]) -> Value {
    let items: Vec<Value> = findings
        .iter()
        .map(|f| {
            json!({
                "directive": f.directive.clone().unwrap_or_default(),
                "severity": f.severity.label(),
            })
        })
        .collect();
    table(
        &[
            ("directive", "code", "Directive"),
            ("severity", "text", "Severity"),
        ],
        items,
    )
}

/// `has-hsts`, after `core/audits/has-hsts.js`. Informative.
pub fn has_hsts(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "has-hsts",
        ScoreDisplayMode::Informative,
        "Strict-Transport-Security is set",
        "The page tells browsers to use HTTPS for this site for a long period, with a max-age of at least a year.",
    );
    let raw: Vec<String> = header_values(
        &cx.artifacts.main_document_headers,
        "strict-transport-security",
    )
    .into_iter()
    .flat_map(|v| v.split(';').map(str::to_string).collect::<Vec<_>>())
    .map(|v| {
        v.to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    })
    .collect();
    if raw.is_empty() {
        out.details = Some(finding_table(&[HeaderFinding {
            directive: None,
            severity: Severity::High,
        }]));
        return scored(out, 0.0);
    }
    let joined = raw.join(",");
    let mut violations: Vec<HeaderFinding> = Vec::new();
    let mut warnings: Vec<HeaderFinding> = Vec::new();
    let mut syntax: Vec<HeaderFinding> = Vec::new();
    if !joined.contains("max-age") {
        violations.push(HeaderFinding {
            directive: Some("max-age".to_string()),
            severity: Severity::High,
        });
    }
    if !joined.contains("includesubdomains") {
        warnings.push(HeaderFinding {
            directive: Some("includeSubDomains".to_string()),
            severity: Severity::Medium,
        });
    }
    if !joined.contains("preload") {
        warnings.push(HeaderFinding {
            directive: Some("preload".to_string()),
            severity: Severity::Medium,
        });
    }
    for directive in &raw {
        if directive.contains("max-age")
            && max_age_value(directive).is_some_and(|v| v < HSTS_MIN_MAX_AGE)
        {
            violations.push(HeaderFinding {
                directive: Some("max-age".to_string()),
                severity: Severity::High,
            });
        }
        let allowed = ["max-age", "includesubdomains", "preload"].contains(&directive.as_str());
        if !allowed && !directive.contains("max-age") {
            syntax.push(HeaderFinding {
                directive: Some(directive.clone()),
                severity: Severity::Syntax,
            });
        }
    }
    let fails = !violations.is_empty() || !syntax.is_empty();
    let findings: Vec<HeaderFinding> = violations
        .into_iter()
        .chain(warnings)
        .chain(syntax)
        .collect();
    if findings.is_empty() {
        return not_applicable(out);
    }
    out.details = Some(finding_table(&findings));
    scored(out, if fails { 0.0 } else { 1.0 })
}

/// The number after `=` in a `max-age` directive, read the way `parseInt` reads a leading integer.
fn max_age_value(directive: &str) -> Option<i64> {
    let value = directive.split('=').nth(1)?;
    let (sign, rest) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse::<i64>().ok().map(|n| sign * n)
}

/// `origin-isolation`, after `core/audits/origin-isolation.js`. Informative.
pub fn origin_isolation(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "origin-isolation",
        ScoreDisplayMode::Informative,
        "Cross-Origin-Opener-Policy isolates the page",
        "The page sets a Cross-Origin-Opener-Policy header with a value that isolates it from other windows.",
    );
    let policies: Vec<String> = header_values(
        &cx.artifacts.main_document_headers,
        "cross-origin-opener-policy",
    )
    .into_iter()
    .map(|v| {
        let token = v.split(';').next().unwrap_or("");
        token
            .to_lowercase()
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect()
    })
    .collect();
    let mut findings: Vec<HeaderFinding> = Vec::new();
    if policies.is_empty() {
        findings.push(HeaderFinding {
            directive: None,
            severity: Severity::High,
        });
    }
    const ALLOWED: &[&str] = &[
        "unsafe-none",
        "same-origin-allow-popups",
        "same-origin",
        "noopener-allow-popups",
    ];
    for policy in &policies {
        if !ALLOWED.contains(&policy.as_str()) {
            findings.push(HeaderFinding {
                directive: Some(policy.clone()),
                severity: Severity::Syntax,
            });
        }
    }
    if findings.is_empty() {
        return not_applicable(out);
    }
    out.details = Some(finding_table(&findings));
    scored(out, 0.0)
}

/// `clickjacking-mitigation`, after `core/audits/clickjacking-mitigation.js`. Informative: a page
/// with `frame-ancestors` or a DENY or SAMEORIGIN frame option passes, and is then not applicable.
pub fn clickjacking_mitigation(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "clickjacking-mitigation",
        ScoreDisplayMode::Informative,
        "Page is protected from framing",
        "The page limits which sites may frame it, with a frame-ancestors policy or an X-Frame-Options header.",
    );
    let headers = &cx.artifacts.main_document_headers;
    let csp_pieces: Vec<String> = header_values(headers, "content-security-policy")
        .into_iter()
        .flat_map(|v| v.split(',').map(str::to_string).collect::<Vec<_>>())
        .filter(|s| !s.trim().is_empty())
        .collect();
    if csp_pieces.iter().any(|s| s.contains("frame-ancestors")) {
        return not_applicable(out);
    }
    let frame_options: Vec<String> = header_values(headers, "x-frame-options")
        .into_iter()
        .map(|v| {
            v.to_lowercase()
                .chars()
                .filter(|c| !c.is_whitespace())
                .collect()
        })
        .collect();
    if frame_options
        .iter()
        .any(|v| v == "deny" || v == "sameorigin")
    {
        return not_applicable(out);
    }
    out.details = Some(finding_table(&[HeaderFinding {
        directive: None,
        severity: Severity::High,
    }]));
    scored(out, 0.0)
}

/// `trusted-types-xss`, after `core/audits/trusted-types-xss.js`. Informative: a policy that
/// requires Trusted Types for scripts passes and is then not applicable.
pub fn trusted_types_xss(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "trusted-types-xss",
        ScoreDisplayMode::Informative,
        "Trusted Types guard DOM XSS sinks",
        "The page's Content Security Policy requires Trusted Types for scripts, which controls the data passed to DOM XSS sinks.",
    );
    let (headers, metas) = raw_policies(cx.artifacts);
    let requires = headers
        .iter()
        .chain(metas.iter())
        .map(|raw| Policy::parse(raw))
        .any(|p| {
            p.values("require-trusted-types-for")
                .is_some_and(|values| values.iter().any(|v| v == "'script'"))
        });
    if requires {
        return not_applicable(out);
    }
    out.details = Some(finding_table(&[HeaderFinding {
        directive: None,
        severity: Severity::High,
    }]));
    scored(out, 0.0)
}
