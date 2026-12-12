//! Rules `duplicate-id` and `duplicate-id-active`: an id must be unique in the document.
//!
//! axe splits the check over three rules. `duplicate-id-aria` (the ARIA group owns it) covers
//! the ids an ARIA attribute or a `label[for]` points at: there the ambiguity breaks a
//! reference. `duplicate-id-active` covers the ids of which at least one holder is focusable:
//! there the ambiguity moves the focus. `duplicate-id` covers the rest — the ids nothing refers
//! to and no focusable element holds.
//!
//! **Facts read:** the `id` attribute of every element, the id references of the ARIA attributes
//! and of `label[for]`, and the focusability of every element. All three come out of the
//! document, so neither rule has an undecided case: there is no page on which the answer is
//! unknown.

use crate::dom::Document;
use crate::lighthouse::artifacts::AxeNode;
use crate::lighthouse::axe::structure::util::{
    all_elements, attr, node_related, tag_of, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::{HashMap, HashSet};

pub(crate) const DUPLICATE_ID: RuleDef = RuleDef {
    id: "duplicate-id",
    impact: "minor",
    tags: &["cat.parsing", "wcag2a-obsolete", "wcag411", "deprecated"],
    check: check_duplicate_id,
};

pub(crate) const DUPLICATE_ID_ACTIVE: RuleDef = RuleDef {
    id: "duplicate-id-active",
    impact: "serious",
    tags: &["cat.parsing", "wcag2a-obsolete", "wcag411", "deprecated"],
    check: check_duplicate_id_active,
};

/// The attributes whose value is one or more element ids (the ARIA `idref` attributes).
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

/// Every id of the document, with the elements that carry it, in document order.
fn id_groups(doc: &Document) -> Vec<(String, Vec<usize>)> {
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for el in all_elements(doc) {
        let Some(id) = attr(doc, el, "id")
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        match index.get(&id) {
            Some(&i) => groups[i].1.push(el),
            None => {
                index.insert(id.clone(), groups.len());
                groups.push((id, vec![el]));
            }
        }
    }
    groups
}

/// The ids an ARIA attribute or a `label[for]` points at.
fn referenced_ids(doc: &Document) -> HashSet<String> {
    let mut out = HashSet::new();
    for el in all_elements(doc) {
        for name in ID_REF_ATTRS {
            if let Some(v) = attr(doc, el, name) {
                out.extend(v.split_ascii_whitespace().map(str::to_string));
            }
        }
        if tag_of(doc, el) == "label" {
            if let Some(v) = attr(doc, el, "for") {
                out.insert(v.trim().to_string());
            }
        }
    }
    out
}

/// The node axe reports for a duplicated id: the first element that carries it, with the others
/// as its related nodes.
fn duplicate_node(doc: &Document, id: &str, els: &[usize]) -> AxeNode {
    node_related(
        doc,
        els[0],
        &format!(
            "The id \"{id}\" is used by {} elements; every id must be unique.",
            els.len()
        ),
        &els[1..],
    )
}

/// The ids this rule owns, with the elements that carry them: the ones nothing refers to, split
/// by whether a focusable element holds them.
fn owned_ids(view: &View<'_>, focusable_holders: bool) -> Vec<(String, Vec<usize>)> {
    let doc = view.doc;
    let referenced = referenced_ids(doc);
    id_groups(doc)
        .into_iter()
        .filter(|(id, els)| {
            if referenced.contains(id) {
                return false;
            }
            let any_focusable = els.iter().any(|&e| view.focusable_in_general(e));
            any_focusable == focusable_holders
        })
        .collect()
}

/// `duplicate-id`: an id that nothing refers to and no focusable element holds must still be
/// unique.
fn check_duplicate_id(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let owned = owned_ids(&view, false);
    if owned.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = owned
        .iter()
        .filter(|(_, els)| els.len() > 1)
        .map(|(id, els)| duplicate_node(doc, id, els))
        .collect();
    verdict(bad)
}

/// `duplicate-id-active`: an id of which a focusable element holds one copy must be unique, so
/// that the focus lands on the element the author meant.
fn check_duplicate_id_active(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let owned = owned_ids(&view, true);
    if owned.is_empty() {
        return Outcome::NotApplicable;
    }
    let bad = owned
        .iter()
        .filter(|(_, els)| els.len() > 1)
        .map(|(id, els)| duplicate_node(doc, id, els))
        .collect();
    verdict(bad)
}
