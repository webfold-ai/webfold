//! Rules about content hidden from assistive technology and about ids that ARIA refers to.

use super::relations::focusable_descendants;
use super::support::{
    elements, global_aria_attr, node, node_related, screen_hidden, tag, Names, Tally,
};
use crate::a11y::is_focusable;
use crate::lighthouse::axe::{AxeCx, Outcome};
use std::collections::{HashMap, HashSet};

/// Attributes whose value is one or more element ids.
const ID_REF_ATTRS: &[&str] = &[
    "aria-activedescendant",
    "aria-controls",
    "aria-describedby",
    "aria-details",
    "aria-errormessage",
    "aria-flowto",
    "aria-labelledby",
    "aria-owns",
];

/// `aria-hidden-body`: the body must not be hidden from assistive technology.
pub(crate) fn hidden_body(cx: &AxeCx<'_>) -> Outcome {
    let mut t = Tally::default();
    if let Some(body) = elements(cx.doc)
        .into_iter()
        .find(|el| tag(cx.doc, *el) == "body")
    {
        t.select();
        if cx
            .doc
            .elements
            .get(body)
            .and_then(|e| e.attr("aria-hidden"))
            .map(str::trim)
            == Some("true")
        {
            t.fail(node(
                cx.doc,
                body,
                "The body is hidden from assistive technology with aria-hidden=\"true\"; the whole page is then invisible to screen readers.",
            ));
        }
    }
    t.finish()
}

/// `aria-hidden-focus`: content hidden with `aria-hidden="true"` must hold no focusable element
/// that stays in the tab order. Static: a modal's focus handling is not visible here.
pub(crate) fn hidden_focus(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        if e.attr("aria-hidden").map(str::trim) != Some("true") {
            continue;
        }
        t.select();
        let focusable = focusable_in_tab_order(cx.doc, &names, el);
        if !focusable.is_empty() {
            t.fail(node_related(
                cx.doc,
                el,
                format!(
                    "aria-hidden=\"true\" hides {} focusable element(s) that stay in the tab order; make them unfocusable (tabindex=\"-1\") or remove the aria-hidden.",
                    focusable.len()
                ),
                &focusable,
            ));
        }
    }
    t.finish()
}

/// The focusable descendants of `el` that are in the tab order, skipping any subtree the
/// cascade hides.
fn focusable_in_tab_order(doc: &crate::dom::Document, names: &Names<'_>, el: usize) -> Vec<usize> {
    focusable_descendants(doc, el)
        .into_iter()
        .filter(|d| !names.styles.style(*d).display_none())
        .filter(|d| is_focusable(doc, *d))
        .collect()
}

/// `duplicate-id-aria`: an id that ARIA refers to must be unique, or the reference resolves to
/// the wrong element.
pub(crate) fn duplicate_id_aria(cx: &AxeCx<'_>) -> Outcome {
    let mut referenced: HashSet<String> = HashSet::new();
    let mut counts: HashMap<String, usize> = HashMap::new();
    let all = elements(cx.doc);
    for el in &all {
        let Some(e) = cx.doc.elements.get(*el) else {
            continue;
        };
        for attr in ID_REF_ATTRS {
            if let Some(v) = e.attr(attr) {
                referenced.extend(v.split_whitespace().map(str::to_string));
            }
        }
        if let Some(id) = e.attr("id").map(str::trim).filter(|s| !s.is_empty()) {
            *counts.entry(id.to_string()).or_insert(0) += 1;
        }
    }
    let mut t = Tally::default();
    for el in all {
        let Some(id) = cx
            .doc
            .elements
            .get(el)
            .and_then(|e| e.attr("id"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        t.select();
        let n = counts.get(id).copied().unwrap_or(0);
        if n > 1 && referenced.contains(id) {
            t.fail(node(
                cx.doc,
                el,
                format!("The id \"{id}\" is used by {n} elements and an ARIA attribute refers to it, so the reference is ambiguous."),
            ));
        }
    }
    t.finish()
}

/// `presentation-role-conflict`: `role="none"` or `role="presentation"` on an element with a
/// native role is ignored only if the element is neither focusable nor carries a global ARIA
/// attribute.
pub(crate) fn presentation_conflict(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let Some(role) = e.attr("role").and_then(super::roles::resolve_role_attr) else {
            continue;
        };
        if role != "none" && role != "presentation" {
            continue;
        }
        let Some(native) = super::roles::native_role(e) else {
            continue;
        };
        if native == "none" || native == "presentation" || screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let focusable = is_focusable(cx.doc, el);
        let global = global_aria_attr(e);
        if focusable || global.is_some() {
            let why = if focusable {
                "it is focusable".to_string()
            } else {
                format!("it has {}", global.unwrap_or("a global ARIA attribute"))
            };
            t.fail(node(
                cx.doc,
                el,
                format!(
                    "role=\"{role}\" removes the native {native} role, but {why}; remove the role or the conflicting attribute."
                ),
            ));
        }
    }
    t.finish()
}
