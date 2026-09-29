//! Webfold Algebraic Kernel for Aeneas Extraction.
//!
//! Formalizes the exact algebraic operations executed during single-pass HTML extraction
//! and multi-page crawl deduplication:
//! 1. Template frequency monoid accumulation (Abelian monoid over block coordinates).
//! 2. Content / Boilerplate decision projection (Hyperbolic separation: content kept, chrome dropped).
//! 3. Subtree containment classification predicate.
//! 4. Character normalization idempotence.
//! 5. SSRF public network safety invariant.
//! 6. SERP result rank-assignment step (organic/ad counters, `src/serp.rs::normalize`).
//! 7. SERP classification precedence (captcha/blocked/empty/results, `src/serp.rs::normalize`).
//! 8. SERP dedup gate (keep-first-occurrence decision, `src/serp.rs::normalize`).

#![no_std]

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

/// SERP rank-assignment step: the per-result counter update in `normalize`'s result loop
/// (`src/serp.rs`, the `absolute_rank`/`organic_rank`/`ad_rank` block). Given the current
/// organic and ad rank counters and whether the current result is an ad, returns the
/// updated `(organic_rank, ad_rank)` counters and the rank assigned to this result —
/// exactly the real code's `if ad { ad_rank += 1; ad_rank } else { organic_rank += 1;
/// organic_rank }` written as a pure step function instead of two `&mut` counters.
#[inline]
pub fn serp_rank_step(organic_rank: u32, ad_rank: u32, ad: bool) -> (u32, u32, u32) {
    if ad {
        let ad_rank = ad_rank.wrapping_add(1);
        (organic_rank, ad_rank, ad_rank)
    } else {
        let organic_rank = organic_rank.wrapping_add(1);
        (organic_rank, ad_rank, organic_rank)
    }
}

/// SERP classification precedence: the early-return decision chain at the top of
/// `normalize` (`src/serp.rs`) — captcha is only checked when there are no result roots,
/// blocked is checked next under the same guard, and empty vs. results is decided by
/// whether any row survived dedup/filtering. Returns a tag: 0 = captcha, 1 = blocked,
/// 2 = empty, 3 = results. Encodes the real precedence order, not just the four outcomes.
#[inline]
pub fn serp_classify(roots_empty: bool, captcha_marker: bool, blocked_marker: bool, rows_empty: bool) -> u8 {
    if roots_empty && captcha_marker {
        0
    } else if roots_empty && blocked_marker {
        1
    } else if rows_empty {
        2
    } else {
        3
    }
}

/// SERP dedup gate: the `if !seen_urls.insert(url.clone()) { continue; }` decision in
/// `normalize`'s result loop, abstracted over Boolean set-membership instead of an actual
/// `HashSet<String>`. `already_seen` is `true` exactly when an equal (post-normalize_url)
/// URL has already produced a row. Returns `true` when this candidate should be kept
/// (pushed), `false` when it must be skipped (`continue`). Formalizes the gate logic only
/// — it assumes, rather than proves, that `HashSet<String>` membership tracking itself is
/// accurate (that's the standard library's contract, not `normalize`'s).
#[inline]
pub fn serp_dedup_keep(already_seen: bool) -> bool {
    !already_seen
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
