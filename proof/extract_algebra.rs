//! Webfold Algebraic Kernel for Aeneas Extraction.
//!
//! Shared runtime/extraction kernel: template frequency addition and classification
//! are called directly by `Template`. The remaining predicates are reference models;
//! their proofs do not establish runtime SSRF, hash injectivity or JS equivalence.
//! Operations:
//! 1. Template frequency monoid accumulation (Abelian monoid over block coordinates).
//! 2. Content / Boilerplate decision projection (Hyperbolic separation: content kept, chrome dropped).
//! 3. Subtree containment classification predicate.
//! 4. Character normalization idempotence.
//! 5. SSRF public network safety invariant.

/// Monoid operation: frequency accumulation across crawl documents.
#[inline]
pub fn template_freq_add(a: u32, b: u32) -> u32 {
    a.wrapping_add(b)
}

/// Chrome predicate: whether a block's cross-page frequency meets the threshold.
#[inline]
pub fn is_chrome(freq: u32, min_pages: u32) -> bool {
    freq >= min_pages
}

/// Content retention predicate: the complementary projection keeping unique content.
#[inline]
pub fn keep_content(freq: u32, min_pages: u32) -> bool {
    freq < min_pages
}

/// Extraction visibility policy: explicit hidden states always suppress; ARIA
/// suppression is caller-selectable and does not model computed CSS visibility.
#[inline]
pub fn aria_hidden_suppressed(
    explicit_hidden: bool,
    aria_hidden_true: bool,
    include_aria_hidden: bool,
) -> bool {
    explicit_hidden || (aria_hidden_true && !include_aria_hidden)
}

/// Subtree classification: 1..=17 are boilerplate subtrees (script, style, nav, footer, etc.).
#[inline]
pub fn is_drop_tag(tag_id: u8) -> bool {
    tag_id >= 1 && tag_id <= 17
}

/// ASCII case-folding operation.
#[inline]
pub fn to_lowercase_ascii(b: u8) -> u8 {
    if b >= b'A' && b <= b'Z' {
        b + 32
    } else {
        b
    }
}

/// SSRF Safety predicate: verifies that an IPv4 address (first two octets)
/// is not a loopback, private RFC1918, link-local / cloud metadata (169.254), or multicast address.
#[inline]
pub fn is_safe_public_ipv4(o0: u8, o1: u8) -> bool {
    if o0 == 127 {
        return false;
    }
    if o0 == 10 {
        return false;
    }
    if o0 == 172 && o1 >= 16 && o1 <= 31 {
        return false;
    }
    if o0 == 192 && o1 == 168 {
        return false;
    }
    if o0 == 169 && o1 == 254 {
        return false;
    }
    if o0 == 0 {
        return false;
    }
    if o0 >= 224 {
        return false;
    }
    true
}

/// Guard predicate only: distinct coordinates. This does not prove hash injectivity.
#[inline]
pub fn mix2_guard_active(a: u64, b: u64) -> bool {
    a != b
}

/// Bounded retry budget step: decrements remaining budget if positive,
/// enforcing strict termination across network retry loops.
#[inline]
pub fn retry_step(remaining: u32) -> u32 {
    if remaining > 0 {
        remaining - 1
    } else {
        0
    }
}

/// Dynamic escalation predicate (WA-3): determines whether a request must escalate
/// from Tier 0 to Tier 1/2 because it is blocked or has thin content (< min_words).
#[inline]
pub fn must_escalate(is_blocked: bool, word_count: u32, min_words: u32) -> bool {
    is_blocked || word_count < min_words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn template_runtime_uses_modular_kernel() {
        let blocks = crate::to_blocks("<p>Repeated content</p>", "");
        let sig = blocks[0].sig;
        let mut template = crate::Template::new();
        template.pages = u32::MAX;
        template.freq.put(sig, u32::MAX);
        template.fold(&blocks);
        assert_eq!(template.pages, 0);
        assert_eq!(template.freq.get(&sig), Some(&0));
        assert!(!template.is_chrome(sig, 1));
        assert!(template.is_chrome(sig, 0));
        template.fold(&blocks);
        assert_eq!(template.pages, 1);
        assert!(template.is_chrome(sig, 1));
        assert!(!template.is_chrome(sig, 2));
    }

    #[test]
    fn byte_and_ipv4_model_boundaries() {
        for byte in 0..=u8::MAX {
            assert_eq!(to_lowercase_ascii(byte), byte.to_ascii_lowercase());
            for first in [0, 10, 127, 224, 255] {
                assert!(!is_safe_public_ipv4(first, byte));
            }
        }
        assert!(is_safe_public_ipv4(8, 8));
        assert!(is_safe_public_ipv4(172, 15));
        assert!(!is_safe_public_ipv4(172, 16));
        assert!(!is_safe_public_ipv4(172, 31));
        assert!(is_safe_public_ipv4(172, 32));
        assert!(!is_safe_public_ipv4(169, 254));
        assert!(!is_safe_public_ipv4(192, 168));
    }
}
