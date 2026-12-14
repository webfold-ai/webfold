//! IEEE 754 binary16 (half precision) conversions for `Float16Array`, `DataView.prototype.getFloat16` and
//! `Math.f16round`. `f64_to_f16_bits` rounds the double directly to 11 significant bits (round to nearest, ties to
//! even), so there is no double rounding through binary32. Overflow goes to infinity, subnormals are kept, NaN stays
//! NaN and the sign of zero is preserved.

/// The binary16 bit pattern nearest to `x`.
pub(super) fn f64_to_f16_bits(x: f64) -> u16 {
    let bits = x.to_bits();
    let sign = ((bits >> 63) as u16) << 15;
    if x.is_nan() {
        return 0x7E00;
    }
    let a = x.abs();
    if a.is_infinite() {
        return sign | 0x7C00;
    }
    // 65520 is the midpoint between the largest finite binary16 (65504) and 2^16: it rounds to infinity
    if a >= 65520.0 {
        return sign | 0x7C00;
    }
    // below 2^-14 the result is subnormal: multiples of 2^-24
    if a < 6.103_515_625e-5 {
        let q = (a * 16_777_216.0).round_ties_even() as u16;
        return sign | q;
    }
    // a is a normal double here, so its exponent is in the exponent field
    let e = ((bits >> 52) & 0x7FF) as i32 - 1023;
    let mut m = (a * 2f64.powi(10 - e)).round_ties_even();
    let mut e = e;
    if m >= 2048.0 {
        m = 1024.0;
        e += 1;
    }
    sign | ((((e + 15) as u16) << 10) | (m as u16 - 1024))
}

/// The double exactly equal to the binary16 pattern `h`.
pub(super) fn f16_bits_to_f64(h: u16) -> f64 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let exp = (h >> 10) & 0x1F;
    let mant = f64::from(h & 0x3FF);
    let v = match exp {
        0 => mant * 2f64.powi(-24),
        0x1F if mant == 0.0 => f64::INFINITY,
        0x1F => return f64::NAN,
        _ => (1024.0 + mant) * 2f64.powi(i32::from(exp) - 25),
    };
    sign * v
}

/// `Math.f16round(x)` for a Number `x`.
pub(super) fn f16round(x: f64) -> f64 {
    f16_bits_to_f64(f64_to_f16_bits(x))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every binary16 pattern converts to a double and back to the same pattern; NaN patterns stay NaN.
    #[test]
    fn all_65536_patterns_round_trip() {
        for h in 0..=u16::MAX {
            let v = f16_bits_to_f64(h);
            if v.is_nan() {
                assert!(
                    f16_bits_to_f64(f64_to_f16_bits(v)).is_nan(),
                    "NaN pattern {h:#06x}"
                );
                continue;
            }
            assert_eq!(f64_to_f16_bits(v), h, "pattern {h:#06x} -> {v}");
        }
    }

    #[test]
    fn specials() {
        assert_eq!(f64_to_f16_bits(0.0), 0x0000);
        assert_eq!(f64_to_f16_bits(-0.0), 0x8000);
        assert_eq!(f64_to_f16_bits(f64::INFINITY), 0x7C00);
        assert_eq!(f64_to_f16_bits(f64::NEG_INFINITY), 0xFC00);
        assert_eq!(f64_to_f16_bits(f64::NAN) & 0x7C00, 0x7C00);
        assert_eq!(f64_to_f16_bits(65504.0), 0x7BFF);
        assert_eq!(f64_to_f16_bits(65519.9), 0x7BFF);
        assert_eq!(f64_to_f16_bits(65520.0), 0x7C00);
        assert!(f16round(-0.0).is_sign_negative());
        assert_eq!(
            f16round(1.0 + 2f64.powi(-11)),
            1.0,
            "tie rounds to even (1.0)"
        );
        assert_eq!(
            f16round(1.0 + 3.0 * 2f64.powi(-11)),
            1.0 + 2f64.powi(-9),
            "tie rounds to even (up)"
        );
        assert_eq!(
            f16round(2f64.powi(-25)),
            0.0,
            "half the smallest subnormal ties to zero"
        );
        assert_eq!(f16round(2f64.powi(-24)), 2f64.powi(-24));
        assert_eq!(f16round(6.103_515_625e-5), 6.103_515_625e-5);
    }

    /// Chromium 1243's `Float16Array` store and `Math.f16round` agree with this module on every input in
    /// `tests/fixtures/f16/chrome_round.tsv` (the powers of two from 2^-30 to 2^20, halfway points between adjacent
    /// binary16 values with their neighbours, 2,000 seeded random doubles, the signed zeros and infinities).
    #[test]
    fn matches_chromium_on_the_recorded_fixture() {
        let fixture = include_str!("../../../../../../tests/fixtures/f16/chrome_round.tsv");
        let mut rows = 0;
        for line in fixture
            .lines()
            .filter(|l| !l.starts_with('#') && !l.is_empty())
        {
            let f: Vec<&str> = line.split(' ').collect();
            assert_eq!(f.len(), 4, "row {line}");
            let x = f64::from_bits(u64::from_str_radix(f[0], 16).unwrap());
            let want = u16::from_str_radix(f[1], 16).unwrap();
            let want_round = u16::from_str_radix(f[2], 16).unwrap();
            assert_eq!(f64_to_f16_bits(x), want, "store of {x:e} ({})", f[0]);
            assert_eq!(
                f64_to_f16_bits(f16round(x)),
                want_round,
                "f16round of {x:e}"
            );
            rows += 1;
        }
        assert!(rows > 5000, "fixture rows: {rows}");
    }
}
