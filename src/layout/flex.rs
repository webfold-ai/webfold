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
            if let Ok(n) = v.parse::<f32>() {
                fl.grow = n.max(0.0);
            }
        }
        "flex-shrink" => {
            if let Ok(n) = v.parse::<f32>() {
                fl.shrink = n.max(0.0);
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
        if let Ok(n) = t.parse::<f32>() {
            if grow.is_none() {
                grow = Some(n.max(0.0));
            } else if shrink.is_none() {
                shrink = Some(n.max(0.0));
            }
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

enum Kind {
    /// An element child, laid out as a block box.
    Boxed(usize),
    /// Consecutive text (or one replaced element), wrapped in an anonymous flex item.
    Run(Vec<InlineAtom>),
}

struct Item {
    kind: Kind,
    fl: FlexStyle,
    /// Physical margins `[top, right, bottom, left]`, in px.
    margin: [i64; 4],
    /// Padding plus border per side, `[top, right, bottom, left]`.
    pad: [i64; 4],
    /// `margin-left: auto`, `margin-right: auto`.
    auto_lr: (bool, bool),
    /// Declared content-box sizes (`box-sizing` already applied).
    fixed_w: Option<f64>,
    fixed_h: Option<f64>,
    min_w: Option<f64>,
    max_w: Option<f64>,
    min_h: Option<f64>,
    max_h: Option<f64>,
    /// Flex base size and the clamp range of the main size, content-box.
    base: f64,
    lo: f64,
    hi: Option<f64>,
    /// Hypothetical main size: the base size clamped to `[lo, hi]`.
    hypo: f64,
    /// Resolved main size after the flexible-length algorithm.
    target: f64,
    /// Content-box cross size. Set before the main size for a column item; for a row item it is
    /// the declared height or the natural height at the resolved width.
    cross: f64,
    /// `true` when `cross` came from a declared size, so `stretch` does not override it.
    cross_fixed: bool,
}

impl Item {
    fn new(kind: Kind, fl: FlexStyle) -> Item {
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
        }
    }

    fn boxed(cx: &mut Cx, idx: usize, content_w: i64, own: &Inh) -> Item {
        let r = cx.resolve(idx, content_w, own);
        let s = r.style;
        let (mt, mr, mb, ml) = s.margin.resolve((0, 0, 0, 0));
        let (pt, pr, pb, pl) = s.padding.resolve((0, 0, 0, 0));
        let bd = r.rich.resolved_borders(r.own.ink());
        let (bt, br, bb, bl) = (bd[0].0, bd[1].0, bd[2].0, bd[3].0);
        let extra_w = pl + pr + bl + br;
        let extra_h = pt + pb + bt + bb;
        let conv = |v: i64, extra: i64| {
            (if s.border_box {
                (v - extra).max(0)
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
        it
    }

    /// Margin plus padding plus border along the main (`row`) or cross axis.
    fn ext(&self, row: bool, main: bool) -> f64 {
        let horizontal = row == main;
        let (a, b) = if horizontal { (1, 3) } else { (0, 2) };
        ((self.margin[a] + self.margin[b] + self.pad[a] + self.pad[b]) as f64).max(0.0)
    }

    fn ext_main(&self, row: bool) -> f64 {
        self.ext(row, true)
    }

    fn ext_cross(&self, row: bool) -> f64 {
        self.ext(row, false)
    }

    fn fixed_main(&self, row: bool) -> Option<f64> {
        if row {
            self.fixed_w
        } else {
            self.fixed_h
        }
    }

    fn min_main(&self, row: bool) -> Option<f64> {
        if row {
            self.min_w
        } else {
            self.min_h
        }
    }

    fn max_main(&self, row: bool) -> Option<f64> {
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
fn collect_items(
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
                    push_text(cx, &node.node_value, &tc, None, &mut run);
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
    let saved_glue = cx.glue;
    cx.z_stack.push(Vec::new());
    cx.ext_stack.push((0, 0));
    let out = f(cx);
    cx.ext_stack.pop();
    cx.z_stack.pop();
    let widest = std::mem::replace(&mut cx.max_line, saved_line);
    let fixed = std::mem::replace(&mut cx.max_fixed, saved_fixed);
    cx.ops = saved_ops;
    cx.geo = saved_geo;
    cx.inline_w = saved_w;
    cx.last_baseline = saved_base;
    cx.glue = saved_glue;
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
fn with_force<T>(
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
fn intrinsic(cx: &mut Cx, it: &Item, own: &Inh) -> (f64, f64) {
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
fn item_height(cx: &mut Cx, it: &Item, own: &Inh, w: i64, avail: i64) -> i64 {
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

/// The flexible-length resolution of CSS Flexbox 9.7 for one line. `inner` is the container's
/// main size, or `None` when it is indefinite (then no item grows or shrinks).
fn resolve_line(items: &mut [Item], line: &[usize], inner: Option<f64>, gap: f64, row: bool) {
    let Some(inner) = inner else {
        for &i in line {
            items[i].target = items[i].hypo;
        }
        return;
    };
    let n = line.len();
    let gaps = gap * n.saturating_sub(1) as f64;
    let outer_hypo: f64 = line
        .iter()
        .map(|&i| items[i].hypo + items[i].ext_main(row))
        .sum();
    let grow_mode = outer_hypo + gaps < inner;
    let initial_free = inner
        - gaps
        - line
            .iter()
            .map(|&i| items[i].base + items[i].ext_main(row))
            .sum::<f64>();
    let factor = |it: &Item| -> f64 {
        if grow_mode {
            it.fl.grow as f64
        } else {
            it.fl.shrink as f64
        }
    };
    let mut frozen = vec![false; n];
    for (k, &i) in line.iter().enumerate() {
        let (f, base, hypo) = (factor(&items[i]), items[i].base, items[i].hypo);
        if f == 0.0 || (grow_mode && base > hypo) || (!grow_mode && base < hypo) {
            items[i].target = hypo;
            frozen[k] = true;
        } else {
            items[i].target = base;
        }
    }
    while frozen.iter().any(|f| !f) {
        let mut remaining = inner - gaps;
        for (k, &i) in line.iter().enumerate() {
            let it = &items[i];
            let size = if frozen[k] { it.target } else { it.base };
            remaining -= size + it.ext_main(row);
        }
        let (mut sum_factor, mut sum_grow, mut sum_scaled) = (0.0, 0.0, 0.0);
        for (k, &i) in line.iter().enumerate() {
            if !frozen[k] {
                let it = &items[i];
                sum_factor += factor(it);
                sum_grow += it.fl.grow as f64;
                sum_scaled += it.fl.shrink as f64 * it.base;
            }
        }
        if sum_factor < 1.0 {
            let v = initial_free * sum_factor;
            if v.abs() < remaining.abs() {
                remaining = v;
            }
        }
        let mut clamped = vec![0.0f64; n];
        let mut violation = vec![0.0f64; n];
        let mut total = 0.0;
        for (k, &i) in line.iter().enumerate() {
            if frozen[k] {
                continue;
            }
            let it = &items[i];
            let t = if grow_mode {
                if sum_grow > 0.0 {
                    it.base + remaining * it.fl.grow as f64 / sum_grow
                } else {
                    it.base
                }
            } else if sum_scaled > 0.0 {
                it.base + remaining * (it.fl.shrink as f64 * it.base) / sum_scaled
            } else {
                it.base
            };
            let c = clamp_px(t, Some(it.lo), it.hi);
            clamped[k] = c;
            violation[k] = c - t;
            total += violation[k];
        }
        for (k, &i) in line.iter().enumerate() {
            if frozen[k] {
                continue;
            }
            let freeze = if total > 0.0 {
                violation[k] > 0.0
            } else if total < 0.0 {
                violation[k] < 0.0
            } else {
                true
            };
            if freeze {
                items[i].target = clamped[k];
                frozen[k] = true;
            }
        }
    }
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
fn container_definite_h(cx: &Cx, el_idx: usize, rs: &Resolved) -> Option<f64> {
    if let Some((_, Some(h))) = cx.flex_force.get(&el_idx) {
        return Some(*h as f64);
    }
    let s = rs.style;
    let h = s.height?;
    let (pt, _, pb, _) = s.padding.resolve((0, 0, 0, 0));
    let bd = rs.rich.resolved_borders(rs.own.ink());
    let extra = pt + pb + bd[0].0 + bd[2].0;
    Some(if s.border_box {
        (h - extra).max(0)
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

    // 2. Flex base size, hypothetical size and the clamp range along the main axis.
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
        let lo = match items[i].min_main(row) {
            Some(m) => m,
            None => {
                let minc = if row {
                    intrinsic(cx, &items[i], own).0
                } else {
                    content_main(cx, &items[i], own, row, content_w)
                };
                match items[i].fixed_main(row) {
                    Some(f) => f.min(minc),
                    None => minc,
                }
            }
        };
        let hi = items[i].max_main(row);
        let it = &mut items[i];
        it.base = base;
        it.lo = lo;
        it.hi = hi;
        it.hypo = clamp_px(base, Some(lo), hi);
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

    // 4. Resolve the flexible lengths of each line (9.7).
    for line in &lines {
        resolve_line(&mut items, line, main_inner, main_gap, row);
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
    let mut main_extent = 0.0f64;
    for (k, line) in lines.iter().enumerate() {
        let l_cross = line_cross[k];
        let outer_sum: f64 = line
            .iter()
            .map(|&i| items[i].target + items[i].ext_main(row))
            .sum::<f64>()
            + main_gap * line.len().saturating_sub(1) as f64;
        main_extent = main_extent.max(outer_sum);
        let main_len = main_inner.unwrap_or(outer_sum);
        let free = main_len - outer_sum;
        let autos: usize = if row {
            line.iter()
                .map(|&i| items[i].auto_lr.0 as usize + items[i].auto_lr.1 as usize)
                .sum()
        } else {
            0
        };
        let (auto_amt, j_start, j_between) = if autos > 0 && free > 0.0 {
            (free / autos as f64, 0.0, 0.0)
        } else {
            let (s, b) = justify_offsets(fl.justify, free, line.len());
            (0.0, s, b)
        };
        let mut p = j_start;
        for &i in line {
            let it = &items[i];
            let (al, ar) = if row {
                (
                    if it.auto_lr.0 { auto_amt } else { 0.0 },
                    if it.auto_lr.1 { auto_amt } else { 0.0 },
                )
            } else {
                (0.0, 0.0)
            };
            let size = it.target + it.ext_main(row) + al + ar;
            let mb_start = p;
            p += size + j_between + main_gap;
            let main_phys = if fl.reverse {
                main_origin + main_len - mb_start - size
            } else {
                main_origin + mb_start
            };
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
            let (px, py, fw, fh) = if row {
                (main_phys + al, cross_phys, it.target, cross_content)
            } else {
                (cross_phys, main_phys, cross_content, it.target)
            };
            let force_h = if row && !(stretch_it || it.cross_fixed) {
                None
            } else {
                Some(fh.round() as i64)
            };
            let (px, py) = (px.round() as i64, py.round() as i64);
            match &it.kind {
                Kind::Boxed(idx) => {
                    let idx = *idx;
                    let force = (Some(fw.round() as i64), force_h);
                    with_force(cx, idx, force, |cx| {
                        layout_block(cx, idx, px, py, content_w, own)
                    });
                }
                Kind::Run(atoms) => {
                    layout_inline_rich(cx, atoms, px, py, fw.round() as i64, own);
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
