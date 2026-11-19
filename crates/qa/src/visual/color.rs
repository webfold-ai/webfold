//! Colour science helpers: sRGB -> CIELAB (D65) and the CIEDE2000 colour difference.

use image::Rgba;

fn srgb_to_linear(c: f64) -> f64 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn lab_f(t: f64) -> f64 {
    const D: f64 = 6.0 / 29.0;
    if t > D * D * D {
        t.cbrt()
    } else {
        t / (3.0 * D * D) + 4.0 / 29.0
    }
}

/// Alpha-blends an RGBA pixel over opaque white (the same convention as the YIQ metric) and
/// returns 8-bit RGB as floats.
pub(crate) fn blend_on_white(p: Rgba<u8>) -> [f64; 3] {
    let a = f64::from(p[3]) / 255.0;
    [
        f64::from(p[0]) * a + 255.0 * (1.0 - a),
        f64::from(p[1]) * a + 255.0 * (1.0 - a),
        f64::from(p[2]) * a + 255.0 * (1.0 - a),
    ]
}

/// sRGB (0..=255 floats) to CIELAB, D65 white point.
pub fn srgb_to_lab(rgb: [f64; 3]) -> [f64; 3] {
    let r = srgb_to_linear(rgb[0] / 255.0);
    let g = srgb_to_linear(rgb[1] / 255.0);
    let b = srgb_to_linear(rgb[2] / 255.0);
    let x = 0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * b;
    let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175_0 * b;
    let z = 0.019_333_9 * r + 0.119_192_0 * g + 0.950_304_1 * b;
    let fx = lab_f(x / 0.950_47);
    let fy = lab_f(y);
    let fz = lab_f(z / 1.088_83);
    [116.0 * fy - 16.0, 500.0 * (fx - fy), 200.0 * (fy - fz)]
}

/// CIEDE2000 colour difference between two CIELAB colours (Sharma, Wu, Dalal 2005).
/// kL = kC = kH = 1.
pub fn ciede2000(lab1: [f64; 3], lab2: [f64; 3]) -> f64 {
    let (l1, a1, b1) = (lab1[0], lab1[1], lab1[2]);
    let (l2, a2, b2) = (lab2[0], lab2[1], lab2[2]);
    let c1 = a1.hypot(b1);
    let c2 = a2.hypot(b2);
    let c_bar = (c1 + c2) / 2.0;
    let c_bar7 = c_bar.powi(7);
    let g = 0.5 * (1.0 - (c_bar7 / (c_bar7 + 25f64.powi(7))).sqrt());
    let a1p = (1.0 + g) * a1;
    let a2p = (1.0 + g) * a2;
    let c1p = a1p.hypot(b1);
    let c2p = a2p.hypot(b2);
    let hue = |b: f64, ap: f64| {
        if b == 0.0 && ap == 0.0 {
            0.0
        } else {
            let h = b.atan2(ap).to_degrees();
            if h < 0.0 {
                h + 360.0
            } else {
                h
            }
        }
    };
    let h1p = hue(b1, a1p);
    let h2p = hue(b2, a2p);

    let dl = l2 - l1;
    let dc = c2p - c1p;
    let dh_deg = if c1p * c2p == 0.0 {
        0.0
    } else {
        let d = h2p - h1p;
        if d > 180.0 {
            d - 360.0
        } else if d < -180.0 {
            d + 360.0
        } else {
            d
        }
    };
    let dh = 2.0 * (c1p * c2p).sqrt() * (dh_deg.to_radians() / 2.0).sin();

    let l_bar = (l1 + l2) / 2.0;
    let c_bar_p = (c1p + c2p) / 2.0;
    let h_bar = if c1p * c2p == 0.0 {
        h1p + h2p
    } else if (h1p - h2p).abs() <= 180.0 {
        (h1p + h2p) / 2.0
    } else if h1p + h2p < 360.0 {
        (h1p + h2p + 360.0) / 2.0
    } else {
        (h1p + h2p - 360.0) / 2.0
    };

    let t = 1.0 - 0.17 * (h_bar - 30.0).to_radians().cos()
        + 0.24 * (2.0 * h_bar).to_radians().cos()
        + 0.32 * (3.0 * h_bar + 6.0).to_radians().cos()
        - 0.20 * (4.0 * h_bar - 63.0).to_radians().cos();
    let d_theta = 30.0 * (-((h_bar - 275.0) / 25.0).powi(2)).exp();
    let c_bar_p7 = c_bar_p.powi(7);
    let rc = 2.0 * (c_bar_p7 / (c_bar_p7 + 25f64.powi(7))).sqrt();
    let sl = 1.0 + 0.015 * (l_bar - 50.0).powi(2) / (20.0 + (l_bar - 50.0).powi(2)).sqrt();
    let sc = 1.0 + 0.045 * c_bar_p;
    let sh = 1.0 + 0.015 * c_bar_p * t;
    let rt = -(2.0 * d_theta).to_radians().sin() * rc;

    let tl = dl / sl;
    let tc = dc / sc;
    let th = dh / sh;
    (tl * tl + tc * tc + th * th + rt * tc * th).sqrt()
}

/// CIEDE2000 between two RGBA pixels (each blended over white first).
pub fn pixel_ciede2000(p1: Rgba<u8>, p2: Rgba<u8>) -> f64 {
    if p1 == p2 {
        return 0.0;
    }
    ciede2000(
        srgb_to_lab(blend_on_white(p1)),
        srgb_to_lab(blend_on_white(p2)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    // Reference pairs from Sharma, Wu & Dalal, "The CIEDE2000 Color-Difference Formula:
    // Implementation Notes, Supplementary Test Data, and Mathematical Observations" (2005).
    #[test]
    fn matches_sharma_published_test_data() {
        let cases: &[([f64; 3], [f64; 3], f64)] = &[
            ([50.0, 2.6772, -79.7751], [50.0, 0.0, -82.7485], 2.0425),
            ([50.0, 3.1571, -77.2803], [50.0, 0.0, -82.7485], 2.8615),
            ([50.0, 2.8361, -74.0200], [50.0, 0.0, -82.7485], 3.4412),
            ([50.0, 2.5, 0.0], [50.0, 0.0, -2.5], 4.3065),
            ([50.0, 2.5, 0.0], [73.0, 25.0, -18.0], 27.1492),
            ([50.0, 2.5, 0.0], [61.0, -5.0, 29.0], 22.8977),
        ];
        for (a, b, want) in cases {
            let got = ciede2000(*a, *b);
            assert!(
                (got - want).abs() < 1e-3,
                "{a:?} vs {b:?}: got {got}, want {want}"
            );
            let rev = ciede2000(*b, *a);
            assert!((got - rev).abs() < 1e-9, "must be symmetric");
        }
    }

    #[test]
    fn identical_is_zero_and_black_white_is_large() {
        let p = Rgba([10, 20, 30, 255]);
        assert_eq!(pixel_ciede2000(p, p), 0.0);
        let d = pixel_ciede2000(Rgba([0, 0, 0, 255]), Rgba([255, 255, 255, 255]));
        assert!(d > 90.0 && d <= 100.5, "black vs white dE00 = {d}");
    }

    #[test]
    fn white_lab_is_100_0_0() {
        let lab = srgb_to_lab([255.0, 255.0, 255.0]);
        assert!((lab[0] - 100.0).abs() < 0.01 && lab[1].abs() < 0.01 && lab[2].abs() < 0.01);
    }
}
