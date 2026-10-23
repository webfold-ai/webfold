//! Grid lines and placement (CSS Grid 8.3, 8.3.1, 8.5): line resolution, span clamping and
//! the sparse auto-placement of items into the implicit grid, on the `grid_*` kernels.

use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// Lines and placement (CSS Grid 8.3, 8.3.1, 8.5)
// ─────────────────────────────────────────────────────────────────────────────

/// An item's placement in one axis, in the implicit grid's track indices.
#[derive(Debug, Clone, Copy)]
pub(super) struct Pl {
    pub(super) definite: bool,
    pub(super) start: u32,
    pub(super) span: u32,
}

/// Clamp a definite placement so it ends no later than the track limit: its start is at most the
/// last track and its span is cut to fit. Every area then lies within `GRID_MAX_TRACKS` tracks, so
/// the placement searches and the track count stay bounded whatever the page writes.
pub(super) fn clamp_to_limit(p: Pl) -> Pl {
    if !p.definite {
        return p;
    }
    let limit = GRID_MAX_TRACKS as u32;
    let start = p.start.min(limit - 1);
    Pl {
        definite: true,
        start,
        span: p.span.clamp(1, limit - start),
    }
}

/// Resolve the edges of every item along one axis with `lines` explicit lines (the tracks plus
/// one). Returns the number of implicit lines before the explicit grid (the origin) and each
/// item's placement. The origin grows until every line resolves and every item's placement is
/// past the first line (`grid_axis_deficit`).
pub(super) fn resolve_axis(edges: &[(Edge, Edge)], lines: u32) -> (u32, Vec<Pl>) {
    let mut origin = 0u32;
    loop {
        let mut need = 0u32;
        let mut resolved: Vec<[(u8, u32); 2]> = Vec::with_capacity(edges.len());
        for &(s, e) in edges {
            let mut r = [(0u8, 0u32); 2];
            for (j, edge) in [s, e].into_iter().enumerate() {
                r[j] = match edge {
                    Edge::Auto => (0, 0),
                    Edge::Span(n) => (2, n.max(1)),
                    Edge::Line(k) => {
                        let (ok, idx) = grid_line(origin, lines, k < 0, k.unsigned_abs());
                        if ok {
                            (1, idx)
                        } else {
                            // A negative line before the first implicit line needs the lines it
                            // lacks before the origin (CSS Grid 8.3, `lineDeficit`).
                            need = need.max(k.unsigned_abs().saturating_sub(origin + lines));
                            (0, 0)
                        }
                    }
                };
            }
            resolved.push(r);
        }
        if need == 0 {
            for r in &resolved {
                need = need.max(grid_axis_deficit(r[0].0, r[0].1, r[1].0, r[1].1));
            }
        }
        if need == 0 {
            let places = resolved
                .iter()
                .map(|r| {
                    let (definite, start, span) = grid_axis_place(r[0].0, r[0].1, r[1].0, r[1].1);
                    clamp_to_limit(Pl {
                        definite,
                        start,
                        span,
                    })
                })
                .collect();
            return (origin, places);
        }
        origin += need;
    }
}

/// A placed area: `a` and `an` in the flow axis (the axis auto-placement advances along, rows for
/// `grid-auto-flow: row`), `b` and `bn` across it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Area {
    pub(super) a: u32,
    pub(super) an: u32,
    pub(super) b: u32,
    pub(super) bn: u32,
}

pub(super) fn max32(a: u32, b: u32) -> u32 {
    grid_max(a as u64, b as u64) as u32
}

/// The occupied cells' end in the flow axis.
pub(super) fn a_end(p: &[Area]) -> u32 {
    p.iter().fold(0, |acc, y| max32(acc, y.a + y.an))
}

/// The occupied cells' end across the flow axis.
pub(super) fn b_end(p: &[Area]) -> u32 {
    p.iter().fold(0, |acc, y| max32(acc, y.b + y.bn))
}

/// `clear`: no occupied cell meets the area.
pub(super) fn clear(p: &[Area], a: u32, m: u32, b: u32, n: u32) -> bool {
    !p.iter()
        .any(|y| grid_meet(a, m, y.a, y.an) && grid_meet(b, n, y.b, y.bn))
}

/// `fitAt`: the area fits in the `cap` tracks across the flow axis and is clear.
pub(super) fn fit_at(p: &[Area], m: u32, n: u32, cap: u32, r: u32, c: u32) -> bool {
    grid_fits(c, n, cap) && clear(p, r, m, c, n)
}

/// `firstFrom`: the first `start + j`, `j < fuel`, that passes; `start + fuel` when none does.
pub(super) fn first_from(fuel: u32, start: u32, mut t: impl FnMut(u32) -> bool) -> u32 {
    for j in 0..fuel {
        if t(start + j) {
            return start + j;
        }
    }
    start + fuel
}

/// `colIn`: the first column from `s` where the item fits in row `r`.
pub(super) fn col_in(p: &[Area], m: u32, n: u32, cap: u32, r: u32, s: u32) -> u32 {
    first_from(cap, s, |c| fit_at(p, m, n, cap, r, c))
}

/// `rowOk`: row `r` has room for the item from the cursor's column (`rowFrom`).
pub(super) fn row_ok(p: &[Area], m: u32, n: u32, cap: u32, r0: u32, c0: u32, r: u32) -> bool {
    let c = col_in(p, m, n, cap, r, grid_row_from(r0, c0, r));
    fit_at(p, m, n, cap, r, c)
}

/// `autoSpot`: the first row from the cursor with room, and the column the item takes in it.
pub(super) fn auto_spot(p: &[Area], m: u32, n: u32, cap: u32, r0: u32, c0: u32) -> (u32, u32) {
    let r = first_from(a_end(p) + 1, r0, |r| row_ok(p, m, n, cap, r0, c0, r));
    (r, col_in(p, m, n, cap, r, grid_row_from(r0, c0, r)))
}

/// `lockedRow`: the first row, from the cursor, where an item with a definite column is clear.
pub(super) fn locked_row(p: &[Area], m: u32, cs: u32, n: u32, r: u32, c: u32) -> u32 {
    first_from(a_end(p), grid_locked_start(cs, r, c), |rr| {
        clear(p, rr, m, cs, n)
    })
}

/// `lockedCol`: the first column from `s` where an item with a definite row is clear.
pub(super) fn locked_col(p: &[Area], rs: u32, m: u32, n: u32, s: u32) -> u32 {
    first_from(b_end(p), s, |c| clear(p, rs, m, c, n))
}

/// Place every item of 8.5 (sparse) and return each item's area, in item order, and the number of
/// implicit tracks across the flow axis. `explicit_b` is the end of the explicit tracks across it.
pub(super) fn place(items: &[(Pl, Pl)], explicit_b: u32) -> (Vec<Area>, u32) {
    let mut out: Vec<Option<Area>> = vec![None; items.len()];
    let mut p: Vec<Area> = Vec::new();
    // Step 1: items with a definite position in both axes.
    for (k, &(a, b)) in items.iter().enumerate() {
        if a.definite && b.definite {
            let area = Area {
                a: a.start,
                an: a.span,
                b: b.start,
                bn: b.span,
            };
            out[k] = Some(area);
            p.push(area);
        }
    }
    // Step 2: items with a definite row and an automatic column, each row's cursor in turn.
    let mut cur: HashMap<u32, u32> = HashMap::new();
    for (k, &(a, b)) in items.iter().enumerate() {
        if a.definite && !b.definite {
            let s = cur.get(&a.start).copied().unwrap_or(0);
            let c = locked_col(&p, a.start, a.span, b.span, s);
            let area = Area {
                a: a.start,
                an: a.span,
                b: c,
                bn: b.span,
            };
            out[k] = Some(area);
            p.push(area);
            cur.insert(a.start, c + b.span);
        }
    }
    // Step 3: the implicit tracks across the flow axis.
    let mut need = 0u32;
    for &(a, b) in items {
        if !a.definite {
            let nb = if b.definite { b.start + b.span } else { b.span };
            need = max32(need, nb);
        }
    }
    let cap = max32(max32(explicit_b, b_end(&p)), need);
    // Step 4: the auto-placement cursor walks the remaining items.
    let (mut cr, mut cc) = (0u32, 0u32);
    for (k, &(a, b)) in items.iter().enumerate() {
        if a.definite {
            continue;
        }
        let m = a.span;
        let area = if b.definite {
            let row = locked_row(&p, m, b.start, b.span, cr, cc);
            cr = row;
            cc = b.start;
            Area {
                a: row,
                an: m,
                b: b.start,
                bn: b.span,
            }
        } else {
            let (row, col) = auto_spot(&p, m, b.span, cap, cr, cc);
            cr = row;
            cc = col;
            Area {
                a: row,
                an: m,
                b: col,
                bn: b.span,
            }
        };
        out[k] = Some(area);
        p.push(area);
    }
    (out.into_iter().flatten().collect(), cap)
}
