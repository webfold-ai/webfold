//! Box helpers for the rich-mode layout tests (flex in `tests.rs`, grid in `tests/grid.rs`).

use super::*;
use crate::headless::build_dom_tree;

/// Border boxes of every element of `html`, laid out in rich mode at 800x600.
pub(super) fn rich_rects(html: &str) -> Vec<ElementRect> {
    let doc = build_dom_tree(html, "http://test/");
    let book = crate::render::FontBook::bundled().expect("bundled fonts");
    let env = RichEnv {
        text: book,
        images: &NoImageSizes,
        animation: AnimationMode::default(),
        scrollbar_w: 0,
        caret: false,
    };
    layout_with(
        &doc,
        &LayoutOptions {
            viewport_w: 800,
            viewport_h: 600,
            rich: Some(&env),
            extra_sheet: None,
        },
    )
    .rects
}

/// `(x, y, w, h)` of the `n`th element of `tag` in document order.
pub(super) fn rich_box(
    rects: &[ElementRect],
    doc_html: &str,
    tag: &str,
    n: usize,
) -> (i64, i64, i64, i64) {
    let doc = build_dom_tree(doc_html, "http://test/");
    let idx = doc.get_elements_by_tag_name(tag)[n];
    let r = rects
        .iter()
        .find(|r| r.el_idx == idx)
        .unwrap_or_else(|| panic!("no rect for <{tag}> #{n}"));
    (r.x, r.y, r.w, r.h)
}
