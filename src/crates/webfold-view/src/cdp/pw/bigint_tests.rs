//! Unit tests for the BigInt numeric core. Each JavaScript fact is stated as an expression in its
//! comment; the property tests use a fixed-seed PRNG; the oracle test compares against Python's
//! arbitrary-precision integers (`tests/fixtures/bigint/oracle.py`).

use super::*;
use std::cmp::Ordering;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::process::Command;

fn n(v: i64) -> BigInt {
    BigInt::from_i64(v)
}

fn pow(base: i64, exp: i64) -> Result<BigInt, BigIntError> {
    n(base).pow(&n(exp))
}

#[test]
fn bitwise_and_or_with_negatives() {
    // -5n & 3n === 3n
    assert_eq!(n(-5).bitand(&n(3)).unwrap(), n(3));
    // -5n | 3n === -5n
    assert_eq!(n(-5).bitor(&n(3)).unwrap(), n(-5));
}

#[test]
fn bitwise_not() {
    // ~0n === -1n
    assert_eq!(n(0).bitnot().unwrap(), n(-1));
    // ~5n === -6n
    assert_eq!(n(5).bitnot().unwrap(), n(-6));
    // ~(-1n) === 0n
    assert_eq!(n(-1).bitnot().unwrap(), n(0));
}

#[test]
fn division_truncates_and_remainder_takes_dividend_sign() {
    // (-7n) / 2n === -3n
    assert_eq!(n(-7).div(&n(2)).unwrap(), n(-3));
    // (-7n) % 2n === -1n
    assert_eq!(n(-7).rem(&n(2)).unwrap(), n(-1));
    // 7n % -2n === 1n
    assert_eq!(n(7).rem(&n(-2)).unwrap(), n(1));
    // 7n / -2n === -3n
    assert_eq!(n(7).div(&n(-2)).unwrap(), n(-3));
}

#[test]
fn division_by_zero_is_range_error() {
    // 1n / 0n throws RangeError: Division by zero
    assert_eq!(n(1).div(&n(0)), Err(BigIntError::DivisionByZero));
    // 1n % 0n throws RangeError
    assert_eq!(n(1).rem(&n(0)), Err(BigIntError::DivisionByZero));
}

#[test]
fn exponentiation() {
    // 2n ** 100n === 1267650600228229401496703205376n
    assert_eq!(pow(2, 100).unwrap(), BigInt::from_u128(1u128 << 100));
    // 0n ** 0n === 1n
    assert_eq!(pow(0, 0).unwrap(), n(1));
    // (-2n) ** 3n === -8n
    assert_eq!(pow(-2, 3).unwrap(), n(-8));
    // (-1n) ** 3n === -1n and (-1n) ** 4n === 1n
    assert_eq!(pow(-1, 3).unwrap(), n(-1));
    assert_eq!(pow(-1, 4).unwrap(), n(1));
    // 0n ** 5n === 0n
    assert_eq!(pow(0, 5).unwrap(), n(0));
    // 2n ** -1n throws RangeError
    assert_eq!(pow(2, -1), Err(BigIntError::NegativeExponent));
    // 2n ** 1000000000n throws RangeError: Maximum BigInt size exceeded (no allocation)
    assert_eq!(pow(2, 1_000_000_000), Err(BigIntError::TooLarge));
}

#[test]
fn as_int_n_and_as_uint_n() {
    // BigInt.asIntN(8, 255n) === -1n
    assert_eq!(BigInt::as_int_n(8, &n(255)).unwrap(), n(-1));
    // BigInt.asUintN(8, -1n) === 255n
    assert_eq!(BigInt::as_uint_n(8, &n(-1)).unwrap(), n(255));
    // BigInt.asIntN(64, 2n**63n) === -(2n**63n)
    let two63 = BigInt::from_u64(1 << 63);
    assert_eq!(
        BigInt::as_int_n(64, &two63).unwrap(),
        BigInt::from_i64(i64::MIN)
    );
    // BigInt.asUintN(64, -1n) === 18446744073709551615n
    assert_eq!(
        BigInt::as_uint_n(64, &n(-1)).unwrap(),
        BigInt::from_u64(u64::MAX)
    );
    // BigInt.asIntN(0, 5n) === 0n
    assert_eq!(BigInt::as_int_n(0, &n(5)).unwrap(), n(0));
    // BigInt.asIntN(3, -9n) === -1n
    assert_eq!(BigInt::as_int_n(3, &n(-9)).unwrap(), n(-1));
}

#[test]
fn shifts() {
    // 1n << 3n === 8n
    assert_eq!(n(1).shl(&n(3)).unwrap(), n(8));
    // -9n >> 1n === -5n (arithmetic shift floors)
    assert_eq!(n(-9).shr(&n(1)).unwrap(), n(-5));
    // 1n << -1n === 0n
    assert_eq!(n(1).shl(&n(-1)).unwrap(), n(0));
    // -1n >> 1000n === -1n
    assert_eq!(n(-1).shr(&n(1000)).unwrap(), n(-1));
    // 5n >> 1000n === 0n
    assert_eq!(n(5).shr(&n(1000)).unwrap(), n(0));
    // 1n << 2n**40n throws RangeError: Maximum BigInt size exceeded
    let big = BigInt::from_u64(1 << 40);
    assert_eq!(n(1).shl(&big), Err(BigIntError::TooLarge));
}

#[test]
fn string_to_bigint() {
    // BigInt("0x10") === 16n
    assert_eq!(BigInt::parse_js_literal("0x10").unwrap(), n(16));
    // BigInt("0o17") === 15n, BigInt("0b101") === 5n
    assert_eq!(BigInt::parse_js_literal("0o17").unwrap(), n(15));
    assert_eq!(BigInt::parse_js_literal("0b101").unwrap(), n(5));
    // BigInt("  12  ") === 12n
    assert_eq!(BigInt::parse_js_literal("  12  ").unwrap(), n(12));
    // BigInt("") === 0n
    assert_eq!(BigInt::parse_js_literal("").unwrap(), n(0));
    // BigInt("   ") === 0n
    assert_eq!(BigInt::parse_js_literal("   ").unwrap(), n(0));
    // BigInt("-5") === -5n
    assert_eq!(BigInt::parse_js_literal("-5").unwrap(), n(-5));
    // BigInt("+5") === 5n
    assert_eq!(BigInt::parse_js_literal("+5").unwrap(), n(5));
    // BigInt("1.5") throws SyntaxError
    assert_eq!(BigInt::parse_js_literal("1.5"), Err(ParseError::Syntax));
    // BigInt("1e3") throws SyntaxError
    assert_eq!(BigInt::parse_js_literal("1e3"), Err(ParseError::Syntax));
    // BigInt("-0x10") throws SyntaxError (sign only for decimal)
    assert_eq!(BigInt::parse_js_literal("-0x10"), Err(ParseError::Syntax));
    // BigInt("1_000") throws SyntaxError
    assert_eq!(BigInt::parse_js_literal("1_000"), Err(ParseError::Syntax));
    // BigInt("1n") throws SyntaxError
    assert_eq!(BigInt::parse_js_literal("1n"), Err(ParseError::Syntax));
    // BigInt("0x") throws SyntaxError
    assert_eq!(BigInt::parse_js_literal("0x"), Err(ParseError::Syntax));
    // BigInt("0b2") throws SyntaxError
    assert_eq!(BigInt::parse_js_literal("0b2"), Err(ParseError::Syntax));
}

#[test]
fn bigint_from_number() {
    // BigInt(1.5) throws RangeError: The number 1.5 cannot be converted
    assert!(BigInt::from_f64(1.5).is_none());
    // BigInt(NaN) and BigInt(Infinity) throw RangeError
    assert!(BigInt::from_f64(f64::NAN).is_none());
    assert!(BigInt::from_f64(f64::INFINITY).is_none());
    // BigInt(2 ** 53) === 9007199254740992n
    assert_eq!(
        BigInt::from_f64(9007199254740992.0).unwrap(),
        BigInt::from_u64(1 << 53)
    );
    // BigInt(-0) === 0n
    assert_eq!(BigInt::from_f64(-0.0).unwrap(), n(0));
    // BigInt(5e-324) throws (not integral)
    assert!(BigInt::from_f64(5e-324).is_none());
}

#[test]
fn number_from_bigint() {
    // Number(2n ** 1024n) === Infinity
    assert_eq!(
        BigInt::from_u64(1).shl(&n(1024)).unwrap().to_f64(),
        f64::INFINITY
    );
    // Number(-(2n ** 1024n)) === -Infinity
    assert_eq!(
        BigInt::from_u64(1)
            .shl(&n(1024))
            .unwrap()
            .neg()
            .unwrap()
            .to_f64(),
        f64::NEG_INFINITY
    );
    // Number(2n ** 53n + 1n) === 9007199254740992 (ties to even)
    let v = BigInt::from_u64(1 << 53).add(&n(1)).unwrap();
    assert_eq!(v.to_f64(), 9007199254740992.0);
    // Number(2n ** 53n + 3n) === 9007199254740996 (ties to even, rounds up)
    let v = BigInt::from_u64(1 << 53).add(&n(3)).unwrap();
    assert_eq!(v.to_f64(), 9007199254740996.0);
    // Number(2n ** 64n) === 18446744073709552000
    assert_eq!(
        BigInt::from_u64(1).shl(&n(64)).unwrap().to_f64(),
        18446744073709552000.0
    );
    // Number(0n) === 0 and Number(-0n) === 0
    assert_eq!(n(0).to_f64().to_bits(), 0.0f64.to_bits());
    // Number(-12n) === -12
    assert_eq!(n(-12).to_f64(), -12.0);
}

#[test]
fn comparisons_with_numbers() {
    // 2n ** 64n == 18446744073709551616 is true
    let two64 = BigInt::from_u64(1).shl(&n(64)).unwrap();
    assert!(two64.eq_f64(18446744073709551616.0));
    // 1n < 1.5 is true
    assert_eq!(n(1).cmp_f64(1.5), Some(Ordering::Less));
    // -1n < -1.5 is false
    assert_ne!(n(-1).cmp_f64(-1.5), Some(Ordering::Less));
    assert_eq!(n(-1).cmp_f64(-1.5), Some(Ordering::Greater));
    // 1n < NaN is false (comparison undefined)
    assert_eq!(n(1).cmp_f64(f64::NAN), None);
    // 1n == 1.0 is true, 1n === 1 is false (different types, not checked here)
    assert!(n(1).eq_f64(1.0));
    // 1n < Infinity is true, 1n > -Infinity is true
    assert_eq!(n(1).cmp_f64(f64::INFINITY), Some(Ordering::Less));
    assert_eq!(n(1).cmp_f64(f64::NEG_INFINITY), Some(Ordering::Greater));
}

#[test]
fn radix_formatting() {
    // (255n).toString(16) === "ff"
    assert_eq!(n(255).to_string_radix(16).unwrap(), "ff");
    // (-255n).toString(2) === "-11111111"
    assert_eq!(n(-255).to_string_radix(2).unwrap(), "-11111111");
    // (0n).toString(36) === "0"
    assert_eq!(n(0).to_string_radix(36).unwrap(), "0");
    // (35n).toString(36) === "z"
    assert_eq!(n(35).to_string_radix(36).unwrap(), "z");
    // String(-7n) === "-7"
    assert_eq!(n(-7).to_string_radix(10).unwrap(), "-7");
}

#[test]
fn unary_minus_and_sizes() {
    // -(5n) === -5n
    assert_eq!(n(5).neg().unwrap(), n(-5));
    // -(0n) === 0n (no negative zero)
    assert_eq!(n(0).neg().unwrap(), n(0));
    assert!(!n(0).neg().unwrap().is_neg());
    // 2n ** 1000n has 1001 bits
    assert_eq!(pow(2, 1000).unwrap().bit_length(), 1001);
}

struct XorShift(u64);

impl XorShift {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    /// Random BigInt with 0..=`max_limbs` limbs, random sign, edge values mixed in.
    fn big(&mut self, max_limbs: u64) -> BigInt {
        match self.below(12) {
            0 => return BigInt::zero(),
            1 => return BigInt::from_i64(1),
            2 => return BigInt::from_i64(-1),
            _ => {}
        }
        let limbs = self.below(max_limbs + 1);
        let mut mag = BigInt::zero();
        let base = BigInt::from_u64(1 << 32);
        for _ in 0..limbs {
            let limb = BigInt::from_u64(self.next() & 0xffff_ffff);
            mag = mag.mul(&base).unwrap().add(&limb).unwrap();
        }
        if self.below(2) == 0 {
            mag.neg().unwrap()
        } else {
            mag
        }
    }

    fn i128(&mut self) -> i128 {
        let hi = self.next() as u128;
        let lo = self.next() as u128;
        let v = ((hi << 64) | lo) as i128;
        match self.below(8) {
            0 => i128::MIN,
            1 => i128::MAX,
            2 => (self.next() as i128) >> self.below(127),
            _ => v >> self.below(128),
        }
    }
}

fn is_zero(v: &BigInt) -> bool {
    v.is_zero()
}

const CASES: usize = 1500;
const ALPHABET: &[u8] = b"0123456789abcdefxo+- _.nZ\t";

#[test]
fn add_sub_round_trip() {
    let mut rng = XorShift(0x9E37_79B9_7F4A_7C15);
    for _ in 0..CASES {
        let a = rng.big(12);
        let b = rng.big(12);
        // (a + b) - b == a
        let sum = a.add(&b).unwrap();
        assert_eq!(sum.sub(&b).unwrap(), a, "a={a} b={b}");
        // a - b + b == a
        assert_eq!(a.sub(&b).unwrap().add(&b).unwrap(), a, "a={a} b={b}");
    }
}

#[test]
fn mul_div_round_trip() {
    let mut rng = XorShift(0xD1B5_4A32_D192_ED03);
    for _ in 0..CASES {
        // Up to 80 limbs: operands above 32 limbs exercise Karatsuba directly.
        let a = rng.big(80);
        let b = rng.big(80);
        if is_zero(&b) {
            continue;
        }
        // (a * b) / b == a
        let prod = a.mul(&b).unwrap();
        assert_eq!(prod.div(&b).unwrap(), a, "a={a} b={b}");
    }
}

#[test]
fn euclid_identity() {
    let mut rng = XorShift(0x2545_F491_4F6C_DD1D);
    for _ in 0..CASES {
        // Up to 120 limbs dividend and 60 limbs divisor: long Knuth D runs.
        let a = rng.big(120);
        let b = rng.big(60);
        if is_zero(&b) {
            continue;
        }
        let q = a.div(&b).unwrap();
        let r = a.rem(&b).unwrap();
        // a == (a / b) * b + a % b
        assert_eq!(q.mul(&b).unwrap().add(&r).unwrap(), a, "a={a} b={b}");
        // |a % b| < |b|
        assert_eq!(abs(&r).cmp(&abs(&b)), Ordering::Less, "a={a} b={b}");
        // a % b is zero or takes the sign of a
        assert!(is_zero(&r) || r.is_neg() == a.is_neg(), "a={a} b={b}");
    }
}

fn abs(v: &BigInt) -> BigInt {
    if v.is_neg() {
        v.neg().unwrap()
    } else {
        v.clone()
    }
}

#[test]
fn radix_round_trip_all_radixes() {
    let mut rng = XorShift(0x0123_4567_89AB_CDEF);
    for _ in 0..400 {
        let a = rng.big(10);
        for radix in 2..=36u32 {
            let s = a.to_string_radix(radix).unwrap();
            let back = if let Some(rest) = s.strip_prefix('-') {
                // The grammar allows a sign only for radix 10; parse the magnitude.
                BigInt::parse(rest, radix).unwrap().neg().unwrap()
            } else {
                BigInt::parse(&s, radix).unwrap()
            };
            assert_eq!(back, a, "radix={radix} s={s}");
        }
        // Radix 10 accepts the sign directly, and JS-literal parsing agrees.
        let dec = a.to_string_radix(10).unwrap();
        assert_eq!(BigInt::parse(&dec, 10).unwrap(), a);
        assert_eq!(BigInt::parse_js_literal(&dec).unwrap(), a);
        let hex = a.to_string_radix(16).unwrap();
        if !a.is_neg() {
            assert_eq!(BigInt::parse_js_literal(&format!("0x{hex}")).unwrap(), a);
        }
    }
}

#[test]
fn shift_round_trip() {
    let mut rng = XorShift(0xDEAD_BEEF_CAFE_F00D);
    for _ in 0..CASES {
        let a = rng.big(8);
        let k = BigInt::from_u64(rng.below(260));
        // (a << k) >> k == a
        let shifted = a.shl(&k).unwrap();
        assert_eq!(shifted.shr(&k).unwrap(), a, "a={a} k={k}");
        // a >> k == floor(a / 2^k)
        let pow2 = BigInt::from_i64(2).pow(&k).unwrap();
        let floor_div = {
            let q = a.div(&pow2).unwrap();
            let r = a.rem(&pow2).unwrap();
            if r.is_neg() {
                q.sub(&BigInt::from_i64(1)).unwrap()
            } else {
                q
            }
        };
        assert_eq!(a.shr(&k).unwrap(), floor_div, "a={a} k={k}");
    }
}

#[test]
fn de_morgan_and_bit_identities() {
    let mut rng = XorShift(0x5555_AAAA_3333_CCCC);
    for _ in 0..CASES {
        let a = rng.big(10);
        let b = rng.big(10);
        let na = a.bitnot().unwrap();
        let nb = b.bitnot().unwrap();
        // ~(a & b) == ~a | ~b
        let lhs = a.bitand(&b).unwrap().bitnot().unwrap();
        assert_eq!(lhs, na.bitor(&nb).unwrap(), "a={a} b={b}");
        // ~(a | b) == ~a & ~b
        let lhs = a.bitor(&b).unwrap().bitnot().unwrap();
        assert_eq!(lhs, na.bitand(&nb).unwrap(), "a={a} b={b}");
        // a ^ b == (a | b) & ~(a & b)
        let x = a.bitxor(&b).unwrap();
        let y = a
            .bitor(&b)
            .unwrap()
            .bitand(&a.bitand(&b).unwrap().bitnot().unwrap())
            .unwrap();
        assert_eq!(x, y, "a={a} b={b}");
        // ~~a == a, and ~a == -a - 1
        assert_eq!(na.bitnot().unwrap(), a);
        assert_eq!(na, a.neg().unwrap().sub(&BigInt::from_i64(1)).unwrap());
    }
}

#[test]
fn comparison_is_a_total_order() {
    let mut rng = XorShift(0xFACE_FEED_0BAD_F00D);
    for _ in 0..CASES {
        let a = rng.big(6);
        let b = rng.big(6);
        let c = rng.big(6);
        // Antisymmetry and reflexivity.
        assert_eq!(a.cmp(&b), b.cmp(&a).reverse());
        assert_eq!(a.cmp(&a), Ordering::Equal);
        // Transitivity over a sorted triple.
        let mut v = [a, b, c];
        v.sort_by(|x, y| x.cmp(y));
        assert_ne!(v[0].cmp(&v[2]), Ordering::Greater);
        assert_ne!(v[0].cmp(&v[1]), Ordering::Greater);
        assert_ne!(v[1].cmp(&v[2]), Ordering::Greater);
    }
}

#[test]
fn agrees_with_i128() {
    let mut rng = XorShift(0x1357_9BDF_2468_ACE0);
    for _ in 0..CASES * 2 {
        let x = rng.i128();
        let y = rng.i128();
        let bx = BigInt::from_i128(x);
        let by = BigInt::from_i128(y);

        assert_eq!(bx.to_string_radix(10).unwrap(), x.to_string());
        assert_eq!(bx.cmp(&by), x.cmp(&y), "x={x} y={y}");
        assert_eq!(bx.bitand(&by).unwrap(), BigInt::from_i128(x & y));
        assert_eq!(bx.bitor(&by).unwrap(), BigInt::from_i128(x | y));
        assert_eq!(bx.bitxor(&by).unwrap(), BigInt::from_i128(x ^ y));
        assert_eq!(bx.bitnot().unwrap(), BigInt::from_i128(!x));
        assert_eq!(bx.to_i64_wrapping(), x as i64);
        assert_eq!(bx.to_u64_wrapping(), x as u64);
        assert_eq!(bx.to_f64(), x as f64, "x={x}");
        assert_eq!(bx.as_i64(), i64::try_from(x).ok());
        assert_eq!(bx.as_u64(), u64::try_from(x).ok());
        assert_eq!(bx.signum(), x.signum() as i32);

        if let Some(s) = x.checked_add(y) {
            assert_eq!(bx.add(&by).unwrap(), BigInt::from_i128(s));
        }
        if let Some(d) = x.checked_sub(y) {
            assert_eq!(bx.sub(&by).unwrap(), BigInt::from_i128(d));
        }
        if let Some(p) = x.checked_mul(y) {
            assert_eq!(bx.mul(&by).unwrap(), BigInt::from_i128(p), "x={x} y={y}");
        }
        if y != 0 {
            if let (Some(q), Some(r)) = (x.checked_div(y), x.checked_rem(y)) {
                assert_eq!(bx.div(&by).unwrap(), BigInt::from_i128(q), "x={x} y={y}");
                assert_eq!(bx.rem(&by).unwrap(), BigInt::from_i128(r), "x={x} y={y}");
            }
        } else {
            assert_eq!(bx.div(&by), Err(BigIntError::DivisionByZero));
        }
        // Shifts by small counts, arithmetic right shift.
        let k = rng.below(127);
        assert_eq!(
            bx.shr(&BigInt::from_u64(k)).unwrap(),
            BigInt::from_i128(x >> k),
            "x={x} k={k}"
        );
        if let Some(l) = x.checked_shl(k as u32) {
            if (l >> k) == x {
                assert_eq!(
                    bx.shl(&BigInt::from_u64(k)).unwrap(),
                    BigInt::from_i128(l),
                    "x={x} k={k}"
                );
            }
        }
        // asIntN / asUintN at 127 and 64 bits.
        let as_i = BigInt::as_int_n(64, &bx).unwrap();
        assert_eq!(as_i, BigInt::from_i64(x as i64));
        let as_u = BigInt::as_uint_n(64, &bx).unwrap();
        assert_eq!(as_u, BigInt::from_u64(x as u64));
    }
}

#[test]
fn agrees_with_u128() {
    let mut rng = XorShift(0x0F0F_F0F0_1234_5678);
    for _ in 0..CASES {
        let x = ((rng.next() as u128) << 64) | rng.next() as u128;
        let y = (rng.next() as u128) >> rng.below(64);
        let bx = BigInt::from_u128(x);
        let by = BigInt::from_u128(y);
        assert_eq!(bx.to_string_radix(16).unwrap(), format!("{x:x}"));
        assert_eq!(bx.to_string_radix(10).unwrap(), x.to_string());
        assert_eq!(bx.cmp(&by), x.cmp(&y));
        if let Some(s) = x.checked_add(y) {
            assert_eq!(bx.add(&by).unwrap(), BigInt::from_u128(s));
        }
        if let Some(d) = x.checked_sub(y) {
            assert_eq!(bx.sub(&by).unwrap(), BigInt::from_u128(d));
        }
        if let Some(p) = x.checked_mul(y) {
            assert_eq!(bx.mul(&by).unwrap(), BigInt::from_u128(p));
        }
        if let (Some(q), Some(r)) = (x.checked_div(y), x.checked_rem(y)) {
            assert_eq!(bx.div(&by).unwrap(), BigInt::from_u128(q));
            assert_eq!(bx.rem(&by).unwrap(), BigInt::from_u128(r));
        }
        assert_eq!(bx.bitand(&by).unwrap(), BigInt::from_u128(x & y));
        assert_eq!(bx.bitor(&by).unwrap(), BigInt::from_u128(x | y));
        assert_eq!(bx.bitxor(&by).unwrap(), BigInt::from_u128(x ^ y));
        assert_eq!(bx.to_f64(), x as f64, "x={x}");
        assert_eq!(bx.as_u64(), u64::try_from(x).ok());
        assert_eq!(bx.as_i64(), i64::try_from(x).ok());
        assert_eq!(bx.to_u64_wrapping(), x as u64);
        assert_eq!(bx.to_i64_wrapping(), x as i64);
    }
}

#[test]
fn never_panics_on_hostile_inputs() {
    // Huge shift counts, huge exponents, long and invalid strings: errors, not panics.
    let mut rng = XorShift(0xABCD_0000_1111_2222);
    let huge = BigInt::from_u128(u128::MAX);
    for _ in 0..CASES {
        let a = rng.big(8);
        let k = rng.big(4);
        let _ = a.shl(&k);
        let _ = a.shr(&k);
        let _ = a.pow(&k);
        let _ = a.pow(&huge);
        let _ = BigInt::as_int_n(rng.next(), &a);
        let _ = BigInt::as_uint_n(rng.next() >> rng.below(64), &a);
        let len = rng.below(40) as usize;
        let bytes: String = (0..len)
            .map(|_| ALPHABET[rng.below(ALPHABET.len() as u64) as usize] as char)
            .collect();
        for radix in [0u32, 1, 2, 10, 16, 36, 37] {
            let _ = BigInt::parse(&bytes, radix);
        }
        let _ = BigInt::parse_js_literal(&bytes);
    }
    assert_eq!(
        BigInt::from_u64(1)
            .shl(&BigInt::from_u64(MAX_BITS))
            .unwrap_err(),
        BigIntError::TooLarge
    );
    assert_eq!(
        BigInt::from_u64(1)
            .shl(&BigInt::from_u64(MAX_BITS - 1))
            .unwrap()
            .bit_length(),
        MAX_BITS
    );
    assert_eq!(
        BigInt::parse(&"f".repeat(MAX_BITS as usize / 4 + 2), 16).unwrap_err(),
        ParseError::TooLarge
    );
}

/// Runs `tests/fixtures/bigint/oracle.py` and returns the vector file it wrote under the OS temp
/// directory, or `None` (with a message) when `python3` is not installed.
fn vectors_path() -> Option<PathBuf> {
    let manifest = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let script = manifest.join("../../../tests/fixtures/bigint/oracle.py");
    let out =
        std::env::temp_dir().join(format!("webfold-bigint-vectors-{}.txt", std::process::id()));
    match Command::new("python3")
        .arg("-I")
        .arg(&script)
        .arg(&out)
        .output()
    {
        Ok(o) if o.status.success() => Some(out),
        Ok(o) => panic!(
            "oracle.py failed with {}: {}",
            o.status,
            String::from_utf8_lossy(&o.stderr)
        ),
        Err(e) => {
            eprintln!("SKIPPED bigint oracle test: python3 not available ({e})");
            None
        }
    }
}

/// Signed lowercase hex operand, e.g. `-1f`. The sign is handled here because
/// `BigInt::parse` accepts a sign only in radix 10.
fn int(tok: &str) -> BigInt {
    let (neg, digits) = match tok.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, tok),
    };
    let mag = BigInt::parse(digits, 16).unwrap_or_else(|e| panic!("bad operand {tok:?}: {e}"));
    if neg {
        mag.neg().expect("negation")
    } else {
        mag
    }
}

fn uint(tok: &str) -> u64 {
    tok.parse()
        .unwrap_or_else(|e| panic!("bad u64 {tok:?}: {e}"))
}

fn decode_string(tok: &str) -> String {
    let hex = tok.strip_prefix("s:").expect("string operand prefix");
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("hex byte"))
        .collect();
    String::from_utf8(bytes).expect("utf8")
}

/// Shortens long operands so a failure report stays readable.
fn clip(s: &str) -> String {
    if s.len() <= 160 {
        s.to_string()
    } else {
        format!("{}...({} chars)", &s[..160], s.len())
    }
}

fn err_name<E: std::fmt::Debug>(e: E) -> String {
    format!("ERR {e:?}")
}

fn ord_str(o: Option<Ordering>) -> String {
    match o {
        None => "NONE".to_string(),
        Some(Ordering::Less) => "-1".to_string(),
        Some(Ordering::Equal) => "0".to_string(),
        Some(Ordering::Greater) => "1".to_string(),
    }
}

fn hexs(r: Result<BigInt, BigIntError>) -> String {
    match r {
        Ok(v) => v.to_string_radix(16).unwrap(),
        Err(e) => err_name(e),
    }
}

/// Evaluates one vector line; returns the observed result string.
fn observe(op: &str, args: &[&str]) -> String {
    let a = |i: usize| int(args[i]);
    match op {
        "add" => hexs(a(0).add(&a(1))),
        "sub" => hexs(a(0).sub(&a(1))),
        "mul" => hexs(a(0).mul(&a(1))),
        "div" => hexs(a(0).div(&a(1))),
        "rem" => hexs(a(0).rem(&a(1))),
        "and" => hexs(a(0).bitand(&a(1))),
        "or" => hexs(a(0).bitor(&a(1))),
        "xor" => hexs(a(0).bitxor(&a(1))),
        "shl" => hexs(a(0).shl(&a(1))),
        "shr" => hexs(a(0).shr(&a(1))),
        "pow" => hexs(a(0).pow(&a(1))),
        "neg" => hexs(a(0).neg()),
        "not" => hexs(a(0).bitnot()),
        "bitlen" => a(0).bit_length().to_string(),
        "signum" => a(0).signum().to_string(),
        "wrap64" => a(0).to_i64_wrapping().to_string(),
        "wrapu64" => a(0).to_u64_wrapping().to_string(),
        "as_i64" => a(0).as_i64().map_or("NONE".to_string(), |v| v.to_string()),
        "as_u64" => a(0).as_u64().map_or("NONE".to_string(), |v| v.to_string()),
        "cmp" => ord_str(Some(a(0).cmp(&a(1)))),
        "cmpf64" => {
            let f = f64::from_bits(u64::from_str_radix(args[1], 16).expect("f64 bits"));
            ord_str(a(0).cmp_f64(f))
        }
        "eqf64" => {
            let f = f64::from_bits(u64::from_str_radix(args[1], 16).expect("f64 bits"));
            a(0).eq_f64(f).to_string()
        }
        "tostr" => {
            let radix = uint(args[0]) as u32;
            a(1).to_string_radix(radix).unwrap_or_else(err_name)
        }
        "parse" => {
            let radix = uint(args[0]) as u32;
            match BigInt::parse(&decode_string(args[1]), radix) {
                Ok(v) => v.to_string_radix(16).unwrap(),
                Err(e) => err_name(e),
            }
        }
        "parsejs" => match BigInt::parse_js_literal(&decode_string(args[0])) {
            Ok(v) => v.to_string_radix(16).unwrap(),
            Err(e) => err_name(e),
        },
        "fromf64" => {
            let f = f64::from_bits(u64::from_str_radix(args[0], 16).expect("f64 bits"));
            match BigInt::from_f64(f) {
                Some(v) => v.to_string_radix(16).unwrap(),
                None => "NONE".to_string(),
            }
        }
        "tof64" => format!("{:016x}", a(0).to_f64().to_bits()),
        other => panic!("unknown op {other}"),
    }
}

/// asIntN/asUintN take the bit count as a decimal or hex literal; the generator
/// writes the bit count with the same `int` encoding, so decode it here.
fn bits_arg(tok: &str) -> u64 {
    let v = int(tok);
    v.as_u64().expect("bit count fits u64")
}

fn observe_bits(op: &str, args: &[&str]) -> Option<String> {
    let bits = bits_arg(args[0]);
    let x = int(args[1]);
    let r = match op {
        "asintn" => BigInt::as_int_n(bits, &x),
        "asuintn" => BigInt::as_uint_n(bits, &x),
        _ => return None,
    };
    Some(match r {
        Ok(v) => v.to_string_radix(16).unwrap(),
        Err(e) => err_name(e),
    })
}

#[test]
fn oracle_vectors_match_python() {
    let Some(path) = vectors_path() else { return };
    let text = std::fs::read_to_string(&path).expect("read vectors");
    let _ = std::fs::remove_file(&path);

    let mut checked: BTreeMap<String, usize> = BTreeMap::new();
    let mut mismatches: Vec<String> = Vec::new();
    let mut total = 0usize;
    let mut slow: BTreeMap<String, f64> = BTreeMap::new();

    for line in text.lines() {
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        let (lhs, expected) = line.split_once(" => ").expect("line has => separator");
        let mut toks = lhs.split(' ');
        let op = toks.next().expect("op");
        let args: Vec<&str> = toks.collect();
        let started = std::time::Instant::now();
        let observed = match op {
            "asintn" | "asuintn" => observe_bits(op, &args).expect("bits op"),
            _ => observe(op, &args),
        };
        *slow.entry(op.to_string()).or_default() += started.elapsed().as_secs_f64();
        total += 1;
        *checked.entry(op.to_string()).or_default() += 1;
        if observed != expected {
            mismatches.push(format!(
                "{}\n    expected: {}\n    observed: {}",
                clip(lhs),
                clip(expected),
                clip(&observed)
            ));
        }
    }

    for (op, secs) in &slow {
        if *secs > 0.2 {
            println!("  time {op:10} {secs:.2}s");
        }
    }
    println!("oracle vectors checked: {total} (MAX_BITS = {MAX_BITS})");
    for (op, n) in &checked {
        println!("  {op:10} {n}");
    }
    if !mismatches.is_empty() {
        let shown: Vec<&String> = mismatches.iter().take(20).collect();
        let report = shown
            .iter()
            .map(|s| s.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        panic!(
            "{} of {total} oracle vectors mismatched; first {}:\n{report}",
            mismatches.len(),
            shown.len()
        );
    }
    assert!(
        total >= 20_000,
        "expected at least 20000 vectors, got {total}"
    );
}

#[test]
fn radix_outside_2_to_36_is_an_error() {
    // (1n).toString(1) and (1n).toString(37) are RangeErrors in JS; they must not fall back to base 10.
    for radix in [0u32, 1, 37, 100, u32::MAX] {
        assert_eq!(n(10).to_string_radix(radix), Err(BigIntError::InvalidRadix));
    }
    assert_eq!(n(10).to_string_radix(2).unwrap(), "1010");
    assert_eq!(n(10).to_string_radix(36).unwrap(), "a");
}

#[test]
fn invalid_radix_display() {
    assert_eq!(
        BigIntError::InvalidRadix.to_string(),
        "toString() radix must be between 2 and 36"
    );
}

#[test]
fn parse_js_literal_trims_all_js_whitespace() {
    // BigInt(" 12﻿") === 12n: U+FEFF and every White_Space / line terminator character are trimmed.
    assert_eq!(BigInt::parse_js_literal(" 12\u{feff}").unwrap(), n(12));
    assert_eq!(BigInt::parse_js_literal("\u{feff}12").unwrap(), n(12));
    assert_eq!(BigInt::parse_js_literal("\u{a0}12\u{a0}").unwrap(), n(12));
    assert_eq!(
        BigInt::parse_js_literal("\u{2028}\u{2029}-5\u{3000}").unwrap(),
        n(-5)
    );
    assert_eq!(
        BigInt::parse_js_literal("\u{2003}0x10\u{2009}").unwrap(),
        n(16)
    );
    assert_eq!(
        BigInt::parse_js_literal("\r\n\t\u{b}\u{c}7 ").unwrap(),
        n(7)
    );
    assert_eq!(BigInt::parse_js_literal("\u{feff}\u{a0}").unwrap(), n(0));
    // U+0085 (NEL) is White_Space in Unicode but not in ECMAScript: BigInt("\u0085" + "12") throws.
    assert!(BigInt::parse_js_literal("\u{85}12").is_err());
    assert!(BigInt::parse_js_literal("12\u{85}").is_err());
    // U+2028 and U+2029 are LineTerminators and are trimmed.
    assert_eq!(
        BigInt::parse_js_literal("\u{2028}12\u{2029}").unwrap(),
        n(12)
    );
    // Interior whitespace and U+200B (zero-width space, not White_Space) are still syntax errors.
    assert_eq!(
        BigInt::parse_js_literal("1\u{a0}2"),
        Err(ParseError::Syntax)
    );
    assert_eq!(
        BigInt::parse_js_literal("\u{200b}12"),
        Err(ParseError::Syntax)
    );
}

// ---------------------------------------------------------------------------
// Limb-kernel tests. These kernels are the functions `proof/extract_bigint` hands to Charon and
// `proof/bigint/` proves, so they are also checked directly here, against each other.
// ---------------------------------------------------------------------------

/// Random limb vector (possibly with trailing zero limbs) biased towards the digits that
/// exercise carries, borrows and the Knuth D add-back (`0`, `1`, `0x7fff_ffff`, `0x8000_0000`,
/// `0xffff_ffff`).
fn limbs(rng: &mut XorShift, max: u64) -> Vec<u32> {
    let len = rng.below(max + 1);
    (0..len)
        .map(|_| match rng.below(8) {
            0 => 0,
            1 => 1,
            2 => 0x7fff_ffff,
            3 => 0x8000_0000,
            4 | 5 => u32::MAX,
            _ => rng.next() as u32,
        })
        .collect()
}

#[test]
fn kernel_trim_and_cmp() {
    assert_eq!(trim(&[]), Vec::<u32>::new());
    assert_eq!(trim(&[0, 0]), Vec::<u32>::new());
    assert_eq!(trim(&[3, 0, 5, 0, 0]), vec![3, 0, 5]);
    assert_eq!(trimmed_len(&[0, 7, 0]), 2);
    let mut rng = XorShift(0x9e37_79b9_7f4a_7c15);
    for _ in 0..2000 {
        let a = limbs(&mut rng, 6);
        let b = limbs(&mut rng, 6);
        let want = BigInt::from_parts(false, a.clone()).cmp(&BigInt::from_parts(false, b.clone()));
        assert_eq!(cmp_mag(&a, &b), want);
        assert_eq!(cmp_mag(&a, &a), Ordering::Equal);
    }
}

#[test]
fn kernel_add_sub_are_inverse() {
    let mut rng = XorShift(0x1234_5678_9abc_def1);
    for _ in 0..3000 {
        let a = limbs(&mut rng, 40);
        let b = limbs(&mut rng, 40);
        let s = add_mag(&a, &b);
        assert_eq!(s, add_mag(&b, &a));
        assert_eq!(s.last().copied().unwrap_or(1) != 0, true);
        assert_eq!(sub_mag(&s, &b), trim(&a));
        assert_eq!(sub_mag(&s, &a), trim(&b));
        assert_eq!(add_mag_raw(&a, &b).len() >= a.len().max(b.len()), true);
    }
}

#[test]
fn kernel_karatsuba_equals_schoolbook() {
    let mut rng = XorShift(0x0bad_cafe_dead_beef);
    for _ in 0..300 {
        let a = limbs(&mut rng, 150);
        let b = limbs(&mut rng, 150);
        assert_eq!(mul_mag(&a, &b), mul_school(&a, &b));
    }
    // Operands well above the threshold on both sides, all-ones limbs (maximal carries).
    let a = vec![u32::MAX; 97];
    let b = vec![u32::MAX; 64];
    assert_eq!(mul_mag(&a, &b), mul_school(&a, &b));
}

#[test]
fn kernel_small_and_shift_kernels() {
    let mut rng = XorShift(0x5555_aaaa_1357_9bdf);
    for _ in 0..3000 {
        let a = limbs(&mut rng, 12);
        let d = (rng.next() as u32) | 1;
        let (q, r) = divrem_small(&a, d);
        assert!(r < d);
        assert_eq!(q.last().copied().unwrap_or(1) != 0, true);
        let back = mul_small_add(&q, d, r);
        assert_eq!(trim(&back), trim(&a));
        let s = (rng.below(32)) as u32;
        let k = rng.below(4) as usize;
        let left = shl_mag(&a, k, s);
        let by_mul = mul_school(&a, &shift_limbs(&[1u32 << s], k));
        assert_eq!(trim(&left), by_mul);
        let right = shr_mag(&left, k, s);
        assert_eq!(trim(&right), trim(&a));
    }
}

#[test]
fn kernel_divrem_mag_identity() {
    let mut rng = XorShift(0xfeed_face_cafe_f00d);
    let mut multi_limb = 0usize;
    for _ in 0..6000 {
        let a = limbs(&mut rng, 14);
        let b = limbs(&mut rng, 8);
        if trimmed_len(&b) == 0 {
            continue;
        }
        let (q, r) = divrem_mag(&a, &b);
        assert_eq!(cmp_mag(&r, &b), Ordering::Less);
        assert_eq!(add_mag(&mul_school(&q, &b), &r), trim(&a));
        assert_eq!(q.last().copied().unwrap_or(1) != 0, true);
        assert_eq!(r.last().copied().unwrap_or(1) != 0, true);
        if trimmed_len(&b) >= 2 && trimmed_len(&a) >= trimmed_len(&b) {
            multi_limb += 1;
        }
    }
    assert!(
        multi_limb > 500,
        "Knuth D path must be exercised, got {multi_limb}"
    );
}

#[test]
fn kernel_divrem_add_back_case() {
    // Knuth's classic add-back trigger: the first estimate is one too large.
    let b = vec![0, 0, 0x8000_0000];
    let a = vec![0, 0xffff_fffe, 0x8000_0000, 0x7fff_ffff];
    let (q, r) = divrem_mag(&a, &b);
    assert_eq!(cmp_mag(&r, &b), Ordering::Less);
    assert_eq!(add_mag(&mul_school(&q, &b), &r), trim(&a));
    let b = vec![u32::MAX, u32::MAX, u32::MAX];
    let a = vec![0, 0, 0, 1];
    let (q, r) = divrem_mag(&a, &b);
    assert_eq!(add_mag(&mul_school(&q, &b), &r), trim(&a));
}
