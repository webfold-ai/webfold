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
include!("extract_algebra_parts/float.rs");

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

    #[test]
    fn float_kernels_take_the_spec_boundary_cases() {
        // Touching edges do not overlap, and a zero-height band is met only by a float spanning it.
        assert!(!float_meets(0, 0, 0, 0));
        assert!(float_meets(5, 0, 0, 10));
        assert!(!float_meets(10, 5, 0, 10));
        // Crossing edges leave no room; otherwise the band is exactly the gap between them.
        assert_eq!(float_avail(800, 500, 400), 0);
        assert_eq!(float_avail(800, 100, 200), 500);
        // A right float wider than its room overflows to the left; one that fits sits at its edge.
        assert_eq!(float_x(false, 250, 0, 300), (false, 50));
        assert_eq!(float_x(false, 250, 0, 100), (true, 150));
        assert_eq!(float_x(true, 250, 7, 300), (true, 7));
        // `clear` applies to block-level boxes only, and `display: none` removes a float.
        assert_eq!(float_clear_effective(3, false), 0);
        assert_eq!(float_clear_effective(2, true), 2);
        assert_eq!(float_effective(2, true, false), 0);
        assert_eq!(float_effective(1, false, true), 0);
        assert_eq!(float_effective(1, false, false), 1);
        // A band with no float takes the box; a band with one takes it only where it fits.
        assert!(float_band_ok(false, false));
        assert!(!float_band_ok(true, false));
        // A line's own width is the containing block's when no float is in the way.
        assert_eq!(float_shrink_fit(10, 300, 200), 200);
        assert_eq!(float_shrink_fit(250, 100, 400), 250);
    }
}
