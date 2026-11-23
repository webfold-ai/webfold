//! Console, issue and script audits: `errors-in-console`, `deprecations`, `inspector-issues`,
//! `third-party-cookies`, `valid-source-maps`, `js-libraries`, `geolocation-on-start`,
//! `notification-on-start`.

use std::collections::HashSet;

use serde_json::{json, Value};
use url::Url;

use crate::lighthouse::artifacts::{IssueEntry, SourceMap};
use crate::lighthouse::audits::best_practices::common::{
    base, error, list_gap, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Errors beyond this count are not listed (`MAX_CONSOLE_ERRORS`).
const MAX_CONSOLE_ERRORS: usize = 1000;
/// Console messages containing this text are ignored: the browser blocked them for the client.
const IGNORED_CONSOLE_PATTERN: &str = "ERR_BLOCKED_BY_CLIENT.Inspector";
/// A first-party script at or above this size must have a source map (`LARGE_JS_BYTE_THRESHOLD`).
const LARGE_JS_BYTES: u64 = 500 * 1024;

/// `errors-in-console`: the error-level console messages, shown with their source.
pub fn errors_in_console(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "errors-in-console",
        ScoreDisplayMode::Binary,
        "No browser errors in the console",
        "The page's scripts and resources logged no errors to the console while it loaded.",
    );
    let messages = &cx.artifacts.console_messages;
    if let Some(reason) = list_gap(cx.artifacts, messages, "console") {
        return error(out, reason);
    }
    let mut rows: Vec<(String, Value)> = messages
        .iter()
        .filter(|m| m.level == "error")
        .take(MAX_CONSOLE_ERRORS)
        .filter(|m| !m.text.contains(IGNORED_CONSOLE_PATTERN))
        .map(|m| {
            let location = json!({
                "type": "source-location",
                "url": m.url.clone().unwrap_or_default(),
                "line": m.line.unwrap_or(0),
                "column": 0,
            });
            (
                m.text.clone(),
                json!({"sourceLocation": location, "description": m.text}),
            )
        })
        .collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let count = rows.len();
    out.details = Some(table(
        &[
            ("sourceLocation", "source-location", "Source"),
            ("description", "code", "Description"),
        ],
        rows.into_iter().map(|(_, v)| v).collect(),
    ));
    scored(out, if count == 0 { 1.0 } else { 0.0 })
}

/// `deprecations`: deprecated APIs the page used, with where they were used.
pub fn deprecations(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "deprecations",
        ScoreDisplayMode::Binary,
        "No deprecated APIs in use",
        "The page does not use web APIs that browsers have deprecated or are removing.",
    );
    let issues = &cx.artifacts.inspector_issues.deprecation;
    if let Some(reason) = list_gap(cx.artifacts, issues, "InspectorIssues") {
        return error(out, reason);
    }
    let rows: Vec<Value> = issues
        .iter()
        .map(|issue| {
            let value = if issue.detail.is_empty() { issue.kind.clone() } else { issue.detail.clone() };
            json!({
                "value": value,
                "source": {"type": "source-location", "url": issue.url.clone().unwrap_or_default(), "urlProvider": "network"},
            })
        })
        .collect();
    if !issues.is_empty() {
        let count = issues.len();
        out.display_value = Some(if count == 1 {
            "1 warning found".to_string()
        } else {
            format!("{count} warnings found")
        });
    }
    out.details = Some(table(
        &[
            ("value", "text", "Deprecation or warning"),
            ("source", "source-location", "Source"),
        ],
        rows,
    ));
    scored(out, if issues.is_empty() { 1.0 } else { 0.0 })
}

/// `inspector-issues`: the browser's issue categories with the URLs each one names.
pub fn inspector_issues(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "inspector-issues",
        ScoreDisplayMode::Binary,
        "No browser-reported issues",
        "The browser reported no mixed content, cookie, cross-origin, content security or heavy ad issues for the page.",
    );
    // The page was not gathered at all: an error. A missing sub-category (a kind the gather does not run) is a warning
    // naming it, and the kinds that were gathered are still judged.
    let gaps: Vec<&String> = cx
        .artifacts
        .gaps
        .iter()
        .filter(|g| g.to_ascii_lowercase().contains("inspectorissues"))
        .collect();
    if let Some(e) = &cx.artifacts.error {
        return error(out, format!("artifacts were not gathered: {e}"));
    }
    if let Some(whole) = gaps
        .iter()
        .find(|g| g.to_ascii_lowercase().contains("not gathered"))
    {
        return error(out, format!("not gathered: {whole}"));
    }
    for gap in &gaps {
        let what = gap
            .split_once(':')
            .map_or(gap.as_str(), |(_, rest)| rest.trim());
        out.warnings
            .push(format!("Not evaluated, not gathered: {what}"));
    }
    let issues = &cx.artifacts.inspector_issues;
    let mut rows: Vec<Value> = Vec::new();
    let categories: [(&str, &Vec<IssueEntry>); 4] = [
        ("Mixed content", &issues.mixed_content),
        ("Cookie", &issues.cookie),
        (
            "Blocked by cross-origin policy",
            &issues.blocked_by_response,
        ),
        ("Content security policy", &issues.content_security_policy),
    ];
    for (label, entries) in categories {
        if entries.is_empty() {
            continue;
        }
        rows.push(issue_row(label, entries));
    }
    if !issues.heavy_ad.is_empty() {
        rows.push(json!({"issueType": "Heavy resource usage by ads"}));
    }
    let failing = !rows.is_empty();
    out.details = Some(table(&[("issueType", "text", "Issue type")], rows));
    scored(out, if failing { 0.0 } else { 1.0 })
}

/// One category row with its distinct URLs as sub-items.
fn issue_row(label: &str, entries: &[IssueEntry]) -> Value {
    let mut urls: Vec<&str> = Vec::new();
    for entry in entries {
        if let Some(url) = entry.url.as_deref() {
            if !urls.contains(&url) {
                urls.push(url);
            }
        }
    }
    let items: Vec<Value> = urls.iter().map(|u| json!({"url": u})).collect();
    json!({"issueType": label, "subItems": {"type": "subitems", "items": items}})
}

/// `third-party-cookies`: cookies the browser flagged for the third-party cookie phase-out.
pub fn third_party_cookies(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "third-party-cookies",
        ScoreDisplayMode::Binary,
        "No third-party cookies flagged",
        "No cookie set by a third party is flagged for the third-party cookie phase-out.",
    );
    let cookies = &cx.artifacts.inspector_issues.third_party_cookies;
    if let Some(reason) = list_gap(cx.artifacts, cookies, "InspectorIssues") {
        return error(out, reason);
    }
    let mut seen: HashSet<(String, String)> = HashSet::new();
    let mut rows: Vec<Value> = Vec::new();
    for cookie in cookies {
        let name = if cookie.detail.is_empty() {
            cookie.kind.clone()
        } else {
            cookie.detail.clone()
        };
        let url = cookie.url.clone().unwrap_or_default();
        if seen.insert((name.clone(), url.clone())) {
            rows.push(json!({"name": name, "url": url}));
        }
    }
    if !rows.is_empty() {
        let count = rows.len();
        out.display_value = Some(if count == 1 {
            "1 cookie found".to_string()
        } else {
            format!("{count} cookies found")
        });
    }
    let failing = !rows.is_empty();
    out.details = Some(table(
        &[("name", "text", "Name"), ("url", "url", "URL")],
        rows,
    ));
    scored(out, if failing { 0.0 } else { 1.0 })
}

/// `valid-source-maps`: large first-party scripts need a usable source map. Other problems are
/// listed but do not fail the audit.
pub fn valid_source_maps(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "valid-source-maps",
        ScoreDisplayMode::Binary,
        "Large first-party scripts have source maps",
        "Large first-party scripts ship a source map, so their errors can be traced back to the original code.",
    );
    let scripts = &cx.artifacts.scripts;
    if let Some(reason) = list_gap(cx.artifacts, scripts, "Scripts") {
        return error(out, reason);
    }
    let maps = &cx.artifacts.source_maps;
    if let Some(reason) = list_gap(cx.artifacts, maps, "SourceMaps") {
        return error(out, reason);
    }
    struct Row {
        script_url: String,
        map_url: Option<String>,
        errors: Vec<String>,
        missing_large: bool,
    }
    let mut rows: Vec<Row> = Vec::new();
    for script in scripts {
        let map: Option<&SourceMap> = maps.iter().find(|m| m.script_url == script.url);
        let mut errors = Vec::new();
        let mut missing_large = false;
        let large_first_party =
            is_large_first_party(cx, script.url.as_str(), script.inline, script.resource_size);
        if large_first_party && !map.is_some_and(|m| m.valid) {
            missing_large = true;
            errors.push("Large JavaScript file is missing a source map".to_string());
        }
        if let Some(m) = map {
            if !m.valid {
                errors.push(
                    m.error
                        .clone()
                        .unwrap_or_else(|| "The source map could not be used".to_string()),
                );
            } else if m.missing_sources_content > 0 {
                errors.push(format!(
                    "Warning: missing {} item(s) in .sourcesContent",
                    m.missing_sources_content
                ));
            }
        }
        if map.is_some() || !errors.is_empty() {
            rows.push(Row {
                script_url: script.url.clone(),
                map_url: map.and_then(|m| m.map_url.clone()),
                errors,
                missing_large,
            });
        }
    }
    // Scripts that fail the audit first, then those with messages, then by URL, descending.
    rows.sort_by(|a, b| {
        b.missing_large
            .cmp(&a.missing_large)
            .then(a.errors.is_empty().cmp(&b.errors.is_empty()))
            .then(b.script_url.cmp(&a.script_url))
    });
    let failing = rows.iter().any(|r| r.missing_large);
    let items: Vec<Value> = rows
        .iter()
        .map(|r| {
            json!({
                "scriptUrl": r.script_url,
                "sourceMapUrl": r.map_url,
                "subItems": {"type": "subitems", "items": r.errors.iter().map(|e| json!({"error": e})).collect::<Vec<_>>()},
            })
        })
        .collect();
    out.details = Some(table(
        &[
            ("scriptUrl", "url", "Script"),
            ("sourceMapUrl", "url", "Map URL"),
        ],
        items,
    ));
    scored(out, if failing { 0.0 } else { 1.0 })
}

/// Whether a script is a large first-party script with an http(s) URL. The network record must
/// mark its URL first-party, since the script list carries no classification.
fn is_large_first_party(cx: &AuditCx<'_>, url: &str, inline: bool, bytes: u64) -> bool {
    if inline || url.is_empty() || bytes < LARGE_JS_BYTES {
        return false;
    }
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    if !parsed.scheme().starts_with("http") {
        return false;
    }
    cx.artifacts
        .network_requests
        .iter()
        .any(|r| r.url == url && r.first_party)
}

/// `js-libraries`: the JavaScript libraries the page uses. Informative: not applicable when none.
pub fn js_libraries(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "js-libraries",
        ScoreDisplayMode::Informative,
        "JavaScript libraries detected",
        "Lists the JavaScript libraries and frameworks detected on the page, with their versions.",
    );
    let stacks = &cx.artifacts.stacks;
    if let Some(reason) = list_gap(cx.artifacts, stacks, "Stacks") {
        return error(out, reason);
    }
    // Stacks carry no detector name, so every detected stack is a JavaScript one here.
    let libraries: Vec<Value> = stacks
        .iter()
        .filter(|s| !s.id.ends_with("-fast"))
        .map(|s| json!({"name": s.name, "version": s.version.clone().unwrap_or_default(), "npm": s.npm}))
        .collect();
    if libraries.is_empty() {
        return not_applicable(out);
    }
    let debug_stacks: Vec<Value> = stacks
        .iter()
        .map(|s| json!({"id": s.id, "version": s.version}))
        .collect();
    let mut details = table(
        &[("name", "text", "Name"), ("version", "text", "Version")],
        libraries,
    );
    details["debugData"] = json!({"type": "debugdata", "stacks": debug_stacks});
    out.details = Some(details);
    scored(out, 1.0)
}

/// The on-load permission requests of the page that mention `needle`, from the rendered page's
/// facts. Each request is one line of text.
pub(super) fn on_load_requests<'a>(requests: &'a [String], needle: &str) -> Vec<&'a str> {
    requests
        .iter()
        .filter(|r| r.to_lowercase().contains(needle))
        .map(String::as_str)
        .collect()
}

/// Shared body of the permission-on-start audits. Fails when the page asked for `needle` while it
/// loaded, passes when the page was rendered and did not, and is an error only when the page was
/// not rendered (no script ran, so no request could be seen).
fn permission_on_start(cx: &AuditCx<'_>, out: AuditResult, needle: &str) -> AuditResult {
    if !cx.artifacts.rendered {
        return error(
            out,
            "the page was not rendered, so its permission requests on load are not known"
                .to_string(),
        );
    }
    let asked = on_load_requests(&cx.artifacts.permission_requests, needle);
    let rows: Vec<Value> = asked.iter().map(|r| json!({"request": r})).collect();
    let failing = !rows.is_empty();
    let mut out = out;
    out.details = Some(table(&[("request", "text", "Request")], rows));
    scored(out, if failing { 0.0 } else { 1.0 })
}

/// `geolocation-on-start`: the page asks for location before any user action.
pub fn geolocation_on_start(cx: &AuditCx<'_>) -> AuditResult {
    let out = base(
        "geolocation-on-start",
        ScoreDisplayMode::Binary,
        "Location is not requested on page load",
        "The page does not ask for the user's location as soon as it loads, before any user action.",
    );
    permission_on_start(cx, out, "geolocation")
}

/// `notification-on-start`: the page asks for notification permission before any user action.
pub fn notification_on_start(cx: &AuditCx<'_>) -> AuditResult {
    let out = base(
        "notification-on-start",
        ScoreDisplayMode::Binary,
        "Notifications are not requested on page load",
        "The page does not ask to show notifications as soon as it loads, before any user action.",
    );
    permission_on_start(cx, out, "notification")
}
