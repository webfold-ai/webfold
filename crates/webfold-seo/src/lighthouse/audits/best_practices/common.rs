//! Helpers shared by the three category groups (best practices, SEO, agentic browsing).
//!
//! Visible to every group under `audits` (see the `mod common` line in `best_practices.rs`). Each
//! helper encodes one rule of the audit contract: a fact that was not gathered is an error, never a
//! pass; a raw score goes through `normalize_audit_score` for its display mode.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::{Artifacts, Fact};
use crate::lighthouse::scoring::normalize_audit_score;
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// A result with the id, mode, title and description set and nothing else.
pub(in crate::lighthouse::audits) fn base(
    id: &'static str,
    mode: ScoreDisplayMode,
    title: &str,
    description: &str,
) -> AuditResult {
    let mut out = AuditResult::new(id, mode);
    out.title = title.to_string();
    out.description = description.to_string();
    out
}

/// The error result: no score, and the message says what was missing.
pub(in crate::lighthouse::audits) fn error(
    mut out: AuditResult,
    message: impl Into<String>,
) -> AuditResult {
    out.score_display_mode = ScoreDisplayMode::Error;
    out.score = None;
    out.error_message = Some(message.into());
    out
}

/// The not-applicable result: no score and no error.
pub(in crate::lighthouse::audits) fn not_applicable(mut out: AuditResult) -> AuditResult {
    out.score_display_mode = ScoreDisplayMode::NotApplicable;
    out.score = None;
    out
}

/// Sets the score from a raw value through the display mode's normalisation. A raw value the mode
/// does not accept is an error, as Lighthouse throws on it.
pub(in crate::lighthouse::audits) fn scored(mut out: AuditResult, raw: f64) -> AuditResult {
    match normalize_audit_score(raw, out.score_display_mode) {
        Ok(score) => {
            out.score = score;
            out
        }
        Err(e) => {
            let id = out.id;
            error(out, format!("{id}: {e}"))
        }
    }
}

/// The reason one of the facts an audit requires is missing: the whole gather failed, or a gap
/// names one of `needs`. `None` when every required fact was gathered. A gap for a fact the audit
/// does not read is not a reason to error.
pub(in crate::lighthouse::audits) fn fact_gap(
    artifacts: &Artifacts,
    needs: &[Fact],
) -> Option<String> {
    if let Some(e) = &artifacts.error {
        return Some(format!("artifacts were not gathered: {e}"));
    }
    // A partial gap leaves the fact usable: the audit computes over the items it has and the gap
    // stays in the run warnings.
    artifacts
        .gaps
        .iter()
        .find(|g| !g.partial && needs.iter().any(|n| g.is(*n)))
        .map(|g| format!("not gathered: {}", g.render()))
}

/// Warnings for the optional facts an audit reads when they are missing. The audit still decides
/// from the facts it has, and the warning says what it could not check.
pub(in crate::lighthouse::audits) fn optional_gaps(
    artifacts: &Artifacts,
    optional: &[Fact],
) -> Vec<String> {
    artifacts
        .gaps
        .iter()
        .filter(|g| optional.iter().any(|n| g.is(*n)))
        .map(|g| format!("Not evaluated, not gathered: {}", g.detail))
        .collect()
}

/// Returns the error result for `out` when a required fact is missing.
pub(in crate::lighthouse::audits) fn require(
    cx: &AuditCx<'_>,
    out: &AuditResult,
    needs: &[Fact],
) -> Option<AuditResult> {
    fact_gap(cx.artifacts, needs).map(|reason| error(out.clone(), reason))
}

/// Lighthouse's table: headings are `(key, valueType, label)` triples; each item is an object keyed
/// by heading key.
pub(in crate::lighthouse::audits) fn table(
    headings: &[(&str, &str, &str)],
    items: Vec<Value>,
) -> Value {
    let headings: Vec<Value> = headings
        .iter()
        .map(
            |(key, value_type, label)| json!({"key": key, "valueType": value_type, "label": label}),
        )
        .collect();
    json!({"type": "table", "headings": headings, "items": items})
}

/// Lighthouse's node value (the `node` valueType), from a selector and snippet.
pub(in crate::lighthouse::audits) fn node(selector: &str, snippet: &str) -> Value {
    json!({"type": "node", "selector": selector, "snippet": snippet})
}

/// Lighthouse's list of sections, each a titled table.
pub(in crate::lighthouse::audits) fn list(items: Vec<Value>) -> Value {
    json!({"type": "list", "items": items})
}

/// One titled section of a list.
pub(in crate::lighthouse::audits) fn list_section(title: &str, value: Value) -> Value {
    json!({"type": "list-section", "title": title, "value": value})
}

/// The value of header `name`, matched without regard to case; the first one when repeated.
pub(in crate::lighthouse::audits) fn header<'a>(
    headers: &'a [(String, String)],
    name: &str,
) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Every value of header `name`, in order, matched without regard to case.
pub(in crate::lighthouse::audits) fn header_values<'a>(
    headers: &'a [(String, String)],
    name: &str,
) -> Vec<&'a str> {
    headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
        .collect()
}

/// The length of `text` in UTF-16 code units, as JavaScript's `String.length` counts it.
pub(in crate::lighthouse::audits) fn js_len(text: &str) -> usize {
    text.encode_utf16().count()
}
