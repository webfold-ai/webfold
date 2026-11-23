//! The visible content boxes inside the first viewport: text blocks, images and CSS backgrounds. This is
//! the input of a visual-progress model: text paints at first paint (or when its web font arrives), an
//! image when its file arrives.

use super::derived::clipped_area;
use super::elements::Views;
use super::{AboveFoldBlock, Dims, ElementFact};
use crate::css::computed::ComputedStyle;

/// Blocks kept per page.
const MAX_BLOCKS: usize = 200;

/// The above-fold blocks of `facts`, largest first. A block is one candidate per kind an element has:
/// its own text, its `<img>`, or its CSS background. Its area is the element's box clipped to each
/// viewport, zero where the element is hidden (`display:none`, `visibility:hidden`, `opacity:0`).
pub(super) fn above_fold_blocks(
    facts: &[ElementFact],
    v: &Views<'_>,
    dims: Dims,
) -> Vec<AboveFoldBlock> {
    let mut out: Vec<AboveFoldBlock> = Vec::new();
    for f in facts {
        let desk = v.desk.style(f.el_idx);
        let mob = v.mob.style(f.el_idx);
        let area_desktop = if visible(&desk) {
            f.desktop.map_or(0, |r| clipped_area(r, dims.dw, dims.dh))
        } else {
            0
        };
        let area_mobile = if visible(&mob) {
            f.mobile.map_or(0, |r| clipped_area(r, dims.mw, dims.mh))
        } else {
            0
        };
        if area_desktop <= 0 && area_mobile <= 0 {
            continue;
        }
        let mut candidates: Vec<AboveFoldBlock> = Vec::new();
        if f.tag == "img" {
            candidates.push(block(
                f,
                "image",
                f.src.clone(),
                None,
                area_mobile,
                area_desktop,
            ));
        }
        if let Some(bg) = &f.background_image {
            candidates.push(block(
                f,
                "background",
                Some(bg.clone()),
                None,
                area_mobile,
                area_desktop,
            ));
        }
        if f.text_chars > 0 {
            candidates.push(block(
                f,
                "text",
                None,
                first_family(&desk),
                area_mobile,
                area_desktop,
            ));
        }
        out.extend(candidates);
    }
    // Stable sort: equal areas keep document order.
    out.sort_by_key(|b| std::cmp::Reverse(b.area_mobile.max(b.area_desktop)));
    out.truncate(MAX_BLOCKS);
    out
}

fn block(
    f: &ElementFact,
    kind: &'static str,
    src: Option<String>,
    font_family: Option<String>,
    area_mobile: i64,
    area_desktop: i64,
) -> AboveFoldBlock {
    AboveFoldBlock {
        selector: f.selector.clone(),
        kind,
        src,
        area_mobile,
        area_desktop,
        font_family,
    }
}

fn visible(cs: &ComputedStyle) -> bool {
    !cs.display_none() && !cs.visibility_hidden() && cs.opacity() > 0.0
}

/// The first family of the computed `font-family`, quotes removed.
fn first_family(cs: &ComputedStyle) -> Option<String> {
    cs.get("font-family")?
        .split(',')
        .next()
        .map(|s| {
            s.trim()
                .trim_matches(|c| c == '"' || c == '\'')
                .trim()
                .to_string()
        })
        .filter(|s| !s.is_empty())
}
