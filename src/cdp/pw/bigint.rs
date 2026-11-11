//! Arbitrary-precision integers with ECMAScript `BigInt` semantics.
//!
//! Std only, no `unsafe`, no panics on user input. Every operation returns a
//! value or an error ([`BigIntError`] for arithmetic, [`ParseError`] for text).
//! Division and remainder truncate toward zero, shifts right floor, and bit
//! operations use infinite two's complement, exactly as JavaScript does.
//!
//! Sizes are capped at [`MAX_BITS`]: Chrome's limit is 2^30 bits; ours is
//! 2^20 until a sub-quadratic multiply exists.

use std::cmp::Ordering;
use std::fmt;

/// Largest magnitude any operation may produce, in bits (2^20).
///
/// Chrome's limit is 2^30 bits; ours is 2^20 until a sub-quadratic multiply exists.
pub const MAX_BITS: u64 = 1 << 20;

/// Limb count (of the smaller operand) at which multiplication switches to Karatsuba.
const KARATSUBA_THRESHOLD: usize = 32;

const BASE: u64 = 1 << 32;
const DIGITS: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";

/// An arbitrary-precision integer.
///
/// Invariants: `mag` is little-endian `u32` limbs with no trailing zero limb,
/// zero has an empty `mag` and `neg == false`.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Default)]
pub struct BigInt {
    neg: bool,
    mag: Vec<u32>,
}

/// Arithmetic failures, each mapped to a JavaScript `RangeError`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BigIntError {
    /// JS `RangeError: Division by zero`.
    DivisionByZero,
    /// JS `RangeError: Maximum BigInt size exceeded`.
    TooLarge,
    /// JS `RangeError` for `x ** y` with `y < 0`.
    NegativeExponent,
    /// `to_string_radix` called with a radix outside 2..=36 (JS `RangeError: toString() radix must be between 2 and 36`).
    InvalidRadix,
}

impl fmt::Display for BigIntError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            BigIntError::DivisionByZero => "Division by zero",
            BigIntError::TooLarge => "Maximum BigInt size exceeded",
            BigIntError::NegativeExponent => "Exponent must be non-negative",
            BigIntError::InvalidRadix => "toString() radix must be between 2 and 36",
        })
    }
}

/// Text parsing failures.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParseError {
    /// Radix outside 2..=36.
    InvalidRadix,
    /// Not a valid integer in the given grammar (JS `SyntaxError`).
    Syntax,
    /// Value exceeds [`MAX_BITS`] (JS `RangeError`).
    TooLarge,
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ParseError::InvalidRadix => "invalid radix",
            ParseError::Syntax => "Cannot convert to BigInt",
            ParseError::TooLarge => "Maximum BigInt size exceeded",
        })
    }
}

// ---------------------------------------------------------------------------
// Magnitude helpers (little-endian u32 limbs).
// ---------------------------------------------------------------------------

fn trim(v: &mut Vec<u32>) {
    while v.last() == Some(&0) {
        v.pop();
    }
}

fn trimmed(v: &[u32]) -> &[u32] {
    let mut n = v.len();
    while n > 0 && v[n - 1] == 0 {
        n -= 1;
    }
    &v[..n]
}

fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    let a = trimmed(a);
    let b = trimmed(b);
    a.len().cmp(&b.len()).then_with(|| {
        for (x, y) in a.iter().rev().zip(b.iter().rev()) {
            match x.cmp(y) {
                Ordering::Equal => {}
                other => return other,
            }
        }
        Ordering::Equal
    })
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let (long, short) = if a.len() >= b.len() { (a, b) } else { (b, a) };
    let mut out = Vec::with_capacity(long.len() + 1);
    let mut carry = 0u64;
    for (i, &x) in long.iter().enumerate() {
        let y = short.get(i).copied().unwrap_or(0);
        let s = x as u64 + y as u64 + carry;
        out.push(s as u32);
        carry = s >> 32;
    }
    if carry != 0 {
        out.push(carry as u32);
    }
    trim(&mut out);
    out
}

/// `a - b` for `|a| >= |b|`. Callers guarantee the ordering.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = Vec::with_capacity(a.len());
    let mut borrow = 0i64;
    for (i, &x) in a.iter().enumerate() {
        let y = b.get(i).copied().unwrap_or(0) as i64;
        let mut d = x as i64 - y - borrow;
        if d < 0 {
            d += 1i64 << 32;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out.push(d as u32);
    }
    trim(&mut out);
    out
}

/// Adds `x << (32 * offset)` into `out`, propagating carries.
fn add_into(out: &mut [u32], x: &[u32], offset: usize) {
    let mut carry = 0u64;
    let mut i = 0usize;
    while i < x.len() || carry != 0 {
        let idx = offset + i;
        if idx >= out.len() {
            break;
        }
        let t = out[idx] as u64 + x.get(i).copied().unwrap_or(0) as u64 + carry;
        out[idx] = t as u32;
        carry = t >> 32;
        i += 1;
    }
}

fn mul_school(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = vec![0u32; a.len() + b.len()];
    for (i, &x) in a.iter().enumerate() {
        if x == 0 {
            continue;
        }
        let mut carry = 0u64;
        for (j, &y) in b.iter().enumerate() {
            let t = x as u64 * y as u64 + out[i + j] as u64 + carry;
            out[i + j] = t as u32;
            carry = t >> 32;
        }
        out[i + b.len()] = carry as u32;
    }
    trim(&mut out);
    out
}

fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    let a = trimmed(a);
    let b = trimmed(b);
    if a.is_empty() || b.is_empty() {
        return Vec::new();
    }
    if a.len().min(b.len()) < KARATSUBA_THRESHOLD {
        return mul_school(a, b);
    }
    let m = a.len().max(b.len()) / 2;
    let (a0, a1) = a.split_at(m.min(a.len()));
    let (b0, b1) = b.split_at(m.min(b.len()));
    let z0 = mul_mag(a0, b0);
    let z2 = mul_mag(a1, b1);
    let z1_full = mul_mag(&add_mag(a0, a1), &add_mag(b0, b1));
    let z1 = sub_mag(&sub_mag(&z1_full, &z0), &z2);
    let mut out = vec![0u32; a.len() + b.len() + 1];
    add_into(&mut out, &z0, 0);
    add_into(&mut out, &z1, m);
    add_into(&mut out, &z2, 2 * m);
    trim(&mut out);
    out
}

/// Shifts left by `s` bits (`s < 32`); the result has one extra limb.
fn shl_limbs(x: &[u32], s: u32) -> Vec<u32> {
    let mut out = vec![0u32; x.len() + 1];
    let mut carry = 0u32;
    for (i, &limb) in x.iter().enumerate() {
        let t = (limb as u64) << s;
        out[i] = t as u32 | carry;
        carry = (t >> 32) as u32;
    }
    out[x.len()] = carry;
    out
}

/// Shifts right by `s` bits (`s < 32`); the result has the same length.
fn shr_limbs(x: &[u32], s: u32) -> Vec<u32> {
    (0..x.len())
        .map(|i| {
            let hi = x.get(i + 1).copied().unwrap_or(0) as u64;
            (((x[i] as u64) >> s) | (hi << (32 - s))) as u32
        })
        .collect()
}

/// Divides `v` in place by `d`, returning the remainder. `v` stays trimmed.
fn div_small_in_place(v: &mut Vec<u32>, d: u32) -> u32 {
    if d == 0 {
        return 0;
    }
    let d = d as u64;
    let mut rem = 0u64;
    for limb in v.iter_mut().rev() {
        let cur = (rem << 32) | *limb as u64;
        *limb = (cur / d) as u32;
        rem = cur % d;
    }
    trim(v);
    rem as u32
}

/// Knuth algorithm D. Returns `(quotient, remainder)` of magnitudes.
/// `b == 0` is never passed in; it returns `(0, a)` defensively.
#[allow(clippy::needless_range_loop)]
fn divrem_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let a = trimmed(a);
    let b = trimmed(b);
    if b.is_empty() || cmp_mag(a, b) == Ordering::Less {
        return (Vec::new(), a.to_vec());
    }
    if b.len() == 1 {
        let mut q = a.to_vec();
        let r = div_small_in_place(&mut q, b[0]);
        let r = if r == 0 { Vec::new() } else { vec![r] };
        return (q, r);
    }
    let s = b[b.len() - 1].leading_zeros();
    let mut v = shl_limbs(b, s);
    trim(&mut v);
    let n = v.len();
    let mut u = shl_limbs(a, s);
    let m = a.len() - n;
    let mut q = vec![0u32; m + 1];
    let vn1 = v[n - 1] as u64;
    let vn2 = v[n - 2] as u64;
    for j in (0..=m).rev() {
        let num = ((u[j + n] as u64) << 32) | u[j + n - 1] as u64;
        let mut qhat = num / vn1;
        let mut rhat = num % vn1;
        while qhat >= BASE || qhat * vn2 > ((rhat << 32) | u[j + n - 2] as u64) {
            qhat -= 1;
            rhat += vn1;
            if rhat >= BASE {
                break;
            }
        }
        // Multiply and subtract qhat * v from u[j..=j+n].
        let mut borrow = 0i64;
        let mut carry = 0u64;
        for i in 0..n {
            let p = qhat * v[i] as u64 + carry;
            carry = p >> 32;
            let t = u[i + j] as i64 - (p & 0xffff_ffff) as i64 - borrow;
            u[i + j] = t as u32;
            borrow = i64::from(t < 0);
        }
        let t = u[j + n] as i64 - carry as i64 - borrow;
        u[j + n] = t as u32;
        if t < 0 {
            // Add back: qhat was one too large.
            qhat -= 1;
            let mut c = 0u64;
            for i in 0..n {
                let sum = u[i + j] as u64 + v[i] as u64 + c;
                u[i + j] = sum as u32;
                c = sum >> 32;
            }
            u[j + n] = (u[j + n] as u64 + c) as u32;
        }
        q[j] = qhat as u32;
    }
    let mut r = shr_limbs(&u[..n], s);
    trim(&mut r);
    trim(&mut q);
    (q, r)
}

/// Bits of `mag` at positions `pos..pos+64`, as a little-endian u64.
fn take64(mag: &[u32], pos: u64) -> u64 {
    let li = (pos / 32) as usize;
    let bi = (pos % 32) as u32;
    let mut acc: u128 = 0;
    for k in 0..4 {
        acc |= (mag.get(li + k).copied().unwrap_or(0) as u128) << (32 * k);
    }
    ((acc >> bi) & u64::MAX as u128) as u64
}

/// True when any bit of `mag` below position `n` is set.
fn lost_bits(mag: &[u32], n: u64) -> bool {
    let limbs = (n / 32) as usize;
    let bits = (n % 32) as u32;
    if mag[..limbs.min(mag.len())].iter().any(|&x| x != 0) {
        return true;
    }
    match mag.get(limbs) {
        Some(&x) => x & ((1u32 << bits) - 1) != 0,
        None => false,
    }
}

/// `2^bits - 1`, built directly so that `bits == MAX_BITS` is allowed.
fn low_ones(bits: u64) -> Result<BigInt, BigIntError> {
    if bits > MAX_BITS {
        return Err(BigIntError::TooLarge);
    }
    let limbs = (bits / 32) as usize;
    let rem = (bits % 32) as u32;
    let mut mag = vec![u32::MAX; limbs];
    if rem != 0 {
        mag.push((1u32 << rem) - 1);
    }
    Ok(BigInt::from_parts(false, mag))
}

/// Largest `k` with `radix^k <= u32::MAX`, and `radix^k`.
fn chunk_for(radix: u32) -> (u32, usize) {
    let mut k = 0usize;
    let mut p: u64 = 1;
    while p * radix as u64 <= u32::MAX as u64 {
        p *= radix as u64;
        k += 1;
    }
    (p as u32, k)
}

fn digit_value(b: u8, radix: u32) -> Option<u32> {
    let d = match b {
        b'0'..=b'9' => (b - b'0') as u32,
        b'a'..=b'z' => (b - b'a') as u32 + 10,
        b'A'..=b'Z' => (b - b'A') as u32 + 10,
        _ => return None,
    };
    (d < radix).then_some(d)
}

fn mul_small_add(v: &mut Vec<u32>, m: u32, add: u32) {
    let mut carry = add as u64;
    for x in v.iter_mut() {
        let t = *x as u64 * m as u64 + carry;
        *x = t as u32;
        carry = t >> 32;
    }
    if carry != 0 {
        v.push(carry as u32);
    }
}

// ---------------------------------------------------------------------------
// Public API.
// ---------------------------------------------------------------------------

impl BigInt {
    fn from_parts(neg: bool, mut mag: Vec<u32>) -> BigInt {
        trim(&mut mag);
        let neg = neg && !mag.is_empty();
        BigInt { neg, mag }
    }

    /// Returns `r` if it is within [`MAX_BITS`], else `TooLarge`.
    fn bounded(r: BigInt) -> Result<BigInt, BigIntError> {
        if r.bit_length() > MAX_BITS {
            Err(BigIntError::TooLarge)
        } else {
            Ok(r)
        }
    }

    /// The value 0.
    pub fn zero() -> BigInt {
        BigInt::default()
    }

    /// Exact conversion from `i64`.
    pub fn from_i64(v: i64) -> BigInt {
        BigInt::from_parts(v < 0, BigInt::from_u64(v.unsigned_abs()).mag)
    }

    /// Exact conversion from `u64`.
    pub fn from_u64(v: u64) -> BigInt {
        BigInt::from_parts(false, vec![v as u32, (v >> 32) as u32])
    }

    /// Exact conversion from `i128`.
    pub fn from_i128(v: i128) -> BigInt {
        BigInt::from_parts(v < 0, BigInt::from_u128(v.unsigned_abs()).mag)
    }

    /// Exact conversion from `u128`.
    pub fn from_u128(v: u128) -> BigInt {
        let mag = (0..4u32).map(|i| (v >> (32 * i)) as u32).collect();
        BigInt::from_parts(false, mag)
    }

    /// Exact conversion from an `f64`, as JS `BigInt(f)`.
    ///
    /// Returns `None` for NaN, infinities and non-integral values.
    pub fn from_f64(f: f64) -> Option<BigInt> {
        if !f.is_finite() || f.trunc() != f {
            return None;
        }
        if f == 0.0 {
            return Some(BigInt::zero());
        }
        let bits = f.to_bits();
        let neg = bits >> 63 == 1;
        let exp = ((bits >> 52) & 0x7ff) as i64;
        let frac = bits & ((1u64 << 52) - 1);
        let (mant, e) = if exp == 0 {
            (frac, -1074i64)
        } else {
            (frac | (1u64 << 52), exp - 1075)
        };
        let m = BigInt::from_u64(mant);
        // Integral, so a right shift drops only zero bits.
        let r = if e >= 0 {
            m.shl_u64(e as u64).ok()?
        } else {
            m.shr_u64(e.unsigned_abs())
        };
        Some(BigInt::from_parts(neg, r.mag))
    }

    /// Parses digits in `radix` (2..=36, case-insensitive). A leading `+` or
    /// `-` is accepted only for radix 10, as in JS `BigInt("-5")`.
    pub fn parse(s: &str, radix: u32) -> Result<BigInt, ParseError> {
        if !(2..=36).contains(&radix) {
            return Err(ParseError::InvalidRadix);
        }
        let (neg, digits) = match s.as_bytes().first() {
            Some(b'-') if radix == 10 => (true, &s[1..]),
            Some(b'+') if radix == 10 => (false, &s[1..]),
            _ => (false, s),
        };
        if digits.is_empty() {
            return Err(ParseError::Syntax);
        }
        let all = digits.as_bytes();
        // Validate every digit first (linear), so bad input is always a SyntaxError.
        if all.iter().any(|&b| digit_value(b, radix).is_none()) {
            return Err(ParseError::Syntax);
        }
        // Leading zeros do not change the value; drop them before the size bound.
        let start = all.iter().position(|&b| b != b'0').unwrap_or(all.len());
        let bytes = &all[start..];
        // n significant digits give a value of at least radix^(n-1), so bail out
        // before the quadratic conversion when that alone exceeds MAX_BITS.
        if bytes.len() > 1
            && (bytes.len() - 1) as f64 * (radix as f64).log2() >= MAX_BITS as f64 + 1.0
        {
            return Err(ParseError::TooLarge);
        }
        let (chunk, k) = chunk_for(radix);
        let first = match bytes.len() % k {
            0 => k,
            r => r,
        };
        let mut mag: Vec<u32> = Vec::new();
        let mut pos = 0usize;
        let mut take = first;
        while pos < bytes.len() {
            let group = bytes.get(pos..pos + take).ok_or(ParseError::Syntax)?;
            let mut val = 0u32;
            let mut scale = 1u32;
            for &b in group {
                let d = digit_value(b, radix).ok_or(ParseError::Syntax)?;
                val = val * radix + d;
                scale *= radix;
            }
            debug_assert!(scale <= chunk);
            mul_small_add(&mut mag, scale, val);
            if mag.len() as u64 * 32 > MAX_BITS + 32 {
                return Err(ParseError::TooLarge);
            }
            pos += take;
            take = k;
        }
        trim(&mut mag);
        let r = BigInt::from_parts(neg, mag);
        if r.bit_length() > MAX_BITS {
            return Err(ParseError::TooLarge);
        }
        Ok(r)
    }

    /// Parses the StringToBigInt grammar used by JS `BigInt(string)`:
    /// surrounding whitespace and line terminators are trimmed (Unicode `White_Space` per
    /// `char::is_whitespace`, plus U+FEFF), the empty string is 0, `0x`,
    /// `0o` and `0b` prefixes are accepted, and decimal takes an optional sign.
    /// No `n` suffix, underscores, fractions or exponents.
    pub fn parse_js_literal(s: &str) -> Result<BigInt, ParseError> {
        // ECMAScript WhiteSpace and LineTerminator: Unicode White_Space except U+0085 (NEL), plus U+FEFF.
        let t = s.trim_matches(|c: char| (c.is_whitespace() && c != '\u{85}') || c == '\u{feff}');
        if t.is_empty() {
            return Ok(BigInt::zero());
        }
        let b = t.as_bytes();
        if b.len() > 2 && b[0] == b'0' {
            let radix = match b[1] {
                b'x' | b'X' => 16,
                b'o' | b'O' => 8,
                b'b' | b'B' => 2,
                _ => 0,
            };
            if radix != 0 {
                return BigInt::parse(&t[2..], radix);
            }
        }
        BigInt::parse(t, 10)
    }

    /// Formats in `radix` (2..=36) with lowercase digits and a leading `-` if negative.
    /// A radix outside 2..=36 is `Err(BigIntError::InvalidRadix)`.
    pub fn to_string_radix(&self, radix: u32) -> Result<String, BigIntError> {
        if !(2..=36).contains(&radix) {
            return Err(BigIntError::InvalidRadix);
        }
        Ok(self.format_radix(radix))
    }

    /// `to_string_radix` for a radix already known to be in 2..=36.
    fn format_radix(&self, radix: u32) -> String {
        if self.is_zero() {
            return "0".to_string();
        }
        if radix.is_power_of_two() {
            // Linear: read each digit's bits directly, most significant first.
            let per = radix.trailing_zeros() as u64;
            let count = self.bit_length().div_ceil(per);
            let mut out: Vec<u8> = Vec::with_capacity(count as usize + 1);
            if self.neg {
                out.push(b'-');
            }
            for d in (0..count).rev() {
                let v = take64(&self.mag, d * per) & ((1u64 << per) - 1);
                out.push(DIGITS[v as usize]);
            }
            return String::from_utf8(out).unwrap_or_default();
        }
        let (chunk, k) = chunk_for(radix);
        let mut mag = self.mag.clone();
        let mut groups: Vec<u32> = Vec::new();
        while !mag.is_empty() {
            groups.push(div_small_in_place(&mut mag, chunk));
        }
        let mut digits: Vec<u8> = Vec::with_capacity(groups.len() * k + 1);
        if self.neg {
            digits.push(b'-');
        }
        let mut group_digits: Vec<u8> = Vec::with_capacity(k);
        for (idx, &g) in groups.iter().rev().enumerate() {
            group_digits.clear();
            let mut x = g;
            for _ in 0..k {
                group_digits.push(DIGITS[(x % radix) as usize]);
                x /= radix;
            }
            group_digits.reverse();
            if idx == 0 {
                // Strip padding from the most significant group (it is nonzero).
                let start = group_digits.iter().position(|&c| c != b'0').unwrap_or(0);
                digits.extend_from_slice(&group_digits[start..]);
            } else {
                digits.extend_from_slice(&group_digits);
            }
        }
        // ASCII by construction.
        String::from_utf8(digits).unwrap_or_default()
    }

    /// Nearest `f64` (ties to even); `±infinity` when out of range. Matches JS `Number(x)`.
    pub fn to_f64(&self) -> f64 {
        let bl = self.bit_length();
        if bl == 0 {
            return 0.0;
        }
        let v = if bl > 1024 {
            f64::INFINITY
        } else {
            // Top 64 bits with the leading one at bit 63, plus a sticky flag.
            let (top, sticky) = if bl >= 64 {
                (take64(&self.mag, bl - 64), lost_bits(&self.mag, bl - 64))
            } else {
                (take64(&self.mag, 0) << (64 - bl), false)
            };
            let mut m = top >> 11;
            let rem = top & 0x7ff;
            let half = 0x400;
            if rem > half || (rem == half && (sticky || m & 1 == 1)) {
                m += 1;
            }
            let e = bl as i64 - 53;
            let scale = f64::from_bits(((e + 1023) as u64) << 52);
            m as f64 * scale
        };
        if self.neg {
            -v
        } else {
            v
        }
    }

    /// `BigInt.asIntN` input for 64 bits: two's-complement low 64 bits as `i64`.
    pub fn to_i64_wrapping(&self) -> i64 {
        self.to_u64_wrapping() as i64
    }

    /// `BigInt.asUintN` input for 64 bits: two's-complement low 64 bits as `u64`.
    pub fn to_u64_wrapping(&self) -> u64 {
        let low = take64(&self.mag, 0);
        if self.neg {
            low.wrapping_neg()
        } else {
            low
        }
    }

    /// The value as `i64`, or `None` when out of range.
    pub fn as_i64(&self) -> Option<i64> {
        if self.bit_length() > 64 {
            return None;
        }
        let m = take64(&self.mag, 0);
        if self.neg {
            (m <= 1u64 << 63).then(|| (m as i64).wrapping_neg())
        } else {
            i64::try_from(m).ok()
        }
    }

    /// The value as `u64`, or `None` when negative or out of range.
    pub fn as_u64(&self) -> Option<u64> {
        if self.neg || self.bit_length() > 64 {
            None
        } else {
            Some(take64(&self.mag, 0))
        }
    }

    /// Number of bits in the magnitude (0 for zero).
    pub fn bit_length(&self) -> u64 {
        match self.mag.last() {
            None => 0,
            Some(&top) => (self.mag.len() as u64 - 1) * 32 + (32 - top.leading_zeros()) as u64,
        }
    }

    /// True for zero.
    pub fn is_zero(&self) -> bool {
        self.mag.is_empty()
    }

    /// True for strictly negative values.
    pub fn is_neg(&self) -> bool {
        self.neg
    }

    /// -1, 0 or 1.
    pub fn signum(&self) -> i32 {
        if self.is_zero() {
            0
        } else if self.neg {
            -1
        } else {
            1
        }
    }

    /// Magnitude as `u64` if it fits in 64 bits.
    fn small_magnitude(&self) -> Option<u64> {
        if self.bit_length() <= 64 {
            Some(take64(&self.mag, 0))
        } else {
            None
        }
    }

    fn add_signed(an: bool, am: &[u32], bn: bool, bm: &[u32]) -> Result<BigInt, BigIntError> {
        let r = if an == bn {
            BigInt::from_parts(an, add_mag(am, bm))
        } else if cmp_mag(am, bm) == Ordering::Less {
            BigInt::from_parts(bn, sub_mag(bm, am))
        } else {
            BigInt::from_parts(an, sub_mag(am, bm))
        };
        BigInt::bounded(r)
    }

    /// `self + other`.
    pub fn add(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        BigInt::add_signed(self.neg, &self.mag, other.neg, &other.mag)
    }

    /// `self - other`.
    pub fn sub(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        BigInt::add_signed(self.neg, &self.mag, !other.neg, &other.mag)
    }

    /// `self * other`.
    pub fn mul(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        if self.bit_length().saturating_add(other.bit_length()) > MAX_BITS + 1 {
            return Err(BigIntError::TooLarge);
        }
        let mag = mul_mag(&self.mag, &other.mag);
        BigInt::bounded(BigInt::from_parts(self.neg != other.neg, mag))
    }

    /// `self / other`, truncated toward zero.
    pub fn div(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        if other.is_zero() {
            return Err(BigIntError::DivisionByZero);
        }
        let (q, _) = divrem_mag(&self.mag, &other.mag);
        Ok(BigInt::from_parts(self.neg != other.neg, q))
    }

    /// `self % other`; the sign follows the dividend.
    pub fn rem(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        if other.is_zero() {
            return Err(BigIntError::DivisionByZero);
        }
        let (_, r) = divrem_mag(&self.mag, &other.mag);
        Ok(BigInt::from_parts(self.neg, r))
    }

    /// `-self`.
    pub fn neg(&self) -> Result<BigInt, BigIntError> {
        Ok(BigInt::from_parts(!self.neg, self.mag.clone()))
    }

    /// `self ** exp`. `0n ** 0n` is 1. A negative exponent or a result over
    /// [`MAX_BITS`] is an error. The size check runs before any large work.
    pub fn pow(&self, exp: &BigInt) -> Result<BigInt, BigIntError> {
        if exp.neg {
            return Err(BigIntError::NegativeExponent);
        }
        if exp.is_zero() {
            return Ok(BigInt::from_i64(1));
        }
        if self.is_zero() {
            return Ok(BigInt::zero());
        }
        let odd = exp.mag[0] & 1 == 1;
        if self.mag.as_slice() == [1] {
            return Ok(BigInt::from_i64(if self.neg && odd { -1 } else { 1 }));
        }
        // |self| >= 2 from here on, so the result has more than exp bits.
        let e = match exp.small_magnitude() {
            Some(e) if e <= MAX_BITS => e,
            _ => return Err(BigIntError::TooLarge),
        };
        let bl = self.bit_length();
        // Result has at least (bl - 1) * e + 1 bits.
        if (bl - 1).saturating_mul(e) >= MAX_BITS {
            return Err(BigIntError::TooLarge);
        }
        if self.mag.as_slice() == [2] {
            let p = BigInt::from_i64(1).shl_u64(e)?;
            return Ok(BigInt::from_parts(self.neg && odd, p.mag));
        }
        let mut result = BigInt::from_i64(1);
        let mut base = self.clone();
        let mut e = e;
        loop {
            if e & 1 == 1 {
                result = result.mul(&base)?;
            }
            e >>= 1;
            if e == 0 {
                break;
            }
            base = base.mul(&base)?;
        }
        Ok(result)
    }

    /// `self << n`, or `self >> -n` for negative `n`.
    pub fn shl(&self, n: &BigInt) -> Result<BigInt, BigIntError> {
        match (n.neg, n.small_magnitude()) {
            (false, Some(k)) => self.shl_u64(k),
            (true, Some(k)) => Ok(self.shr_u64(k)),
            (false, None) => {
                if self.is_zero() {
                    Ok(BigInt::zero())
                } else {
                    Err(BigIntError::TooLarge)
                }
            }
            (true, None) => Ok(self.shr_u64(u64::MAX)),
        }
    }

    /// `self >> n` (arithmetic: floors toward negative infinity), or `self << -n`.
    pub fn shr(&self, n: &BigInt) -> Result<BigInt, BigIntError> {
        match (n.neg, n.small_magnitude()) {
            (false, Some(k)) => Ok(self.shr_u64(k)),
            (true, Some(k)) => self.shl_u64(k),
            (false, None) => Ok(self.shr_u64(u64::MAX)),
            (true, None) => {
                if self.is_zero() {
                    Ok(BigInt::zero())
                } else {
                    Err(BigIntError::TooLarge)
                }
            }
        }
    }

    fn shl_u64(&self, n: u64) -> Result<BigInt, BigIntError> {
        if self.is_zero() {
            return Ok(BigInt::zero());
        }
        if self.bit_length().saturating_add(n) > MAX_BITS {
            return Err(BigIntError::TooLarge);
        }
        let limbs = (n / 32) as usize;
        let bits = (n % 32) as u32;
        let mut out = vec![0u32; limbs];
        out.extend(shl_limbs(&self.mag, bits));
        Ok(BigInt::from_parts(self.neg, out))
    }

    fn shr_u64(&self, n: u64) -> BigInt {
        if self.is_zero() {
            return BigInt::zero();
        }
        if n >= self.bit_length() {
            return if self.neg {
                BigInt::from_i64(-1)
            } else {
                BigInt::zero()
            };
        }
        let limbs = (n / 32) as usize;
        let bits = (n % 32) as u32;
        // n < bit_length, so limbs < mag.len().
        let mut mag = shr_limbs(&self.mag[limbs..], bits);
        if self.neg && lost_bits(&self.mag, n) {
            // Floor for negatives: round the magnitude up.
            mag = add_mag(&mag, &[1]);
        }
        BigInt::from_parts(self.neg, mag)
    }

    /// Two's complement of `self` over `len` limbs (`len` must exceed `mag.len()`).
    fn twos(&self, len: usize) -> Vec<u32> {
        let mut v = if self.neg {
            sub_mag(&self.mag, &[1])
        } else {
            self.mag.clone()
        };
        v.resize(len, 0);
        if self.neg {
            for x in v.iter_mut() {
                *x = !*x;
            }
        }
        v
    }

    fn from_twos(mut v: Vec<u32>) -> BigInt {
        let neg = v.last().is_some_and(|&top| top & 0x8000_0000 != 0);
        if neg {
            for x in v.iter_mut() {
                *x = !*x;
            }
            BigInt::from_parts(true, add_mag(&v, &[1]))
        } else {
            BigInt::from_parts(false, v)
        }
    }

    fn bitwise(&self, other: &BigInt, f: impl Fn(u32, u32) -> u32) -> Result<BigInt, BigIntError> {
        let len = self.mag.len().max(other.mag.len()) + 1;
        let a = self.twos(len);
        let b = other.twos(len);
        let v = a.iter().zip(b.iter()).map(|(&x, &y)| f(x, y)).collect();
        BigInt::bounded(BigInt::from_twos(v))
    }

    /// Bitwise AND with infinite two's complement (`-5n & 3n === 3n`).
    pub fn bitand(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        self.bitwise(other, |x, y| x & y)
    }

    /// Bitwise OR with infinite two's complement (`-5n | 3n === -5n`).
    pub fn bitor(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        self.bitwise(other, |x, y| x | y)
    }

    /// Bitwise XOR with infinite two's complement.
    pub fn bitxor(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        self.bitwise(other, |x, y| x ^ y)
    }

    /// Bitwise NOT, `-self - 1` (`~5n === -6n`).
    pub fn bitnot(&self) -> Result<BigInt, BigIntError> {
        self.neg()?.sub(&BigInt::from_i64(1))
    }

    /// `BigInt.asIntN(bits, x)`: `x` wrapped into a signed `bits`-bit range.
    ///
    /// Never fails: when `bits` exceeds the bit length of `x`, the result is `x`.
    pub fn as_int_n(bits: u64, x: &BigInt) -> Result<BigInt, BigIntError> {
        if bits == 0 {
            return Ok(BigInt::zero());
        }
        if bits > x.bit_length() {
            return Ok(x.clone());
        }
        // bits <= bit_length(x) <= MAX_BITS here.
        let mask = low_ones(bits)?;
        let m = x.bitand(&mask)?;
        if m.bit_length() == bits {
            // m - 2^bits == -((mask - m) + 1), which needs only `bits` bits.
            let mag = mask.sub(&m)?.add(&BigInt::from_i64(1))?;
            mag.neg()
        } else {
            Ok(m)
        }
    }

    /// `BigInt.asUintN(bits, x)`: `x` wrapped into an unsigned `bits`-bit range.
    ///
    /// A negative `x` with `bits > MAX_BITS` gives `TooLarge`, since the result has `bits` bits.
    pub fn as_uint_n(bits: u64, x: &BigInt) -> Result<BigInt, BigIntError> {
        if bits == 0 {
            return Ok(BigInt::zero());
        }
        if !x.neg && bits > x.bit_length() {
            return Ok(x.clone());
        }
        let mask = low_ones(bits)?;
        x.bitand(&mask)
    }

    /// Exact ordering of two integers.
    #[allow(clippy::should_implement_trait)]
    pub fn cmp(&self, other: &BigInt) -> Ordering {
        match (self.neg, other.neg) {
            (false, true) => Ordering::Greater,
            (true, false) => Ordering::Less,
            (false, false) => cmp_mag(&self.mag, &other.mag),
            (true, true) => cmp_mag(&other.mag, &self.mag),
        }
    }

    /// Exact comparison with an `f64`, as JS `<`, `>` and `==` do.
    ///
    /// `None` when `f` is NaN. Infinities compare beyond every integer.
    pub fn cmp_f64(&self, f: f64) -> Option<Ordering> {
        if f.is_nan() {
            return None;
        }
        if f == f64::INFINITY {
            return Some(Ordering::Less);
        }
        if f == f64::NEG_INFINITY {
            return Some(Ordering::Greater);
        }
        let fl = f.floor();
        let floor = BigInt::from_f64(fl)?;
        Some(match self.cmp(&floor) {
            Ordering::Equal => {
                if f > fl {
                    Ordering::Less
                } else {
                    Ordering::Equal
                }
            }
            other => other,
        })
    }

    /// Exact equality with an `f64` (false for NaN and for fractional values).
    pub fn eq_f64(&self, f: f64) -> bool {
        self.cmp_f64(f) == Some(Ordering::Equal)
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.format_radix(10))
    }
}

#[cfg(test)]
#[path = "bigint_tests.rs"]
mod tests;
