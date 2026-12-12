//! The manual accessibility audits. Lighthouse shows these as manual checks with no score, and so
//! do we: `score` stays `None` and the mode stays `Manual`, so the category score is unchanged.
//!
//! Where webfold's own WCAG engine has a rule that bears on the audit, its findings for this page
//! are added as evidence (a table in `details` and a `display_value`). The evidence never decides
//! the audit: a person still confirms it. The facts come from the page's `LayoutFacts`, found by
//! URL, and the rules are the ones named in each audit below.

use crate::lighthouse::{AuditCx, AuditResult, ScoreDisplayMode};
use crate::seo_probe::layoutfacts::LayoutFacts;
use serde_json::json;

/// The manual result, with the page's findings for `rules` as evidence when webfold ran them.
fn manual(
    cx: &AuditCx<'_>,
    id: &'static str,
    title: &str,
    description: &str,
    rules: &[&str],
) -> AuditResult {
    let mut out = AuditResult::new(id, ScoreDisplayMode::Manual);
    out.title = title.to_string();
    out.description = description.to_string();
    if rules.is_empty() {
        return out;
    }
    let Some(layout) = page_layout(cx) else {
        return out;
    };
    if let Some(error) = &layout.error {
        out.warnings
            .push(format!("webfold's layout check did not run: {error}"));
        return out;
    }
    if !rules
        .iter()
        .all(|rule| layout.a11y_rules_run.iter().any(|ran| ran == rule))
    {
        return out;
    }
    let findings: Vec<_> = layout
        .a11y
        .iter()
        .filter(|f| rules.contains(&f.rule.as_str()))
        .collect();
    let names = rules.join(", ");
    out.display_value = Some(if findings.is_empty() {
        format!("webfold's {names} check found nothing; a person still confirms this")
    } else {
        format!(
            "webfold's {names} check found {} item(s); a person still confirms this",
            findings.len()
        )
    });
    let items: Vec<serde_json::Value> = findings
        .iter()
        .map(|f| {
            json!({"node": {
                "type": "node",
                "selector": f.selector,
                "snippet": "",
                "explanation": f.message,
            }})
        })
        .collect();
    out.details = Some(json!({
        "type": "table",
        "headings": [{"key": "node", "valueType": "node", "label": "Element"}],
        "items": items,
    }));
    out
}

/// The layout facts of the page this audit runs on, matched by URL. `None` when the page was not
/// rendered (the facts are index-aligned with the pages, and empty when rendering was skipped).
fn page_layout<'a>(cx: &AuditCx<'a>) -> Option<&'a LayoutFacts> {
    let main = cx.artifacts.url.main_document_url.as_str();
    let requested = cx.artifacts.url.requested_url.as_str();
    let index = cx
        .inputs
        .pages
        .iter()
        .position(|p| p.url == main || p.url == requested)?;
    cx.inputs.probes.layout.get(index)
}

pub fn custom_controls_labels(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "custom-controls-labels",
        "Custom controls have labels",
        "Controls built from generic elements have a name, so a screen reader user knows what each one does.",
        &["name-role-value"],
    )
}

pub fn custom_controls_roles(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "custom-controls-roles",
        "Custom controls announce a role",
        "Controls built from generic elements announce what kind of control they are.",
        &["name-role-value"],
    )
}

pub fn focus_traps(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "focus-traps",
        "Focus is not trapped",
        "Keyboard focus can leave every component, so a user is never stuck inside one widget.",
        &["no-keyboard-trap"],
    )
}

pub fn focusable_controls(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "focusable-controls",
        "Controls can take keyboard focus",
        "Every control a user can act on is reachable from the keyboard.",
        &["keyboard"],
    )
}

pub fn interactive_element_affordance(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "interactive-element-affordance",
        "Interactive elements look interactive",
        "Things that respond to a click or a key look like controls, so people can tell what they can use.",
        &[],
    )
}

pub fn logical_tab_order(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "logical-tab-order",
        "Tab order is logical",
        "Tabbing moves through the page in the order it is laid out, so keyboard users do not lose their place.",
        &["focus-order"],
    )
}

pub fn managed_focus(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "managed-focus",
        "Focus moves sensibly on change",
        "When content changes or a dialog opens, focus goes where the user needs it.",
        &[],
    )
}

pub fn offscreen_content_hidden(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "offscreen-content-hidden",
        "Off-screen content is hidden",
        "Content placed outside the view is hidden from people using the page, so they do not reach invisible controls.",
        &[],
    )
}

pub fn use_landmarks(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "use-landmarks",
        "The page uses landmarks",
        "The page is divided into landmark regions, so a screen reader user can move between sections.",
        &[],
    )
}

pub fn visual_order_follows_dom(cx: &AuditCx<'_>) -> AuditResult {
    manual(
        cx,
        "visual-order-follows-dom",
        "Visual order matches reading order",
        "The order content appears on screen matches the order it is read in, so meaning is not scrambled.",
        &[],
    )
}
