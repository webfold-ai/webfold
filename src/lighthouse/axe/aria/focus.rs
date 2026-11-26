//! Rules about content hidden from assistive technology and about ids that ARIA refers to.

use super::relations::focusable_descendants;
use super::support::{
    elements, global_aria_attr, node, node_related, role_attr, screen_hidden, tag, Names, Tally,
};
use crate::a11y::is_focusable;
use crate::lighthouse::axe::{AxeCx, Outcome};
use std::collections::{HashMap, HashSet};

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
/// the wrong element. axe applies the rule only to elements some `aria-*` attribute (an `idref` or
/// `idrefs` one) or a `<label>`'s `for` refers to — its `matches` is `isAccessibleRef` — and it
/// reports the duplicated id as a *review* (`reviewOnFail`): which of two elements that share an id
/// a screen reader ends up reading the label from is a human's call. One node per id, as axe's
/// `after` keeps only the first element of each duplicated id.
pub(crate) fn duplicate_id_aria(cx: &AxeCx<'_>) -> Outcome {
    let mut referenced: HashSet<String> = HashSet::new();
    let mut bearers: HashMap<String, Vec<usize>> = HashMap::new();
    let all = elements(cx.doc);
    for el in &all {
        let Some(e) = cx.doc.elements.get(*el) else {
            continue;
        };
        for spec in super::roles::ATTRS.iter().filter(|a| {
            matches!(
                a.kind,
                super::roles::ValueKind::IdRef | super::roles::ValueKind::IdRefs
            )
        }) {
            if let Some(v) = e.attr(spec.name) {
                referenced.extend(v.split_whitespace().map(str::to_string));
            }
        }
        if tag(cx.doc, *el) == "label" {
            referenced.extend(
                e.attr("for")
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string),
            );
        }
        if let Some(id) = e.attr("id").map(str::trim).filter(|s| !s.is_empty()) {
            bearers.entry(id.to_string()).or_default().push(*el);
        }
    }
    let mut t = Tally::default();
    let mut reported: HashSet<String> = HashSet::new();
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
        if !referenced.contains(id) {
            continue;
        }
        t.select();
        let others: Vec<usize> = bearers
            .get(id)
            .map(|v| v.iter().copied().filter(|&b| b != el).collect())
            .unwrap_or_default();
        if others.is_empty() || !reported.insert(id.to_string()) {
            continue;
        }
        t.review(node_related(
            cx.doc,
            el,
            format!(
                "The id \"{id}\" is used by {} elements and an ARIA attribute refers to it, so which element the reference names cannot be decided; axe asks for a review.",
                others.len() + 1
            ),
            &others,
        ));
    }
    t.finish()
}

/// `presentation-role-conflict`: `role="none"` or `role="presentation"` on an element with a
/// native role is ignored only if the element is neither focusable nor carries a global ARIA
/// attribute. axe's selector is `img[alt=''], [role="none"], [role="presentation"]` and its
/// `matches` asks only that the element has an implicit role, so an `img` with an empty `alt` —
/// whose implicit role is `presentation` — is selected too.
pub(crate) fn presentation_conflict(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        let empty_alt_img = tag(cx.doc, el) == "img" && e.attr("alt") == Some("");
        if !empty_alt_img && !super::support::is_presentational(cx.doc, el) {
            continue;
        }
        let Some(native) = super::roles::native_role(e) else {
            continue;
        };
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let focusable = is_focusable(cx.doc, el);
        let global = global_aria_attr(e);
        if !focusable && global.is_none() {
            continue;
        }
        let what = match role_attr(e) {
            Some(raw) => format!("role=\"{raw}\""),
            None => "an empty alt on this image".to_string(),
        };
        let why = if focusable {
            "it is focusable".to_string()
        } else {
            format!("it has {}", global.unwrap_or("a global ARIA attribute"))
        };
        t.fail(node(
            cx.doc,
            el,
            format!(
                "{what} marks the element presentational, but it keeps its native {native} role because {why}; remove the role or the conflicting attribute."
            ),
        ));
    }
    t.finish()
}
