//! The interactive widgets: a control inside a control (`nested-interactive`) and the
//! `<summary>` of a `<details>` (`summary-name`).

use super::helpers::elements_with_generated_text;
use crate::a11y::{is_focusable, tab_index, NameSource};
use crate::dom::Document;
use crate::lighthouse::axe::aria::roles;
use crate::lighthouse::axe::aria::support::{
    element_children, elements, node, node_related, role_of, screen_hidden, tag, Names, Tally,
};
use crate::lighthouse::axe::{AxeCx, Outcome};

/// Every descendant of `el`, in document order.
fn descendants(doc: &Document, el: usize) -> Vec<usize> {
    let mut out = Vec::new();
    doc.walk_children(el, &mut |idx, _| out.push(idx));
    out
}

/// `nested-interactive`: an interactive control must not contain another focusable control.
///
/// The facts this rule reads are the outer element's role (and whether that role's children are
/// presentational — an ARIA 1.2 fact in the port's role table) and the focusability of its
/// descendants, which webfold knows through `crate::a11y::is_focusable`: the natively focusable
/// elements and anything with a non-negative `tabindex`. A descendant with a *negative* tabindex
/// can take focus in some browsers and not in others, and a `<summary>` descendant is a widget in
/// HTML-AAM, which webfold's role tables do not carry: for those the rule is undecided.
pub(crate) fn nested_interactive(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(role) = role_of(cx.doc, el) else {
            continue;
        };
        let Some(spec) = roles::role_spec(role) else {
            continue;
        };
        if !spec.children_presentational {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let mut focusable: Vec<usize> = Vec::new();
        let mut undecidable: Vec<usize> = Vec::new();
        for d in descendants(cx.doc, el) {
            let widget = role_of(cx.doc, d)
                .and_then(|r| roles::role_spec(r))
                .is_some_and(|s| s.kind == "widget");
            if !widget {
                // A `<summary>` is a widget in HTML-AAM; webfold's role tables do not carry it,
                // so the rule cannot say whether it nests a control.
                if matches!(tag(cx.doc, d).as_str(), "summary" | "details") {
                    undecidable.push(d);
                }
                continue;
            }
            if is_focusable(cx.doc, d) {
                focusable.push(d);
            } else if tab_index(cx.doc, d).is_some_and(|i| i < 0) {
                // axe counts a negative tabindex as focusable; whether the browser lets the
                // element take focus is not decidable from the page.
                undecidable.push(d);
            }
        }
        if !focusable.is_empty() {
            t.fail(node_related(
                cx.doc,
                el,
                "The interactive control contains another focusable control; move the control out of it.",
                &focusable,
            ));
            continue;
        }
        if !undecidable.is_empty() {
            t.review(node_related(
                cx.doc,
                el,
                "The control contains a descendant whose focusability cannot be decided from the page (a negative tabindex, or a <summary>), so whether it nests an interactive control is undecided.",
                &undecidable,
            ));
        }
    }
    t.finish()
}

/// `summary-name`: the `<summary>` of a `<details>` needs a discernible name — its visible text,
/// an `aria-label`, an `aria-labelledby` or a `title`.
///
/// The facts this rule reads are the summary's parent (a `<details>`) and its place among that
/// details' summaries (only the first one is the interactive one), the summary's visible text,
/// and its three naming attributes. All of them are computable from the DOM and the cascade, so
/// the rule is undecided only when the summary's text may come from CSS webfold cannot compute.
pub(crate) fn summary_name(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let generated = elements_with_generated_text(cx.doc, cx.sheet);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        if tag(cx.doc, el) != "summary" {
            continue;
        }
        let Some(parent) = cx.doc.elements.get(el).and_then(|e| e.node.parent) else {
            continue;
        };
        if tag(cx.doc, parent) != "details" {
            continue;
        }
        // Only the first summary of a details is the interactive one.
        let first = element_children(cx.doc, parent)
            .into_iter()
            .find(|c| tag(cx.doc, *c) == "summary");
        if first != Some(el) {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        let named = matches!(
            nc.name_source(el).source,
            NameSource::Contents
                | NameSource::AriaLabel
                | NameSource::LabelledBy
                | NameSource::Title
        );
        if named {
            continue;
        }
        if generated.contains(&el) {
            t.review(node(
                cx.doc,
                el,
                "The summary's text may be text that CSS generates, which webfold cannot compute; whether it has discernible text cannot be decided.",
            ));
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            "The summary has no discernible text; give it text, an aria-label, an aria-labelledby or a title.",
        ));
    }
    t.finish()
}
