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
pub fn serp_classify(
    roots_empty: bool,
    captcha_marker: bool,
    blocked_marker: bool,
    rows_empty: bool,
) -> u8 {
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

/// HTTP cache freshness predicate (`src/http_cache/policy.rs::cached_response_is_stale`).
/// A stored entry must be revalidated when the caller forces validation, when it carries
/// no expiry (`has_expiry` false, the `Option::is_none` case), or when its expiry is not
/// strictly after `now_ms`. Fresh only when `now_ms < expires_at_ms`.
#[inline]
pub fn cache_entry_stale(
    has_expiry: bool,
    expires_at_ms: u64,
    now_ms: u64,
    force_validate: bool,
) -> bool {
    if force_validate {
        true
    } else if has_expiry {
        now_ms >= expires_at_ms
    } else {
        true
    }
}

/// Expiry instant (`src/http_cache/policy.rs::cache_expires_at_unix_ms`). Returns
/// `(has_expiry, expires_at_ms)`. A `max-age` lifetime wins over `Expires`, which is then
/// not read. Otherwise the lifetime is reduced by the response age, the larger of the
/// apparent age (`now - Date`, zero when the header is absent or the clock is behind it)
/// and the `Age` header. The caller passes lifetimes already in milliseconds, saturated
/// at u64::MAX; the additions here are guarded so they never overflow.
#[inline]
pub fn cache_expires_at(
    now_ms: u64,
    has_max_age: bool,
    max_age_ms: u64,
    has_expires: bool,
    expires_ms: u64,
    has_date: bool,
    date_ms: u64,
    age_ms: u64,
) -> (bool, u64) {
    if has_max_age {
        let apparent_age_ms = if has_date && now_ms >= date_ms {
            now_ms - date_ms
        } else {
            0
        };
        let response_age_ms = if apparent_age_ms >= age_ms {
            apparent_age_ms
        } else {
            age_ms
        };
        let freshness_ms = if max_age_ms > response_age_ms {
            max_age_ms - response_age_ms
        } else {
            0
        };
        let expires_at_ms = if freshness_ms <= 18446744073709551615 - now_ms {
            now_ms + freshness_ms
        } else {
            18446744073709551615
        };
        (true, expires_at_ms)
    } else {
        (has_expires, expires_ms)
    }
}

/// WebMCP boolean coercion (`src/webmcp/plan.rs::boolean`). The caller classifies the JSON
/// scalar: `kind` 0 = boolean, 1 = number, 2 = string, 3 = any other JSON value (null,
/// array, object). `boolean_value` is the payload of kind 0. `number_class` is 0 for a
/// non-integral number, 1 for integral zero, 2 for other integers. `text_class` is 1 for
/// "true" (any case) or "1", 2 for "false" (any case) or "0", 0 otherwise. Returns 0 when
/// the value is rejected, 1 for false, 2 for true.
#[inline]
pub fn webmcp_coerce_bool(kind: u8, boolean_value: bool, number_class: u8, text_class: u8) -> u8 {
    if kind == 0 {
        if boolean_value {
            2
        } else {
            1
        }
    } else if kind == 1 {
        if number_class == 1 {
            1
        } else if number_class == 2 {
            2
        } else {
            0
        }
    } else if kind == 2 {
        if text_class == 1 {
            2
        } else if text_class == 2 {
            1
        } else {
            0
        }
    } else {
        0
    }
}

/// WebMCP duplicate-free rule (`src/webmcp/plan.rs::values`). `count` is the number of
/// scalar values in the list and `distinct` the size of the set of those values. A list is
/// accepted exactly when no value repeats.
#[inline]
pub fn webmcp_values_unique(count: u64, distinct: u64) -> bool {
    distinct == count
}

/// RFC 9309 verdict for one robots.txt fetch (`src/fetch/native/robots_policy.rs`).
/// `outcome`: 0 = an HTTP response with `status`, 1 = no definitive answer (DNS, connect,
/// TLS, timeout, refused destination), 2 = the redirect limit was exceeded.
/// Returns 0 = apply the parsed rules (2xx), 1 = allow all (4xx), 2 = disallow all.
/// Every 5xx, every other status and every non-response outcome disallows (2.3.1.4);
/// exceeding the redirect limit is treated as unreachable, the stricter reading of 2.3.1.2.
#[inline]
pub fn robots_verdict(outcome: u8, status: u32) -> u8 {
    if outcome != 0 {
        2
    } else if status >= 200 && status <= 299 {
        0
    } else if status >= 400 && status <= 499 {
        1
    } else {
        2
    }
}

/// Whether a robots.txt outcome stored at `stored_ms` may be reused at `now_ms` with a
/// lifetime of `ttl_ms` (RFC 9309 2.4). A clock that moved backwards is not trusted.
#[inline]
pub fn robots_entry_reusable(stored_ms: u64, now_ms: u64, ttl_ms: u64) -> bool {
    if now_ms >= stored_ms {
        now_ms - stored_ms < ttl_ms
    } else {
        false
    }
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
