//! webfold layout — a minimal, real block box-model + inline text-flow engine
//! used to rasterize screenshots (`cdp::page_capture_screenshot`).
//!
//! webfold **does** have a real CSS cascade and selector matcher now — `crate::css`. Geometry
//! comes from three sources, in increasing precedence: (1) a tiny built-in "user-agent
//! stylesheet" keyed on tag name — the handful of margin/padding defaults every browser applies
//! before any author CSS runs; (2) every `<style>` block in the document, parsed by `css` into a
//! `Stylesheet` and matched against each element via the real cascade (selector matching +
//! CSS-spec specificity + source-order tiebreak — see `css`'s module doc for exactly which
//! selector subset and at-rules are and aren't supported); and (3) the element's own inline
//! `style="..."` attribute, which always wins over (2) regardless of specificity, per spec.
//! `resolve_style` is where all three come together into one `BoxStyle`; `apply_declaration` is
//! the single place a `property: value` pair — from either a `<style>` rule or an inline
//! attribute — turns into a `BoxStyle` field, so cascade and inline styling can never drift into
//! two different parsers understanding two different property sets.
//!
//! The property set itself is unchanged from before the cascade existed: `width`/`height`/
//! `margin*`/`padding*`/`border`/`background`/`color`/`border-color`/`border-radius`/`position`/
//! `top`/`left`/`font-size`, `px` units only (plus the keyword `auto` for `margin-left`/
//! `margin-right`). Box-sizing is always content-box. That's enough for real per-element
//! width/height/x/y — not a fixed-height row per element — and for text to wrap at an actual
//! container width instead of rendering as one unbroken line per element.
//!
//! Two passes, cleanly separated: `layout_page` parses the cascade once and walks the DOM once,
//! producing a flat `Vec<PaintOp>` — pure geometry + text content + semantic ink roles, no
//! pixels, no font table, no RGB values. `cdp.rs` turns those into actual pixels on its `Canvas`
//! using its own bitmap font and color palette, so this module stays dependency-free like the
//! rest of webfold.
//!
//! Two capabilities layered onto the original box model:
//!   - **Horizontal centering via `margin: auto`.** `margin-left: auto` and/or
//!     `margin-right: auto` (including via the `margin` shorthand, e.g.
//!     `margin: 0 auto`) on a block element **with an explicit `width`**
//!     divide the containing block's leftover horizontal space between
//!     whichever side(s) are `auto` — both auto splits it evenly (real
//!     centering), one auto pushes the box to the opposite edge. This is the
//!     same block-width algorithm a real browser uses (CSS 2.1 §10.3.3). It
//!     applies to normal-flow blocks only: the children of a flex container
//!     are sized and placed by `flex.rs`. There is still no vertical
//!     centering (real CSS doesn't give normal-flow blocks that either — auto
//!     top/bottom margins compute to `0`). Without an explicit `width` a
//!     block already fills the containing block, so per the same algorithm
//!     `auto` margins resolve to `0` there too — nothing to center.
//!   - **CSS-driven font size.** `font-size: <px>` on a block element
//!     converts to an integer scale factor for the fixed 5×7 bitmap glyph
//!     cell (`font_scale_from_px`) and overrides that element's tag-based
//!     default (`font_scale`) for its own directly-rendered text and its
//!     descendant inline content/replaced boxes. Like margin/padding/border,
//!     this is a block-level-only hook — an inline element's own `style` is
//!     never parsed (see §5), so a `<span style="font-size:...">` still has
//!     no effect; wrap it in a block if it needs a different size.
//!
//! **Real color, on top of the same block-level hook.** `background` /
//! `background-color` (fill), `color` (text ink), and `border-color` all
//! parse an actual color — hex (`#RGB`/`#RRGGBB`), `rgb(r,g,b)`, or a common
//! CSS named color (`parse_color`) — and flow into the paint ops as
//! `Ink::Custom(Color)` rather than one of the fixed semantic roles. Same
//! block-level-only scope as `font-size`: `color` set on a block colors that
//! block's own text and its inline descendants (not nested block children,
//! which parse their own style independently); `background`/`border-color`
//! color that block's own fill/outline. `<input>`/`<button>`/`<img>` (the
//! "replaced" leaves, §4) are the one exception that already parses its own
//! `style` (`img` always did, for `width`/`height`) — extended here to also
//! read its own background/border-color/color/border-radius, so a styled
//! button doesn't need a wrapper `div` just to get a fill or accent color.
//! **`border-radius: <px>`** (single uniform value only — no per-corner
//! syntax) rounds a box's background/border paint; see `cdp.rs` for how the
//! corner rounding is actually rasterized (this module only carries the
//! radius as geometry, same "no pixels" split as everything else here).
//!
//! **Rich mode.** `layout_with(doc, &LayoutOptions { rich: Some(env), .. })` runs the same walk
//! with a real UA stylesheet (em-based margins, heading sizes), `em`/`rem`/`%` lengths,
//! inherited text properties, vector-font text measured through [`TextMeasure`], backgrounds
//! (colour, gradients, images), per-side borders, shadows, `opacity`, `overflow` clips,
//! `z-index` stacking, `position: relative|absolute|fixed`, inline-blocks and form controls,
//! and returns the true content extent. It is for `render::render_page`; the legacy mode
//! described below is untouched and still feeds the a11y geometry checks. See
//! `docs/RENDER.md` for the covered and uncovered CSS.
//!
//! Known simplifications of the **legacy** mode (see also `cdp.rs`'s screenshot section):
//!   - `position: absolute` falls back to static flow (no out-of-flow
//!     placement/containing-block resolution); `position: relative` applies
//!     `top`/`left` as a paint-time offset, which is the one part of the spec
//!     this subset does implement.
//!   - The DOM builder (`headless::build_dom_tree`) trims every text node and
//!     records the source white space beside it (`Node::space_before`).
//!     `ensure_boundary_space` puts one space at an element/text boundary only
//!     where the source had white space there, so `<b>Warning</b>:` has none.
//!     Under a value that keeps spaces or segment breaks (`pre`, `pre-wrap`,
//!     `pre-line`, `break-spaces`), the whitespace-only text dropped before a node
//!     (`Node::ws_before`) is laid out as source text instead (`element_boundary`).
//!   - No image decoding: an `<img>` with declared `width`/`height` paints a
//!     sized placeholder box; without declared dimensions it contributes a
//!     zero-size box rather than an invented one.
//!   - No `background-image`/gradients — `background`/`background-color`
//!     resolve to a solid fill only; a non-color `background` value (a URL,
//!     a gradient function, ...) is silently ignored, same as any other
//!     unsupported declaration.
//!   - The cascade's own cuts live in `crate::css`'s module doc (pseudo-classes, attribute
//!     selectors, sibling combinators, `@media`/other at-rules, external `<link>` stylesheets,
//!     `!important` precedence) — this module just consumes whatever `css::cascade_declarations`
//!     hands it, so it inherits that scope as-is.

use crate::dom::{ChildRef, Document};
use std::collections::HashMap;
use std::rc::Rc;

mod bidi;
mod colors;
mod controls;
mod cx;
mod flex;
mod float;
mod grid;
mod inline;
mod linebreak;
mod ops;
mod rich;
mod style;
mod text;

pub use ops::{
    extent, BorderStyle, Color, ColorStop, ElementRect, Gradient, GradientKind, Ink, PaintOp,
    RadialExtent, StopPos,
};
pub use rich::{
    Align, BgImage, BgLayer, BgPos, BgSize, Len, LineHeight, ListStyle, ObjectFit, Overflow,
    Position, RichStyle, ShadowSpec, TextTransform, WhiteSpace,
};
pub use style::{
    parse_color, parse_color_rgba, parse_style, resolve_style, with_focus, BoxStyle, Edge, LenCtx,
};
pub use text::{AnimationMode, ImageSizer, Inh, NoImageSizes, RichEnv, RunInfo, TextMeasure};

use inline::*;
use ops::merge_rect;
use rich::{apply_rich, resolve_font_px, AnimFill};
use style::{apply_declaration, split_declarations};
use text::{alpha_marker, measure_run, roman_marker, transform_text};

// ─────────────────────────────────────────────────────────────────────────────
// §1. PUBLIC ENTRY POINTS
// ─────────────────────────────────────────────────────────────────────────────

/// Input to [`layout_with`].
pub struct LayoutOptions<'a> {
    pub viewport_w: i64,
    pub viewport_h: i64,
    /// `None` = the legacy bitmap-font mode (what `layout_page` has always done). `Some` = the
    /// rich mode: vector text, real UA stylesheet, backgrounds, borders, shadows, ...
    pub rich: Option<&'a RichEnv<'a>>,
    /// An extra author stylesheet (e.g. a fetched `<link rel=stylesheet>`) that sorts *before*
    /// the document's own `<style>` blocks.
    pub extra_sheet: Option<&'a crate::css::Stylesheet>,
}

/// Result of [`layout_with`].
#[derive(Debug, Clone)]
pub struct Layout {
    pub ops: Vec<PaintOp>,
    pub rects: Vec<ElementRect>,
    /// Bounding extent `(right, bottom)` of everything painted, honouring `overflow` clips,
    /// in CSS px. See [`extent`].
    pub extent: (i64, i64),
    /// Height of the root element's margin box (so trailing body margins count as content).
    pub root_height: i64,
    /// Root/body background colour that paints the whole canvas (CSS background propagation).
    pub canvas_bg: Option<(Color, u8)>,
}

impl Layout {
    /// True document content size in CSS px: the larger of the painted extent and the root
    /// margin box, never smaller than the viewport (a short page still scrolls 0px).
    pub fn content_size(&self, viewport_w: i64, viewport_h: i64) -> (i64, i64) {
        (
            self.extent.0.max(viewport_w),
            self.extent.1.max(self.root_height).max(viewport_h),
        )
    }
}

/// Lay out the whole page starting at the document's root element, within a
/// `viewport_w`-wide canvas. Returns paint ops in document order. `viewport_h`
/// isn't needed for layout itself — the painter clips anything outside the
/// canvas — but is accepted for symmetry with the caller's clip rect.
///
/// The document's `<style>` blocks as one stylesheet that keeps `!important` and `url(...;...)`
/// values intact (what [`resolve_style`] and the layout use). Prefer this over
/// `css::collect_stylesheet` when the result feeds [`resolve_style`]: that function has already
/// dropped each declaration's `!important`, so an author `!important` rule could not beat an
/// inline declaration.
pub fn collect_stylesheet(doc: &Document) -> crate::css::Stylesheet {
    cx::rich_stylesheet(doc)
}

/// The CSS cascade (every `<style>` block in `doc`, see `css::collect_stylesheet`) is parsed
/// exactly once here and threaded down through the whole recursive layout, rather than
/// re-parsed per element.
pub fn layout_page(doc: &Document, viewport_w: i64, viewport_h: i64) -> Vec<PaintOp> {
    layout_page_with_geometry(doc, viewport_w, viewport_h).0
}

/// Same box-model pass as [`layout_page`], additionally returning every element's rendered
/// bounding rectangle (see [`ElementRect`] for exactly which elements get one and why). This is
/// the geometry source for a11y checks that need real rendered position/size — target size,
/// focus-obscured overlap, reflow — rather than just static markup. Runs the identical layout
/// algorithm as `layout_page` (same cascade parse, same recursive walk); the two differ only in
/// whether the caller wants the geometry side-channel, so `layout_page` is a thin wrapper over
/// this that discards it.
pub fn layout_page_with_geometry(
    doc: &Document,
    viewport_w: i64,
    viewport_h: i64,
) -> (Vec<PaintOp>, Vec<ElementRect>) {
    let l = layout_with(
        doc,
        &LayoutOptions {
            viewport_w,
            viewport_h,
            rich: None,
            extra_sheet: None,
        },
    );
    (l.ops, l.rects)
}

/// The legacy layout plus the document's true content size `(width, height)` in CSS px
/// (viewport-floored). This is what `Page.getLayoutMetrics` should report as `contentSize`
/// for the legacy (bitmap-font) geometry; the rich renderer reports its own through
/// `render::render_page`.
pub fn layout_content_size(doc: &Document, viewport_w: i64, viewport_h: i64) -> (i64, i64) {
    layout_with(
        doc,
        &LayoutOptions {
            viewport_w,
            viewport_h,
            rich: None,
            extra_sheet: None,
        },
    )
    .content_size(viewport_w, viewport_h)
}

/// The full layout entry point: legacy or rich mode, with geometry, content extent and the
/// propagated canvas background.
pub fn layout_with(doc: &Document, opts: &LayoutOptions<'_>) -> Layout {
    let mut cx = Cx::new(doc, opts);
    let mut root_height = 0;
    let mut canvas_bg = None;
    if let Some(root) = doc.document_element {
        if cx.rich.is_some() {
            if let Some((bg, el)) = cx.canvas_background(root) {
                canvas_bg = Some(bg);
                cx.propagate_el = Some(el);
            }
        }
        cx.frames.push(Frame {
            deferred: Vec::new(),
            positioned: true,
            rect: (0, 0, opts.viewport_w, opts.viewport_h),
        });
        cx.z_stack.push(Vec::new());
        cx.ext_stack.push((0, 0));
        let inh = Inh::default();
        root_height = layout_block(&mut cx, root, 0, 0, opts.viewport_w, &inh);
        // Absolutely positioned descendants of the initial containing block, then the root
        // stacking context's z-ordered items.
        if let Some(f) = cx.frames.pop() {
            cx.layout_deferred(f, &inh);
        }
        let z = cx.z_stack.pop().unwrap_or_default();
        cx.splice_z(z, None);
    }
    paint_focus_outline(&mut cx, opts.viewport_w);
    let mut rects: Vec<ElementRect> = cx.geo.into_values().collect();
    rects.sort_by_key(|r| r.el_idx);
    let (tr, tb) = cx.ext_stack.pop().unwrap_or((0, 0));
    let (or, ob) = extent(&cx.ops);
    let ext = (or.max(tr), ob.max(tb));
    Layout {
        ops: cx.ops,
        rects,
        extent: ext,
        root_height,
        canvas_bg,
    }
}

/// The outline to draw around the border box `(x, y, w, h)` of an element: the page's own `outline`, else, for the focused
/// element, the user-agent ring (Chrome draws a dark 2px one on a focused element the page left unstyled). An outline sits
/// outside the border edge and takes no space.
pub(crate) fn outline_op(
    rich: &RichStyle,
    style: &BoxStyle,
    own: &Inh,
    focused: bool,
    (x, y, w, h): (i64, i64, i64, i64),
) -> Option<PaintOp> {
    let (width, color, offset) = match rich.outline {
        Some(o) => (o.width, o.color, o.offset),
        None if focused => (2, Some((Color(16, 16, 16), 255)), 0),
        None => return None,
    };
    if width <= 0 {
        return None;
    }
    let ink = match color {
        Some((c, 255)) => Ink::Custom(c),
        Some((c, a)) => Ink::Rgba(c, a),
        None => own.ink(),
    };
    let grow = width + offset;
    let radius = box_radius(style, rich, w, h);
    Some(PaintOp::Border {
        x: x - grow,
        y: y - grow,
        w: w + 2 * grow,
        h: h + 2 * grow,
        radius: if radius > 0 { radius + grow } else { 0 },
        widths: [width; 4],
        colors: [ink; 4],
        styles: [BorderStyle::Solid; 4],
    })
}

/// The focused element's ring, for the kinds of box that do not paint their own outline (inline elements). Added once the
/// layout is done, around the element's final rectangle (for an inline element, the union of its fragments).
fn paint_focus_outline(cx: &mut Cx, viewport_w: i64) {
    if cx.rich.is_none() {
        return;
    }
    let Some(f) = style::focused_element() else {
        return;
    };
    if cx.outlined.contains(&f) {
        return;
    }
    let Some(rect) = cx.geo.get(&f).copied() else {
        return;
    };
    let res = cx.resolve(f, viewport_w, &Inh::default());
    if res.own.hidden {
        return;
    }
    if let Some(op) = outline_op(
        &res.rich,
        &res.style,
        &res.own,
        true,
        (rect.x, rect.y, rect.w, rect.h),
    ) {
        cx.ops.push(op);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. DISPLAY — tag → CSS default `display`.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Display {
    /// Not rendered, and its subtree is never visited (script/style/head/...).
    None,
    Block,
    Inline,
    /// A leaf with its own intrinsic box: input/button/select/textarea/img.
    Replaced,
}

pub fn display_for(tag: &str) -> Display {
    match tag {
        "script" | "style" | "head" | "title" | "meta" | "link" | "noscript" | "template" => {
            Display::None
        }
        "input" | "button" | "select" | "textarea" | "img" => Display::Replaced,
        "html" | "body" | "div" | "p" | "ul" | "ol" | "li" | "table" | "tr" | "td" | "th"
        | "thead" | "tbody" | "tfoot" | "form" | "header" | "footer" | "nav" | "section"
        | "article" | "aside" | "main" | "blockquote" | "pre" | "h1" | "h2" | "h3" | "h4"
        | "h5" | "h6" | "hr" | "fieldset" | "figure" | "figcaption" | "address" | "dl" | "dt"
        | "dd" | "details" | "summary" => Display::Block,
        _ => Display::Inline,
    }
}

/// Rich mode's default display: the legacy table plus the block-level tags it never knew.
fn display_rich(tag: &str) -> Display {
    match tag {
        "center" | "legend" | "menu" | "dir" | "optgroup" | "caption" | "colgroup" | "col" => {
            Display::Block
        }
        "option" | "datalist" | "area" | "base" | "param" | "track" | "source" | "dialog" => {
            Display::None
        }
        "video" | "audio" | "canvas" | "iframe" | "object" | "embed" | "svg" => Display::Replaced,
        t => display_for(t),
    }
}

/// Simplified UA-stylesheet vertical rhythm — not pixel-matched to any real
/// browser, just enough that block children actually stack with sensible gaps
/// instead of every element touching the next.
fn ua_margin(tag: &str) -> (i64, i64, i64, i64) {
    match tag {
        "body" => (8, 8, 8, 8),
        "h1" => (10, 0, 10, 0),
        "h2" => (9, 0, 9, 0),
        "h3" | "h4" => (8, 0, 8, 0),
        "h5" | "h6" => (7, 0, 7, 0),
        "p" | "ul" | "ol" | "blockquote" | "pre" | "figure" | "dl" | "table" | "hr" => (8, 0, 8, 0),
        _ => (0, 0, 0, 0),
    }
}

fn ua_padding(tag: &str) -> (i64, i64, i64, i64) {
    match tag {
        "ul" | "ol" => (0, 0, 0, 20),
        "blockquote" => (0, 16, 0, 16),
        _ => (0, 0, 0, 0),
    }
}

fn font_scale(tag: &str) -> i64 {
    match tag {
        "h1" => 3,
        _ => 2,
    }
}

/// Convert a CSS `font-size` in `px` to an integer scale factor for the bitmap font. Each glyph's
/// fixed cell is `GLYPH_HEIGHT_UNITS` (7) px tall before scaling, so `px / 7` rounded to the
/// nearest integer is the scale that makes the rendered glyph height land closest to the
/// requested size — there's no sub-pixel or vector rendering to do better than that. Always at
/// least `1` (an unreadable 0x scale would silently disappear the text, which is worse than
/// rendering it slightly larger than a very small `font-size` asked for).
fn font_scale_from_px(px: i64) -> i64 {
    ((px as f64 / GLYPH_HEIGHT_UNITS as f64).round() as i64).max(1)
}

/// The scale actually used for an element's own text and its inline descendants: an explicit CSS
/// `font-size` (via `font_scale_from_px`) overrides the tag-based UA default (`font_scale`) when
/// present; otherwise tag name still decides, exactly as before this feature existed.
fn effective_font_scale(tag: &str, font_size_px: Option<i64>) -> i64 {
    font_size_px
        .map(font_scale_from_px)
        .unwrap_or_else(|| font_scale(tag))
}

/// Matches the bitmap font in `cdp.rs`: each glyph is a 5-wide cell plus a
/// 1-unit gap, scaled by the block's font scale. `cdp.rs`'s `Canvas::text`
/// reads this same constant for its per-glyph advance, so the two can never
/// drift out of sync the way two independently hardcoded magic numbers could.
pub const GLYPH_ADVANCE_UNITS: i64 = 6;
pub const GLYPH_HEIGHT_UNITS: i64 = 7;
/// Vertical gap below a text line — matches the original renderer's
/// `row_h = 5*scale + 6`.
const LINE_GAP: i64 = 6;

fn glyph_advance(scale: i64) -> i64 {
    GLYPH_ADVANCE_UNITS * scale
}

fn text_width(s: &str, scale: i64) -> i64 {
    s.chars().count() as i64 * glyph_advance(scale)
}

/// Border-box size of a form control (`button`/`input`/`select`/`textarea`). `intrinsic_*` is the
/// size the control has when nothing is declared; each axis keeps it exactly unless
/// `width`/`min-width`/`max-width` (resp. height) is declared, in which case the declared value
/// is resolved like a block's (`apply_axis`: `box-sizing` aware, padding + border added around a
/// content-box value). HTML defines `width`/`height` attributes only for `<input type=image>`
/// (`<img>` has its own arm), so only that case reads them, with CSS taking precedence.
fn control_size(
    el: &crate::dom::Element,
    style: &BoxStyle,
    tag: &str,
    intrinsic_w: i64,
    intrinsic_h: i64,
) -> (i64, i64) {
    let (pt, pr, pb, pl) = style.padding.resolve(ua_padding(tag));
    let bd = style.border.unwrap_or(0);
    control_size_with(
        el,
        style,
        tag,
        (pl + pr + 2 * bd, pt + pb + 2 * bd),
        intrinsic_w,
        intrinsic_h,
    )
}

/// [`control_size`] with the padding + border extras supplied by the caller (rich mode has
/// per-side borders).
fn control_size_with(
    el: &crate::dom::Element,
    style: &BoxStyle,
    tag: &str,
    extras: (i64, i64),
    intrinsic_w: i64,
    intrinsic_h: i64,
) -> (i64, i64) {
    let (extra_w, extra_h) = extras;
    let attr = |name: &str| -> Option<i64> {
        if tag == "input"
            && el
                .attr("type")
                .is_some_and(|t| t.eq_ignore_ascii_case("image"))
        {
            el.attr(name)
                .and_then(|v| v.trim().parse::<i64>().ok())
                .filter(|v| *v > 0)
        } else {
            None
        }
    };
    let decl_w = style.width.or_else(|| attr("width"));
    let decl_h = style.height.or_else(|| attr("height"));
    let axis =
        |declared: Option<i64>, min: Option<i64>, max: Option<i64>, extra: i64, intrinsic: i64| {
            if declared.is_none() && min.is_none() && max.is_none() {
                return intrinsic;
            }
            apply_axis(
                declared,
                min,
                max,
                extra,
                style.border_box,
                (intrinsic - extra).max(0),
            ) + extra
        };
    (
        axis(
            decl_w,
            style.min_width,
            style.max_width,
            extra_w,
            intrinsic_w,
        ),
        axis(
            decl_h,
            style.min_height,
            style.max_height,
            extra_h,
            intrinsic_h,
        ),
    )
}

/// Resolve one box axis (width or height) to a content-box size. `declared`/`min`/`max` are the
/// CSS values as written; with `box-sizing: border-box` they include `extra` (padding + border
/// on that axis) and are converted to content-box first. `natural` is what the axis is when
/// nothing is declared (fill for a block, intrinsic size for a replaced control). Per CSS 2.1
/// §10.4 `min` wins over `max`.
fn apply_axis(
    declared: Option<i64>,
    min: Option<i64>,
    max: Option<i64>,
    extra: i64,
    border_box: bool,
    natural: i64,
) -> i64 {
    let conv = |v: i64| {
        if border_box {
            (v - extra).max(0)
        } else {
            v.max(0)
        }
    };
    let mut v = declared.map(conv).unwrap_or(natural);
    if let Some(m) = max {
        v = v.min(conv(m));
    }
    if let Some(m) = min {
        v = v.max(conv(m));
    }
    v
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. LAYOUT CONTEXT
// ─────────────────────────────────────────────────────────────────────────────

/// A fully resolved element style (cascade + inline + UA + animation end state).
#[derive(Debug)]
struct Resolved {
    style: BoxStyle,
    rich: RichStyle,
    /// This element's inherited text properties (what its children inherit).
    own: Inh,
    display: Display,
}

/// Where absolutely positioned descendants get laid out once their containing block's size is
/// known.
struct Frame {
    deferred: Vec<Deferred>,
    /// `false` for placeholder frames (non-positioned elements never push one).
    positioned: bool,
    /// Containing block `(x, y, w, h)`; only the root frame has it up front.
    rect: (i64, i64, i64, i64),
}

struct Deferred {
    idx: usize,
    static_x: i64,
    static_y: i64,
    inh: Inh,
}

type ZItem = (i32, usize, Vec<PaintOp>);

struct Cx<'a> {
    doc: &'a Document,
    sheet: style::LayoutSheet,
    viewport: (i64, i64),
    rich: Option<&'a RichEnv<'a>>,
    ops: Vec<PaintOp>,
    geo: HashMap<usize, ElementRect>,
    /// Elements whose outline (or focus ring) a box painter has already drawn.
    outlined: std::collections::HashSet<usize>,
    cache: HashMap<(usize, i64), Rc<Resolved>>,
    keyframes: HashMap<String, (Vec<(String, String)>, Vec<(String, String)>)>,
    frames: Vec<Frame>,
    z_stack: Vec<Vec<ZItem>>,
    z_seq: usize,
    lists: Vec<ListState>,
    /// The width `%` lengths of inline children resolve against.
    inline_w: i64,
    /// The element whose solid background was propagated to the canvas.
    propagate_el: Option<usize>,
    /// Widest line placed since the counter was last reset (shrink-to-fit measurement).
    max_line: i64,
    /// Right edge of the widest box with a declared or forced width, relative to the origin of
    /// the measurement (see `flex::probe`).
    max_fixed: i64,
    /// Forced content size `(width, height)` of flex items and flex containers, keyed by
    /// element (see `flex::with_force`).
    flex_force: HashMap<usize, (Option<i64>, Option<i64>)>,
    /// The box being measured by `flex::probe_item`. Its own width does not count toward its
    /// intrinsic size, only the widths of its descendants do.
    measure_root: Option<usize>,
    /// Baseline of the most recently placed line (absolute y), for inline-block baselines.
    last_baseline: Option<i64>,
    /// Per-block accumulators of the right/bottom extent of descendant boxes (scrollable
    /// overflow), clamped by `overflow` clips as blocks finish.
    ext_stack: Vec<(i64, i64)>,
    /// Block formatting contexts in scope, innermost last (see `float`): each holds the floats of
    /// its context. Pushed by the boxes that establish one (`float::Bfc`).
    bfcs: Vec<float::Bfc>,
    /// Boxes that are items of a flex or grid container (see `flex::collect_items`). Each
    /// establishes a block formatting context (CSS Flexbox 4, Grid 6).
    flex_grid_items: std::collections::HashSet<usize>,
}

#[derive(Clone)]
struct ListState {
    ordered: bool,
    next: i64,
    reversed: bool,
}

// ─────────────────────────────────────────────────────────────────────────────
// §4. INLINE FORMATTING CONTEXT — word-wrap + inline-level flow.
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone)]
struct Word {
    s: String,
    ink: Ink,
    /// Legacy bitmap scale (unused in rich mode).
    scale: i64,
    /// The innermost enclosing `Display::Inline` element's index, if this word sits inside one
    /// (`<a>`/`<span>`/...) — `None` for a block element's own direct text. Consumed by
    /// `layout_inline` to build [`ElementRect`]s for inline elements; see that struct's doc
    /// comment for exactly which inline elements do/don't end up with a rect.
    owner: Option<usize>,
    /// Rich-mode measurements; `None` in legacy mode.
    rt: Option<RunInfo>,
    /// The boxes the word sits in, for the `white-space` that governs its opportunities.
    path: BoxChain,
}

/// The `white-space` of each box around an inline atom, from the block outward, each with the
/// element it belongs to. A soft wrap opportunity takes the value of the innermost box holding
/// both characters on either side of it (CSS Text 3 section 5.1), so each atom keeps its chain.
pub(super) type BoxChain = Rc<Vec<(usize, WhiteSpace)>>;

/// The `white-space` of the box that contains an atom (the innermost one of its chain).
pub(super) fn box_ws(chain: &BoxChain) -> WhiteSpace {
    chain.last().map_or(WhiteSpace::Normal, |&(_, ws)| ws)
}

/// The `white-space` that governs the opportunity between two atoms: the innermost box both sit
/// in, which is the common prefix of their chains.
pub(super) fn governing_ws(left: &BoxChain, right: &BoxChain) -> WhiteSpace {
    let mut ws = WhiteSpace::Normal;
    for (l, r) in left.iter().zip(right.iter()) {
        if l.0 != r.0 {
            break;
        }
        ws = l.1;
    }
    ws
}

/// `chain` with the box of element `el`, whose `white-space` is `ws`, pushed innermost.
pub(super) fn push_box(chain: &BoxChain, el: usize, ws: WhiteSpace) -> BoxChain {
    let mut v: Vec<(usize, WhiteSpace)> = chain.as_ref().clone();
    v.push((el, ws));
    Rc::new(v)
}

#[derive(Debug, Clone)]
enum InlineAtom {
    Word(Word),
    Space {
        scale: i64,
        rt: Option<RunInfo>,
        ink: Ink,
        /// The boxes the space sits in: its own box gives `white-space` for the opportunity
        /// after it.
        path: BoxChain,
    },
    /// A forced line break; the payload is the rich-mode height of a blank line it ends.
    Break(i64),
    Replaced(ReplacedBox),
    /// An `inline-block` laid out as one atom (ops relative to its margin-box origin).
    Box(Box<BoxAtom>),
}

/// A pre-laid-out `inline-block`: margin-box size, baseline offset, paint ops and geometry
/// relative to its top-left.
#[derive(Debug, Clone)]
struct BoxAtom {
    w: i64,
    h: i64,
    base_off: i64,
    ops: Vec<PaintOp>,
    rects: Vec<ElementRect>,
    /// The boxes the atomic inline sits in.
    path: BoxChain,
}

#[derive(Debug, Clone)]
struct ReplacedBox {
    w: i64,
    h: i64,
    kind: ReplacedKind,
    style: ReplacedStyle,
    /// This replaced element's own index — `Some` in every real case (the element existed to be
    /// laid out at all); `None` only for the zero-size placeholder built when `doc.elements.get`
    /// already failed upstream. Recorded into the geometry map by `layout_inline`.
    el_idx: Option<usize>,
    /// Rich mode: how this box paints and where its baseline sits.
    rich: Option<controls::RichReplaced>,
    /// The boxes the replaced element sits in.
    path: BoxChain,
}

#[derive(Debug, Clone)]
enum ReplacedKind {
    Input { value: String },
    Button { text: String, scale: i64 },
    Image,
}

/// Color/radius overrides for a replaced box's own `style="..."` attribute — the one place a
/// non-block element's inline style is read at all (see the module doc comment: `img` already
/// parsed its own style for `width`/`height`; this extends the same one-off carve-out to
/// `background`/`border-color`/`color`/`border-radius` so a styled `<button>` doesn't need a
/// wrapper `<div>` just to get a fill or accent color). `Default` = "no override, use the UA
/// role" for every field.
#[derive(Debug, Clone, Copy, Default)]
struct ReplacedStyle {
    bg: Option<Color>,
    border_color: Option<Color>,
    text_color: Option<Color>,
    radius: i64,
}

impl ReplacedStyle {
    fn from_box_style(s: &BoxStyle) -> Self {
        Self {
            bg: s.background,
            border_color: s.border_color,
            text_color: s.text_color,
            radius: s.border_radius,
        }
    }
}

/// Text properties for the run being collected: the legacy `(ink, scale)` pair, and (rich
/// mode) the inherited properties.
#[derive(Clone)]
struct TextCtx {
    inh: Inh,
    ink: Ink,
    scale: i64,
    /// The boxes the text sits in (see [`BoxChain`]).
    chain: BoxChain,
}

impl TextCtx {
    fn space_atom(&self, cx: &Cx) -> InlineAtom {
        match cx.rich {
            Some(env) => InlineAtom::Space {
                scale: 0,
                rt: Some(measure_run(env, &self.inh, " ")),
                ink: self.inh.ink(),
                path: self.chain.clone(),
            },
            None => InlineAtom::Space {
                scale: self.scale,
                rt: None,
                ink: self.ink,
                path: self.chain.clone(),
            },
        }
    }

    fn break_atom(&self, cx: &Cx) -> InlineAtom {
        match cx.rich {
            Some(env) => {
                let rt = measure_run(env, &self.inh, " ");
                InlineAtom::Break(rt.asc + rt.desc)
            }
            None => InlineAtom::Break(0),
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. BLOCK LAYOUT — recursive block-formatting context: real width/height,
// margin/padding/border, vertical stacking, with inline runs laid out inline.
// ─────────────────────────────────────────────────────────────────────────────

/// `Ink::Text` with a `color` override applied — `Link`/`Paper`/etc. pass through untouched. See
/// the module doc comment: `color` colors an element's own text the same way `font-size` scales
/// it, so this mirrors `effective_font_scale`'s "override only where the plain-text default would
/// otherwise apply" shape.
fn effective_ink(base: Ink, text_color: Option<Color>) -> Ink {
    match (base, text_color) {
        (Ink::Text, Some(c)) => Ink::Custom(c),
        _ => base,
    }
}

/// Resolve `src` against `base` (an absolute URL). `data:` URLs and absolute URLs pass
/// through; no dot-segment edge cases beyond `./` and `../`.
pub fn resolve_url(base: &str, src: &str) -> String {
    let src = src.trim();
    let lower = src.to_ascii_lowercase();
    if lower.starts_with("data:") || lower.starts_with("blob:") || lower.contains("://") {
        return src.to_string();
    }
    let scheme_end = base.find("://").map(|i| i + 3);
    let origin_end = scheme_end.map(|s| base[s..].find('/').map_or(base.len(), |i| s + i));
    if let Some(rest) = src.strip_prefix("//") {
        let scheme = base.split("://").next().unwrap_or("https");
        return format!("{scheme}://{rest}");
    }
    let (Some(_), Some(oe)) = (scheme_end, origin_end) else {
        return src.to_string();
    };
    let origin = &base[..oe];
    if src.starts_with('/') {
        return format!("{origin}{src}");
    }
    let path_part = &base[oe..];
    let path_part = path_part.split(['?', '#']).next().unwrap_or("");
    let dir = match path_part.rfind('/') {
        Some(i) => &path_part[..=i],
        None => "/",
    };
    let mut segs: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let (target, tail) = match src.find(['?', '#']) {
        Some(i) => (&src[..i], &src[i..]),
        None => (src, ""),
    };
    for s in target.split('/') {
        match s {
            "." | "" => {}
            ".." => {
                segs.pop();
            }
            s => segs.push(s),
        }
    }
    let trailing = if target.ends_with('/') { "/" } else { "" };
    format!("{origin}/{}{trailing}{tail}", segs.join("/"))
}

/// Lay out one block-level element at `(x, y)` with `avail_w` available for
/// its margin box. Returns the total margin-box height so the caller can
/// stack the next sibling under it.
fn layout_block(cx: &mut Cx, el_idx: usize, x: i64, y: i64, avail_w: i64, inh: &Inh) -> i64 {
    let doc = cx.doc;
    let Some(el) = doc.elements.get(el_idx) else {
        return 0;
    };
    let tag = el.tag_name.to_ascii_lowercase();
    let rich_on = cx.rich.is_some();
    if !rich_on && display_for(&tag) == Display::None {
        return 0;
    }
    let rs = cx.resolve(el_idx, avail_w, inh);
    if rich_on && rs.display == Display::None {
        return 0;
    }
    let style = rs.style;
    let rstyle = &rs.rich;
    let is_root = doc.document_element == Some(el_idx);
    // Size forced by the flex algorithm for this box (see `flex::layout_flex`).
    let forced = cx.flex_force.get(&el_idx).copied();

    let (pt, pr, pb, pl);
    let (bt, br, bb, bl);
    let (mt, mut mr, mb, mut ml);
    let borders: [(i64, BorderStyle, Ink); 4];
    if rich_on {
        let p = style.padding.resolve((0, 0, 0, 0));
        (pt, pr, pb, pl) = p;
        borders = rstyle.resolved_borders(rs.own.ink());
        (bt, br, bb, bl) = (borders[0].0, borders[1].0, borders[2].0, borders[3].0);
        let m = style.margin.resolve((0, 0, 0, 0));
        (mt, mr, mb, ml) = m;
    } else {
        let p = style.padding.resolve(ua_padding(&tag));
        (pt, pr, pb, pl) = p;
        let border = style.border.unwrap_or(0);
        (bt, br, bb, bl) = (border, border, border, border);
        borders = [(border, BorderStyle::Solid, Ink::ControlBorder); 4];
        let m = style.margin.resolve(ua_margin(&tag));
        (mt, mr, mb, ml) = m;
    }
    let extra_w = pl + pr + bl + br;
    let extra_h = pt + pb + bt + bb;

    // `margin: auto` horizontal centering (see module doc comment): only meaningful with an
    // explicit `width`, since padding/border are now known and needed to work out how much
    // horizontal space is actually left over in the containing block (`avail_w`) once the box's
    // own width/border/padding are accounted for.
    if forced.is_none()
        && style.width.is_some()
        && (style.margin_left_auto || style.margin_right_auto)
    {
        let cw = apply_axis(
            style.width,
            style.min_width,
            style.max_width,
            extra_w,
            style.border_box,
            0,
        );
        let non_margin_w = cw + extra_w;
        let leftover = (avail_w - non_margin_w).max(0);
        match (style.margin_left_auto, style.margin_right_auto) {
            (true, true) => {
                ml = leftover / 2;
                mr = leftover - ml;
            }
            (true, false) => ml = (leftover - mr).max(0),
            (false, true) => mr = (leftover - ml).max(0),
            (false, false) => {}
        }
    }

    let content_x = x + ml + bl + pl;
    let content_y = y + mt + bt + pt;
    let content_w = match forced.and_then(|f| f.0) {
        Some(w) => w,
        None => apply_axis(
            style.width,
            style.min_width,
            style.max_width,
            extra_w,
            style.border_box,
            (avail_w - ml - mr - extra_w).max(0),
        ),
    };

    // Rich-only structure: stacking context, containing-block frame, lists, clip, opacity.
    let position = rstyle.position;
    let positioned = rich_on && position != Position::Static;
    let ctx_z = positioned && rstyle.z_index.is_some();
    let opacity = rstyle
        .opacity
        .filter(|o| rich_on && *o < 1.0)
        .map(|o| (o * 255.0 + 0.5) as u8);
    let establishes = rich_on && !is_root && (ctx_z || opacity.is_some());
    let clips = rich_on
        && (rstyle.overflow_x != Overflow::Visible || rstyle.overflow_y != Overflow::Visible);
    let sb_w = cx.rich.map_or(0, |e| e.scrollbar_w);
    let ops_start = cx.ops.len();
    cx.ext_stack.push((0, 0));
    if establishes {
        cx.z_stack.push(Vec::new());
    }
    if positioned {
        cx.frames.push(Frame {
            deferred: Vec::new(),
            positioned: true,
            rect: (0, 0, 0, 0),
        });
    }
    let is_list = rich_on && (tag == "ul" || tag == "ol" || tag == "menu" || tag == "dir");
    if is_list {
        let start = el
            .attr("start")
            .and_then(|v| v.trim().parse::<i64>().ok())
            .unwrap_or(1);
        let reversed = el.attr("reversed").is_some();
        let count = if reversed && el.attr("start").is_none() {
            el.node
                .children
                .iter()
                .filter(|c| {
                    matches!(c, ChildRef::Element(i)
                        if doc.elements.get(*i).is_some_and(|e| e.tag_name.eq_ignore_ascii_case("li")))
                })
                .count() as i64
        } else {
            start
        };
        cx.lists.push(ListState {
            ordered: tag == "ol",
            next: count,
            reversed,
        });
    }
    // List marker (computed before children so counters follow document order).
    let mut marker_ops: Vec<PaintOp> = Vec::new();
    if rich_on && tag == "li" {
        let value = el.attr("value").and_then(|v| v.trim().parse::<i64>().ok());
        let n = match cx.lists.last_mut() {
            Some(ls) => {
                let v = value.unwrap_or(ls.next);
                ls.next = v + if ls.reversed { -1 } else { 1 };
                Some((ls.ordered, v))
            }
            None => None,
        };
        marker_ops = list_marker_ops(cx, &rs, content_x, content_y, n);
    }

    // Block formatting context (9.4.1): the floats of this box's children are placed in it.
    let abs_pos = rich_on && matches!(position, Position::Absolute | Position::Fixed);
    let flex_item = rich_on && cx.flex_grid_items.contains(&el_idx);
    // Table cells and captions are block containers that are not block boxes (CSS 2.1 9.4.1),
    // so they take the `inlineBlock` case of `bfcRoot`: floats inside a cell stay in the cell.
    // The tag stands for the UA stylesheet's `display` only while the author sets none: a
    // `<td style="display:block">` is an ordinary block box and its floats are not contained.
    let table_box = rstyle.table_box
        || (rich_on && rstyle.display.is_none() && matches!(tag.as_str(), "td" | "th" | "caption"));
    let bfc_root = rich_on
        && float::establishes_bfc(
            is_root,
            rstyle.float_code,
            abs_pos,
            rstyle.inline_block || table_box,
            rstyle.flow_root,
            flex_item,
            rstyle.overflow_x == Overflow::Visible && rstyle.overflow_y == Overflow::Visible,
        );
    if bfc_root {
        cx.bfcs.push(float::Bfc {
            origin_x: content_x,
            origin_y: content_y,
            width: float::cap_px(content_w),
            floats: Vec::new(),
        });
    }
    let bfc_snapshot = cx.bfcs.last().cloned().filter(|_| bfc_root);

    // Children, with an `overflow: auto` retry when a scrollbar turns out to be needed.
    let mut scroll_bar =
        rich_on && sb_w > 0 && (rstyle.overflow_y == Overflow::Scroll) && style.height.is_some();
    let declared_h = |nat: i64| {
        apply_axis(
            style.height,
            style.min_height,
            style.max_height,
            extra_h,
            style.border_box,
            nat,
        )
    };
    let auto_sb = rich_on
        && sb_w > 0
        && rstyle.overflow_y == Overflow::Auto
        && (style.height.is_some() || style.max_height.is_some());
    let geo_snapshot = auto_sb.then(|| cx.geo.clone());
    let child_w = |sb: bool| {
        if sb {
            (content_w - sb_w).max(0)
        } else {
            content_w
        }
    };
    let layout_kids = |cx: &mut Cx, sb: bool| -> i64 {
        if tag == "hr" && !rich_on {
            cx.ops.push(PaintOp::FillRect {
                x: content_x,
                y: content_y,
                w: content_w.max(1),
                h: 1,
                ink: Ink::ControlBorder,
                radius: 0,
            });
            1
        } else if rich_on && rs.rich.flex.container {
            flex::layout_flex(cx, el_idx, content_x, content_y, child_w(sb), &rs)
        } else if rich_on && rs.rich.grid.container {
            grid::layout_grid(cx, el_idx, content_x, content_y, child_w(sb), &rs)
        } else {
            layout_children(
                cx,
                el_idx,
                content_x,
                content_y,
                child_w(sb),
                &rs.own,
                style.font_size_px.filter(|_| !rich_on),
                style.text_color.filter(|_| !rich_on),
            )
        }
    };
    let mut content_h = layout_kids(cx, scroll_bar);
    if auto_sb && !scroll_bar && content_h > declared_h(content_h) {
        // Overflowing `overflow: auto` box: reserve the scrollbar and lay the content out again.
        cx.ops.truncate(ops_start);
        if let Some(g) = geo_snapshot {
            cx.geo = g;
        }
        if let (Some(snap), Some(top)) = (&bfc_snapshot, cx.bfcs.last_mut()) {
            *top = snap.clone();
        }
        scroll_bar = true;
        content_h = layout_kids(cx, true);
    }
    // A BFC root's auto height reaches the bottom of its floats (CSS 2.1 10.6.7).
    if bfc_root && forced.and_then(|f| f.1).is_none() && style.height.is_none() {
        if let Some(bfc) = cx.bfcs.last() {
            content_h = float::auto_height(content_h, &bfc.floats);
        }
    }
    let natural_h = content_h;
    // `height` keeps its historical "at least this tall" meaning for block boxes; `min-height`
    // raises and `max-height` caps the result (CSS 2.1 §10.7: min wins over max). A clipping
    // box (`overflow` not visible) takes a declared height exactly.
    let content_h = if let Some(h) = forced.and_then(|f| f.1) {
        h
    } else if clips && (style.height.is_some() || style.max_height.is_some()) {
        declared_h(natural_h)
    } else {
        let conv = |v: i64| {
            if style.border_box {
                (v - extra_h).max(0)
            } else {
                v.max(0)
            }
        };
        let mut h = content_h;
        if let Some(d) = style.height {
            h = h.max(conv(d));
        }
        if let Some(m) = style.max_height {
            h = h.min(conv(m));
        }
        if let Some(m) = style.min_height {
            h = h.max(conv(m));
        }
        h
    };

    // Border-box dimensions — the area a background paints under (border included) and a border
    // strokes around. Computed once regardless of whether a border is actually drawn, since a
    // background can exist with `border: 0`.
    let bw = content_w + extra_w;
    let bh = content_h + extra_h;
    let (box_x, box_y) = (x + ml, y + mt);

    // Absolutely positioned descendants, now that this box's size is known.
    if positioned {
        if let Some(mut f) = cx.frames.pop() {
            f.rect = (box_x + bl, box_y + bt, bw - bl - br, bh - bt - bb);
            cx.layout_deferred(f, &rs.own);
        }
    }

    // Everything painted so far (from `ops_start`) is this element's children.
    let mut pre: Vec<PaintOp> = Vec::new();
    let mut border_ops: Vec<PaintOp> = Vec::new();
    if rich_on {
        let visible = !rs.own.hidden;
        if visible {
            let radius = box_radius(&style, rstyle, bw, bh);
            pre = box_background_ops(
                cx,
                &rs,
                el_idx,
                (box_x, box_y, bw, bh),
                radius,
                (pl, pt, pr, pb),
                (bl, bt, br, bb),
            );
            if borders.iter().any(|b| b.0 > 0) {
                border_ops.push(PaintOp::Border {
                    x: box_x,
                    y: box_y,
                    w: bw,
                    h: bh,
                    radius,
                    widths: [borders[0].0, borders[1].0, borders[2].0, borders[3].0],
                    colors: [borders[0].2, borders[1].2, borders[2].2, borders[3].2],
                    styles: [borders[0].1, borders[1].1, borders[2].1, borders[3].1],
                });
            }
            if let Some(op) = outline_op(
                rstyle,
                &style,
                &rs.own,
                style::focused_element() == Some(el_idx),
                (box_x, box_y, bw, bh),
            ) {
                cx.outlined.insert(el_idx);
                border_ops.push(op);
            }
        }
    } else {
        // Background paints BEHIND this element's own children, so it must land before
        // `ops_start` in paint order (later ops on top) — inserted here rather than appended,
        // since `content_h`/`bh` (needed for an auto-height box) are only known now.
        if let Some(bg) = style.background {
            pre.push(PaintOp::FillRect {
                x: box_x,
                y: box_y,
                w: bw,
                h: bh,
                ink: Ink::Custom(bg),
                radius: style.border_radius,
            });
        }
        if bt > 0 {
            let border_ink = style
                .border_color
                .map(Ink::Custom)
                .unwrap_or(Ink::ControlBorder);
            border_ops.push(PaintOp::StrokeRect {
                x: box_x,
                y: box_y,
                w: bw,
                h: bh,
                ink: border_ink,
                radius: style.border_radius,
            });
        }
    }
    let n_pre = pre.len();
    let mut head = pre;
    head.extend(marker_ops);
    let n_head = head.len();
    if clips {
        let radius = box_radius(&style, rstyle, bw, bh);
        let inner_r = (radius - bl.max(bt)).max(0);
        head.push(PaintOp::PushClip {
            x: box_x + bl,
            y: box_y + bt,
            w: (bw - bl - br).max(0),
            h: (bh - bt - bb).max(0),
            radius: inner_r,
        });
    }
    let clip_pushed = clips;
    let _ = n_pre;
    cx.ops.splice(ops_start..ops_start, head);
    if scroll_bar && sb_w > 0 {
        let (tx, ty) = (box_x + bw - br - sb_w, box_y + bt);
        let th = (bh - bt - bb).max(0);
        cx.ops.push(PaintOp::FillRect {
            x: tx,
            y: ty,
            w: sb_w,
            h: th,
            ink: Ink::Custom(Color(241, 241, 241)),
            radius: 0,
        });
        let thumb = if natural_h > 0 {
            ((th * th) / natural_h.max(1)).clamp(20.min(th), th)
        } else {
            th
        };
        cx.ops.push(PaintOp::FillRect {
            x: tx + 2,
            y: ty + 2,
            w: (sb_w - 4).max(0),
            h: (thumb - 4).max(0),
            ink: Ink::Custom(Color(193, 193, 193)),
            radius: (sb_w - 4).max(0) / 2,
        });
    }
    if clip_pushed {
        cx.ops.push(PaintOp::PopClip);
    }
    cx.ops.extend(border_ops);
    if is_list {
        cx.lists.pop();
    }

    // Relative positioning shifts the already-painted ops but not the layout footprint.
    let (dx, dy) = if rich_on {
        if position == Position::Relative {
            (
                rstyle
                    .off_left
                    .or(rstyle.off_right.map(|r| -r))
                    .unwrap_or(0),
                rstyle
                    .off_top
                    .or(rstyle.off_bottom.map(|b| -b))
                    .unwrap_or(0),
            )
        } else {
            (0, 0)
        }
    } else if style.relative {
        (style.left, style.top)
    } else {
        (0, 0)
    };
    if dx != 0 || dy != 0 {
        for op in &mut cx.ops[ops_start..] {
            op.shift(dx, dy);
        }
    }

    // `relative` positioning shifts the already-painted ops (above) but not the geometry
    // recorded here — real CSS `position: relative` offsets the box visually while its
    // *layout* footprint (what a sibling flows around) stays put; `getBoundingClientRect()`
    // on a real browser, though, DOES report the shifted position, since that's where the box
    // actually paints. This engine's `ElementRect` matches the paint position (post-shift), not
    // the pre-shift layout footprint, since a11y geometry checks (target size, focus-obscured
    // overlap) care about where the element visually IS, not where flow would have put it.
    merge_rect(&mut cx.geo, el_idx, box_x + dx, box_y + dy, bw, bh);
    if (style.width.is_some() || forced.is_some_and(|f| f.0.is_some()))
        && cx.measure_root != Some(el_idx)
    {
        cx.max_fixed = cx.max_fixed.max(box_x + bw);
    }
    // Scrollable overflow: descendants' extents (clipped by this box's `overflow`) plus its own
    // border box. `position: fixed` boxes do not scroll with the page.
    let (mut cr, mut cb) = cx.ext_stack.pop().unwrap_or((0, 0));
    if clips {
        cr = cr.min(box_x + bw - br);
        cb = cb.min(box_y + bh - bb);
    }
    if position != Position::Fixed {
        cx.ext_add(cr.max(box_x + bw) + dx, cb.max(box_y + bh) + dy);
    }

    // Stacking: splice this context's own z-ordered children, wrap in an opacity group, then
    // hand the whole element to the parent context when it has its own z-index.
    if establishes {
        let items = cx.z_stack.pop().unwrap_or_default();
        cx.splice_z(items, Some(ops_start + n_head + usize::from(clips)));
    }
    if let Some(a) = opacity {
        cx.ops.insert(ops_start, PaintOp::PushOpacity { alpha: a });
        cx.ops.push(PaintOp::PopOpacity);
    }
    if ctx_z && !is_root {
        let z = rstyle.z_index.unwrap_or(0);
        let item_ops: Vec<PaintOp> = cx.ops.drain(ops_start..).collect();
        cx.z_seq += 1;
        let seq = cx.z_seq;
        if let Some(top) = cx.z_stack.last_mut() {
            top.push((z, seq, item_ops));
        }
    }

    if bfc_root {
        cx.bfcs.pop();
    }
    mt + bt + pt + content_h + pb + bb + mb
}

fn box_radius(style: &BoxStyle, rich: &RichStyle, bw: i64, bh: i64) -> i64 {
    let r = match rich.radius_pct {
        Some(p) => ((bw.min(bh)) as f32 * p).round() as i64,
        None => style.border_radius,
    };
    r.clamp(0, bw.min(bh).max(0) / 2)
}

/// Shadows, background colour and background layers for a box, bottom-most first.
fn box_background_ops(
    cx: &Cx,
    rs: &Resolved,
    el_idx: usize,
    (x, y, w, h): (i64, i64, i64, i64),
    radius: i64,
    (pl, pt, pr, pb): (i64, i64, i64, i64),
    (bl, bt, br, bb): (i64, i64, i64, i64),
) -> Vec<PaintOp> {
    let mut ops = Vec::new();
    let rich = &rs.rich;
    let current = rs.own.color;
    let shadow_ink = |s: &ShadowSpec| {
        let (c, a) = s.color.unwrap_or(current);
        if a == 255 {
            Ink::Custom(c)
        } else {
            Ink::Rgba(c, a)
        }
    };
    for s in rich.shadows.iter().rev().filter(|s| !s.inset) {
        ops.push(PaintOp::Shadow {
            x,
            y,
            w,
            h,
            radius,
            dx: s.dx,
            dy: s.dy,
            blur: s.blur,
            spread: s.spread,
            ink: shadow_ink(s),
            inset: false,
        });
    }
    if let Some(bg) = rs.style.background {
        if cx.propagate_el != Some(el_idx) {
            let a = rich.bg_alpha.unwrap_or(255);
            if a > 0 {
                ops.push(PaintOp::FillRect {
                    x,
                    y,
                    w,
                    h,
                    ink: if a == 255 {
                        Ink::Custom(bg)
                    } else {
                        Ink::Rgba(bg, a)
                    },
                    radius,
                });
            }
        }
    }
    let origin = (x + bl, y + bt, (w - bl - br).max(0), (h - bt - bb).max(0));
    let _ = (pl, pt, pr, pb);
    for layer in rich.bg_layers().into_iter().rev() {
        match layer.image {
            BgImage::Gradient(g) => ops.push(PaintOp::Gradient {
                x,
                y,
                w,
                h,
                radius,
                gradient: g,
            }),
            BgImage::Url(u) => {
                let src = resolve_url(&cx.doc.base_uri, &u);
                let intr = cx
                    .rich
                    .and_then(|e| e.images.intrinsic_size(&src))
                    .map(|(a, b)| (a as f32, b as f32));
                let (ow, oh) = (origin.2 as f32, origin.3 as f32);
                let (iw, ih) = intr.unwrap_or((ow, oh));
                let (tw, th) = bg_tile_size(layer.size, (iw, ih), (ow, oh));
                let tx = origin.0 as f32 + (ow - tw) * layer.pos.0.frac + layer.pos.0.px;
                let ty = origin.1 as f32 + (oh - th) * layer.pos.1.frac + layer.pos.1.px;
                ops.push(PaintOp::Image {
                    x,
                    y,
                    w,
                    h,
                    radius,
                    src,
                    tile: (
                        tx.round() as i64,
                        ty.round() as i64,
                        (tw.round() as i64).max(1),
                        (th.round() as i64).max(1),
                    ),
                    repeat_x: layer.repeat.0,
                    repeat_y: layer.repeat.1,
                    alt: false,
                });
            }
        }
    }
    for s in rich.shadows.iter().rev().filter(|s| s.inset) {
        ops.push(PaintOp::Shadow {
            x: x + bl,
            y: y + bt,
            w: (w - bl - br).max(0),
            h: (h - bt - bb).max(0),
            radius: (radius - bl.max(bt)).max(0),
            dx: s.dx,
            dy: s.dy,
            blur: s.blur,
            spread: s.spread,
            ink: shadow_ink(s),
            inset: true,
        });
    }
    ops
}

/// `(width, height)` of one background tile in px.
fn bg_tile_size(size: BgSize, (iw, ih): (f32, f32), (ow, oh): (f32, f32)) -> (f32, f32) {
    let ratio = if ih > 0.0 { iw / ih } else { 1.0 };
    match size {
        BgSize::Auto => (iw, ih),
        BgSize::Cover => {
            let s = (ow / iw.max(1.0)).max(oh / ih.max(1.0));
            (iw * s, ih * s)
        }
        BgSize::Contain => {
            let s = (ow / iw.max(1.0)).min(oh / ih.max(1.0));
            (iw * s, ih * s)
        }
        BgSize::Dims(w, h) => {
            let res = |l: Len, base: f32| match l {
                Len::Px(p) => p,
                Len::Pct(p) => base * p / 100.0,
            };
            match (w, h) {
                (Some(w), Some(h)) => (res(w, ow), res(h, oh)),
                (Some(w), None) => {
                    let tw = res(w, ow);
                    (tw, if ratio > 0.0 { tw / ratio } else { ih })
                }
                (None, Some(h)) => {
                    let th = res(h, oh);
                    (th * ratio, th)
                }
                (None, None) => (iw, ih),
            }
        }
    }
}

/// Marker (bullet / number) paint ops for an `li`.
fn list_marker_ops(
    cx: &Cx,
    rs: &Resolved,
    content_x: i64,
    content_y: i64,
    n: Option<(bool, i64)>,
) -> Vec<PaintOp> {
    let Some(env) = cx.rich else {
        return Vec::new();
    };
    if rs.own.hidden {
        return Vec::new();
    }
    let kind = match (n, rs.rich.list_style.unwrap_or(rs.own.list)) {
        (_, ListStyle::None) => return Vec::new(),
        (_, k) => k,
    };
    let ink = rs.own.ink();
    let rt = measure_run(env, &rs.own, " ");
    let px = rt.px;
    let baseline = content_y + rt.asc;
    let value = n.map_or(1, |(_, v)| v);
    let size = ((px as f32 * 0.3).round() as i64).max(4);
    let cxm = content_x - ((px as f32 * 0.75).round() as i64);
    let cym = baseline - (px as f32 * 0.33).round() as i64;
    match kind {
        ListStyle::Disc => vec![PaintOp::FillRect {
            x: cxm - size / 2,
            y: cym - size / 2,
            w: size,
            h: size,
            ink,
            radius: size / 2,
        }],
        ListStyle::Circle => vec![PaintOp::StrokeRect {
            x: cxm - size / 2,
            y: cym - size / 2,
            w: size,
            h: size,
            ink,
            radius: size / 2,
        }],
        ListStyle::Square => vec![PaintOp::FillRect {
            x: cxm - size / 2,
            y: cym - size / 2,
            w: size,
            h: size,
            ink,
            radius: 0,
        }],
        ListStyle::None => Vec::new(),
        other => {
            let label = match other {
                ListStyle::Decimal => format!("{value}."),
                ListStyle::LowerAlpha => format!("{}.", alpha_marker(value, false)),
                ListStyle::UpperAlpha => format!("{}.", alpha_marker(value, true)),
                ListStyle::LowerRoman => format!("{}.", roman_marker(value, false)),
                _ => format!("{}.", roman_marker(value, true)),
            };
            let run = measure_run(env, &rs.own, &label);
            vec![PaintOp::Run {
                x: content_x - run.w - (px as f32 * 0.4).round() as i64,
                baseline,
                w: run.w,
                s: label,
                px: run.px,
                face: run.face,
                ink,
                letter_spacing: run.ls,
            }]
        }
    }
}

/// Walk `el_idx`'s direct children, splitting them into block-level siblings
/// (each recursively laid out and stacked) and runs of inline-level content
/// (collected and line-broken together, so text and inline elements share a
/// line the way a real inline formatting context would). Returns the total
/// content height used. `font_size_px`/`text_color` are `el_idx`'s own
/// (already-parsed) CSS `font-size`/`color`, if any — they decide the scale
/// and ink for `el_idx`'s own direct text and inline descendants in the legacy mode (see
/// `effective_font_scale`/`effective_ink`); in rich mode `own` carries the inherited
/// properties instead.
#[allow(clippy::too_many_arguments)]
#[allow(unused_assignments)] // `flush_run!` resets `prev_mb`; not every expansion reads it afterwards
fn layout_children(
    cx: &mut Cx,
    el_idx: usize,
    x: i64,
    y: i64,
    content_w: i64,
    own: &Inh,
    font_size_px: Option<i64>,
    text_color: Option<Color>,
) -> i64 {
    let doc = cx.doc;
    let Some(el) = doc.elements.get(el_idx) else {
        return 0;
    };
    let rich_on = cx.rich.is_some();
    let tag = el.tag_name.to_ascii_lowercase();
    let self_scale = effective_font_scale(&tag, font_size_px);
    let tc = TextCtx {
        inh: own.clone(),
        ink: if rich_on {
            own.ink()
        } else {
            effective_ink(Ink::Text, text_color)
        },
        scale: self_scale,
        chain: Rc::new(vec![(el_idx, own.ws)]),
    };
    let closed_details = rich_on && tag == "details" && el.attr("open").is_none();
    let is_row = rich_on && tag == "tr";
    cx.inline_w = content_w;
    let mut cy = y;
    let mut run: Vec<InlineAtom> = Vec::new();
    // Floats met since the run was flushed, each before the run's atom `atom` (see `float`).
    let mut pending: Vec<float::PendingFloat> = Vec::new();
    let mut prev_mb: Option<i64> = None;

    macro_rules! flush_run {
        () => {
            if !run.is_empty() || !pending.is_empty() {
                let h = if rich_on {
                    float::layout_run(cx, &run, &pending, x, cy, content_w, own)
                } else {
                    layout_inline_legacy(&run, x, cy, content_w, &mut cx.ops, &mut cx.geo)
                };
                cy += h;
                run.clear();
                pending.clear();
                prev_mb = None;
            }
        };
    }

    // `<tr>`: lay the cells side by side with equal widths (rich mode).
    if is_row {
        let cells: Vec<usize> = el
            .node
            .children
            .iter()
            .filter_map(|c| match c {
                ChildRef::Element(i) => doc.elements.get(*i).and_then(|e| {
                    let t = e.tag_name.to_ascii_lowercase();
                    (t == "td" || t == "th").then_some(*i)
                }),
                _ => None,
            })
            .collect();
        if !cells.is_empty() {
            let n = cells.len() as i64;
            let each = content_w / n;
            let mut row_h = 0;
            for (k, ci) in cells.iter().enumerate() {
                let w = if k as i64 == n - 1 {
                    content_w - each * (n - 1)
                } else {
                    each
                };
                let cell_x = x + each * k as i64;
                // A `<td>` whose author `display` is not `table-cell` is not a cell: it sits in an
                // anonymous cell (CSS 2.1 17.2.1), and that cell is the block formatting context
                // root that holds the floats the element does not contain itself.
                let anon_cell = rich_on && {
                    let r = cx.resolve(*ci, w, own);
                    r.rich.display.is_some() && !r.rich.table_box
                };
                if anon_cell {
                    cx.bfcs.push(float::Bfc {
                        origin_x: cell_x,
                        origin_y: y,
                        width: float::cap_px(w),
                        floats: Vec::new(),
                    });
                }
                let mut h = layout_block(cx, *ci, cell_x, y, w, own);
                if anon_cell {
                    if let Some(cell) = cx.bfcs.pop() {
                        h = float::auto_height(h, &cell.floats);
                    }
                }
                row_h = row_h.max(h);
            }
            return row_h;
        }
    }

    for cref in &el.node.children {
        match *cref {
            ChildRef::Text(idx) => {
                if closed_details {
                    continue;
                }
                if let Some(node) = doc.nodes.get(idx) {
                    push_text(
                        cx,
                        &source_text(node),
                        node.space_before,
                        &tc,
                        None,
                        &mut run,
                    );
                }
            }
            ChildRef::Element(child_idx) => {
                let Some(child) = doc.elements.get(child_idx) else {
                    continue;
                };
                let ctag = child.tag_name.to_ascii_lowercase();
                if closed_details && ctag != "summary" {
                    continue;
                }
                let disp = cx.display_of(child_idx, &ctag, content_w, own);
                if rich_on && disp != Display::None {
                    let r = cx.resolve(child_idx, content_w, own);
                    if matches!(r.rich.position, Position::Absolute | Position::Fixed) {
                        let fi = if r.rich.position == Position::Fixed {
                            0
                        } else {
                            cx.frames.iter().rposition(|f| f.positioned).unwrap_or(0)
                        };
                        if let Some(f) = cx.frames.get_mut(fi) {
                            f.deferred.push(Deferred {
                                idx: child_idx,
                                static_x: x,
                                static_y: cy,
                                inh: own.clone(),
                            });
                        }
                        continue;
                    }
                }
                // A float is taken out of the flow here and placed with the run (see `float`).
                if rich_on && disp != Display::None {
                    let r = cx.resolve(child_idx, content_w, own);
                    let code = float::float_code(r.rich.float_code, false);
                    if code != 0 {
                        pending.push(float::PendingFloat {
                            atom: run.len(),
                            el: child_idx,
                            left: code == 1,
                            clear: float::clear_code(r.rich.clear_code),
                            inh: own.clone(),
                        });
                        continue;
                    }
                }
                match disp {
                    Display::None => {}
                    Display::Block => {
                        flush_run!();
                        let mut collapse = 0;
                        let mut child_mb = None;
                        let mut clear = 0;
                        if rich_on {
                            let r = cx.resolve(child_idx, content_w, own);
                            let mt = r.style.margin.top.unwrap_or(0);
                            child_mb = Some(r.style.margin.bottom.unwrap_or(0));
                            clear = float::clear_code(r.rich.clear_code);
                            if let Some(pm) = prev_mb {
                                if pm > 0 && mt > 0 {
                                    collapse = pm.min(mt);
                                }
                            }
                        }
                        cy -= collapse;
                        if clear != 0 {
                            cy = float::clear_to(cx, cy, clear);
                        }
                        let h = layout_block(cx, child_idx, x, cy, content_w, own);
                        cy += h;
                        prev_mb = child_mb;
                    }
                    Display::Replaced => {
                        element_boundary(cx, &tc, &mut run, &child.node);
                        let a = replaced_atom(cx, child_idx, &ctag, &tc);
                        run.push(a);
                    }
                    Display::Inline => {
                        if ctag == "br" {
                            run.push(tc.break_atom(cx));
                            continue;
                        }
                        if rich_on && cx.resolve(child_idx, content_w, own).rich.inline_block {
                            element_boundary(cx, &tc, &mut run, &child.node);
                            let a = inline_block_atom(cx, child_idx, &tc);
                            run.push(a);
                            continue;
                        }
                        let child_tc = if rich_on {
                            child_text_ctx(cx, child_idx, &ctag, &tc)
                        } else {
                            TextCtx {
                                inh: own.clone(),
                                ink: if ctag == "a" {
                                    Ink::Link
                                } else {
                                    effective_ink(Ink::Text, text_color)
                                },
                                scale: self_scale,
                                chain: push_box(&tc.chain, child_idx, own.ws),
                            }
                        };
                        element_boundary(cx, &tc, &mut run, &child.node);
                        collect_inline(
                            cx,
                            &child.node.children,
                            &child_tc,
                            Some(child_idx),
                            &mut run,
                            &mut pending,
                        );
                    }
                }
            }
        }
    }
    flush_run!();
    cy - y
}

// Tests build DOM via `headless::build_dom_tree` (the real HTML parser, same
// path production screenshots go through), which is native-feature-gated —
// so these are too, matching this crate's WASM/`--no-default-features` split.
#[cfg(all(test, feature = "native"))]
#[path = "layout/tests/shaping.rs"]
mod shaping_tests;
#[cfg(all(test, feature = "native"))]
mod tests;
