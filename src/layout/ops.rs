//! The paint-op vocabulary handed from layout to a painter, and the per-element geometry
//! side-channel. Pure data: no pixels, no fonts, no I/O.

use std::collections::HashMap;

/// An explicit RGB color parsed from author CSS (`parse_color`). Unlike the fixed `Ink` roles
/// below, an author's `background-color: #f0f0f0` has no semantic equivalent to map to — it IS
/// already a concrete color — so this is the one place plain RGB data crosses into this
/// otherwise pixel-free module. `cdp.rs` still owns the palette for every other `Ink` variant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u8, pub u8, pub u8);

/// Semantic color role, or an explicit author-specified `Color`. `cdp.rs` maps the fixed roles
/// to its own RGB palette; `Custom` already carries its RGB triple straight through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ink {
    Text,
    Link,
    Paper,
    ControlFill,
    ControlBorder,
    Custom(Color),
    /// An explicit colour with an alpha channel (`rgba()`, `#RRGGBBAA`, `opacity`-free
    /// translucency). Only the rich layout mode emits this.
    Rgba(Color, u8),
}

/// How a border side is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BorderStyle {
    None,
    Solid,
    Dashed,
    Dotted,
}

/// A colour-stop position as written in CSS.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StopPos {
    Auto,
    /// A fraction of the gradient line (`50%` = `0.5`).
    Frac(f32),
    /// A length in CSS px along the gradient line.
    Px(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ColorStop {
    pub color: Color,
    pub alpha: u8,
    pub pos: StopPos,
}

/// How a radial gradient's ending shape is sized.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RadialExtent {
    ClosestSide,
    FarthestSide,
    ClosestCorner,
    FarthestCorner,
}

#[derive(Debug, Clone, PartialEq)]
pub enum GradientKind {
    /// CSS angle in degrees (`0` = towards the top, clockwise), or a corner keyword.
    Linear {
        angle_deg: f32,
        corner: Option<(i8, i8)>,
    },
    Radial {
        circle: bool,
        /// Centre as a fraction of the box (`0.5, 0.5` = centre).
        cx: f32,
        cy: f32,
        extent: RadialExtent,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    pub kind: GradientKind,
    pub stops: Vec<ColorStop>,
    pub repeating: bool,
}

#[derive(Debug, Clone)]
pub enum PaintOp {
    /// One already-wrapped line of text, top-left at (x, y). Bitmap-font (legacy) text.
    Text {
        x: i64,
        y: i64,
        s: String,
        scale: i64,
        ink: Ink,
    },
    FillRect {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        ink: Ink,
        /// `border-radius` in px, `0` = square corners. See `cdp.rs`'s rounded-rect painter.
        radius: i64,
    },
    StrokeRect {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        ink: Ink,
        /// `border-radius` in px, `0` = square corners.
        radius: i64,
    },
    /// Vector-font text (rich layout only). `x` is the pen origin, `baseline` the baseline's
    /// y; `w` is the layout width of the run (used for extents only); `face` indexes the
    /// `FontBook` the layout was measured with.
    Run {
        x: i64,
        baseline: i64,
        w: i64,
        s: String,
        px: i64,
        face: u8,
        ink: Ink,
        letter_spacing: i64,
    },
    /// Per-side borders around the border box `(x, y, w, h)`; sides are `[top, right, bottom,
    /// left]`.
    Border {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
        widths: [i64; 4],
        colors: [Ink; 4],
        styles: [BorderStyle; 4],
    },
    Gradient {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
        gradient: Gradient,
    },
    /// An image painted into the area `(x, y, w, h)` (clipped to its rounded rect). The image
    /// is scaled to `tile` and repeated per `repeat_x`/`repeat_y`.
    Image {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
        src: String,
        tile: (i64, i64, i64, i64),
        repeat_x: bool,
        repeat_y: bool,
        /// Painted when the image cannot be loaded or decoded (a deterministic placeholder).
        alt: bool,
    },
    Shadow {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
        dx: i64,
        dy: i64,
        blur: i64,
        spread: i64,
        ink: Ink,
        inset: bool,
    },
    /// A stroked polyline (checkmarks, chevrons) with round-ish joins, in CSS px.
    Polyline {
        pts: Vec<(f32, f32)>,
        width: f32,
        ink: Ink,
    },
    PushClip {
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
    },
    PopClip,
    /// Everything up to the matching `PopOpacity` is composited as one group at `alpha`/255.
    PushOpacity {
        alpha: u8,
    },
    PopOpacity,
}

/// A per-element bounding rectangle computed during [`super::layout_page_with_geometry`]'s
/// box-model pass, in the same pixel coordinate space `PaintOp` uses (top-left origin, `x`/`y`
/// growing right/down). Keyed by `el_idx` — the element's index into `Document::elements`, the
/// same index every other webfold DOM API (`css::select_first`, `cdp`'s `node_to_element` map,
/// ...) already uses to name an element.
///
/// Serves WCAG 2.1/2.2 SC 2.5.8 Target Size Minimum (is a control's actual rendered hit area
/// big enough), 2.4.11 Focus Not Obscured (does a sticky/fixed element's rect overlap the
/// currently-focused element's rect), and 1.4.10 Reflow (does content still fit without 2D
/// scrolling once `layout_page`/`layout_page_with_geometry` is re-run at a narrow
/// `viewport_w`).
///
/// **Coverage** — not every element gets a rect:
///   - Every `Display::Block` element (div/p/header/nav/li/table/...) gets a rect from its own
///     border box (margin excluded, matching what a real `getBoundingClientRect()` reports).
///   - Every `Display::Replaced` element (`input`/`button`/`select`/`textarea`/`img`) gets a
///     rect from its painted box, wherever it ends up placed inside an inline run.
///   - An inline element that directly wraps text or a replaced child (`a`/`span`/`em`/
///     `strong`/...) gets a rect that is the union of every atom (word or replaced box) placed
///     directly under it — right for an ordinary single-line link, an honest (if loose) bounding
///     box for one that word-wraps across lines, since this engine has no real per-fragment
///     (multi-rect) inline box model.
///   - **Known gap**: only the *innermost* enclosing inline element owns an atom. `<a><b>text
///     </b></a>` — text nested two inline levels deep — attributes its rect to `<b>`, not `<a>`;
///     `<a>` gets no rect at all unless it also has some direct text/replaced child of its own.
///     Real target-size audits on a plain `<a>text</a>` or `<button>` (`Replaced`, never affected
///     by this gap) are unaffected; a link that wraps other inline markup around its whole label
///     is the case this doesn't cover.
///   - An element that never contributes a painted atom (empty, `display:none` subtree, a bare
///     wrapper around only other elements with no direct text) never appears in the map at all —
///     there is nothing to derive a rect from. `<br>` never gets one either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ElementRect {
    pub el_idx: usize,
    pub x: i64,
    pub y: i64,
    pub w: i64,
    pub h: i64,
}

/// Grow (or create) `el_idx`'s entry in `geo` to also cover the box at `(x, y, w, h)` — a plain
/// axis-aligned bounding-box union, so an element whose content spans multiple placements (an
/// inline run wrapped across lines) ends up with one rect covering all of them rather than only
/// the last.
pub(super) fn merge_rect(
    geo: &mut HashMap<usize, ElementRect>,
    el_idx: usize,
    x: i64,
    y: i64,
    w: i64,
    h: i64,
) {
    geo.entry(el_idx)
        .and_modify(|r| {
            let x0 = r.x.min(x);
            let y0 = r.y.min(y);
            let x1 = (r.x + r.w).max(x + w);
            let y1 = (r.y + r.h).max(y + h);
            r.x = x0;
            r.y = y0;
            r.w = x1 - x0;
            r.h = y1 - y0;
        })
        .or_insert(ElementRect { el_idx, x, y, w, h });
}

impl PaintOp {
    pub(super) fn shift(&mut self, dx: i64, dy: i64) {
        match self {
            PaintOp::Text { x, y, .. }
            | PaintOp::FillRect { x, y, .. }
            | PaintOp::StrokeRect { x, y, .. }
            | PaintOp::Border { x, y, .. }
            | PaintOp::Gradient { x, y, .. }
            | PaintOp::Shadow { x, y, .. }
            | PaintOp::PushClip { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
            PaintOp::Run { x, baseline, .. } => {
                *x += dx;
                *baseline += dy;
            }
            PaintOp::Image { x, y, tile, .. } => {
                *x += dx;
                *y += dy;
                tile.0 += dx;
                tile.1 += dy;
            }
            PaintOp::Polyline { pts, .. } => {
                for p in pts {
                    p.0 += dx as f32;
                    p.1 += dy as f32;
                }
            }
            PaintOp::PopClip | PaintOp::PushOpacity { .. } | PaintOp::PopOpacity => {}
        }
    }

    /// The op's own bounding box `(x0, y0, x1, y1)` in CSS px, or `None` for ops without one
    /// (group markers). Shadows include their blur extent. Text uses `text_w` for the
    /// legacy bitmap `Text` op (`glyph advance * chars`).
    pub fn bounds(&self) -> Option<(i64, i64, i64, i64)> {
        match self {
            PaintOp::Text { x, y, s, scale, .. } => {
                let w = s.chars().count() as i64 * 6 * scale;
                Some((*x, *y, x + w, y + 7 * scale))
            }
            PaintOp::FillRect { x, y, w, h, .. }
            | PaintOp::StrokeRect { x, y, w, h, .. }
            | PaintOp::Border { x, y, w, h, .. }
            | PaintOp::Gradient { x, y, w, h, .. }
            | PaintOp::Image { x, y, w, h, .. } => Some((*x, *y, x + w, y + h)),
            PaintOp::PushClip { .. } => None,
            PaintOp::Run {
                x, baseline, w, px, ..
            } => Some((*x, baseline - px, x + w, baseline + px / 4 + 1)),
            PaintOp::Shadow {
                x,
                y,
                w,
                h,
                dx,
                dy,
                blur,
                spread,
                inset,
                ..
            } => {
                if *inset {
                    Some((*x, *y, x + w, y + h))
                } else {
                    let e = spread.max(&0) + blur;
                    Some((x + dx - e, y + dy - e, x + w + dx + e, y + h + dy + e))
                }
            }
            PaintOp::Polyline { pts, width, .. } => {
                let mut b: Option<(f32, f32, f32, f32)> = None;
                for &(px, py) in pts {
                    b = Some(match b {
                        None => (px, py, px, py),
                        Some((a, c, d, e)) => (a.min(px), c.min(py), d.max(px), e.max(py)),
                    });
                }
                b.map(|(a, c, d, e)| {
                    let r = width / 2.0;
                    (
                        (a - r).floor() as i64,
                        (c - r).floor() as i64,
                        (d + r).ceil() as i64,
                        (e + r).ceil() as i64,
                    )
                })
            }
            PaintOp::PopClip | PaintOp::PushOpacity { .. } | PaintOp::PopOpacity => None,
        }
    }
}

/// The bounding extent `(right, bottom)` of everything `ops` paints, honouring `PushClip`
/// regions (content clipped away by `overflow` does not extend the document). Shadows are
/// excluded: like browsers, a shadow does not create scrollable overflow.
pub fn extent(ops: &[PaintOp]) -> (i64, i64) {
    let mut clips: Vec<(i64, i64, i64, i64)> = Vec::new();
    let (mut right, mut bottom) = (0i64, 0i64);
    for op in ops {
        match op {
            PaintOp::PushClip { x, y, w, h, .. } => {
                let mut c = (*x, *y, x + w, y + h);
                if let Some(p) = clips.last() {
                    c = (c.0.max(p.0), c.1.max(p.1), c.2.min(p.2), c.3.min(p.3));
                }
                clips.push(c);
            }
            PaintOp::PopClip => {
                clips.pop();
            }
            PaintOp::Shadow { .. } => {}
            other => {
                if let Some((mut x0, mut y0, mut x1, mut y1)) = other.bounds() {
                    if let Some(c) = clips.last() {
                        x0 = x0.max(c.0);
                        y0 = y0.max(c.1);
                        x1 = x1.min(c.2);
                        y1 = y1.min(c.3);
                    }
                    if x1 > x0 && y1 > y0 {
                        right = right.max(x1);
                        bottom = bottom.max(y1);
                    }
                }
            }
        }
    }
    (right, bottom)
}
