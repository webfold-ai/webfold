//! Grid track sizing (CSS Grid 7.2, 7.2.3.2, 11.1, 12.4 to 12.8, 12.7.1): template expansion,
//! `auto-fill` counts, track definitions, the `fr` solve and track offsets, on the `grid_*` kernels.

use super::*;

// ─────────────────────────────────────────────────────────────────────────────
// Tracks
// ─────────────────────────────────────────────────────────────────────────────

/// A percentage's fraction in millionths, saturated at `u32::MAX`. A container size is a
/// `u32` count of units (`units_of`), so every `grid_len` product stays below `2^64`, which is
/// the precondition of `grid_len_refines`.
pub(super) fn pct_millionths(f: f32) -> u64 {
    (f as f64 * 1e6).round().clamp(0.0, u32::MAX as f64) as u64
}

/// Layout units of a track's definite size against `basis` (the container's size along the axis):
/// its max breadth when that is definite, else its min breadth, else `None` (CSS Grid 7.2.3.2).
pub(super) fn definite_units(t: &Track, basis: Option<u64>) -> Option<u64> {
    let of = |b: Breadth| match b {
        Breadth::Len(FlexLen::Px(p)) => Some(units_of(p as f64)),
        Breadth::Len(FlexLen::Pct(f)) => basis.map(|bs| {
            let pct = pct_millionths(f);
            grid_len(true, pct, true, bs).1
        }),
        _ => None,
    };
    of(t.max).or_else(|| of(t.min))
}

/// The `base` of `autoRepeat`: the definite sizes of every template track other than the
/// `auto-fill` list at `skip`, plus one gutter each. A track with no definite size counts as 0,
/// and every repetition of a `repeat()` list counts.
pub(super) fn other_tracks_base(
    tpl: &[TemplateItem],
    skip: usize,
    basis: Option<u64>,
    gap: u64,
) -> u64 {
    let mut sum = 0u64;
    for (i, item) in tpl.iter().enumerate() {
        if i == skip {
            continue;
        }
        let (reps, tracks): (u64, &[Track]) = match item {
            TemplateItem::Track(t) => (1, std::slice::from_ref(t)),
            TemplateItem::Repeat(RepeatCount::Times(n), tracks) => (*n as u64, tracks),
            TemplateItem::Repeat(RepeatCount::AutoFill, tracks) => (1, tracks),
        };
        for t in tracks {
            let size = definite_units(t, basis).unwrap_or(0).saturating_add(gap);
            sum = sum.saturating_add(size.saturating_mul(reps));
        }
    }
    sum
}

/// Expand the template to its tracks. An `auto-fill` list takes the most repetitions that fit
/// `avail` (CSS Grid 7.2.3.2, `grid_auto_repeat`): the other tracks are the base, and one
/// repetition is the sum of its tracks' definite sizes, each at least 1px, plus a gutter each.
/// An indefinite `avail` gives one repetition.
pub(super) fn expand(tpl: &[TemplateItem], avail: Option<u64>, gap: u64) -> Vec<Track> {
    let mut out = Vec::new();
    for (idx, item) in tpl.iter().enumerate() {
        match item {
            TemplateItem::Track(t) => out.push(*t),
            TemplateItem::Repeat(RepeatCount::Times(n), tracks) => {
                for _ in 0..*n {
                    if out.len() >= GRID_MAX_TRACKS {
                        break;
                    }
                    out.extend_from_slice(tracks);
                }
            }
            TemplateItem::Repeat(RepeatCount::AutoFill, tracks) => {
                let k = match avail {
                    Some(a) => {
                        let base = other_tracks_base(tpl, idx, Some(a), gap);
                        let unit: u64 = tracks
                            .iter()
                            .map(|t| {
                                definite_units(t, Some(a))
                                    .unwrap_or(0)
                                    .max(units_of(1.0))
                                    .saturating_add(gap)
                            })
                            .sum();
                        grid_auto_repeat(a, gap, base, unit) as usize
                    }
                    None => 1,
                };
                for _ in 0..k {
                    if out.len() >= GRID_MAX_TRACKS {
                        break;
                    }
                    out.extend_from_slice(tracks);
                }
            }
        }
    }
    out
}

/// Track sizing inputs of one track, after percentages are resolved against the container.
#[derive(Debug, Clone, Copy)]
pub(super) struct TrackDef {
    pub(super) min_kind: u8,
    pub(super) min_val: u64,
    pub(super) max_kind: u8,
    pub(super) max_val: u64,
    pub(super) flex: u32,
}

/// Kind code and value of one breadth: min kinds `0` fixed, `1` auto, `2` min-content, `3`
/// max-content; max kinds add `4` for `fr` (with its factor in millionths).
pub(super) fn kind_of(b: Breadth, basis: Option<u64>, max: bool) -> (u8, u64, u32) {
    match b {
        Breadth::Len(FlexLen::Px(p)) => (0, units_of(p as f64), 0),
        Breadth::Len(FlexLen::Pct(f)) => match basis {
            Some(bs) => {
                let pct = pct_millionths(f);
                (0, grid_len(true, pct, true, bs).1, 0)
            }
            // CSS Grid 7.2: a percentage of an indefinite size is `auto`.
            None => (1, 0, 0),
        },
        Breadth::Auto => (1, 0, 0),
        Breadth::MinContent => (2, 0, 0),
        Breadth::MaxContent => (3, 0, 0),
        Breadth::Fr(f) => {
            if max {
                (4, 0, factor_units(f))
            } else {
                (1, 0, 0)
            }
        }
    }
}

pub(super) fn def_of(t: Track, basis: Option<u64>) -> TrackDef {
    let (min_kind, min_val, _) = kind_of(t.min, basis, false);
    let (max_kind, max_val, flex) = kind_of(t.max, basis, true);
    TrackDef {
        min_kind,
        min_val,
        max_kind,
        max_val,
        flex,
    }
}

/// One item's contribution to the tracks it spans, in layout units (outer sizes).
#[derive(Debug, Clone, Copy)]
pub(super) struct Contribution {
    pub(super) start: usize,
    pub(super) span: usize,
    pub(super) min_c: u64,
    pub(super) max_c: u64,
}

/// One flexible or inflexible track as the fr algorithm sees it (CSS Grid 12.7.1).
#[derive(Debug, Clone, Copy)]
pub(super) struct FrT {
    pub(super) base: u64,
    pub(super) flex: u64,
    pub(super) flexible: bool,
}

/// Which tracks the 12.7.1 freeze loop treats as inflexible: non-flexible tracks from the start,
/// and every flexible track whose share at the hypothetical fr size is below its base size.
pub(super) fn fr_solve(space: u64, gutters: u64, ts: &[FrT]) -> Vec<bool> {
    let mut frozen: Vec<bool> = ts.iter().map(|t| !t.flexible).collect();
    loop {
        let used = gutters
            + ts.iter()
                .zip(&frozen)
                .filter(|(_, f)| **f)
                .map(|(t, _)| t.base)
                .sum::<u64>();
        let l = grid_fr_leftover(space, used);
        let sum_flex: u64 = ts
            .iter()
            .zip(&frozen)
            .filter(|(_, f)| !**f)
            .map(|(t, _)| t.flex)
            .sum();
        let total = grid_fr_total(sum_flex);
        let (l32, t32) = (
            l.min(u32::MAX as u64) as u32,
            total.min(u32::MAX as u64) as u32,
        );
        let mut next = frozen.clone();
        let mut any = false;
        for (i, t) in ts.iter().enumerate() {
            if !frozen[i]
                && grid_fr_violates(
                    l32,
                    t32,
                    t.base.min(u32::MAX as u64) as u32,
                    t.flex.min(u32::MAX as u64) as u32,
                    false,
                )
            {
                next[i] = true;
                any = true;
            }
        }
        if !any {
            return frozen;
        }
        frozen = next;
    }
}

/// The leftover space `L` and the divisor `T` of the hypothetical fr size, `L / T` units per
/// millionth of `1fr` (CSS Grid 12.7.1), for a space to fill `space` and gutters `gutters`.
pub(super) fn fr_fraction(space: u64, gutters: u64, ts: &[FrT]) -> (u64, u64) {
    let frozen = fr_solve(space, gutters, ts);
    let used = gutters
        + ts.iter()
            .zip(&frozen)
            .filter(|(_, f)| **f)
            .map(|(t, _)| t.base)
            .sum::<u64>();
    let l = grid_fr_leftover(space, used);
    let sum_flex: u64 = ts
        .iter()
        .zip(&frozen)
        .filter(|(_, f)| !**f)
        .map(|(t, _)| t.flex)
        .sum();
    (l, grid_fr_total(sum_flex))
}

/// Largest total of the flex factors the fr kernels take: `u32::MAX` less the track limit, so
/// that the scaled factors (each raised to at least one) still sum to at most `u32::MAX`.
pub(super) const FR_SUM_CAP: u64 = u32::MAX as u64 - GRID_MAX_TRACKS as u64;

/// The flex factors of one axis in millionths of `1fr`. When their total exceeds `FR_SUM_CAP`,
/// every factor is divided by one common divisor, `ceil(total / FR_SUM_CAP)`, and a nonzero
/// factor stays at least one. Shares keep their proportions up to that rounding, and every
/// running sum the kernels form stays inside `u32`. Factors within the cap are unchanged.
pub(super) fn fr_factors(defs: &[TrackDef]) -> Vec<u64> {
    let raw: Vec<u64> = defs.iter().map(|d| d.flex as u64).collect();
    let total: u64 = raw.iter().sum();
    if total <= FR_SUM_CAP {
        return raw;
    }
    let divisor = total.div_ceil(FR_SUM_CAP);
    raw.iter()
        .map(|&f| if f == 0 { 0 } else { (f / divisor).max(1) })
        .collect()
}

/// Track sizes of one axis, in layout units (CSS Grid 12.4 to 12.8). `avail` is the definite size
/// of the grid container along the axis, or `None` when it is indefinite. `align` is the
/// `justify-content` or `align-content` mode. Returns the used size of every track and the offset
/// of the first track.
pub(super) fn solve_axis(
    defs: &[TrackDef],
    contribs: &[Contribution],
    avail: Option<u64>,
    gap: u64,
    align: u8,
) -> (Vec<u64>, u64) {
    let n = defs.len();
    let gutters = if n > 1 { (n as u64 - 1) * gap } else { 0 };

    // 12.4 initialize track sizes.
    let mut base = vec![0u64; n];
    let mut has = vec![false; n];
    let mut limit = vec![0u64; n];
    for (i, d) in defs.iter().enumerate() {
        let (b, h, l) = grid_track_init(d.min_kind, d.min_val, d.max_kind, d.max_val);
        base[i] = b;
        has[i] = h;
        limit[i] = l;
    }
    // 12.5 step 2 and 4: items spanning one track, in item order.
    for c in contribs.iter().filter(|c| c.span == 1 && c.start < n) {
        let i = c.start;
        let d = defs[i];
        let (b, h, l) = grid_track_contribute(
            d.min_kind, d.max_kind, base[i], has[i], limit[i], c.min_c, c.min_c, c.max_c,
        );
        base[i] = b;
        has[i] = h;
        limit[i] = l;
    }
    // 12.5 step 5: an infinite growth limit becomes the base size.
    for i in 0..n {
        limit[i] = grid_track_limit(base[i], has[i], limit[i]);
    }

    // 12.6 maximize tracks: positive free space goes to the base sizes, freezing at the limits.
    let mut sizes = match avail {
        Some(a) => {
            let used = gutters + base.iter().sum::<u64>();
            if a > used {
                let items: Vec<UnitItem> = (0..n)
                    .map(|i| UnitItem {
                        base: base[i],
                        lo: base[i],
                        hi: Some(limit[i]),
                        grow: 1_000_000,
                        shrink: 0,
                    })
                    .collect();
                resolve_units(Some(a), gutters, &items)
            } else {
                base.clone()
            }
        }
        None => limit.clone(),
    };

    // 12.7 expand flexible tracks.
    if defs.iter().any(|d| d.max_kind == 4) {
        let flex = fr_factors(defs);
        let ts: Vec<FrT> = (0..n)
            .map(|i| FrT {
                base: sizes[i],
                flex: flex[i],
                flexible: defs[i].max_kind == 4,
            })
            .collect();
        match avail {
            Some(a) => {
                let frozen = fr_solve(a, gutters, &ts);
                let used = gutters
                    + ts.iter()
                        .zip(&frozen)
                        .filter(|(_, f)| **f)
                        .map(|(t, _)| t.base)
                        .sum::<u64>();
                let l = grid_fr_leftover(a, used);
                let sum_flex: u64 = ts
                    .iter()
                    .zip(&frozen)
                    .filter(|(_, f)| !**f)
                    .map(|(t, _)| t.flex)
                    .sum();
                let t = grid_fr_total(sum_flex);
                // frShares: cumulative-rounded shares over the unfrozen flex factors, in order.
                let mut p = 0u64;
                for i in 0..n {
                    if !frozen[i] {
                        let share = flex_share(
                            l.min(u32::MAX as u64) as u32,
                            p as u32,
                            ts[i].flex as u32,
                            t.min(u32::MAX as u64) as u32,
                        )
                        .1 as u64;
                        sizes[i] = grid_fr_size(false, sizes[i], share);
                        p += ts[i].flex;
                    }
                }
            }
            None => {
                // Indefinite free space: the used flex fraction is the largest candidate.
                let mut best: (u64, u64) = (0, 1_000_000);
                let offer = |best: &mut (u64, u64), cand: (u64, u64)| {
                    if cand.1 == 0 {
                        return;
                    }
                    let le = grid_ratio_le(
                        cand.0.min(u32::MAX as u64) as u32,
                        cand.1.min(u32::MAX as u64) as u32,
                        best.0.min(u32::MAX as u64) as u32,
                        best.1.min(u32::MAX as u64) as u32,
                    );
                    if !le {
                        *best = cand;
                    }
                };
                for i in 0..n {
                    if ts[i].flexible {
                        let cand = if ts[i].flex > 1_000_000 {
                            (ts[i].base, ts[i].flex)
                        } else {
                            (ts[i].base, 1_000_000)
                        };
                        offer(&mut best, cand);
                    }
                }
                for c in contribs {
                    let end = (c.start + c.span).min(n);
                    if c.start >= end || !ts[c.start..end].iter().any(|t| t.flexible) {
                        continue;
                    }
                    let sub = &ts[c.start..end];
                    let g = if sub.len() > 1 {
                        (sub.len() as u64 - 1) * gap
                    } else {
                        0
                    };
                    let (l, t) = fr_fraction(c.max_c, g, sub);
                    offer(&mut best, (l, t));
                }
                for i in 0..n {
                    if ts[i].flexible {
                        sizes[i] = grid_fr_apply(
                            sizes[i],
                            best.0.min(u32::MAX as u64) as u32,
                            best.1.min(u32::MAX as u64) as u32,
                            ts[i].flex.min(u32::MAX as u64) as u32,
                        );
                    }
                }
            }
        }
    }

    // 12.8 stretch auto tracks, or place the tracks by `justify-content` and `align-content`.
    let mut offset = 0u64;
    if let Some(a) = avail {
        let total = sizes.iter().sum::<u64>() + gutters;
        if a > total {
            let free = a - total;
            if matches!(align, 0 | NORMAL | STRETCH) {
                let autos: Vec<usize> = (0..n).filter(|&i| defs[i].max_kind == 1).collect();
                let k = autos.len() as u32;
                for (j, &i) in autos.iter().enumerate() {
                    sizes[i] +=
                        flex_share(free.min(u32::MAX as u64) as u32, j as u32, 1, k).1 as u64;
                }
            } else if align == END {
                offset = free;
            } else if align == CENTER {
                offset = free / 2;
            }
        }
    }
    (sizes, offset)
}

/// Start of every track, from the first track's offset (`grid_next_start` between tracks).
pub(super) fn track_starts(sizes: &[u64], gap: u64, offset: u64) -> Vec<u64> {
    let mut out = Vec::with_capacity(sizes.len());
    let mut s = offset;
    for &size in sizes {
        out.push(s);
        s = grid_next_start(s, size, gap);
    }
    out
}

/// A span's start and size in pixels: both edges snap to whole pixels, as the flex code does.
pub(super) fn px_span(start_u: u64, size_u: u64) -> (i64, i64) {
    let a = flex_px(start_u) as i64;
    let b = flex_px(start_u + size_u) as i64;
    (a, b - a)
}
