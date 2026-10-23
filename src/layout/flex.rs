//! CSS flexible box layout (CSS Flexible Box Layout Level 1, section 9), rich mode only.
//!
//! A `display: flex` (or `inline-flex`) box lays its children out along a main axis (row or
//! column, optionally reversed) and breaks them into lines when `flex-wrap` allows it. Sizing
//! follows the spec's algorithm: the flex base size, the hypothetical size clamped by min and
//! max, grow or shrink distribution with the freeze loop of 9.7, cross sizing (9.4), and the
//! justify-content, align-self and align-content placement of 9.5 and 9.6.
//!
//! Each item is laid out by [`super::layout_block`] (or [`super::layout_inline_rich`] for an
//! anonymous run of text) with its final content size forced through `Cx::flex_force`, so the
//! normal block code paints the item at the size the flex algorithm chose. Measurements run
//! through [`probe`], which throws away the paint and geometry it produces.
//!
//! Known simplifications, also listed in `docs/RENDER.md`: `align-*: baseline` is treated as
//! `flex-start`; `auto` margins are honoured on the main axis of rows only; intrinsic sizes are
//! measured from the laid-out content (text widths and the extents of boxes with a width) rather
//! than from a separate intrinsic-size pass.

use super::style::len_f32;
use super::*;
use crate::html_extract::algebra::{
    flex_auto_min, flex_clamp, flex_free, flex_freeze, flex_inflexible, flex_limit_free, flex_px,
    flex_raw_weight, flex_reduce, flex_share, flex_target,
};

/// Available width used for max-content measurements. Wide enough that no real line wraps, and
/// recognised by [`layout_flex`] as "no definite main size", so a flex container measured this
/// way sums its items instead of growing them.
pub(super) const INTRINSIC_AVAIL: i64 = 1 << 24;

const EPS: f64 = 1e-6;

/// A length that stays unresolved until the containing size is known (`%`), or is already px.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FlexLen {
    Px(f32),
    /// Fraction of the containing size (`50%` is `0.5`).
    Pct(f32),
}

/// `flex-basis`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Basis {
    Auto,
    Content,
    Len(FlexLen),
}

/// `flex-wrap`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Wrap {
    #[default]
    No,
    Yes,
    Reverse,
}

/// The alignment and distribution keywords shared by `justify-content`, `align-items`,
/// `align-self` and `align-content`. `Normal` means the property's initial behaviour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Pos {
    #[default]
    Normal,
    Start,
    End,
    Center,
    Stretch,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

/// The flex properties of one element. Container properties apply when `container` is set;
/// item properties apply to the element as a flex item.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FlexStyle {
    /// `display: flex` or `inline-flex`.
    pub container: bool,
    /// `true` for `row`, `false` for `column`.
    pub row: bool,
    /// `row-reverse` / `column-reverse`.
    pub reverse: bool,
    pub wrap: Wrap,
    pub justify: Pos,
    pub align_items: Pos,
    pub align_content: Pos,
    pub align_self: Pos,
    pub order: i32,
    pub grow: f32,
    pub shrink: f32,
    pub basis: Basis,
    pub row_gap: Option<FlexLen>,
    pub col_gap: Option<FlexLen>,
}

impl Default for FlexStyle {
    fn default() -> Self {
        FlexStyle {
            container: false,
            row: true,
            reverse: false,
            wrap: Wrap::No,
            justify: Pos::Normal,
            align_items: Pos::Normal,
            align_content: Pos::Normal,
            align_self: Pos::Normal,
            order: 0,
            grow: 0.0,
            shrink: 1.0,
            basis: Basis::Auto,
            row_gap: None,
            col_gap: None,
        }
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Declarations
// ─────────────────────────────────────────────────────────────────────────────

fn pos_of(v: &str) -> Option<Pos> {
    Some(match v {
        "normal" => Pos::Normal,
        "stretch" => Pos::Stretch,
        // `baseline` falls back to `flex-start`; see the module doc comment.
        "flex-start" | "start" | "self-start" | "left" | "baseline" | "first baseline" => {
            Pos::Start
        }
        "flex-end" | "end" | "self-end" | "right" => Pos::End,
        "center" => Pos::Center,
        "space-between" => Pos::SpaceBetween,
        "space-around" => Pos::SpaceAround,
        "space-evenly" => Pos::SpaceEvenly,
        _ => return None,
    })
}

fn flex_len_of(v: &str, ctx: &LenCtx) -> Option<FlexLen> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .map(|n| FlexLen::Pct(n / 100.0));
    }
    len_f32(v, ctx).map(FlexLen::Px)
}

fn basis_of(v: &str, ctx: &LenCtx) -> Option<Basis> {
    match v.trim() {
        "auto" => Some(Basis::Auto),
        "content" => Some(Basis::Content),
        other => flex_len_of(other, ctx).map(Basis::Len),
    }
}

/// Set `row`/`reverse` from a `flex-direction` keyword; `false` if it is not one.
fn set_direction(fl: &mut FlexStyle, v: &str) -> bool {
    let (row, reverse) = match v {
        "row" => (true, false),
        "row-reverse" => (true, true),
        "column" => (false, false),
        "column-reverse" => (false, true),
        _ => return false,
    };
    fl.row = row;
    fl.reverse = reverse;
    true
}

fn set_wrap(fl: &mut FlexStyle, v: &str) -> bool {
    fl.wrap = match v {
        "nowrap" => Wrap::No,
        "wrap" => Wrap::Yes,
        "wrap-reverse" => Wrap::Reverse,
        _ => return false,
    };
    true
}

/// Apply one declaration to `fl` if it is a flex property. Unknown values are ignored, as a
/// browser ignores an invalid declaration.
pub(super) fn apply_flex(fl: &mut FlexStyle, prop: &str, val: &str, ctx: &LenCtx) {
    let v = val.trim().to_ascii_lowercase();
    match prop {
        "display" => fl.container = matches!(v.as_str(), "flex" | "inline-flex"),
        "flex-direction" => {
            set_direction(fl, &v);
        }
        "flex-wrap" => {
            set_wrap(fl, &v);
        }
        "flex-flow" => {
            for t in v.split_whitespace() {
                if !set_direction(fl, t) {
                    set_wrap(fl, t);
                }
            }
        }
        "justify-content" => {
            if let Some(p) = pos_of(&v) {
                fl.justify = p;
            }
        }
        "align-items" => {
            if let Some(p) = pos_of(&v) {
                fl.align_items = p;
            }
        }
        "align-content" => {
            if let Some(p) = pos_of(&v) {
                fl.align_content = p;
            }
        }
        "align-self" => {
            if let Some(p) = pos_of(&v) {
                fl.align_self = p;
            }
        }
        "order" => {
            if let Ok(n) = v.parse::<i32>() {
                fl.order = n;
            }
        }
        "flex-grow" => {
            if let Some(n) = flex_factor_of(&v) {
                fl.grow = n;
            }
        }
        "flex-shrink" => {
            if let Some(n) = flex_factor_of(&v) {
                fl.shrink = n;
            }
        }
        "flex-basis" => {
            if let Some(b) = basis_of(val, ctx) {
                fl.basis = b;
            }
        }
        "flex" => apply_flex_shorthand(fl, &v, ctx),
        "gap" => {
            let toks: Vec<&str> = val.split_whitespace().collect();
            if let Some(first) = toks.first().and_then(|t| flex_len_of(t, ctx)) {
                fl.row_gap = Some(first);
                fl.col_gap = toks
                    .get(1)
                    .and_then(|t| flex_len_of(t, ctx))
                    .or(Some(first));
            }
        }
        "row-gap" => fl.row_gap = flex_len_of(val, ctx),
        "column-gap" => fl.col_gap = flex_len_of(val, ctx),
        _ => {}
    }
}

/// `flex: none | auto | <grow> [<shrink>] [<basis>] | <basis>`. Omitted parts take their
/// shorthand defaults: grow 1, shrink 1, basis `0%` once a number is given.
fn apply_flex_shorthand(fl: &mut FlexStyle, v: &str, ctx: &LenCtx) {
    match v {
        "none" => {
            fl.grow = 0.0;
            fl.shrink = 0.0;
            fl.basis = Basis::Auto;
            return;
        }
        "auto" => {
            fl.grow = 1.0;
            fl.shrink = 1.0;
            fl.basis = Basis::Auto;
            return;
        }
        "initial" => {
            fl.grow = 0.0;
            fl.shrink = 1.0;
            fl.basis = Basis::Auto;
            return;
        }
        _ => {}
    }
    let mut grow = None;
    let mut shrink = None;
    let mut basis = None;
    for t in v.split_whitespace() {
        if let Some(n) = flex_factor_of(t) {
            if grow.is_none() {
                grow = Some(n);
            } else if shrink.is_none() {
                shrink = Some(n);
            }
        } else if t.parse::<f32>().is_ok() {
            // A number that is not a valid factor (negative, `inf`, `NaN`) invalidates the value.
            return;
        } else if let Some(b) = basis_of(t, ctx) {
            basis = Some(b);
        } else {
            return;
        }
    }
    let number_only = basis.is_none() && grow.is_some();
    fl.grow = grow.unwrap_or(1.0);
    fl.shrink = shrink.unwrap_or(1.0);
    fl.basis = basis.unwrap_or(if number_only {
        Basis::Len(FlexLen::Pct(0.0))
    } else {
        Basis::Len(FlexLen::Px(0.0))
    });
}

// ─────────────────────────────────────────────────────────────────────────────
// Items
// ─────────────────────────────────────────────────────────────────────────────

pub(super) enum Kind {
    /// An element child, laid out as a block box.
    Boxed(usize),
    /// Consecutive text (or one replaced element), wrapped in an anonymous flex item.
    Run(Vec<InlineAtom>),
}

pub(super) struct Item {
    pub(super) kind: Kind,
    pub(super) fl: FlexStyle,
    /// Physical margins `[top, right, bottom, left]`, in px.
    pub(super) margin: [i64; 4],
    /// Padding plus border per side, `[top, right, bottom, left]`.
    pub(super) pad: [i64; 4],
    /// `margin-left: auto`, `margin-right: auto`.
    pub(super) auto_lr: (bool, bool),
    /// Declared content-box sizes (`box-sizing` already applied).
    pub(super) fixed_w: Option<f64>,
    pub(super) fixed_h: Option<f64>,
    pub(super) min_w: Option<f64>,
    pub(super) max_w: Option<f64>,
    pub(super) min_h: Option<f64>,
    pub(super) max_h: Option<f64>,
    /// Flex base size and the clamp range of the main size, content-box.
    pub(super) base: f64,
    pub(super) lo: f64,
    pub(super) hi: Option<f64>,
    /// Hypothetical main size: the base size clamped to `[lo, hi]`.
    pub(super) hypo: f64,
    /// Resolved main size after the flexible-length algorithm.
    pub(super) target: f64,
    /// Content-box cross size. Set before the main size for a column item; for a row item it is
    /// the declared height or the natural height at the resolved width.
    pub(super) cross: f64,
    /// `true` when `cross` came from a declared size, so `stretch` does not override it.
    pub(super) cross_fixed: bool,
    /// Flex base size, used min and max main sizes and the resolved main size, in units.
    pub(super) base_u: u64,
    pub(super) lo_u: u64,
    pub(super) hi_u: Option<u64>,
    pub(super) target_u: u64,
    /// A scroll container (any non-`visible` overflow): its automatic minimum size is zero.
    pub(super) scroll: bool,
}

impl Item {
    pub(super) fn new(kind: Kind, fl: FlexStyle) -> Item {
        Item {
            kind,
            fl,
            margin: [0; 4],
            pad: [0; 4],
            auto_lr: (false, false),
            fixed_w: None,
            fixed_h: None,
            min_w: None,
            max_w: None,
            min_h: None,
            max_h: None,
            base: 0.0,
            lo: 0.0,
            hi: None,
            hypo: 0.0,
            target: 0.0,
            cross: 0.0,
            cross_fixed: false,
            base_u: 0,
            lo_u: 0,
            hi_u: None,
            target_u: 0,
            scroll: false,
        }
    }

    pub(super) fn boxed(cx: &mut Cx, idx: usize, content_w: i64, own: &Inh) -> Item {
        let r = cx.resolve(idx, content_w, own);
        let s = r.style;
        let (mt, mr, mb, ml) = s.margin.resolve((0, 0, 0, 0));
        let (mt, mr, mb, ml) = (ext_px(mt), ext_px(mr), ext_px(mb), ext_px(ml));
        let (pt, pr, pb, pl) = s.padding.resolve((0, 0, 0, 0));
        let (pt, pr, pb, pl) = (ext_px(pt), ext_px(pr), ext_px(pb), ext_px(pl));
        let bd = r.rich.resolved_borders(r.own.ink());
        let (bt, br, bb, bl) = (
            ext_px(bd[0].0),
            ext_px(bd[1].0),
            ext_px(bd[2].0),
            ext_px(bd[3].0),
        );
        let extra_w = pl + pr + bl + br;
        let extra_h = pt + pb + bt + bb;
        let conv = |v: i64, extra: i64| {
            (if s.border_box {
                v.saturating_sub(extra).max(0)
            } else {
                v.max(0)
            }) as f64
        };
        let mut it = Item::new(Kind::Boxed(idx), r.rich.flex);
        it.margin = [mt, mr, mb, ml];
        it.pad = [pt + bt, pr + br, pb + bb, pl + bl];
        it.auto_lr = (s.margin_left_auto, s.margin_right_auto);
        it.fixed_w = s.width.map(|v| conv(v, extra_w));
        it.fixed_h = s.height.map(|v| conv(v, extra_h));
        it.min_w = s.min_width.map(|v| conv(v, extra_w));
        it.max_w = s.max_width.map(|v| conv(v, extra_w));
        it.min_h = s.min_height.map(|v| conv(v, extra_h));
        it.max_h = s.max_height.map(|v| conv(v, extra_h));
        it.scroll = r.rich.overflow_x != super::rich::Overflow::Visible
            || r.rich.overflow_y != super::rich::Overflow::Visible;
        it
    }

    /// Margin plus padding plus border along the main (`row`) or cross axis.
    pub(super) fn ext(&self, row: bool, main: bool) -> f64 {
        let horizontal = row == main;
        let (a, b) = if horizontal { (1, 3) } else { (0, 2) };
        ((self.margin[a] + self.margin[b] + self.pad[a] + self.pad[b]) as f64).max(0.0)
    }

    /// Margin plus padding along the main axis in units, signed: a negative margin shrinks the
    /// outer size (CSS outer-size arithmetic).
    pub(super) fn ext_u(&self, row: bool) -> i64 {
        let (a, b) = if row { (1, 3) } else { (0, 2) };
        (self.margin[a] + self.margin[b] + self.pad[a] + self.pad[b]) * 64
    }

    /// The main-axis start side (left for a row, top for a column) in units.
    pub(super) fn ext_start_u(&self, row: bool) -> i64 {
        let s = if row { 3 } else { 0 };
        (self.margin[s] + self.pad[s]) * 64
    }

    pub(super) fn ext_main(&self, row: bool) -> f64 {
        self.ext_u(row) as f64 / UNITS
    }

    pub(super) fn ext_cross(&self, row: bool) -> f64 {
        self.ext(row, false)
    }

    pub(super) fn fixed_main(&self, row: bool) -> Option<f64> {
        if row {
            self.fixed_w
        } else {
            self.fixed_h
        }
    }

    pub(super) fn min_main(&self, row: bool) -> Option<f64> {
        if row {
            self.min_w
        } else {
            self.min_h
        }
    }

    pub(super) fn max_main(&self, row: bool) -> Option<f64> {
        if row {
            self.max_w
        } else {
            self.max_h
        }
    }
}

/// Clamp `v` to `[lo, hi]`, with the minimum winning when the bounds cross (CSS 2.1 10.4).
fn clamp_px(v: f64, lo: Option<f64>, hi: Option<f64>) -> f64 {
    let mut x = v;
    if let Some(h) = hi {
        x = x.min(h);
    }
    if let Some(l) = lo {
        x = x.max(l);
    }
    x
}

fn gap_px(g: Option<FlexLen>, base: f64) -> f64 {
    match g {
        None => 0.0,
        Some(FlexLen::Px(v)) => v as f64,
        Some(FlexLen::Pct(p)) => p as f64 * base,
    }
}

fn align_of(fl: &FlexStyle, it: &Item) -> Pos {
    if it.fl.align_self != Pos::Normal {
        it.fl.align_self
    } else {
        fl.align_items
    }
}

/// Collect the flex items of `el_idx`: element children (blockified), contiguous text as
/// anonymous items, and replaced elements as single-atom items. Absolutely positioned children
/// are deferred exactly as [`layout_children`] defers them.
pub(super) fn collect_items(
    cx: &mut Cx,
    el_idx: usize,
    (x, y): (i64, i64),
    content_w: i64,
    own: &Inh,
) -> Vec<Item> {
    let doc = cx.doc;
    let Some(el) = doc.elements.get(el_idx) else {
        return Vec::new();
    };
    let tc = TextCtx {
        inh: own.clone(),
        ink: own.ink(),
        scale: 0,
        chain: std::rc::Rc::new(vec![(el_idx, own.ws)]),
    };
    let mut items: Vec<Item> = Vec::new();
    let mut run: Vec<InlineAtom> = Vec::new();
    fn flush(run: &mut Vec<InlineAtom>, items: &mut Vec<Item>) {
        if !run.is_empty() {
            items.push(Item::new(
                Kind::Run(std::mem::take(run)),
                FlexStyle::default(),
            ));
        }
    }
    for cref in &el.node.children {
        match *cref {
            ChildRef::Text(idx) => {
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
            ChildRef::Element(ci) => {
                let Some(child) = doc.elements.get(ci) else {
                    continue;
                };
                let ctag = child.tag_name.to_ascii_lowercase();
                let disp = cx.display_of(ci, &ctag, content_w, own);
                if disp == Display::None || ctag == "br" {
                    continue;
                }
                let r = cx.resolve(ci, content_w, own);
                if matches!(r.rich.position, Position::Absolute | Position::Fixed) {
                    let fi = if r.rich.position == Position::Fixed {
                        0
                    } else {
                        cx.frames.iter().rposition(|f| f.positioned).unwrap_or(0)
                    };
                    if let Some(f) = cx.frames.get_mut(fi) {
                        f.deferred.push(Deferred {
                            idx: ci,
                            static_x: x,
                            static_y: y,
                            inh: own.clone(),
                        });
                    }
                    continue;
                }
                if disp == Display::Replaced {
                    let a = replaced_atom(cx, ci, &ctag, &tc);
                    flush(&mut run, &mut items);
                    items.push(Item::new(Kind::Run(vec![a]), FlexStyle::default()));
                    continue;
                }
                flush(&mut run, &mut items);
                cx.flex_grid_items.insert(ci);
                items.push(Item::boxed(cx, ci, content_w, own));
            }
        }
    }
    flush(&mut run, &mut items);
    items
}

// ─────────────────────────────────────────────────────────────────────────────
// Measurement
// ─────────────────────────────────────────────────────────────────────────────

/// What a [`probe`] observed while it ran. Its paint and geometry were discarded.
struct Probe<T> {
    out: T,
    /// Widest line placed by the inline layout (see `Cx::max_line`).
    widest: i64,
    /// Right edge of the widest box that had a declared or forced width (see `Cx::max_fixed`).
    fixed: i64,
}

/// Run `f` with the paint, geometry and measurement accumulators swapped out, so that a
/// measurement leaves no trace in the layout.
fn probe<T>(cx: &mut Cx, f: impl FnOnce(&mut Cx) -> T) -> Probe<T> {
    let saved_ops = std::mem::take(&mut cx.ops);
    let saved_geo = std::mem::take(&mut cx.geo);
    let saved_line = std::mem::replace(&mut cx.max_line, 0);
    let saved_fixed = std::mem::replace(&mut cx.max_fixed, 0);
    let saved_w = cx.inline_w;
    let saved_base = cx.last_baseline.take();
    let saved_bfcs = super::float::mark(cx);
    cx.z_stack.push(Vec::new());
    cx.ext_stack.push((0, 0));
    let out = f(cx);
    super::float::restore(cx, saved_bfcs);
    cx.ext_stack.pop();
    cx.z_stack.pop();
    let widest = std::mem::replace(&mut cx.max_line, saved_line);
    let fixed = std::mem::replace(&mut cx.max_fixed, saved_fixed);
    cx.ops = saved_ops;
    cx.geo = saved_geo;
    cx.inline_w = saved_w;
    cx.last_baseline = saved_base;
    Probe { out, widest, fixed }
}

/// [`probe`] for the box `idx` itself: its own box is left out of the reach it reports.
fn probe_item<T>(cx: &mut Cx, idx: usize, f: impl FnOnce(&mut Cx) -> T) -> Probe<T> {
    let prev = cx.measure_root.replace(idx);
    let out = probe(cx, f);
    cx.measure_root = prev;
    out
}

/// Run `f` with the content size of `idx` forced to `force` (`(width, height)`, content-box).
pub(super) fn with_force<T>(
    cx: &mut Cx,
    idx: usize,
    force: (Option<i64>, Option<i64>),
    f: impl FnOnce(&mut Cx) -> T,
) -> T {
    let prev = cx.flex_force.insert(idx, force);
    let out = f(cx);
    match prev {
        Some(p) => {
            cx.flex_force.insert(idx, p);
        }
        None => {
            cx.flex_force.remove(&idx);
        }
    }
    out
}

/// Min-content and max-content content-box widths of an item. The max-content width is the
/// widest line of its text, or the right edge of its widest sized box, measured from the
/// content origin. The min-content width is the same measurement at zero width.
pub(super) fn intrinsic(cx: &mut Cx, it: &Item, own: &Inh) -> (f64, f64) {
    match &it.kind {
        Kind::Boxed(idx) => {
            let idx = *idx;
            let off = it.margin[3] + it.pad[3];
            let max = probe_item(cx, idx, |cx| {
                layout_block(cx, idx, 0, 0, INTRINSIC_AVAIL, own)
            });
            let min = probe_item(cx, idx, |cx| layout_block(cx, idx, 0, 0, 0, own));
            let mx = max.widest.max(max.fixed - off).max(0);
            let mn = min.widest.max(min.fixed - off).max(0);
            (mn as f64, mx as f64)
        }
        Kind::Run(atoms) => {
            let max = probe(cx, |cx| {
                layout_inline_rich(cx, atoms, 0, 0, INTRINSIC_AVAIL, own)
            });
            let min = probe(cx, |cx| layout_inline_rich(cx, atoms, 0, 0, 0, own));
            (min.widest as f64, max.widest as f64)
        }
    }
}

/// Margin-box height of an item laid out at content width `w` (the margin box of a block, the
/// height of an anonymous run).
pub(super) fn item_height(cx: &mut Cx, it: &Item, own: &Inh, w: i64, avail: i64) -> i64 {
    match &it.kind {
        Kind::Boxed(idx) => {
            let idx = *idx;
            probe(cx, |cx| {
                with_force(cx, idx, (Some(w), None), |cx| {
                    layout_block(cx, idx, 0, 0, avail, own)
                })
            })
            .out
        }
        Kind::Run(atoms) => probe(cx, |cx| layout_inline_rich(cx, atoms, 0, 0, w, own)).out,
    }
}

/// Content-box size of an item along the main axis when it has no declared size.
fn content_main(cx: &mut Cx, it: &Item, own: &Inh, row: bool, avail: i64) -> f64 {
    if row {
        intrinsic(cx, it, own).1
    } else {
        let w = it.cross.round() as i64;
        let h = item_height(cx, it, own, w, avail) as f64;
        (h - it.ext_main(false)).max(0.0)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// The algorithm
// ─────────────────────────────────────────────────────────────────────────────

/// Largest layout size the flex kernels take (`MoliSpec.Flex.freeCap`, `u32::MAX` units).
const FREE_CAP: u64 = 4_294_967_295;

/// Most items a line may hold and still be flexed: `FlexLine.MaxItems` in `proof/MoliProofs.lean`,
/// the bound under which every `u64` weight sum of the kernels stays below `2^63`. Longer lines
/// keep their hypothetical sizes.
const FLEX_MAX_ITEMS: usize = 262_144;

/// Layout units per pixel (Chromium `LayoutUnit`: 1/64 px).
pub(super) const UNITS: f64 = 64.0;

/// Largest margin, padding or border a flex item keeps, in px: `2^25` px, the range of Chromium's
/// `LayoutUnit` in layout units. A larger value saturates to this bound, so every outer-size sum
/// of the flex algorithm stays inside `i64` and `u64` (`MaxItems` items of at most `2^34` units).
const EXT_PX_LIM: i64 = 1 << 25;

/// A margin, padding or border value saturated into `[-EXT_PX_LIM, EXT_PX_LIM]`.
pub(super) fn ext_px(v: i64) -> i64 {
    v.clamp(-EXT_PX_LIM, EXT_PX_LIM)
}

/// A length in layout units, saturated into `[0, FREE_CAP]`.
pub(super) fn units_of(px: f64) -> u64 {
    (px * UNITS).round().clamp(0.0, FREE_CAP as f64) as u64
}

/// A signed px value in layout units, rounded to the nearest unit.
fn signed_units(px: f64) -> i64 {
    (px * UNITS).round() as i64
}

/// One item of a line in layout units, as the kernels take it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct UnitItem {
    pub(super) base: u64,
    pub(super) lo: u64,
    pub(super) hi: Option<u64>,
    pub(super) grow: u32,
    pub(super) shrink: u32,
}

/// Flex factor in millionths, saturated into `u32`.
pub(super) fn factor_units(f: f32) -> u32 {
    (f as f64 * 1e6).round().clamp(0.0, u32::MAX as f64) as u32
}

/// The clamp of a value to an item's `[lo, hi]` (`flex_clamp`).
fn clamp_item(v: u64, it: &UnitItem) -> u64 {
    flex_clamp(v, it.lo, it.hi.is_some(), it.hi.unwrap_or(0))
}

/// One item during the loop of 9.7 step 5 (`MoliSpec.Flex.Slot`).
#[derive(Clone, Copy, Debug)]
struct Slot {
    item: UnitItem,
    frozen: bool,
    target: u64,
}

/// The item's flex factor in use: grow when growing, shrink otherwise.
fn factor_of(grow: bool, it: &UnitItem) -> u32 {
    if grow {
        it.grow
    } else {
        it.shrink
    }
}

/// The size an item takes in the free-space sums of 9.7 steps 4 and 5b.
fn slot_size(s: &Slot) -> u64 {
    if s.frozen {
        s.target
    } else {
        s.item.base
    }
}

/// One pass of the loop of 9.7 step 5 over the unfrozen items, with the kernels in the order of
/// `MoliSpec.Flex.round`: remaining free space, weights, cumulative shares, targets, freezing.
fn flex_round(grow: bool, cap: u64, fixed: u64, initial: u32, slots: &mut [Slot]) {
    let size_sum: u64 = slots.iter().map(slot_size).sum();
    let remaining = flex_limit_free(
        flex_free(cap, fixed + size_sum).1,
        initial,
        slots
            .iter()
            .map(|s| {
                if s.frozen {
                    0
                } else {
                    u64::from(factor_of(grow, &s.item))
                }
            })
            .sum(),
    );
    let raw: Vec<u64> = slots
        .iter()
        .map(|s| {
            if s.frozen {
                0
            } else {
                flex_raw_weight(grow, factor_of(grow, &s.item), s.item.base as u32)
            }
        })
        .collect();
    let total: u64 = raw.iter().sum();
    let weights: Vec<u64> = raw
        .iter()
        .map(|&r| flex_reduce(r, total).1 as u64)
        .collect();
    let weight_total: u64 = weights.iter().sum();
    let mut before = 0u64;
    let shares: Vec<u64> = weights
        .iter()
        .map(|&w| {
            let share = flex_share(remaining, before as u32, w as u32, weight_total as u32).1;
            before += w;
            share as u64
        })
        .collect();
    let targets: Vec<(u64, u64, u64)> = slots
        .iter()
        .zip(&shares)
        .map(|(s, &share)| {
            if s.frozen {
                (0, 0, 0)
            } else {
                flex_target(
                    grow,
                    s.item.base,
                    share,
                    s.item.lo,
                    s.item.hi.is_some(),
                    s.item.hi.unwrap_or(0),
                )
            }
        })
        .collect();
    let sum_min: u64 = targets.iter().map(|t| t.1).sum();
    let sum_max: u64 = targets.iter().map(|t| t.2).sum();
    for (s, &(c, vmin, vmax)) in slots.iter_mut().zip(&targets) {
        if !s.frozen && flex_freeze(sum_min, sum_max, vmin, vmax) {
            s.frozen = true;
            s.target = c;
        }
    }
}

/// The flexible-length resolution of CSS Flexbox 9.7 for one line, in layout units. `cap` is the
/// container's room (inner main size plus the magnitudes of negative outer extras) and `fixed`
/// the gaps plus the positive outer extras; `None` room means no item flexes. Returns each
/// item's final main size: `MoliSpec.Flex.resolveLine`, the loop run with fuel = item count.
///
/// A line outside the kernels' domain keeps its hypothetical sizes, as a line of more than
/// `FLEX_MAX_ITEMS` items does: a room above `FREE_CAP` units, or fixed space above `FREE_CAP`
/// units (huge negative margins or gaps). `FlexLine.flex_line_binding` covers exactly the lines
/// this function flexes.
pub(super) fn resolve_units(cap: Option<u64>, fixed: u64, items: &[UnitItem]) -> Vec<u64> {
    let Some(cap) = cap else {
        return items.iter().map(|it| clamp_item(it.base, it)).collect();
    };
    if items.len() > FLEX_MAX_ITEMS || cap > FREE_CAP || fixed > FREE_CAP {
        return items.iter().map(|it| clamp_item(it.base, it)).collect();
    }
    let hypo: Vec<u64> = items.iter().map(|it| clamp_item(it.base, it)).collect();
    let (grow, _) = flex_free(cap, fixed + hypo.iter().sum::<u64>());
    let mut slots: Vec<Slot> = items
        .iter()
        .zip(&hypo)
        .map(|(it, &h)| {
            if flex_inflexible(grow, factor_of(grow, it), it.base, h) {
                Slot {
                    item: *it,
                    frozen: true,
                    target: h,
                }
            } else {
                Slot {
                    item: *it,
                    frozen: false,
                    target: it.base,
                }
            }
        })
        .collect();
    let initial = flex_free(cap, fixed + slots.iter().map(slot_size).sum::<u64>()).1;
    for _ in 0..items.len() {
        if slots.iter().all(|s| s.frozen) {
            break;
        }
        flex_round(grow, cap, fixed, initial, &mut slots);
    }
    slots
        .iter()
        .map(|s| {
            if s.frozen {
                s.target
            } else {
                clamp_item(s.item.base, &s.item)
            }
        })
        .collect()
}

/// Pixel of a unit edge relative to the line origin: the snapped edge (`flex_px`), with the
/// origin shifted by `shift` units (a multiple of 64, so the shift is exact).
fn snap_edge(units: i64, shift: i64) -> i64 {
    flex_px((units + shift) as u64) as i64 - shift / 64
}

/// A CSS `<number>` usable as a flex factor: finite and not negative. Anything else (a sign,
/// `inf`, `NaN`, a malformed token) is an invalid value and leaves the declaration unapplied.
fn flex_factor_of(v: &str) -> Option<f32> {
    let t = v.trim();
    let body = t.strip_prefix('+').unwrap_or(t);
    let starts_ok = body.starts_with(|c: char| c.is_ascii_digit() || c == '.');
    let chars_ok = body
        .chars()
        .all(|c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    if !(starts_ok && chars_ok) {
        return None;
    }
    let n: f32 = body.parse().ok()?;
    (n.is_finite() && n >= 0.0).then_some(n)
}

/// Main-axis offsets of one line for `justify-content`: the leading offset and the space added
/// between items.
fn justify_offsets(justify: Pos, free: f64, count: usize) -> (f64, f64) {
    if free < 0.0 {
        return match justify {
            Pos::End => (free, 0.0),
            Pos::Center | Pos::SpaceAround | Pos::SpaceEvenly => (free / 2.0, 0.0),
            _ => (0.0, 0.0),
        };
    }
    match justify {
        Pos::End => (free, 0.0),
        Pos::Center => (free / 2.0, 0.0),
        Pos::SpaceBetween if count > 1 => (0.0, free / (count - 1) as f64),
        Pos::SpaceAround => {
            let each = free / count.max(1) as f64;
            (each / 2.0, each)
        }
        Pos::SpaceEvenly => {
            let each = free / (count + 1) as f64;
            (each, each)
        }
        _ => (0.0, 0.0),
    }
}

/// Container's definite content height: a forced height from a flex parent, or a declared
/// `height`.
pub(super) fn container_definite_h(cx: &Cx, el_idx: usize, rs: &Resolved) -> Option<f64> {
    if let Some((_, Some(h))) = cx.flex_force.get(&el_idx) {
        return Some(*h as f64);
    }
    let s = rs.style;
    let h = s.height?;
    let (pt, _, pb, _) = s.padding.resolve((0, 0, 0, 0));
    let bd = rs.rich.resolved_borders(rs.own.ink());
    let extra = ext_px(pt) + ext_px(pb) + ext_px(bd[0].0) + ext_px(bd[2].0);
    Some(if s.border_box {
        h.saturating_sub(extra).max(0)
    } else {
        h.max(0)
    } as f64)
}

/// Lay out the flex container `el_idx` whose content box starts at `(x, y)` and is
/// `content_w` wide. Returns the content height the container's flow needs.
pub(super) fn layout_flex(
    cx: &mut Cx,
    el_idx: usize,
    x: i64,
    y: i64,
    content_w: i64,
    rs: &Resolved,
) -> i64 {
    let fl = rs.rich.flex;
    let row = fl.row;
    let own = &rs.own;
    let mut items = collect_items(cx, el_idx, (x, y), content_w, own);
    if items.is_empty() {
        return 0;
    }
    items.sort_by_key(|it| it.fl.order);
    let cw = content_w as f64;
    let intrinsic_pass = content_w >= INTRINSIC_AVAIL;
    let definite_h = container_definite_h(cx, el_idx, rs);
    let main_inner: Option<f64> = if row {
        (!intrinsic_pass).then_some(cw)
    } else {
        definite_h
    };
    let cross_inner: Option<f64> = if row { definite_h } else { Some(cw) };
    let main_gap = gap_px(if row { fl.col_gap } else { fl.row_gap }, cw);
    let cross_gap = gap_px(if row { fl.row_gap } else { fl.col_gap }, cw);
    let n = items.len();
    let stretch = |it: &Item| matches!(align_of(&fl, it), Pos::Normal | Pos::Stretch);
    let (main_origin, cross_origin) = if row {
        (x as f64, y as f64)
    } else {
        (y as f64, x as f64)
    };

    // 1. Column items: the cross size (width) is known before the main size (height).
    if !row {
        for i in 0..n {
            let avail_c = (cw - items[i].ext_cross(false)).max(0.0);
            let c = match items[i].fixed_w {
                Some(f) => f,
                None if stretch(&items[i]) => avail_c,
                None => intrinsic(cx, &items[i], own).1.min(avail_c),
            };
            items[i].cross = clamp_px(c, items[i].min_w, items[i].max_w);
            items[i].cross_fixed = items[i].fixed_w.is_some();
        }
    }

    // 2. Flex base size, hypothetical size and the clamp range along the main axis. The used
    //    minimum of an item without `min-*` is the automatic minimum size (CSS Flexbox 4.5),
    //    in units, through the kernel.
    for i in 0..n {
        let basis = match items[i].fl.basis {
            Basis::Len(FlexLen::Px(v)) => Some(v as f64),
            Basis::Len(FlexLen::Pct(p)) => main_inner.map(|m| m * p as f64),
            Basis::Auto => items[i].fixed_main(row),
            Basis::Content => None,
        };
        let base = match basis {
            Some(v) => v.max(0.0),
            None => content_main(cx, &items[i], own, row, content_w),
        };
        let lo_u = match items[i].min_main(row) {
            Some(m) => units_of(m),
            None => {
                let minc = if row {
                    intrinsic(cx, &items[i], own).0
                } else {
                    content_main(cx, &items[i], own, row, content_w)
                };
                let spec = items[i].fixed_main(row);
                let max = items[i].max_main(row);
                flex_auto_min(
                    units_of(minc),
                    spec.is_some(),
                    spec.map_or(0, units_of),
                    max.is_some(),
                    max.map_or(0, units_of),
                    items[i].scroll,
                )
            }
        };
        let hi = items[i].max_main(row);
        let it = &mut items[i];
        it.base = base;
        it.base_u = units_of(base);
        it.lo_u = lo_u;
        it.hi_u = hi.map(units_of);
        it.lo = lo_u as f64 / UNITS;
        it.hi = hi;
        it.hypo = clamp_px(base, Some(it.lo), hi);
    }

    // 3. Break the items into lines (9.3).
    let wrap = fl.wrap != Wrap::No && main_inner.is_some();
    let mut lines: Vec<Vec<usize>> = Vec::new();
    let mut cur: Vec<usize> = Vec::new();
    let mut cur_len = 0.0;
    for i in 0..n {
        let outer = items[i].hypo + items[i].ext_main(row);
        if wrap
            && !cur.is_empty()
            && cur_len + main_gap + outer > main_inner.unwrap_or(f64::INFINITY) + EPS
        {
            lines.push(std::mem::take(&mut cur));
            cur_len = 0.0;
        }
        if !cur.is_empty() {
            cur_len += main_gap;
        }
        cur_len += outer;
        cur.push(i);
    }
    lines.push(cur);

    // 4. Resolve the flexible lengths of each line (9.7), in units: the room absorbs the
    //    negative outer extras and the fixed space holds the gaps and the positive ones.
    let gap_u = units_of(main_gap);
    for line in &lines {
        let mut neg = 0u64;
        let mut pos = 0u64;
        for &i in line {
            let s = items[i].ext_u(row);
            if s >= 0 {
                pos += s as u64;
            } else {
                neg += s.unsigned_abs();
            }
        }
        let cap = main_inner.map(|m| units_of(m) + neg);
        let fixed = gap_u * line.len().saturating_sub(1) as u64 + pos;
        let input: Vec<UnitItem> = line
            .iter()
            .map(|&i| UnitItem {
                base: items[i].base_u,
                lo: items[i].lo_u,
                hi: items[i].hi_u,
                grow: factor_units(items[i].fl.grow),
                shrink: factor_units(items[i].fl.shrink),
            })
            .collect();
        let sizes = resolve_units(cap, fixed, &input);
        for (k, &i) in line.iter().enumerate() {
            items[i].target_u = sizes[k];
            items[i].target = sizes[k] as f64 / UNITS;
        }
    }

    // 5. Cross sizes and line cross sizes (9.4).
    let mut line_cross: Vec<f64> = Vec::with_capacity(lines.len());
    for line in &lines {
        let mut l = 0.0f64;
        for &i in line {
            if row {
                let declared = items[i]
                    .fixed_h
                    .map(|h| clamp_px(h, items[i].min_h, items[i].max_h));
                let cross = match declared {
                    Some(h) => {
                        items[i].cross_fixed = true;
                        h
                    }
                    None => {
                        let w = items[i].target.round() as i64;
                        let h = item_height(cx, &items[i], own, w, content_w) as f64;
                        (h - items[i].ext_cross(true)).max(0.0)
                    }
                };
                items[i].cross = cross;
            }
            let outer = items[i].cross + items[i].ext_cross(row);
            l = l.max(outer);
        }
        line_cross.push(l);
    }
    let k_lines = lines.len();
    if k_lines == 1 {
        if let Some(ci) = cross_inner {
            line_cross[0] = ci;
        }
    }

    // 6. Align-content: distribute the free cross space among the lines (9.4 step 17).
    let mut c_start = 0.0;
    let mut c_between = cross_gap;
    if let Some(ci) = cross_inner {
        let sum: f64 =
            line_cross.iter().sum::<f64>() + cross_gap * (k_lines.saturating_sub(1)) as f64;
        let free = ci - sum;
        let k = k_lines as f64;
        match fl.align_content {
            Pos::Normal | Pos::Stretch => {
                if free > 0.0 {
                    for l in &mut line_cross {
                        *l += free / k;
                    }
                }
            }
            Pos::End => c_start = free,
            Pos::Center => c_start = free / 2.0,
            Pos::SpaceBetween if free > 0.0 && k_lines > 1 => {
                c_between += free / (k - 1.0);
            }
            Pos::SpaceAround if free > 0.0 => {
                c_start = free / k / 2.0;
                c_between += free / k;
            }
            Pos::SpaceEvenly if free > 0.0 => {
                c_start = free / (k + 1.0);
                c_between += free / (k + 1.0);
            }
            Pos::SpaceAround | Pos::SpaceEvenly => c_start = free / 2.0,
            _ => {}
        }
    }
    let mut line_start = Vec::with_capacity(k_lines);
    let mut c = c_start;
    for l in &line_cross {
        line_start.push(c);
        c += l + c_between;
    }
    let cross_total = cross_inner
        .unwrap_or(line_cross.iter().sum::<f64>() + cross_gap * (k_lines.saturating_sub(1)) as f64);

    // 7. Place each line: justify-content on the main axis, align on the cross axis (9.5, 9.6).
    //    Main-axis edges are unit positions from the line origin; each painted edge is the
    //    pixel of that unit edge (`flex_px`), so the painted items tile the line.
    let mut main_extent = 0.0f64;
    for (k, line) in lines.iter().enumerate() {
        let l_cross = line_cross[k];
        let gap_units = gap_u as i64 * line.len().saturating_sub(1) as i64;
        let outer_sum_u: i64 = line
            .iter()
            .map(|&i| items[i].target_u as i64 + items[i].ext_u(row))
            .sum::<i64>()
            + gap_units;
        main_extent = main_extent.max(outer_sum_u as f64 / UNITS);
        let main_len_u: i64 = main_inner.map_or(outer_sum_u, |m| units_of(m) as i64);
        let free_u = main_len_u - outer_sum_u;
        let autos: usize = if row {
            line.iter()
                .map(|&i| items[i].auto_lr.0 as usize + items[i].auto_lr.1 as usize)
                .sum()
        } else {
            0
        };
        let (auto_amt_u, j_start_u, j_between_u) = if autos > 0 && free_u > 0 {
            (free_u / autos as i64, 0, 0)
        } else {
            let (s, b) = justify_offsets(fl.justify, free_u as f64 / UNITS, line.len());
            (0, signed_units(s), signed_units(b))
        };
        // Outer start of each item in logical order, from the line origin.
        let mut cursor = j_start_u;
        let mut outer_starts: Vec<i64> = Vec::with_capacity(line.len());
        for &i in line {
            outer_starts.push(cursor);
            let it = &items[i];
            let (al, ar) = if row {
                (
                    if it.auto_lr.0 { auto_amt_u } else { 0 },
                    if it.auto_lr.1 { auto_amt_u } else { 0 },
                )
            } else {
                (0, 0)
            };
            let outer = it.target_u as i64 + it.ext_u(row) + al + ar;
            cursor += outer + j_between_u + gap_u as i64;
        }
        // Physical outer starts (mirrored for reverse), then the snapping origin shift that
        // keeps every edge non-negative.
        let mut placed: Vec<(i64, i64, i64)> = Vec::with_capacity(line.len());
        for (idx, &i) in line.iter().enumerate() {
            let it = &items[i];
            let (al, ar) = if row {
                (
                    if it.auto_lr.0 { auto_amt_u } else { 0 },
                    if it.auto_lr.1 { auto_amt_u } else { 0 },
                )
            } else {
                (0, 0)
            };
            let outer = it.target_u as i64 + it.ext_u(row) + al + ar;
            let logical = outer_starts[idx];
            let outer_start = if fl.reverse {
                main_len_u - logical - outer
            } else {
                logical
            };
            let content_start = outer_start + al + it.ext_start_u(row);
            placed.push((outer_start, al, content_start));
        }
        let min_edge = placed
            .iter()
            .map(|p| p.0.min(p.2))
            .min()
            .unwrap_or(0)
            .min(0);
        let shift = (-min_edge + 63) / 64 * 64;
        for (idx, &i) in line.iter().enumerate() {
            let it = &items[i];
            let (outer_start, al, content_start) = placed[idx];
            let content_end = content_start + it.target_u as i64;
            let main_origin_px = main_origin as i64;
            let origin_px = main_origin_px + snap_edge(outer_start + al, shift);
            let start_px = main_origin_px + snap_edge(content_start, shift);
            let end_px = main_origin_px + snap_edge(content_end, shift);
            let fw_px = end_px - start_px;
            let stretch_it = stretch(it) && !it.cross_fixed;
            let cross_content = if stretch_it {
                (l_cross - it.ext_cross(row)).max(0.0)
            } else {
                it.cross
            };
            let outer_cross = cross_content + it.ext_cross(row);
            let off = match align_of(&fl, it) {
                Pos::End => l_cross - outer_cross,
                Pos::Center => (l_cross - outer_cross) / 2.0,
                _ => 0.0,
            };
            let line_top = if fl.wrap == Wrap::Reverse {
                cross_origin + cross_total - (line_start[k] + l_cross)
            } else {
                cross_origin + line_start[k]
            };
            let cross_phys = if fl.wrap == Wrap::Reverse {
                line_top + (l_cross - off - outer_cross)
            } else {
                line_top + off
            };
            // Forced content size: the main extent (painted from snapped edges) and the cross
            // extent, on the axis each one belongs to.
            let (fw, fh) = if row {
                (fw_px, cross_content.round() as i64)
            } else {
                (cross_content.round() as i64, fw_px)
            };
            let force_h = if row && !(stretch_it || it.cross_fixed) {
                None
            } else {
                Some(fh)
            };
            let (px, py) = if row {
                (origin_px, cross_phys.round() as i64)
            } else {
                (cross_phys.round() as i64, origin_px)
            };
            match &it.kind {
                Kind::Boxed(idx) => {
                    let idx = *idx;
                    let force = (Some(fw), force_h);
                    with_force(cx, idx, force, |cx| {
                        layout_block(cx, idx, px, py, content_w, own)
                    });
                }
                Kind::Run(atoms) => {
                    layout_inline_rich(cx, atoms, px, py, fw, own);
                }
            }
        }
    }

    // The container's own content extent along the flow axis.
    let extent = if row {
        cross_total
    } else {
        main_inner.unwrap_or(main_extent)
    };
    extent.round() as i64
}
