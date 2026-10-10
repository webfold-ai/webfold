// Copyright 2024 — Ptyktos Holdings
//! Premultiplied-RGBA8 pixel layers and exact integer compositing.
//!
//! Every blend is integer arithmetic (`div255` is the exact rounded `x / 255`), so a canvas is a
//! pure function of the sequence of operations applied to it.

/// A straight-alpha RGBA colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rgba(pub u8, pub u8, pub u8, pub u8);

impl Rgba {
    pub const WHITE: Rgba = Rgba(255, 255, 255, 255);
    pub const TRANSPARENT: Rgba = Rgba(0, 0, 0, 0);
}

/// Half-open integer rectangle in device pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl IRect {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> IRect {
        IRect { x0, y0, x1, y1 }
    }

    pub fn is_empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }

    pub fn width(&self) -> i32 {
        (self.x1 - self.x0).max(0)
    }

    pub fn height(&self) -> i32 {
        (self.y1 - self.y0).max(0)
    }

    pub fn intersect(&self, o: &IRect) -> IRect {
        IRect {
            x0: self.x0.max(o.x0),
            y0: self.y0.max(o.y0),
            x1: self.x1.min(o.x1),
            y1: self.y1.min(o.y1),
        }
    }

    pub fn union(&self, o: &IRect) -> IRect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        IRect {
            x0: self.x0.min(o.x0),
            y0: self.y0.min(o.y0),
            x1: self.x1.max(o.x1),
            y1: self.y1.max(o.y1),
        }
    }

    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x0 && x < self.x1 && y >= self.y0 && y < self.y1
    }
}

/// Exact `round(x / 255)` for `x <= 255 * 255 + 255`.
#[inline]
pub fn div255(x: u32) -> u32 {
    let t = x + 128;
    (t + (t >> 8)) >> 8
}

/// A rectangular pixel layer positioned at `(ox, oy)` in device space.
#[derive(Debug, Clone)]
pub struct Canvas {
    pub ox: i32,
    pub oy: i32,
    pub w: i32,
    pub h: i32,
    /// Premultiplied RGBA, row-major.
    px: Vec<u8>,
}

impl Canvas {
    /// A layer filled with `fill` (straight alpha in; stored premultiplied).
    pub fn new(ox: i32, oy: i32, w: i32, h: i32, fill: Rgba) -> Canvas {
        let (w, h) = (w.max(0), h.max(0));
        let mut px = vec![0u8; w as usize * h as usize * 4];
        if fill.3 != 0 {
            let p = premul(fill);
            for c in px.chunks_exact_mut(4) {
                c.copy_from_slice(&p);
            }
        }
        Canvas { ox, oy, w, h, px }
    }

    pub fn bounds(&self) -> IRect {
        IRect::new(self.ox, self.oy, self.ox + self.w, self.oy + self.h)
    }

    #[inline]
    fn idx(&self, x: i32, y: i32) -> Option<usize> {
        let (lx, ly) = (x - self.ox, y - self.oy);
        if lx < 0 || ly < 0 || lx >= self.w || ly >= self.h {
            None
        } else {
            Some((ly as usize * self.w as usize + lx as usize) * 4)
        }
    }

    /// The straight-alpha pixel at device `(x, y)`, or transparent outside the layer.
    pub fn get(&self, x: i32, y: i32) -> Rgba {
        match self.idx(x, y).and_then(|i| self.px.get(i..i + 4)) {
            Some(p) => unpremul([p[0], p[1], p[2], p[3]]),
            None => Rgba::TRANSPARENT,
        }
    }

    /// Source-over a straight-alpha colour with coverage `cov` (0..=255) at device `(x, y)`.
    #[inline]
    pub fn blend(&mut self, x: i32, y: i32, c: Rgba, cov: u8) {
        if cov == 0 || c.3 == 0 {
            return;
        }
        let Some(i) = self.idx(x, y) else { return };
        let a = if cov == 255 {
            c.3 as u32
        } else {
            div255(c.3 as u32 * cov as u32)
        };
        if a == 0 {
            return;
        }
        let Some(d) = self.px.get_mut(i..i + 4) else {
            return;
        };
        let inv = 255 - a;
        let sr = div255(c.0 as u32 * a);
        let sg = div255(c.1 as u32 * a);
        let sb = div255(c.2 as u32 * a);
        d[0] = (sr + div255(d[0] as u32 * inv)).min(255) as u8;
        d[1] = (sg + div255(d[1] as u32 * inv)).min(255) as u8;
        d[2] = (sb + div255(d[2] as u32 * inv)).min(255) as u8;
        d[3] = (a + div255(d[3] as u32 * inv)).min(255) as u8;
    }

    /// Source-over a premultiplied pixel scaled by `alpha`/255 (layer compositing).
    pub fn blend_premul(&mut self, x: i32, y: i32, src: [u8; 4], alpha: u8) {
        if alpha == 0 || src[3] == 0 {
            return;
        }
        let Some(i) = self.idx(x, y) else { return };
        let Some(d) = self.px.get_mut(i..i + 4) else {
            return;
        };
        let s = |v: u8| {
            if alpha == 255 {
                v as u32
            } else {
                div255(v as u32 * alpha as u32)
            }
        };
        let (sr, sg, sb, sa) = (s(src[0]), s(src[1]), s(src[2]), s(src[3]));
        let inv = 255 - sa;
        d[0] = (sr + div255(d[0] as u32 * inv)).min(255) as u8;
        d[1] = (sg + div255(d[1] as u32 * inv)).min(255) as u8;
        d[2] = (sb + div255(d[2] as u32 * inv)).min(255) as u8;
        d[3] = (sa + div255(d[3] as u32 * inv)).min(255) as u8;
    }

    /// The raw premultiplied pixel at device `(x, y)`.
    pub fn get_premul(&self, x: i32, y: i32) -> [u8; 4] {
        match self.idx(x, y).and_then(|i| self.px.get(i..i + 4)) {
            Some(p) => [p[0], p[1], p[2], p[3]],
            None => [0; 4],
        }
    }

    /// The layer as straight-alpha RGBA8 (unpremultiplied with exact rounding).
    pub fn to_rgba8(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.px.len());
        for p in self.px.chunks_exact(4) {
            let c = unpremul([p[0], p[1], p[2], p[3]]);
            out.extend_from_slice(&[c.0, c.1, c.2, c.3]);
        }
        out
    }
}

fn premul(c: Rgba) -> [u8; 4] {
    let a = c.3 as u32;
    [
        div255(c.0 as u32 * a) as u8,
        div255(c.1 as u32 * a) as u8,
        div255(c.2 as u32 * a) as u8,
        c.3,
    ]
}

fn unpremul(p: [u8; 4]) -> Rgba {
    let a = p[3] as u32;
    if a == 0 {
        return Rgba::TRANSPARENT;
    }
    if a == 255 {
        return Rgba(p[0], p[1], p[2], 255);
    }
    let up = |v: u8| (((v as u32) * 255 + a / 2) / a).min(255) as u8;
    Rgba(up(p[0]), up(p[1]), up(p[2]), p[3])
}

/// Multiply two 8-bit coverages.
#[inline]
pub fn mul255(a: u8, b: u8) -> u8 {
    if a == 255 {
        b
    } else if b == 255 {
        a
    } else {
        div255(a as u32 * b as u32) as u8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn div255_is_the_exact_rounded_quotient_over_its_whole_domain() {
        for x in 0..=(255u32 * 255 + 255) {
            let exact = ((x as f64) / 255.0).round() as u32;
            assert_eq!(div255(x), exact, "x = {x}");
        }
    }

    #[test]
    fn source_over_blend_follows_the_formula() {
        let mut c = Canvas::new(0, 0, 2, 1, Rgba::WHITE);
        c.blend(0, 0, Rgba(0, 0, 0, 255), 128);
        // 255 * (1 - 128/255) = 127.
        assert_eq!(c.get(0, 0), Rgba(127, 127, 127, 255));
        assert_eq!(c.get(1, 0), Rgba::WHITE, "neighbour untouched");
        // Zero coverage and zero alpha are no-ops; out of bounds is ignored.
        c.blend(1, 0, Rgba(0, 0, 0, 255), 0);
        c.blend(1, 0, Rgba(0, 0, 0, 0), 255);
        c.blend(9, 9, Rgba(0, 0, 0, 255), 255);
        assert_eq!(c.get(1, 0), Rgba::WHITE);
    }

    #[test]
    fn transparent_canvas_keeps_straight_alpha_roundtrip() {
        let mut c = Canvas::new(0, 0, 1, 1, Rgba::TRANSPARENT);
        c.blend(0, 0, Rgba(200, 100, 50, 255), 128);
        let p = c.get(0, 0);
        assert_eq!(p.3, 128);
        assert!(p.0.abs_diff(200) <= 1 && p.1.abs_diff(100) <= 1 && p.2.abs_diff(50) <= 1);
        assert_eq!(c.to_rgba8().len(), 4);
    }

    #[test]
    fn layer_composite_applies_group_alpha() {
        let mut base = Canvas::new(0, 0, 1, 1, Rgba::WHITE);
        let mut layer = Canvas::new(0, 0, 1, 1, Rgba::TRANSPARENT);
        layer.blend(0, 0, Rgba(255, 0, 0, 255), 255);
        base.blend_premul(0, 0, layer.get_premul(0, 0), 128);
        let p = base.get(0, 0);
        assert_eq!((p.0, p.3), (255, 255));
        assert!(p.1.abs_diff(127) <= 1 && p.2.abs_diff(127) <= 1);
    }

    #[test]
    fn irect_algebra() {
        let a = IRect::new(0, 0, 10, 10);
        let b = IRect::new(5, 5, 20, 8);
        assert_eq!(a.intersect(&b), IRect::new(5, 5, 10, 8));
        assert_eq!(a.union(&b), IRect::new(0, 0, 20, 10));
        assert!(a.intersect(&IRect::new(20, 20, 30, 30)).is_empty());
        assert_eq!(IRect::new(3, 3, 1, 1).width(), 0);
    }
}
