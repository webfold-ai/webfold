//! `aria-tab-name`: a `role="tab"` element must have an accessible name.
//!
//! Facts the rule reads: the `role` attribute, the element's own text, the `aria-label`
//! attribute, the `aria-labelledby` attribute and the elements it names, and the `title`
//! attribute. Every one of them is in the parsed document, so the rule always decides: it has
//! no undecided case, and it never passes an unnamed tab by default.
//!
//! axe leaves the elements that HTML-AAM names in another way out of the rule — an `img` is
//! named by its `alt`, a `button` by its content, an `input` by its label — because those
//! elements have a naming rule of their own. The list of such elements is carried here as
//! data.

use super::support::{attr_nonblank, elements, id_map, node, screen_hidden, tag, Names, Tally};
use crate::a11y::{NameComputer, NameSource};
use crate::dom::Document;
use crate::lighthouse::axe::{AxeCx, Outcome};

/// The elements whose HTML-AAM spec gives them a naming method of their own, so axe leaves them
/// out of the naming rules that name them by another route.
const NAMED_BY_OWN_SPEC: &[&str] = &[
    "a", "area", "br", "button", "fieldset", "figure", "hr", "img", "input", "output", "select",
    "svg", "summary", "table", "textarea",
];

/// `aria-tab-name`: a tab must have an accessible name.
pub(crate) fn tab_name(cx: &AxeCx<'_>) -> Outcome {
    let names = Names::new(cx);
    let nc = names.computer();
    let ids = id_map(cx.doc);
    let mut t = Tally::default();
    for el in elements(cx.doc) {
        let Some(e) = cx.doc.elements.get(el) else {
            continue;
        };
        // axe's selector is `[role="tab"]`: the attribute value must be exactly "tab".
        if e.attr("role") != Some("tab") {
            continue;
        }
        if NAMED_BY_OWN_SPEC.contains(&tag(cx.doc, el).as_str()) {
            continue;
        }
        if screen_hidden(&nc, cx.doc, el) {
            continue;
        }
        t.select();
        if has_name(&nc, cx.doc, &ids, el) {
            continue;
        }
        t.fail(node(
            cx.doc,
            el,
            "The tab has no accessible name; add visible text, an aria-label, an \
             aria-labelledby or a title.",
        ));
    }
    t.finish()
}

/// Does the tab have a name by one of axe's four routes: the text it shows, an `aria-label`,
/// an `aria-labelledby` that names text, or a `title`?
fn has_name(
    nc: &NameComputer<'_>,
    doc: &Document,
    ids: &std::collections::HashMap<String, usize>,
    el: usize,
) -> bool {
    let Some(e) = doc.elements.get(el) else {
        return false;
    };
    // The text the tab shows: the name the tab takes from its own content.
    let name = nc.name_source(el);
    if name.source == NameSource::Contents && !name.text.trim().is_empty() {
        return true;
    }
    if attr_nonblank(e, "aria-label").is_some() {
        return true;
    }
    if let Some(refs) = attr_nonblank(e, "aria-labelledby") {
        for id in refs.split_whitespace() {
            if let Some(target) = ids.get(id) {
                if !nc.name(*target).trim().is_empty() {
                    return true;
                }
            }
        }
    }
    attr_nonblank(e, "title").is_some()
}
