//! Structural similarity (SSIM) on luminance with a uniform sliding window.
//!
//! Follows the scikit-image defaults: 7x7 uniform window, sample covariance, K1 = 0.01,
//! K2 = 0.03, data range 255. The window shrinks to the image when the image is smaller
//! than 7 pixels in either dimension.

const K1: f64 = 0.01;
const K2: f64 = 0.03;
const RANGE: f64 = 255.0;

/// Per-window SSIM values for two equally sized luminance planes.
pub struct SsimMap {
    pub win: usize,
    /// Number of window origins along x / y.
    pub nx: usize,
    pub ny: usize,
    pub values: Vec<f64>,
}

impl SsimMap {
    /// Mean SSIM over all windows (the "global" SSIM).
    pub fn mean(&self) -> f64 {
        if self.values.is_empty() {
            return 1.0;
        }
        self.values.iter().sum::<f64>() / self.values.len() as f64
    }

    /// Mean SSIM over every window that overlaps the pixel rectangle `(x, y, w, h)`.
    pub fn mean_over(&self, x: usize, y: usize, w: usize, h: usize) -> f64 {
        if self.values.is_empty() || w == 0 || h == 0 {
            return 1.0;
        }
        // Window origin ox covers pixels [ox, ox + win). It overlaps [x, x + w) iff
        // ox + win > x and ox < x + w.
        let x0 = (x + 1).saturating_sub(self.win);
        let y0 = (y + 1).saturating_sub(self.win);
        let x1 = (x + w).min(self.nx); // exclusive
        let y1 = (y + h).min(self.ny);
        if x0 >= x1 || y0 >= y1 {
            return 1.0;
        }
        let mut sum = 0.0;
        let mut n = 0usize;
        for oy in y0..y1 {
            for ox in x0..x1 {
                sum += self.values[oy * self.nx + ox];
                n += 1;
            }
        }
        sum / n as f64
    }
}

fn integral(w: usize, h: usize, f: impl Fn(usize) -> f64) -> Vec<f64> {
    let stride = w + 1;
    let mut out = vec![0.0; stride * (h + 1)];
    for y in 0..h {
        let mut row = 0.0;
        for x in 0..w {
            row += f(y * w + x);
            out[(y + 1) * stride + x + 1] = out[y * stride + x + 1] + row;
        }
    }
    out
}

#[inline]
fn window_sum(ii: &[f64], stride: usize, x: usize, y: usize, win: usize) -> f64 {
    ii[(y + win) * stride + x + win] - ii[y * stride + x + win] - ii[(y + win) * stride + x]
        + ii[y * stride + x]
}

/// Computes the SSIM map of two luminance planes of size `w * h`.
pub fn ssim_map(a: &[f64], b: &[f64], w: usize, h: usize) -> SsimMap {
    debug_assert_eq!(a.len(), w * h);
    debug_assert_eq!(b.len(), w * h);
    if w == 0 || h == 0 {
        return SsimMap {
            win: 1,
            nx: 0,
            ny: 0,
            values: Vec::new(),
        };
    }
    let win = 7usize.min(w).min(h);
    let nx = w - win + 1;
    let ny = h - win + 1;
    let stride = w + 1;
    let sa = integral(w, h, |i| a[i]);
    let sb = integral(w, h, |i| b[i]);
    let saa = integral(w, h, |i| a[i] * a[i]);
    let sbb = integral(w, h, |i| b[i] * b[i]);
    let sab = integral(w, h, |i| a[i] * b[i]);

    let np = (win * win) as f64;
    let cov_norm = if win * win > 1 { np / (np - 1.0) } else { 1.0 };
    let c1 = (K1 * RANGE).powi(2);
    let c2 = (K2 * RANGE).powi(2);
    let mut values = Vec::with_capacity(nx * ny);
    for oy in 0..ny {
        for ox in 0..nx {
            let ma = window_sum(&sa, stride, ox, oy, win) / np;
            let mb = window_sum(&sb, stride, ox, oy, win) / np;
            let va = cov_norm * (window_sum(&saa, stride, ox, oy, win) / np - ma * ma);
            let vb = cov_norm * (window_sum(&sbb, stride, ox, oy, win) / np - mb * mb);
            let vab = cov_norm * (window_sum(&sab, stride, ox, oy, win) / np - ma * mb);
            let num = (2.0 * ma * mb + c1) * (2.0 * vab + c2);
            let den = (ma * ma + mb * mb + c1) * (va + vb + c2);
            values.push(num / den);
        }
    }
    SsimMap {
        win,
        nx,
        ny,
        values,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ramp(w: usize, h: usize) -> Vec<f64> {
        (0..w * h)
            .map(|i| ((i % w) * 255 / w.max(1)) as f64)
            .collect()
    }

    #[test]
    fn identical_planes_score_exactly_one() {
        let a = ramp(32, 24);
        let m = ssim_map(&a, &a, 32, 24);
        assert!((m.mean() - 1.0).abs() < 1e-12, "mean {}", m.mean());
    }

    #[test]
    fn inverted_plane_scores_far_below_identical() {
        let a = ramp(32, 24);
        let b: Vec<f64> = a.iter().map(|v| 255.0 - v).collect();
        let m = ssim_map(&a, &b, 32, 24);
        assert!(m.mean() < 0.2, "mean {}", m.mean());
    }

    #[test]
    fn local_change_lowers_region_score_more_than_global() {
        let a = ramp(40, 40);
        let mut b = a.clone();
        for y in 10..20 {
            for x in 10..20 {
                b[y * 40 + x] = 255.0 - b[y * 40 + x];
            }
        }
        let m = ssim_map(&a, &b, 40, 40);
        let region = m.mean_over(10, 10, 10, 10);
        assert!(region < m.mean(), "region {region} global {}", m.mean());
        // A far-away untouched rectangle is perfect.
        assert!((m.mean_over(30, 30, 5, 5) - 1.0).abs() < 1e-12);
    }

    #[test]
    fn tiny_images_shrink_the_window_instead_of_panicking() {
        let a = vec![10.0, 20.0, 30.0, 40.0];
        let m = ssim_map(&a, &a, 2, 2);
        assert_eq!(m.win, 2);
        assert!((m.mean() - 1.0).abs() < 1e-12);
        let empty = ssim_map(&[], &[], 0, 0);
        assert_eq!(empty.mean(), 1.0);
    }
}
