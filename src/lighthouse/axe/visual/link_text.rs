//! Rule `link-in-text-block`: a link inside a block of text must be told apart from the text by an
//! underline or another non-colour style, or by a colour contrast of 3:1 against the text.

use super::contrast::{is_slanted, ratio_of};
use crate::css::ComputedStyle;
use crate::lighthouse::axe::structure::util::{
    attr, has_attr, node, parent_of, tag_of, text_of, verdict, View,
};
use crate::lighthouse::axe::{AxeCx, Outcome, RuleDef};

pub(super) const LINK_IN_TEXT_BLOCK: RuleDef = RuleDef {
    id: "link-in-text-block",
    impact: "serious",
    tags: &[
        "cat.color",
        "wcag2a",
        "wcag141",
        "TTv5",
        "TT13.a",
        "EN-301-549",
        "EN-9.1.4.1",
        "RGAAv4",
        "RGAA-10.6.1",
    ],
    check: check_link_in_text_block,
};

const BLOCK_DISPLAYS: &[&str] = &[
    "block",
    "list-item",
    "table",
    "flex",
    "grid",
    "inline-block",
];

pub(super) fn is_block_like(view: &View<'_>, el: usize) -> bool {
    let display = view
        .style(el)
        .get("display")
        .map(|d| d.trim().to_ascii_lowercase())
        .unwrap_or_default();
    BLOCK_DISPLAYS.contains(&display.as_str()) || display.starts_with("table-")
}

/// The nearest block-level ancestor of an inline element, when that block has text outside the
/// element. `None` for block-level elements and for inline content with no text block around it.
pub(super) fn text_block_of(view: &View<'_>, el: usize) -> Option<usize> {
    if is_block_like(view, el) {
        return None;
    }
    let mut cur = parent_of(view.doc, el);
    while let Some(p) = cur {
        if is_block_like(view, p) {
            break;
        }
        cur = parent_of(view.doc, p);
    }
    let block = cur?;
    if text_of(view.doc, block, Some(el)).is_empty() {
        return None;
    }
    Some(block)
}

/// A link: an element with a `link` role, or an `a` with an href and no other explicit role.
fn is_link(view: &View<'_>, el: usize) -> bool {
    let doc = view.doc;
    match attr(doc, el, "role").and_then(|r| {
        r.split_ascii_whitespace()
            .next()
            .map(str::to_ascii_lowercase)
    }) {
        Some(role) => role == "link",
        None => tag_of(doc, el) == "a" && has_attr(doc, el, "href"),
    }
}

/// True when the link is set apart from the surrounding text by a non-colour style, or by a
/// colour contrast of at least 3:1 with the text around it.
fn distinct_from_block(view: &View<'_>, link: usize, block: usize) -> bool {
    let l: std::rc::Rc<ComputedStyle> = view.style(link);
    let b: std::rc::Rc<ComputedStyle> = view.style(block);
    let underlined = ["text-decoration", "text-decoration-line"].iter().any(|p| {
        l.get(p)
            .is_some_and(|v| v.to_ascii_lowercase().contains("underline"))
    });
    if underlined {
        return true;
    }
    if l.font_weight() != b.font_weight() || is_slanted(&l) != is_slanted(&b) {
        return true;
    }
    if l.border_visible("bottom") {
        return true;
    }
    ratio_of(l.color(), b.color()) >= 3.0
}

fn check_link_in_text_block(cx: &AxeCx<'_>) -> Outcome {
    let view = View::new(cx);
    let doc = cx.doc;
    let links =
        view.visible_elements(|el| is_link(&view, el) && !text_of(doc, el, None).is_empty());
    let mut matched = 0usize;
    let mut bad = Vec::new();
    for link in links {
        let Some(block) = text_block_of(&view, link) else {
            continue;
        };
        matched += 1;
        if !distinct_from_block(&view, link, block) {
            bad.push(node(
                doc,
                link,
                "The link is set apart from the surrounding text only by colour, with less than 3:1 contrast; add an underline.",
            ));
        }
    }
    if matched == 0 {
        return Outcome::NotApplicable;
    }
    verdict(bad)
}
