//! Element facts: tree order, the computed style at both viewports, geometry and colours.

use super::css_scan::css_url;
use super::sheets::child_elements;
use super::tree;
use super::{hex_rgb, ElementFact, Rect, MAX_ELEMENT_FACTS};
use crate::a11y::{contrast_ratio, css_path, effective_colors};
use crate::css::computed::StyleResolver;
use crate::css::Stylesheet;
use crate::dom::Document;
use crate::layout::{resolve_url, Color};
use std::cell::RefCell;
use std::collections::HashMap;

/// Upper bound on elements walked per page, in document order.
pub(super) const MAX_TREE: usize = 100_000;

/// Every element reachable from the document element, in document order (parents before children).
pub(super) fn tree_order(doc: &Document) -> Vec<usize> {
    let mut out = Vec::new();
    let Some(root) = doc.document_element else {
        return out;
    };
    let mut stack = vec![root];
    while let Some(idx) = stack.pop() {
        if out.len() >= MAX_TREE {
            break;
        }
        out.push(idx);
        for child in child_elements(doc, idx).into_iter().rev() {
            stack.push(child);
        }
    }
    out
}

/// Everything the element and derived readers need for one page: the document, both cascades and
/// both viewports' geometry, with the effective colours cached per element.
pub(super) struct Views<'a> {
    pub doc: &'a Document,
    pub base: &'a str,
    pub desk_sheet: &'a Stylesheet,
    pub desk: StyleResolver<'a>,
    pub mob: StyleResolver<'a>,
    pub desk_rects: HashMap<usize, Rect>,
    pub mob_rects: HashMap<usize, Rect>,
    colors: RefCell<HashMap<usize, (Color, Color)>>,
}

impl<'a> Views<'a> {
    pub(super) fn new(
        doc: &'a Document,
        base: &'a str,
        desk_sheet: &'a Stylesheet,
        mob_sheet: &'a Stylesheet,
        desk_rects: HashMap<usize, Rect>,
        mob_rects: HashMap<usize, Rect>,
    ) -> Self {
        Views {
            doc,
            base,
            desk_sheet,
            desk: StyleResolver::new(doc, desk_sheet),
            mob: StyleResolver::new(doc, mob_sheet),
            desk_rects,
            mob_rects,
            colors: RefCell::new(HashMap::new()),
        }
    }

    /// Effective `(text, background)` of an element at the desktop viewport. Computed once per element.
    pub(super) fn colors_of(&self, idx: usize) -> (Color, Color) {
        let hit = self.colors.borrow().get(&idx).copied();
        if let Some(c) = hit {
            return c;
        }
        let c = effective_colors(self.doc, self.desk_sheet, idx);
        self.colors.borrow_mut().insert(idx, c);
        c
    }
}

/// Non-whitespace characters in the element's own text nodes.
pub(super) fn own_text_chars(doc: &Document, idx: usize) -> usize {
    let Some(el) = doc.elements.get(idx) else {
        return 0;
    };
    el.node
        .children
        .iter()
        .filter_map(|c| match c {
            crate::dom::ChildRef::Text(t) => doc.nodes.get(*t),
            crate::dom::ChildRef::Element(_) => None,
        })
        .map(|n| n.node_value.chars().filter(|c| !c.is_whitespace()).count())
        .sum()
}

/// Non-whitespace characters in the element's whole subtree.
pub(super) fn subtree_text_chars(doc: &Document, idx: usize) -> usize {
    doc.inner_text(idx)
        .chars()
        .filter(|c| !c.is_whitespace())
        .count()
}

const WIDGET_ROLES: [&str; 12] = [
    "button",
    "checkbox",
    "combobox",
    "link",
    "menuitem",
    "option",
    "radio",
    "slider",
    "switch",
    "tab",
    "textbox",
    "spinbutton",
];

/// Facts for the first `MAX_ELEMENT_FACTS` elements of `order`. `parents` is `tree::parent_map`.
pub(super) fn element_facts(
    v: &Views<'_>,
    order: &[usize],
    parents: &[Option<usize>],
) -> Vec<ElementFact> {
    order
        .iter()
        .take(MAX_ELEMENT_FACTS)
        .map(|&idx| element_fact(v, idx, parents))
        .collect()
}

pub(super) fn element_fact(v: &Views<'_>, idx: usize, parents: &[Option<usize>]) -> ElementFact {
    let doc = v.doc;
    let el = &doc.elements[idx];
    let tag = el.tag_name.to_ascii_lowercase();
    let cs = v.desk.style(idx);
    let mob = v.mob.style(idx);
    let text_chars = own_text_chars(doc, idx);
    let href = el.attr("href").map(|h| resolve_url(v.base, h.trim()));
    let src = match tag.as_str() {
        "img" | "iframe" | "video" | "audio" | "source" => {
            el.attr("src").map(|s| resolve_url(v.base, s.trim()))
        }
        _ => None,
    };
    let background_image = cs
        .get("background-image")
        .and_then(css_url)
        .map(|u| resolve_url(v.base, &u));
    // The computed value: `none` when no rule declares a decoration.
    let text_decoration = cs
        .get("text-decoration-line")
        .or_else(|| cs.get("text-decoration"))
        .unwrap_or("none")
        .to_string();
    let is_input_control = tag == "input"
        && !el
            .attr("type")
            .is_some_and(|t| t.trim().eq_ignore_ascii_case("hidden"));
    let role = el.attr("role").unwrap_or("").trim().to_ascii_lowercase();
    let is_control = matches!(tag.as_str(), "button" | "select" | "textarea")
        || is_input_control
        || WIDGET_ROLES.contains(&role.as_str());
    let (color, background, contrast) = if text_chars > 0 {
        let (fg, bg) = v.colors_of(idx);
        (
            Some(hex_rgb(fg.0, fg.1, fg.2)),
            Some(hex_rgb(bg.0, bg.1, bg.2)),
            Some(f64::from(contrast_ratio(fg, bg))),
        )
    } else {
        (None, None, None)
    };
    ElementFact {
        el_idx: idx,
        selector: css_path(doc, idx),
        id: el.id.clone(),
        classes: el
            .attr("class")
            .map(|c| c.split_ascii_whitespace().map(str::to_string).collect())
            .unwrap_or_default(),
        desktop: v.desk_rects.get(&idx).copied(),
        mobile: v.mob_rects.get(&idx).copied(),
        font_px: Some(cs.font_size_px()),
        font_px_mobile: Some(mob.font_size_px()),
        color,
        background,
        contrast,
        display: cs.get("display").map(str::to_string),
        visibility: cs.get("visibility").map(str::to_string),
        position: cs.get("position").map(str::to_string),
        position_mobile: mob.get("position").map(str::to_string),
        opacity: Some(f64::from(cs.opacity())),
        is_link: tag == "a" && href.is_some(),
        is_control,
        text_chars,
        href,
        src,
        background_image,
        text_decoration: Some(text_decoration),
        font_weight: u16::try_from(cs.font_weight()).ok(),
        parent_idx: parents.get(idx).copied().flatten(),
        snippet: tree::snippet(doc, idx),
        tag,
    }
}
