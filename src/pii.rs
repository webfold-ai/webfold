//! **PII detection + redaction — native, zero-dep.** The one genuinely valuable piece of pademelon.
//!
//! pademelon's `pii` crate is a thin HTTP adapter to a remote service (Cloudflare Worker / Presidio);
//! the *actual* detection — regex + checksum — lives in its WASM worker (`pii-worker`), excluded from
//! the host build and unusable natively. Re-derived here as a pure-`std` pass: the discriminator isn't
//! a pattern, it's a **checksum** (Luhn, the AU TFN mod-11, Medicare, and the ABN mod-89), so a 9/10/11
//! digit run is only PII when its check digit verifies. Hand-rolled scanning, no `regex` dependency —
//! webfold's zero-dep core stance, and the checksums *are* the test surface.
//!
//! Entities: EMAIL · IP (v4) · PHONE (AU) · CREDIT_CARD (Luhn) · TFN · MEDICARE · ABN.

/// Entity tags — what lands in the `[TAG]` redaction placeholder.
pub const EMAIL: &str = "EMAIL";
pub const IP: &str = "IP";
pub const PHONE: &str = "PHONE";
pub const TFN: &str = "TFN";
pub const MEDICARE: &str = "MEDICARE";
pub const ABN: &str = "ABN";
pub const CREDIT_CARD: &str = "CREDIT_CARD";

/// A detected PII span, as byte offsets into the source text (all entities are ASCII, so offsets are
/// char boundaries).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PiiFinding {
    pub entity: &'static str,
    pub start: usize,
    pub end: usize,
}

// ─────────────────────────────────────────────────────────────────────────────
// Checksums — the real discriminators (faithful to pademelon's worker)
// ─────────────────────────────────────────────────────────────────────────────

/// Luhn (credit cards): double every second digit from the right, digit-sum, total ≡ 0 (mod 10).
fn luhn_ok(d: &[u8]) -> bool {
    let mut sum = 0u32;
    let mut alt = false;
    for &x in d.iter().rev() {
        let mut v = x as u32;
        if alt {
            v *= 2;
            if v > 9 {
                v -= 9;
            }
        }
        sum += v;
        alt = !alt;
    }
    sum % 10 == 0
}

/// Australian TFN (9 digits): weighted sum ≡ 0 (mod 11), weights 1,4,3,7,5,8,6,9,10.
fn tfn_ok(d: &[u8]) -> bool {
    if d.len() != 9 {
        return false;
    }
    const W: [u32; 9] = [1, 4, 3, 7, 5, 8, 6, 9, 10];
    let s: u32 = d.iter().zip(W).map(|(&x, w)| x as u32 * w).sum();
    s % 11 == 0
}

/// Australian Medicare (10 digits): first 8 weighted by 1,3,7,9,1,3,7,9 ≡ the 9th (check) digit
/// (mod 10); first digit in 2..=6.
fn medicare_ok(d: &[u8]) -> bool {
    if d.len() < 10 || !(2..=6).contains(&d[0]) {
        return false;
    }
    const W: [u32; 8] = [1, 3, 7, 9, 1, 3, 7, 9];
    let s: u32 = d[..8].iter().zip(W).map(|(&x, w)| x as u32 * w).sum();
    (s % 10) as u8 == d[8]
}

/// Australian ABN (11 digits): subtract 1 from the leading digit, weighted sum ≡ 0 (mod 89),
/// weights 10,1,3,5,7,9,11,13,15,17,19.
fn abn_ok(d: &[u8]) -> bool {
    if d.len() != 11 {
        return false;
    }
    const W: [u32; 11] = [10, 1, 3, 5, 7, 9, 11, 13, 15, 17, 19];
    let mut s = 0u32;
    for (i, &x) in d.iter().enumerate() {
        let v = if i == 0 {
            (x.saturating_sub(1)) as u32
        } else {
            x as u32
        };
        s += v * W[i];
    }
    s % 89 == 0
}

// ─────────────────────────────────────────────────────────────────────────────
// Detectors — hand-rolled scans (no regex)
// ─────────────────────────────────────────────────────────────────────────────

#[inline]
fn is_local(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'%' | b'+' | b'-')
}
#[inline]
fn is_domain(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-')
}

fn detect_emails(t: &[u8], out: &mut Vec<PiiFinding>) {
    let n = t.len();
    let mut i = 0;
    while i < n {
        if t[i] == b'@' {
            let mut s = i;
            while s > 0 && is_local(t[s - 1]) {
                s -= 1;
            }
            let mut e = i + 1;
            while e < n && is_domain(t[e]) {
                e += 1;
            }
            if s < i && e > i + 1 {
                let domain = &t[i + 1..e];
                if domain.contains(&b'.')
                    && t[e - 1].is_ascii_alphanumeric()
                    && t[s].is_ascii_alphanumeric()
                {
                    out.push(PiiFinding {
                        entity: EMAIL,
                        start: s,
                        end: e,
                    });
                    i = e;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn detect_ipv4(t: &[u8], out: &mut Vec<PiiFinding>) {
    let n = t.len();
    let mut i = 0;
    while i < n {
        let boundary = i == 0 || (!t[i - 1].is_ascii_digit() && t[i - 1] != b'.');
        if t[i].is_ascii_digit() && boundary {
            let start = i;
            let mut j = i;
            let mut groups = 0;
            let mut ok = true;
            while groups < 4 {
                let mut val = 0u32;
                let mut digits = 0;
                while j < n && t[j].is_ascii_digit() && digits < 3 {
                    val = val * 10 + (t[j] - b'0') as u32;
                    j += 1;
                    digits += 1;
                }
                if digits == 0 || val > 255 {
                    ok = false;
                    break;
                }
                groups += 1;
                if groups < 4 {
                    if j < n && t[j] == b'.' {
                        j += 1;
                    } else {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && groups == 4 && (j >= n || (!t[j].is_ascii_digit() && t[j] != b'.')) {
                out.push(PiiFinding {
                    entity: IP,
                    start,
                    end: j,
                });
                i = j;
                continue;
            }
        }
        i += 1;
    }
}

/// Classify a pure-digit run (with an optional leading `+`) by length + checksum.
fn classify(d: &[u8], has_plus: bool) -> Option<&'static str> {
    if has_plus {
        // +61 <national 9>: 11 digits, leading 6,1, then an AU area/mobile digit
        if d.len() == 11 && d[0] == 6 && d[1] == 1 && matches!(d[2], 2 | 3 | 4 | 7 | 8) {
            return Some(PHONE);
        }
        return None;
    }
    match d.len() {
        9 => tfn_ok(d).then_some(TFN),
        10 => {
            if d[0] == 0 && matches!(d[1], 2 | 3 | 4 | 5 | 7 | 8) {
                Some(PHONE)
            } else {
                medicare_ok(d).then_some(MEDICARE)
            }
        }
        11 => abn_ok(d).then_some(ABN),
        13..=19 => luhn_ok(d).then_some(CREDIT_CARD),
        _ => None,
    }
}

fn detect_numeric(t: &[u8], out: &mut Vec<PiiFinding>) {
    let n = t.len();
    let mut i = 0;
    while i < n {
        let has_plus = t[i] == b'+';
        let dstart = if has_plus { i + 1 } else { i };
        let boundary = i == 0 || (!t[i - 1].is_ascii_digit() && t[i - 1] != b'+');
        if boundary && dstart < n && t[dstart].is_ascii_digit() {
            let mut j = dstart;
            let mut digits: Vec<u8> = Vec::new();
            let mut last_digit = dstart;
            while j < n {
                if t[j].is_ascii_digit() {
                    digits.push(t[j] - b'0');
                    last_digit = j;
                    j += 1;
                } else if matches!(t[j], b' ' | b'-')
                    && j + 1 < n
                    && t[j + 1].is_ascii_digit()
                    && !digits.is_empty()
                {
                    j += 1; // inner separator between two digits
                } else {
                    break;
                }
            }
            if let Some(ent) = classify(&digits, has_plus) {
                out.push(PiiFinding {
                    entity: ent,
                    start: i,
                    end: last_digit + 1,
                });
                i = last_digit + 1;
                continue;
            }
        }
        i += 1;
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// detect / redact
// ─────────────────────────────────────────────────────────────────────────────

/// All PII spans in `text`, overlap-resolved (sorted by start, longer wins).
pub fn detect(text: &str) -> Vec<PiiFinding> {
    let t = text.as_bytes();
    let mut f = Vec::new();
    detect_emails(t, &mut f);
    detect_ipv4(t, &mut f);
    detect_numeric(t, &mut f);
    f.sort_by_key(|x| (x.start, std::cmp::Reverse(x.end)));
    let mut out: Vec<PiiFinding> = Vec::new();
    let mut last_end = 0;
    for x in f {
        if x.start >= last_end {
            last_end = x.end;
            out.push(x);
        }
    }
    out
}

/// Redact every finding, splicing `[ENTITY]` in place. Returns the clean text + the findings.
pub fn redact(text: &str) -> (String, Vec<PiiFinding>) {
    let f = detect(text);
    let mut out = String::with_capacity(text.len());
    let mut cur = 0;
    for x in &f {
        out.push_str(&text[cur..x.start]);
        out.push('[');
        out.push_str(x.entity);
        out.push(']');
        cur = x.end;
    }
    out.push_str(&text[cur..]);
    (out, f)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digits(s: &str) -> Vec<u8> {
        s.bytes()
            .filter(u8::is_ascii_digit)
            .map(|b| b - b'0')
            .collect()
    }

    #[test]
    fn checksums_accept_known_valid_and_reject_invalid() {
        // ABN 51 824 753 556 (ATO canonical valid test ABN)
        assert!(abn_ok(&digits("51824753556")));
        assert!(!abn_ok(&digits("51824753557")));
        // TFN 123 456 782 (valid mod-11)
        assert!(tfn_ok(&digits("123456782")));
        assert!(!tfn_ok(&digits("123456783")));
        // Medicare 2123456701 (check digit 0)
        assert!(medicare_ok(&digits("2123456701")));
        assert!(!medicare_ok(&digits("2123456711")));
        // Luhn: Visa test number valid, +1 invalid
        assert!(luhn_ok(&digits("4111111111111111")));
        assert!(!luhn_ok(&digits("4111111111111112")));
    }

    #[test]
    fn detects_each_entity() {
        let cases = [
            ("email me at alice@example.com", EMAIL),
            ("server 192.168.1.1 down", IP),
            ("call +61 412 345 678 now", PHONE),
            ("mobile 0412 345 678", PHONE),
            ("ABN 51 824 753 556", ABN),
            ("TFN 123 456 782", TFN),
            ("card 4111 1111 1111 1111", CREDIT_CARD),
        ];
        for (text, want) in cases {
            let f = detect(text);
            assert_eq!(f.len(), 1, "exactly one finding in {text:?}");
            assert_eq!(f[0].entity, want, "wrong entity for {text:?}");
        }
    }

    #[test]
    fn invalid_checksum_is_not_pii() {
        // a random 11-digit run that fails the ABN check must not be flagged
        assert!(detect("number 12345678901 here").is_empty());
    }

    #[test]
    fn redact_replaces_and_leaves_no_raw_pii() {
        let text = "Hi alice@example.com, ABN 51 824 753 556, card 4111 1111 1111 1111.";
        let (clean, f) = redact(text);
        assert_eq!(f.len(), 3);
        assert!(clean.contains("[EMAIL]"));
        assert!(clean.contains("[ABN]"));
        assert!(clean.contains("[CREDIT_CARD]"));
        assert!(!clean.contains("alice@example.com"));
        assert!(!clean.contains("51 824 753 556"));
        assert!(!clean.contains("4111 1111 1111 1111"));
        // non-PII text preserved
        assert!(clean.starts_with("Hi [EMAIL], ABN [ABN], card [CREDIT_CARD]."));
    }

    #[test]
    fn utf8_text_around_pii_is_preserved() {
        let text = "「連絡先」alice@example.com です";
        let (clean, _) = redact(text);
        assert!(clean.contains("「連絡先」[EMAIL] です"));
    }
}
