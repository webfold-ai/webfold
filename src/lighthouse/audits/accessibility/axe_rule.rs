//! The shared logic of the axe-backed accessibility audits, after Lighthouse's `axe-audit.js`.
//!
//! Lookup order, as in the source: no axe run at all is an error; a rule in none of the four
//! lists did not run and is an error; a rule listed as not applicable is not applicable.
//! A rule that is in `violations` scores 0 with its failing nodes in a table. Any other rule
//! scores 1. `incomplete` results do not change a non-informative audit's score, which is what
//! the source does; they are reported as a warning instead. For an informative audit (scored
//! for display only), `incomplete` counts as a failure that is listed in the table, and a rule
//! with no failure at all is not applicable.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::{AxeNode, AxeRuleResult};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// Runs the axe-backed audit `id` against the rule results in `cx.artifacts.accessibility`.
pub(super) fn audit(
    cx: &AuditCx<'_>,
    id: &'static str,
    mode: ScoreDisplayMode,
    title: &str,
    description: &str,
) -> AuditResult {
    let mut out = AuditResult::new(id, mode);
    out.title = title.to_string();
    out.description = description.to_string();
    let acc = &cx.artifacts.accessibility;
    if acc.version.is_empty() {
        return errored(
            out,
            "no accessibility run: the page has no axe-style rule results".to_string(),
        );
    }
    let violation = acc.violations.iter().find(|r| r.id == id);
    let incomplete = acc.incomplete.iter().find(|r| r.id == id);
    let not_applicable = acc.not_applicable.iter().any(|r| r == id);
    let listed = violation.is_some()
        || incomplete.is_some()
        || not_applicable
        || acc.passes.iter().any(|r| r == id);
    if !listed {
        return errored(out, format!("rule {id} did not run"));
    }
    if not_applicable {
        out.score_display_mode = ScoreDisplayMode::NotApplicable;
        return out;
    }
    let informative = mode == ScoreDisplayMode::Informative;
    let failing = violation.or(if informative { incomplete } else { None });
    if informative && failing.is_none() {
        out.score_display_mode = ScoreDisplayMode::NotApplicable;
        return out;
    }
    if let Some(rule) = failing {
        out.score = Some(0.0);
        out.details = Some(table(Some(rule)));
        return out;
    }
    out.score = Some(1.0);
    out.details = Some(table(None));
    if let Some(rule) = incomplete {
        out.warnings.push(format!(
            "axe could not decide {} element(s) for this rule; they are not counted as failures",
            rule.nodes.len()
        ));
    }
    out
}

/// Marks the result as an error with `message`, without a score.
fn errored(mut out: AuditResult, message: String) -> AuditResult {
    out.score_display_mode = ScoreDisplayMode::Error;
    out.score = None;
    out.error_message = Some(message);
    out
}

/// Lighthouse's table shape: one row per failing node, with related nodes as sub-items and the
/// rule's impact and tags as debug data.
fn table(rule: Option<&AxeRuleResult>) -> Value {
    let items: Vec<Value> = rule.map_or_else(Vec::new, |r| r.nodes.iter().map(node_item).collect());
    let mut details = json!({
        "type": "table",
        "headings": [{
            "key": "node",
            "valueType": "node",
            "subItemsHeading": {"key": "relatedNode", "valueType": "node"},
            "label": "Element",
        }],
        "items": items,
    });
    if let Some(r) = rule {
        details["debugData"] = json!({"type": "debugdata", "impact": r.impact, "tags": r.tags});
    }
    details
}

fn node_item(node: &AxeNode) -> Value {
    let mut item = json!({
        "node": {
            "type": "node",
            "selector": node.selector,
            "snippet": node.snippet,
            "explanation": node.explanation,
        }
    });
    if !node.related.is_empty() {
        let related: Vec<Value> = node
            .related
            .iter()
            .map(|selector| {
                json!({"relatedNode": {"type": "node", "selector": selector, "snippet": "", "explanation": ""}})
            })
            .collect();
        item["subItems"] = json!({"type": "subitems", "items": related});
    }
    item
}
