//! CSS Grid layout (CSS Grid Layout 1 and CSS Box Alignment 3), rich mode only.
//!
//! A `display: grid` (or `inline-grid`) box places its children into cells of an explicit grid of
//! tracks and implicit tracks that the placement creates. The steps follow the spec: lines are
//! resolved from explicit and negative line numbers and spans (8.3, 8.3.1), items are placed by
//! the algorithm of 8.5 (sparse, `grid-auto-flow: row` or `column`), tracks are sized by 12.4 to
//! 12.8 (fixed, percentage, `auto`, min- and max-content, `minmax()`, `fr` and `repeat()`, with
//! `auto-fill`), and items are aligned in their areas (CSS Box Alignment 3 6.1 to 6.3).
//!
//! The decisions are the loop-free kernels of `proof/extract_algebra.rs` (`grid_*`, see
//! `proof/MoliSpec.lean`, section Grid), which every line, track and placement step below calls.
//! Track sizes and offsets are in layout units of 1/64 px. Each item is laid out by
//! [`super::layout_block`] (or [`super::layout_inline_rich`] for an anonymous run of text) with
//! its final size forced through `Cx::flex_force`, as the flex code does; measurements go through
//! the flex module's probes.
//!
//! Known simplifications: items spanning several `auto` tracks take no part in track sizing
//! (`MoliSpec.Grid` leaves 12.5 step 3 unspecified); `auto-fit` and `grid-template-areas` are not
//! supported; `dense` packing is treated as sparse; a grid with more than 4096 tracks in one axis is
//! not laid out, and so is a grid whose auto-placed items need a track past the limit (line numbers
//! and spans are clamped to it, so a placement of billions still lays its items out at the limit);
//! `space-*` values of `justify-content` and `align-content` act as `start`; `baseline` is `start`;
//! `safe` overflow alignment is not modelled.

use super::flex::FlexLen;
use super::flex::{
    collect_items, container_definite_h, factor_units, intrinsic, item_height, resolve_units,
    units_of, with_force, Item, Kind, UnitItem, INTRINSIC_AVAIL,
};
use super::style::LenCtx;
use super::*;
use crate::html_extract::algebra::{
    flex_px, flex_share, grid_align_offset, grid_auto_repeat, grid_axis_deficit, grid_axis_place,
    grid_fits, grid_fr_apply, grid_fr_leftover, grid_fr_size, grid_fr_total, grid_fr_violates,
    grid_len, grid_line, grid_locked_start, grid_max, grid_meet, grid_next_start, grid_ratio_le,
    grid_row_from, grid_self_mode, grid_span_size, grid_stretches, grid_track_contribute,
    grid_track_init, grid_track_limit,
};
use std::collections::HashMap;

mod place;
mod track;
use place::*;
use track::*;

/// Alignment codes of `justify-*` and `align-*`: `auto` (0, the item's `*-self` defers to the
/// container's `*-items`), `normal` (1), `stretch` (2), `start` (3), `end` (4), `center` (5).
const AUTO: u8 = 0;
const NORMAL: u8 = 1;
const STRETCH: u8 = 2;
const START: u8 = 3;
const END: u8 = 4;
const CENTER: u8 = 5;

/// Most tracks one axis may hold. A `repeat()` stops at this count, and a grid whose tracks, explicit
/// or implicit, exceed it in either axis is not laid out (its element is empty), so a page cannot
/// make the layout allocate without bound.
const GRID_MAX_TRACKS: usize = 4096;

/// One track breadth, as a `min` or `max` sizing function takes it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Breadth {
    #[default]
    Auto,
    /// A fixed length, or a percentage of the grid container.
    Len(FlexLen),
    MinContent,
    MaxContent,
    /// `<flex>` in `fr`, a maximum only.
    Fr(f32),
}

/// A track sizing function: `minmax(min, max)`, or one breadth that is both min and max.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Track {
    pub min: Breadth,
    pub max: Breadth,
}

/// A line of an item's placement: `auto`, a line number (`-1` is the last line), or a span.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Edge {
    #[default]
    Auto,
    Line(i32),
    Span(u32),
}

/// How many times a `repeat()` track list is written.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RepeatCount {
    Times(u32),
    AutoFill,
}

/// One entry of `grid-template-columns` or `grid-template-rows`.
#[derive(Debug, Clone, PartialEq)]
pub enum TemplateItem {
    Track(Track),
    Repeat(RepeatCount, Vec<Track>),
}

/// The grid properties of one element. Container properties apply when `container` is set; the
/// placement and self-alignment properties apply to the element as a grid item.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridStyle {
    /// `display: grid` or `inline-grid`.
    pub container: bool,
    pub cols: Vec<TemplateItem>,
    pub rows: Vec<TemplateItem>,
    pub auto_cols: Track,
    pub auto_rows: Track,
    pub col_gap: Option<FlexLen>,
    pub row_gap: Option<FlexLen>,
    /// `grid-auto-flow: column`.
    pub flow_column: bool,
    pub justify_content: u8,
    pub align_content: u8,
    pub justify_items: u8,
    pub align_items: u8,
    pub justify_self: u8,
    pub align_self: u8,
    pub col_start: Edge,
    pub col_end: Edge,
    pub row_start: Edge,
    pub row_end: Edge,
}

// ─────────────────────────────────────────────────────────────────────────────
// Declarations
// ─────────────────────────────────────────────────────────────────────────────

/// A length or percentage, as a grid gap or track size.
fn length_of(v: &str, ctx: &LenCtx) -> Option<FlexLen> {
    let v = v.trim();
    if let Some(p) = v.strip_suffix('%') {
        return p
            .trim()
            .parse::<f32>()
            .ok()
            .filter(|n| n.is_finite())
            .map(|n| FlexLen::Pct(n / 100.0));
    }
    super::style::len_f32(v, ctx).map(FlexLen::Px)
}

/// One track breadth: `auto`, `min-content`, `max-content`, a length, a percentage or `<n>fr`.
fn breadth_of(v: &str, ctx: &LenCtx) -> Option<Breadth> {
    let v = v.trim();
    match v {
        "auto" => Some(Breadth::Auto),
        "min-content" => Some(Breadth::MinContent),
        "max-content" => Some(Breadth::MaxContent),
        _ => {
            if let Some(n) = v.strip_suffix("fr") {
                n.trim()
                    .parse::<f32>()
                    .ok()
                    .filter(|f| f.is_finite() && *f >= 0.0)
                    .map(Breadth::Fr)
            } else {
                length_of(v, ctx).map(Breadth::Len)
            }
        }
    }
}

/// One track sizing function. A bare `fr` size has the automatic minimum (12.4).
fn track_of(v: &str, ctx: &LenCtx) -> Option<Track> {
    let v = v.trim();
    if let Some(inner) = v.strip_prefix("minmax(").and_then(|s| s.strip_suffix(')')) {
        let (a, b) = inner.split_once(',')?;
        let min = breadth_of(a, ctx)?;
        let max = breadth_of(b, ctx)?;
        if matches!(min, Breadth::Fr(_)) {
            return None;
        }
        return Some(Track { min, max });
    }
    let b = breadth_of(v, ctx)?;
    Some(match b {
        Breadth::Fr(_) => Track {
            min: Breadth::Auto,
            max: b,
        },
        _ => Track { min: b, max: b },
    })
}

/// Whitespace-separated tokens outside parentheses.
fn top_tokens(v: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut start: Option<usize> = None;
    for (i, c) in v.char_indices() {
        match c {
            '(' => {
                depth += 1;
                start.get_or_insert(i);
            }
            ')' => depth -= 1,
            c if c.is_whitespace() && depth == 0 => {
                if let Some(s) = start.take() {
                    out.push(&v[s..i]);
                }
            }
            _ => {
                start.get_or_insert(i);
            }
        }
    }
    if let Some(s) = start {
        out.push(&v[s..]);
    }
    out
}

/// A `grid-template-columns` or `-rows` list. `None` for a list this module does not accept,
/// which the declaration ignores.
fn template_of(v: &str, ctx: &LenCtx) -> Option<Vec<TemplateItem>> {
    let v = v.trim();
    if v == "none" {
        return Some(Vec::new());
    }
    let mut out = Vec::new();
    for tok in top_tokens(v) {
        if let Some(inner) = tok
            .strip_prefix("repeat(")
            .and_then(|s| s.strip_suffix(')'))
        {
            let (count, list) = inner.split_once(',')?;
            let count = match count.trim() {
                "auto-fill" => RepeatCount::AutoFill,
                n => RepeatCount::Times(n.parse::<u32>().ok().filter(|n| *n >= 1)?),
            };
            let tracks: Vec<Track> = top_tokens(list)
                .into_iter()
                .map(|t| track_of(t, ctx))
                .collect::<Option<_>>()?;
            if tracks.is_empty() {
                return None;
            }
            out.push(TemplateItem::Repeat(count, tracks));
        } else {
            out.push(TemplateItem::Track(track_of(tok, ctx)?));
        }
    }
    Some(out)
}

/// An alignment keyword as its mode code.
fn mode_of(v: &str) -> Option<u8> {
    Some(match v.trim() {
        "auto" => AUTO,
        "normal" => NORMAL,
        "stretch" => STRETCH,
        "start" | "self-start" | "flex-start" | "left" | "baseline" | "first baseline"
        | "last baseline" | "space-between" | "space-around" | "space-evenly" => START,
        "end" | "self-end" | "flex-end" | "right" => END,
        "center" => CENTER,
        _ => return None,
    })
}

/// One line of a placement: `auto`, `span <n>`, or an integer line. A line number or span beyond
/// `GRID_MAX_TRACKS` is clamped to it, so every placement search stays within the bounds of the
/// grid kernels, and an oversized value still places the item at the grid's limit.
fn edge_of(v: &str) -> Option<Edge> {
    let v = v.trim();
    let limit = GRID_MAX_TRACKS as i64;
    if v.eq_ignore_ascii_case("auto") {
        return Some(Edge::Auto);
    }
    if let Some(n) = v.strip_prefix("span") {
        return n
            .trim()
            .parse::<i64>()
            .ok()
            .filter(|n| *n >= 1)
            .map(|n| Edge::Span(n.min(limit) as u32));
    }
    v.parse::<i64>()
        .ok()
        .filter(|k| *k != 0)
        .map(|k| Edge::Line(k.clamp(-limit, limit) as i32))
}

/// `start / end` of a `grid-column` or `grid-row`; the end defaults to `auto`.
fn placement_of(v: &str) -> Option<(Edge, Edge)> {
    let mut parts = v.split('/');
    let s = edge_of(parts.next()?)?;
    let e = match parts.next() {
        Some(p) => edge_of(p)?,
        None => Edge::Auto,
    };
    if parts.next().is_some() {
        return None;
    }
    Some((s, e))
}

/// Apply one declaration to `g` if it is a grid property. Invalid values are ignored.
pub(super) fn apply_grid(g: &mut GridStyle, prop: &str, val: &str, ctx: &LenCtx) {
    let v = val.trim().to_ascii_lowercase();
    match prop {
        "display" => g.container = matches!(v.as_str(), "grid" | "inline-grid"),
        "grid-template-columns" => {
            if let Some(t) = template_of(val, ctx) {
                g.cols = t;
            }
        }
        "grid-template-rows" => {
            if let Some(t) = template_of(val, ctx) {
                g.rows = t;
            }
        }
        "grid-auto-columns" => {
            if let Some(t) = track_of(val, ctx) {
                g.auto_cols = t;
            }
        }
        "grid-auto-rows" => {
            if let Some(t) = track_of(val, ctx) {
                g.auto_rows = t;
            }
        }
        "grid-auto-flow" => {
            let toks: Vec<&str> = v.split_whitespace().collect();
            if toks.contains(&"column") {
                g.flow_column = true;
            } else if toks.contains(&"row") {
                g.flow_column = false;
            }
        }
        "gap" | "grid-gap" => {
            let toks: Vec<&str> = val.split_whitespace().collect();
            if let Some(first) = toks.first().and_then(|t| length_of(t, ctx)) {
                g.row_gap = Some(first);
                g.col_gap = toks.get(1).and_then(|t| length_of(t, ctx)).or(Some(first));
            }
        }
        "row-gap" | "grid-row-gap" => {
            if let Some(l) = length_of(val, ctx) {
                g.row_gap = Some(l);
            }
        }
        "column-gap" | "grid-column-gap" => {
            if let Some(l) = length_of(val, ctx) {
                g.col_gap = Some(l);
            }
        }
        "justify-content" => {
            if let Some(m) = mode_of(&v) {
                g.justify_content = m;
            }
        }
        "align-content" => {
            if let Some(m) = mode_of(&v) {
                g.align_content = m;
            }
        }
        "justify-items" => {
            if let Some(m) = mode_of(&v) {
                g.justify_items = m;
            }
        }
        "align-items" => {
            if let Some(m) = mode_of(&v) {
                g.align_items = m;
            }
        }
        "justify-self" => {
            if let Some(m) = mode_of(&v) {
                g.justify_self = m;
            }
        }
        "align-self" => {
            if let Some(m) = mode_of(&v) {
                g.align_self = m;
            }
        }
        "place-items" | "place-self" => {
            let toks: Vec<&str> = v.split_whitespace().collect();
            if let Some(align) = toks.first().and_then(|t| mode_of(t)) {
                let justify = toks.get(1).and_then(|t| mode_of(t)).unwrap_or(align);
                if prop == "place-items" {
                    g.align_items = align;
                    g.justify_items = justify;
                } else {
                    g.align_self = align;
                    g.justify_self = justify;
                }
            }
        }
        "grid-column" => {
            if let Some((s, e)) = placement_of(&v) {
                g.col_start = s;
                g.col_end = e;
            }
        }
        "grid-row" => {
            if let Some((s, e)) = placement_of(&v) {
                g.row_start = s;
                g.row_end = e;
            }
        }
        "grid-column-start" => {
            if let Some(e) = edge_of(&v) {
                g.col_start = e;
            }
        }
        "grid-column-end" => {
            if let Some(e) = edge_of(&v) {
                g.col_end = e;
            }
        }
        "grid-row-start" => {
            if let Some(e) = edge_of(&v) {
                g.row_start = e;
            }
        }
        "grid-row-end" => {
            if let Some(e) = edge_of(&v) {
                g.row_end = e;
            }
        }
        "grid-area" => {
            let parts: Vec<&str> = v.split('/').collect();
            if parts.is_empty() || parts.len() > 4 {
                return;
            }
            let at = |i: usize| parts.get(i).and_then(|p| edge_of(p));
            let Some(rs) = at(0) else { return };
            g.row_start = rs;
            g.col_start = at(1).unwrap_or_default();
            g.row_end = at(2).unwrap_or_default();
            g.col_end = at(3).unwrap_or_default();
        }
        _ => {}
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Layout
// ─────────────────────────────────────────────────────────────────────────────

/// Track indices of one item in the rows and columns of the implicit grid.
#[derive(Debug, Clone, Copy)]
struct Cells {
    row: usize,
    rows: usize,
    col: usize,
    cols: usize,
}

/// Size of an item's content box along one axis for its alignment `mode` in an area of `area`
/// pixels: the area for a stretched item, otherwise its fit-content size (CSS Box Alignment 6.1,
/// CSS Grid 12.7 for auto sizes). `int` holds the item's min- and max-content widths.
fn item_content_w(it: &Item, mode: u8, area: i64, int: (f64, f64)) -> i64 {
    if let Some(w) = it.fixed_w {
        return w.round() as i64;
    }
    let ext = (it.margin[1] + it.margin[3] + it.pad[1] + it.pad[3]).max(0);
    let avail = (area - ext).max(0);
    if grid_stretches(mode, true, false) {
        return avail;
    }
    let mn = int.0.round() as i64;
    let mx = int.1.round() as i64;
    mx.min(mn.max(avail))
}

/// Lay out the grid container `el_idx` whose content box starts at `(x, y)` and is `cw` px wide.
/// Returns the content height in px, as the flex code does.
pub(super) fn layout_grid(
    cx: &mut Cx,
    el_idx: usize,
    x: i64,
    y: i64,
    cw: i64,
    rs: &Resolved,
) -> i64 {
    let g = rs.rich.grid.clone();
    let own = &rs.own;
    let mut items = collect_items(cx, el_idx, (x, y), cw, own);
    items.sort_by_key(|it| it.fl.order);
    let styles: Vec<GridStyle> = items
        .iter()
        .map(|it| match &it.kind {
            Kind::Boxed(idx) => cx.resolve(*idx, cw, own).rich.grid.clone(),
            Kind::Run(_) => GridStyle::default(),
        })
        .collect();

    // Container sizes. The width is definite except while measuring with an unbounded width.
    let width_def = cw < INTRINSIC_AVAIL;
    let avail_w: Option<u64> = width_def.then(|| units_of(cw as f64));
    let avail_h: Option<u64> = container_definite_h(cx, el_idx, rs).map(units_of);
    let col_gap = match g.col_gap {
        None => 0,
        Some(l) => gap_units(l, avail_w),
    };
    let row_gap = match g.row_gap {
        None => 0,
        Some(l) => gap_units(l, avail_h),
    };

    // Explicit tracks, then the lines and placements of every item.
    let cols_tpl = expand(&g.cols, avail_w, col_gap);
    let rows_tpl = expand(&g.rows, avail_h, row_gap);
    let n_cols = cols_tpl.len() as u32;
    let n_rows = rows_tpl.len() as u32;
    let row_edges: Vec<(Edge, Edge)> = styles.iter().map(|s| (s.row_start, s.row_end)).collect();
    let col_edges: Vec<(Edge, Edge)> = styles.iter().map(|s| (s.col_start, s.col_end)).collect();
    let flow_col = g.flow_column;
    let (a_edges, b_edges, a_lines, b_lines) = if flow_col {
        (&col_edges, &row_edges, n_cols + 1, n_rows + 1)
    } else {
        (&row_edges, &col_edges, n_rows + 1, n_cols + 1)
    };
    let (a_origin, a_pl) = resolve_axis(a_edges, a_lines);
    let (b_origin, b_pl) = resolve_axis(b_edges, b_lines);
    let (a_explicit, b_explicit) = if flow_col {
        (n_cols, n_rows)
    } else {
        (n_rows, n_cols)
    };
    let pairs: Vec<(Pl, Pl)> = a_pl.iter().copied().zip(b_pl.iter().copied()).collect();
    let (areas, b_count) = place(&pairs, b_origin + b_explicit);
    let a_count = max32(a_origin + a_explicit, a_end(&areas));
    let (n_rows_total, n_cols_total) = if flow_col {
        (b_count, a_count)
    } else {
        (a_count, b_count)
    };
    if n_rows_total as usize > GRID_MAX_TRACKS || n_cols_total as usize > GRID_MAX_TRACKS {
        return 0;
    }
    let (r_origin, c_origin) = if flow_col {
        (b_origin, a_origin)
    } else {
        (a_origin, b_origin)
    };

    // Track lists of the implicit grid.
    let col_tracks: Vec<TrackDef> = (0..n_cols_total)
        .map(|i| {
            let t = track_at(&cols_tpl, i, c_origin, g.auto_cols);
            def_of(t, avail_w)
        })
        .collect();
    let row_tracks: Vec<TrackDef> = (0..n_rows_total)
        .map(|i| {
            let t = track_at(&rows_tpl, i, r_origin, g.auto_rows);
            def_of(t, avail_h)
        })
        .collect();

    // Each item's cells, and its min- and max-content widths.
    let cells: Vec<Cells> = areas
        .iter()
        .map(|ar| {
            let (r, rn, c, cn) = if flow_col {
                (ar.b, ar.bn, ar.a, ar.an)
            } else {
                (ar.a, ar.an, ar.b, ar.bn)
            };
            Cells {
                row: r as usize,
                rows: rn as usize,
                col: c as usize,
                cols: cn as usize,
            }
        })
        .collect();
    let int: Vec<(f64, f64)> = items
        .iter()
        .map(|it| match it.fixed_w {
            Some(w) => (w, w),
            None => intrinsic(cx, it, own),
        })
        .collect();

    // Column sizes (12.4 to 12.8 across).
    let col_contribs: Vec<Contribution> = items
        .iter()
        .enumerate()
        .map(|(k, it)| {
            let ext_h = it.ext_u(true).max(0) as u64;
            let (mn, mx) = match it.fixed_w {
                Some(w) => {
                    let v = units_of(w) + ext_h;
                    (v, v)
                }
                None => (units_of(int[k].0) + ext_h, units_of(int[k].1) + ext_h),
            };
            Contribution {
                start: cells[k].col,
                span: cells[k].cols,
                min_c: mn,
                max_c: mx,
            }
        })
        .collect();
    let (col_sizes, col_off) = solve_axis(
        &col_tracks,
        &col_contribs,
        avail_w,
        col_gap,
        g.justify_content,
    );
    // The grid's track extent is its widest line: an inline-block grid takes its max-content width from
    // it (see `inline_block_atom`), in a measuring pass and at its final width alike.
    let total = col_sizes.iter().sum::<u64>() + track_gutters(col_sizes.len(), col_gap);
    cx.max_line = cx.max_line.max(flex_px(total) as i64);
    let col_starts = track_starts(&col_sizes, col_gap, col_off);

    // Row sizes (12.4 to 12.8 down). An item's height is its height at its area's width.
    let mut row_contribs: Vec<Contribution> = Vec::with_capacity(items.len());
    let mut item_w: Vec<i64> = Vec::with_capacity(items.len());
    for (k, it) in items.iter().enumerate() {
        let c = cells[k];
        let span_u = track_span(&col_sizes, c.col, c.cols, col_gap);
        let (_, w_px) = px_span(col_starts[c.col], span_u);
        let mode = grid_self_mode(styles[k].justify_self, g.justify_items);
        let iw = item_content_w(it, mode, w_px, int[k]);
        item_w.push(iw);
        let ext_v = (it.margin[0] + it.margin[2] + it.pad[0] + it.pad[2]).max(0) as u64 * 64;
        let h_u = match it.fixed_h {
            Some(h) => units_of(h) + ext_v,
            None => {
                let hp = item_height(cx, it, own, iw, cw).max(0) as u64;
                hp * 64
            }
        };
        row_contribs.push(Contribution {
            start: c.row,
            span: c.rows,
            min_c: h_u,
            max_c: h_u,
        });
    }
    let (row_sizes, row_off) = solve_axis(
        &row_tracks,
        &row_contribs,
        avail_h,
        row_gap,
        g.align_content,
    );
    let row_starts = track_starts(&row_sizes, row_gap, row_off);
    let total_rows = row_sizes.iter().sum::<u64>()
        + if row_sizes.len() > 1 {
            (row_sizes.len() as u64 - 1) * row_gap
        } else {
            0
        };

    // Place every item in its area: the margin box is aligned in the area (CSS Box Alignment 6.1).
    for (k, it) in items.iter().enumerate() {
        let c = cells[k];
        let (ax, aw) = px_span(
            col_starts[c.col],
            track_span(&col_sizes, c.col, c.cols, col_gap),
        );
        let (ay, ah) = px_span(
            row_starts[c.row],
            track_span(&row_sizes, c.row, c.rows, row_gap),
        );
        let mj = grid_self_mode(styles[k].justify_self, g.justify_items);
        let ma = grid_self_mode(styles[k].align_self, g.align_items);
        let ext_h = (it.margin[1] + it.margin[3] + it.pad[1] + it.pad[3]).max(0);
        let ext_v = (it.margin[0] + it.margin[2] + it.pad[0] + it.pad[2]).max(0);
        let iw = item_w[k];
        let outer_w = iw + ext_h;
        let (bw, mw) = grid_align_offset(mj, false, aw.max(0) as u64, outer_w.max(0) as u64);
        let off_x = if bw { -(mw as i64) } else { mw as i64 };
        let stretch_v = grid_stretches(ma, it.fixed_h.is_none(), false);
        let content_h: Option<i64> = if stretch_v {
            Some((ah - ext_v).max(0))
        } else {
            it.fixed_h.map(|h| h.round() as i64)
        };
        let outer_h = match content_h {
            Some(h) => h + ext_v,
            None => item_height(cx, it, own, iw, cw).max(0),
        };
        let (bh, mh) = grid_align_offset(ma, false, ah.max(0) as u64, outer_h.max(0) as u64);
        let off_y = if bh { -(mh as i64) } else { mh as i64 };
        let px = x + ax + off_x;
        let py = y + ay + off_y;
        match &it.kind {
            Kind::Boxed(idx) => {
                let idx = *idx;
                with_force(cx, idx, (Some(iw), content_h), |cx| {
                    layout_block(cx, idx, px, py, cw, own)
                });
            }
            Kind::Run(atoms) => {
                layout_inline_rich(cx, atoms, px, py, iw, own);
            }
        }
    }
    flex_px(total_rows) as i64
}

/// The track sizing function at implicit index `i`: an explicit track inside the explicit grid
/// (which starts at `origin`), the `grid-auto-*` track elsewhere.
fn track_at(explicit: &[Track], i: u32, origin: u32, auto: Track) -> Track {
    if i >= origin && ((i - origin) as usize) < explicit.len() {
        explicit[(i - origin) as usize]
    } else {
        auto
    }
}

/// The gutters between `n` tracks.
fn track_gutters(n: usize, gap: u64) -> u64 {
    if n > 1 {
        (n as u64 - 1) * gap
    } else {
        0
    }
}

/// A span's size: its tracks plus the gutters between them (`grid_span_size`).
fn track_span(sizes: &[u64], start: usize, n: usize, gap: u64) -> u64 {
    let end = (start + n).min(sizes.len());
    let sum: u64 = sizes[start.min(end)..end].iter().sum();
    grid_span_size(sum, n.max(1) as u32, gap)
}

/// A gap length in layout units. A percentage resolves against `basis` and is zero when that
/// size is indefinite.
fn gap_units(l: FlexLen, basis: Option<u64>) -> u64 {
    match l {
        FlexLen::Px(p) => units_of(p as f64),
        FlexLen::Pct(f) => {
            let pct = pct_millionths(f);
            match basis {
                Some(bs) => grid_len(true, pct, true, bs).1,
                None => 0,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx() -> LenCtx {
        LenCtx {
            em: 16.0,
            rem: 16.0,
            vw: 800.0,
            vh: 600.0,
            pct_base: Some(800.0),
        }
    }

    #[test]
    fn template_parses_fixed_fr_minmax_and_repeat() {
        let c = ctx();
        let t = template_of("100px 1fr minmax(50px, 2fr) repeat(2, auto)", &c).unwrap();
        assert_eq!(t.len(), 4);
        assert_eq!(
            t[1],
            TemplateItem::Track(Track {
                min: Breadth::Auto,
                max: Breadth::Fr(1.0)
            })
        );
        assert!(matches!(
            t[3],
            TemplateItem::Repeat(RepeatCount::Times(2), _)
        ));
    }

    #[test]
    fn placement_forms_resolve() {
        assert_eq!(
            placement_of("2 / span 3"),
            Some((Edge::Line(2), Edge::Span(3)))
        );
        assert_eq!(
            placement_of("1 / -1"),
            Some((Edge::Line(1), Edge::Line(-1)))
        );
        assert_eq!(placement_of("span 2"), Some((Edge::Span(2), Edge::Auto)));
        assert_eq!(placement_of("0"), None);
    }

    #[test]
    fn negative_line_counts_from_the_end() {
        // Three explicit tracks, four lines; `-1` is the last line, index 3.
        let (origin, pl) = resolve_axis(&[(Edge::Line(1), Edge::Line(-1))], 4);
        assert_eq!(origin, 0);
        assert!(pl[0].definite);
        assert_eq!((pl[0].start, pl[0].span), (0, 3));
    }

    #[test]
    fn auto_items_take_the_first_free_cell() {
        // Two columns; the first item covers (0,0), the second auto item takes (0,1).
        let pairs = vec![
            (
                Pl {
                    definite: false,
                    start: 0,
                    span: 1,
                },
                Pl {
                    definite: false,
                    start: 0,
                    span: 1,
                },
            ),
            (
                Pl {
                    definite: false,
                    start: 0,
                    span: 1,
                },
                Pl {
                    definite: false,
                    start: 0,
                    span: 1,
                },
            ),
            (
                Pl {
                    definite: false,
                    start: 0,
                    span: 1,
                },
                Pl {
                    definite: false,
                    start: 0,
                    span: 1,
                },
            ),
        ];
        let (areas, cap) = place(&pairs, 2);
        assert_eq!(cap, 2);
        assert_eq!((areas[0].a, areas[0].b), (0, 0));
        assert_eq!((areas[1].a, areas[1].b), (0, 1));
        assert_eq!((areas[2].a, areas[2].b), (1, 0));
    }

    #[test]
    fn repeat_is_bounded() {
        let c = ctx();
        let t = template_of("repeat(100000000, 10px)", &c).unwrap();
        assert!(expand(&t, None, 0).len() <= GRID_MAX_TRACKS);
    }

    /// Layout units of `px` pixels, as the expansion sees them.
    fn u(px: f64) -> u64 {
        units_of(px)
    }

    #[test]
    fn auto_fill_counts_minmax_tracks_by_their_min_and_percent_tracks_by_their_size() {
        let c = ctx();
        // minmax(100px, 1fr): the max is flexible, so the min (100px) sizes it. 350px with a 10px gap
        // holds three 100px tracks (3 * 110 <= 360) and not four.
        let t = template_of("repeat(auto-fill, minmax(100px, 1fr))", &c).unwrap();
        assert_eq!(expand(&t, Some(u(350.0)), u(10.0)).len(), 3);
        // 25% of a definite 400px track is 100px; with a 10px gap, 3 * 110 + 10 <= 410 < 4 * 110 + 10.
        let t = template_of("repeat(auto-fill, 25%)", &c).unwrap();
        assert_eq!(expand(&t, Some(u(400.0)), u(10.0)).len(), 3);
        // An indefinite size gives one repetition.
        assert_eq!(expand(&t, None, u(10.0)).len(), 1);
    }

    #[test]
    fn auto_fill_base_is_the_other_tracks_and_a_repetition_is_at_least_one_pixel() {
        let c = ctx();
        // 200px and then repeat(auto-fill, 100px) in 500px: 200 + k * 100 <= 500 gives k = 3.
        let t = template_of("200px repeat(auto-fill, 100px)", &c).unwrap();
        assert_eq!(expand(&t, Some(u(500.0)), 0).len(), 4);
        // With a 10px gap the base is 200px + 10px and each repetition 110px: 210 + 2 * 110 <= 510.
        assert_eq!(expand(&t, Some(u(500.0)), u(10.0)).len(), 3);
        // A zero-width track is one pixel: 100px of room holds 100 repetitions.
        let t = template_of("repeat(auto-fill, minmax(0px, 1fr))", &c).unwrap();
        assert_eq!(expand(&t, Some(u(100.0)), 0).len(), 100);
    }

    #[test]
    fn line_numbers_and_spans_are_clamped_to_the_track_limit() {
        assert_eq!(
            edge_of("span 4000000000"),
            Some(Edge::Span(GRID_MAX_TRACKS as u32))
        );
        assert_eq!(
            edge_of("-2000000000"),
            Some(Edge::Line(-(GRID_MAX_TRACKS as i32)))
        );
        assert_eq!(
            edge_of("2000000000"),
            Some(Edge::Line(GRID_MAX_TRACKS as i32))
        );
        assert_eq!(edge_of("3"), Some(Edge::Line(3)));
    }

    #[test]
    fn fr_tracks_share_the_free_space_in_proportion() {
        // 1fr 2fr over 300 units with no gutters: 100 and 200.
        let defs = [
            TrackDef {
                min_kind: 1,
                min_val: 0,
                max_kind: 4,
                max_val: 0,
                flex: 1_000_000,
            },
            TrackDef {
                min_kind: 1,
                min_val: 0,
                max_kind: 4,
                max_val: 0,
                flex: 2_000_000,
            },
        ];
        let (sizes, off) = solve_axis(&defs, &[], Some(300), 0, NORMAL);
        assert_eq!(sizes, vec![100, 200]);
        assert_eq!(off, 0);
    }

    #[test]
    fn fr_factors_within_the_cap_are_unchanged_and_larger_totals_are_scaled_to_fit_u32() {
        let defs = |f: &[u32]| -> Vec<TrackDef> {
            f.iter()
                .map(|&flex| TrackDef {
                    min_kind: 1,
                    min_val: 0,
                    max_kind: 4,
                    max_val: 0,
                    flex,
                })
                .collect()
        };
        assert_eq!(
            fr_factors(&defs(&[1_000_000, 2_000_000])),
            vec![1_000_000, 2_000_000]
        );
        let big = fr_factors(&defs(&[1_000_000_000; 5]));
        let total: u64 = big.iter().sum();
        assert!(total <= u32::MAX as u64, "scaled total {total}");
        assert!(
            big.windows(2).all(|w| w[0] == w[1]),
            "equal factors stay equal: {big:?}"
        );
        assert!(big.iter().all(|&f| f >= 1));
        // A zero factor stays zero and a tiny one stays nonzero.
        let mixed = fr_factors(&defs(&[u32::MAX, 0, 1]));
        assert_eq!(mixed[1], 0);
        assert!(mixed[2] >= 1 && mixed[0] >= mixed[2]);
        assert!(mixed.iter().sum::<u64>() <= u32::MAX as u64);
    }

    #[test]
    fn percentages_saturate_at_the_u32_range() {
        assert_eq!(pct_millionths(0.5), 500_000);
        assert_eq!(pct_millionths(-1.0), 0);
        assert_eq!(pct_millionths(4e9), u32::MAX as u64);
    }
}
