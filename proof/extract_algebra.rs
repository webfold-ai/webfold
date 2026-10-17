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
//! 6. SERP result rank-assignment step (organic/ad counters, `src/serp.rs::normalize`).
//! 7. SERP classification precedence (captcha/blocked/empty/results, `src/serp.rs::normalize`).
//! 8. SERP dedup gate (keep-first-occurrence decision, `src/serp.rs::normalize`).

include!("extract_algebra_parts/core.rs");
include!("extract_algebra_parts/cdp.rs");
include!("extract_algebra_parts/grid.rs");
include!("extract_algebra_parts/font.rs");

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
