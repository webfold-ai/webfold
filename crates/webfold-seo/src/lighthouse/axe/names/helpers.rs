//! Helpers the name rules share: the visibility facts axe reads (`isHiddenForEveryone`,
//! `isVisibleOnScreen`), the elements whose text may come from CSS webfold cannot compute, and
//! the elements an `aria-labelledby` points at.

use crate::css::{StyleResolver, Stylesheet};
use crate::dom::Document;
use std::collections::HashSet;

/// Is `el`, or an ancestor of it, hidden from everyone (axe's `isHiddenForEveryone`): the
/// `hidden` attribute, `display:none` or `visibility:hidden`. `aria-hidden` does not count — a
/// control that is hidden only from assistive technology can still take focus, which is why axe
/// still reports it.
pub(crate) fn hidden_for_everyone(doc: &Document, styles: &StyleResolver<'_>, el: usize) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        let Some(e) = doc.elements.get(i) else { break };
        if e.attr("hidden").is_some() {
            return true;
        }
        let st = styles.style(i);
        if st.display_none() || st.visibility_hidden() {
            return true;
        }
        cur = e.node.parent;
    }
    false
}

/// Is `el` visible on screen (axe's `isVisibleOnScreen`)? A hidden element is not, and neither
/// is one whose `opacity` is 0.
pub(crate) fn visible_on_screen(doc: &Document, styles: &StyleResolver<'_>, el: usize) -> bool {
    !hidden_for_everyone(doc, styles, el) && styles.style(el).opacity() > 0.0
}

/// Could `el` be off screen in a way webfold cannot decide? A clip (`clip-path`), or an element
/// positioned with a negative offset — the two ways a label can be pulled out of the viewport
/// while staying in the accessibility tree. webfold's cascade knows the declarations but not the
/// box, so it cannot say whether such an element is on screen.
pub(crate) fn visibility_undecidable(
    doc: &Document,
    styles: &StyleResolver<'_>,
    el: usize,
) -> bool {
    let mut cur = Some(el);
    while let Some(i) = cur {
        let st = styles.style(i);
        if st.get("clip-path").is_some_and(|v| v != "none") {
            return true;
        }
        if matches!(st.get("position"), Some("absolute") | Some("fixed"))
            && (st.get("left").is_some_and(|v| v.trim().starts_with('-'))
                || st.get("top").is_some_and(|v| v.trim().starts_with('-')))
        {
            return true;
        }
        cur = doc.elements.get(i).and_then(|e| e.node.parent);
    }
    false
}

/// The elements whose text may come from CSS webfold cannot compute. webfold's CSS parser drops
/// pseudo-element rules (`::before`, `::after`); when such a rule's subject selector matches an
/// element, that element may render text webfold never sees — and a name or a label that webfold
/// cannot read is a fact the rule cannot decide.
pub(crate) fn elements_with_generated_text(doc: &Document, sheet: &Stylesheet) -> HashSet<usize> {
    let mut out = HashSet::new();
    for sel in &sheet.dropped_selectors {
        if !sel.contains("::") {
            continue;
        }
        let subject = sel.split("::").next().unwrap_or("").trim();
        if subject.is_empty() {
            continue;
        }
        for el in crate::css::select_all(doc, subject) {
            out.insert(el);
        }
    }
    out
}

/// The elements `el`'s `aria-labelledby` points at, in the order the attribute lists them. An id
/// that names no element is dropped, as axe's `getResolvedRefs` drops it.
pub(crate) fn referenced_elements(doc: &Document, el: usize) -> Vec<usize> {
    doc.elements
        .get(el)
        .and_then(|e| e.attr("aria-labelledby"))
        .map(|ids| {
            ids.split_whitespace()
                .filter_map(|id| doc.get_element_by_id(id))
                .collect()
        })
        .unwrap_or_default()
}
