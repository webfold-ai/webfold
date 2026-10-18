//! Floats (CSS 2.1 9.5, 9.5.1 rules 1 to 9, 9.5.2 `clear`, 9.4.1 block formatting contexts).
//!
//! A float is placed in the block formatting context (BFC) of its parent, in BFC coordinates:
//! insets from the BFC's content edges and tops below its content top. The decisions are the
//! loop-free kernels of `proof/extract_algebra_parts/float.rs`; the loops over the floats of a BFC
//! (`edge_side`, `find_y`, `lower_of`, `clear_y`, `top_max`, `bottom_max`) stay here and apply
//! those kernels in the order of `MoliSpec.Floats` (`edgeOf`, `findY`, `lowerOf`, `clearY`, ...).
//! Each kernel is proved equal to its specification in `proof/MoliProofs.lean`, under the stated
//! precondition that every length is at most `Flex.freeCap` (`CAP` here). Every length that enters
//! a kernel is capped: the float bottoms (`Fl::bottom`), the start of a placement (`place`), and the
//! bottom of a line box beside a float (`layout_run`), as well as the pixel inputs.
//!
//! Layout runs in whole CSS pixels, so the kernels' units are pixels here. In scope: floats in a
//! block's children or nested in inline content (a float nested in an inline element is taken out
//! of its run and placed from the atom it precedes), their top taken from the line they meet
//! (`float_line_top`); `clear` on block children; line boxes shortened beside floats; BFC roots
//! (floats, overflow other than `visible`, `display: flow-root`, inline-blocks, table cells and
//! captions, absolutely positioned boxes, flex and grid items, the root element) whose auto height
//! includes their floats.
//!
//! Not in scope or not specified: anonymous flex and grid items as BFC roots (only items that are
//! element boxes are roots); `shape-outside`; right-to-left text beside floats (the left-to-right
//! order is used); a met float's line is not re-broken around the float's exact inline position
//! (its line's top or bottom is used); a shrink-to-fit box's preferred width does not add a float
//! to the line it shares; a BFC root beside a float overlaps that float, and its lines see only its
//! own context (the common media-object pattern). A shrink-to-fit float is measured by three or
//! four trial layouts, so the cost grows with the depth of nested auto-width floats.

use super::inline::{
    atom_size, hangs_at_line_end, layout_inline_rich, line_metrics, paint_rich_line, soft_breaks,
    split_lines,
};
use super::*;
use crate::html_extract::algebra::{
    float_auto_height, float_avail, float_band_ok, float_bfc_root, float_clear_effective,
    float_clear_step, float_edge, float_effective, float_fits, float_line_top, float_lower,
    float_max, float_meets, float_on_side, float_shrink_fit, float_side_base, float_start, float_x,
};
use std::borrow::Cow;

/// `Flex.freeCap`: the largest length a kernel is given (`2^32 - 1` units).
pub(super) const CAP: u64 = 4_294_967_295;

/// A placed float's margin box, in its BFC's coordinates (`MoliSpec.Floats.Fl`): `inset` from the
/// BFC's content edge on the float's side, `top` below the BFC's content top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Fl {
    pub left: bool,
    pub inset: u64,
    pub top: u64,
    pub w: u64,
    pub h: u64,
}

impl Fl {
    /// The outer bottom edge, capped like every length a kernel is given.
    pub(super) fn bottom(&self) -> u64 {
        capu(self.top + self.h)
    }
}

/// A block formatting context's state: its content box and the floats placed in it, in document
/// order.
#[derive(Clone, Debug, Default)]
pub(super) struct Bfc {
    pub origin_x: i64,
    pub origin_y: i64,
    pub width: u64,
    pub floats: Vec<Fl>,
}

/// A containing block's insets from its BFC's content edges (`MoliSpec.Floats.Cb`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Cb {
    pub a: u64,
    pub b: u64,
}

/// A float met in an inline run: the atom it precedes, its box, its side, its `clear` code, and
/// the inherited text properties it is laid out with (those of its inline ancestors).
pub(super) struct PendingFloat {
    pub atom: usize,
    pub el: usize,
    pub left: bool,
    pub clear: u8,
    pub inh: Inh,
}

/// A pixel length as a kernel length: never negative, never above `CAP`.
pub(super) fn cap_px(v: i64) -> u64 {
    v.clamp(0, CAP as i64) as u64
}

fn capu(v: u64) -> u64 {
    v.min(CAP)
}

/// The floats of the innermost BFC that a box's floats are placed in.
fn current<'a>(cx: &'a Cx<'_>) -> Option<&'a Bfc> {
    cx.bfcs.last()
}

/// The float geometry of a BFC: its width and the containing block `(x, w)` as insets from the
/// BFC's content edges.
fn cb_of(bfc: &Bfc, cb_x: i64, cb_w: i64) -> (u64, Cb) {
    let a = cap_px(cb_x - bfc.origin_x);
    let b = cap_px(bfc.origin_x + bfc.width as i64 - (cb_x + cb_w));
    (bfc.width, Cb { a, b })
}

/// The edge of the band on side `left` (`MoliSpec.Floats.edgeSide`): the containing block's inset
/// pushed in by every float on that side that is in the band `[y, y + h)` (`edgeOf`).
pub(super) fn edge_side(cb: Cb, left: bool, y: u64, h: u64, fs: &[Fl]) -> u64 {
    let base = float_side_base(left, cb.a, cb.b);
    fs.iter().fold(base, |acc, f| {
        capu(float_edge(
            float_on_side(left, f.left),
            float_meets(y, h, f.top, f.bottom()),
            acc,
            f.inset,
            f.w,
        ))
    })
}

/// `bandOk`: whether a box of width `need` and height `h` takes the band at `y` (9.5.1 rules 2, 3
/// and 7; 9.5 for line boxes).
pub(super) fn band_ok(bfc_w: u64, cb: Cb, need: u64, y: u64, h: u64, fs: &[Fl]) -> bool {
    let any = fs.iter().any(|f| float_meets(y, h, f.top, f.bottom()));
    let l = edge_side(cb, true, y, h, fs);
    let r = edge_side(cb, false, y, h, fs);
    float_band_ok(any, float_fits(l, need, r, bfc_w))
}

/// `lowerOf`: whether the band at `y` holds a float, and the lowest bottom of those floats.
fn lower_of(y: u64, h: u64, fs: &[Fl]) -> (bool, u64) {
    fs.iter().fold((false, 0), |(has, acc), f| {
        float_lower(has, acc, float_meets(y, h, f.top, f.bottom()), f.bottom())
    })
}

/// `findY`: the highest band at or below `y0` that takes the box, moving at most `n` times, each
/// to the next float bottom (9.5.1 rule 8; 9.5 for line boxes).
pub(super) fn find_y(bfc_w: u64, cb: Cb, need: u64, h: u64, fs: &[Fl], n: usize, y0: u64) -> u64 {
    let mut y = y0;
    for _ in 0..n {
        if band_ok(bfc_w, cb, need, y, h, fs) {
            return y;
        }
        let (has, low) = lower_of(y, h, fs);
        if !has {
            return y;
        }
        y = capu(low);
    }
    y
}

/// `clearY`: the lowest bottom of the floats that `code` clears (zero when none).
pub(super) fn clear_y(code: u8, fs: &[Fl]) -> u64 {
    fs.iter()
        .fold(0, |acc, f| float_clear_step(code, f.left, acc, f.bottom()))
}

/// `topMax`: the lowest top of the floats (9.5.1 rule 5).
fn top_max(fs: &[Fl]) -> u64 {
    fs.iter().fold(0, |acc, f| float_max(acc, f.top))
}

/// `bottomMax`: the lowest bottom of the floats (10.6.7).
pub(super) fn bottom_max(fs: &[Fl]) -> u64 {
    fs.iter().fold(0, |acc, f| float_max(acc, f.bottom()))
}

/// `place`: the margin box of a float of outer size `w` by `h`, `clear` code `clear`, placed at or
/// below `y0` (rules 4 to 6 and 9.5.2 give the start, rules 2 to 3 and 7 and 8 the band), as far
/// toward its side as that band allows (rule 9).
pub(super) fn place(
    bfc_w: u64,
    cb: Cb,
    left: bool,
    clear: u8,
    y0: u64,
    w: u64,
    h: u64,
    fs: &[Fl],
) -> Fl {
    let start = capu(float_start(capu(y0), top_max(fs), clear_y(clear, fs)));
    let top = find_y(bfc_w, cb, w, h, fs, fs.len(), start);
    let inset = edge_side(cb, left, top, h, fs);
    Fl {
        left,
        inset,
        top,
        w,
        h,
    }
}

/// The left outer edge of a placed float in page pixels (`MoliSpec.Floats.xOf`: a right float
/// wider than its room overflows to the left).
fn float_left_px(bfc: &Bfc, f: &Fl) -> i64 {
    let (sign, mag) = float_x(f.left, bfc.width, f.inset, f.w);
    if sign {
        bfc.origin_x + mag as i64
    } else {
        bfc.origin_x - mag as i64
    }
}

/// `clear` on a block box (9.5.2): its top moves to the bottom of the floats it clears, if lower.
pub(super) fn clear_to(cx: &Cx, y: i64, code: u8) -> i64 {
    let Some(bfc) = current(cx) else {
        return y;
    };
    let hyp = cap_px(y - bfc.origin_y);
    bfc.origin_y + float_max(hyp, clear_y(code, &bfc.floats)) as i64
}

/// Whether any float of the innermost BFC still extends below `y`.
pub(super) fn floats_below(cx: &Cx, y: i64) -> bool {
    current(cx).is_some_and(|b| b.floats.iter().any(|f| f.bottom() > cap_px(y - b.origin_y)))
}

/// The block formatting context stack as it stood before a measuring layout: its depth and the
/// float count of its innermost context. A measurement's floats are all pushes onto that
/// context (its own contexts are pushed and popped inside it), so truncating back to the mark
/// undoes them.
#[derive(Clone, Copy, Debug)]
pub(super) struct BfcMark {
    depth: usize,
    floats: usize,
}

/// The stack's mark, taken before a measurement (see [`restore`]).
pub(super) fn mark(cx: &Cx) -> BfcMark {
    BfcMark {
        depth: cx.bfcs.len(),
        floats: cx.bfcs.last().map_or(0, |b| b.floats.len()),
    }
}

/// Undoes the floats a measurement placed into the innermost context at `m`.
pub(super) fn restore(cx: &mut Cx, m: BfcMark) {
    cx.bfcs.truncate(m.depth);
    if let Some(b) = cx.bfcs.last_mut() {
        b.floats.truncate(m.floats);
    }
}

/// One trial layout of a box at width `w`, with its side effects undone: its border-box width,
/// its margin-box height, and the widest line it produced.
fn trial(cx: &mut Cx, idx: usize, w: i64, own: &Inh) -> (i64, i64, i64) {
    let saved_ops = std::mem::take(&mut cx.ops);
    let saved_geo = std::mem::take(&mut cx.geo);
    let saved_max = std::mem::replace(&mut cx.max_line, 0);
    let saved_base = cx.last_baseline.take();
    let saved_w = cx.inline_w;
    let saved_lists = cx.lists.clone();
    let saved_bfcs = mark(cx);
    cx.z_stack.push(Vec::new());
    cx.ext_stack.push((0, 0));
    let h = layout_block(cx, idx, 0, 0, w, own);
    restore(cx, saved_bfcs);
    cx.ext_stack.pop();
    let items = cx.z_stack.pop().unwrap_or_default();
    cx.splice_z(items, None);
    cx.inline_w = saved_w;
    cx.lists = saved_lists;
    let fit = std::mem::replace(&mut cx.max_line, saved_max);
    let geo = std::mem::replace(&mut cx.geo, saved_geo);
    cx.ops = saved_ops;
    cx.last_baseline = saved_base;
    let bw = geo.get(&idx).map_or(0, |r| r.w);
    (h, bw, fit)
}

/// The layout width of a float, and its margin-box width and height at that width. A float with
/// a declared `width` keeps it; otherwise its content width is shrink-to-fit (CSS 2.1 10.3.5):
/// `min(max(preferred minimum width, available width), preferred width)`, the preferred widths
/// measured by trial layouts at an unbounded and a zero width.
fn measure(cx: &mut Cx, idx: usize, cb_w: i64, own: &Inh) -> (i64, i64, i64) {
    let r = cx.resolve(idx, cb_w, own);
    let (_, pr, _, pl) = r.style.padding.resolve((0, 0, 0, 0));
    let borders = r.rich.resolved_borders(r.own.ink());
    let (_, mr, _, ml) = r.style.margin.resolve((0, 0, 0, 0));
    let extra_w = pl + pr + borders[1].0 + borders[3].0;
    if r.style.width.is_some() {
        let (h, bw, _) = trial(cx, idx, cb_w, own);
        return (cb_w, bw + ml + mr, h);
    }
    let avail_c = (cb_w - ml - mr - extra_w).max(0);
    let (_, _, pref) = trial(cx, idx, 1 << 20, own);
    let (_, _, min_c) = trial(cx, idx, 0, own);
    let content = float_shrink_fit(cap_px(min_c), cap_px(avail_c), cap_px(pref)) as i64;
    let avail = content + extra_w + ml + mr;
    let (h, bw, _) = trial(cx, idx, avail, own);
    (avail, bw + ml + mr, h)
}

/// The box of a floated replaced element (`<img style="float:left">`, at the top level or nested
/// in a link): the replaced atom it would be in a line, with its margins as `(top, right, bottom,
/// left)`. A replaced float keeps its intrinsic or declared size (10.3.6, 10.6.6); it is not a
/// block container, so it is not measured by trial layouts.
fn replaced_box(
    cx: &mut Cx,
    idx: usize,
    cb_w: i64,
    own: &Inh,
) -> Option<(ReplacedBox, (i64, i64, i64, i64))> {
    let tag = cx.doc.elements.get(idx)?.tag_name.to_ascii_lowercase();
    if cx.display_of(idx, &tag, cb_w, own) != Display::Replaced {
        return None;
    }
    let tc = TextCtx {
        inh: own.clone(),
        ink: own.ink(),
        scale: 0,
        chain: Rc::new(vec![(idx, own.ws)]),
    };
    let InlineAtom::Replaced(r) = super::inline::replaced_atom(cx, idx, &tag, &tc) else {
        return None;
    };
    let m = cx
        .resolve(idx, cb_w, own)
        .style
        .margin
        .resolve((0, 0, 0, 0));
    Some((r, m))
}

/// Places a float whose containing block spans `cb_x..cb_x + cb_w` (page pixels). `y0` gives its
/// start from its outer width (rules 4 to 6, through `float_line_top` for a float met in a line).
/// Lays the float out at its place, records it in the BFC, and returns its outer top.
pub(super) fn place_float(
    cx: &mut Cx,
    idx: usize,
    left: bool,
    clear: u8,
    cb_x: i64,
    cb_w: i64,
    own: &Inh,
    y0: &dyn Fn(u64) -> u64,
) -> i64 {
    let rep = replaced_box(cx, idx, cb_w, own);
    let (avail, outer_w, outer_h) = match &rep {
        Some((r, (mt, mr, mb, ml))) => (cb_w, r.w + ml + mr, r.h + mt + mb),
        None => measure(cx, idx, cb_w, own),
    };
    let Some(bfc) = cx.bfcs.last() else {
        return 0;
    };
    let (bfc_w, cb) = cb_of(bfc, cb_x, cb_w);
    let w = cap_px(outer_w);
    let f = place(
        bfc_w,
        cb,
        left,
        clear,
        y0(w),
        w,
        cap_px(outer_h),
        &bfc.floats,
    );
    let x = float_left_px(bfc, &f);
    let oy = bfc.origin_y;
    let y = oy + f.top as i64;
    if let Some(b) = cx.bfcs.last_mut() {
        b.floats.push(f);
    }
    // A float's width counts toward the preferred width of the box it sits in (10.3.5).
    cx.max_line = cx.max_line.max(outer_w);
    match rep {
        Some((r, (mt, _, _, ml))) => {
            let (bx, by) = (x + ml, y + mt);
            super::controls::emit_replaced(cx, &r, bx, by);
            cx.ext_add(bx + r.w, by + r.h);
            super::ops::merge_rect(&mut cx.geo, idx, bx, by, r.w, r.h);
        }
        None => {
            layout_block(cx, idx, x, y, avail, own);
        }
    }
    y
}

/// `atoms` gives the first unbreakable unit of a line: the width up to the next space or break,
/// after any leading spaces (which a line never starts with).
fn first_unit_width(atoms: &[InlineAtom]) -> u64 {
    let mut w = 0i64;
    for a in atoms {
        match a {
            InlineAtom::Break(_) => break,
            InlineAtom::Space { .. } => {
                if w > 0 {
                    break;
                }
            }
            _ => w += atom_size(a).0,
        }
    }
    cap_px(w)
}

/// How many atoms of `atoms` the line with atom indices `idxs` consumes: through its last atom
/// and a forced break that ends it, or through the forced break of a blank line.
fn consumed(atoms: &[InlineAtom], idxs: &[usize]) -> usize {
    match idxs.last() {
        Some(&last) => {
            let next = last + 1;
            if matches!(atoms.get(next), Some(InlineAtom::Break(_))) {
                next + 1
            } else {
                next
            }
        }
        None => atoms
            .iter()
            .position(|a| matches!(a, InlineAtom::Break(_)))
            .map_or(atoms.len(), |p| p + 1),
    }
}

/// Lays out one inline run beside the floats of the innermost BFC, from the cursor `y` (page
/// pixels), and returns the height it takes. A run with no float in its way takes the plain path
/// (`layout_inline_rich`). Otherwise each line box is placed in the band the floats leave at its
/// top (`findY`, with the first unbreakable unit as need), its width is the band's `availOf`, and
/// a float met in the run is placed at its line's top or bottom (`float_line_top`).
pub(super) fn layout_run(
    cx: &mut Cx,
    run: &[InlineAtom],
    pending: &[PendingFloat],
    x: i64,
    y: i64,
    content_w: i64,
    own: &Inh,
) -> i64 {
    if cx.bfcs.is_empty() || (pending.is_empty() && !floats_below(cx, y)) {
        return layout_inline_rich(cx, run, x, y, content_w, own);
    }
    let all: Vec<Cow<InlineAtom>> = run.iter().map(Cow::Borrowed).collect();
    let (asc, desc) = line_metrics(&all);
    let lh = cap_px((asc + desc).max(1));
    let n = run.len();
    let mut cy = y;
    let mut s = 0usize;
    let mut next = 0usize;
    loop {
        while next < pending.len() && pending[next].atom <= s {
            let p = &pending[next];
            next += 1;
            let at = cap_px(cy - current(cx).map_or(0, |b| b.origin_y));
            place_float(cx, p.el, p.left, p.clear, x, content_w, &p.inh, &|_| at);
        }
        if s >= n {
            break;
        }
        let suffix = &run[s..];
        let need = first_unit_width(suffix);
        let Some(bfc) = current(cx) else {
            break;
        };
        let (bfc_w, cb) = cb_of(bfc, x, content_w);
        let fs = bfc.floats.clone();
        let oy = bfc.origin_y;
        let ox = bfc.origin_x;
        let top_rel = find_y(bfc_w, cb, need, lh, &fs, fs.len(), cap_px(cy - oy));
        let (left_rel, avail) = line_band(bfc_w, cb, top_rel, lh, &fs);
        let breaks = soft_breaks(suffix, avail as i64);
        let lines = split_lines(suffix, &breaks);
        let (idxs, brk) = lines[0].clone();
        let take = consumed(suffix, &idxs);
        if next < pending.len() && pending[next].atom < s + take {
            let p = &pending[next];
            next += 1;
            let used = cap_px(run[s..p.atom].iter().map(|a| atom_size(a).0).sum::<i64>());
            let bottom_rel = capu(top_rel + lh);
            place_float(cx, p.el, p.left, p.clear, x, content_w, &p.inh, &|w| {
                float_line_top(false, used, avail, w, top_rel, bottom_rel)
            });
            continue;
        }
        let top = oy + top_rel as i64;
        let trimmed: Vec<usize> = {
            let mut t = idxs.clone();
            while t.last().is_some_and(|&ai| hangs_at_line_end(&suffix[ai])) {
                t.pop();
            }
            t
        };
        if trimmed.is_empty() {
            if brk > 0 {
                cy = top + brk;
            }
        } else {
            let line: Vec<Cow<InlineAtom>> = trimmed
                .iter()
                .map(|&ai| Cow::Borrowed(&suffix[ai]))
                .collect();
            let (a, d) = line_metrics(&line);
            paint_rich_line(
                cx,
                &line,
                top + a,
                ox + left_rel as i64,
                avail as i64,
                own.align,
            );
            cy = top + a + d;
        }
        s += take;
    }
    while next < pending.len() {
        let p = &pending[next];
        next += 1;
        let at = cap_px(cy - current(cx).map_or(0, |b| b.origin_y));
        place_float(cx, p.el, p.left, p.clear, x, content_w, &p.inh, &|_| at);
    }
    cy - y
}

/// The left edge (from the BFC's content edge) and the width of a line box of height `lh` at `y`.
fn line_band(bfc_w: u64, cb: Cb, y: u64, lh: u64, fs: &[Fl]) -> (u64, u64) {
    let l = edge_side(cb, true, y, lh, fs);
    let r = edge_side(cb, false, y, lh, fs);
    (l, float_avail(bfc_w, l, r))
}

/// Whether a box establishes a block formatting context (9.4.1), from its computed boxes.
pub(super) fn establishes_bfc(
    root: bool,
    float_code: u8,
    abs_pos: bool,
    inline_block: bool,
    flow_root: bool,
    flex_item: bool,
    overflow_visible: bool,
) -> bool {
    let floated = float_effective(float_code, false, abs_pos) != 0;
    float_bfc_root(
        root,
        floated,
        abs_pos,
        inline_block,
        flow_root,
        flex_item,
        overflow_visible,
    )
}

/// `auto_height`: a BFC root's content height includes its floats (10.6.7). A negative in-flow
/// content height (from negative margins) is clamped to zero first, as CSS clamps the used
/// height, so it is always inside the kernel's domain.
pub(super) fn auto_height(content_h: i64, fs: &[Fl]) -> i64 {
    float_auto_height(true, cap_px(content_h), bottom_max(fs)) as i64
}

/// The effective `clear` code of a block box (9.5.2 applies to block-level boxes only).
pub(super) fn clear_code(code: u8) -> u8 {
    float_clear_effective(code, true)
}

/// The effective `float` code of a box that is not out of flow (0 `none`, 1 left, 2 right).
pub(super) fn float_code(code: u8, abs_pos: bool) -> u8 {
    float_effective(code, false, abs_pos)
}
