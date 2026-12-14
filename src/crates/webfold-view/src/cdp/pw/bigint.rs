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

const BASE: u64 = 4_294_967_296; // 2^32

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
            BigIntError::NegativeExponent => "Exponent must be positive",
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

// The kernels below are written as small pure functions over `&[u32]` / `Vec<u32>` with index
// loops and no iterator adaptors or closures. That shape is deliberate: `proof/extract_bigint`
// includes this very file, Charon/Aeneas translate it to Lean, and `proof/bigint/` proves the
// kernels against `val a = sum a[i] * 2^(32 i)`. See `proof/BIGINT-PROOF-STATUS.md`.

/// Number of limbs of `v` once trailing zero limbs are dropped.
fn trimmed_len(v: &[u32]) -> usize {
    let mut n = v.len();
    while n > 0 && v[n - 1] == 0 {
        n -= 1;
    }
    n
}

/// Copy of `v` without trailing zero limbs.
fn trim(v: &[u32]) -> Vec<u32> {
    let n = trimmed_len(v);
    let mut out: Vec<u32> = Vec::new();
    let mut i = 0usize;
    while i < n {
        out.push(v[i]);
        i += 1;
    }
    out
}

/// Limb `i` of `a`, reading zero past the end.
fn limb(a: &[u32], i: usize) -> u32 {
    if i < a.len() {
        a[i]
    } else {
        0
    }
}

/// `n` zero limbs.
fn zeros(n: usize) -> Vec<u32> {
    vec![0u32; n]
}

/// `out` followed by the limbs of `t`.
fn concat(mut out: Vec<u32>, t: &[u32]) -> Vec<u32> {
    let mut i = 0usize;
    while i < t.len() {
        out.push(t[i]);
        i += 1;
    }
    out
}

/// Copy of the limbs `lo..hi` of `a` (`lo <= hi <= a.len()`).
fn limbs_range(a: &[u32], lo: usize, hi: usize) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut i = lo;
    while i < hi {
        out.push(a[i]);
        i += 1;
    }
    out
}

/// Compares the values of two limb vectors (trailing zero limbs are ignored).
fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
    let la = trimmed_len(a);
    let lb = trimmed_len(b);
    if la < lb {
        return Ordering::Less;
    }
    if la > lb {
        return Ordering::Greater;
    }
    // Scan down from the top while the limbs agree.
    let mut i = la;
    while i > 0 && a[i - 1] == b[i - 1] {
        i -= 1;
    }
    if i == 0 {
        Ordering::Equal
    } else if a[i - 1] < b[i - 1] {
        Ordering::Less
    } else {
        Ordering::Greater
    }
}

/// `a + b` without trimming: `max(a.len(), b.len())` limbs plus a final carry limb when nonzero.
fn add_mag_raw(a: &[u32], b: &[u32]) -> Vec<u32> {
    let n = if a.len() >= b.len() { a.len() } else { b.len() };
    let mut out: Vec<u32> = Vec::new();
    let mut carry = 0u64;
    let mut i = 0usize;
    while i < n {
        let s = limb(a, i) as u64 + limb(b, i) as u64 + carry;
        out.push(s as u32);
        carry = s >> 32;
        i += 1;
    }
    if carry != 0 {
        out.push(carry as u32);
    }
    out
}

fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    trim(&add_mag_raw(a, b))
}

/// `a - b` without trimming, `a.len()` limbs. Callers guarantee `|a| >= |b|`.
fn sub_mag_raw(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut borrow = 0u64;
    let mut i = 0usize;
    while i < a.len() {
        // `a[i] + 2^32 - b[i] - borrow` never underflows (`b[i] + borrow <= 2^32`).
        let t = a[i] as u64 + BASE - limb(b, i) as u64 - borrow;
        out.push(t as u32);
        borrow = if t >= BASE { 0 } else { 1 };
        i += 1;
    }
    out
}

/// `a - b` for `|a| >= |b|`. Callers guarantee the ordering.
fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
    trim(&sub_mag_raw(a, b))
}

/// Adds `x[i] * y` to row `i` of `out` (`out[i + j] += x_i * b[j]`, propagating the carry into
/// `out[i + b.len()]`). `out` has room for it: `out.len() > i + b.len()`.
fn mul_row(mut out: Vec<u32>, xi: u32, b: &[u32], i: usize) -> Vec<u32> {
    let x = xi as u64;
    let mut carry = 0u64;
    let mut j = 0usize;
    while j < b.len() {
        let t = x * (b[j] as u64) + out[i + j] as u64 + carry;
        out[i + j] = t as u32;
        carry = t >> 32;
        j += 1;
    }
    out[i + b.len()] = carry as u32;
    out
}

/// Schoolbook product of two limb vectors, trimmed.
fn mul_school(a: &[u32], b: &[u32]) -> Vec<u32> {
    let mut out = zeros(a.len() + b.len());
    let mut i = 0usize;
    while i < a.len() {
        out = mul_row(out, a[i], b, i);
        i += 1;
    }
    trim(&out)
}

/// `a * m + add` for a single limb `m` and a single limb `add`, without trimming.
fn mul_small_add(a: &[u32], m: u32, add: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut carry = add as u64;
    let mut i = 0usize;
    while i < a.len() {
        let t = a[i] as u64 * m as u64 + carry;
        out.push(t as u32);
        carry = t >> 32;
        i += 1;
    }
    if carry != 0 {
        out.push(carry as u32);
    }
    out
}

/// `z * 2^(32 * k)`: `k` zero limbs below `z`.
fn shift_limbs(z: &[u32], k: usize) -> Vec<u32> {
    concat(zeros(k), z)
}

fn min_usize(a: usize, b: usize) -> usize {
    if a < b {
        a
    } else {
        b
    }
}

fn max_usize(a: usize, b: usize) -> usize {
    if a > b {
        a
    } else {
        b
    }
}

fn mul_mag(a_in: &[u32], b_in: &[u32]) -> Vec<u32> {
    let a = trim(a_in);
    let b = trim(b_in);
    if a.len() == 0 || b.len() == 0 {
        return Vec::new();
    }
    let shorter = min_usize(a.len(), b.len());
    if shorter < KARATSUBA_THRESHOLD {
        return mul_school(&a, &b);
    }
    let longer = max_usize(a.len(), b.len());
    let m = longer / 2;
    let ma = min_usize(m, a.len());
    let mb = min_usize(m, b.len());
    let a0 = limbs_range(&a, 0, ma);
    let a1 = limbs_range(&a, ma, a.len());
    let b0 = limbs_range(&b, 0, mb);
    let b1 = limbs_range(&b, mb, b.len());
    let z0 = mul_mag(&a0, &b0);
    let z2 = mul_mag(&a1, &b1);
    let z1_full = mul_mag(&add_mag(&a0, &a1), &add_mag(&b0, &b1));
    let z1 = sub_mag(&sub_mag(&z1_full, &z0), &z2);
    let sum = add_mag(&z0, &shift_limbs(&z1, m));
    add_mag(&sum, &shift_limbs(&z2, 2 * m))
}

/// Shifts left by `s` bits (`s < 32`); the result has one extra limb.
fn shl_limbs(x: &[u32], s: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut carry = 0u32;
    let mut i = 0usize;
    while i < x.len() {
        let t = (x[i] as u64) << s;
        // The low `s` bits of `t as u32` are zero and `carry < 2^s`, so `+` equals `|` and cannot overflow.
        out.push(t as u32 + carry);
        carry = (t >> 32) as u32;
        i += 1;
    }
    out.push(carry);
    out
}

/// `x * 2^(32 * limbs + bits)` (`bits < 32`), without trimming.
fn shl_mag(x: &[u32], limbs: usize, bits: u32) -> Vec<u32> {
    concat(zeros(limbs), &shl_limbs(x, bits))
}

/// Shifts right by `s` bits (`s < 32`) after dropping the lowest `start` limbs
/// (`start <= x.len()`); the result has `x.len() - start` limbs.
fn shr_limbs(x: &[u32], start: usize, s: u32) -> Vec<u32> {
    let mut out: Vec<u32> = Vec::new();
    let mut i = start;
    while i < x.len() {
        let hi = limb(x, i + 1) as u64;
        // The two terms occupy disjoint bit ranges, so `+` equals `|`.
        out.push((((x[i] as u64) >> s) + (hi << (32 - s))) as u32);
        i += 1;
    }
    out
}

/// `floor(x / 2^(32 * limbs + bits))` (`bits < 32`, `limbs <= x.len()`), without trimming.
fn shr_mag(x: &[u32], limbs: usize, bits: u32) -> Vec<u32> {
    shr_limbs(x, limbs, bits)
}

/// Divides `a` by the single limb `d`: `(quotient, remainder)`, the quotient trimmed.
/// `d == 0` is never passed in; it returns `(a, 0)` defensively.
fn divrem_small(a: &[u32], d: u32) -> (Vec<u32>, u32) {
    if d == 0 {
        return (trim(a), 0);
    }
    let dd = d as u64;
    let mut q = zeros(a.len());
    let mut rem = 0u64;
    let mut i = a.len();
    while i > 0 {
        i -= 1;
        let cur = rem * BASE + a[i] as u64;
        q[i] = (cur / dd) as u32;
        rem = cur % dd;
    }
    (trim(&q), rem as u32)
}

/// Estimates the quotient digit for `u[j..=j+n]` against the top two limbs `vn1`, `vn2` of the
/// normalised divisor (Knuth D3), tightening it while the two-limb test refutes it.
fn qhat_estimate(u: &[u32], vn1: u64, vn2: u64, j: usize, n: usize) -> u64 {
    let num = (u[j + n] as u64) * BASE + u[j + n - 1] as u64;
    let mut qhat = num / vn1;
    let mut rhat = num % vn1;
    while qhat >= BASE || qhat * vn2 > rhat * BASE + u[j + n - 2] as u64 {
        qhat -= 1;
        rhat += vn1;
        if rhat >= BASE {
            break;
        }
    }
    qhat
}

/// Knuth D4: subtracts `qhat * v` from `u[j..=j+n]`. Returns the updated `u` and whether the
/// subtraction borrowed out of the top limb (`qhat` was one too large).
fn mul_sub(mut u: Vec<u32>, v: &[u32], qhat: u64, j: usize, n: usize) -> (Vec<u32>, bool) {
    let mut borrow = 0u64;
    let mut carry = 0u64;
    let mut i = 0usize;
    while i < n {
        let p = qhat * v[i] as u64 + carry;
        carry = p >> 32;
        let t = u[i + j] as u64 + BASE - p % BASE - borrow;
        u[i + j] = t as u32;
        borrow = if t >= BASE { 0 } else { 1 };
        i += 1;
    }
    let t = u[j + n] as u64 + BASE - carry - borrow;
    u[j + n] = t as u32;
    (u, t < BASE)
}

/// Knuth D6: adds `v` back into `u[j..=j+n]`, discarding the carry out of the top limb.
fn add_back(mut u: Vec<u32>, v: &[u32], j: usize, n: usize) -> Vec<u32> {
    let mut c = 0u64;
    let mut i = 0usize;
    while i < n {
        let sum = u[i + j] as u64 + v[i] as u64 + c;
        u[i + j] = sum as u32;
        c = sum >> 32;
        i += 1;
    }
    u[j + n] = (u[j + n] as u64 + c) as u32;
    u
}

/// The main loop of Knuth D: fills the quotient digits `q[0..=m]` from the top, updating `u`.
fn divrem_loop(mut u: Vec<u32>, v: &[u32], n: usize, m: usize) -> (Vec<u32>, Vec<u32>) {
    let mut q = zeros(m + 1);
    let vn1 = v[n - 1] as u64;
    let vn2 = v[n - 2] as u64;
    let mut j = m + 1;
    while j > 0 {
        j -= 1;
        let mut qhat = qhat_estimate(&u, vn1, vn2, j, n);
        let (u2, borrowed) = mul_sub(u, v, qhat, j, n);
        u = u2;
        if borrowed {
            // Add back: qhat was one too large.
            qhat -= 1;
            u = add_back(u, v, j, n);
        }
        q[j] = qhat as u32;
    }
    (q, u)
}

/// `a / d` and `a % d` for a single nonzero limb `d`, the remainder as a magnitude.
fn divrem_one(a: &[u32], d: u32) -> (Vec<u32>, Vec<u32>) {
    let (q, r) = divrem_small(a, d);
    let mut rv: Vec<u32> = Vec::new();
    if r != 0 {
        rv.push(r);
    }
    (q, rv)
}

/// The normalisation shift of Knuth D: the number of leading zero bits of the divisor's top limb.
fn norm_shift(top: u32) -> u32 {
    top.leading_zeros()
}

/// Knuth algorithm D proper: `a >= b`, both trimmed, `b` of at least two limbs.
fn divrem_knuth(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let s = norm_shift(b[b.len() - 1]);
    let v = trim(&shl_limbs(b, s));
    let n = v.len();
    let u = shl_limbs(a, s);
    let m = a.len() - n;
    let (q, u) = divrem_loop(u, &v, n, m);
    let r = shr_limbs(&limbs_range(&u, 0, n), 0, s);
    (trim(&q), trim(&r))
}

/// `a >= b`, `b` trimmed and nonzero.
fn divrem_ge(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
    if b.len() == 1 {
        divrem_one(a, b[0])
    } else {
        divrem_knuth(a, b)
    }
}

/// Divides magnitudes: `(quotient, remainder)`.
/// `b == 0` is never passed in; it returns `(0, a)` defensively.
fn divrem_mag(a_in: &[u32], b_in: &[u32]) -> (Vec<u32>, Vec<u32>) {
    let a = trim(a_in);
    let b = trim(b_in);
    if b.len() == 0 {
        return (Vec::new(), a);
    }
    if let Ordering::Less = cmp_mag(&a, &b) {
        return (Vec::new(), a);
    }
    divrem_ge(&a, &b)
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

/// Value of the ASCII digit `b` (`0-9`, `a-z`, `A-Z`) if it is below `radix`.
fn digit_value(b: u8, radix: u32) -> Option<u32> {
    let d = if b >= b'0' && b <= b'9' {
        (b - b'0') as u32
    } else if b >= b'a' && b <= b'z' {
        (b - b'a') as u32 + 10
    } else if b >= b'A' && b <= b'Z' {
        (b - b'A') as u32 + 10
    } else {
        return None;
    };
    if d < radix {
        Some(d)
    } else {
        None
    }
}

/// The lowercase ASCII character of the digit value `d < 36`.
fn digit_char(d: u32) -> u8 {
    if d < 10 {
        b'0' + d as u8
    } else {
        b'a' + (d - 10) as u8
    }
}

/// True when every byte is a digit below `radix`.
fn digits_valid(bytes: &[u8], radix: u32) -> bool {
    let mut i = 0usize;
    while i < bytes.len() {
        if digit_value(bytes[i], radix).is_none() {
            return false;
        }
        i += 1;
    }
    true
}

/// Number of leading `b'0'` bytes.
fn zero_prefix(bytes: &[u8]) -> usize {
    let mut i = 0usize;
    while i < bytes.len() && bytes[i] == b'0' {
        i += 1;
    }
    i
}

/// Outcome of [`parse_mag`].
enum MagParse {
    Ok(Vec<u32>),
    Syntax,
    TooLarge,
}

/// `(value, radix^take)` of the digits `bytes[pos..pos + take]`; `None` on a byte that is not a digit.
fn group_value(bytes: &[u8], pos: usize, take: usize, radix: u32) -> Option<(u32, u32)> {
    let mut val = 0u32;
    let mut scale = 1u32;
    let mut i = 0usize;
    while i < take {
        match digit_value(bytes[pos + i], radix) {
            None => return None,
            Some(d) => {
                val = val * radix + d;
                scale *= radix;
            }
        }
        i += 1;
    }
    Some((val, scale))
}

/// The magnitude of the big-endian digit string `bytes` in `radix`, read in groups of `k` digits
/// (`radix^k <= u32::MAX`, the first group takes the remainder), as `mag = mag * radix^take + group`.
/// `TooLarge` as soon as the magnitude exceeds `cap_bits` bits of limb storage; `Syntax` on a byte
/// that is not a digit below `radix`.
fn parse_mag(bytes: &[u8], radix: u32, k: usize, cap_bits: u64) -> MagParse {
    let mut mag: Vec<u32> = Vec::new();
    let r = bytes.len() % k;
    let first = if r == 0 { k } else { r };
    let mut pos = 0usize;
    let mut take = first;
    while pos < bytes.len() {
        if pos + take > bytes.len() {
            return MagParse::Syntax;
        }
        let (val, scale) = match group_value(bytes, pos, take, radix) {
            None => return MagParse::Syntax,
            Some(vs) => vs,
        };
        mag = mul_small_add(&mag, scale, val);
        if mag.len() as u64 * 32 > cap_bits {
            return MagParse::TooLarge;
        }
        pos += take;
        take = k;
    }
    MagParse::Ok(mag)
}

/// Little-endian base-`chunk` groups of `mag` (`chunk >= 2`): `mag = sum groups[i] * chunk^i`.
fn to_groups(mag: &[u32], chunk: u32) -> Vec<u32> {
    let mut m: Vec<u32> = trim(mag);
    let mut groups: Vec<u32> = Vec::new();
    while m.len() != 0 {
        let (q, r) = divrem_small(&m, chunk);
        m = q;
        groups.push(r);
    }
    groups
}

/// Appends the `k` digits of `g` in `radix` to `out`, least significant first (zero padded).
fn push_group_digits(mut out: Vec<u8>, g: u32, radix: u32, k: usize) -> Vec<u8> {
    let mut x = g;
    let mut i = 0usize;
    while i < k {
        out.push(digit_char(x % radix));
        x /= radix;
        i += 1;
    }
    out
}

/// Least-significant-first, zero-padded digits of every group, concatenated.
fn groups_digits_le(groups: &[u32], radix: u32, k: usize) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut i = 0usize;
    while i < groups.len() {
        out = push_group_digits(out, groups[i], radix, k);
        i += 1;
    }
    out
}

/// The digits of `mag` in a radix that is not a power of two, most significant first, no leading
/// zero (`mag` nonzero gives at least one digit; zero gives none).
fn format_digits(mag: &[u32], radix: u32) -> Vec<u8> {
    let (chunk, k) = chunk_for(radix);
    let groups = to_groups(mag, chunk);
    let le = groups_digits_le(&groups, radix, k);
    let mut n = le.len();
    while n > 0 && le[n - 1] == b'0' {
        n -= 1;
    }
    let mut out: Vec<u8> = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(le[n]);
    }
    out
}

// ---------------------------------------------------------------------------
// Sign-magnitude kernels: `(negative, magnitude)` pairs. The public operations below are these
// plus the size checks, so `proof/bigint/` proves the code that runs.
// ---------------------------------------------------------------------------

/// Normal form of a sign-magnitude pair: trimmed magnitude, and zero is never negative.
fn norm_parts(neg: bool, mag: &[u32]) -> (bool, Vec<u32>) {
    let m = trim(mag);
    let neg = neg && m.len() != 0;
    (neg, m)
}

/// `(an, am) + (bn, bm)` as a normalised pair (no size bound).
fn add_signed_parts(an: bool, am: &[u32], bn: bool, bm: &[u32]) -> (bool, Vec<u32>) {
    if an == bn {
        norm_parts(an, &add_mag(am, bm))
    } else if let Ordering::Less = cmp_mag(am, bm) {
        norm_parts(bn, &sub_mag(bm, am))
    } else {
        norm_parts(an, &sub_mag(am, bm))
    }
}

/// `(an, am) * (bn, bm)` as a normalised pair (no size bound).
fn mul_signed_parts(an: bool, am: &[u32], bn: bool, bm: &[u32]) -> (bool, Vec<u32>) {
    norm_parts(an != bn, &mul_mag(am, bm))
}

/// Truncated division of `(an, am)` by `(bn, bm)` (`bm != 0`): `(q_neg, q_mag, r_neg, r_mag)`,
/// the quotient rounded toward zero and the remainder taking the sign of the dividend.
fn divrem_signed_parts(
    an: bool,
    am: &[u32],
    bn: bool,
    bm: &[u32],
) -> (bool, Vec<u32>, bool, Vec<u32>) {
    let (q, r) = divrem_mag(am, bm);
    let (qn, qm) = norm_parts(an != bn, &q);
    let (rn, rm) = norm_parts(an, &r);
    (qn, qm, rn, rm)
}

// ---------------------------------------------------------------------------
// Public API.
// ---------------------------------------------------------------------------

/// Ordering of two normalised sign-magnitude pairs.
fn cmp_signed_parts(an: bool, am: &[u32], bn: bool, bm: &[u32]) -> Ordering {
    if !an && bn {
        Ordering::Greater
    } else if an && !bn {
        Ordering::Less
    } else if !an {
        cmp_mag(am, bm)
    } else {
        cmp_mag(bm, am)
    }
}

impl BigInt {
    fn from_parts(neg: bool, mag: Vec<u32>) -> BigInt {
        let mag = trim(&mag);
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
        if !digits_valid(all, radix) {
            return Err(ParseError::Syntax);
        }
        // Leading zeros do not change the value; drop them before the size bound.
        let start = zero_prefix(all);
        let bytes = &all[start..];
        // n significant digits give a value of at least radix^(n-1), so bail out
        // before the quadratic conversion when that alone exceeds MAX_BITS.
        if bytes.len() > 1
            && (bytes.len() - 1) as f64 * (radix as f64).log2() >= MAX_BITS as f64 + 1.0
        {
            return Err(ParseError::TooLarge);
        }
        let (_chunk, k) = chunk_for(radix);
        let mag = match parse_mag(bytes, radix, k, MAX_BITS + 32) {
            MagParse::Ok(m) => m,
            MagParse::Syntax => return Err(ParseError::Syntax),
            MagParse::TooLarge => return Err(ParseError::TooLarge),
        };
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
                out.push(digit_char(v as u32));
            }
            return String::from_utf8(out).unwrap_or_default();
        }
        let mut digits: Vec<u8> = Vec::new();
        if self.neg {
            digits.push(b'-');
        }
        digits.extend_from_slice(&format_digits(&self.mag, radix));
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
        let (neg, mag) = add_signed_parts(an, am, bn, bm);
        BigInt::bounded(BigInt { neg, mag })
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
        let (neg, mag) = mul_signed_parts(self.neg, &self.mag, other.neg, &other.mag);
        BigInt::bounded(BigInt { neg, mag })
    }

    /// `self / other`, truncated toward zero.
    pub fn div(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        if other.is_zero() {
            return Err(BigIntError::DivisionByZero);
        }
        let (neg, mag, _, _) = divrem_signed_parts(self.neg, &self.mag, other.neg, &other.mag);
        Ok(BigInt { neg, mag })
    }

    /// `self % other`; the sign follows the dividend.
    pub fn rem(&self, other: &BigInt) -> Result<BigInt, BigIntError> {
        if other.is_zero() {
            return Err(BigIntError::DivisionByZero);
        }
        let (_, _, neg, mag) = divrem_signed_parts(self.neg, &self.mag, other.neg, &other.mag);
        Ok(BigInt { neg, mag })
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
        Ok(BigInt::from_parts(
            self.neg,
            shl_mag(&self.mag, limbs, bits),
        ))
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
        let mut mag = shr_mag(&self.mag, limbs, bits);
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
        cmp_signed_parts(self.neg, &self.mag, other.neg, &other.mag)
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
