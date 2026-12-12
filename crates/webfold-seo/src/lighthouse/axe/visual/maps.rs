//! Rule `area-alt`: an `<area>` of an image map must carry alternative text.
//! Rule `server-side-image-map`: an `<img ismap>` is a server-side image map, which axe sends to
//! a review rather than to a violation.

use crate::a11y::NameComputer;
use crate::css::Stylesheet;
use crate::dom::Document;
use crate::lighthouse::axe::structure::util::{
    all_elements, attr_nonblank, has_attr, node, parent_of, tag_of, undecided, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};
use std::collections::HashSet;

pub(super) const AREA_ALT: RuleDef = RuleDef {
    id: "area-alt",
    impact: "critical",
    tags: &[
        "cat.text-alternatives",
        "wcag2a",
        "wcag244",
        "wcag412",
        "section508",
        "section508.22.a",
        "TTv5",
        "TT6.a",
        "EN-301-549",
        "EN-9.2.4.4",
        "EN-9.4.1.2",
        "ACT",
        "RGAAv4",
        "RGAA-1.1.2",
    ],
    check: check_area_alt,
};

pub(super) const SERVER_SIDE_IMAGE_MAP: RuleDef = RuleDef {
    id: "server-side-image-map",
    impact: "minor",
    tags: &[
        "cat.text-alternatives",
        "wcag2a",
        "wcag211",
        "section508",
        "section508.22.f",
        "TTv5",
        "TT4.a",
        "EN-301-549",
        "EN-9.2.1.1",
        "RGAAv4",
        "RGAA-1.1.4",
    ],
    check: check_server_side_image_map,
};

/// What the `aria-labelledby` route of an image map area gives.
enum Labelled {
    /// The reference names text.
    Text,
    /// The reference names nothing.
    None,
    /// The reference may name text webfold cannot read.
    Unknown(String),
}

/// Rule `area-alt`.
///
/// The facts the rule reads are the four attributes axe accepts — `alt`, `aria-label`,
/// `aria-labelledby` and `title` — and the text of the elements `aria-labelledby` names. All of
/// them are in the document, so the rule decides on every page but one: when the text of the
/// named element may come from CSS that webfold's parser drops (a `::before` rule), the name
/// cannot be read and the rule says so instead of passing the area.
fn check_area_alt(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| tag_of(doc, el) == "area" && has_attr(doc, el, "href") && in_map(doc, el))
        .collect();
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let generated = elements_with_generated_text(doc, cx.sheet);
    let names = NameComputer::with_styles(doc, &view.styles);
    let mut violations = Vec::new();
    let mut reviews = Vec::new();
    for el in candidates {
        // axe's rule passes when any one of the four checks holds.
        if attr_nonblank(doc, el, "alt").is_some()
            || attr_nonblank(doc, el, "aria-label").is_some()
            || attr_nonblank(doc, el, "title").is_some()
        {
            continue;
        }
        match labelledby_text(&view, &names, el, &generated) {
            Labelled::Text => continue,
            Labelled::None => violations.push(node(
                doc,
                el,
                "The image map area has no alternative text: give it an `alt`, an `aria-label`, an `aria-labelledby` or a `title`.",
            )),
            Labelled::Unknown(why) => reviews.push(node(
                doc,
                el,
                &format!("The image map area may have alternative text that webfold cannot read, because {why}."),
            )),
        }
    }
    if !violations.is_empty() {
        verdict(violations)
    } else {
        undecided(reviews)
    }
}

/// Is the element inside a `<map>`? axe's selector is `map area[href]`.
fn in_map(doc: &Document, el: usize) -> bool {
    let mut cur = parent_of(doc, el);
    while let Some(i) = cur {
        if tag_of(doc, i) == "map" {
            return true;
        }
        cur = parent_of(doc, i);
    }
    false
}

/// The text the `aria-labelledby` route of `el` gives, if any.
fn labelledby_text(
    view: &View<'_>,
    names: &NameComputer<'_>,
    el: usize,
    generated: &HashSet<usize>,
) -> Labelled {
    let Some(ids) = attr_nonblank(view.doc, el, "aria-labelledby") else {
        return Labelled::None;
    };
    let mut unknown = None;
    for id in ids.split_whitespace() {
        let Some(target) = view.doc.get_element_by_id(id) else {
            continue;
        };
        if super::common::hidden_for_everyone(view, target) {
            continue;
        }
        if generated.contains(&target) {
            unknown.get_or_insert_with(|| {
                format!("the text of the element `{id}` may come from a CSS pseudo element, which webfold's parser drops")
            });
            continue;
        }
        let name = names.name(target);
        if !name.trim().is_empty() {
            return Labelled::Text;
        }
        if !view.visible_text(target).trim().is_empty() {
            return Labelled::Text;
        }
    }
    match unknown {
        Some(why) => Labelled::Unknown(why),
        None => Labelled::None,
    }
}

/// The elements whose text may come from CSS webfold cannot compute. webfold's CSS parser drops
/// pseudo-element rules (`::before`, `::after`); when such a rule's subject selector matches an
/// element, that element may render text webfold never sees.
fn elements_with_generated_text(doc: &Document, sheet: &Stylesheet) -> HashSet<usize> {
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

/// Rule `server-side-image-map`.
///
/// axe selects `img[ismap]` and asks the `exists` check, which never holds: the rule is a review
/// of every server-side image map, never a violation. The fact it reads — the `ismap` attribute —
/// is always in the document.
fn check_server_side_image_map(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let candidates: Vec<usize> = all_elements(doc)
        .into_iter()
        .filter(|&el| {
            tag_of(doc, el) == "img"
                && has_attr(doc, el, "ismap")
                && !super::common::hidden_for_everyone(&view, el)
        })
        .collect();
    if candidates.is_empty() {
        return Outcome::NotApplicable;
    }
    let reviews = candidates
        .into_iter()
        .map(|el| {
            node(
                doc,
                el,
                "The image is a server-side image map: a server-side image map must not be used.",
            )
        })
        .collect();
    undecided(reviews)
}
