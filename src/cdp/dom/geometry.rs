//! Layout-backed geometry for the DOM domain: box models, content quads, hit testing, scroll
//! and the "is this element actually rendered" test. Positions come from
//! [`crate::layout::layout_page_with_geometry`]; they are page coordinates, and the CDP
//! methods report them relative to the viewport by subtracting the page's scroll offset.

use super::*;
use crate::dom::{ChildRef, Document};
use crate::layout::ElementRect;

/// Everything geometry queries need for one page at one moment.
pub(in crate::cdp) struct View {
    pub rects: Vec<ElementRect>,
    pub vw: i64,
    pub vh: i64,
    pub scroll_x: i64,
    pub scroll_y: i64,
    /// True content size in CSS px (never smaller than the viewport).
    pub content: (i64, i64),
    /// The (possibly emulated) medium `@media` rules are evaluated against.
    pub media: crate::css::MediaFeatures,
}

impl View {
    pub(in crate::cdp) fn rect(&self, idx: usize) -> Option<ElementRect> {
        self.rects.iter().find(|r| r.el_idx == idx).copied()
    }

    /// Full scrollable extent `(width, height)` of the laid-out content.
    pub(in crate::cdp) fn content_size(&self) -> (i64, i64) {
        self.content
    }
}

/// Lay `doc` out with the same rich layout the screenshots use, so DOM geometry and pixels
/// agree. Falls back to the legacy bitmap-font layout only if no font is available.
pub(in crate::cdp) fn rich_layout(
    doc: &Document,
    vw: i64,
    vh: i64,
) -> (Vec<ElementRect>, (i64, i64)) {
    use crate::layout::{layout_with, LayoutOptions, RichEnv};
    use crate::render::{FontBook, ImageStore, NoImages};
    match FontBook::bundled() {
        Some(book) => {
            let images = NoImages;
            let store = ImageStore::new(&images);
            let env = RichEnv {
                text: book,
                images: &store,
                animation: Default::default(),
                scrollbar_w: 0,
                caret: false,
            };
            let l = layout_with(
                doc,
                &LayoutOptions {
                    viewport_w: vw,
                    viewport_h: vh,
                    rich: Some(&env),
                    extra_sheet: None,
                },
            );
            let content = l.content_size(vw, vh);
            (l.rects, content)
        }
        None => {
            let rects = crate::layout::layout_page_with_geometry(doc, vw, vh).1;
            let w = rects.iter().map(|r| r.x + r.w).max().unwrap_or(0).max(vw);
            let h = rects.iter().map(|r| r.y + r.h).max().unwrap_or(0).max(vh);
            (rects, (w, h))
        }
    }
}

/// Lay the page out and capture its scroll state.
pub(in crate::cdp) async fn view(session: &mut Session, id: u64) -> Result<View, (i64, String)> {
    let (vw, vh) = viewport_size(session, id);
    let (scroll_x, scroll_y) = {
        let st = session.page_state(id);
        (st.scroll_x, st.scroll_y)
    };
    let media = session.page_state(id).emu.media_features(vw, vh);
    let engine = session.engine.lock().await;
    let (rects, content) = engine
        .with_document(id, |doc| {
            let doc = emulation::with_media_applied(doc, &media);
            rich_layout(&doc, vw, vh)
        })
        .ok_or((-32000, "no document".to_string()))?;
    Ok(View {
        rects,
        vw,
        vh,
        scroll_x,
        scroll_y,
        content,
        media,
    })
}

/// The viewport of page `id`: the emulated size, else webfold's default.
pub(in crate::cdp) fn viewport_size(session: &mut Session, id: u64) -> (i64, i64) {
    let st = session.page_state(id);
    match (st.viewport_width, st.viewport_height) {
        (w, h) if w > 0 && h > 0 => (w, h),
        _ => (DEFAULT_VIEWPORT_W, DEFAULT_VIEWPORT_H),
    }
}

/// Inline `style="..."` declaration lookup (`display`, `visibility`, ...), lower-cased.
fn inline_style(doc: &Document, idx: usize, prop: &str) -> Option<String> {
    let style = doc.elements.get(idx)?.attr("style")?;
    style.split(';').find_map(|decl| {
        let (k, v) = decl.split_once(':')?;
        (k.trim().eq_ignore_ascii_case(prop)).then(|| v.trim().to_ascii_lowercase())
    })
}

/// Is the element (and every ancestor) free of `hidden`, `display:none` and
/// `visibility:hidden`? Layout alone cannot say: it paints nothing for a `display:none`
/// subtree only when its stylesheet understands the declaration.
pub(in crate::cdp) fn styled_visible(doc: &Document, idx: usize) -> bool {
    let mut cur = Some(idx);
    while let Some(i) = cur {
        let Some(el) = doc.elements.get(i) else {
            return false;
        };
        if el.attr("hidden").is_some() {
            return false;
        }
        if inline_style(doc, i, "display").as_deref() == Some("none") {
            return false;
        }
        if matches!(
            inline_style(doc, i, "visibility").as_deref(),
            Some("hidden" | "collapse")
        ) {
            return false;
        }
        cur = el.node.parent;
    }
    true
}

/// Does the element (or an ancestor) generate no box at all (`hidden`, inline `display:none`)?
/// `visibility:hidden` still generates a box, so it is not covered here.
pub(in crate::cdp) fn generates_box(doc: &Document, idx: usize) -> bool {
    let mut cur = Some(idx);
    while let Some(i) = cur {
        let Some(el) = doc.elements.get(i) else {
            return false;
        };
        if el.attr("hidden").is_some() || inline_style(doc, i, "display").as_deref() == Some("none")
        {
            return false;
        }
        cur = el.node.parent;
    }
    true
}

/// Does the element take up space on screen? (Playwright's "visible": a non-empty box and no
/// hiding style.)
pub(in crate::cdp) fn is_rendered(doc: &Document, view: &View, idx: usize) -> bool {
    styled_visible(doc, idx) && view.rect(idx).is_some_and(|r| r.w > 0 && r.h > 0)
}

/// A rectangle as the 8-number quad CDP uses (clockwise from the top-left corner).
pub(in crate::cdp) fn quad(x: i64, y: i64, w: i64, h: i64) -> [f64; 8] {
    let (x0, y0, x1, y1) = (x as f64, y as f64, (x + w) as f64, (y + h) as f64);
    [x0, y0, x1, y0, x1, y1, x0, y1]
}

fn shrink(
    r: (i64, i64, i64, i64),
    top: i64,
    right: i64,
    bottom: i64,
    left: i64,
) -> (i64, i64, i64, i64) {
    (
        r.0 + left,
        r.1 + top,
        (r.2 - left - right).max(0),
        (r.3 - top - bottom).max(0),
    )
}

fn px(v: &str) -> Option<i64> {
    v.trim()
        .strip_suffix("px")
        .unwrap_or(v.trim())
        .parse::<f64>()
        .ok()
        .map(|f| f.round() as i64)
}

/// `(top, right, bottom, left)` of a `padding` / `margin` property in px: longhands win over the
/// shorthand; non-px values count as 0.
fn edges(cs: &crate::css::ComputedStyle, prop: &str) -> (i64, i64, i64, i64) {
    let short: Vec<i64> = cs
        .get(prop)
        .map(|v| v.split_whitespace().map(|t| px(t).unwrap_or(0)).collect())
        .unwrap_or_default();
    let base = match short.as_slice() {
        [a] => (*a, *a, *a, *a),
        [a, b] => (*a, *b, *a, *b),
        [a, b, c] => (*a, *b, *c, *b),
        [a, b, c, d] => (*a, *b, *c, *d),
        _ => (0, 0, 0, 0),
    };
    let side = |name: &str, fallback: i64| {
        cs.get(&format!("{prop}-{name}"))
            .and_then(px)
            .unwrap_or(fallback)
    };
    (
        side("top", base.0),
        side("right", base.1),
        side("bottom", base.2),
        side("left", base.3),
    )
}

/// `DOM.getBoxModel` model for element `idx`, viewport-relative.
pub(in crate::cdp) fn box_model(doc: &Document, view: &View, idx: usize) -> Option<Value> {
    let r = view.rect(idx)?;
    if !styled_visible(doc, idx) {
        return None;
    }
    let sheet = crate::css::collect_stylesheet(doc).with_media(view.media);
    let cs = crate::css::computed_style(doc, &sheet, idx);
    let border_w = |side: &str| {
        let style = cs.get(&format!("border-{side}-style")).unwrap_or("none");
        if matches!(style.trim(), "none" | "hidden" | "") {
            0
        } else {
            cs.get(&format!("border-{side}-width"))
                .and_then(px)
                .unwrap_or(0)
        }
    };
    let (bt, br, bb, bl) = (
        border_w("top"),
        border_w("right"),
        border_w("bottom"),
        border_w("left"),
    );
    let (pt, pr, pb, pl) = edges(&cs, "padding");
    let (mt, mr, mb, ml) = edges(&cs, "margin");
    let (ox, oy) = (view.scroll_x, view.scroll_y);
    let border = (r.x - ox, r.y - oy, r.w, r.h);
    let padding = shrink(border, bt, br, bb, bl);
    let content = shrink(padding, pt, pr, pb, pl);
    let margin = (
        border.0 - ml,
        border.1 - mt,
        border.2 + ml + mr,
        border.3 + mt + mb,
    );
    let q = |t: (i64, i64, i64, i64)| quad(t.0, t.1, t.2, t.3);
    Some(json!({
        "content": q(content),
        "padding": q(padding),
        "border": q(border),
        "margin": q(margin),
        "width": border.2,
        "height": border.3,
    }))
}

/// The topmost element under the viewport point `(x, y)`: the smallest laid-out box that
/// contains it, later siblings winning ties. Falls back to the root element when only the page
/// background is hit.
pub(in crate::cdp) fn hit_test(doc: &Document, view: &View, x: f64, y: f64) -> Option<usize> {
    let (px, py) = (x + view.scroll_x as f64, y + view.scroll_y as f64);
    let best = view
        .rects
        .iter()
        .filter(|r| r.w > 0 && r.h > 0)
        .filter(|r| {
            px >= r.x as f64
                && px < (r.x + r.w) as f64
                && py >= r.y as f64
                && py < (r.y + r.h) as f64
        })
        .filter(|r| styled_visible(doc, r.el_idx))
        .min_by_key(|r| (r.w * r.h, std::cmp::Reverse(r.el_idx)))
        .map(|r| r.el_idx);
    best.or(doc.document_element)
}

/// The nearest ancestor-or-self that is an element with a laid-out box.
#[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
pub(in crate::cdp) fn nearest_box(doc: &Document, view: &View, idx: usize) -> Option<usize> {
    let mut cur = Some(idx);
    while let Some(i) = cur {
        if view.rect(i).is_some() {
            return Some(i);
        }
        cur = doc.elements.get(i)?.node.parent;
    }
    None
}

/// Scroll the viewport just enough to show `idx`, centring it when it is not already fully in
/// view. Returns the new offset; the page cannot scroll past its content.
pub(in crate::cdp) fn scroll_target(view: &View, idx: usize) -> Option<(i64, i64)> {
    let r = view.rect(idx)?;
    let (cw, ch) = view.content_size();
    let axis = |pos: i64, len: i64, scroll: i64, vp: i64, content: i64| {
        if pos >= scroll && pos + len <= scroll + vp {
            scroll
        } else {
            (pos + len / 2 - vp / 2).clamp(0, (content - vp).max(0))
        }
    };
    Some((
        axis(r.x, r.w, view.scroll_x, view.vw, cw),
        axis(r.y, r.h, view.scroll_y, view.vh, ch),
    ))
}

/// Number of child nodes (elements and text) of an element, as `childNodeCount` reports.
#[expect(dead_code, reason = "unconnected: see docs/DISCONNECTED-CODE.md")]
pub(in crate::cdp) fn child_count(doc: &Document, idx: usize) -> usize {
    doc.elements.get(idx).map_or(0, |e| e.node.children.len())
}

/// Element children of `idx` in document order.
pub(in crate::cdp) fn element_children(doc: &Document, idx: usize) -> Vec<usize> {
    doc.elements.get(idx).map_or_else(Vec::new, |e| {
        e.node
            .children
            .iter()
            .filter_map(|c| match c {
                ChildRef::Element(i) => Some(*i),
                ChildRef::Text(_) => None,
            })
            .collect()
    })
}
