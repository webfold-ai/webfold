//! What one viewer sees of the screen: a region of it (crop), shrunk (scale), turned (rotation).
//!
//! A viewer on a phone does not want 1920x1080 pixels it will shrink to 390 wide anyway. A
//! [`ViewSpec`] says which part of the screen the viewer wants and how big; the server builds
//! exactly that framebuffer for that viewer, and nobody else is affected. [`ViewTransform`] is the
//! arithmetic, and it is the single source of truth for both directions:
//!
//! * pixels: source rectangle to viewer rectangle, and the box-filtered pixels of a viewer
//!   rectangle ([`ViewTransform::render`]);
//! * input: a viewer coordinate back to the source pixel it stands for
//!   ([`ViewTransform::to_source`]), which is where a click from a cropped, shrunk or rotated
//!   viewer lands on the real screen.
//!
//! The geometry, in order: the crop is cut out of the screen (`cw` x `ch` pixels at `cx, cy`);
//! it is shrunk to `sw` x `sh` pixels by a box filter whose cells partition the crop exactly
//! (cell `u` covers source columns `floor(u*cw/sw) .. floor((u+1)*cw/sw)`); then it is rotated
//! clockwise by 0, 90, 180 or 270 degrees. Only shrinking is offered: growing a region is the
//! viewer's job (noVNC's `scaleViewport`), and a server that enlarged pixels would only send more
//! bytes.
//!
//! Everything is integer arithmetic on `u32`/`u64`, so there is no rounding that differs between
//! the two directions and no value that can leave the screen.

use crate::types::Rect;

/// Smallest and largest shrink factor, in percent of the cropped region.
pub const SCALE_RANGE: std::ops::RangeInclusive<u16> = 10..=100;

/// Smallest box a `fit` may name, per side.
pub const MIN_FIT: u16 = 16;

/// Why a view is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewError(pub &'static str);

impl std::fmt::Display for ViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for ViewError {}

/// Clockwise rotation of what the viewer sees.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Rotation {
    /// As the screen is.
    #[default]
    R0,
    /// A quarter turn clockwise.
    R90,
    /// Upside down.
    R180,
    /// A quarter turn counter-clockwise.
    R270,
}

impl Rotation {
    /// From degrees (0, 90, 180, 270).
    pub fn from_degrees(d: u32) -> Option<Rotation> {
        match d {
            0 => Some(Rotation::R0),
            90 => Some(Rotation::R90),
            180 => Some(Rotation::R180),
            270 => Some(Rotation::R270),
            _ => None,
        }
    }

    /// Degrees.
    pub fn degrees(self) -> u32 {
        match self {
            Rotation::R0 => 0,
            Rotation::R90 => 90,
            Rotation::R180 => 180,
            Rotation::R270 => 270,
        }
    }

    /// True when width and height swap.
    pub fn swaps(self) -> bool {
        matches!(self, Rotation::R90 | Rotation::R270)
    }
}

/// What a viewer asked to see.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewSpec {
    /// The part of the screen to show, in screen pixels; `None`: all of it. A crop that sticks
    /// out of the screen is cut back to it; one that does not overlap the screen is an error.
    pub crop: Option<Rect>,
    /// Shrink the (cropped) region to this many percent of its size (10..=100).
    pub scale_percent: u16,
    /// Turn the result.
    pub rotation: Rotation,
    /// Shrink further, if needed, so that the result (after rotation) fits in this box, keeping
    /// the aspect ratio. Never enlarges.
    pub fit: Option<(u16, u16)>,
}

impl ViewSpec {
    /// The whole screen, unchanged.
    pub const IDENTITY: ViewSpec = ViewSpec {
        crop: None,
        scale_percent: 100,
        rotation: Rotation::R0,
        fit: None,
    };

    /// True when this view is the screen itself.
    pub fn is_identity(&self) -> bool {
        *self == Self::IDENTITY
    }

    /// Checks the parts that do not depend on the screen.
    pub fn validate(&self) -> Result<(), ViewError> {
        if !SCALE_RANGE.contains(&self.scale_percent) {
            return Err(ViewError("scale_percent must be 10..=100"));
        }
        if let Some(c) = self.crop {
            if c.is_empty() {
                return Err(ViewError("crop has no area"));
            }
            if c.right() > u32::from(u16::MAX) || c.bottom() > u32::from(u16::MAX) {
                return Err(ViewError("crop is outside the 16-bit coordinate range"));
            }
        }
        if let Some((w, h)) = self.fit {
            if w < MIN_FIT || h < MIN_FIT {
                return Err(ViewError("fit box is smaller than 16x16"));
            }
        }
        Ok(())
    }
}

impl Default for ViewSpec {
    fn default() -> Self {
        Self::IDENTITY
    }
}

/// A [`ViewSpec`] resolved against a screen size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewTransform {
    /// The screen the view was resolved against.
    pub screen: (u16, u16),
    /// The crop, cut back to the screen.
    pub crop: Rect,
    /// Size of the cropped region after shrinking, before rotation.
    pub scaled: (u16, u16),
    /// Rotation.
    pub rotation: Rotation,
    /// Size the viewer sees: `scaled`, swapped for a quarter turn.
    pub out: (u16, u16),
}

/// `floor(u * n / d)` for `d > 0`, in 64 bits.
fn mul_div(u: u32, n: u32, d: u32) -> u32 {
    u32::try_from(u64::from(u) * u64::from(n) / u64::from(d.max(1))).unwrap_or(u32::MAX)
}

/// First source offset of cell `u` when `n` source pixels are cut into `cells` cells.
fn cell_start(u: u32, n: u32, cells: u32) -> u32 {
    mul_div(u, n, cells)
}

/// The cell that source offset `p` falls into (the largest `u` with `cell_start(u) <= p`).
fn cell_of(p: u32, n: u32, cells: u32) -> u32 {
    let num = (u64::from(p) + 1) * u64::from(cells);
    let u = num.saturating_sub(1) / u64::from(n.max(1));
    u32::try_from(u)
        .unwrap_or(u32::MAX)
        .min(cells.saturating_sub(1))
}

impl ViewTransform {
    /// Resolves `spec` against a `screen_w` x `screen_h` screen.
    pub fn new(spec: &ViewSpec, screen_w: u16, screen_h: u16) -> Result<ViewTransform, ViewError> {
        spec.validate()?;
        if screen_w == 0 || screen_h == 0 {
            return Err(ViewError("the screen has no area"));
        }
        let full = Rect::full(screen_w, screen_h);
        let crop = match spec.crop {
            Some(c) => c.intersect(&full),
            None => full,
        };
        if crop.is_empty() {
            return Err(ViewError("crop does not overlap the screen"));
        }
        let shrink = |n: u16, pct: u32| -> u16 {
            u16::try_from(mul_div(u32::from(n), pct, 100).max(1)).unwrap_or(u16::MAX)
        };
        let mut sw = shrink(crop.w, u32::from(spec.scale_percent));
        let mut sh = shrink(crop.h, u32::from(spec.scale_percent));
        if let Some((fw, fh)) = spec.fit {
            let (rw, rh) = if spec.rotation.swaps() {
                (sh, sw)
            } else {
                (sw, sh)
            };
            if rw > fw || rh > fh {
                // factor = min(fw/rw, fh/rh), applied to both sides of the unrotated size
                let (num, den) = if u64::from(fw) * u64::from(rh) <= u64::from(fh) * u64::from(rw) {
                    (u32::from(fw), u32::from(rw))
                } else {
                    (u32::from(fh), u32::from(rh))
                };
                let cut = |n: u16| -> u16 {
                    u16::try_from(mul_div(u32::from(n), num, den).max(1)).unwrap_or(u16::MAX)
                };
                sw = cut(sw);
                sh = cut(sh);
            }
        }
        // Shrinking never enlarges, whatever the arithmetic above did.
        sw = sw.min(crop.w);
        sh = sh.min(crop.h);
        let out = if spec.rotation.swaps() {
            (sh, sw)
        } else {
            (sw, sh)
        };
        Ok(ViewTransform {
            screen: (screen_w, screen_h),
            crop,
            scaled: (sw, sh),
            rotation: spec.rotation,
            out,
        })
    }

    /// True when the viewer's pixels are the screen's pixels (no crop, shrink or turn).
    pub fn is_identity(&self) -> bool {
        self.crop == Rect::full(self.screen.0, self.screen.1)
            && self.scaled == (self.crop.w, self.crop.h)
            && self.rotation == Rotation::R0
    }

    /// True when shrinking is a copy (one source pixel per viewer pixel).
    fn one_to_one(&self) -> bool {
        self.scaled == (self.crop.w, self.crop.h)
    }

    /// Scaled-space (before rotation) coordinates of a viewer pixel.
    fn unrotate(&self, x: u32, y: u32) -> (u32, u32) {
        let (sw, sh) = (u32::from(self.scaled.0), u32::from(self.scaled.1));
        match self.rotation {
            Rotation::R0 => (x, y),
            Rotation::R90 => (y, sh - 1 - x),
            Rotation::R180 => (sw - 1 - x, sh - 1 - y),
            Rotation::R270 => (sw - 1 - y, x),
        }
    }

    /// Viewer coordinates of a scaled-space pixel.
    fn rotate(&self, u: u32, v: u32) -> (u32, u32) {
        let (sw, sh) = (u32::from(self.scaled.0), u32::from(self.scaled.1));
        match self.rotation {
            Rotation::R0 => (u, v),
            Rotation::R90 => (sh - 1 - v, u),
            Rotation::R180 => (sw - 1 - u, sh - 1 - v),
            Rotation::R270 => (v, sw - 1 - u),
        }
    }

    /// The source pixel a viewer pixel stands for: the middle of the cell it shows. The viewer
    /// coordinate is clamped to the viewer's framebuffer first, and the answer is always inside
    /// the crop and so inside the screen. At scale 100 and no rotation it is the identity map
    /// shifted by the crop origin.
    pub fn to_source(&self, x: u16, y: u16) -> (u16, u16) {
        let x = u32::from(x).min(u32::from(self.out.0) - 1);
        let y = u32::from(y).min(u32::from(self.out.1) - 1);
        let (u, v) = self.unrotate(x, y);
        let (cw, ch) = (u32::from(self.crop.w), u32::from(self.crop.h));
        let (sw, sh) = (u32::from(self.scaled.0), u32::from(self.scaled.1));
        let mid = |u: u32, n: u32, cells: u32| -> u32 {
            let a = cell_start(u, n, cells);
            let b = cell_start(u + 1, n, cells);
            a + (b - a) / 2
        };
        let sx = u32::from(self.crop.x) + mid(u, cw, sw);
        let sy = u32::from(self.crop.y) + mid(v, ch, sh);
        (
            u16::try_from(sx).unwrap_or(u16::MAX).min(self.screen.0 - 1),
            u16::try_from(sy).unwrap_or(u16::MAX).min(self.screen.1 - 1),
        )
    }

    /// The viewer pixel that shows source pixel `(sx, sy)`, or `None` when it is outside the crop.
    pub fn from_source(&self, sx: u16, sy: u16) -> Option<(u16, u16)> {
        let px = u32::from(sx).checked_sub(u32::from(self.crop.x))?;
        let py = u32::from(sy).checked_sub(u32::from(self.crop.y))?;
        if px >= u32::from(self.crop.w) || py >= u32::from(self.crop.h) {
            return None;
        }
        let u = cell_of(px, u32::from(self.crop.w), u32::from(self.scaled.0));
        let v = cell_of(py, u32::from(self.crop.h), u32::from(self.scaled.1));
        let (x, y) = self.rotate(u, v);
        Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
    }

    /// The smallest viewer rectangle that covers every viewer pixel whose cell touches the
    /// source rectangle `r`; empty when `r` misses the crop.
    pub fn out_rect_for(&self, r: &Rect) -> Rect {
        let hit = r.intersect(&self.crop);
        if hit.is_empty() {
            return Rect::default();
        }
        let (cw, ch) = (u32::from(self.crop.w), u32::from(self.crop.h));
        let (sw, sh) = (u32::from(self.scaled.0), u32::from(self.scaled.1));
        let x0 = u32::from(hit.x - self.crop.x);
        let y0 = u32::from(hit.y - self.crop.y);
        let x1 = x0 + u32::from(hit.w) - 1;
        let y1 = y0 + u32::from(hit.h) - 1;
        let (u0, u1) = (cell_of(x0, cw, sw), cell_of(x1, cw, sw));
        let (v0, v1) = (cell_of(y0, ch, sh), cell_of(y1, ch, sh));
        let (ax, ay) = self.rotate(u0, v0);
        let (bx, by) = self.rotate(u1, v1);
        let (lx, hx) = (ax.min(bx), ax.max(bx));
        let (ly, hy) = (ay.min(by), ay.max(by));
        Rect {
            x: u16::try_from(lx).unwrap_or(u16::MAX),
            y: u16::try_from(ly).unwrap_or(u16::MAX),
            w: u16::try_from(hx - lx + 1).unwrap_or(u16::MAX),
            h: u16::try_from(hy - ly + 1).unwrap_or(u16::MAX),
        }
        .intersect(&Rect::full(self.out.0, self.out.1))
    }

    /// The source rectangle a viewer rectangle is made from: the crop-relative union of the
    /// cells it shows, in screen coordinates.
    pub fn source_rect_for(&self, out: &Rect) -> Rect {
        let out = out.intersect(&Rect::full(self.out.0, self.out.1));
        if out.is_empty() {
            return Rect::default();
        }
        let (ax, ay) = self.unrotate(u32::from(out.x), u32::from(out.y));
        let (bx, by) = self.unrotate(out.right() - 1, out.bottom() - 1);
        let (u0, u1) = (ax.min(bx), ax.max(bx));
        let (v0, v1) = (ay.min(by), ay.max(by));
        let (cw, ch) = (u32::from(self.crop.w), u32::from(self.crop.h));
        let (sw, sh) = (u32::from(self.scaled.0), u32::from(self.scaled.1));
        let x0 = cell_start(u0, cw, sw);
        let x1 = cell_start(u1 + 1, cw, sw);
        let y0 = cell_start(v0, ch, sh);
        let y1 = cell_start(v1 + 1, ch, sh);
        Rect {
            x: u16::try_from(u32::from(self.crop.x) + x0).unwrap_or(u16::MAX),
            y: u16::try_from(u32::from(self.crop.y) + y0).unwrap_or(u16::MAX),
            w: u16::try_from(x1 - x0).unwrap_or(u16::MAX),
            h: u16::try_from(y1 - y0).unwrap_or(u16::MAX),
        }
    }

    /// Appends the viewer pixels of `out` (rows of `B, G, R, X`, `out.w * out.h * 4` bytes) to
    /// `dst`. `src` holds the source pixels of the rectangle `src_rect` (rows of `src_rect.w`
    /// pixels, as captured); `src_rect` must contain [`ViewTransform::source_rect_for`]`(out)`,
    /// and a pixel outside it renders as black. Each viewer pixel is the mean of the source
    /// pixels in its cell, per channel, rounded down.
    pub fn render(&self, src: &[u8], src_rect: &Rect, out: &Rect, dst: &mut Vec<u8>) {
        let out = out.intersect(&Rect::full(self.out.0, self.out.1));
        let stride = usize::from(src_rect.w) * 4;
        let (cw, ch) = (u32::from(self.crop.w), u32::from(self.crop.h));
        let (sw, sh) = (u32::from(self.scaled.0), u32::from(self.scaled.1));
        // Offset of crop-relative (0, 0) inside `src`, in pixels (may be negative).
        let ox = i64::from(self.crop.x) - i64::from(src_rect.x);
        let oy = i64::from(self.crop.y) - i64::from(src_rect.y);
        let at = |x: i64, y: i64| -> Option<usize> {
            let (px, py) = (x + ox, y + oy);
            if px < 0 || py < 0 || px >= i64::from(src_rect.w) || py >= i64::from(src_rect.h) {
                return None;
            }
            Some(py as usize * stride + px as usize * 4)
        };
        if self.rotation == Rotation::R0 && self.one_to_one() {
            // A plain copy of rows.
            for row in 0..i64::from(out.h) {
                let n = usize::from(out.w) * 4;
                match at(i64::from(out.x), i64::from(out.y) + row).and_then(|o| src.get(o..o + n)) {
                    Some(s) => dst.extend_from_slice(s),
                    None => dst.resize(dst.len() + n, 0),
                }
            }
            return;
        }
        // Column bounds are the same for every pixel of the same u.
        let mut xs: Vec<(u32, u32)> = Vec::with_capacity(sw as usize);
        for u in 0..sw {
            xs.push((cell_start(u, cw, sw), cell_start(u + 1, cw, sw)));
        }
        for oy in 0..u32::from(out.h) {
            for ox_ in 0..u32::from(out.w) {
                let (u, v) = self.unrotate(u32::from(out.x) + ox_, u32::from(out.y) + oy);
                let (x0, x1) = xs.get(u as usize).copied().unwrap_or((0, 1));
                let (y0, y1) = (cell_start(v, ch, sh), cell_start(v + 1, ch, sh));
                let (mut b, mut g, mut r) = (0u32, 0u32, 0u32);
                let width = (x1 - x0).max(1) as usize;
                let n = width as u32 * (y1 - y0).max(1);
                for yy in y0..y1.max(y0 + 1) {
                    if let Some(px) =
                        at(i64::from(x0), i64::from(yy)).and_then(|o| src.get(o..o + width * 4))
                    {
                        for p in px.chunks_exact(4) {
                            b += u32::from(p[0]);
                            g += u32::from(p[1]);
                            r += u32::from(p[2]);
                        }
                    }
                }
                dst.extend_from_slice(&[(b / n) as u8, (g / n) as u8, (r / n) as u8, 0]);
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: u64) -> u64 {
            self.next() % n.max(1)
        }
        fn range(&mut self, lo: u64, hi: u64) -> u64 {
            lo + self.below(hi - lo + 1)
        }
    }

    fn random_view(rng: &mut Rng) -> (ViewSpec, u16, u16) {
        let sw = rng.range(1, 600) as u16;
        let sh = rng.range(1, 600) as u16;
        let crop = if rng.below(3) == 0 {
            None
        } else {
            // Often sticks out of the screen on purpose.
            Some(Rect {
                x: rng.below(u64::from(sw) + 50) as u16,
                y: rng.below(u64::from(sh) + 50) as u16,
                w: rng.range(1, u64::from(sw) + 100) as u16,
                h: rng.range(1, u64::from(sh) + 100) as u16,
            })
        };
        let spec = ViewSpec {
            crop,
            scale_percent: rng.range(10, 100) as u16,
            rotation: [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270]
                [rng.below(4) as usize],
            fit: (rng.below(3) == 0)
                .then(|| (rng.range(16, 500) as u16, rng.range(16, 500) as u16)),
        };
        (spec, sw, sh)
    }

    fn transform(rng: &mut Rng) -> Option<ViewTransform> {
        let (spec, w, h) = random_view(rng);
        ViewTransform::new(&spec, w, h).ok()
    }

    #[test]
    fn identity_view_is_the_identity_map() {
        let t = ViewTransform::new(&ViewSpec::IDENTITY, 640, 480).unwrap();
        assert!(t.is_identity());
        assert_eq!(t.out, (640, 480));
        for (x, y) in [(0u16, 0u16), (639, 479), (10, 20), (320, 240)] {
            assert_eq!(t.to_source(x, y), (x, y));
            assert_eq!(t.from_source(x, y), Some((x, y)));
        }
        assert_eq!(
            t.out_rect_for(&Rect {
                x: 5,
                y: 6,
                w: 7,
                h: 8
            }),
            Rect {
                x: 5,
                y: 6,
                w: 7,
                h: 8
            }
        );
    }

    #[test]
    fn invalid_views_are_refused() {
        let bad = [
            ViewSpec {
                scale_percent: 0,
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                scale_percent: 9,
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                scale_percent: 101,
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                scale_percent: u16::MAX,
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                crop: Some(Rect {
                    x: 0,
                    y: 0,
                    w: 0,
                    h: 10,
                }),
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                crop: Some(Rect {
                    x: 0,
                    y: 0,
                    w: 10,
                    h: 0,
                }),
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                fit: Some((15, 100)),
                ..ViewSpec::IDENTITY
            },
            ViewSpec {
                fit: Some((100, 0)),
                ..ViewSpec::IDENTITY
            },
        ];
        for s in bad {
            assert!(ViewTransform::new(&s, 100, 100).is_err(), "{s:?}");
        }
        // A crop entirely off the screen, and a screen without area.
        let off = ViewSpec {
            crop: Some(Rect {
                x: 500,
                y: 0,
                w: 10,
                h: 10,
            }),
            ..ViewSpec::IDENTITY
        };
        assert!(ViewTransform::new(&off, 100, 100).is_err());
        assert!(ViewTransform::new(&ViewSpec::IDENTITY, 0, 100).is_err());
        // A crop that merely sticks out is cut back.
        let part = ViewSpec {
            crop: Some(Rect {
                x: 90,
                y: 90,
                w: 50,
                h: 50,
            }),
            ..ViewSpec::IDENTITY
        };
        let t = ViewTransform::new(&part, 100, 100).unwrap();
        assert_eq!(
            t.crop,
            Rect {
                x: 90,
                y: 90,
                w: 10,
                h: 10
            }
        );
        // The largest crop the wire can express does not overflow anything.
        let huge = ViewSpec {
            crop: Some(Rect {
                x: 0,
                y: 0,
                w: u16::MAX,
                h: u16::MAX,
            }),
            ..ViewSpec::IDENTITY
        };
        assert!(ViewTransform::new(&huge, 1280, 800).is_ok());
    }

    #[test]
    fn named_sizes_come_out_as_documented() {
        // A 1920x1080 screen for a phone in portrait: fit 390x844 keeps the aspect.
        let spec = ViewSpec {
            fit: Some((390, 844)),
            ..ViewSpec::IDENTITY
        };
        let t = ViewTransform::new(&spec, 1920, 1080).unwrap();
        assert_eq!(t.out, (390, 219));
        // Turned a quarter, the same screen is portrait and fills a portrait phone's width.
        let spec = ViewSpec {
            fit: Some((390, 844)),
            rotation: Rotation::R90,
            ..ViewSpec::IDENTITY
        };
        let t = ViewTransform::new(&spec, 1920, 1080).unwrap();
        assert_eq!(t.out, (390, 693));
        // 50 percent of a 1280x800 screen.
        let spec = ViewSpec {
            scale_percent: 50,
            ..ViewSpec::IDENTITY
        };
        assert_eq!(
            ViewTransform::new(&spec, 1280, 800).unwrap().out,
            (640, 400)
        );
        // fit never enlarges.
        let spec = ViewSpec {
            fit: Some((4000, 4000)),
            ..ViewSpec::IDENTITY
        };
        assert_eq!(ViewTransform::new(&spec, 640, 480).unwrap().out, (640, 480));
        // A 1x1 result is the floor.
        let spec = ViewSpec {
            scale_percent: 10,
            crop: Some(Rect {
                x: 0,
                y: 0,
                w: 3,
                h: 3,
            }),
            ..ViewSpec::IDENTITY
        };
        assert_eq!(ViewTransform::new(&spec, 100, 100).unwrap().out, (1, 1));
    }

    #[test]
    fn viewer_coordinates_always_land_inside_the_screen_and_the_crop() {
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
        let mut views = 0;
        for _ in 0..4_000 {
            let Some(t) = transform(&mut rng) else {
                continue;
            };
            views += 1;
            for _ in 0..40 {
                // Including coordinates far outside the viewer's framebuffer.
                let x = if rng.below(4) == 0 {
                    rng.below(70_000) as u16
                } else {
                    rng.below(u64::from(t.out.0)) as u16
                };
                let y = if rng.below(4) == 0 {
                    rng.below(70_000) as u16
                } else {
                    rng.below(u64::from(t.out.1)) as u16
                };
                let (sx, sy) = t.to_source(x, y);
                assert!(
                    sx < t.screen.0 && sy < t.screen.1,
                    "{t:?} {x},{y} -> {sx},{sy}"
                );
                assert!(
                    t.crop
                        .intersect(&Rect {
                            x: sx,
                            y: sy,
                            w: 1,
                            h: 1
                        })
                        .area()
                        == 1,
                    "{t:?} {x},{y} -> {sx},{sy} is outside the crop"
                );
            }
            for (x, y) in [
                (0u16, 0u16),
                (u16::MAX, u16::MAX),
                (u16::MAX, 0),
                (0, u16::MAX),
            ] {
                let (sx, sy) = t.to_source(x, y);
                assert!(sx < t.screen.0 && sy < t.screen.1);
            }
        }
        assert!(views > 2_000, "only {views} valid random views");
    }

    #[test]
    fn a_click_lands_on_the_cell_it_was_made_on() {
        let mut rng = Rng(0x1234_5678_9abc_def1);
        let mut checked = 0u64;
        for _ in 0..3_000 {
            let Some(t) = transform(&mut rng) else {
                continue;
            };
            for _ in 0..30 {
                let x = rng.below(u64::from(t.out.0)) as u16;
                let y = rng.below(u64::from(t.out.1)) as u16;
                let (sx, sy) = t.to_source(x, y);
                // The source pixel it picks is displayed by exactly the viewer pixel clicked.
                assert_eq!(
                    t.from_source(sx, sy),
                    Some((x, y)),
                    "{t:?}: viewer {x},{y} -> source {sx},{sy}"
                );
                // And at 1:1 the pixel is exactly the intended one.
                if t.scaled == (t.crop.w, t.crop.h) {
                    let (u, v) = t.unrotate(u32::from(x), u32::from(y));
                    assert_eq!(
                        (u32::from(sx), u32::from(sy)),
                        (u32::from(t.crop.x) + u, u32::from(t.crop.y) + v)
                    );
                }
                checked += 1;
            }
        }
        assert!(checked > 30_000);
    }

    #[test]
    fn a_source_pixel_maps_to_a_viewer_pixel_within_one_cell() {
        let mut rng = Rng(0x0bad_cafe_dead_beef);
        for _ in 0..3_000 {
            let Some(t) = transform(&mut rng) else {
                continue;
            };
            for _ in 0..30 {
                let sx = t.crop.x + rng.below(u64::from(t.crop.w)) as u16;
                let sy = t.crop.y + rng.below(u64::from(t.crop.h)) as u16;
                let (x, y) = t.from_source(sx, sy).unwrap();
                assert!(x < t.out.0 && y < t.out.1, "{t:?}");
                // Clicking where the pixel is shown comes back within one cell of where it was:
                // the cell is ceil(crop / scaled) pixels on a side, and at 1:1 that is one pixel.
                let (bx, by) = t.to_source(x, y);
                let (cellx, celly) = (
                    u32::from(t.crop.w).div_ceil(u32::from(t.scaled.0)),
                    u32::from(t.crop.h).div_ceil(u32::from(t.scaled.1)),
                );
                assert!(
                    u32::from(bx.abs_diff(sx)) < cellx && u32::from(by.abs_diff(sy)) < celly,
                    "{t:?}: {sx},{sy} shown at {x},{y} comes back as {bx},{by}"
                );
            }
            // Outside the crop is not shown.
            if t.crop.x > 0 {
                assert_eq!(t.from_source(t.crop.x - 1, t.crop.y), None);
            }
            assert_eq!(t.from_source(t.crop.x + t.crop.w, t.crop.y), None);
        }
    }

    #[test]
    fn rotation_is_a_bijection_on_the_cells() {
        for rot in [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270] {
            let spec = ViewSpec {
                rotation: rot,
                crop: Some(Rect {
                    x: 3,
                    y: 4,
                    w: 17,
                    h: 9,
                }),
                ..ViewSpec::IDENTITY
            };
            let t = ViewTransform::new(&spec, 64, 48).unwrap();
            let mut seen = std::collections::HashSet::new();
            for y in 0..t.out.1 {
                for x in 0..t.out.0 {
                    assert!(seen.insert(t.unrotate(u32::from(x), u32::from(y))));
                }
            }
            assert_eq!(seen.len(), 17 * 9);
            for (u, v) in &seen {
                let (x, y) = t.rotate(*u, *v);
                assert_eq!(t.unrotate(x, y), (*u, *v));
            }
            assert_eq!(t.out, if rot.swaps() { (9, 17) } else { (17, 9) });
        }
        // A quarter turn clockwise puts the top-left of the screen at the top-right of the view.
        let spec = ViewSpec {
            rotation: Rotation::R90,
            ..ViewSpec::IDENTITY
        };
        let t = ViewTransform::new(&spec, 10, 4).unwrap();
        assert_eq!(t.from_source(0, 0), Some((3, 0)));
        assert_eq!(t.from_source(9, 3), Some((0, 9)));
    }

    #[test]
    fn rectangles_map_to_covering_rectangles() {
        let mut rng = Rng(0xfeed_beef_1234_5678);
        for _ in 0..2_000 {
            let Some(t) = transform(&mut rng) else {
                continue;
            };
            let r = Rect {
                x: rng.below(u64::from(t.screen.0)) as u16,
                y: rng.below(u64::from(t.screen.1)) as u16,
                w: rng.range(1, 80) as u16,
                h: rng.range(1, 80) as u16,
            }
            .intersect(&Rect::full(t.screen.0, t.screen.1));
            let out = t.out_rect_for(&r);
            // Every source pixel of r inside the crop is shown inside `out`.
            for yy in r.y..r.y + r.h {
                for xx in r.x..r.x + r.w {
                    if let Some((x, y)) = t.from_source(xx, yy) {
                        assert!(
                            out.intersect(&Rect { x, y, w: 1, h: 1 }).area() == 1,
                            "{t:?}: {r:?} -> {out:?} misses ({xx},{yy}) shown at ({x},{y})"
                        );
                    }
                }
            }
            if !out.is_empty() {
                // The source rectangle of the viewer rectangle covers what was asked for.
                let back = t.source_rect_for(&out);
                let wanted = r.intersect(&t.crop);
                assert_eq!(
                    back.intersect(&wanted),
                    wanted,
                    "{t:?}: {r:?} -> {out:?} -> {back:?}"
                );
            } else {
                assert!(r.intersect(&t.crop).is_empty());
            }
        }
    }

    fn picture(w: u16, h: u16) -> Vec<u8> {
        let mut v = Vec::new();
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&[(x * 7 + y) as u8, (y * 3) as u8, (x ^ y) as u8, 0]);
            }
        }
        v
    }

    #[test]
    fn rendering_one_to_one_is_a_crop_and_a_turn() {
        let (w, h) = (40u16, 30u16);
        let src = picture(w, h);
        let spec = ViewSpec {
            crop: Some(Rect {
                x: 5,
                y: 6,
                w: 12,
                h: 7,
            }),
            rotation: Rotation::R90,
            ..ViewSpec::IDENTITY
        };
        let t = ViewTransform::new(&spec, w, h).unwrap();
        let mut dst = Vec::new();
        t.render(
            &src,
            &Rect::full(w, h),
            &Rect::full(t.out.0, t.out.1),
            &mut dst,
        );
        assert_eq!(dst.len(), usize::from(t.out.0) * usize::from(t.out.1) * 4);
        for y in 0..t.out.1 {
            for x in 0..t.out.0 {
                let (sx, sy) = t.to_source(x, y);
                let want = &src[(usize::from(sy) * usize::from(w) + usize::from(sx)) * 4..][..4];
                let got = &dst[(usize::from(y) * usize::from(t.out.0) + usize::from(x)) * 4..][..4];
                assert_eq!(got, want, "viewer {x},{y} <- source {sx},{sy}");
            }
        }
    }

    #[test]
    fn rendering_a_shrink_is_the_box_mean_and_partial_renders_agree_with_the_whole() {
        let (w, h) = (97u16, 61u16);
        let src = picture(w, h);
        for (pct, rot) in [
            (50u16, Rotation::R0),
            (33, Rotation::R90),
            (10, Rotation::R180),
            (75, Rotation::R270),
        ] {
            let spec = ViewSpec {
                scale_percent: pct,
                rotation: rot,
                ..ViewSpec::IDENTITY
            };
            let t = ViewTransform::new(&spec, w, h).unwrap();
            let mut whole = Vec::new();
            t.render(
                &src,
                &Rect::full(w, h),
                &Rect::full(t.out.0, t.out.1),
                &mut whole,
            );
            // Check pixels against a direct mean over the cell.
            for y in 0..t.out.1 {
                for x in 0..t.out.0 {
                    let (u, v) = t.unrotate(u32::from(x), u32::from(y));
                    let (x0, x1) = (
                        cell_start(u, u32::from(t.crop.w), u32::from(t.scaled.0)),
                        cell_start(u + 1, u32::from(t.crop.w), u32::from(t.scaled.0)),
                    );
                    let (y0, y1) = (
                        cell_start(v, u32::from(t.crop.h), u32::from(t.scaled.1)),
                        cell_start(v + 1, u32::from(t.crop.h), u32::from(t.scaled.1)),
                    );
                    let mut sum = [0u32; 3];
                    let mut n = 0;
                    for yy in y0..y1 {
                        for xx in x0..x1 {
                            let o = (yy as usize * usize::from(w) + xx as usize) * 4;
                            for c in 0..3 {
                                sum[c] += u32::from(src[o + c]);
                            }
                            n += 1;
                        }
                    }
                    let o = (usize::from(y) * usize::from(t.out.0) + usize::from(x)) * 4;
                    assert_eq!(
                        &whole[o..o + 4],
                        &[
                            (sum[0] / n) as u8,
                            (sum[1] / n) as u8,
                            (sum[2] / n) as u8,
                            0
                        ],
                        "{pct}% {rot:?} at {x},{y}"
                    );
                }
            }
            // A sub-rectangle renders to exactly the same pixels as the matching part of the whole.
            let part = Rect {
                x: t.out.0 / 4,
                y: t.out.1 / 3,
                w: (t.out.0 / 2).max(1),
                h: (t.out.1 / 2).max(1),
            };
            let mut piece = Vec::new();
            t.render(&src, &Rect::full(w, h), &part, &mut piece);
            let mut expect = Vec::new();
            for row in 0..usize::from(part.h) {
                let o =
                    ((usize::from(part.y) + row) * usize::from(t.out.0) + usize::from(part.x)) * 4;
                expect.extend_from_slice(&whole[o..o + usize::from(part.w) * 4]);
            }
            assert_eq!(piece, expect, "{pct}% {rot:?}");
        }
    }

    #[test]
    fn rendering_from_just_the_needed_source_rectangle_gives_the_same_pixels() {
        let (w, h) = (101u16, 67u16);
        let full = picture(w, h);
        let mut rng = Rng(99);
        let mut n = 0;
        while n < 300 {
            let (spec, _, _) = random_view(&mut rng);
            let Ok(t) = ViewTransform::new(&spec, w, h) else {
                continue;
            };
            n += 1;
            let part = Rect {
                x: rng.below(u64::from(t.out.0)) as u16,
                y: rng.below(u64::from(t.out.1)) as u16,
                w: rng.range(1, 40) as u16,
                h: rng.range(1, 40) as u16,
            }
            .intersect(&Rect::full(t.out.0, t.out.1));
            let need = t.source_rect_for(&part);
            let mut tight = Vec::new();
            for row in 0..usize::from(need.h) {
                let o = ((usize::from(need.y) + row) * usize::from(w) + usize::from(need.x)) * 4;
                tight.extend_from_slice(&full[o..o + usize::from(need.w) * 4]);
            }
            let (mut a, mut b) = (Vec::new(), Vec::new());
            t.render(&full, &Rect::full(w, h), &part, &mut a);
            t.render(&tight, &need, &part, &mut b);
            assert_eq!(a, b, "{spec:?} part {part:?} needs {need:?}");
        }
    }

    #[test]
    fn a_solid_screen_stays_solid_under_every_view() {
        let (w, h) = (130u16, 70u16);
        let src = vec![0x55u8; usize::from(w) * usize::from(h) * 4]
            .chunks_exact(4)
            .flat_map(|_| [10u8, 200, 99, 0])
            .collect::<Vec<u8>>();
        let mut rng = Rng(42);
        let mut n = 0;
        while n < 200 {
            let spec = random_view(&mut rng).0;
            let Ok(t) = ViewTransform::new(&spec, w, h) else {
                continue;
            };
            n += 1;
            let mut dst = Vec::new();
            t.render(
                &src,
                &Rect::full(w, h),
                &Rect::full(t.out.0, t.out.1),
                &mut dst,
            );
            assert!(
                dst.chunks_exact(4).all(|p| p == [10, 200, 99, 0]),
                "{spec:?}"
            );
        }
    }

    #[test]
    fn hostile_numbers_do_not_overflow_or_panic() {
        let extremes = [
            0u16, 1, 2, 3, 255, 256, 4095, 4096, 32767, 32768, 65534, 65535,
        ];
        let mut rng = Rng(7);
        for _ in 0..20_000 {
            let pick = |rng: &mut Rng| extremes[rng.below(extremes.len() as u64) as usize];
            let spec = ViewSpec {
                crop: (rng.below(2) == 0).then(|| Rect {
                    x: pick(&mut rng),
                    y: pick(&mut rng),
                    w: pick(&mut rng),
                    h: pick(&mut rng),
                }),
                scale_percent: pick(&mut rng),
                rotation: [Rotation::R0, Rotation::R90, Rotation::R180, Rotation::R270]
                    [rng.below(4) as usize],
                fit: (rng.below(2) == 0).then(|| (pick(&mut rng), pick(&mut rng))),
            };
            let (w, h) = (pick(&mut rng), pick(&mut rng));
            if let Ok(t) = ViewTransform::new(&spec, w, h) {
                assert!(t.out.0 >= 1 && t.out.1 >= 1);
                let area = u64::from(t.out.0) * u64::from(t.out.1);
                assert!(area <= u64::from(w) * u64::from(h), "an enlarged view");
                for (x, y) in [
                    (0u16, 0u16),
                    (t.out.0 - 1, t.out.1 - 1),
                    (u16::MAX, u16::MAX),
                ] {
                    let (sx, sy) = t.to_source(x, y);
                    assert!(sx < w && sy < h);
                    assert!(t.from_source(sx, sy).is_some());
                }
                let _ = t.out_rect_for(&Rect {
                    x: pick(&mut rng),
                    y: pick(&mut rng),
                    w: pick(&mut rng),
                    h: pick(&mut rng),
                });
                let _ = t.source_rect_for(&Rect {
                    x: pick(&mut rng),
                    y: pick(&mut rng),
                    w: pick(&mut rng),
                    h: pick(&mut rng),
                });
            }
        }
    }

    /// A measurement, not a guard: the cost of rendering a viewer's pixels from a 1280x800 screen.
    #[test]
    #[ignore = "a measurement: run with --include-ignored --release --nocapture"]
    fn measure_the_cost_of_a_cropped_or_scaled_view() {
        let (w, h) = (1280u16, 800u16);
        let src = pattern_screen(w, h);
        let full = Rect::full(w, h);
        for (name, spec) in [
            ("identity (copy of rows)", ViewSpec::IDENTITY),
            (
                "crop 640x400 at 1:1",
                ViewSpec {
                    crop: Some(Rect {
                        x: 320,
                        y: 200,
                        w: 640,
                        h: 400,
                    }),
                    ..ViewSpec::IDENTITY
                },
            ),
            (
                "whole screen at 50%",
                ViewSpec {
                    scale_percent: 50,
                    ..ViewSpec::IDENTITY
                },
            ),
            (
                "whole screen at 25%, turned",
                ViewSpec {
                    scale_percent: 25,
                    rotation: Rotation::R90,
                    ..ViewSpec::IDENTITY
                },
            ),
            (
                "phone: fit 390x844 turned",
                ViewSpec {
                    fit: Some((390, 844)),
                    rotation: Rotation::R90,
                    ..ViewSpec::IDENTITY
                },
            ),
        ] {
            let t = ViewTransform::new(&spec, w, h).unwrap();
            let out = Rect::full(t.out.0, t.out.1);
            let mut dst = Vec::with_capacity(out.area() * 4);
            let runs = 20;
            let t0 = std::time::Instant::now();
            for _ in 0..runs {
                dst.clear();
                t.render(&src, &full, &out, &mut dst);
            }
            let per = t0.elapsed() / runs;
            println!(
                "MEASURE view {name}: output {}x{} = {} KiB, render {:?} per frame",
                t.out.0,
                t.out.1,
                dst.len() / 1024,
                per
            );
        }
    }

    fn pattern_screen(w: u16, h: u16) -> Vec<u8> {
        let mut v = Vec::with_capacity(usize::from(w) * usize::from(h) * 4);
        for y in 0..h {
            for x in 0..w {
                v.extend_from_slice(&[
                    (x % 251) as u8,
                    (y % 241) as u8,
                    ((x / 3 + y / 2) % 256) as u8,
                    0,
                ]);
            }
        }
        v
    }
}
