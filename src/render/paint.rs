// Copyright 2024 — Ptyktos Holdings
//! The painter: executes a list of [`PaintOp`]s onto a [`Canvas`].
//!
//! Ops are applied strictly in order into one pixel buffer. Nothing here is order-dependent on
//! hashing or on thread scheduling; every colour is the result of fixed integer / IEEE
//! arithmetic, so a given op list renders to the same bytes on every host and in every thread.

use super::canvas::{div255, mul255, Canvas, IRect, Rgba};
use super::font::GlyphMask;
use super::fontbook::FontBook;
use super::images::{sample, ImageStore};
use super::shapes::{blur_mask, cov_u8, polyline_coverage, GradientPaint, RRect};
use crate::layout::{BorderStyle, Color, Ink, PaintOp};
use std::collections::HashMap;
use std::rc::Rc;

/// How glyph origins are positioned horizontally.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TextPositioning {
    /// Round every glyph origin to a whole device pixel: maximally stable under tiny layout
    /// shifts, slightly uneven spacing.
    WholePixel,
    /// Quantise to quarter-pixel phases (four cached rasterisations per glyph). Default.
    #[default]
    Quarter,
}

/// Static configuration of one paint pass.
pub struct PaintConfig<'a> {
    /// Device pixels per CSS pixel.
    pub scale: f32,
    /// CSS-space point (already scaled to device px) that maps to the canvas' top-left.
    pub origin: (f32, f32),
    pub fonts: Option<&'a FontBook>,
    pub images: Option<&'a ImageStore<'a>>,
    pub positioning: TextPositioning,
}

struct Layer {
    canvas: Canvas,
    alpha: u8,
}

#[derive(Clone, Copy)]
struct ClipState {
    rect: IRect,
}

type GlyphKey = (u8, u16, u32, u8);

pub struct Painter<'a> {
    cfg: PaintConfig<'a>,
    layers: Vec<Layer>,
    clip_stack: Vec<(ClipState, Option<RRect>)>,
    clip_rect: IRect,
    clip_rrects: Vec<RRect>,
    glyphs: HashMap<GlyphKey, Option<Rc<GlyphMask>>>,
}

pub fn ink_rgba(ink: &Ink) -> Rgba {
    match ink {
        Ink::Text => Rgba(0, 0, 0, 255),
        Ink::Link => Rgba(0, 0, 255, 255),
        Ink::Paper => Rgba(255, 255, 255, 255),
        Ink::ControlFill => Rgba(200, 200, 200, 255),
        Ink::ControlBorder => Rgba(100, 100, 100, 255),
        Ink::Custom(Color(r, g, b)) => Rgba(*r, *g, *b, 255),
        Ink::Rgba(Color(r, g, b), a) => Rgba(*r, *g, *b, *a),
    }
}

impl<'a> Painter<'a> {
    pub fn new(cfg: PaintConfig<'a>, canvas: Canvas) -> Painter<'a> {
        let clip_rect = canvas.bounds();
        Painter {
            cfg,
            layers: vec![Layer { canvas, alpha: 255 }],
            clip_stack: Vec::new(),
            clip_rect,
            clip_rrects: Vec::new(),
            glyphs: HashMap::new(),
        }
    }

    /// Finish and return the base canvas.
    pub fn into_canvas(mut self) -> Canvas {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        match self.layers.pop() {
            Some(l) => l.canvas,
            None => Canvas::new(0, 0, 0, 0, Rgba::TRANSPARENT),
        }
    }

    #[inline]
    fn dx(&self, v: i64) -> f32 {
        v as f32 * self.cfg.scale - self.cfg.origin.0
    }

    #[inline]
    fn dy(&self, v: i64) -> f32 {
        v as f32 * self.cfg.scale - self.cfg.origin.1
    }

    fn rrect(&self, x: i64, y: i64, w: i64, h: i64, r: i64) -> RRect {
        RRect::new(
            self.dx(x),
            self.dy(y),
            w as f32 * self.cfg.scale,
            h as f32 * self.cfg.scale,
            r as f32 * self.cfg.scale,
        )
    }

    fn canvas(&mut self) -> &mut Canvas {
        // Invariant: `layers` is never empty (the base layer is only removed by `into_canvas`).
        let last = self.layers.len() - 1;
        &mut self.layers[last].canvas
    }

    fn visible(&self, b: IRect) -> IRect {
        let base = self
            .layers
            .last()
            .map(|l| l.canvas.bounds())
            .unwrap_or(self.clip_rect);
        b.intersect(&self.clip_rect).intersect(&base)
    }

    #[inline]
    fn clip_cov(&self, x: i32, y: i32) -> u8 {
        let mut c = 255u8;
        for rr in &self.clip_rrects {
            c = mul255(c, rr.coverage(x, y));
            if c == 0 {
                break;
            }
        }
        c
    }

    /// Visit every pixel of `bbox` (clipped), blending `f(x, y)`'s colour at its coverage.
    fn paint_with<F: FnMut(i32, i32) -> (Rgba, u8)>(&mut self, bbox: IRect, mut f: F) {
        let b = self.visible(bbox);
        if b.is_empty() {
            return;
        }
        let rr_count = self.clip_rrects.len();
        for y in b.y0..b.y1 {
            for x in b.x0..b.x1 {
                let (col, cov) = f(x, y);
                if cov == 0 || col.3 == 0 {
                    continue;
                }
                let cov = if rr_count > 0 {
                    mul255(cov, self.clip_cov(x, y))
                } else {
                    cov
                };
                if cov != 0 {
                    self.canvas().blend(x, y, col, cov);
                }
            }
        }
    }

    // ── layers ────────────────────────────────────────────────────────────────

    fn push_layer(&mut self, bounds: IRect, alpha: u8) {
        let b = self.visible(bounds);
        let b = if b.is_empty() {
            IRect::new(0, 0, 0, 0)
        } else {
            b
        };
        self.layers.push(Layer {
            canvas: Canvas::new(b.x0, b.y0, b.width(), b.height(), Rgba::TRANSPARENT),
            alpha,
        });
    }

    fn pop_layer(&mut self) {
        if self.layers.len() <= 1 {
            return;
        }
        let Some(layer) = self.layers.pop() else {
            return;
        };
        let b = layer.canvas.bounds();
        let dst = self.canvas();
        for y in b.y0..b.y1 {
            for x in b.x0..b.x1 {
                let p = layer.canvas.get_premul(x, y);
                if p[3] != 0 {
                    dst.blend_premul(x, y, p, layer.alpha);
                }
            }
        }
    }

    // ── public driver ─────────────────────────────────────────────────────────

    /// Device-space bounds of one op (generously padded for glyph overshoot).
    fn op_device_bounds(&self, op: &PaintOp) -> Option<IRect> {
        let (x0, y0, x1, y1) = op.bounds()?;
        let pad = match op {
            PaintOp::Run { px, .. } => (*px / 2 + 2).max(2),
            _ => 1,
        };
        Some(IRect::new(
            self.dx(x0 - pad).floor() as i32,
            self.dy(y0 - pad).floor() as i32,
            self.dx(x1 + pad).ceil() as i32 + 1,
            self.dy(y1 + pad).ceil() as i32 + 1,
        ))
    }

    /// Execute `ops` in order.
    pub fn paint_all(&mut self, ops: &[PaintOp]) {
        let mut i = 0;
        while i < ops.len() {
            match &ops[i] {
                PaintOp::PushOpacity { alpha } => {
                    // Group bounds: union of the enclosed ops.
                    let mut depth = 1;
                    let mut j = i + 1;
                    let mut bounds: Option<IRect> = None;
                    while j < ops.len() && depth > 0 {
                        match &ops[j] {
                            PaintOp::PushOpacity { .. } => depth += 1,
                            PaintOp::PopOpacity => depth -= 1,
                            other => {
                                if let Some(b) = self.op_device_bounds(other) {
                                    bounds = Some(bounds.map_or(b, |u| u.union(&b)));
                                }
                            }
                        }
                        j += 1;
                    }
                    self.push_layer(bounds.unwrap_or(IRect::new(0, 0, 0, 0)), *alpha);
                }
                PaintOp::PopOpacity => self.pop_layer(),
                op => self.paint_one(op),
            }
            i += 1;
        }
    }

    fn paint_one(&mut self, op: &PaintOp) {
        match op {
            PaintOp::FillRect {
                x,
                y,
                w,
                h,
                ink,
                radius,
            } => {
                let rr = self.rrect(*x, *y, *w, *h, *radius);
                let col = ink_rgba(ink);
                self.paint_with(rr.bounds(), |px, py| (col, rr.coverage(px, py)));
            }
            PaintOp::StrokeRect {
                x,
                y,
                w,
                h,
                ink,
                radius,
            } => {
                let outer = self.rrect(*x, *y, *w, *h, *radius);
                let sw = self.cfg.scale.max(1.0);
                let inner = outer.inset(sw, sw, sw, sw);
                let col = ink_rgba(ink);
                self.paint_with(outer.bounds(), |px, py| {
                    let c = outer
                        .coverage(px, py)
                        .saturating_sub(inner.coverage(px, py));
                    (col, c)
                });
            }
            PaintOp::Text {
                x,
                y,
                s,
                scale,
                ink,
            } => self.bitmap_text(*x, *y, s, *scale, ink_rgba(ink)),
            PaintOp::Run {
                x,
                baseline,
                s,
                px,
                face,
                ink,
                letter_spacing,
                ..
            } => self.run(*x, *baseline, s, *px, *face, ink_rgba(ink), *letter_spacing),
            PaintOp::Border {
                x,
                y,
                w,
                h,
                radius,
                widths,
                colors,
                styles,
            } => self.border(*x, *y, *w, *h, *radius, *widths, *colors, *styles),
            PaintOp::Gradient {
                x,
                y,
                w,
                h,
                radius,
                gradient,
            } => {
                let rr = self.rrect(*x, *y, *w, *h, *radius);
                let gp = GradientPaint::new(
                    gradient,
                    (rr.x0, rr.y0, rr.width(), rr.height()),
                    self.cfg.scale,
                );
                self.paint_with(rr.bounds(), |px, py| {
                    let c = rr.coverage(px, py);
                    if c == 0 {
                        (Rgba::TRANSPARENT, 0)
                    } else {
                        (gp.color_at(px, py), c)
                    }
                });
            }
            PaintOp::Image {
                x,
                y,
                w,
                h,
                radius,
                src,
                tile,
                repeat_x,
                repeat_y,
                alt,
            } => self.image(
                *x, *y, *w, *h, *radius, src, *tile, *repeat_x, *repeat_y, *alt,
            ),
            PaintOp::Shadow {
                x,
                y,
                w,
                h,
                radius,
                dx,
                dy,
                blur,
                spread,
                ink,
                inset,
            } => self.shadow(
                (*x, *y, *w, *h, *radius),
                (*dx, *dy, *blur, *spread),
                ink_rgba(ink),
                *inset,
            ),
            PaintOp::Polyline { pts, width, ink } => {
                let s = self.cfg.scale;
                let dev: Vec<(f32, f32)> = pts
                    .iter()
                    .map(|p| (p.0 * s - self.cfg.origin.0, p.1 * s - self.cfg.origin.1))
                    .collect();
                let wd = width * s;
                let pad = wd * 0.5 + 1.0;
                let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
                for p in &dev {
                    x0 = x0.min(p.0);
                    y0 = y0.min(p.1);
                    x1 = x1.max(p.0);
                    y1 = y1.max(p.1);
                }
                if x0 > x1 {
                    return;
                }
                let col = ink_rgba(ink);
                let bb = IRect::new(
                    (x0 - pad).floor() as i32,
                    (y0 - pad).floor() as i32,
                    (x1 + pad).ceil() as i32,
                    (y1 + pad).ceil() as i32,
                );
                self.paint_with(bb, |px, py| (col, polyline_coverage(&dev, wd, px, py)));
            }
            PaintOp::PushClip { x, y, w, h, radius } => {
                let rr = self.rrect(*x, *y, *w, *h, *radius);
                let prev = self.clip_rect;
                self.clip_stack.push((ClipState { rect: prev }, None));
                self.clip_rect = prev.intersect(&rr.bounds());
                if rr.r > 0.0 {
                    self.clip_rrects.push(rr);
                    if let Some(top) = self.clip_stack.last_mut() {
                        top.1 = Some(rr);
                    }
                }
            }
            PaintOp::PopClip => {
                if let Some((st, rr)) = self.clip_stack.pop() {
                    self.clip_rect = st.rect;
                    if rr.is_some() {
                        self.clip_rrects.pop();
                    }
                }
            }
            PaintOp::PushOpacity { .. } | PaintOp::PopOpacity => {}
        }
    }

    // ── primitives ────────────────────────────────────────────────────────────

    fn bitmap_text(&mut self, x: i64, y: i64, s: &str, scale: i64, col: Rgba) {
        let scale = scale.max(1);
        let mut cx = x;
        for ch in s.chars() {
            if let Some(rows) = super::bitmap_glyph(ch) {
                for (row, bits) in rows.iter().enumerate() {
                    for c in 0..5i64 {
                        if bits & (0x10 >> c) != 0 {
                            let rr =
                                self.rrect(cx + c * scale, y + row as i64 * scale, scale, scale, 0);
                            self.paint_with(rr.bounds(), |px, py| (col, rr.coverage(px, py)));
                        }
                    }
                }
            }
            cx += 6 * scale;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn run(&mut self, x: i64, baseline: i64, s: &str, px: i64, face: u8, col: Rgba, ls: i64) {
        let Some(book) = self.cfg.fonts else { return };
        let Some(f) = book.face(face) else { return };
        let scale = self.cfg.scale;
        let dev_px = px as f32 * scale;
        let base = (self.dy(baseline)).round() as i32;
        let mut pen = self.dx(x);
        let upem = f.font.units_per_em() as f32;
        let mut prev: Option<u16> = None;
        for ch in FontBook::glyph_chars(s) {
            let gid = f.font.glyph_index(ch);
            if let Some(p) = prev {
                // Kerning moves this glyph relative to the previous one (same as `advance`).
                pen += f.font.pair_adjust_units(p, gid) as f32 * dev_px / upem;
            }
            prev = Some(gid);
            let adv = f.font.advance_units(gid) as f32 * dev_px / upem + ls as f32 * scale;
            let (ix, phase) = match self.cfg.positioning {
                TextPositioning::WholePixel => ((pen + 0.5).floor() as i32, 0u8),
                TextPositioning::Quarter => {
                    let fl = pen.floor();
                    (fl as i32, (((pen - fl) * 4.0) as u8).min(3))
                }
            };
            let key = (face, gid, dev_px.to_bits(), phase);
            let mask = self
                .glyphs
                .entry(key)
                .or_insert_with(|| {
                    f.font
                        .raster_glyph(gid, dev_px, phase as f32 / 4.0)
                        .map(Rc::new)
                })
                .clone();
            if let Some(m) = mask {
                let (gx, gy) = (ix + m.left, base + m.top);
                let bb = IRect::new(gx, gy, gx + m.w as i32, gy + m.h as i32);
                self.paint_with(bb, |px_, py_| {
                    let lx = (px_ - gx) as usize;
                    let ly = (py_ - gy) as usize;
                    let a = m.alpha.get(ly * m.w as usize + lx).copied().unwrap_or(0);
                    (col, a)
                });
            }
            pen += adv;
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn border(
        &mut self,
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
        widths: [i64; 4],
        colors: [Ink; 4],
        styles: [BorderStyle; 4],
    ) {
        let s = self.cfg.scale;
        let outer = self.rrect(x, y, w, h, radius);
        let (wt, wr, wb, wl) = (
            widths[0] as f32 * s,
            widths[1] as f32 * s,
            widths[2] as f32 * s,
            widths[3] as f32 * s,
        );
        let inner = outer.inset(wl, wt, wr, wb);
        let cols: [Rgba; 4] = [
            ink_rgba(&colors[0]),
            ink_rgba(&colors[1]),
            ink_rgba(&colors[2]),
            ink_rgba(&colors[3]),
        ];
        let (x0, y0, x1, y1) = (outer.x0, outer.y0, outer.x1, outer.y1);
        let uniform =
            cols.iter().all(|c| *c == cols[0]) && styles.iter().all(|st| *st == BorderStyle::Solid);
        self.paint_with(outer.bounds(), |px, py| {
            let ring = outer
                .coverage(px, py)
                .saturating_sub(inner.coverage(px, py));
            if ring == 0 {
                return (Rgba::TRANSPARENT, 0);
            }
            if uniform {
                return (cols[0], ring);
            }
            let (fx, fy) = (px as f32 + 0.5, py as f32 + 0.5);
            let ratio = |d: f32, wd: f32| if wd > 0.0 { d / wd } else { f32::MAX };
            let r = [
                ratio(fy - y0, wt),
                ratio(x1 - fx, wr),
                ratio(y1 - fy, wb),
                ratio(fx - x0, wl),
            ];
            let mut side = 0;
            for k in 1..4 {
                if r[k] < r[side] {
                    side = k;
                }
            }
            let along = if side == 0 || side == 2 {
                fx - x0
            } else {
                fy - y0
            };
            let wd = [wt, wr, wb, wl][side].max(1.0);
            let on = match styles[side] {
                BorderStyle::None => false,
                BorderStyle::Solid => true,
                BorderStyle::Dashed => {
                    let period = wd * 4.0;
                    (along - period * (along / period).floor()) < wd * 2.5
                }
                BorderStyle::Dotted => {
                    let period = wd * 2.0;
                    (along - period * (along / period).floor()) < wd
                }
            };
            if on {
                (cols[side], ring)
            } else {
                (Rgba::TRANSPARENT, 0)
            }
        });
    }

    #[allow(clippy::too_many_arguments)]
    fn image(
        &mut self,
        x: i64,
        y: i64,
        w: i64,
        h: i64,
        radius: i64,
        src: &str,
        tile: (i64, i64, i64, i64),
        rep_x: bool,
        rep_y: bool,
        alt: bool,
    ) {
        let area = self.rrect(x, y, w, h, radius);
        let s = self.cfg.scale;
        let (tx, ty) = (self.dx(tile.0), self.dy(tile.1));
        let (tw, th) = ((tile.2 as f32 * s).max(1.0), (tile.3 as f32 * s).max(1.0));
        let bmp = self.cfg.images.and_then(|store| {
            store.raster_at(src, tw.round().max(1.0) as u32, th.round().max(1.0) as u32)
        });
        let Some(bmp) = bmp else {
            if alt {
                // Deterministic "broken image" placeholder: light fill, grey outline.
                let sw = s.max(1.0);
                let inner = area.inset(sw, sw, sw, sw);
                self.paint_with(area.bounds(), |px, py| {
                    let o = area.coverage(px, py);
                    let i = inner.coverage(px, py);
                    if i > 0 {
                        (Rgba(240, 240, 240, 255), mul255(o, i))
                    } else {
                        (Rgba(192, 192, 192, 255), o)
                    }
                });
            }
            return;
        };
        let (iw, ih) = (bmp.w as f32, bmp.h as f32);
        let (su, sv) = (iw / tw, ih / th);
        self.paint_with(area.bounds(), |px, py| {
            let c = area.coverage(px, py);
            if c == 0 {
                return (Rgba::TRANSPARENT, 0);
            }
            let mut lx = px as f32 + 0.5 - tx;
            let mut ly = py as f32 + 0.5 - ty;
            if rep_x {
                lx -= tw * (lx / tw).floor();
            } else if lx < 0.0 || lx >= tw {
                return (Rgba::TRANSPARENT, 0);
            }
            if rep_y {
                ly -= th * (ly / th).floor();
            } else if ly < 0.0 || ly >= th {
                return (Rgba::TRANSPARENT, 0);
            }
            (sample(&bmp, lx * su, ly * sv, su, sv), c)
        });
    }

    fn shadow(
        &mut self,
        (x, y, w, h, radius): (i64, i64, i64, i64, i64),
        (dx, dy, blur, spread): (i64, i64, i64, i64),
        col: Rgba,
        inset: bool,
    ) {
        let s = self.cfg.scale;
        let base = self.rrect(x, y, w, h, radius);
        let sigma = blur as f32 * s * 0.5;
        let ext = (sigma * 3.0).ceil() as i32 + 2;
        if !inset {
            let shape = base
                .shifted(dx as f32 * s, dy as f32 * s)
                .grow(spread as f32 * s);
            let region = {
                let b = shape.bounds();
                IRect::new(b.x0 - ext, b.y0 - ext, b.x1 + ext, b.y1 + ext)
            };
            let vis = self.visible(region);
            if vis.is_empty() || shape.width() <= 0.0 || shape.height() <= 0.0 {
                return;
            }
            // Blur on the visible window padded by the kernel reach so edges are right.
            let win = IRect::new(vis.x0 - ext, vis.y0 - ext, vis.x1 + ext, vis.y1 + ext)
                .intersect(&region);
            let (mw, mh) = (win.width() as usize, win.height() as usize);
            let mut mask = vec![0u8; mw * mh];
            for yy in 0..mh {
                for xx in 0..mw {
                    mask[yy * mw + xx] = shape.coverage(win.x0 + xx as i32, win.y0 + yy as i32);
                }
            }
            blur_mask(&mut mask, mw, mh, sigma);
            self.paint_with(vis, |px, py| {
                let m = mask[(py - win.y0) as usize * mw + (px - win.x0) as usize];
                // The shadow is only visible outside the element's own border box.
                let outside = 255 - base.coverage(px, py);
                (col, mul255(m, outside))
            });
        } else {
            let hole = base
                .shifted(dx as f32 * s, dy as f32 * s)
                .grow(-(spread as f32 * s));
            let region = base.bounds();
            let vis = self.visible(region);
            if vis.is_empty() {
                return;
            }
            let win = IRect::new(vis.x0 - ext, vis.y0 - ext, vis.x1 + ext, vis.y1 + ext);
            let (mw, mh) = (win.width() as usize, win.height() as usize);
            let mut mask = vec![0u8; mw * mh];
            for yy in 0..mh {
                for xx in 0..mw {
                    mask[yy * mw + xx] =
                        255 - hole.coverage(win.x0 + xx as i32, win.y0 + yy as i32);
                }
            }
            blur_mask(&mut mask, mw, mh, sigma);
            self.paint_with(vis, |px, py| {
                let m = mask[(py - win.y0) as usize * mw + (px - win.x0) as usize];
                (col, mul255(m, base.coverage(px, py)))
            });
        }
    }
}

/// Re-export for tests: the exact rounded product of two 8-bit values.
pub fn mul_u8(a: u8, b: u8) -> u8 {
    div255(a as u32 * b as u32) as u8
}

#[allow(dead_code)]
fn _unused(_: u8) -> u8 {
    cov_u8(0.0)
}
