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
//!     same block-width algorithm a real browser uses (CSS 2.1 §10.3.3); it
//!     is deliberately *not* `display: flex`, and there is still no vertical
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
//! Known simplifications (see also `cdp.rs`'s screenshot section):
//!   - `position: absolute` falls back to static flow (no out-of-flow
//!     placement/containing-block resolution); `position: relative` applies
//!     `top`/`left` as a paint-time offset, which is the one part of the spec
//!     this subset does implement.
//!   - The DOM builder (`headless::build_dom_tree`) trims every text node, so
//!     genuine inter-tag whitespace ("word <b>bold</b> word") is already gone
//!     by the time it reaches here. `ensure_boundary_space` reinserts a single
//!     space at every element/text boundary inside inline content to
//!     compensate — right for ordinary prose, occasionally one space too many
//!     when a tag is glued to punctuation in the source (`<b>Warning</b>:`).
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

// ─────────────────────────────────────────────────────────────────────────────
// §1. PAINT OPS — the geometry+content contract handed to the pixel painter.
// ─────────────────────────────────────────────────────────────────────────────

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
}

#[derive(Debug, Clone)]
pub enum PaintOp {
    /// One already-wrapped line of text, top-left at (x, y).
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
}

/// A per-element bounding rectangle computed during [`layout_page_with_geometry`]'s box-model
/// pass, in the same pixel coordinate space `PaintOp` uses (top-left origin, `x`/`y` growing
/// right/down). Keyed by `el_idx` — the element's index into `Document::elements`, the same
/// index every other webfold DOM API (`css::select_first`, `cdp`'s `node_to_element` map, ...)
/// already uses to name an element.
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
fn merge_rect(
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
    fn shift(&mut self, dx: i64, dy: i64) {
        match self {
            PaintOp::Text { x, y, .. }
            | PaintOp::FillRect { x, y, .. }
            | PaintOp::StrokeRect { x, y, .. } => {
                *x += dx;
                *y += dy;
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §2. BOX STYLE — the inline `style="..."` subset this engine understands.
// ─────────────────────────────────────────────────────────────────────────────

/// Four box-model sides, each an override (`None` = "use the UA default").
#[derive(Debug, Clone, Copy, Default)]
pub struct Edge {
    pub top: Option<i64>,
    pub right: Option<i64>,
    pub bottom: Option<i64>,
    pub left: Option<i64>,
}

impl Edge {
    fn resolve(self, ua: (i64, i64, i64, i64)) -> (i64, i64, i64, i64) {
        (
            self.top.unwrap_or(ua.0),
            self.right.unwrap_or(ua.1),
            self.bottom.unwrap_or(ua.2),
            self.left.unwrap_or(ua.3),
        )
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BoxStyle {
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// `min-width` / `max-width` / `min-height` / `max-height` in px. They clamp `width`/`height`
    /// (and, for replaced controls, the intrinsic size) after `box-sizing` is applied.
    pub min_width: Option<i64>,
    pub max_width: Option<i64>,
    pub min_height: Option<i64>,
    pub max_height: Option<i64>,
    /// `box-sizing: border-box` — `width`/`height` then include padding and border. Default
    /// (`false`) is `content-box`, the CSS initial value.
    pub border_box: bool,
    pub margin: Edge,
    pub padding: Edge,
    pub border: Option<i64>,
    pub relative: bool,
    pub top: i64,
    pub left: i64,
    /// `margin-left: auto` — set by that longhand or by the `margin` shorthand's relevant slot.
    /// See the module doc comment: only takes effect with an explicit `width`.
    pub margin_left_auto: bool,
    /// `margin-right: auto` — same as `margin_left_auto`, mirrored.
    pub margin_right_auto: bool,
    /// `font-size` in `px`. `None` means "no override" — the tag-based default in `font_scale`
    /// applies. See `font_scale_from_px` for the px→integer-scale conversion.
    pub font_size_px: Option<i64>,
    /// `background` / `background-color` — a solid fill color. `None` = no background paint.
    pub background: Option<Color>,
    /// `color` — the text ink for this element's own text and inline descendants (see the
    /// module doc comment: same block-level-only scope as `font-size`).
    pub text_color: Option<Color>,
    /// `border-color`, or the color token in the `border` shorthand (`"1px solid #333"`).
    /// `None` keeps the UA default (`Ink::ControlBorder`).
    pub border_color: Option<Color>,
    /// `border-radius` in `px`, single uniform value only. `0` = square corners (the default).
    pub border_radius: i64,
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

fn parse_px(v: &str) -> Option<i64> {
    let v = v.trim();
    let v = v.strip_suffix("px").unwrap_or(v);
    v.parse::<f64>().ok().map(|f| f.round() as i64)
}

/// Parse a hex color: `#RGB` (each digit doubled) or `#RRGGBB`. `#RGBA`/`#RRGGBBAA` alpha
/// suffixes are accepted and ignored (this engine has no alpha compositing — a color either
/// paints opaque or doesn't paint at all).
fn parse_hex_color(v: &str) -> Option<Color> {
    let v = v.trim().strip_prefix('#')?;
    let hex = |s: &str| u8::from_str_radix(s, 16).ok();
    match v.len() {
        3 | 4 => {
            let r = hex(&v[0..1].repeat(2))?;
            let g = hex(&v[1..2].repeat(2))?;
            let b = hex(&v[2..3].repeat(2))?;
            Some(Color(r, g, b))
        }
        6 | 8 => Some(Color(hex(&v[0..2])?, hex(&v[2..4])?, hex(&v[4..6])?)),
        _ => None,
    }
}

/// The common CSS named colors — not the full 148-name spec list, but enough that LLM-generated
/// or hand-written CSS using ordinary color names ("white", "steelblue", ...) resolves to a real
/// RGB triple instead of silently doing nothing.
fn named_color(name: &str) -> Option<Color> {
    Some(match name.to_ascii_lowercase().as_str() {
        "white" => Color(255, 255, 255),
        "black" => Color(0, 0, 0),
        "red" => Color(255, 0, 0),
        "green" => Color(0, 128, 0),
        "blue" => Color(0, 0, 255),
        "yellow" => Color(255, 255, 0),
        "orange" => Color(255, 165, 0),
        "purple" => Color(128, 0, 128),
        "pink" => Color(255, 192, 203),
        "gray" | "grey" => Color(128, 128, 128),
        "lightgray" | "lightgrey" => Color(211, 211, 211),
        "darkgray" | "darkgrey" => Color(169, 169, 169),
        "cyan" | "aqua" => Color(0, 255, 255),
        "magenta" | "fuchsia" => Color(255, 0, 255),
        "brown" => Color(165, 42, 42),
        "lime" => Color(0, 255, 0),
        "navy" => Color(0, 0, 128),
        "teal" => Color(0, 128, 128),
        "silver" => Color(192, 192, 192),
        "maroon" => Color(128, 0, 0),
        "olive" => Color(128, 128, 0),
        "indigo" => Color(75, 0, 130),
        "violet" => Color(238, 130, 238),
        "gold" => Color(255, 215, 0),
        "coral" => Color(255, 127, 80),
        "salmon" => Color(250, 128, 114),
        "khaki" => Color(240, 230, 140),
        "beige" => Color(245, 245, 220),
        "steelblue" => Color(70, 130, 180),
        "skyblue" => Color(135, 206, 235),
        "tomato" => Color(255, 99, 71),
        "crimson" => Color(220, 20, 60),
        "forestgreen" => Color(34, 139, 34),
        "seagreen" => Color(46, 139, 87),
        "slategray" | "slategrey" => Color(112, 128, 144),
        "transparent" => return None,
        _ => return None,
    })
}

/// Parse any `<color>` value this engine understands: `#hex`, `rgb(r, g, b)` / `rgba(r, g, b, a)`
/// (alpha parsed and ignored), or a named color. Anything else (`currentColor`, `hsl(...)`, a
/// CSS variable, ...) returns `None` and the caller leaves the previous/default color in place.
pub fn parse_color(v: &str) -> Option<Color> {
    let v = v.trim();
    if v.starts_with('#') {
        return parse_hex_color(v);
    }
    let inner = v
        .strip_prefix("rgb(")
        .or_else(|| v.strip_prefix("rgba("))
        .and_then(|s| s.strip_suffix(')'));
    if let Some(inner) = inner {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() >= 3 {
            let chan = |s: &str| {
                s.parse::<f64>()
                    .ok()
                    .map(|f| f.round().clamp(0.0, 255.0) as u8)
            };
            if let (Some(r), Some(g), Some(b)) = (chan(parts[0]), chan(parts[1]), chan(parts[2])) {
                return Some(Color(r, g, b));
            }
        }
        return None;
    }
    named_color(v)
}

/// Parse one margin-shorthand token. `auto` is a real keyword, not just an unparsed length: for
/// a vertical (top/bottom) slot it computes to `0` (matching CSS 2.1 — this engine never gives
/// normal-flow blocks vertical auto-margin centering), for a horizontal (left/right) slot it also
/// computes to `0` *by default* but the caller records the returned `bool` so `layout_block` can
/// later replace that `0` with real leftover space once the box's width is known.
fn parse_margin_token(tok: &str) -> (Option<i64>, bool) {
    if tok.eq_ignore_ascii_case("auto") {
        (Some(0), true)
    } else {
        (parse_px(tok), false)
    }
}

/// Apply one already-split `property: value` declaration onto `s`, overwriting whatever that
/// property previously held. Unsupported properties (`font-*` other than `font-size`,
/// `display`, flex, grid, `text-align`, ...) are silently ignored — this is deliberately not a
/// full CSS engine, just enough to size, place, color, and scale-text boxes.
///
/// This is the one place a declaration ever turns into a `BoxStyle` field, whether it came from
/// an inline `style="..."` attribute (`apply_style_string`) or a `<style>` rule that matched via
/// the cascade (`resolve_style`, `css::cascade_declarations`) — called once per declaration, in
/// increasing-precedence order, so each call's plain "overwrite if the new value parses, else
/// keep the old one" behavior *is* the cascade merge: the last (highest-precedence) declaration
/// for a given property naturally wins with no separate merge step.
fn apply_declaration(s: &mut BoxStyle, prop: &str, val: &str) {
    let prop = prop.trim().to_ascii_lowercase();
    let val = val.trim();
    match prop.as_str() {
        "width" => s.width = parse_px(val).or(s.width),
        "height" => s.height = parse_px(val).or(s.height),
        "min-width" => s.min_width = parse_px(val).or(s.min_width),
        "max-width" => s.max_width = parse_px(val).or(s.max_width),
        "min-height" => s.min_height = parse_px(val).or(s.min_height),
        "max-height" => s.max_height = parse_px(val).or(s.max_height),
        "box-sizing" => s.border_box = val.eq_ignore_ascii_case("border-box"),
        "margin" => {
            // 1/2/3/4-value shorthand, CSS 2.1 §8.3: 1 = all sides; 2 = (top&bottom)
            // (left&right); 3 = top (left&right) bottom; 4 = top right bottom left.
            let toks: Vec<&str> = val.split_whitespace().collect();
            let (top, right, bottom, left, right_auto, left_auto) = match toks.len() {
                1 => {
                    let (v, auto) = parse_margin_token(toks[0]);
                    (v, v, v, v, auto, auto)
                }
                2 => {
                    let (tb, _) = parse_margin_token(toks[0]);
                    let (lr, auto) = parse_margin_token(toks[1]);
                    (tb, lr, tb, lr, auto, auto)
                }
                3 => {
                    let (top, _) = parse_margin_token(toks[0]);
                    let (lr, auto) = parse_margin_token(toks[1]);
                    let (bottom, _) = parse_margin_token(toks[2]);
                    (top, lr, bottom, lr, auto, auto)
                }
                4 => {
                    let (top, _) = parse_margin_token(toks[0]);
                    let (right, r_auto) = parse_margin_token(toks[1]);
                    let (bottom, _) = parse_margin_token(toks[2]);
                    let (left, l_auto) = parse_margin_token(toks[3]);
                    (top, right, bottom, left, r_auto, l_auto)
                }
                _ => return, // malformed — ignore this declaration entirely
            };
            s.margin = Edge {
                top,
                right,
                bottom,
                left,
            };
            s.margin_right_auto = right_auto;
            s.margin_left_auto = left_auto;
        }
        "margin-top" => s.margin.top = parse_margin_token(val).0,
        "margin-right" => {
            let (v, auto) = parse_margin_token(val);
            s.margin.right = v;
            s.margin_right_auto = auto;
        }
        "margin-bottom" => s.margin.bottom = parse_margin_token(val).0,
        "margin-left" => {
            let (v, auto) = parse_margin_token(val);
            s.margin.left = v;
            s.margin_left_auto = auto;
        }
        "padding" => {
            if let Some(p) = parse_px(val) {
                s.padding = Edge {
                    top: Some(p),
                    right: Some(p),
                    bottom: Some(p),
                    left: Some(p),
                };
            }
        }
        "padding-top" => s.padding.top = parse_px(val),
        "padding-right" => s.padding.right = parse_px(val),
        "padding-bottom" => s.padding.bottom = parse_px(val),
        "padding-left" => s.padding.left = parse_px(val),
        "border" => {
            // Shorthand `1px solid #333` — first token is the width, any token that parses
            // as a color is the border color (style keywords like `solid` parse as neither
            // and are ignored, matching this engine's no-border-style stance).
            let toks: Vec<&str> = val.split_whitespace().collect();
            let w = toks.first().and_then(|t| parse_px(t));
            s.border = w.or(Some(1));
            for t in &toks {
                if let Some(c) = parse_color(t) {
                    s.border_color = Some(c);
                }
            }
        }
        "border-width" => {
            let w = val.split_whitespace().next().and_then(parse_px);
            s.border = w.or(Some(1));
        }
        "border-color" => s.border_color = parse_color(val).or(s.border_color),
        "border-radius" => s.border_radius = parse_px(val).unwrap_or(s.border_radius),
        "background" | "background-color" => s.background = parse_color(val).or(s.background),
        "color" => s.text_color = parse_color(val).or(s.text_color),
        "position" => s.relative = val.eq_ignore_ascii_case("relative"),
        "top" => s.top = parse_px(val).unwrap_or(0),
        "left" => s.left = parse_px(val).unwrap_or(0),
        "font-size" => s.font_size_px = parse_px(val).or(s.font_size_px),
        _ => {}
    }
}

/// Split `style="..."` on `;` into `property: value` declarations and apply each in order.
fn apply_style_string(s: &mut BoxStyle, style: &str) {
    for decl in style.split(';') {
        let Some((prop, val)) = decl.split_once(':') else {
            continue;
        };
        apply_declaration(s, prop, val);
    }
}

/// Parse a `style="..."` attribute alone, with no cascade — used for the replaced-element
/// leaves (`replaced_atom`) and by this module's own tests. Production block-level layout goes
/// through `resolve_style` instead, which layers this same parsing on top of the `<style>`
/// cascade.
pub fn parse_style(style: &str) -> BoxStyle {
    let mut s = BoxStyle::default();
    apply_style_string(&mut s, style);
    s
}

/// The real entry point: resolve `el_idx`'s final effective style by running the CSS cascade
/// over every `<style>` rule that matches it (`css::cascade_declarations` — already sorted
/// lowest-to-highest precedence), applying each matched declaration in that order, and only
/// *then* layering this element's own inline `style="..."` on top. Inline always wins over any
/// stylesheet rule regardless of specificity (CSS2 §6.4.1) — putting it last, unconditionally,
/// is what implements that rule; it's not a specificity comparison at all.
pub fn resolve_style(doc: &Document, el_idx: usize, sheet: &crate::css::Stylesheet) -> BoxStyle {
    let mut s = BoxStyle::default();
    for (prop, val) in crate::css::cascade_declarations(doc, el_idx, sheet) {
        apply_declaration(&mut s, prop, val);
    }
    if let Some(el) = doc.elements.get(el_idx) {
        if let Some(style) = el.attr("style") {
            apply_style_string(&mut s, style);
        }
    }
    s
}

// ─────────────────────────────────────────────────────────────────────────────
// §3. DISPLAY — tag → CSS default `display`, the only "cascade" this has.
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

// ─────────────────────────────────────────────────────────────────────────────
// §4. INLINE FORMATTING CONTEXT — word-wrap + inline-level flow.
// ─────────────────────────────────────────────────────────────────────────────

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

#[derive(Debug, Clone)]
enum InlineAtom {
    /// `owner`: the innermost enclosing `Display::Inline` element's index, if this word sits
    /// inside one (`<a>`/`<span>`/...) — `None` for a block element's own direct text. Consumed
    /// by `layout_inline` to build [`ElementRect`]s for inline elements; see that struct's doc
    /// comment for exactly which inline elements do/don't end up with a rect.
    Word(String, Ink, i64, Option<usize>),
    Space(i64),
    Break,
    Replaced(ReplacedBox),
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

fn atom_size(a: &InlineAtom) -> (i64, i64) {
    match a {
        InlineAtom::Word(s, _, scale, _) => (text_width(s, *scale), GLYPH_HEIGHT_UNITS * scale),
        InlineAtom::Space(scale) => (glyph_advance(*scale), GLYPH_HEIGHT_UNITS * scale),
        InlineAtom::Break => (0, 0),
        InlineAtom::Replaced(r) => (r.w, r.h),
    }
}

/// A tag boundary (element-to-element, text-to-element, element-to-text)
/// implies a word break in ordinary prose. See the module doc comment for why
/// this is needed (the DOM builder trims text nodes, discarding genuine
/// inter-tag whitespace) and its known trade-off.
fn ensure_boundary_space(atoms: &mut Vec<InlineAtom>) {
    if let Some(last) = atoms.last() {
        if !matches!(last, InlineAtom::Space(_) | InlineAtom::Break) {
            let scale = match last {
                InlineAtom::Word(_, _, s, _) => *s,
                _ => 2,
            };
            atoms.push(InlineAtom::Space(scale));
        }
    }
}

/// `owner`: see [`InlineAtom::Word`] — the innermost enclosing inline element's index, or `None`
/// for a block element's own direct text.
fn push_text(text: &str, ink: Ink, scale: i64, owner: Option<usize>, atoms: &mut Vec<InlineAtom>) {
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return;
    }
    ensure_boundary_space(atoms);
    for (i, w) in words.iter().enumerate() {
        if i > 0 {
            atoms.push(InlineAtom::Space(scale));
        }
        atoms.push(InlineAtom::Word((*w).to_string(), ink, scale, owner));
    }
}

/// Nested inline content of `children`, flattened into atoms, word-wrap
/// ready. Recurses through inline elements (span/a/b/...), treats `<br>` as a
/// forced break, and drops anything under a `Display::None` subtree. A
/// block-level tag nested *inside* inline content (invalid HTML, e.g. a
/// stray `<div>` inside a `<span>`) is folded in as inline content too,
/// rather than dropped or crashed on.
/// `owner`: see [`InlineAtom::Word`]/[`ElementRect`] — the innermost enclosing inline element's
/// index seen so far in this recursion (updated to `Some(idx)` on every descent into a nested
/// inline element, so the *innermost* one wins — the documented "known gap" on doubly-nested
/// inline markup).
fn collect_inline(
    doc: &Document,
    sheet: &crate::css::Stylesheet,
    children: &[ChildRef],
    ink: Ink,
    scale: i64,
    owner: Option<usize>,
    atoms: &mut Vec<InlineAtom>,
) {
    for cref in children {
        match *cref {
            ChildRef::Text(idx) => {
                if let Some(node) = doc.nodes.get(idx) {
                    push_text(&node.node_value, ink, scale, owner, atoms);
                }
            }
            ChildRef::Element(idx) => {
                let Some(el) = doc.elements.get(idx) else {
                    continue;
                };
                let tag = el.tag_name.to_ascii_lowercase();
                match display_for(&tag) {
                    Display::None => {}
                    Display::Replaced => {
                        ensure_boundary_space(atoms);
                        atoms.push(replaced_atom(doc, sheet, idx, &tag, scale));
                    }
                    Display::Block | Display::Inline => {
                        if tag == "br" {
                            atoms.push(InlineAtom::Break);
                            continue;
                        }
                        let child_ink = if tag == "a" { Ink::Link } else { ink };
                        ensure_boundary_space(atoms);
                        collect_inline(
                            doc,
                            sheet,
                            &el.node.children,
                            child_ink,
                            scale,
                            Some(idx),
                            atoms,
                        );
                    }
                }
            }
        }
    }
}

fn replaced_atom(
    doc: &Document,
    sheet: &crate::css::Stylesheet,
    el_idx: usize,
    tag: &str,
    scale: i64,
) -> InlineAtom {
    let Some(el) = doc.elements.get(el_idx) else {
        return InlineAtom::Replaced(ReplacedBox {
            w: 0,
            h: 0,
            kind: ReplacedKind::Image,
            style: ReplacedStyle::default(),
            el_idx: None,
        });
    };
    let box_h = GLYPH_HEIGHT_UNITS * scale + LINE_GAP;
    // Resolved once (cascade + this element's own inline style — see `resolve_style`), reused
    // for both geometry (img's width/height) and paint (background/border-color/color/
    // border-radius on any replaced kind) — see `ReplacedStyle`'s doc comment. This is the same
    // one-off carve-out `img` already had for its own `style` attribute, extended to the full
    // cascade so a `<style>button{background:...}</style>` rule reaches a `<button>` too.
    let own_style = resolve_style(doc, el_idx, sheet);
    let rstyle = ReplacedStyle::from_box_style(&own_style);
    match tag {
        "input" | "select" | "textarea" => {
            let value = el.attr("value").unwrap_or("").to_string();
            let (w, h) = control_size(el, &own_style, tag, 140, box_h);
            InlineAtom::Replaced(ReplacedBox {
                w,
                h,
                kind: ReplacedKind::Input { value },
                style: rstyle,
                el_idx: Some(el_idx),
            })
        }
        "button" => {
            let text = own_text(doc, el_idx);
            let (w, h) = control_size(el, &own_style, tag, text_width(&text, scale) + 8, box_h);
            InlineAtom::Replaced(ReplacedBox {
                w,
                h,
                kind: ReplacedKind::Button { text, scale },
                style: rstyle,
                el_idx: Some(el_idx),
            })
        }
        "img" => {
            let w = own_style
                .width
                .or_else(|| el.attr("width").and_then(|v| v.parse().ok()));
            let h = own_style
                .height
                .or_else(|| el.attr("height").and_then(|v| v.parse().ok()));
            match (w, h) {
                (Some(w), Some(h)) if w > 0 && h > 0 => InlineAtom::Replaced(ReplacedBox {
                    w,
                    h,
                    kind: ReplacedKind::Image,
                    style: rstyle,
                    el_idx: Some(el_idx),
                }),
                // No declared size — an honest zero-box rather than an invented one. Still
                // carries `el_idx` (the element existed): a zero-size `ElementRect` is a real,
                // meaningful geometry answer ("this image has no target-size hit area at all"),
                // distinct from the element never appearing in the geometry map.
                _ => InlineAtom::Replaced(ReplacedBox {
                    w: 0,
                    h: 0,
                    kind: ReplacedKind::Image,
                    style: ReplacedStyle::default(),
                    el_idx: Some(el_idx),
                }),
            }
        }
        _ => InlineAtom::Replaced(ReplacedBox {
            w: 0,
            h: 0,
            kind: ReplacedKind::Image,
            style: ReplacedStyle::default(),
            el_idx: Some(el_idx),
        }),
    }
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
    let (extra_w, extra_h) = (pl + pr + 2 * bd, pt + pb + 2 * bd);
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
            // An attribute value is a content-box length even under `box-sizing: border-box`.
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

/// Direct text children only (not recursive) — used for `<button>` labels,
/// which show their own text without walking into nested markup the way
/// `collect_inline` does for real inline flow.
fn own_text(doc: &Document, el_idx: usize) -> String {
    let mut out = String::new();
    if let Some(el) = doc.elements.get(el_idx) {
        for child in &el.node.children {
            if let ChildRef::Text(idx) = child {
                if let Some(node) = doc.nodes.get(*idx) {
                    out.push_str(&node.node_value);
                    out.push(' ');
                }
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Greedy line-breaking over `atoms` within `content_w`, emitting `PaintOp`s
/// starting at `(x, y)`. Returns the total height consumed.
/// `geo`: accumulates [`ElementRect`]s for inline elements (via `Word`'s/`Replaced`'s owner) as a
/// side effect of placement — this is the only place word/replaced-box positions are actually
/// known, so it's also the only place their rects can be recorded.
#[allow(clippy::too_many_arguments)]
fn layout_inline(
    atoms: &[InlineAtom],
    x: i64,
    y: i64,
    content_w: i64,
    ops: &mut Vec<PaintOp>,
    geo: &mut HashMap<usize, ElementRect>,
) -> i64 {
    let mut lines: Vec<Vec<&InlineAtom>> = vec![Vec::new()];
    let mut line_w = 0i64;
    for atom in atoms {
        if let InlineAtom::Break = atom {
            lines.push(Vec::new());
            line_w = 0;
            continue;
        }
        let (aw, _) = atom_size(atom);
        let is_space = matches!(atom, InlineAtom::Space(_));
        let cur_empty = lines.last().unwrap().is_empty();
        if cur_empty && is_space {
            continue; // no leading space on a fresh line
        }
        if line_w + aw > content_w.max(1) && !cur_empty {
            lines.push(Vec::new());
            line_w = 0;
            if is_space {
                continue; // no leading space on the new line either
            }
        }
        lines.last_mut().unwrap().push(atom);
        line_w += aw;
    }

    let mut cy = y;
    let mut total = 0i64;
    for line in &lines {
        let mut line: Vec<&InlineAtom> = line.clone();
        while matches!(line.last(), Some(InlineAtom::Space(_))) {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        let line_h = line
            .iter()
            .map(|a| atom_size(a).1)
            .max()
            .unwrap_or(GLYPH_HEIGHT_UNITS * 2);
        let mut cx = x;
        for atom in &line {
            match atom {
                InlineAtom::Word(s, ink, scale, owner) => {
                    let w = text_width(s, *scale);
                    ops.push(PaintOp::Text {
                        x: cx,
                        y: cy,
                        s: s.clone(),
                        scale: *scale,
                        ink: *ink,
                    });
                    if let Some(owner_idx) = owner {
                        merge_rect(geo, *owner_idx, cx, cy, w, line_h);
                    }
                    cx += w;
                }
                InlineAtom::Space(scale) => cx += glyph_advance(*scale),
                InlineAtom::Replaced(r) => {
                    push_replaced_ops(r, cx, cy, ops);
                    if let Some(el_idx) = r.el_idx {
                        merge_rect(geo, el_idx, cx, cy, r.w, r.h);
                    }
                    cx += r.w;
                }
                InlineAtom::Break => {}
            }
        }
        let h = line_h + LINE_GAP;
        cy += h;
        total += h;
    }
    total
}

fn push_replaced_ops(r: &ReplacedBox, x: i64, y: i64, ops: &mut Vec<PaintOp>) {
    let bg = |default: Ink| r.style.bg.map(Ink::Custom).unwrap_or(default);
    let border = |default: Ink| r.style.border_color.map(Ink::Custom).unwrap_or(default);
    let text = |default: Ink| r.style.text_color.map(Ink::Custom).unwrap_or(default);
    let radius = r.style.radius;
    match &r.kind {
        ReplacedKind::Input { value } => {
            ops.push(PaintOp::FillRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: bg(Ink::Paper),
                radius,
            });
            ops.push(PaintOp::StrokeRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: border(Ink::ControlBorder),
                radius,
            });
            ops.push(PaintOp::Text {
                x: x + 4,
                y: y + 3,
                s: value.clone(),
                scale: 2,
                ink: text(Ink::Text),
            });
        }
        ReplacedKind::Button { text: label, scale } => {
            ops.push(PaintOp::FillRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: bg(Ink::ControlFill),
                radius,
            });
            ops.push(PaintOp::StrokeRect {
                x,
                y,
                w: r.w,
                h: r.h,
                ink: border(Ink::ControlBorder),
                radius,
            });
            // Centered in the border box; for the intrinsic size (`text_width + 8` x
            // `7 * scale + 6`) this is exactly the historical (+4, +3) offset.
            let tw = text_width(label, *scale);
            ops.push(PaintOp::Text {
                x: x + ((r.w - tw) / 2).max(0),
                y: y + ((r.h - GLYPH_HEIGHT_UNITS * scale) / 2).max(0),
                s: label.clone(),
                scale: *scale,
                ink: text(Ink::Text),
            });
        }
        ReplacedKind::Image => {
            if r.w > 0 && r.h > 0 {
                ops.push(PaintOp::FillRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: bg(Ink::ControlFill),
                    radius,
                });
                ops.push(PaintOp::StrokeRect {
                    x,
                    y,
                    w: r.w,
                    h: r.h,
                    ink: border(Ink::ControlBorder),
                    radius,
                });
            }
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// §5. BLOCK LAYOUT — recursive block-formatting context: real width/height,
// margin/padding/border, vertical stacking, with inline runs laid out inline.
// ─────────────────────────────────────────────────────────────────────────────

/// Lay out the whole page starting at the document's root element, within a
/// `viewport_w`-wide canvas. Returns paint ops in document order. `viewport_h`
/// isn't needed for layout itself — the painter clips anything outside the
/// canvas — but is accepted for symmetry with the caller's clip rect.
///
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
    _viewport_h: i64,
) -> (Vec<PaintOp>, Vec<ElementRect>) {
    let mut ops = Vec::new();
    let mut geo = HashMap::new();
    let sheet = crate::css::collect_stylesheet(doc);
    if let Some(root) = doc.document_element {
        layout_block(doc, &sheet, root, 0, 0, viewport_w, &mut ops, &mut geo);
    }
    let mut rects: Vec<ElementRect> = geo.into_values().collect();
    rects.sort_by_key(|r| r.el_idx);
    (ops, rects)
}

/// Lay out one block-level element at `(x, y)` with `avail_w` available for
/// its margin box. Returns the total margin-box height so the caller can
/// stack the next sibling under it.
#[allow(clippy::too_many_arguments)]
fn layout_block(
    doc: &Document,
    sheet: &crate::css::Stylesheet,
    el_idx: usize,
    x: i64,
    y: i64,
    avail_w: i64,
    ops: &mut Vec<PaintOp>,
    geo: &mut HashMap<usize, ElementRect>,
) -> i64 {
    let Some(el) = doc.elements.get(el_idx) else {
        return 0;
    };
    let tag = el.tag_name.to_ascii_lowercase();
    if display_for(&tag) == Display::None {
        return 0;
    }
    let style = resolve_style(doc, el_idx, sheet);
    let (pt, pr, pb, pl) = style.padding.resolve(ua_padding(&tag));
    let border = style.border.unwrap_or(0);
    let (mt, mut mr, mb, mut ml) = style.margin.resolve(ua_margin(&tag));

    // `margin: auto` horizontal centering (see module doc comment): only meaningful with an
    // explicit `width`, since padding/border are now known and needed to work out how much
    // horizontal space is actually left over in the containing block (`avail_w`) once the box's
    // own width/border/padding are accounted for.
    let extra_w = pl + pr + 2 * border;
    if style.width.is_some() && (style.margin_left_auto || style.margin_right_auto) {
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

    let content_x = x + ml + border + pl;
    let content_y = y + mt + border + pt;
    let content_w = apply_axis(
        style.width,
        style.min_width,
        style.max_width,
        extra_w,
        style.border_box,
        (avail_w - ml - mr - extra_w).max(0),
    );

    let ops_start = ops.len();

    let content_h = if tag == "hr" {
        ops.push(PaintOp::FillRect {
            x: content_x,
            y: content_y,
            w: content_w.max(1),
            h: 1,
            ink: Ink::ControlBorder,
            radius: 0,
        });
        1
    } else {
        layout_children(
            doc,
            sheet,
            el_idx,
            content_x,
            content_y,
            content_w,
            style.font_size_px,
            style.text_color,
            ops,
            geo,
        )
    };
    // `height` keeps its historical "at least this tall" meaning for block boxes; `min-height`
    // raises and `max-height` caps the result (CSS 2.1 §10.7: min wins over max).
    let content_h = {
        let extra_h = pt + pb + 2 * border;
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
    let bw = content_w + pl + pr + 2 * border;
    let bh = content_h + pt + pb + 2 * border;

    // Background paints BEHIND this element's own children, so it must land before `ops_start`
    // in paint order (`Canvas` paints ops sequentially, later ops on top) — inserted here rather
    // than appended, since `content_h`/`bh` (needed for an auto-height box) are only known now,
    // after `layout_children` already appended its ops from `ops_start` onward.
    if let Some(bg) = style.background {
        ops.insert(
            ops_start,
            PaintOp::FillRect {
                x: x + ml,
                y: y + mt,
                w: bw,
                h: bh,
                ink: Ink::Custom(bg),
                radius: style.border_radius,
            },
        );
    }

    if border > 0 {
        let border_ink = style
            .border_color
            .map(Ink::Custom)
            .unwrap_or(Ink::ControlBorder);
        ops.push(PaintOp::StrokeRect {
            x: x + ml,
            y: y + mt,
            w: bw,
            h: bh,
            ink: border_ink,
            radius: style.border_radius,
        });
    }

    if style.relative && (style.top != 0 || style.left != 0) {
        for op in &mut ops[ops_start..] {
            op.shift(style.left, style.top);
        }
    }

    // `relative` positioning shifts the already-painted ops (above) but not the geometry
    // recorded here — real CSS `position: relative` offsets the box visually while its
    // *layout* footprint (what a sibling flows around) stays put; `getBoundingClientRect()`
    // on a real browser, though, DOES report the shifted position, since that's where the box
    // actually paints. This engine's `ElementRect` matches the paint position (post-shift), not
    // the pre-shift layout footprint, since a11y geometry checks (target size, focus-obscured
    // overlap) care about where the element visually IS, not where flow would have put it.
    let (rect_x, rect_y) = if style.relative {
        (x + ml + style.left, y + mt + style.top)
    } else {
        (x + ml, y + mt)
    };
    merge_rect(geo, el_idx, rect_x, rect_y, bw, bh);

    mt + border + pt + content_h + pb + border + mb
}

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

/// Walk `el_idx`'s direct children, splitting them into block-level siblings
/// (each recursively laid out and stacked) and runs of inline-level content
/// (collected and line-broken together, so text and inline elements share a
/// line the way a real inline formatting context would). Returns the total
/// content height used. `font_size_px`/`text_color` are `el_idx`'s own
/// (already-parsed) CSS `font-size`/`color`, if any — they decide the scale
/// and ink for `el_idx`'s own direct text and inline descendants (see
/// `effective_font_scale`/`effective_ink`); block children parse their own
/// style independently via their own `layout_block` call.
// `sheet`/`text_color` pushed this over clippy's default 7-argument threshold; every parameter
// here is live recursive layout state (position/width/inherited style/stylesheet), not an
// ad-hoc grab-bag a struct would meaningfully simplify for this private, two-call-site helper.
#[allow(clippy::too_many_arguments)]
fn layout_children(
    doc: &Document,
    sheet: &crate::css::Stylesheet,
    el_idx: usize,
    x: i64,
    y: i64,
    content_w: i64,
    font_size_px: Option<i64>,
    text_color: Option<Color>,
    ops: &mut Vec<PaintOp>,
    geo: &mut HashMap<usize, ElementRect>,
) -> i64 {
    let Some(el) = doc.elements.get(el_idx) else {
        return 0;
    };
    let self_scale = effective_font_scale(&el.tag_name.to_ascii_lowercase(), font_size_px);
    let mut cy = y;
    let mut run: Vec<InlineAtom> = Vec::new();

    macro_rules! flush_run {
        () => {
            if !run.is_empty() {
                let h = layout_inline(&run, x, cy, content_w, ops, geo);
                cy += h;
                run.clear();
            }
        };
    }

    for cref in &el.node.children {
        match *cref {
            ChildRef::Text(idx) => {
                if let Some(node) = doc.nodes.get(idx) {
                    push_text(
                        &node.node_value,
                        effective_ink(Ink::Text, text_color),
                        self_scale,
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
                match display_for(&ctag) {
                    Display::None => {}
                    Display::Block => {
                        flush_run!();
                        let h = layout_block(doc, sheet, child_idx, x, cy, content_w, ops, geo);
                        cy += h;
                    }
                    Display::Replaced => {
                        ensure_boundary_space(&mut run);
                        run.push(replaced_atom(doc, sheet, child_idx, &ctag, self_scale));
                    }
                    Display::Inline => {
                        if ctag == "br" {
                            run.push(InlineAtom::Break);
                            continue;
                        }
                        let ink = if ctag == "a" {
                            Ink::Link
                        } else {
                            effective_ink(Ink::Text, text_color)
                        };
                        ensure_boundary_space(&mut run);
                        collect_inline(
                            doc,
                            sheet,
                            &child.node.children,
                            ink,
                            self_scale,
                            Some(child_idx),
                            &mut run,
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
mod tests;
