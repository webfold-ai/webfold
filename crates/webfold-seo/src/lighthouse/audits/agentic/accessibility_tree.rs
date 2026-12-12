//! `agent-accessibility-tree`, after `core/audits/agentic/agent-accessibility-tree.js`: the
//! violations of the axe rules that matter to agents, from `Artifacts::accessibility`.

use serde_json::{json, Value};

use crate::lighthouse::artifacts::AxeRuleResult;
use crate::lighthouse::audits::best_practices::common::{
    base, error, list, list_section, node, scored, table,
};
use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};

/// The axe rules an agent depends on to name and reach controls.
const TARGET_RULES: &[&str] = &[
    "button-name",
    "input-button-name",
    "input-image-alt",
    "label",
    "link-name",
    "select-name",
    "document-title",
    "aria-allowed-attr",
    "aria-allowed-role",
    "aria-command-name",
    "aria-conditional-attr",
    "aria-dialog-name",
    "aria-hidden-body",
    "aria-hidden-focus",
    "aria-input-field-name",
    "aria-prohibited-attr",
    "aria-required-attr",
    "aria-required-children",
    "aria-required-parent",
    "aria-roles",
    "aria-text",
    "aria-toggle-field-name",
    "aria-tooltip-name",
    "aria-treeitem-name",
    "aria-valid-attr",
    "aria-valid-attr-value",
    "duplicate-id-aria",
    "definition-list",
    "table-duplicate-name",
    "tabindex",
    "autocomplete-valid",
    "presentation-role-conflict",
    "svg-img-alt",
];

pub fn agent_accessibility_tree(cx: &AuditCx<'_>) -> AuditResult {
    let mut out = base(
        "agent-accessibility-tree",
        ScoreDisplayMode::Binary,
        "Accessibility tree is well-formed",
        "The page's accessibility tree names its controls and roles well enough for AI agents to find and operate them.",
    );
    let acc = &cx.artifacts.accessibility;
    if acc.version.is_empty() {
        return error(
            out,
            "no accessibility run: the page has no axe-style rule results".to_string(),
        );
    }
    let failed: Vec<&AxeRuleResult> = acc
        .violations
        .iter()
        .filter(|r| TARGET_RULES.contains(&r.id.as_str()))
        .collect();
    let items: Vec<Value> = failed
        .iter()
        .map(|rule| {
            let first = rule.nodes.first();
            json!({
                "description": first.map_or_else(|| rule.id.clone(), |n| n.explanation.clone()),
                "node": first.map(|n| node(&n.selector, &n.snippet)),
            })
        })
        .collect();
    if items.is_empty() {
        out.display_value = Some("All audits passed".to_string());
    } else {
        out.details = Some(list(vec![list_section(
            "Failed checks",
            table(
                &[
                    ("description", "text", "Description"),
                    ("node", "node", "Failing element"),
                ],
                items,
            ),
        )]));
    }
    let raw = if failed.is_empty() { 1.0 } else { 0.0 };
    scored(out, raw)
}
