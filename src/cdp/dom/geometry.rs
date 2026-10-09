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
}

impl View {
    pub(in crate::cdp) fn rect(&self, idx: usize) -> Option<ElementRect> {
        self.rects.iter().find(|r| r.el_idx == idx).copied()
    }

    /// Full scrollable extent `(width, height)` of the laid-out content, never smaller than
    /// the viewport.
    pub(in crate::cdp) fn content_size(&self) -> (i64, i64) {
        let w = self.rects.iter().map(|r| r.x + r.w).max().unwrap_or(0);
        let h = self.rects.iter().map(|r| r.y + r.h).max().unwrap_or(0);
        (w.max(self.vw), h.max(self.vh))
    }
}

/// Lay the page out and capture its scroll state.
pub(in crate::cdp) async fn view(session: &mut Session, id: u64) -> Result<View, (i64, String)> {
    let (vw, vh) = viewport_size(session, id);
    let (scroll_x, scroll_y) = {
        let st = session.page_state(id);
        (st.scroll_x, st.scroll_y)
    };
    let engine = session.engine.lock().await;
    let rects = engine
        .with_document(id, |doc| {
            crate::layout::layout_page_with_geometry(doc, vw, vh).1
        })
        .ok_or((-32000, "no document".to_string()))?;
    Ok(View {
        rects,
        vw,
        vh,
        scroll_x,
        scroll_y,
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

/// `DOM.getBoxModel` model for element `idx`, viewport-relative.
pub(in crate::cdp) fn box_model(doc: &Document, view: &View, idx: usize) -> Option<Value> {
    let r = view.rect(idx)?;
    if !styled_visible(doc, idx) {
        return None;
    }
    let sheet = crate::css::collect_stylesheet(doc);
    let style = crate::layout::resolve_style(doc, idx, &sheet);
    let b = style.border.unwrap_or(0).max(0);
    let pad = |side: Option<i64>| side.unwrap_or(0).max(0);
    let mar = |side: Option<i64>| side.unwrap_or(0).max(0);
    let (ox, oy) = (view.scroll_x, view.scroll_y);
    let border = (r.x - ox, r.y - oy, r.w, r.h);
    let padding = shrink(border, b, b, b, b);
    let content = shrink(
        padding,
        pad(style.padding.top),
        pad(style.padding.right),
        pad(style.padding.bottom),
        pad(style.padding.left),
    );
    let margin = (
        border.0 - mar(style.margin.left),
        border.1 - mar(style.margin.top),
        border.2 + mar(style.margin.left) + mar(style.margin.right),
        border.3 + mar(style.margin.top) + mar(style.margin.bottom),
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
