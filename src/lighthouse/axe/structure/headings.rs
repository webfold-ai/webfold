//! Rules for headings: `empty-heading` and `heading-order`.

use super::util::{attr_nonblank, explicit_role, leading_int, node, tag_of, verdict, View};
use crate::a11y::is_valid_aria_role;
use crate::dom::Document;
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const EMPTY_HEADING: RuleDef = RuleDef {
    id: "empty-heading",
    impact: "minor",
    tags: &["cat.name-role-value", "best-practice"],
    check: check_empty_heading,
};

pub(super) const HEADING_ORDER: RuleDef = RuleDef {
    id: "heading-order",
    impact: "moderate",
    tags: &["cat.semantics", "best-practice"],
    check: check_heading_order,
};

/// True for an element whose role is heading: `role="heading"`, or an h1 to h6 with no valid role.
pub(super) fn is_heading(doc: &Document, el: usize) -> bool {
    match explicit_role(doc, el).as_deref() {
        Some("heading") => true,
        Some(r) if is_valid_aria_role(r) => false,
        _ => matches!(
            tag_of(doc, el).as_str(),
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
        ),
    }
}

/// The heading level axe uses: `aria-level` when it is a valid number, else the h-tag's level,
/// else 2.
pub(super) fn heading_level(doc: &Document, el: usize) -> i64 {
    let tag_level = tag_of(doc, el)
        .strip_prefix('h')
        .and_then(|d| d.parse::<i64>().ok())
        .filter(|l| (1..=6).contains(l));
    let aria = attr_nonblank(doc, el, "aria-level");
    match (tag_level, aria) {
        (Some(t), None) => t,
        (t, raw) => match raw.as_deref().and_then(leading_int) {
            Some(n) if n >= 1 => n,
            _ => t.unwrap_or(2),
        },
    }
}

fn check_empty_heading(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let headings = view.visible_elements(|el| is_heading(cx.doc, el));
    if headings.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = headings
        .into_iter()
        .filter(|&h| !heading_has_name(&view, h))
        .map(|h| {
            node(
                cx.doc,
                h,
                "The heading has no text, aria-label, aria-labelledby or title, so it is announced as empty.",
            )
        })
        .collect();
    verdict(bad)
}

fn heading_has_name(view: &View<'_>, h: usize) -> bool {
    if !view.visible_text(h).is_empty() {
        return true;
    }
    ["aria-label", "aria-labelledby", "title"]
        .iter()
        .any(|a| attr_nonblank(view.doc, h, a).is_some())
}

fn check_heading_order(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let headings = view.visible_elements(|el| is_heading(cx.doc, el));
    if headings.is_empty() {
        return Outcome::NotApplicable;
    }
    let levels: Vec<(usize, i64)> = headings
        .into_iter()
        .map(|h| (h, heading_level(cx.doc, h)))
        .collect();
    let mut bad = Vec::new();
    for pair in levels.windows(2) {
        let (_, prev) = pair[0];
        let (cur_el, cur) = pair[1];
        if cur - prev > 1 {
            bad.push(node(
                cx.doc,
                cur_el,
                &format!("Heading level {cur} follows level {prev}; heading levels should increase by one at a time."),
            ));
        }
    }
    verdict(bad)
}
