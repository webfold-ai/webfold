// Copyright 2024 — Ptyktos Holdings
//! Geometry and shading primitives: anti-aliased rounded rectangles, gradients, blurred
//! shadows, thick polylines.
//!
//! Everything is `f32` arithmetic restricted to `+ - * /`, `sqrt`, `floor`, `ceil`, `min`, `max`
//! and `abs` (all exactly specified by IEEE-754), plus a hand-rolled sine/cosine, so results do
//! not depend on the host's `libm`.

use super::canvas::{IRect, Rgba};
use crate::layout::{ColorStop, Gradient, GradientKind, RadialExtent, StopPos};

#[inline]
pub fn cov_u8(c: f32) -> u8 {
    (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8
}

/// A rounded rectangle in device space (uniform corner radius).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RRect {
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    pub r: f32,
}

impl RRect {
    pub fn new(x: f32, y: f32, w: f32, h: f32, r: f32) -> RRect {
        let w = w.max(0.0);
        let h = h.max(0.0);
        RRect {
            x0: x,
            y0: y,
            x1: x + w,
            y1: y + h,
            r: r.clamp(0.0, w.min(h) * 0.5),
        }
    }

    pub fn width(&self) -> f32 {
        self.x1 - self.x0
    }

    pub fn height(&self) -> f32 {
        self.y1 - self.y0
    }

    /// Shrink by `(l, t, r, b)`; the corner radius shrinks by the larger adjacent inset.
    pub fn inset(&self, l: f32, t: f32, r: f32, b: f32) -> RRect {
        let x0 = self.x0 + l;
        let y0 = self.y0 + t;
        let x1 = (self.x1 - r).max(x0);
        let y1 = (self.y1 - b).max(y0);
        let rad = (self.r - l.max(t).max(r).max(b)).max(0.0);
        RRect::new(x0, y0, x1 - x0, y1 - y0, rad)
    }

    pub fn grow(&self, d: f32) -> RRect {
        if d >= 0.0 {
            RRect::new(
                self.x0 - d,
                self.y0 - d,
                self.width() + 2.0 * d,
                self.height() + 2.0 * d,
                if self.r > 0.0 { self.r + d } else { 0.0 },
            )
        } else {
            self.inset(-d, -d, -d, -d)
        }
    }

    pub fn shifted(&self, dx: f32, dy: f32) -> RRect {
        RRect {
            x0: self.x0 + dx,
            y0: self.y0 + dy,
            x1: self.x1 + dx,
            y1: self.y1 + dy,
            r: self.r,
        }
    }

    pub fn bounds(&self) -> IRect {
        IRect::new(
            self.x0.floor() as i32,
            self.y0.floor() as i32,
            self.x1.ceil() as i32,
            self.y1.ceil() as i32,
        )
    }

    /// Coverage of device pixel `(px, py)` (its unit square), 0..=255.
    pub fn coverage(&self, px: i32, py: i32) -> u8 {
        let (fx, fy) = (px as f32, py as f32);
        if self.r <= 0.0 {
            let cx = ((fx + 1.0).min(self.x1) - fx.max(self.x0)).clamp(0.0, 1.0);
            let cy = ((fy + 1.0).min(self.y1) - fy.max(self.y0)).clamp(0.0, 1.0);
            return cov_u8(cx * cy);
        }
        let cx = (self.x0 + self.x1) * 0.5;
        let cy = (self.y0 + self.y1) * 0.5;
        let hx = (self.x1 - self.x0) * 0.5;
        let hy = (self.y1 - self.y0) * 0.5;
        let qx = (fx + 0.5 - cx).abs() - (hx - self.r);
        let qy = (fy + 0.5 - cy).abs() - (hy - self.r);
        let ox = qx.max(0.0);
        let oy = qy.max(0.0);
        let d = (ox * ox + oy * oy).sqrt() + qx.max(qy).min(0.0) - self.r;
        cov_u8(0.5 - d)
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Trigonometry without libm
// ─────────────────────────────────────────────────────────────────────────────

const RAD_PER_DEG: f32 = 0.017_453_292;

/// `(sin, cos)` of `deg` degrees from a fixed-term Taylor series on `[0°, 90°)` plus quadrant
/// symmetry; bit-identical on every host.
pub fn sin_cos_deg(deg: f32) -> (f32, f32) {
    if !deg.is_finite() {
        return (0.0, 1.0);
    }
    let a = deg - 360.0 * (deg / 360.0).floor();
    let q = ((a / 90.0).floor() as i32).clamp(0, 3);
    let r = (a - 90.0 * q as f32) * RAD_PER_DEG;
    let r2 = r * r;
    let s = r
        * (1.0
            - r2 / 6.0
                * (1.0
                    - r2 / 20.0
                        * (1.0
                            - r2 / 42.0
                                * (1.0 - r2 / 72.0 * (1.0 - r2 / 110.0 * (1.0 - r2 / 156.0))))));
    let c = 1.0
        - r2 / 2.0
            * (1.0
                - r2 / 12.0
                    * (1.0
                        - r2 / 30.0 * (1.0 - r2 / 56.0 * (1.0 - r2 / 90.0 * (1.0 - r2 / 132.0)))));
    match q {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Gradients
// ─────────────────────────────────────────────────────────────────────────────

/// Gradient stops resolved to positions along the gradient line (in `0..=1` units of its
/// length), non-decreasing, with premultiplied float colours.
#[derive(Debug, Clone)]
pub struct Stops {
    pos: Vec<f32>,
    col: Vec<[f32; 4]>,
    repeating: bool,
}

fn premul_f(c: &ColorStop) -> [f32; 4] {
    let a = c.alpha as f32 / 255.0;
    [
        c.color.0 as f32 * a,
        c.color.1 as f32 * a,
        c.color.2 as f32 * a,
        c.alpha as f32,
    ]
}

impl Stops {
    /// CSS Images 3 §3.5.1 colour-stop fixup.
    pub fn resolve(stops: &[ColorStop], line_len: f32, repeating: bool) -> Stops {
        let n = stops.len();
        let mut pos: Vec<Option<f32>> = stops
            .iter()
            .map(|s| match s.pos {
                StopPos::Auto => None,
                StopPos::Frac(f) => Some(f),
                StopPos::Px(p) => Some(if line_len > 0.0 { p / line_len } else { 0.0 }),
            })
            .collect();
        if let Some(first) = pos.first_mut() {
            first.get_or_insert(0.0);
        }
        if n > 1 {
            if let Some(last) = pos.last_mut() {
                last.get_or_insert(1.0);
            }
        }
        // Monotonic fixup of explicit positions.
        let mut max_so_far = f32::MIN;
        for p in pos.iter_mut().flatten() {
            if *p < max_so_far {
                *p = max_so_far;
            }
            max_so_far = *p;
        }
        // Distribute runs of Auto evenly between their explicit neighbours.
        let mut i = 0;
        while i < n {
            if pos[i].is_none() {
                let start = i;
                while i < n && pos[i].is_none() {
                    i += 1;
                }
                let lo = pos[start - 1].unwrap_or(0.0);
                let hi = pos[i].unwrap_or(1.0);
                let count = (i - start + 1) as f32;
                for k in start..i {
                    pos[k] = Some(lo + (hi - lo) * (k - start + 1) as f32 / count);
                }
            } else {
                i += 1;
            }
        }
        Stops {
            pos: pos.into_iter().map(|p| p.unwrap_or(0.0)).collect(),
            col: stops.iter().map(premul_f).collect(),
            repeating,
        }
    }

    pub fn sample(&self, t: f32) -> Rgba {
        let n = self.pos.len();
        if n == 0 {
            return Rgba::TRANSPARENT;
        }
        let first = self.pos[0];
        let last = self.pos[n - 1];
        let mut t = t;
        if self.repeating && last > first {
            let period = last - first;
            t = first + ((t - first) - period * ((t - first) / period).floor());
        } else if t < first {
            // Before the first stop: its colour (matters for hard stops at one position).
            return un_premul(self.col[0]);
        } else if t > last {
            return un_premul(self.col[n - 1]);
        }
        let mut k = 0;
        while k + 1 < n && self.pos[k + 1] < t {
            k += 1;
        }
        let (a, b) = (self.col[k], self.col[(k + 1).min(n - 1)]);
        let (pa, pb) = (self.pos[k], self.pos[(k + 1).min(n - 1)]);
        let f = if pb > pa {
            ((t - pa) / (pb - pa)).clamp(0.0, 1.0)
        } else if t >= pb {
            1.0
        } else {
            0.0
        };
        let m = |i: usize| a[i] + (b[i] - a[i]) * f;
        let al = m(3);
        if al <= 0.0 {
            return Rgba::TRANSPARENT;
        }
        let un = |v: f32| ((v * 255.0 / al) + 0.5).clamp(0.0, 255.0) as u8;
        Rgba(
            un(m(0)),
            un(m(1)),
            un(m(2)),
            (al + 0.5).clamp(0.0, 255.0) as u8,
        )
    }
}

fn un_premul(c: [f32; 4]) -> Rgba {
    let al = c[3];
    if al <= 0.0 {
        return Rgba::TRANSPARENT;
    }
    let un = |v: f32| ((v * 255.0 / al) + 0.5).clamp(0.0, 255.0) as u8;
    Rgba(
        un(c[0]),
        un(c[1]),
        un(c[2]),
        (al + 0.5).clamp(0.0, 255.0) as u8,
    )
}

/// A gradient bound to a device-space box, ready to colour pixels.
#[derive(Debug, Clone)]
pub struct GradientPaint {
    stops: Stops,
    shape: Shape,
}

#[derive(Debug, Clone)]
enum Shape {
    Linear {
        cx: f32,
        cy: f32,
        dx: f32,
        dy: f32,
        len: f32,
    },
    Radial {
        cx: f32,
        cy: f32,
        rx: f32,
        ry: f32,
    },
}

impl GradientPaint {
    /// `(x, y, w, h)` is the gradient box in device pixels; `scale` converts CSS-px stop
    /// positions to device px.
    pub fn new(g: &Gradient, (x, y, w, h): (f32, f32, f32, f32), scale: f32) -> GradientPaint {
        match &g.kind {
            GradientKind::Linear { angle_deg, corner } => {
                let (dx, dy) = match corner {
                    Some((sx, sy)) => {
                        let (vx, vy) = (*sx as f32 * h, *sy as f32 * w);
                        let n = (vx * vx + vy * vy).sqrt();
                        if n > 0.0 {
                            (vx / n, vy / n)
                        } else {
                            (0.0, 1.0)
                        }
                    }
                    None => {
                        let (s, c) = sin_cos_deg(*angle_deg);
                        (s, -c)
                    }
                };
                let len = (w * dx).abs() + (h * dy).abs();
                GradientPaint {
                    stops: Stops::resolve(&scale_stops(&g.stops, scale), len, g.repeating),
                    shape: Shape::Linear {
                        cx: x + w * 0.5,
                        cy: y + h * 0.5,
                        dx,
                        dy,
                        len: len.max(1e-6),
                    },
                }
            }
            GradientKind::Radial {
                circle,
                cx,
                cy,
                extent,
            } => {
                let (px, py) = (x + w * cx, y + h * cy);
                let (l, r, t, b) = (px - x, x + w - px, py - y, y + h - py);
                let (l, r, t, b) = (l.abs(), r.abs(), t.abs(), b.abs());
                let sqrt2 = 1.414_213_6f32;
                let (rx, ry) = match (extent, circle) {
                    (RadialExtent::ClosestSide, true) => {
                        let m = l.min(r).min(t).min(b);
                        (m, m)
                    }
                    (RadialExtent::ClosestSide, false) => (l.min(r), t.min(b)),
                    (RadialExtent::FarthestSide, true) => {
                        let m = l.max(r).max(t).max(b);
                        (m, m)
                    }
                    (RadialExtent::FarthestSide, false) => (l.max(r), t.max(b)),
                    (RadialExtent::ClosestCorner, true) => {
                        let (a, c) = (l.min(r), t.min(b));
                        let d = (a * a + c * c).sqrt();
                        (d, d)
                    }
                    (RadialExtent::ClosestCorner, false) => (l.min(r) * sqrt2, t.min(b) * sqrt2),
                    (RadialExtent::FarthestCorner, true) => {
                        let (a, c) = (l.max(r), t.max(b));
                        let d = (a * a + c * c).sqrt();
                        (d, d)
                    }
                    (RadialExtent::FarthestCorner, false) => (l.max(r) * sqrt2, t.max(b) * sqrt2),
                };
                GradientPaint {
                    stops: Stops::resolve(&scale_stops(&g.stops, scale), rx, g.repeating),
                    shape: Shape::Radial {
                        cx: px,
                        cy: py,
                        rx: rx.max(1e-6),
                        ry: ry.max(1e-6),
                    },
                }
            }
        }
    }

    pub fn color_at(&self, px: i32, py: i32) -> Rgba {
        let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
        let t = match &self.shape {
            Shape::Linear {
                cx,
                cy,
                dx,
                dy,
                len,
            } => ((fx - cx) * dx + (fy - cy) * dy) / len + 0.5,
            Shape::Radial { cx, cy, rx, ry } => {
                let (a, b) = ((fx - cx) / rx, (fy - cy) / ry);
                (a * a + b * b).sqrt()
            }
        };
        self.stops.sample(t)
    }
}

/// Stops positioned in CSS px become device px (so `Stops::resolve` can divide by the device
/// length).
fn scale_stops(stops: &[ColorStop], scale: f32) -> Vec<ColorStop> {
    stops
        .iter()
        .map(|s| ColorStop {
            pos: match s.pos {
                StopPos::Px(p) => StopPos::Px(p * scale),
                o => o,
            },
            ..*s
        })
        .collect()
}

// ─────────────────────────────────────────────────────────────────────────────
// Blur
// ─────────────────────────────────────────────────────────────────────────────

/// Box sizes whose three successive passes approximate a Gaussian of std-dev `sigma`.
fn box_sizes(sigma: f32) -> [i32; 3] {
    let n = 3.0f32;
    let ideal = (12.0 * sigma * sigma / n + 1.0).sqrt();
    let mut wl = ideal.floor() as i32;
    if wl % 2 == 0 {
        wl -= 1;
    }
    let wl = wl.max(1);
    let wu = wl + 2;
    let wlf = wl as f32;
    let m = ((12.0 * sigma * sigma - n * wlf * wlf - 4.0 * n * wlf - 3.0 * n) / (-4.0 * wlf - 4.0))
        .round() as i32;
    let mut out = [wl; 3];
    for (i, o) in out.iter_mut().enumerate() {
        *o = if (i as i32) < m { wl } else { wu };
    }
    out
}

fn box_blur_axis(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let div = (2 * r + 1) as u32;
    let (outer, inner) = if horizontal { (h, w) } else { (w, h) };
    let at = |o: usize, i: usize| {
        if horizontal {
            o * w + i
        } else {
            i * w + o
        }
    };
    for o in 0..outer {
        let mut sum: u32 = 0;
        for i in 0..=r.min(inner.saturating_sub(1)) {
            sum += src[at(o, i)] as u32;
        }
        for i in 0..inner {
            dst[at(o, i)] = ((sum + div / 2) / div) as u8;
            // Slide the window: add i + r + 1, drop i - r.
            if i + r + 1 < inner {
                sum += src[at(o, i + r + 1)] as u32;
            }
            if i >= r {
                sum -= src[at(o, i - r)] as u32;
            }
        }
    }
}

/// Blur an 8-bit mask in place (outside the mask counts as 0).
pub fn blur_mask(mask: &mut [u8], w: usize, h: usize, sigma: f32) {
    if sigma <= 0.0 || w == 0 || h == 0 || mask.len() < w * h {
        return;
    }
    let mut tmp = vec![0u8; w * h];
    for size in box_sizes(sigma) {
        let r = ((size - 1) / 2).max(0) as usize;
        if r == 0 {
            continue;
        }
        box_blur_axis(mask, &mut tmp, w, h, r, true);
        box_blur_axis(&tmp, mask, w, h, r, false);
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Polylines
// ─────────────────────────────────────────────────────────────────────────────

fn dist_to_segment(p: (f32, f32), a: (f32, f32), b: (f32, f32)) -> f32 {
    let (abx, aby) = (b.0 - a.0, b.1 - a.1);
    let (apx, apy) = (p.0 - a.0, p.1 - a.1);
    let len2 = abx * abx + aby * aby;
    let t = if len2 > 0.0 {
        ((apx * abx + apy * aby) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dy) = (apx - abx * t, apy - aby * t);
    (dx * dx + dy * dy).sqrt()
}

/// Coverage of pixel `(px, py)` by a polyline of stroke `width` (round joins and caps).
pub fn polyline_coverage(pts: &[(f32, f32)], width: f32, px: i32, py: i32) -> u8 {
    let p = (px as f32 + 0.5, py as f32 + 0.5);
    let mut best = f32::MAX;
    if pts.len() == 1 {
        let (dx, dy) = (p.0 - pts[0].0, p.1 - pts[0].1);
        best = (dx * dx + dy * dy).sqrt();
    }
    for seg in pts.windows(2) {
        best = best.min(dist_to_segment(p, seg[0], seg[1]));
    }
    cov_u8(width * 0.5 + 0.5 - best)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Color;

    fn close(a: f32, b: f32, e: f32) -> bool {
        (a - b).abs() <= e
    }

    #[test]
    fn sin_cos_deg_matches_known_values_without_libm() {
        for (deg, s, c) in [
            (0.0, 0.0, 1.0),
            (30.0, 0.5, 0.866_025_4),
            (45.0, 0.707_106_8, 0.707_106_8),
            (90.0, 1.0, 0.0),
            (180.0, 0.0, -1.0),
            (270.0, -1.0, 0.0),
            (-90.0, -1.0, 0.0),
            (725.0, 0.087_155_74, 0.996_194_7),
        ] {
            let (ss, cc) = sin_cos_deg(deg);
            assert!(close(ss, s, 2e-6) && close(cc, c, 2e-6), "{deg}: {ss} {cc}");
        }
        assert_eq!(sin_cos_deg(f32::NAN), (0.0, 1.0));
    }

    #[test]
    fn rect_coverage_is_exact_for_whole_and_fractional_edges() {
        let r = RRect::new(2.0, 2.0, 4.0, 4.0, 0.0);
        assert_eq!(r.coverage(3, 3), 255);
        assert_eq!(r.coverage(1, 3), 0);
        assert_eq!(r.coverage(6, 3), 0);
        let half = RRect::new(0.5, 0.0, 2.0, 1.0, 0.0);
        assert_eq!(half.coverage(0, 0), 128, "half-covered column");
        assert_eq!(half.coverage(1, 0), 255);
        assert_eq!(half.coverage(2, 0), 128);
    }

    #[test]
    fn rounded_corners_cut_the_corner_and_keep_the_edges() {
        let r = RRect::new(0.0, 0.0, 20.0, 20.0, 8.0);
        assert_eq!(r.coverage(0, 0), 0, "corner pixel is outside the arc");
        assert_eq!(r.coverage(10, 10), 255);
        assert_eq!(r.coverage(10, 0), 255, "straight edge is untouched");
        // Somewhere along the arc there are partially covered (anti-aliased) pixels.
        let partial = (0..8)
            .flat_map(|y| (0..8).map(move |x| (x, y)))
            .filter(|&(x, y)| (1..255).contains(&r.coverage(x, y)))
            .count();
        assert!(partial >= 4, "arc has anti-aliased pixels, got {partial}");
        // Symmetric under mirroring.
        for (x, y) in [(1, 2), (2, 1), (3, 3)] {
            assert_eq!(r.coverage(x, y), r.coverage(19 - x, y));
            assert_eq!(r.coverage(x, y), r.coverage(x, 19 - y));
        }
        // Radius larger than half the side clamps to a circle.
        let c = RRect::new(0.0, 0.0, 10.0, 10.0, 99.0);
        assert_eq!(c.r, 5.0);
    }

    #[test]
    fn inset_and_grow_adjust_the_radius() {
        let r = RRect::new(0.0, 0.0, 40.0, 40.0, 10.0);
        assert_eq!(r.inset(4.0, 4.0, 4.0, 4.0).r, 6.0);
        assert_eq!(r.inset(12.0, 12.0, 12.0, 12.0).r, 0.0);
        assert_eq!(r.grow(3.0).r, 13.0);
        assert_eq!(RRect::new(0.0, 0.0, 4.0, 4.0, 0.0).grow(2.0).r, 0.0);
    }

    fn stop(r: u8, g: u8, b: u8, pos: StopPos) -> ColorStop {
        ColorStop {
            color: Color(r, g, b),
            alpha: 255,
            pos,
        }
    }

    #[test]
    fn stops_distribute_auto_positions_and_clamp_monotonic() {
        let s = Stops::resolve(
            &[
                stop(255, 0, 0, StopPos::Auto),
                stop(0, 255, 0, StopPos::Auto),
                stop(0, 0, 255, StopPos::Auto),
            ],
            100.0,
            false,
        );
        assert_eq!(s.sample(0.0), Rgba(255, 0, 0, 255));
        assert_eq!(s.sample(0.5), Rgba(0, 255, 0, 255));
        assert_eq!(s.sample(1.0), Rgba(0, 0, 255, 255));
        assert_eq!(
            s.sample(-3.0),
            Rgba(255, 0, 0, 255),
            "clamped before the first stop"
        );
        let mid = s.sample(0.25);
        assert!(mid.0.abs_diff(128) <= 1 && mid.1.abs_diff(128) <= 1 && mid.2 == 0);
        // A hard stop (same position twice) is a step, and px positions use the line length.
        let hard = Stops::resolve(
            &[
                stop(0, 0, 0, StopPos::Frac(0.0)),
                stop(0, 0, 0, StopPos::Px(50.0)),
                stop(255, 255, 255, StopPos::Frac(0.5)),
                stop(255, 255, 255, StopPos::Frac(1.0)),
            ],
            100.0,
            false,
        );
        assert_eq!(hard.sample(0.49).0, 0);
        assert_eq!(hard.sample(0.51).0, 255);
    }

    #[test]
    fn repeating_gradients_wrap() {
        let s = Stops::resolve(
            &[
                stop(0, 0, 0, StopPos::Frac(0.0)),
                stop(255, 255, 255, StopPos::Frac(0.25)),
            ],
            100.0,
            true,
        );
        assert_eq!(s.sample(0.0).0, 0);
        let (a, b) = (s.sample(0.1), s.sample(0.35));
        assert!(a.0.abs_diff(b.0) <= 1, "period is the stop span");
    }

    #[test]
    fn translucent_stops_interpolate_premultiplied() {
        let s = Stops::resolve(
            &[
                ColorStop {
                    color: Color(255, 0, 0),
                    alpha: 0,
                    pos: StopPos::Frac(0.0),
                },
                ColorStop {
                    color: Color(0, 0, 255),
                    alpha: 255,
                    pos: StopPos::Frac(1.0),
                },
            ],
            1.0,
            false,
        );
        let m = s.sample(0.5);
        // Premultiplied: the transparent red contributes nothing, so the midpoint is pure blue
        // at half alpha rather than a purple.
        assert_eq!((m.0, m.1, m.2), (0, 0, 255));
        assert!(m.3.abs_diff(128) <= 1);
    }

    #[test]
    fn blur_spreads_a_block_and_preserves_its_mass() {
        let (w, h) = (61usize, 61usize);
        let mut m = vec![0u8; w * h];
        for y in 25..36 {
            for x in 25..36 {
                m[y * w + x] = 255;
            }
        }
        let before: u32 = m.iter().map(|v| *v as u32).sum();
        blur_mask(&mut m, w, h, 3.0);
        let after: u32 = m.iter().map(|v| *v as u32).sum();
        assert!(m[30 * w + 30] > 200, "centre stays mostly covered");
        assert!(
            m[30 * w + 23] > 0 && m[30 * w + 23] < 255,
            "edge is feathered outward"
        );
        assert_eq!(m[30 * w + 22], m[30 * w + 38], "symmetric about the block");
        assert!(
            after.abs_diff(before) * 50 <= before,
            "mass kept within 2% ({before} -> {after})"
        );
        // sigma 0 is the identity (negative control for the spreading assertion).
        let mut id = vec![0u8; w * h];
        id[30 * w + 30] = 255;
        blur_mask(&mut id, w, h, 0.0);
        assert_eq!(id[30 * w + 31], 0);
    }

    #[test]
    fn polyline_coverage_is_a_distance_field() {
        let line = [(1.0, 5.5), (9.0, 5.5)];
        assert_eq!(polyline_coverage(&line, 2.0, 5, 5), 255);
        assert_eq!(polyline_coverage(&line, 2.0, 5, 9), 0);
        let edge = polyline_coverage(&line, 2.0, 5, 3);
        assert!(edge < 255);
    }
}
