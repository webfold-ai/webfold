//! HOTP (RFC 4226) and TOTP (RFC 6238): the six-digit codes a site asks for as its second factor.
//!
//! Built on this crate's HMAC-SHA256 and HMAC-SHA512 and a **private** SHA-1, because the codes most
//! sites issue (every authenticator-app QR code that does not say otherwise) are HMAC-SHA1. SHA-1 is
//! collision-broken and must not be used for anything else; it is not exported, only [`hotp`] and
//! [`totp`] reach it, and HMAC-SHA1 does not depend on collision resistance.
//!
//! ```
//! use webfold_view::totp::{Algorithm, totp};
//! // RFC 6238 Appendix B, SHA-1, T = 59 s, 8 digits.
//! assert_eq!(totp(b"12345678901234567890", 59, 30, 8, Algorithm::Sha1).unwrap(), "94287082");
//! ```
//!
//! [`Secret::parse`] takes what a person or a site actually has: a bare base32 secret (spaces, dashes,
//! lower case and `=` padding tolerated), or an `otpauth://totp/…` URI with `secret`, `algorithm`,
//! `digits`, `period` and `issuer`.

use apeiron::map::hashtrinity::crypto::{ct_eq, hmac_sha256, hmac_sha512};
use transport::base32::RFC4648;

/// The HMAC hash. SHA-1 is the default of every authenticator app and the only one most sites accept.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algorithm {
    Sha1,
    Sha256,
    Sha512,
}

/// What can be wrong with a request for a code or with a secret.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TotpError {
    /// `digits` outside 6..=8 (RFC 4226 §5.3 requires at least 6; 8 is the most RFC 6238 uses).
    Digits(u32),
    /// `step` of zero seconds.
    Step,
    /// The secret is empty, or fewer than 16 bytes of key material after decoding (RFC 4226 §4 asks
    /// for at least 128 bits; 160 is recommended).
    WeakSecret(usize),
    /// A character that is not base32, or an `otpauth` URI that does not parse.
    Malformed(&'static str),
}

impl core::fmt::Display for TotpError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Digits(d) => write!(f, "digits must be 6 to 8, got {d}"),
            Self::Step => write!(f, "step must be at least one second"),
            Self::WeakSecret(n) => write!(f, "secret is {n} bytes; at least 16 are required"),
            Self::Malformed(why) => write!(f, "malformed: {why}"),
        }
    }
}

impl std::error::Error for TotpError {}

// ── SHA-1 (FIPS 180-4), private ──────────────────────────────────────────────────────────────────

fn sha1(msg: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [
        0x6745_2301,
        0xEFCD_AB89,
        0x98BA_DCFE,
        0x1032_5476,
        0xC3D2_E1F0,
    ];
    let mut data = msg.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&((msg.len() as u64).wrapping_mul(8)).to_be_bytes());
    for block in data.chunks_exact(64) {
        let mut w = [0u32; 80];
        for (i, c) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([c[0], c[1], c[2], c[3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A82_7999),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDC),
                _ => (b ^ c ^ d, 0xCA62_C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

/// HMAC-SHA1 (RFC 2104). Private: see the module documentation.
fn hmac_sha1(key: &[u8], msg: &[u8]) -> [u8; 20] {
    let mut k = [0u8; 64];
    if key.len() > 64 {
        k[..20].copy_from_slice(&sha1(key));
    } else {
        k[..key.len()].copy_from_slice(key);
    }
    let mut inner: Vec<u8> = k.iter().map(|b| b ^ 0x36).collect();
    inner.extend_from_slice(msg);
    let ih = sha1(&inner);
    let mut outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).collect();
    outer.extend_from_slice(&ih);
    sha1(&outer)
}

fn mac(alg: Algorithm, key: &[u8], msg: &[u8]) -> Vec<u8> {
    match alg {
        Algorithm::Sha1 => hmac_sha1(key, msg).to_vec(),
        Algorithm::Sha256 => hmac_sha256(key, msg).to_vec(),
        Algorithm::Sha512 => hmac_sha512(key, msg).to_vec(),
    }
}

// ── HOTP / TOTP ──────────────────────────────────────────────────────────────────────────────────

/// HOTP (RFC 4226): the `digits`-digit code for `counter`. Dynamic truncation per §5.3.
pub fn hotp(key: &[u8], counter: u64, digits: u32, alg: Algorithm) -> Result<String, TotpError> {
    if !(6..=8).contains(&digits) {
        return Err(TotpError::Digits(digits));
    }
    let h = mac(alg, key, &counter.to_be_bytes());
    let off = usize::from(h[h.len() - 1] & 0x0f);
    let bin = (u32::from(h[off] & 0x7f) << 24)
        | (u32::from(h[off + 1]) << 16)
        | (u32::from(h[off + 2]) << 8)
        | u32::from(h[off + 3]);
    let code = bin % 10u32.pow(digits);
    Ok(format!("{code:0width$}", width = digits as usize))
}

/// TOTP (RFC 6238): the code for Unix time `unix_secs` with a `step`-second window (30 in practice).
pub fn totp(
    key: &[u8],
    unix_secs: u64,
    step: u64,
    digits: u32,
    alg: Algorithm,
) -> Result<String, TotpError> {
    if step == 0 {
        return Err(TotpError::Step);
    }
    hotp(key, unix_secs / step, digits, alg)
}

/// Seconds until the current code stops being valid.
pub fn seconds_remaining(unix_secs: u64, step: u64) -> u64 {
    if step == 0 {
        0
    } else {
        step - (unix_secs % step)
    }
}

/// Check a code the other side produced, allowing `window` steps of clock skew either way. The
/// comparison is constant-time over the candidate codes it tries, and every candidate is always tried.
pub fn verify(
    key: &[u8],
    unix_secs: u64,
    step: u64,
    digits: u32,
    alg: Algorithm,
    code: &str,
    window: u64,
) -> Result<bool, TotpError> {
    if step == 0 {
        return Err(TotpError::Step);
    }
    let now = unix_secs / step;
    let mut ok = false;
    for c in now.saturating_sub(window)..=now.saturating_add(window) {
        let expect = hotp(key, c, digits, alg)?;
        ok |= ct_eq(expect.as_bytes(), code.as_bytes());
    }
    Ok(ok)
}

// ── a secret as people and sites hand it over ────────────────────────────────────────────────────

/// A TOTP secret with the parameters that go with it.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    key: Vec<u8>,
    algorithm: Algorithm,
    digits: u32,
    period: u64,
    pub issuer: Option<String>,
    pub label: Option<String>,
}

impl core::fmt::Debug for Secret {
    /// The key is never printed.
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Secret")
            .field("key", &"<redacted>")
            .field("algorithm", &self.algorithm)
            .field("digits", &self.digits)
            .field("period", &self.period)
            .field("issuer", &self.issuer)
            .field("label", &self.label)
            .finish()
    }
}

fn percent_decode(s: &str) -> Result<String, TotpError> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b
                .get(i + 1..i + 3)
                .ok_or(TotpError::Malformed("truncated %-escape"))?;
            let h = core::str::from_utf8(hex).map_err(|_| TotpError::Malformed("bad %-escape"))?;
            out.push(u8::from_str_radix(h, 16).map_err(|_| TotpError::Malformed("bad %-escape"))?);
            i += 3;
        } else if b[i] == b'+' {
            out.push(b' ');
            i += 1;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| TotpError::Malformed("not UTF-8"))
}

fn decode_base32(text: &str) -> Result<Vec<u8>, TotpError> {
    let clean: String = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-' && *c != '=')
        .collect();
    if clean.is_empty() {
        return Err(TotpError::WeakSecret(0));
    }
    RFC4648
        .decode(&clean)
        .map_err(|_| TotpError::Malformed("secret is not base32"))
}

impl Secret {
    /// A bare base32 secret, or an `otpauth://totp/…` URI.
    pub fn parse(input: &str) -> Result<Self, TotpError> {
        let input = input.trim();
        let mut s = Self {
            key: Vec::new(),
            algorithm: Algorithm::Sha1,
            digits: 6,
            period: 30,
            issuer: None,
            label: None,
        };
        if let Some(rest) = input.strip_prefix("otpauth://") {
            let rest = rest
                .strip_prefix("totp/")
                .ok_or(TotpError::Malformed("only otpauth://totp is supported"))?;
            let (label, query) = rest.split_once('?').unwrap_or((rest, ""));
            if !label.is_empty() {
                s.label = Some(percent_decode(label)?);
            }
            let mut secret = None;
            for pair in query.split('&').filter(|p| !p.is_empty()) {
                let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
                let v = percent_decode(v)?;
                match k.to_ascii_lowercase().as_str() {
                    "secret" => secret = Some(v),
                    "issuer" => s.issuer = Some(v),
                    "algorithm" => {
                        s.algorithm = match v.to_ascii_uppercase().as_str() {
                            "SHA1" => Algorithm::Sha1,
                            "SHA256" => Algorithm::Sha256,
                            "SHA512" => Algorithm::Sha512,
                            _ => return Err(TotpError::Malformed("unknown algorithm")),
                        }
                    }
                    "digits" => {
                        s.digits = v.parse().map_err(|_| TotpError::Malformed("digits"))?;
                    }
                    "period" => {
                        s.period = v.parse().map_err(|_| TotpError::Malformed("period"))?;
                    }
                    _ => {}
                }
            }
            s.key = decode_base32(&secret.ok_or(TotpError::Malformed("no secret"))?)?;
        } else {
            s.key = decode_base32(input)?;
        }
        if !(6..=8).contains(&s.digits) {
            return Err(TotpError::Digits(s.digits));
        }
        if s.period == 0 {
            return Err(TotpError::Step);
        }
        if s.key.len() < 16 {
            return Err(TotpError::WeakSecret(s.key.len()));
        }
        Ok(s)
    }

    /// Hash algorithm (fixed at parse time).
    pub fn algorithm(&self) -> Algorithm {
        self.algorithm
    }

    /// Code length (6..=8, fixed at parse time).
    pub fn digits(&self) -> u32 {
        self.digits
    }

    /// Step in seconds (non-zero, fixed at parse time).
    pub fn period(&self) -> u64 {
        self.period
    }

    /// The code at Unix time `unix_secs`.
    pub fn code(&self, unix_secs: u64) -> String {
        // Fields are private and validated in `parse`, so this cannot fail.
        totp(
            &self.key,
            unix_secs,
            self.period,
            self.digits,
            self.algorithm,
        )
        .unwrap_or_default()
    }

    /// Seconds until [`Secret::code`] changes.
    pub fn seconds_remaining(&self, unix_secs: u64) -> u64 {
        seconds_remaining(unix_secs, self.period)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(b: &[u8]) -> String {
        use core::fmt::Write;
        b.iter().fold(String::new(), |mut s, x| {
            let _ = write!(s, "{x:02x}");
            s
        })
    }

    #[test]
    fn sha1_known_answers() {
        assert_eq!(hex(&sha1(b"")), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(
            hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            hex(&sha1(
                b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"
            )),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        // Padding boundaries: 55, 56, 63, 64 and 65 bytes.
        for n in [55usize, 56, 63, 64, 65] {
            assert_eq!(sha1(&vec![b'a'; n]).len(), 20);
        }
        assert_eq!(
            hex(&sha1(&vec![b'a'; 1_000_000])),
            "34aa973cd4c4daa4f61eeb2bdbad27316534016f"
        );
    }

    #[test]
    fn hmac_sha1_rfc2202_cases() {
        assert_eq!(
            hex(&hmac_sha1(&[0x0b; 20], b"Hi There")),
            "b617318655057264e28bc0b6fb378c8ef146be00"
        );
        assert_eq!(
            hex(&hmac_sha1(b"Jefe", b"what do ya want for nothing?")),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
        // A key longer than the block size is hashed first (RFC 2202 case 6).
        assert_eq!(
            hex(&hmac_sha1(
                &[0xaa; 80],
                b"Test Using Larger Than Block-Size Key - Hash Key First"
            )),
            "aa4ae5e15272d00e95705637ce8a3b55ed402112"
        );
    }
}
