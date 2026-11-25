//! `llms-txt` and `ard-schema`, after `core/audits/agentic/llms-txt.js` and `ard-schema.js`.
//!
//! `llms-txt` reads `Artifacts::llms_txt`, a fetched text file. `ard-schema` reads
//! `Artifacts::agent_resource_discovery`.

use crate::lighthouse::artifacts::facts;
use serde_json::Value;

use super::ard_manifest::{validate, Severity};
use crate::lighthouse::audits::best_practices::common::{
    base, error, fact_gap, js_len, not_applicable, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// A text file below this many UTF-16 units is too short to be useful (`content.length < 50`).
const LLMS_MIN_LENGTH: usize = 50;

pub fn llms_txt(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "llms-txt",
        ScoreDisplayMode::Binary,
        "llms.txt follows recommendations",
        "The llms.txt file is a Markdown document with a top-level heading and at least one link, so language models can find the site's key pages.",
    );
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::LLMS_BODY]) {
        return error(out, reason);
    }
    let file = &cx.artifacts.llms_txt;
    if file.status == 0 && file.error.is_none() {
        return error(out, "llms.txt was not requested".to_string());
    }
    if let Some(err) = &file.error {
        out.display_value = Some(format!("Fetch of llms.txt failed: {err}"));
        return scored(out, 0.0);
    }
    if file.status >= 500 || file.status == 429 {
        out.display_value = Some(format!("Failed with HTTP status {}", file.status));
        return scored(out, 0.0);
    }
    if file.status >= 400 {
        return not_applicable(out);
    }
    let Some(content) = file.content.as_deref() else {
        out.display_value = Some("Fetch of llms.txt failed".to_string());
        return scored(out, 0.0);
    };
    let mut messages = Vec::new();
    if !has_h1(content) {
        messages.push("File is missing a required H1 header (e.g., \"# Title\").");
    }
    if !has_link(content) {
        messages.push("File does not appear to contain any links.");
    }
    if js_len(content) < LLMS_MIN_LENGTH {
        messages.push("File is suspiciously short.");
    }
    if !messages.is_empty() {
        let items: Vec<Value> = messages
            .iter()
            .map(|m| serde_json::json!({"message": m}))
            .collect();
        out.details = Some(table(&[("message", "text", "Error")], items));
    }
    scored(out, if messages.is_empty() { 1.0 } else { 0.0 })
}

/// `/^\s*#\s+.+/m`: a `#` that starts its line (after whitespace, possibly across lines), then
/// whitespace, then at least one character that is not a line break.
fn has_h1(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    for (i, &c) in chars.iter().enumerate() {
        if c != '#' || !starts_line(&chars, i) {
            continue;
        }
        let rest = &chars[i + 1..];
        let ws_run = rest.iter().take_while(|c| c.is_whitespace()).count();
        if ws_run >= 1 && (1..=ws_run).any(|k| rest.get(k).is_some_and(|c| *c != '\n')) {
            return true;
        }
    }
    false
}

/// True when only whitespace lies between the start of a line and `index`.
fn starts_line(chars: &[char], index: usize) -> bool {
    let mut j = index;
    while j > 0 {
        j -= 1;
        if chars[j] == '\n' {
            return true;
        }
        if !chars[j].is_whitespace() {
            return false;
        }
    }
    true
}

/// `/\[.+\]\(.+\)/`: a Markdown link on one line, `[text](target)` with text and target non-empty.
fn has_link(text: &str) -> bool {
    text.split('\n').any(|line| {
        let chars: Vec<char> = line.chars().collect();
        (0..chars.len()).filter(|&i| chars[i] == '[').any(|open| {
            (open + 2..chars.len())
                .filter(|&close| chars[close] == ']')
                .any(|close| {
                    chars.get(close + 1) == Some(&'(')
                        && chars.iter().skip(close + 3).any(|&e| e == ')')
                })
        })
    })
}

/// The discovery signals an explicit pointer to an ARD manifest, read from the artifacts: an
/// `Agentmap:` line in robots.txt, a `rel="ard"` or `rel="ai-catalog"` link in the head or body,
/// or the same relation in a `Link` response header.
fn has_explicit_signal(cx: &AuditCx<'_>) -> bool {
    let agentmap = cx
        .artifacts
        .robots_txt
        .content
        .as_deref()
        .is_some_and(|text| {
            text.lines().any(|line| {
                line.trim_start()
                    .get(..9)
                    .is_some_and(|head| head.eq_ignore_ascii_case("agentmap:"))
            })
        });
    let linked = cx.artifacts.link_elements.iter().any(|link| {
        link.rel
            .split_ascii_whitespace()
            .any(|r| r.eq_ignore_ascii_case("ard") || r.eq_ignore_ascii_case("ai-catalog"))
    });
    agentmap || linked
}

/// `ard-schema`: the ARD manifest is found and validated with the ARD rules.
pub fn ard_schema(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "ard-schema",
        ScoreDisplayMode::Numeric,
        "ARD manifest is valid",
        "An Agentic Resource Discovery manifest, served at the well-known path or linked from the page, lists the site's agent resources in valid form.",
    );
    let Some(ard) = cx.artifacts.agent_resource_discovery.as_ref() else {
        return error(
            out,
            "not gathered: the agent resource discovery document is absent".to_string(),
        );
    };
    if let Some(reason) = fact_gap(cx.artifacts, &[facts::AGENT_DISCOVERY]) {
        return error(out, reason);
    }
    if ard.status == 0 && ard.error.is_none() && ard.content.is_none() {
        return error(
            out,
            "the agent resource discovery document was not requested".to_string(),
        );
    }
    let signal = has_explicit_signal(cx);
    if !signal && (400..500).contains(&ard.status) {
        return not_applicable(out);
    }
    let mut rows: Vec<Value> = Vec::new();
    if let Some(err) = &ard.error {
        rows.push(issue_row(
            &ard.url,
            &format!("Could not be loaded: {err}"),
            "Error",
        ));
    } else if ard.status == 0 || ard.status >= 400 || ard.content.is_none() {
        rows.push(issue_row(
            &ard.url,
            &format!("Could not be loaded (HTTP status {}).", ard.status),
            "Error",
        ));
    }
    if rows.is_empty() {
        if let Some(content) = ard.content.as_deref() {
            for issue in validate(content) {
                let severity = match issue.severity {
                    Severity::Error => "Error",
                    Severity::Warning => "Low",
                };
                rows.push(issue_row(&issue.element, &issue.message, severity));
            }
        }
        if ard.url.ends_with("/.well-known/ai-catalog.json") {
            rows.push(issue_row(
                &ard.url,
                "Found only at the legacy ai-catalog location, which ARD consumers are not required to check.",
                "Low",
            ));
        }
    }
    let has_error = rows.iter().any(|r| r["severity"] == "Error");
    let score = if rows.is_empty() {
        1.0
    } else if has_error {
        0.0
    } else {
        0.9
    };
    if !rows.is_empty() {
        out.details = Some(table(
            &[
                ("element", "text", "Element"),
                ("issue", "text", "Issue"),
                ("severity", "text", "Severity"),
            ],
            rows,
        ));
    }
    scored(out, score)
}

/// One row of the ARD details table.
fn issue_row(element: &str, issue: &str, severity: &str) -> Value {
    serde_json::json!({"element": element, "issue": issue, "severity": severity})
}
